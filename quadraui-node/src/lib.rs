//! napi-rs bindings over `quadraui`'s headless TUI driver.
//!
//! The language-neutral hit testing, semantic event synthesis, text-input/
//! focus/drag controllers, retained descriptor model, and render -> frame
//! assembly this binding drives all live in `quadraui_binding_core` (see
//! that crate's module doc) -- this crate is the napi-rs leaf around it,
//! the same role `quadraui-py` plays for Python.
//!
//! [`QuiApp`] wraps a `quadraui::tui::testing::TuiDriver` running an
//! in-crate [`NodeAppLogic`] that holds one [`quadraui_binding_core::BindingHost`]
//! (the backend-settings replay store) plus a [`quadraui_binding_core::InteractionEngine`],
//! the registered-callback bridge, and a pending-error slot -- the napi-rs
//! analog of `quadraui-py`'s `PyAppLogic`. The surface is the headless
//! driver loop (`new`, `step`, `run`, `screen`, `screen_contains`, `resize`,
//! `push_key_event`), the callback bridge (`setHandler`, `setTickHandler`,
//! `setRender`, `actions`), and the descriptor decode adapter below:
//! `pushEvent` and the `render` callback's own descriptor decode. The
//! remaining mechanical method groups each get their own sibling module,
//! every one a thin leaf over the same
//! `BindingHost`/`InteractionEngine`/`Backend`/`PlatformServices` surface
//! `quadraui-py` already wraps: `clipboard` (`Clipboard`), `overlays`
//! (`InteractionEngine`'s toast/tooltip/completions/float/rich-text-popup
//! overlays), `metrics` (`Backend`'s measurement/capability surface),
//! `theme` (theme/style/font configuration), `accelerators`
//! (accelerators & global shortcuts), and `platform` (file dialogs,
//! notifications, URL/path opening, trash, beep, system theme, platform
//! identity). Each is declared `mod` rather than `pub mod` -- every method
//! it adds to `QuiApp` is still part of this crate's public napi surface
//! (`#[napi] impl QuiApp` blocks across modules all extend the one exported
//! type), only the Rust-level module path is private, so the names above
//! are plain code spans rather than intra-doc links `cargo doc` could
//! resolve.
//!
//! **Callback bridge.** [`NodeEventSink`] is the napi-rs analog of
//! `quadraui-py`'s `PyEventSink`: it converts a dispatched [`UiEvent`] to a
//! JS value via [`encode_via_json`] (replacing `pythonize::pythonize`),
//! attaches a painted hit's [`HitDetail`] under the event payload's `"hit"`
//! key the same way, calls the registered JS handler as a plain synchronous
//! `Function::call` (it runs inside a step the leaf itself invokes -- no
//! `ThreadsafeFunction`/async hop needed, and PyO3's GIL dance has no
//! equivalent to begin with), and narrows the return via
//! [`bool_from_return`]'s `ValueType::Boolean` check before mapping it
//! through `callback_reaction`/`callback_reaction_for_render`/
//! `window_close_reaction` (`quadraui_binding_core::host`). [`record_error`]/
//! [`take_pending_error`] are this crate's own first-error-wins port.
//! `setHandler`/`setTickHandler`/`setRender` each store a [`NodeCallback`] --
//! napi-rs's own [`FunctionRef`] reference type for keeping a `Function`
//! alive past the call that handed it out, the analog of `quadraui-py`'s
//! `Py<PyAny>`.
//!
//! **Re-entrancy guard.** Unlike PyO3, which rejects a second mutable
//! borrow of the same `#[pyclass]` cell at runtime, napi-rs's own
//! per-instance native-borrow tracking already rejects a handler calling
//! straight back into another method on the same `QuiApp` mid-dispatch at
//! the FFI boundary -- confirmed empirically, not merely assumed; see
//! [`QuiApp`]'s own doc. [`QuiApp::check_not_dispatching`] (backed by
//! `QuiApp::in_dispatch`) adds this crate's own explicit,
//! `ReentrantCallError`-tagged guard for the same scenario -- defense in
//! depth, not the only thing standing between a handler and undefined
//! behaviour. [`DeferredAction`]/[`flush_deferred_actions`]/[`QuiAppActions`]
//! are the sanctioned way around the guard: a handler queues a dialog/
//! context-menu/toast/notification/file action through `actions()` instead
//! of calling the blocked method directly, and `NodeAppLogic::handle`/`tick`
//! apply the queue right after each dispatch finishes.
//!
//! **Descriptor decode adapter.** The napi-rs analog of `quadraui-py`'s
//! `pythonize::depythonize` path, split by how much of `quadraui_binding_core`'s
//! decode medium a given entry point needs:
//! - [`decode_direct`] hands napi's own `Env::from_js_value` (gated behind
//!   this crate's `serde-json` feature on the `napi` dependency) straight to
//!   a derived `Deserialize` type -- every overlay's own descriptor shape,
//!   none of which carries a byte-string/
//!   float field at risk of the two pre-checks below, or a nested
//!   newtype-struct identifier (see [`decode_via_json`]).
//! - [`decode_via_core`] first materializes the JS value into one
//!   [`serde_json::Value`] via [`to_descriptor_value`], then hands `&value`
//!   to a kind-dispatched core decoder (`decode_overlay` today;
//!   `decode_layout_node`/`decode_render_output` are exercised directly
//!   against a hand-built `serde_json::Value` by this module's own tests,
//!   with no napi-visible method routing JS input through them yet, since
//!   no render callback exists to call them from) -- exactly the
//!   `&serde_json::Value` path `quadraui_binding_core`'s own tests use.
//!   [`to_descriptor_value`] is this crate's own walk rather than a reuse of
//!   `quadraui_binding_core::wire`'s private `materialize` visitor (not
//!   reachable from here) or napi's own `FromNapiValue for serde_json::Value`
//!   (reachable, but not reused: its array detection is a bare
//!   `Array.isArray` check, so a `Buffer`/`Uint8Array`/`ArrayBuffer` falls
//!   through to its generic object branch -- every index becomes a
//!   *string* map key, not the array `quadraui::ImageSource::Bytes` decodes
//!   from). It folds a `Buffer`/`Uint8Array`/`ArrayBuffer` into a plain
//!   array of byte numbers before any object/array branch can see it, and
//!   rejects a non-finite float (`NaN`/`Infinity`) outright instead of
//!   letting it alias `null` the way a naive conversion would -- the same
//!   two deltas `quadraui_binding_core::wire::materialize` keeps versus
//!   `serde_json::Value`'s own `Deserialize` impl, applied here against
//!   napi's JS object model instead of pythonize's.
//! - [`decode_via_json`] also materializes through [`to_descriptor_value`],
//!   like [`decode_via_core`], but then hands the resulting
//!   [`serde_json::Value`] to `T`'s own derived `Deserialize` directly
//!   (`serde_json::from_value`) instead of a core decoder -- the napi-3
//!   `Deserializer`'s `deserialize_newtype_struct` workaround for a
//!   standalone one-field tuple-struct identifier
//!   ([`quadraui::AcceleratorId`], [`quadraui::GlobalShortcutId`]), which
//!   `decode_direct`'s `Env::from_js_value` can't decode directly.
//! - [`encode_via_json`] mirrors the decode side for the opposite direction:
//!   materializes `T` into one [`serde_json::Value`] via `serde_json::to_value`
//!   first, then converts that to a JS value via `Env::to_js_value`, working
//!   around napi 3's own `Serializer` discarding the enum-variant tag a plain
//!   `Env::to_js_value` on `T` directly would need. Every call site handing a
//!   `quadraui`/`quadraui_binding_core` value to JS goes through this.
//! - Either path's failure becomes a JS `Error` tagged `InvalidDescriptorError`
//!   in its message via [`invalid_descriptor_error`] -- napi-rs has no
//!   custom-exception-class mechanism at the FFI boundary the way PyO3's
//!   `create_exception!` does, so the tag lives in the message instead of a
//!   distinct JS class (`assert.throws(fn, /InvalidDescriptorError/)` on the
//!   JS side).
//!
//! A Rust panic reaching a driver call is caught at the [`QuiApp::guarded`]
//! boundary, raised as a JS `Error` instead of unwinding into Node, and
//! poisons the handle so every later call raises rather than touching a
//! driver that may have panicked mid-mutation -- mirrors `quadraui-py`'s
//! `QuiApp::guarded`. napi-rs itself already wraps every exported method in
//! `catch_unwind` to stop a panic aborting the whole process, but that alone
//! does not poison the handle for later calls; this boundary adds exactly
//! that.
//!
//! **ShellApp / `QuiApp.runShell`.** [`QuiShellApp`] wraps a
//! `quadraui::shell_adapter::ShellAdapter<NodeShellApp>` running headlessly
//! over a `TuiDriver` (a `ShellView` -- activity bar, sidebar, optional
//! bottom-panel tab strip -- around JS-registered content and event
//! handlers), the napi-rs analog of `quadraui-py`'s own `QuiShellApp` /
//! `PyShellApp`. `driver_with_shell` returns `TuiDriver<impl AppLogic>`: an
//! opaque, per-call-site type [`QuiShellApp`] cannot name, so it stores a
//! `Box<dyn ErasedShellDriver>` instead, erased by the blanket impl
//! `quadraui_binding_core` already provides. `ShellAdapter`'s own `app: A`
//! field is `pub(crate)` to `quadraui`, unreachable from this crate even
//! through `TuiDriver::app_mut()`, so [`ShellState`] is the side channel
//! around that: [`QuiShellApp`] and the [`NodeShellApp`] moved into its
//! driver each hold their own `Rc` clone of the same `RefCell<ShellState>`
//! -- including the live `Env` for whichever `QuiShellApp` method call is
//! currently driving it, since there is no `app_mut()` seam to stash that
//! on the way `NodeAppLogic::env` does. `QuiApp::runShell` decodes its
//! `config` object into a `ShellConfig` via `quadraui_binding_core::decode_shell_config`
//! (through the same [`to_descriptor_value`] materialization every other
//! kind-dispatched decoder in this crate uses -- `&serde_json::Value`
//! implements `serde::Deserializer` directly, so no extra wrapper is
//! needed) and builds the [`NodeShellApp`]/driver pair around it.
//! `ShellEvent`/`BottomPanelEvent` each have their own hand-written
//! `Serialize` impl upstream (not derived -- see that impl's own doc for
//! why), so this binding converts them through `serde_json::to_value` +
//! `Env::to_js_value` directly, the same `encode_via_json` shape every
//! other derived-`Serialize` enum in this file gets.
//!
//! **Live run loop (`startTui`/`startNative`) / waker.** [`QuiApp`]
//! otherwise only ever drives a headless `quadraui::tui::testing::TuiDriver`.
//! `startTui`/`startNative` are this crate's one structural departure from
//! `quadraui-py`'s own `run_tui`/`run_native`: those are *blocking* pump
//! loops that only work because `py.detach` lets other Python threads run
//! underneath; under Node a blocking pump would freeze the one libuv
//! reactor the whole process shares, and a background-thread pump is
//! impossible (every runner, `BindingHost`, and `InteractionEngine` are
//! `Rc`-based, so `NodeAppLogic` is `!Send`). Each instead `std::mem::take`s
//! this app's whole [`NodeAppLogic`] out of [`QuiApp::driver`] into a real
//! [`TuiRunner`] (`startTui`) or `GtkRunner`/`MacRunner`/`WinRunner`
//! (`startNative`, wrapped in `quadraui_binding_core::NativeExitPolicy` --
//! see [`QuiApp::start_native`]'s own doc) and stores it on [`QuiApp::live`]
//! as a [`LiveRunner`]; [`QuiApp::step`]/[`QuiApp::run`] then drive that
//! runner's own non-blocking `step()` pass by pass instead of the headless
//! driver's own `step_driver`, exactly as fit for a JS `setInterval`/
//! `setImmediate` loop (see `js/index.ts`'s `pump` helper) as the headless
//! path already was. [`QuiApp::check_not_live`] rejects every configuration
//! method (`setHandler`, `setRender`, `actions`, ...) once a live
//! session is running, the same "configure once, up front, before
//! starting" discipline `quadraui-py`'s own doc describes for
//! `run_tui`/`run_native` -- there, Python's blocking call makes that
//! discipline unavoidable; here it has to be an explicit, checked
//! contract, since control returns to JS after every `step()`. An
//! `actions()` handle obtained *before* `startTui`/`startNative` keeps
//! working correctly through the live session regardless (it only ever
//! holds an `Rc` clone of state that moves, not copies, with the
//! [`NodeAppLogic`]). A `waker()` handle obtained before `startTui`/
//! `startNative` (on the `gtk`, `macos`, or `win` feature) keeps working
//! too -- all three swap [`QuiApp::current_waker`] to the live runner's
//! own backend waker for the session's duration -- see this doc's next
//! paragraph for how each gets there.
//!
//! `GtkRunner`, like `TuiRunner`, exposes a `Backend::waker`-reachable
//! accessor (`GtkRunner::waker`, captured off its own live `GtkBackend`
//! before `activate` moves it into that window's event-controller
//! closures), so [`QuiApp::start_native`]'s `gtk` arm swaps
//! [`QuiApp::current_waker`] onto it the same way [`QuiApp::start_tui`]
//! does for [`TuiRunner`]. `MacRunner`/`WinRunner` expose no comparable
//! post-construction accessor, nor an `app_mut()` one to reach back into
//! the moved [`NodeAppLogic`] once construction has returned (their own
//! `AppLogic` lives behind the backend's own event-loop/widget closures)
//! -- this crate's own [`NativeLiveState`] is the side channel around
//! that: a clone of the same `env`/`pending_error` cells the moved
//! [`NodeAppLogic`] still carries, kept alongside the real runner inside
//! [`LiveRunner`]'s `Gtk`/`Mac`/`Win` variants (`Gtk` alongside the real
//! swap, needed for the same reason regardless of it). The `macos` and
//! `win` features close that gap a different way: [`NodeAppLogic::setup`]
//! -- called by every runner, synchronously, before construction returns
//! -- stashes `backend`'s own [`Backend::waker`] into
//! [`NodeAppLogic::captured_waker`], a field [`QuiApp::start_native`]'s
//! `macos`/`win` arms each clone *before* `MacRunner::new_with`/
//! `WinRunner::new_with` moves the rest of this struct, then read right
//! after that call returns, swapping [`QuiApp::current_waker`] onto it
//! exactly like the `gtk` arm does.
//!
//! [`QuiApp::waker`] returns a [`QuiAppWaker`] -- unlike `QuiApp` itself,
//! `Send + Sync`, so a background thread can hold and call it -- wrapping
//! this app's [`SharedWaker`]: the one [`Backend::waker`] closure currently
//! reachable, headless until `startTui` swaps it to the live `TuiRunner`'s
//! own backend's waker for that session's duration (restored the instant
//! `step` observes [`StepOutcome::Exited`]), mirroring `quadraui-py`'s own
//! `current_waker`/`QuiAppWaker`. `UserPayload` must be `Send` to cross
//! that thread boundary, which rules out a raw JS value (`napi::Env`-bound,
//! single-threaded by construction) the way `quadraui-py`'s own
//! `Py<PyAny>` payload needs no such care (always `Send + Sync`) --
//! [`QuiAppWaker::post`] converts its argument through the same
//! [`to_descriptor_value`] walk every other JS-to-Rust decode in this
//! crate uses, landing a plain [`serde_json::Value`] (`Send`) in the
//! [`UserPayload`] instead. [`NodeEventSink::dispatch_user`] is the
//! encode-direction counterpart: `UiEvent::User`'s own `Serialize` impl
//! deliberately errors (see [`UserPayload`]'s own doc) on its opaque
//! payload, so it is special-cased ahead of [`encode_via_json`] the same
//! way `quadraui-py`'s `PyEventSink::dispatch` special-cases it, recovering
//! the wrapped `JsonValue` via `UserPayload::downcast_ref` and delivering
//! `{"User": value}` to the registered handler.
//!
//! **Wake-driven stepping (`armWakeNotify`/`js/index.ts`'s `run`).**
//! [`QuiApp::arm_wake_notify`] registers a no-argument [`ThreadsafeFunction`]
//! that [`QuiAppWaker::post`]/`::wake`/`::post_after`/`::wake_after` each
//! fire (via [`QuiAppWaker::notify`]) right after delivering into the plain
//! queue `poll_events`/`wait_events` already drain -- the `uv_async_send`
//! analog this module's own doc once argued was unnecessary, back when the
//! only addressable gain was shaving a few milliseconds off a short poll
//! cadence. `js/index.ts`'s `run` arms this once per live session and calls
//! `step()` the instant it fires instead of polling on a fixed interval, so
//! a session with no pending waker/timer work makes zero `step()` calls
//! between wakes rather than one every `pump` tick. This covers two of the
//! three wake sources a live session can have -- a background thread's
//! `waker()` post, and a `postAfter`/`wake_after` timer, both already
//! funneled through this same closure -- but not the third: real native
//! input (a keypress, a mouse click) arriving on an idle `startNative`
//! window. No backend exposes a poll-able OS handle a background thread
//! could wait on without owning the window (`GtkRunner`/`MacRunner`/
//! `WinRunner` are thread-affine, and moving one to a dedicated non-JS
//! thread would still need every `AppLogic` callback it drives to cross
//! back to the JS thread, which is a bigger seam than one `Backend` trait
//! method); `run` falls back to a long-period safety-net poll for that case
//! until a backend grows one. [`QuiAppWaker::post_after`]/`::wake_after`
//! still spawn their own background thread purely to delay *when* the
//! same already-thread-safe waker closure (and the notify alongside it) is
//! called, reusing both rather than building a separate delay mechanism.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value as JsonValue;

use quadraui::shell::ShellRequest;
use quadraui::shell_adapter::{shell_app_logic, ShellHost};
use quadraui::tui::testing::{driver_with_shell, TuiDriver};
use quadraui::tui::{RunConfig, StepOutcome, TuiBackend, TuiRunner};
use quadraui::DrawsPrimitives;
use quadraui::{
    A11yChild, A11yInfo, AppLogic, Backend, BackendCaps, BottomPanelEvent, CanvasRegion,
    ContextMenuItem, DrawOp, FileDialogOptions, ImageSource, LayoutCtx, Notification, PointerShape,
    Reaction, Rect, RgbaImage, ShellApp, ShellConfig, ShellContext, ShellEvent, ShellLayout,
    UiEvent, UserPayload, WidgetId,
};
#[cfg(test)]
use quadraui_binding_core::callback_reaction;
use quadraui_binding_core::hit::drag_roles_by_widget_id;
use quadraui_binding_core::register_scripted_widget as core_register_scripted_widget;
use quadraui_binding_core::{
    apply_deferred_action, apply_pending_layout_dialog_content, DeferredAction, DeferredError,
};
// Exactly the three conditions under which `LiveRunner::Gtk`/`Mac`/`Win`
// below actually constructs a real runner (`not(feature = "gtk")`/
// `not(feature = "macos")` excludes the higher-priority native backends the
// same way those variants' own `#[cfg]`s do) -- a looser gate here would
// leave this import unused on a host building more than one native feature
// where a higher-priority one wins, e.g. `--features macos,win` on a
// Windows `target_os` (`macos` wins the priority order below but can't
// target-check there, and `Win`'s own `not(feature = "macos")` then rules
// that variant out too).
#[cfg(any(
    feature = "gtk",
    all(feature = "macos", target_os = "macos", not(feature = "gtk")),
    all(
        feature = "win",
        target_os = "windows",
        not(feature = "gtk"),
        not(feature = "macos")
    )
))]
use quadraui_binding_core::NativeExitPolicy;
use quadraui_binding_core::{
    add_recent_document, begin_drag_out, begin_power_save_block, callback_reaction_for_render,
    caret_shape, clear_recent_documents, click_down_up_events, color_depth_name, decode_overlay,
    decode_render_output_with_styles, decode_shell_config, decode_style_overrides, draw_bands,
    end_power_save_block, finish_tree_frame, font_role, guarded as core_guarded, icon_for_path,
    install_crash_handler, is_default_protocol_client, key_pressed_event, login_item_enabled,
    menu_for_surface, merge_overrides, overlay_anchor_from_value, paint_tree_region, pointer_shape,
    record_pending_error, remove_as_default_protocol_client, render_overlays, resolve_app_path,
    set_app_identifier, set_as_default_protocol_client, set_dock_menu, set_jump_list,
    set_login_item, step_driver, take_pending_error as core_take_pending_error,
    text_display_from_lines, theme_color_value, thumbnail_for_path, update_apply_on_quit,
    update_check_for_update, update_download_and_stage, validate_content_bearing_overlay,
    validate_style_set_name, widget_state_snapshot, window_close_reaction, with_tray, with_window,
    BindingHost, DecodeError, DragGestureWireEvent, ErasedShellDriver, EventSink, GuardedFailure,
    HitDetail, InteractionEngine, OverrideError, RenderOutput, ScriptWidget, ScriptedA11y,
    ScriptedConstraints, ScriptedInputEvent, ScriptedPaint, ScriptedPrimitive, ScriptedProps,
    ScriptedSize, ScriptedState, ServiceError, ShellRequests, StyleContext, UpdateInfoWire,
    WindowCloseHandling,
};
#[cfg(test)]
use quadraui_binding_core::{decode_layout_node, decode_render_output, LayoutNode};

mod accelerators;
mod clipboard;
mod code_editor;
mod metrics;
mod overlays;
mod platform;
mod theme;

/// A callback registered via `setHandler`/`setTickHandler`/`setRender`,
/// stored across calls as a [`FunctionRef`] -- napi-rs's own reference type
/// for exactly this (see its doc: "If you want to use \[a `Function`\]
/// outside the scope of a function call, you can turn it into a reference
/// by calling the `create_ref` method"), the napi-rs analog of
/// `quadraui-py`'s `Py<PyAny>`. Parameterized `Unknown` both ways: every
/// call site here calls with exactly one JS value (the event payload, or a
/// JSON `null` placeholder for a zero-argument tick/render callback -- see
/// [`invoke_callback`]) and narrows the return itself via
/// [`bool_from_return`]/[`render_output_from_callback`] rather than
/// leaning on `Function`'s own typed `Return`.
type NodeCallback = FunctionRef<Unknown<'static>, Unknown<'static>>;

/// A [`Backend::waker`] closure, shared (and swapped, by [`QuiApp::start_tui`])
/// between [`QuiApp::driver`]'s headless backend and whichever live
/// [`LiveRunner`]'s own backend is currently running -- the napi-rs analog
/// of `quadraui-py`'s own `SharedWaker`. A `Mutex` rather than a bare field:
/// [`QuiAppWaker`] must be `Send + Sync` so a background thread can hold
/// and call it, which rules out `Rc<RefCell<_>>`; the lock is only ever
/// held for the instant of a clone or a swap, never across a call into the
/// wrapped closure itself.
type SharedWaker = Arc<Mutex<Arc<dyn Fn(UserPayload) + Send + Sync>>>;

/// The threadsafe function [`QuiApp::arm_wake_notify`] registers, called
/// with no arguments every time [`QuiAppWaker::notify`] runs -- shared
/// (like [`SharedWaker`]) between every [`QuiAppWaker`] handle this app
/// hands out, so arming it once covers every handle regardless of which
/// one a background thread happens to call `post`/`wake`/`postAfter`/
/// `wakeAfter` through. `None` until `arm_wake_notify` is called, and
/// again after `disarm_wake_notify` or this app being dropped (dropping
/// the last `Arc<WakeNotifyFn>` releases its underlying
/// `napi_threadsafe_function`, unblocking the event loop it was keeping
/// alive). An `Arc` around the `ThreadsafeFunction` itself, not a bare
/// value: `ThreadsafeFunction` has no public way to construct a second
/// handle to the same underlying call target outside this crate, so
/// every clone of this cell's content needs to share the one instance
/// `arm_wake_notify` built.
type WakeNotify = Arc<Mutex<Option<Arc<WakeNotifyFn>>>>;

/// The exact `ThreadsafeFunction` instantiation [`QuiApp::arm_wake_notify`]
/// builds -- `CalleeHandled = false` (the `build_threadsafe_function`
/// builder's own default, unlike [`ThreadsafeFunction`]'s bare-type
/// default of `true`) is spelled out explicitly here rather than left
/// implicit, since the two callers on [`QuiAppWaker`] (an infallible,
/// no-payload "please step soon" ping) need [`ThreadsafeFunction::call`]'s
/// `CalleeHandled = false` overload, which takes `T` directly rather than
/// `Result<T, ErrorStatus>`.
type WakeNotifyFn = ThreadsafeFunction<(), (), (), Status, false>;

/// `(width, height, scale)` -- the last value [`QuiApp::driver`]'s own
/// `Backend::viewport` returned, shared with every [`QuiAppActions`]
/// handle [`QuiApp::actions`] has ever returned, and read back by
/// [`QuiAppActions::viewport`]. Exists because `QuiApp::viewport`
/// (`metrics.rs`) needs this app's own `&mut self`, which a registered
/// handler/tick callback can't obtain mid-dispatch (the same
/// `ReentrantCallError` story [`QuiAppActions`]'s own doc tells for
/// `showOverlay`/`sendNotification`/...) -- `QuiAppActions::viewport`
/// instead reads this cache, touching no borrow of `QuiApp` at all.
///
/// [`NodeAppLogic`] holds its own clone and keeps it current from the
/// live `backend: &mut dyn Backend` it is handed -- at
/// [`NodeAppLogic::setup`] (seeded with the live terminal/window size
/// before this app ever sees an event), at the top of
/// [`AppLogic::handle`]/[`AppLogic::tick`]/[`AppLogic::render`] (reading
/// [`Backend::viewport`] straight), and, for a [`UiEvent::WindowResized`]
/// specifically, from that event's own reported size rather than
/// `Backend::viewport` -- which stays whatever the last completed render
/// painted until the *next* one, so it would otherwise still report the
/// pre-resize size for the very dispatch that is handling the resize.
/// This is what keeps the cache correct through a live `startTui`/
/// `startNative` session, where nothing ever calls [`QuiApp::resize`].
/// [`QuiApp::resize`] itself still sets this cache explicitly too, for
/// the headless "resize, then read before any render" case.
type ViewportCache = Rc<Cell<(f32, f32, f32)>>;

/// A single [`Backend::waker`] closure, captured once by
/// [`NodeAppLogic::setup`] and read back exactly once by
/// [`QuiApp::start_native`]'s `macos` arm -- see
/// [`NodeAppLogic::captured_waker`]'s own doc for why this exists. `Cell`
/// rather than [`SharedWaker`]'s `Mutex`: this never needs to be `Sync`,
/// since it is only ever written (inside `setup`, on the same thread
/// constructing the runner) and taken (right after that same constructor
/// call returns) from plain, single-threaded Rust code, never from a
/// background thread the way a live [`QuiAppWaker`] clone is.
type CapturedWaker = Rc<Cell<Option<Arc<dyn Fn(UserPayload) + Send + Sync>>>>;

/// Side channel into a live native runner's [`NodeAppLogic`], kept outside
/// the runner itself once construction has moved that logic in --
/// `GtkRunner`/`MacRunner`/`WinRunner`, unlike [`TuiRunner`], expose no
/// `app_mut()` seam to reach back into it afterwards (their own `AppLogic`
/// lives behind the backend's own event-loop/widget closures) -- `GtkRunner`'s
/// own `waker()` accessor (see this crate's module doc's "Live run loop"
/// section) is narrower than that: just the one closure, not the backend
/// or the moved `AppLogic` it wraps.
/// [`QuiApp::start_native`] clones both fields straight off the
/// [`NodeAppLogic`] it is about to move (mirroring `quadraui-py`'s own
/// `native_error`/`loop_error` `Rc` clones taken the same way ahead of its
/// own `GtkRunner`/`MacRunner`/`WinRunner::new_with` call) and keeps the
/// clones here so [`LiveRunner::set_env`]/[`LiveRunner::take_error`] can
/// still write/read them while that logic is live inside the opaque
/// runner. Not needed for [`LiveRunner::Tui`], whose own `TuiRunner::app_mut()`
/// reaches the real field directly.
///
/// Gated exactly like the [`NativeExitPolicy`] import above -- the same
/// three conditions under which a real `LiveRunner::Gtk`/`Mac`/`Win`
/// variant actually exists to carry this alongside it.
#[cfg(any(
    feature = "gtk",
    all(feature = "macos", target_os = "macos", not(feature = "gtk")),
    all(
        feature = "win",
        target_os = "windows",
        not(feature = "gtk"),
        not(feature = "macos")
    ),
    test
))]
struct NativeLiveState {
    env: Rc<Cell<Option<Env>>>,
    pending_error: Rc<RefCell<Option<Error>>>,
}

/// A runner stood in for a real `GtkRunner`/`MacRunner`/`WinRunner` by
/// `#[cfg(test)]` code only, so [`QuiApp::check_not_live`]/[`QuiApp::live_exited`]'s
/// shared state machine can be exercised with a scripted [`StepOutcome`]
/// and no real display -- see this module's test for
/// `check_not_live`/`live_exited` behaving identically for a non-`Tui`
/// [`LiveRunner`] variant. Carries its own [`NativeLiveState`] exactly like
/// a real native variant would, so the same `set_env`/`take_error` paths
/// are covered too.
#[cfg(test)]
struct TestLiveRunner {
    state: NativeLiveState,
    outcome: Cell<StepOutcome>,
}

/// The real terminal- or window-backed runner [`QuiApp::start_tui`]/
/// [`QuiApp::start_native`] moves this app's whole [`NodeAppLogic`] into --
/// see this module's doc's "Live run loop" section for the overall shape.
/// `Gtk`/`Mac`/`Win` each carry a [`NativeLiveState`] alongside the real
/// runner instead of the runner itself, for the reason that type's own doc
/// explains. `Mac` additionally carries the `exit_requested` flag
/// [`quadraui_binding_core::NativeExitPolicy`] sets on any non-`WindowClose`
/// `Reaction::Exit` (see that type's own doc for why only the `macos`
/// feature without `gtk` also enabled needs this). TUI is verified here,
/// on any host, through the black-box `quadraui-node/tests/live_runner.test.ts`
/// suite; a real `Gtk`/`Mac`/`Win` session needs its own backend-specific
/// issue verified on that backend's own capability-lane host (`gtk` on a
/// Linux box with GTK4 installed, `macos`/`win` only on their own
/// platform) -- the same one-backend-per-issue split `CLAUDE.md`'s own doc
/// describes for `quadraui` itself, applied here one level down inside
/// this single crate's own feature table; this crate's own `#[cfg(test)]`
/// `TestLiveRunner` variant covers the shared, backend-neutral state
/// machine without one.
enum LiveRunner {
    /// A live terminal takeover via [`TuiRunner`] -- [`QuiApp::start_tui`].
    /// `Box`ed because `TuiRunner<NodeAppLogic>` is far larger than every
    /// other variant (a `gtk`-only build would otherwise size the whole
    /// enum -- and every `Option<LiveRunner>`/match on it -- to this one
    /// variant's footprint for no benefit to the variants that are
    /// actually small).
    Tui(Box<TuiRunner<AppHost>>),
    /// A live GTK window -- [`QuiApp::start_native`]. Takes priority over
    /// `Mac`/`Win` when more than one native feature is enabled, mirroring
    /// `quadraui-py`'s own `run_native` priority.
    #[cfg(feature = "gtk")]
    Gtk(quadraui::gtk::GtkRunner, NativeLiveState),
    /// A live AppKit window -- [`QuiApp::start_native`]. Only ever
    /// constructed when also built for a macOS `target_os` and `gtk` is
    /// not also enabled -- see `start_native`'s own doc for the arm that
    /// covers every other combination of the `macos` feature.
    #[cfg(all(feature = "macos", target_os = "macos", not(feature = "gtk")))]
    Mac(quadraui::macos::MacRunner, NativeLiveState, Rc<Cell<bool>>),
    /// A live Win32 window -- [`QuiApp::start_native`]. Only ever
    /// constructed when also built for a Windows `target_os` and neither
    /// `gtk` nor `macos` is also enabled -- mirrors `Mac`'s own doc.
    #[cfg(all(
        feature = "win",
        target_os = "windows",
        not(feature = "gtk"),
        not(feature = "macos")
    ))]
    Win(
        quadraui::win::WinRunner<NativeExitPolicy<AppHost>>,
        NativeLiveState,
    ),
    /// Stands in for a real native variant in this module's own tests --
    /// see [`TestLiveRunner`]'s own doc.
    #[cfg(test)]
    Test(TestLiveRunner),
}

impl LiveRunner {
    /// Writes `env` into whichever cell [`NodeAppLogic::render`]/`handle`/
    /// `tick` will read it back from -- [`TuiRunner::app_mut`]'s real
    /// `env` field for [`LiveRunner::Tui`] (the napi-rs analog of
    /// [`TuiDriver::app_mut`] for a live runner instead of the headless
    /// driver), or the [`NativeLiveState`] side channel for every other
    /// variant, needed for the same reason [`QuiApp::guarded`] stashes its
    /// live `Env` before running its body.
    fn set_env(&mut self, env: Env) {
        match self {
            LiveRunner::Tui(runner) => runner.app_mut().logic_mut().env.set(Some(env)),
            #[cfg(feature = "gtk")]
            LiveRunner::Gtk(_, state) => state.env.set(Some(env)),
            #[cfg(all(feature = "macos", target_os = "macos", not(feature = "gtk")))]
            LiveRunner::Mac(_, state, _) => state.env.set(Some(env)),
            #[cfg(all(
                feature = "win",
                target_os = "windows",
                not(feature = "gtk"),
                not(feature = "macos")
            ))]
            LiveRunner::Win(_, state) => state.env.set(Some(env)),
            #[cfg(test)]
            LiveRunner::Test(test) => test.state.env.set(Some(env)),
        }
    }

    /// One non-blocking pass through whichever runner this variant wraps.
    /// Never blocks, mirroring every backend's own non-blocking `step()`.
    /// `Mac` folds its own `exit_requested` flag into the returned
    /// [`StepOutcome`] right here, so [`QuiApp::step_once`]'s own
    /// [`StepOutcome::Exited`] handling covers it without needing a second,
    /// variant-specific check of its own.
    fn step(&mut self) -> io::Result<StepOutcome> {
        match self {
            LiveRunner::Tui(runner) => runner.step(),
            #[cfg(feature = "gtk")]
            LiveRunner::Gtk(runner, _) => Ok(runner.step()),
            #[cfg(all(feature = "macos", target_os = "macos", not(feature = "gtk")))]
            LiveRunner::Mac(runner, _, exit_requested) => {
                let outcome = runner.step();
                Ok(if exit_requested.get() {
                    StepOutcome::Exited
                } else {
                    outcome
                })
            }
            #[cfg(all(
                feature = "win",
                target_os = "windows",
                not(feature = "gtk"),
                not(feature = "macos")
            ))]
            LiveRunner::Win(runner, _) => runner
                .step()
                .map_err(|err| io::Error::other(err.to_string())),
            #[cfg(test)]
            LiveRunner::Test(test) => Ok(test.outcome.get()),
        }
    }

    /// Takes and re-raises any error a registered callback recorded during
    /// the [`Self::step`] pass that just ran -- [`take_pending_error`]'s
    /// own [`NodeAppLogic::pending_error`] field for [`LiveRunner::Tui`],
    /// or the [`NativeLiveState`] side channel's clone of the same cell for
    /// every other variant.
    fn take_error(&mut self) -> Result<()> {
        match self {
            LiveRunner::Tui(runner) => take_pending_error(runner.app_mut().logic_mut()),
            #[cfg(feature = "gtk")]
            LiveRunner::Gtk(_, state) => take_pending_error_cell(&state.pending_error),
            #[cfg(all(feature = "macos", target_os = "macos", not(feature = "gtk")))]
            LiveRunner::Mac(_, state, _) => take_pending_error_cell(&state.pending_error),
            #[cfg(all(
                feature = "win",
                target_os = "windows",
                not(feature = "gtk"),
                not(feature = "macos")
            ))]
            LiveRunner::Win(_, state) => take_pending_error_cell(&state.pending_error),
            #[cfg(test)]
            LiveRunner::Test(test) => take_pending_error_cell(&test.state.pending_error),
        }
    }
}

/// Called by [`QuiApp::stop_live`] right before it drops `live` -- gives a
/// live [`LiveRunner::Gtk`] session a chance to tear its window down
/// first, since `GtkRunner` has no `Drop` impl of its own to do that (see
/// that type's own doc). A no-op for every other variant: `TuiRunner`
/// restores the terminal on `Drop` already, and neither `MacRunner` nor
/// `WinRunner` expose a comparable `request_exit()` to call here.
fn request_exit_before_drop(live: &mut LiveRunner) {
    #[cfg(feature = "gtk")]
    {
        if let LiveRunner::Gtk(runner, _) = live {
            runner.request_exit();
            let _ = runner.step();
        }
    }
    #[cfg(not(feature = "gtk"))]
    {
        let _ = live;
    }
}

/// The [`AppLogic`] a [`QuiApp`] drives: a thin napi-rs leaf around
/// [`BindingHost`] (its per-kind widget map and the backend-settings replay
/// store -- see that type's own doc), the
/// [`InteractionEngine`] every binding's `AppLogic` holds alongside it, and
/// the registered-callback bridge below -- the napi-rs analog of
/// `quadraui-py`'s `PyAppLogic`.
#[derive(Default)]
struct NodeAppLogic {
    /// The host-side slot/replay state this binding is a thin napi-rs leaf
    /// over -- see [`BindingHost`]'s own doc.
    host: BindingHost,
    /// The language-neutral `event -> hit -> semantic` orchestration engine
    /// this binding is a thin napi-rs leaf over -- see
    /// `quadraui_binding_core::engine`'s module doc. [`AppLogic::render`]
    /// feeds it this frame's painted hits via [`InteractionEngine::set_hits`];
    /// [`AppLogic::handle`] forwards dispatch to it via a [`NodeEventSink`]
    /// that bridges back into [`Self::handler`].
    engine: InteractionEngine,
    /// Registered via `QuiApp::setHandler`; called with the JS-converted
    /// event payload for every dispatched [`UiEvent`].
    handler: Option<NodeCallback>,
    /// Registered via `QuiApp::setTickHandler`; called with no meaningful
    /// argument whenever the runner advances with no event queued.
    on_tick: Option<NodeCallback>,
    /// Registered via `QuiApp::setRender`; called with no meaningful
    /// argument once per frame and expected to return a plain object
    /// decodable via [`quadraui_binding_core::decode_render_output`] (the
    /// same flat-vs-tree shape every binding's render callback returns).
    /// When set, this overrides
    /// [`Self::host`]'s static slots for every render.
    render_callback: Option<NodeCallback>,
    /// Set by [`AppLogic::handle`]/[`AppLogic::tick`]/[`AppLogic::render`]
    /// when the JS callback they invoke raises, or when this binding's own
    /// JS-value conversion fails. `step_once` takes this and re-raises it
    /// out of `step`/`run` instead of letting it vanish at the `AppLogic`
    /// boundary -- mirrors `quadraui-py`'s own `pending_error` field; see
    /// [`record_error`] for the first-error-wins policy every write goes
    /// through.
    pending_error: Rc<RefCell<Option<Error>>>,
    /// Actions a [`QuiAppActions`] method queued (typically called from
    /// inside the registered event handler, mid-dispatch) and not yet
    /// applied. Drained by [`flush_deferred_actions`] right after the
    /// dispatch that queued them finishes -- mirrors `quadraui-py`'s own
    /// `deferred_actions` field; see that function's doc for why a queued
    /// action must be applied as a direct Rust call rather than through
    /// another `QuiApp` method call.
    deferred_actions: Rc<RefCell<VecDeque<DeferredAction>>>,
    /// File/folder dialogs a [`QuiAppActions`] method queued (same calling
    /// convention as [`Self::deferred_actions`]) and not yet opened.
    /// Drained by [`flush_deferred_dialogs`] right after
    /// [`Self::deferred_actions`] itself, against the same live `backend`.
    /// Kept as its own queue, distinct from [`Self::deferred_actions`]
    /// (whose [`DeferredAction`] vocabulary is shared with `quadraui-py`
    /// through `quadraui-binding-core`), because a dialog -- unlike every
    /// other deferred action -- must hand a result back to script code
    /// once it resolves, which only this napi-rs leaf's own
    /// [`NodeCallback`] can do.
    deferred_dialogs: Rc<RefCell<VecDeque<DeferredDialog>>>,
    /// The live `Env` for whichever `QuiApp` method call is currently
    /// driving this app, set by [`QuiApp::guarded`] right before it steps
    /// into the driver and read back out by [`Self::handle`]/[`Self::tick`]/
    /// [`Self::render`] to call a registered callback. `Env` is `Copy` (a
    /// bare pointer wrapper) and this cell is only ever read from inside
    /// the same synchronous call that just set it, so a value left over
    /// from an earlier, already-returned call is simply overwritten before
    /// its next use and never read in between -- nothing here keeps an
    /// N-API `Env` alive past the native call that handed it out.
    ///
    /// `Rc`-wrapped, like [`Self::pending_error`], rather than a bare
    /// `Cell`: `GtkRunner`/`MacRunner`/`WinRunner` expose no `app_mut()`
    /// seam once this whole `NodeAppLogic` has moved into one (unlike
    /// `TuiRunner`, whose own `app_mut()` still reaches this field
    /// directly) -- see [`NativeLiveState`]'s own doc for how `startNative`
    /// keeps writing into this cell from outside regardless.
    env: Rc<Cell<Option<Env>>>,
    /// Captured by [`Self::setup`] off the live `backend` every runner
    /// hands it exactly once, synchronously, before returning
    /// (`TuiRunner::new`/`GtkRunner::new_with`/`MacRunner::new_with`/
    /// `win::run::run` all call `app.setup(&mut backend)` before this
    /// whole `NodeAppLogic` moves anywhere else). `TuiRunner`/`GtkRunner`
    /// expose their own post-construction `.waker()`/`Backend::waker()`
    /// accessor `QuiApp::start_tui`/`start_native`'s `gtk` arm reads
    /// instead and never touch this field; `MacRunner` exposes no such
    /// accessor once the `AppLogic` has moved in (see `start_native`'s own
    /// doc), so this is the only window in which anything outside the
    /// runner can still get at this session's waker -- `start_native`'s
    /// `macos` arm clones this `Rc` before `MacRunner::new_with` moves the
    /// rest of this struct, then `take()`s it right after that call
    /// returns.
    captured_waker: CapturedWaker,
    /// Invoked with each `ShellEvent` the shell chrome reports. Only ever
    /// fires for an app built with [`QuiApp::with_shell`].
    on_shell_event: Option<NodeCallback>,
    /// Renders the sidebar panel's tree under shell chrome.
    sidebar_callback: Option<NodeCallback>,
    /// Renders the shell's title-bar tree under shell chrome.
    title_bar_callback: Option<NodeCallback>,
    /// Renders the shell's status-bar tree under shell chrome.
    status_bar_callback: Option<NodeCallback>,
    /// Shell changes the app asked for, applied by the shell after the next
    /// event or tick; shared with the [`QuiShellControl`] handle.
    shell_requests: Rc<RefCell<ShellRequests>>,
    /// Renders the active bottom-panel tab's tree under shell chrome.
    bottom_panel_callback: Option<NodeCallback>,
    /// Invoked with each `BottomPanelEvent` the shell's bottom panel reports.
    on_bottom_panel_event: Option<NodeCallback>,
    /// This app's own last-known viewport size, shared with every
    /// [`QuiAppActions`] handle [`QuiApp::actions`] has ever returned --
    /// see [`ViewportCache`]'s own doc for who keeps it current and when.
    viewport_cache: ViewportCache,
}

/// What a [`QuiApp`]'s driver runs: the plain app, or the same app inside
/// shell chrome (activity bar, side panels, bottom panel) with its render
/// callback painted into the shell's main content area. Every
/// registered-callback, engine and queue field lives on the one
/// [`NodeAppLogic`] either way, reached through [`Self::logic`]/
/// [`Self::logic_mut`].
enum AppHost {
    Plain(Box<NodeAppLogic>),
    Shell(Box<dyn ShellHost>),
}

impl Default for AppHost {
    fn default() -> Self {
        AppHost::Plain(Box::default())
    }
}

impl AppHost {
    fn logic(&self) -> &NodeAppLogic {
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

    fn logic_mut(&mut self) -> &mut NodeAppLogic {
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

/// Rects, under shell chrome, that get their own node tree besides the main
/// content.
#[derive(Default)]
struct ExtraRegions {
    sidebar: Option<Rect>,
    bottom_panel: Option<Rect>,
    title_bar: Option<Rect>,
    status_bar: Option<Rect>,
}

/// The [`ShellApp`] a shell-chrome [`QuiApp`] wraps: it paints the app's
/// render callback into the shell's main content bounds, and forwards every
/// event the chrome does not consume to the app's own handler.
struct ShellContent(NodeAppLogic);

impl ShellContent {
    /// Calls `callback` with `event` converted to a JS value, recording any
    /// failure as the session's pending error.
    fn emit<T: Serialize>(
        &self,
        pick: impl FnOnce(&NodeAppLogic) -> Option<&NodeCallback>,
        event: &T,
    ) {
        let (Some(callback), Some(env)) = (pick(&self.0), self.0.env.get()) else {
            return;
        };
        let payload: Unknown<'static> = match env.to_js_value(event) {
            Ok(value) => value,
            Err(err) => return record_error(&self.0.pending_error, err),
        };
        match callback.borrow_back(&env) {
            Ok(func) => {
                if let Err(err) = func.call(payload) {
                    record_error(&self.0.pending_error, err);
                }
            }
            Err(err) => record_error(&self.0.pending_error, err),
        }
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
        self.emit(|l| l.on_shell_event.as_ref(), event);
    }

    fn on_bottom_panel_event(&mut self, event: &BottomPanelEvent) {
        self.emit(|l| l.on_bottom_panel_event.as_ref(), event);
    }
}

impl NodeAppLogic {
    /// Replaces [`Self::engine`]'s retained drag-role table
    /// ([`InteractionEngine::set_drag_roles`]) from whatever
    /// `draggable`/`drop_target`/`drag_payload_kind` keys this render's
    /// decode(s) have recorded against [`Self::host`]'s
    /// [`BindingHost::wire_diagnostics`] so far -- called once per
    /// [`Self::render_in`] pass, alongside every [`render_overlays`]/
    /// [`finish_tree_frame`] call the same way [`InteractionEngine::set_hits`]
    /// is, per [`InteractionEngine::set_drag_roles`]'s own doc.
    fn sync_drag_roles(&self) {
        self.engine.set_drag_roles(drag_roles_by_widget_id(
            &self.host.wire_diagnostics.drag_roles(),
        ));
    }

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
            self.sync_drag_roles();
            render_overlays(&self.engine, backend, hits);
            return;
        };
        let Some(env) = self.env.get() else {
            // No live `Env` for this render pass -- every `QuiApp` method
            // that can trigger one sets it first (see `Self::env`'s doc),
            // so this is unreached in practice; treated the same as
            // `render_output_from_callback`'s own failure path (skip
            // painting this frame) rather than panicking with no caller
            // around to catch it.
            self.sync_drag_roles();
            render_overlays(&self.engine, backend, hits);
            return;
        };
        // The theme every `"class"` key in this frame's tree resolves its
        // built-in sets against -- read once, before the callback runs, so
        // every node in the tree resolves against the same palette.
        let theme = backend.theme();
        let styles = StyleContext::new(&self.host.style_sets, &theme);
        // Installs `env`/`pending_error` into `CURRENT_SCRIPT_ENV` for the
        // whole rest of this render, not just the callback call below --
        // `paint_layout` below calls back into any `defineWidget` this
        // callback registered, well after it has already returned. See
        // the "Script widgets" module section's own doc.
        let _script_scope = ScriptEnvScope::enter(env, self.pending_error.clone());
        // Installs a fresh `RenderCtx` over `backend` for the span of the
        // callback call below, so `getCurrentCtx()` (and whatever the
        // `App` wrapper forwards positionally) answers from the live
        // backend painting this exact frame -- see the `RenderCtx` module
        // section's own doc. Dropped (invalidating the `RenderCtx`) right
        // after the callback returns, before `backend` is used again below
        // to actually paint this frame -- `RenderCtxScope`'s own doc
        // explains why this must happen before, not after, that reuse.
        let ctx_scope = RenderCtxScope::enter(&mut *backend);
        let render_result = render_output_from_callback(
            env,
            callback,
            &self.pending_error,
            styles,
            &self.host.wire_diagnostics,
        );
        drop(ctx_scope);
        // `App.showDialog`/`App.showPopover`'s own re-walk of its content,
        // queued by the callback just above (via
        // `QuiAppActions::setLayoutDialogContent`/`setPopoverContent`)
        // every render while the dialog stays open, applied here -- not
        // left for `flush_deferred_actions`'s own post-dispatch drain --
        // so the overlay this same frame's `render_overlays` call paints
        // below is never a frame stale. See
        // `apply_pending_layout_dialog_content`'s own doc.
        if let Err(err) = apply_pending_layout_dialog_content(
            &self.deferred_actions,
            &self.engine,
            &self.host,
            &theme,
            "showDialog/showPopover",
        ) {
            record_error(&self.pending_error, deferred_error_to_napi(err));
        }
        let mut leaf_tooltips = HashMap::new();
        // The shell regions' trees are produced after the main
        // view (their wire is staged during its render) and painted before
        // it, so the main content's overlays land on top.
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
                env,
                extra_callback,
                &self.pending_error,
                styles,
                &self.host.wire_diagnostics,
            );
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
                self.sync_drag_roles();
                finish_tree_frame(&self.engine, &self.host, backend, hits, leaf_tooltips);
                return;
            }
            None => {}
        }
        self.sync_drag_roles();
        render_overlays(&self.engine, backend, hits);
    }

    /// Drives [`Self::host`]'s hover-tooltip tracker for this dispatch —
    /// [`BindingHost::drive_hover_tooltip`] fed [`BindingHost::now_ms`]'s
    /// own real wall clock, or a test-pinned value once
    /// `QuiApp.setTestClockMs` has set [`BindingHost::test_clock_ms`] (see
    /// that field's own doc), and [`Self::host`]'s own
    /// `style.tooltip_delay_ms`/`tooltip_auto_dismiss_ms` (or the
    /// behaviour-preserving defaults when no style has been set) —
    /// mirrors `quadraui-py`'s own `PyAppLogic::drive_hover_tooltip`,
    /// including forwarding `backend` so the pending/auto-dismiss wake
    /// reaches `backend.request_frame_in` directly rather than only
    /// through the returned [`Reaction`].
    /// Called from both [`AppLogic::handle`] (so a hover change is
    /// noticed the same frame) and [`AppLogic::tick`] (so the delay still
    /// elapses with the pointer held still and no further event
    /// arriving).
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

    /// Refreshes [`Self::viewport_cache`] from `backend`'s own
    /// [`Backend::viewport`] -- see [`ViewportCache`]'s own doc for the
    /// full set of call sites this feeds.
    fn cache_viewport_from(&self, backend: &dyn Backend) {
        let vp = backend.viewport();
        self.viewport_cache.set((vp.width, vp.height, vp.scale));
    }
}

impl WindowCloseHandling for NodeAppLogic {
    fn has_window_close_handler(&self) -> bool {
        self.handler.is_some()
    }
}

// ─── Render context for script widgets ──────────────────────────
//
// A Rust widget's own `Backend::draw_*`/`*_layout` gets real text
// measurement, cell-grid-vs-pixel surface facts and the live theme/style
// straight from its `&mut dyn Backend` parameter. A JS/TS `render`/`view`
// callback has no such parameter -- `NodeAppLogic::render` invokes it with
// no meaningful argument (the same zero-argument contract every existing
// script already relies on). [`RenderCtx`] is the seam that gives a
// callback the same capabilities anyway, without changing that contract:
// [`NodeAppLogic::render`] builds one fresh each frame a render callback
// runs, stashes it in [`CURRENT_RENDER_CTX`] for the span of that one call,
// and clears it again immediately after -- [`get_current_ctx`] (exposed as
// `getCurrentCtx()`) is how a callback running on this thread reaches it;
// `quadraui-node/js/app/runtime.ts`'s `App` forwards the same values to the
// script's own `view(ctx)` positionally (a plain JS function tolerates an
// extra argument it never declared, so no arity detection is needed the way
// `quadraui-py`'s own `App` wrapper needs one), which is the "ctx object
// passed to render" shape a script-widget render context needs; a script
// using the native `QuiApp.setRender`/`QuiApp.render` entry point directly
// (bypassing the `App` wrapper) calls `getCurrentCtx()` itself instead.
//
// `measureText`/`lineHeight`/`charWidth` are the one part of this that must
// stay live for the real duration of the call -- they ask the actual
// backend painting this frame, not a cached number -- so [`RenderCtx`]
// holds a raw pointer to it rather than a snapshot, guarded by
// [`RenderCtx::backend`]'s own `None` sentinel so a script that keeps the
// object past its one valid frame (stashed in a module-level variable, say)
// gets `StaleRenderCtxError` instead of a dangling dereference.
// `themeToken`/`styleToken`/`cellGrid`/`scale` have no such liveness need --
// `Theme`/`Style` are `Copy`, so [`RenderCtx`] just snapshots them once at
// construction and answers from that snapshot for as long as the object
// itself survives. [`RenderCtx`] derives `Clone` so [`get_current_ctx`] can
// hand out its own independent napi-wrapped JS object on every call rather
// than needing a `Reference<RenderCtx>` kept alive across calls -- every
// clone shares the same backing `Rc<Cell<_>>`, so staleness and the live
// backend answers stay identical across every clone outstanding at once,
// even though each is its own distinct JS object (unlike `quadraui-py`'s
// `current_ctx()`, which hands back the exact same `Py<RenderCtx>` --
// nothing here depends on JS object identity, only on the shared liveness
// cell and the snapshotted fields).

thread_local! {
    /// Set by [`RenderCtxScope::enter`] for the duration of one
    /// [`NodeAppLogic::render`] call, read back by [`get_current_ctx`]. A
    /// plain `thread_local!` is correct here, not a global: `QuiApp` is
    /// pinned to the one JS thread that created it, so every render this
    /// app ever drives -- headless, `startTui`, or `startNative` -- happens
    /// on that same thread.
    static CURRENT_RENDER_CTX: RefCell<Option<RenderCtx>> = const { RefCell::new(None) };
}

/// The [`RenderCtx`] for whichever `render`/`view` callback is currently
/// executing on this thread, or `None` outside of one -- including from a
/// tick/event-handler callback, which paints no frame of its own, and from
/// any call before the first render. See the module section's own doc for
/// who calls this and why.
///
/// `#[cfg_attr(test, allow(dead_code))]`: napi-rs's own module-export
/// registration for a free `#[napi]` function only exists for a real cdylib
/// load, not the plain `rlib` `cargo test` compiles, so this function is
/// genuinely unreferenced from Rust in that configuration -- same story as
/// [`app_path`]'s own doc.
#[cfg_attr(test, allow(dead_code))]
#[napi(js_name = "getCurrentCtx")]
pub fn get_current_ctx() -> Option<RenderCtx> {
    CURRENT_RENDER_CTX.with(|cell| cell.borrow().clone())
}

/// Render-time capabilities a script `render`/`view` callback needs from
/// the live backend painting this frame -- real text measurement,
/// cell-grid-vs-pixel surface facts, and read-only theme/style token lookup
/// by name -- mirroring what a Rust widget already gets through its own
/// `&mut dyn Backend` parameter. See the module section's own doc for the
/// full contract and why `measureText`/`lineHeight`/`charWidth` alone need
/// [`Self::backend`]'s liveness guard.
#[napi]
#[derive(Clone)]
pub struct RenderCtx {
    /// `Some` for exactly the duration of the render call that constructed
    /// this -- cleared by [`RenderCtxScope`]'s `Drop` right after the
    /// callback returns (even if it threw). The shared `Rc<Cell<_>>`
    /// (rather than a plain field) is what lets that `Drop` reach in and
    /// invalidate every clone of this `RenderCtx` at once, even though JS
    /// may still be holding its own reference to one or more of the
    /// JS-wrapped objects [`get_current_ctx`]/[`RenderCtxScope::enter`]
    /// handed out.
    ///
    /// # Safety
    ///
    /// While `Some`, the pointer is valid for the lifetime of the
    /// `&mut dyn Backend` [`NodeAppLogic::render`] was called with --
    /// [`RenderCtxScope::enter`] derives it from exactly that reference and
    /// nothing but that same scope's `Drop` ever clears it, so no access
    /// through [`Self::with_backend`] ever happens once the reference it
    /// came from could have gone out of scope.
    backend: Rc<Cell<Option<*mut dyn Backend>>>,
    theme: quadraui::Theme,
    style: quadraui::Style,
    cell_grid: bool,
    scale: f32,
}

impl RenderCtx {
    /// Runs `body` against the live backend if [`Self::backend`] is still
    /// `Some`, else raises `StaleRenderCtxError` naming the calling method
    /// (`what`).
    fn with_backend<T>(&self, what: &str, body: impl FnOnce(&dyn Backend) -> T) -> Result<T> {
        match self.backend.get() {
            // SAFETY: see `Self::backend`'s own doc.
            Some(ptr) => Ok(body(unsafe { &*ptr })),
            None => Err(stale_render_ctx_error(format!(
                "{what}: this RenderCtx is only valid for the duration of the render call that \
                 created it"
            ))),
        }
    }
}

#[napi]
impl RenderCtx {
    /// Real `[width, height]`, in the live backend's native units, of
    /// `text` rendered in `role`'s font -- [`Backend::measure_text`]. `role`
    /// is `"chrome"` (the default) or `"editor"`; on TUI this returns the
    /// same cell-count width (height always `1.0`) for either. Raises
    /// `InvalidFontRoleError` for any other `role` value, or
    /// `StaleRenderCtxError` if called after the render call that handed
    /// out this `RenderCtx` has already returned.
    #[napi(js_name = "measureText")]
    pub fn measure_text(&self, text: String, role: Option<String>) -> Result<(f64, f64)> {
        let role = font_role(role.as_deref().unwrap_or("chrome"))
            .map_err(|err| invalid_font_role_error(format!("measureText: {err}")))?;
        self.with_backend("measureText", |backend| {
            let (w, h) = backend.measure_text(&text, role);
            (w as f64, h as f64)
        })
    }

    /// Height of one standard text row, in the live backend's native units
    /// -- [`Backend::line_height`].
    #[napi(js_name = "lineHeight")]
    pub fn line_height(&self) -> Result<f64> {
        self.with_backend("lineHeight", |backend| backend.line_height() as f64)
    }

    /// Approximate monospace character width, in the live backend's native
    /// units -- [`Backend::char_width`].
    #[napi(js_name = "charWidth")]
    pub fn char_width(&self) -> Result<f64> {
        self.with_backend("charWidth", |backend| backend.char_width() as f64)
    }

    /// Whether the live backend's native unit is a whole terminal cell
    /// (`true` on TUI) rather than a sub-cell pixel/DIP (`false` on every
    /// pixel backend) -- [`Backend::cell_grid`]. A snapshot taken when this
    /// `RenderCtx` was constructed, not a live backend call -- safe to read
    /// even after the render call that handed out this `RenderCtx` has
    /// returned.
    #[napi(js_name = "cellGrid")]
    pub fn cell_grid(&self) -> bool {
        self.cell_grid
    }

    /// The live backend's DPI scale -- [`quadraui::Viewport::scale`]'s
    /// value as of this `RenderCtx`'s construction. `1.0` on TUI and on an
    /// unscaled pixel display. A snapshot, like [`Self::cell_grid`].
    #[napi]
    pub fn scale(&self) -> f64 {
        self.scale as f64
    }

    /// Looks up colour role `name` (one of [`quadraui::Theme`]'s own field
    /// names -- `"background"`, `"accent_fg"`, `"selected_bg"`, ...) on the
    /// theme active when this `RenderCtx` was constructed, as a
    /// `{"r":.., "g":.., "b":.., "a":..}` object, or `null` if `name` isn't
    /// a real field. A snapshot, like [`Self::cell_grid`] -- reads the same
    /// value all frame no matter how many times it's called.
    ///
    /// This is how a descriptor whose colour fields are literal `Color`
    /// values -- e.g. [`quadraui::StatusBarSegment`]'s `fg`/`bg` -- follows
    /// the active theme from JS: resolve the field it wants (say
    /// `themeToken("foreground")`) into that `{r,g,b,a}` object and assign
    /// it straight to `fg`/`bg` inside the `view`/`statusBarView` callback
    /// that builds the bar, which reruns every frame with a fresh
    /// `RenderCtx`.
    #[napi(js_name = "themeToken")]
    pub fn theme_token(&self, name: String) -> Option<serde_json::Value> {
        quadraui_binding_core::theme_token(&self.theme, &name)
    }

    /// Looks up geometry token `name` (one of [`quadraui::Style`]'s own
    /// field names -- `"focus_ring_width"`, `"padding"`, `"corner_radius"`,
    /// ...) on the style active when this `RenderCtx` was constructed, or
    /// `null` if `name` isn't a real field. A snapshot, like
    /// [`Self::theme_token`].
    #[napi(js_name = "styleToken")]
    pub fn style_token(&self, name: String) -> Option<serde_json::Value> {
        quadraui_binding_core::style_token(&self.style, &name)
    }
}

/// Builds a fresh [`RenderCtx`] over `backend` and installs it into
/// [`CURRENT_RENDER_CTX`] for as long as this guard lives, restoring
/// whatever was there before (always `None` in practice -- renders never
/// nest) and invalidating the `RenderCtx`'s own backend pointer on `Drop`,
/// which runs even if the render callback in between panicked or threw --
/// so a script that stashes the `RenderCtx` it was handed into a
/// module-level variable and calls a method on it later gets a clean
/// `StaleRenderCtxError` instead of a dangling `&mut dyn Backend`
/// dereference.
struct RenderCtxScope {
    backend: Rc<Cell<Option<*mut dyn Backend>>>,
    previous: Option<RenderCtx>,
}

impl RenderCtxScope {
    fn enter(backend: &mut dyn Backend) -> Self {
        let theme = backend.theme();
        let style = backend.style();
        let cell_grid = backend.cell_grid();
        let scale = backend.viewport().scale;
        // SAFETY: `backend`'s real lifetime is this call's own stack frame,
        // shorter than the `'static` `RenderCtx`'s field type requires
        // (`Cell<T>` is invariant, so an ordinary `as`/unsizing cast of a
        // shorter-lived reference is rejected outright). This `transmute`
        // erases that lifetime rather than asserting it, which is exactly
        // why `RenderCtxScope::drop` below must clear this cell before this
        // function returns and `backend` goes out of scope -- see
        // `RenderCtx::backend`'s own doc for the invariant that keeps the
        // erasure sound.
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
        };
        let previous = CURRENT_RENDER_CTX.with(|cell| cell.borrow_mut().replace(ctx));
        Self {
            backend: backend_cell,
            previous,
        }
    }
}

impl Drop for RenderCtxScope {
    fn drop(&mut self) {
        self.backend.set(None);
        CURRENT_RENDER_CTX.with(|cell| *cell.borrow_mut() = self.previous.take());
    }
}

// ─── Script widgets (`defineWidget`) ────────────────────────────────────
//
// `quadraui-node/js/app/widget.ts`'s `defineWidget({measure, paint, onEvent,
// a11y})` wraps a `ScriptedPrimitive<NodeScriptWidget>` (`quadraui_binding_core::scripted`)
// around four plain JS callbacks, the same seam `quadraui-py`'s own
// `quadraui.app.widget.Widget` wraps `PyScriptWidget` around. Unlike that
// binding, this one leans on the *other* half of the seam
// `quadraui_binding_core::scripted` offers: `register_scripted_widget`
// plus a `"scripted_widget"` wire leaf (`{"id": .., "props": ..}`, decoded
// through core's runtime kind registry), rather than decoding an empty
// `Canvas` placeholder and splicing a fresh primitive in after the fact.
// `js/app/widget.ts`'s `build(resolvedId, ...)` calls
// [`register_scripted_widget`] (this module's own napi export, aliased
// above as `core_register_scripted_widget` to avoid colliding with the
// name) synchronously, from inside the very `render`/`handle` callback
// this module is already running when that `build` call happens -- so the
// registration is always in place in `quadraui_binding_core::scripted`'s
// own thread-local registry before `decode_render_output_with_styles`
// (called right after the callback returns) decodes that leaf.
//
// **Why no `props`/`state` marshaling.** `quadraui-py`'s `PyScriptWidget`
// converts `ScriptedPrimitive`'s own `props`/`state` fields to/from Python
// on every call, because a *fresh* Python `Widget` instance is built every
// `view()` call and needs those values handed back in. `NodeScriptWidget`
// skips that entirely: `js/app/widget.ts`'s four wrapper closures already
// close over this frame's `props` (and, for `onEvent`, the same state
// object `App`'s own component-state keying thread back in next render --
// see that module's own doc) directly, so the `props`/`state` arguments
// this trait's methods receive go unused. Nothing ever calls
// [`ScriptedPrimitive::set_props`]/`set_state` for a Node-registered
// widget as a result -- harmless, since nothing here ever reads them
// back either.
//
// **Env liveness.** [`ScriptWidget`]'s methods take no `Env` -- they are
// called from deep inside [`paint_layout`]/[`InteractionEngine::handle`],
// well after the render/handle callback that registered this frame's
// widget has already returned. [`ScriptEnvScope`] (mirroring
// [`RenderCtxScope`] just above) stashes the live `Env` plus this app's
// `pending_error` cell in [`CURRENT_SCRIPT_ENV`] for the whole span of
// [`NodeAppLogic::render`]/[`NodeAppLogic::handle`] -- not just the
// callback's own call, the way [`RenderCtxScope`] is scoped -- since
// `paint_layout`'s own script-widget calls happen after the callback
// returns but still within the same `render`.

thread_local! {
    /// Set by [`ScriptEnvScope::enter`] for the span of one
    /// [`NodeAppLogic::render`]/[`NodeAppLogic::handle`] call. See the
    /// module section's own doc; a plain `thread_local!` is correct for
    /// the same reason [`CURRENT_RENDER_CTX`]'s own doc gives.
    static CURRENT_SCRIPT_ENV: RefCell<Option<ScriptEnvContext>> = const { RefCell::new(None) };
}

/// What a [`NodeScriptWidget`] call needs that its own [`ScriptWidget`]
/// trait methods don't receive as an argument: a live `Env` to call back
/// into JS with, and this app's `pending_error` cell to record a failure
/// into.
#[derive(Clone)]
struct ScriptEnvContext {
    env: Env,
    pending_error: Rc<RefCell<Option<Error>>>,
}

/// Returns the [`ScriptEnvContext`] [`ScriptEnvScope::enter`] installed for
/// the currently-running `render`/`handle` call on this thread, or `None`
/// outside of one -- including a [`register_scripted_widget`] call made
/// anywhere but synchronously inside a render callback, which is always a
/// caller mistake (see that function's own doc).
fn current_script_env() -> Option<ScriptEnvContext> {
    CURRENT_SCRIPT_ENV.with(|cell| cell.borrow().clone())
}

/// Installs `env`/`pending_error` into [`CURRENT_SCRIPT_ENV`] for as long
/// as this guard lives, restoring whatever was there before (always `None`
/// in practice -- a render/handle call never nests another one on the same
/// thread).
struct ScriptEnvScope {
    previous: Option<ScriptEnvContext>,
}

impl ScriptEnvScope {
    fn enter(env: Env, pending_error: Rc<RefCell<Option<Error>>>) -> Self {
        let previous = CURRENT_SCRIPT_ENV.with(|cell| {
            cell.borrow_mut()
                .replace(ScriptEnvContext { env, pending_error })
        });
        Self { previous }
    }
}

impl Drop for ScriptEnvScope {
    fn drop(&mut self) {
        CURRENT_SCRIPT_ENV.with(|cell| *cell.borrow_mut() = self.previous.take());
    }
}

/// `measure`'s wire answer, decoded from whatever plain object a script's
/// `measure` returns -- mirrors `quadraui-py`'s own `ScriptedSizeWire`
/// (neither [`ScriptedSize`] itself has a `Deserialize`; nothing else in
/// `quadraui_binding_core` reads one off a wire).
#[derive(serde::Deserialize, Default)]
struct ScriptedSizeWire {
    #[serde(default)]
    width: f32,
    #[serde(default)]
    height: f32,
}

/// `paint`'s wire answer -- same "no `Deserialize` on the core type"
/// reasoning as [`ScriptedSizeWire`]. `ops`/`regions` reuse
/// [`DrawOp`]/[`CanvasRegion`]'s own `Deserialize` unchanged.
#[derive(serde::Deserialize, Default)]
struct ScriptedPaintWire {
    #[serde(default)]
    ops: Vec<DrawOp>,
    #[serde(default)]
    regions: Vec<CanvasRegion>,
}

/// `a11y`'s wire answer -- mirrors `quadraui-py`'s own `ScriptedA11yWire`.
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

/// The [`ScriptWidget`] impl [`register_scripted_widget`] wraps a
/// `defineWidget` spec's four JS callbacks in -- the napi-rs analog of
/// `quadraui-py`'s `PyScriptWidget`. See the module section's own doc for
/// why `props`/`state` go unused, and why each method reaches
/// [`current_script_env`] rather than taking an `Env` directly.
struct NodeScriptWidget {
    measure: NodeCallback,
    paint: NodeCallback,
    on_event: NodeCallback,
    a11y: NodeCallback,
}

impl NodeScriptWidget {
    /// Runs `body` with the live `Env` [`ScriptEnvScope`] currently has
    /// installed, recording any failure (missing `Env`, the JS call
    /// itself raising, or a malformed return value) into that same
    /// context's `pending_error` and answering `default` instead -- every
    /// [`ScriptWidget`] method here returns a plain value, not a
    /// `Result`, so this is the only place a script failure can go.
    fn with_env<T>(&self, what: &str, default: T, body: impl FnOnce(Env, &str) -> Result<T>) -> T {
        let Some(ctx) = current_script_env() else {
            return default;
        };
        match body(ctx.env, what) {
            Ok(value) => value,
            Err(err) => {
                record_error(&ctx.pending_error, err);
                default
            }
        }
    }
}

impl ScriptWidget for NodeScriptWidget {
    fn measure(&self, ctx: &LayoutCtx, constraints: ScriptedConstraints) -> ScriptedSize {
        self.with_env(
            "script widget measure",
            ScriptedSize::default(),
            |env, what| {
                let payload = serde_json::json!({
                    "ctx": {
                        "lineHeight": ctx.line_height,
                        "charWidth": ctx.char_width,
                        "nerdFontsEnabled": ctx.nerd_fonts_enabled,
                    },
                    "constraints": {
                        "maxWidth": constraints.max_width,
                        "maxHeight": constraints.max_height,
                    },
                });
                let arg = encode_via_json(env, what, &payload)?;
                let func = self.measure.borrow_back(&env)?;
                let result = func.call(arg)?;
                let wire: ScriptedSizeWire = decode_via_json(what, result)?;
                Ok(ScriptedSize {
                    width: wire.width,
                    height: wire.height,
                })
            },
        )
    }

    fn paint(&self, ctx: &LayoutCtx, _props: &ScriptedProps, rect: Rect) -> ScriptedPaint {
        self.with_env(
            "script widget paint",
            ScriptedPaint::default(),
            |env, what| {
                let payload = serde_json::json!({
                    "ctx": {
                        "lineHeight": ctx.line_height,
                        "charWidth": ctx.char_width,
                        "nerdFontsEnabled": ctx.nerd_fonts_enabled,
                    },
                    "rect": {
                        "x": rect.x,
                        "y": rect.y,
                        "width": rect.width,
                        "height": rect.height,
                    },
                });
                let arg = encode_via_json(env, what, &payload)?;
                let func = self.paint.borrow_back(&env)?;
                let result = func.call(arg)?;
                let wire: ScriptedPaintWire = decode_via_json(what, result)?;
                Ok(ScriptedPaint {
                    ops: wire.ops,
                    regions: wire.regions,
                })
            },
        )
    }

    fn on_event(
        &self,
        event: &ScriptedInputEvent,
        _props: &ScriptedProps,
        _state: &ScriptedState,
    ) -> bool {
        self.with_env("script widget onEvent", false, |env, what| {
            let payload = match event {
                ScriptedInputEvent::Canvas(canvas_event) => {
                    serde_json::json!({ "Canvas": canvas_event })
                }
                ScriptedInputEvent::Pointer(pointer) => serde_json::json!({ "Pointer": pointer }),
                ScriptedInputEvent::Wheel(wheel) => serde_json::json!({ "Wheel": wheel }),
                ScriptedInputEvent::Key(key) => serde_json::json!({ "Key": key }),
                // `ScriptedInputEvent` is `#[non_exhaustive]` -- a future
                // variant with no dict shape of its own yet reports as
                // consumed-nothing rather than failing the whole dispatch,
                // same posture as `quadraui-py`'s own `PyScriptWidget::on_event`.
                _ => return Ok(false),
            };
            let arg = encode_via_json(env, what, &payload)?;
            let func = self.on_event.borrow_back(&env)?;
            let result = func.call(arg)?;
            // A non-boolean return (including the common "no explicit
            // `return`" case) narrows to "consumed nothing" rather than
            // raising -- the napi-rs analog of `quadraui-py`'s
            // `result.extract::<bool>(py).unwrap_or(false)`.
            Ok(to_descriptor_value(result)
                .ok()
                .and_then(|v| v.as_bool())
                .unwrap_or(false))
        })
    }

    fn a11y(&self, _props: &ScriptedProps) -> Option<ScriptedA11y> {
        self.with_env("script widget a11y", None, |env, what| {
            let placeholder = env.to_js_value(&JsonValue::Null)?;
            let func = self.a11y.borrow_back(&env)?;
            let result = func.call(placeholder)?;
            if matches!(result.get_type()?, ValueType::Null | ValueType::Undefined) {
                return Ok(None);
            }
            let wire: ScriptedA11yWire = decode_via_json(what, result)?;
            Ok(Some(ScriptedA11y {
                info: wire.info,
                children: wire.children.into_iter().map(Into::into).collect(),
            }))
        })
    }
}

/// Stores one `ChatEvent` the chat reported onto its `chat` descriptor and
/// returns the updated descriptor -- [`quadraui_binding_core::chat_apply`].
/// A module-level function: it needs no live [`QuiApp`], only the two JSON
/// shapes. A `chat` is controlled by its app (it paints exactly the fields it
/// is sent), so the app keeps the descriptor and runs every write-back event
/// through this rather than copying what each event writes.
#[cfg_attr(test, allow(dead_code))]
#[napi(js_name = "chatApply")]
pub fn chat_apply(env: Env, chat: Unknown<'_>, event: Unknown<'_>) -> Result<Unknown<'static>> {
    let chat = to_descriptor_value(chat)
        .map_err(|err| invalid_descriptor_error(format!("chatApply: {err}")))?;
    let event = to_descriptor_value(event)
        .map_err(|err| invalid_descriptor_error(format!("chatApply: {err}")))?;
    let applied = quadraui_binding_core::chat_apply(chat, event)
        .map_err(|err| invalid_descriptor_error(format!("chatApply: {err}")))?;
    encode_via_json(env, "chatApply", &applied)
}

/// Stores one `WorkspaceEvent` the workspace reported onto its `workspace`
/// descriptor and returns `[workspace, followUpEvents]` --
/// [`quadraui_binding_core::workspace_apply`]. `followUpEvents` is every
/// `WorkspaceEvent` the library's own close-neighbour/reorder rules
/// produced, in order (a `Closed` on the active document is followed by
/// the `Activated` for the neighbour it picks) -- a host replays them
/// through the same callbacks it wires to `Workspace`'s `onActivate`/
/// `onClose`/etc. rather than re-deriving what they'd report. A
/// module-level function: it needs no live [`QuiApp`], only the two JSON
/// shapes.
#[cfg_attr(test, allow(dead_code))]
#[napi(js_name = "workspaceApply")]
pub fn workspace_apply(
    env: Env,
    workspace: Unknown<'_>,
    event: Unknown<'_>,
) -> Result<Unknown<'static>> {
    let workspace = to_descriptor_value(workspace)
        .map_err(|err| invalid_descriptor_error(format!("workspaceApply: {err}")))?;
    let event = to_descriptor_value(event)
        .map_err(|err| invalid_descriptor_error(format!("workspaceApply: {err}")))?;
    let (applied, follow_up) = quadraui_binding_core::workspace_apply(workspace, event)
        .map_err(|err| invalid_descriptor_error(format!("workspaceApply: {err}")))?;
    encode_via_json(env, "workspaceApply", &(applied, follow_up))
}

/// Renders `markdown` into a `StyledText` object --
/// [`quadraui_binding_core::markdown_to_styled`]. Headings, bold/italic,
/// inline code, bullet/numbered lists and fenced code blocks all keep their
/// formatting; the result is exactly the shape `Chat`'s own `text` field
/// (`quadraui-node/js/app/nodes.ts`'s `ChatModel.pushTurn`) accepts for a
/// turn, so an app can show a markdown-formatted AI reply in a chat
/// transcript without losing its formatting. `theme` is an optional
/// `Theme` object (the same shape `QuiApp::theme` returns); omitted, it
/// renders against the library's default theme. A module-level function:
/// it needs no live [`QuiApp`].
#[cfg_attr(test, allow(dead_code))]
#[napi(js_name = "markdownToStyled")]
pub fn markdown_to_styled(
    env: Env,
    markdown: String,
    theme: Option<Unknown<'_>>,
) -> Result<Unknown<'static>> {
    let theme = theme
        .map(|value| {
            to_descriptor_value(value)
                .map_err(|err| invalid_descriptor_error(format!("markdownToStyled: theme: {err}")))
        })
        .transpose()?;
    let styled = quadraui_binding_core::markdown_to_styled(&markdown, theme)
        .map_err(|err| invalid_descriptor_error(format!("markdownToStyled: {err}")))?;
    encode_via_json(env, "markdownToStyled", &styled)
}

/// Wraps `measure`/`paint`/`onEvent`/`a11y` (plain JS functions -- see
/// `quadraui-node/js/app/widget.ts`'s `defineWidget`) in a fresh
/// [`NodeScriptWidget`]/[`ScriptedPrimitive`] and registers it against
/// `id` via [`core_register_scripted_widget`], so the very next
/// `"scripted_widget"` leaf whose payload names `id` that `decode_render_output_with_styles`
/// decodes (the one `widget.ts`'s own `build(id, ...)` call returns,
/// always from the same JS call stack right after this one returns) picks
/// it up. Must be called synchronously from inside a running
/// `render`/`handle` call -- this function raises `InvalidDescriptorError`
/// otherwise (when [`current_script_env`] answers `None`), since every
/// [`ScriptWidget`] method this registers needs that same call's live
/// `Env` to ever call back into JS at all. See the module section's own
/// doc for the full seam.
#[napi(js_name = "registerScriptedWidget")]
pub fn register_scripted_widget(
    id: String,
    measure: Function<'_, Unknown<'static>, Unknown<'static>>,
    paint: Function<'_, Unknown<'static>, Unknown<'static>>,
    on_event: Function<'_, Unknown<'static>, Unknown<'static>>,
    a11y: Function<'_, Unknown<'static>, Unknown<'static>>,
    focusable: bool,
) -> Result<()> {
    if current_script_env().is_none() {
        return Err(invalid_descriptor_error(
            "registerScriptedWidget: must be called synchronously from inside a render callback \
             (quadraui-node/js/app/widget.ts's defineWidget does this for you)",
        ));
    }
    let widget = NodeScriptWidget {
        measure: measure.create_ref()?,
        paint: paint.create_ref()?,
        on_event: on_event.create_ref()?,
        a11y: a11y.create_ref()?,
    };
    core_register_scripted_widget(ScriptedPrimitive::new(
        WidgetId::new(id.as_str()),
        widget,
        focusable,
    ));
    Ok(())
}

impl AppLogic for NodeAppLogic {
    type AreaId = ();

    /// Replays [`Self::host`]'s accelerators and backend-settings fields
    /// onto `backend` -- [`BindingHost::setup`] -- mirrors `quadraui-py`'s
    /// `PyAppLogic::setup`. Also stashes `backend`'s own [`Backend::waker`]
    /// into [`Self::captured_waker`] -- see that field's own doc for why.
    /// Seeds [`Self::viewport_cache`] from `backend`'s own
    /// [`Backend::viewport`] -- already the real terminal/window size for
    /// a live `startTui`/`startNative` session by the time this runs (see
    /// [`ViewportCache`]'s own doc) -- so a handler/tick callback
    /// registered before the very first event sees the right size.
    fn setup(&mut self, backend: &mut dyn Backend) {
        self.host.setup(backend);
        self.captured_waker.set(Some(backend.waker()));
        self.cache_viewport_from(backend);
    }

    /// With no render callback registered, [`Self::host`]'s
    /// [`BindingHost::widgets`] is always empty -- `QuiApp` has no way to
    /// populate it -- so [`draw_bands`] paints nothing this frame; only the anchored
    /// overlay pass every binding's `render` runs still fires -- see
    /// [`render_overlays`]'s own doc. With a render callback registered,
    /// invokes it via [`render_output_from_callback`] and resolves+paints
    /// whatever flat/tree frame it returned, skipping [`Self::host`]
    /// entirely for this frame -- mirrors `quadraui-py`'s own `render`.
    /// Also refreshes [`Self::viewport_cache`] from `backend.viewport()`
    /// -- see [`ViewportCache`]'s own doc.
    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        self.cache_viewport_from(backend);
        let viewport = backend.viewport();
        self.render_in(
            backend,
            Rect::new(0.0, 0.0, viewport.width, viewport.height),
            &ExtraRegions::default(),
        );
    }

    /// Delegates to [`InteractionEngine::tab_stops`], which derives this
    /// frame's tab stops directly from the hit map [`Self::render`] just
    /// fed it via [`InteractionEngine::set_hits`].
    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        self.engine.tab_stops()
    }

    /// With no handler registered, every event is accepted with no side
    /// effect. With one registered, wraps it in a [`NodeEventSink`] and
    /// forwards to [`InteractionEngine::handle`], which owns the full
    /// `event -> hit -> semantic` orchestration -- mirrors `quadraui-py`'s
    /// own `handle`. Drains [`Self::deferred_actions`] via
    /// [`flush_deferred_actions`] right after dispatch, against this same
    /// `backend`, folding the result into the returned [`Reaction`] so a
    /// queued action that actually applied something still gets its
    /// repaint even when the handler itself returned `Continue`. Refreshes
    /// [`Self::viewport_cache`] first -- from `event` itself for a
    /// [`UiEvent::WindowResized`] (whose own reported size is more current
    /// than `backend.viewport()` for this exact dispatch -- see
    /// [`ViewportCache`]'s own doc), otherwise from `backend.viewport()`
    /// directly -- so a handler this call invokes reads the right size.
    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::WindowResized { viewport } = &event {
            self.viewport_cache
                .set((viewport.width, viewport.height, viewport.scale));
        } else {
            self.cache_viewport_from(backend);
        }
        let reaction = match (self.handler.as_ref(), self.env.get()) {
            (Some(handler), Some(env)) => {
                // `InteractionEngine::handle` routes a region click or a
                // focused key press into a `ScriptedPrimitive` leaf's own
                // `Interactive::handle`, which calls its `on_event` -- see the
                // "Script widgets" module section's own doc for why that
                // needs a live `Env` installed for this whole call, not
                // just whatever `handler` itself touches.
                let _script_scope = ScriptEnvScope::enter(env, self.pending_error.clone());
                let mut sink = NodeEventSink {
                    handler,
                    env,
                    pending_error: &self.pending_error,
                    render_callback_present: self.render_callback.is_some(),
                };
                self.engine.handle(event, backend, &mut sink)
            }
            _ => Reaction::Continue,
        };
        let reaction = reaction.merge(self.drive_hover_tooltip(backend));
        let applied = flush_deferred_actions(backend, self);
        let applied = flush_deferred_dialogs(backend, self) || applied;
        reaction.merge(if applied {
            Reaction::Redraw
        } else {
            Reaction::Continue
        })
    }

    /// Same [`flush_deferred_actions`]/[`flush_deferred_dialogs`] drain as
    /// [`Self::handle`] -- a deferred action or dialog can be queued from a
    /// tick callback too, since `QuiApp::actions()` is obtained once and
    /// shared with whatever callback the app registers, not just the event
    /// handler. Refreshes [`Self::viewport_cache`] from `backend.viewport()`
    /// first, same as [`Self::handle`] -- see [`ViewportCache`]'s own doc.
    fn tick(&mut self, backend: &mut dyn Backend) -> Reaction {
        self.cache_viewport_from(backend);
        let reaction = match (self.on_tick.as_ref(), self.env.get()) {
            (Some(on_tick), Some(env)) => {
                let render_callback_present = self.render_callback.is_some();
                match invoke_callback(env, on_tick, &self.pending_error) {
                    Some(result) => callback_reaction_for_render(
                        bool_from_return(result),
                        render_callback_present,
                    ),
                    None => Reaction::Exit,
                }
            }
            _ => Reaction::Continue,
        };
        let reaction = reaction.merge(self.drive_hover_tooltip(backend));
        let applied = flush_deferred_actions(backend, self);
        let applied = flush_deferred_dialogs(backend, self) || applied;
        reaction.merge(if applied {
            Reaction::Redraw
        } else {
            Reaction::Continue
        })
    }
}

/// Records `err` into `pending_error`, but only if no earlier error in the
/// same dispatch already claimed the slot -- the napi-rs analog of
/// `quadraui-py`'s own `record_error`, via [`record_pending_error`]'s
/// shared "first error wins" contract. Without this, a handler raise
/// (recorded first) followed by the render callback also raising while
/// painting the same frame would have the render error silently clobber the
/// handler's -- the one a caller actually wants to see, since it is closer
/// to the root cause.
fn record_error(pending_error: &Rc<RefCell<Option<Error>>>, err: Error) {
    record_pending_error(&mut pending_error.borrow_mut(), err);
}

/// Takes and re-raises any error a registered callback recorded during the
/// `step`/render pass that just ran -- mirrors `quadraui-py`'s
/// `take_pending_error`.
fn take_pending_error(app: &mut NodeAppLogic) -> Result<()> {
    take_pending_error_cell(&app.pending_error)
}

/// [`take_pending_error`]'s shared tail, operating directly on the
/// `Rc`-shared cell rather than through a [`NodeAppLogic`] -- the form
/// [`LiveRunner::take_error`] needs for every variant but [`LiveRunner::Tui`],
/// whose own `NodeAppLogic` is reachable only through a [`NativeLiveState`]
/// clone of this same cell, never the real [`NodeAppLogic`] itself.
fn take_pending_error_cell(pending_error: &Rc<RefCell<Option<Error>>>) -> Result<()> {
    core_take_pending_error(&mut pending_error.borrow_mut())
}

/// Calls `callback` (borrowed back from its stored [`NodeCallback`] via
/// `env`) with a single JSON `null` placeholder argument -- the napi-rs
/// stand-in for a Python `call0`'s "no arguments" (see [`NodeCallback`]'s
/// doc for why this crate always calls with exactly one JS value; a plain
/// JS function declared with zero parameters, the overwhelmingly common
/// shape for a tick/render callback, simply ignores it). On any failure --
/// borrowing the reference back, converting the placeholder, or the call
/// itself raising -- records the error via [`record_error`] and returns
/// `None`, leaving the caller to treat this the same as an explicit exit
/// request.
fn invoke_callback(
    env: Env,
    callback: &NodeCallback,
    pending_error: &Rc<RefCell<Option<Error>>>,
) -> Option<Unknown<'static>> {
    let placeholder: Unknown<'static> = match env.to_js_value(&JsonValue::Null) {
        Ok(value) => value,
        Err(err) => {
            record_error(pending_error, err);
            return None;
        }
    };
    let func = match callback.borrow_back(&env) {
        Ok(func) => func,
        Err(err) => {
            record_error(pending_error, err);
            return None;
        }
    };
    match func.call(placeholder) {
        Ok(result) => Some(result),
        Err(err) => {
            record_error(pending_error, err);
            None
        }
    }
}

/// Narrows a callback's JS return value to `Option<bool>` by checking
/// `ValueType::Boolean` -- the napi-rs analog of `quadraui-py`'s
/// `value.extract::<bool>().ok()`: a non-boolean return (`undefined`, an
/// object, a number, ...), including the common case of no explicit
/// `return`, narrows to `None` rather than raising, so only a literal `true`/
/// `false` ever reaches [`callback_reaction`]/[`callback_reaction_for_render`]/
/// [`window_close_reaction`] as `Some`.
fn bool_from_return(value: Unknown<'static>) -> Option<bool> {
    match value.get_type() {
        // SAFETY: just confirmed `value` is a JS boolean.
        Ok(ValueType::Boolean) => unsafe { value.cast::<bool>() }.ok(),
        _ => None,
    }
}

/// Invokes a registered render callback and decodes its returned plain
/// object into a [`RenderOutput`] via
/// [`quadraui_binding_core::decode_render_output_with_styles`], through the
/// same [`to_descriptor_value`] materialization every other kind-dispatched
/// decoder in this crate uses -- the napi-rs analog of `quadraui-py`'s own
/// `render_output_from_callback`. On any failure -- the callback raising,
/// `invoke_callback` itself failing, or the returned value not decoding --
/// records the error in `pending_error` (via [`invoke_callback`] for the
/// former, directly here for the latter) and returns `None`, leaving the
/// caller to skip drawing this frame rather than paint a half-decoded one.
fn render_output_from_callback(
    env: Env,
    callback: &NodeCallback,
    pending_error: &Rc<RefCell<Option<Error>>>,
    styles: StyleContext<'_>,
    diagnostics: &quadraui_binding_core::DecodeDiagnostics,
) -> Option<RenderOutput> {
    let result = invoke_callback(env, callback, pending_error)?;
    let value = match to_descriptor_value(result) {
        Ok(value) => value,
        Err(detail) => {
            record_error(
                pending_error,
                invalid_descriptor_error(format!("render: {detail}")),
            );
            return None;
        }
    };
    // `to_descriptor_value` happily turns a JS array into a `JsonValue::Array`
    // -- valid JSON, just not a shape `decode_render_output_with_styles` ever
    // means to accept. That function's own `obj_get`-based field lookups all
    // return `None` for a non-object `Value` exactly the way they would for an
    // object missing that key, so an array silently decodes as an empty flat
    // frame instead of raising -- unlike `quadraui-py`, whose `render_output_from_callback`
    // rejects a non-`dict` return before ever reaching the shared decoder.
    // Mirror that rejection here, with the same message, before decoding.
    if !value.is_object() {
        record_error(
            pending_error,
            invalid_descriptor_error("render callback must return a dict"),
        );
        return None;
    }
    match decode_render_output_with_styles("render", &value, styles, diagnostics) {
        Ok(output) => Some(output),
        Err(err) => {
            record_error(pending_error, decode_error_to_js(err));
            None
        }
    }
}

/// Bridges [`EventSink`] to this binding's registered JS event handler:
/// converts `event` to a JS value via [`encode_via_json`] (napi-rs's analog
/// of `pythonize::pythonize`), attaching `hit_detail` under the `"hit"` key
/// when present, calls the handler, and translates its return value into a
/// [`Reaction`] -- the napi-rs analog of `quadraui-py`'s `PyEventSink`.
/// [`InteractionEngine::handle`] calls this once per dispatched event
/// (twice for a `MouseDown`/`DoubleClick` that also changes focus: once for
/// the synthetic `FocusChanged`, once for the click itself), so every call
/// site goes through identical error handling.
struct NodeEventSink<'a> {
    handler: &'a NodeCallback,
    env: Env,
    pending_error: &'a Rc<RefCell<Option<Error>>>,
    render_callback_present: bool,
}

impl EventSink for NodeEventSink<'_> {
    fn dispatch(&mut self, event: &UiEvent, hit_detail: Option<&HitDetail>) -> Reaction {
        // `UiEvent::User`'s `Serialize` impl deliberately errors (its
        // payload is an opaque `Arc<dyn Any>` with no wire representation
        // to invent -- see `quadraui::UserPayload`'s own doc) -- matched
        // here, before `encode_via_json` ever sees it, so a wake delivered
        // through `QuiAppWaker::post`/`::wake`/`::postAfter` reaches the
        // handler as a plain `{"User": value}` object instead of that
        // error turning into a recorded `InternalError` and
        // `Reaction::Exit` that silently kills the app the first time
        // anything wakes it this way. No `hit_detail` ever accompanies a
        // `User` event (it carries no screen position), so the "hit" key
        // this function attaches below never applies here.
        if let UiEvent::User(payload) = event {
            return self.dispatch_user(payload);
        }
        let payload: Unknown<'static> = match encode_via_json(self.env, "dispatch", event) {
            Ok(value) => value,
            Err(err) => {
                record_error(self.pending_error, err);
                return Reaction::Exit;
            }
        };
        let payload = match hit_detail {
            Some(detail) => match attach_hit(self.env, payload, detail) {
                Ok(value) => value,
                Err(err) => {
                    record_error(self.pending_error, err);
                    return Reaction::Exit;
                }
            },
            None => payload,
        };
        let func = match self.handler.borrow_back(&self.env) {
            Ok(func) => func,
            Err(err) => {
                record_error(self.pending_error, err);
                return Reaction::Exit;
            }
        };
        match func.call(payload) {
            // `WindowClose` is the one event whose no-opinion default (no
            // explicit `return`, i.e. a non-boolean/`undefined` return)
            // must let the close proceed rather than continue --
            // `window_close_reaction`'s own doc.
            Ok(result) if matches!(event, UiEvent::WindowClose) => {
                window_close_reaction(bool_from_return(result), self.render_callback_present)
            }
            Ok(result) => {
                callback_reaction_for_render(bool_from_return(result), self.render_callback_present)
            }
            Err(err) => {
                record_error(self.pending_error, err);
                Reaction::Exit
            }
        }
    }

    /// [`crate::engine::InteractionEngine::handle`]'s own drag-gesture
    /// arm/continue/clear (see `quadraui_binding_core::drag::GestureDrag`'s
    /// own doc) reaches here as an already wire-shaped
    /// [`DragGestureWireEvent`] -- flat and tagged by its own `"kind"` key
    /// (`drag_started`/`drag_over`/`dropped`/`drag_cancelled`) via its
    /// `Serialize` impl, unlike every ordinary [`UiEvent`] this binding
    /// converts through [`Self::dispatch`] (which wraps the variant name
    /// around the payload instead). Delivered to the SAME registered
    /// handler [`Self::dispatch`] calls -- `./js/app/runtime.ts`'s own
    /// `App._dispatch` tells the two apart by checking for a top-level
    /// `"kind"` key before falling back to the `{"<Variant>": ...}` shape.
    /// No `hit_detail` ever accompanies this event (a drag gesture carries
    /// no `HitDetail` of its own -- `indices`/`target_idx` already address
    /// whatever row it landed on).
    fn dispatch_drag_gesture(&mut self, event: DragGestureWireEvent) -> Reaction {
        let payload: Unknown<'static> =
            match encode_via_json(self.env, "dispatch_drag_gesture", &event) {
                Ok(value) => value,
                Err(err) => {
                    record_error(self.pending_error, err);
                    return Reaction::Exit;
                }
            };
        self.call_handler(payload)
    }
}

impl NodeEventSink<'_> {
    /// Delivers a `UiEvent::User(payload)` as `{"User": value}` instead of
    /// going through [`encode_via_json`] -- see [`EventSink::dispatch`]'s
    /// own doc for why this is special-cased ahead of it. [`QuiAppWaker`]
    /// is this crate's only producer of a [`UserPayload`], always wrapping
    /// a [`JsonValue`] (see that type's own doc for why `Send` rules out a
    /// raw JS value), so `downcast_ref::<JsonValue>` recovers it directly;
    /// any other payload shape (none reachable from this crate today, but
    /// the same opaque `UserPayload` a native tray/timer wake or a future
    /// binding sharing this engine could deliver) surfaces as
    /// `{"User": null}` instead of panicking.
    fn dispatch_user(&mut self, payload: &UserPayload) -> Reaction {
        let value = payload
            .downcast_ref::<JsonValue>()
            .cloned()
            .unwrap_or(JsonValue::Null);
        let wrapped = serde_json::json!({ "User": value });
        let js_payload: Unknown<'static> = match self.env.to_js_value(&wrapped) {
            Ok(value) => value,
            Err(err) => {
                record_error(self.pending_error, err);
                return Reaction::Exit;
            }
        };
        self.call_handler(js_payload)
    }

    /// Calls the registered handler with an already-converted `payload` and
    /// maps its return value the ordinary (non-`WindowClose`) way -- shared
    /// by [`Self::dispatch_user`] and [`EventSink::dispatch_drag_gesture`],
    /// neither of which can ever carry `UiEvent::WindowClose`'s own return
    /// override.
    fn call_handler(&self, payload: Unknown<'static>) -> Reaction {
        let func = match self.handler.borrow_back(&self.env) {
            Ok(func) => func,
            Err(err) => {
                record_error(self.pending_error, err);
                return Reaction::Exit;
            }
        };
        match func.call(payload) {
            Ok(result) => {
                callback_reaction_for_render(bool_from_return(result), self.render_callback_present)
            }
            Err(err) => {
                record_error(self.pending_error, err);
                Reaction::Exit
            }
        }
    }
}

/// Attaches `detail` to `payload` under its `"hit"` key, for a dispatched
/// event that landed on a specific sub-area -- the napi-rs analog of
/// `quadraui-py`'s own hit-detail attachment in `PyEventSink::dispatch`.
/// `payload` not being a plain object (e.g. the bare-string JS value a unit
/// `UiEvent` variant with no hit-testable sub-area converts to) is mapped
/// to an `InternalError`-tagged failure rather than silently dropping the
/// hit detail, mirroring `quadraui-py`'s own fold for the same mismatch.
fn attach_hit(env: Env, payload: Unknown<'static>, detail: &HitDetail) -> Result<Unknown<'static>> {
    match payload.get_type()? {
        ValueType::Object => {
            // SAFETY: just confirmed `payload` is a JS object.
            let mut obj: Object = unsafe { payload.cast() }?;
            let hit_value = encode_via_json(env, "attach_hit", detail)?;
            obj.set("hit", hit_value)?;
            Ok(obj.to_unknown())
        }
        other => Err(invalid_descriptor_error(format!(
            "failed to attach hit detail: converted event payload was {other:?}, not an object"
        ))),
    }
}

/// Applies every action queued on `app.deferred_actions` directly against
/// `backend`/`app`, then drops them -- called from [`NodeAppLogic::handle`]/
/// [`NodeAppLogic::tick`] themselves, right after each dispatch, while the
/// caller already holds a plain Rust `&mut` to both (never through another
/// napi-rs method call on `QuiApp` itself, which is exactly the re-entrant
/// call a [`QuiAppActions`] method queued this action to avoid) -- the
/// napi-rs analog of `quadraui-py`'s own `flush_deferred_actions`. A failing
/// `openPath`/`revealInFileManager`/`moveToTrash`/`restoreFromTrash` records
/// its error on `app.pending_error`, the same cell `handle`/`tick`/the
/// render callback already use to report a failure back out of `step`/`run`.
///
/// Returns whether anything was applied, so the caller can fold that into
/// the [`Reaction`] it returns and only pay for an extra repaint when a
/// queued action actually changed something visible.
fn flush_deferred_actions(backend: &mut dyn Backend, app: &mut NodeAppLogic) -> bool {
    let mut applied = false;
    loop {
        let action = app.deferred_actions.borrow_mut().pop_front();
        let Some(action) = action else { break };
        applied = true;
        if let Err(err) = apply_deferred_action(
            action,
            backend,
            &mut app.engine,
            &mut app.host,
            "showOverlay",
        ) {
            record_error(&app.pending_error, deferred_error_to_napi(err));
        }
    }
    applied
}

/// Opens every file/folder dialog queued on `app.deferred_dialogs`, in
/// order, against the live `backend`, then hands each one's resolved path
/// (or `null` on cancel) to the JS callback its `QuiAppActions` call was
/// given -- the deferred-queue twin [`flush_deferred_actions`] can't
/// provide, since every [`DeferredAction`] variant is fire-and-forget and
/// a dialog's caller needs the path back. Called from
/// [`NodeAppLogic::handle`]/[`NodeAppLogic::tick`] right after
/// [`flush_deferred_actions`] itself, against the same `backend`, the same
/// "already holds a plain Rust `&mut`, never another napi-rs method call"
/// story that function's own doc describes -- `backend.services()` takes
/// `&self`, not `&mut self`, so opening a dialog here needs no more of
/// `backend` than [`flush_deferred_actions`] already borrows.
///
/// Calling the callback with no live `Env` (there always is one here --
/// [`DeferredDialog`] is only ever queued from inside a call `QuiApp::guarded`
/// already set [`NodeAppLogic::env`] for) or the callback itself raising
/// records the failure on `app.pending_error`, the same cell
/// `handle`/`tick`/the render callback already use to report one back out
/// of `step`/`run`; a dialog that opened but whose callback failed is still
/// counted as applied, since the dialog itself did run.
///
/// Returns whether anything was applied, the same
/// [`flush_deferred_actions`]-shaped contract.
fn flush_deferred_dialogs(backend: &mut dyn Backend, app: &mut NodeAppLogic) -> bool {
    let mut applied = false;
    loop {
        let dialog = app.deferred_dialogs.borrow_mut().pop_front();
        let Some(DeferredDialog {
            kind,
            opts,
            callback,
        }) = dialog
        else {
            break;
        };
        applied = true;
        let (what, path) = match kind {
            DialogKind::FileOpen => (
                "showFileOpenDialog",
                backend.services().show_file_open_dialog(opts),
            ),
            DialogKind::FileSave => (
                "showFileSaveDialog",
                backend.services().show_file_save_dialog(opts),
            ),
            DialogKind::FolderOpen => (
                "showFolderDialog",
                backend.services().show_folder_open_dialog(opts),
            ),
        };
        let path = path.map(|p| p.display().to_string());
        let Some(env) = app.env.get() else {
            record_error(
                &app.pending_error,
                internal_error(format!("{what}: flushing a dialog with no live Env")),
            );
            continue;
        };
        let arg = match encode_via_json(env, what, &path) {
            Ok(value) => value,
            Err(err) => {
                record_error(&app.pending_error, err);
                continue;
            }
        };
        let func = match callback.borrow_back(&env) {
            Ok(func) => func,
            Err(err) => {
                record_error(&app.pending_error, err);
                continue;
            }
        };
        if let Err(err) = func.call(arg) {
            record_error(&app.pending_error, err);
        }
    }
    applied
}

/// Maps a queued action's [`DeferredError`] onto this binding's error
/// taxonomy: a descriptor decode error through [`decode_error_to_js`], a
/// backend call as [`service_result`] reports it, a service helper
/// through [`service_error_to_napi`].
fn deferred_error_to_napi(err: DeferredError) -> Error {
    match err {
        DeferredError::Decode(err) => decode_error_to_js(err),
        DeferredError::Backend { op, error } => internal_error(format!("{op}: {error:?}")),
        DeferredError::Service { op, error } => service_error_to_napi(op, error),
    }
}

/// Rejects a zero `width`/`height`, otherwise narrows both to the `u16`
/// [`TuiDriver`]/[`quadraui::tui::testing::TuiBackend`] take -- the napi-rs
/// analog of `quadraui-py`'s own zero-dimension check in `QuiApp::new`/
/// `resize`.
fn checked_dimensions(width: u16, height: u16) -> Result<(u16, u16)> {
    if width == 0 || height == 0 {
        return Err(invalid_dimensions_error(
            "width and height must both be non-zero",
        ));
    }
    Ok((width, height))
}

// ─── Descriptor decode adapter ──────────────────────────────────────────────
//
// See the module doc's "Descriptor decode adapter" section for the overall
// shape; the functions below are its pieces.

/// Maps a decode failure -- this crate's own JS-value walk
/// ([`to_descriptor_value`]) or a `quadraui_binding_core` decoder's
/// [`DecodeError`] -- to a JS `Error` whose message is tagged
/// `InvalidDescriptorError`, the napi-rs analog of `quadraui-py`'s
/// `InvalidDescriptorError` exception subclass (see the module doc for why
/// this crate tags the message instead of raising a distinct JS class).
fn invalid_descriptor_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("InvalidDescriptorError: {detail}"))
}

/// [`invalid_descriptor_error`]'s counterpart for an actual
/// [`DecodeError`] value: tags the thrown `Error`'s message with the
/// specific subclass name `js/index.ts`'s `ERROR_CLASSES_BY_TAG` maps
/// back to that variant's own JS class (`MissingFieldError`,
/// `UnknownVariantError`, `TypeMismatchError`, `UnknownKeyError`,
/// `VersionMismatchError`, `DecodeFailedError`), chosen by matching the
/// enum directly rather than parsing [`DecodeError`]'s own rendered
/// message. Any future core variant this match doesn't name falls back to
/// the shared `InvalidDescriptorError` tag. The visible part of the
/// message is `err.to_string()` unchanged (`"<what>: at <path>:
/// <problem>"`), so an author sees exactly which widget in the tree a
/// nested decode failed on.
///
/// `napi::Error` itself has no mechanism for a `#[napi]` function to attach
/// an extra property to the `Error` object it throws -- [`Error`] only
/// carries a `status`/`reason` pair, and `reason` becomes the thrown
/// object's whole `message` (see [`crate::Error`]'s own crate docs); none of
/// this function's call sites have an `Env` in scope either, so there is no
/// `Env::throw` escape hatch to a hand-built object with a real property.
/// To still get [`DecodeError::path`] across that boundary as its own
/// `.path` property (rather than a caller re-parsing it out of the
/// message), this appends it after a NUL byte. A widget id or object key a
/// caller supplies could itself contain one, which would shift where the
/// split lands and garble `.message`/`.path` -- self-inflicted by the
/// caller's own data, not a decode-adapter bug, but worth knowing about:
/// `js/index.ts`'s `toQuadrauiError` splits the thrown message on the first
/// NUL, strips it back off before constructing the typed subclass (so
/// `.message` carries only the visible text), and sets the remainder as
/// `.path`.
fn decode_error_to_js(err: DecodeError) -> Error {
    let message = err.to_string();
    let path = err.path().to_string();
    let tag = match err {
        DecodeError::MissingField { .. } => "MissingFieldError",
        DecodeError::UnknownVariant { .. } => "UnknownVariantError",
        DecodeError::TypeMismatch { .. } => "TypeMismatchError",
        DecodeError::UnknownKey { .. } => "UnknownKeyError",
        DecodeError::VersionMismatch { .. } => "VersionMismatchError",
        DecodeError::Borrow { .. } => "DecodeFailedError",
        // `DecodeError` is `#[non_exhaustive]`: a future core variant this
        // leaf doesn't know about yet still raises the common base tag
        // rather than failing to compile.
        _ => "InvalidDescriptorError",
    };
    Error::from_reason(format!("{tag}: {message}\u{0}{path}"))
}

/// Mirrors [`invalid_descriptor_error`] for a failure internal to this
/// binding rather than caused by caller input -- e.g. a deferred OS-service
/// action ([`flush_deferred_actions`]) failing -- the napi-rs analog of
/// `quadraui-py`'s `InternalError` exception subclass.
fn internal_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("InternalError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for a
/// [`quadraui_binding_core::services::ServiceError::Unsupported`] --
/// this backend has no implementation at all for the platform-services
/// seam called, distinct from a genuine failure ([`internal_error`]) --
/// the napi-rs analog of `quadraui-py`'s `UnsupportedError` exception
/// subclass.
fn unsupported_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("UnsupportedError: {detail}"))
}

/// Maps a `quadraui_binding_core::services` call's [`ServiceError`] to this
/// binding's own tagged-`Error` taxonomy, prefixed with `what` -- the one
/// place every platform-services method this crate exposes (update,
/// power-save blocker, launch-at-login, protocol registration, drag-out,
/// recent documents/dock menu/jump list, `appPath`, `installCrashHandler`)
/// routes its `Err` through, the napi-rs analog of `quadraui-py`'s
/// `service_error_to_py`. [`ServiceError::Unsupported`] becomes
/// [`unsupported_error`] (this backend has no implementation at all --
/// distinct from a genuine failure); [`ServiceError::Failure`] becomes
/// [`internal_error`] (the backend tried and it broke);
/// [`ServiceError::InvalidArgument`] becomes [`invalid_descriptor_error`]
/// (a wire argument -- an enum-name string, a descriptor object -- never
/// even reached a service call).
fn service_error_to_napi(what: &str, err: ServiceError) -> Error {
    match err {
        ServiceError::Unsupported => {
            unsupported_error(format!("{what}: unsupported on this backend"))
        }
        ServiceError::Failure(context) => internal_error(format!("{what}: {context}")),
        ServiceError::InvalidArgument(message) => {
            invalid_descriptor_error(format!("{what}: {message}"))
        }
        // `ServiceError` is `#[non_exhaustive]`: a future core variant this
        // leaf doesn't know about yet still raises a tagged error rather
        // than failing to compile.
        other => internal_error(format!("{what}: {other}")),
    }
}

/// Maps a [`quadraui::ServiceResult`] failure to [`internal_error`],
/// prefixed with `what` -- the one place every `PlatformServices`/
/// `WindowControl`/`TrayService` method this crate exposes
/// (`openPath`/`moveToTrash`/.../`setTrayIcon`/`setDocumentEdited`/...)
/// routes its `Err` through, the napi-rs analog of `quadraui-py`'s own
/// `service_result`.
fn service_result(what: &str, result: quadraui::ServiceResult<()>) -> Result<()> {
    result.map_err(|err| internal_error(format!("{what}: {err:?}")))
}

/// Runs `f` against the lazily constructed, lifetime-persistent clipboard
/// [`TuiBackend`] behind `cell` -- shared by [`QuiApp`]'s own clipboard
/// methods (`clipboard.rs`) and [`QuiAppActions`]'s own clipboard methods,
/// which hold a clone of the same `Rc` so a handler can reach the clipboard
/// without re-borrowing the `QuiApp` napi-rs instance itself. The napi-rs
/// analog of `quadraui-py`'s own `with_clipboard_backend`; see [`QuiApp`]'s
/// `clipboard` field doc for why the backend is constructed once and kept
/// alive rather than fresh per call.
fn with_clipboard_backend<R>(
    cell: &Rc<RefCell<Option<TuiBackend>>>,
    f: impl FnOnce(&TuiBackend) -> R,
) -> R {
    let mut slot = cell.borrow_mut();
    let backend = slot.get_or_insert_with(TuiBackend::new);
    f(backend)
}

/// Mirrors [`invalid_descriptor_error`] for a byte buffer whose length
/// doesn't match the `width`/`height` it's supposed to encode --
/// [`QuiApp::clipboard_write_image`]'s own check -- the napi-rs analog of
/// `quadraui-py`'s `InvalidDimensionsError` exception subclass.
fn invalid_dimensions_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("InvalidDimensionsError: {detail}"))
}

/// Resolves `startNative`'s optional `width`/`height` into the initial
/// window size a native runner opens at. Both omitted, or either one zero,
/// resolves to `None` -- the runner keeps its own default size, matching
/// the "zero ignored" contract of the runners' `with_initial_size`
/// builders. Exactly one of the two given raises `InvalidDimensionsError`,
/// since there is no meaningful way to pair a lone dimension with a
/// runner-specific default for the other.
fn native_initial_size(width: Option<u32>, height: Option<u32>) -> Result<Option<(u32, u32)>> {
    match (width, height) {
        (None, None) => Ok(None),
        (Some(w), Some(h)) if w == 0 || h == 0 => Ok(None),
        (Some(w), Some(h)) => Ok(Some((w, h))),
        (Some(_), None) | (None, Some(_)) => Err(invalid_dimensions_error(format!(
            "startNative takes width and height together (got width={width:?}, \
             height={height:?})"
        ))),
    }
}

/// Builds the [`quadraui::gtk::RunConfig`] [`QuiApp::start_native`]'s `gtk`
/// arm hands to `GtkRunner::new_with`, factored out so it's unit-testable
/// without a display: `app_id`/`title`/`icon_name`/`single_instance` mirror
/// `startNative`'s own arguments (each falling back to
/// `RunConfig::default()`'s own value when omitted, `single_instance`
/// falling back to `false` rather than that default's `true` -- matching
/// `start_native`'s pre-existing behaviour), and `initial_size` is
/// [`native_initial_size`]'s resolved `(width, height)` pair, forwarded to
/// [`quadraui::gtk::RunConfig::with_initial_size`] when given -- that
/// builder itself ignores a zero dimension, so `native_initial_size` never
/// needs to hand it one.
#[cfg(feature = "gtk")]
fn gtk_run_config(
    app_id: Option<String>,
    title: Option<String>,
    icon_name: Option<String>,
    single_instance: Option<bool>,
    initial_size: Option<(u32, u32)>,
) -> quadraui::gtk::RunConfig {
    let defaults = quadraui::gtk::RunConfig::default();
    let mut config = quadraui::gtk::RunConfig::new(
        app_id.unwrap_or(defaults.app_id),
        title.unwrap_or(defaults.title),
    );
    if let Some(icon_name) = icon_name {
        config = config.with_icon_name(icon_name);
    }
    config = config.with_single_instance(single_instance.unwrap_or(false));
    if let Some((width, height)) = initial_size {
        config = config.with_initial_size(width, height);
    }
    config
}

/// Mirrors [`invalid_descriptor_error`] for a `role` string that isn't one
/// of [`font_role`]'s recognized names -- [`QuiApp::measure_text`]'s own
/// check -- the napi-rs analog of `quadraui-py`'s `InvalidFontRoleError`
/// exception subclass.
fn invalid_font_role_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("InvalidFontRoleError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for a [`RenderCtx`] method called
/// after the render call that handed it out has already returned -- see
/// [`RenderCtx::backend`]'s own doc -- the napi-rs analog of `quadraui-py`'s
/// `StaleRenderCtxError` exception subclass.
fn stale_render_ctx_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("StaleRenderCtxError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for a `QuiApp` method called
/// re-entrantly from inside a registered event handler/tick/render
/// callback's own JS call stack -- see [`QuiApp::check_not_dispatching`]'s
/// doc for why napi-rs needs this guard where PyO3 does not.
fn reentrant_call_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("ReentrantCallError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for a `QuiApp` method called while
/// `startTui`/`startNative` is active -- see
/// [`QuiApp::check_not_live`]'s doc for why.
fn live_runner_active_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("LiveRunnerActiveError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for `step`/`run` called after a
/// live `startTui`/`startNative` session this app once held has already
/// ended -- see [`QuiApp::live_exited`]'s doc for why this is sticky
/// rather than silently falling back to ticking the orphaned headless
/// app.
fn live_runner_exited_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("LiveRunnerExitedError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for [`QuiApp::start_native`] called
/// on a binary built with none of the `gtk`/`macos`/`win` features --
/// there is no native runner at all to hand this app's [`NodeAppLogic`]
/// off to. Only ever called from `start_native`'s own matching arm, which
/// shares this exact `cfg` gate.
#[cfg(not(any(feature = "gtk", feature = "macos", feature = "win")))]
fn no_native_backend_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("NoNativeBackendError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for [`QuiApp::start_native`]'s `gtk`
/// arm finding no display to open a window on -- `quadraui::gtk::display_available`'s
/// own pre-flight, mirroring `quadraui-py`'s `NoDisplayError`. Checked
/// before `GtkRunner::new_with` is ever called: that constructor has no
/// way to fail gracefully here (see [`QuiApp::start_native`]'s own doc),
/// so this guard is the only thing standing between a headless call and
/// GTK's own `gtk_init()` printing a warning and calling `exit(1)` on the
/// whole Node process.
#[cfg(feature = "gtk")]
fn no_display_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("NoDisplayError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for [`QuiApp::start_native`]'s `gtk`
/// arm being given an `app_id` that is not a valid `GApplication` id --
/// `quadraui::gtk::app_id_is_valid`'s own check, mirroring `quadraui-py`'s
/// `InvalidAppIdError`.
#[cfg(feature = "gtk")]
fn invalid_app_id_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("InvalidAppIdError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for a `u32` code point argument
/// that is not a valid Unicode scalar value -- `pushKeyEvent`'s own check --
/// the napi-rs analog of `quadraui-py`'s `InvalidCharError` exception
/// subclass.
fn invalid_char_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("InvalidCharError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for a `QuiApp`/`QuiShellApp` method
/// called after an earlier caught panic poisoned this handle -- see
/// [`QuiApp::guarded`]'s doc -- the napi-rs analog of `quadraui-py`'s
/// `PoisonedError` exception subclass.
fn poisoned_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("PoisonedError: {detail}"))
}

/// Mirrors [`invalid_descriptor_error`] for a Rust panic caught at the
/// [`QuiApp::guarded`]/`QuiShellApp::guarded` boundary -- the napi-rs
/// analog of `quadraui-py`'s `PanicError` exception subclass.
fn panic_error(detail: impl std::fmt::Display) -> Error {
    Error::from_reason(format!("PanicError: {detail}"))
}

/// Decodes `descriptor` straight into `T` via napi's own
/// `Env::from_js_value` -- the napi-rs analog of `quadraui-py`'s
/// `pythonize::depythonize`, for any descriptor type that derives
/// `Deserialize` with no byte-string/non-finite-float field, and no
/// newtype-struct-identifier field (see [`decode_via_json`]), at risk
/// (every overlay's own descriptor shape).
fn decode_direct<T: DeserializeOwned>(env: Env, what: &str, descriptor: Unknown) -> Result<T> {
    env.from_js_value(descriptor)
        .map_err(|err| invalid_descriptor_error(format!("{what}: {err}")))
}

/// Converts `value` to a JS value by materializing it through a plain
/// [`serde_json::Value`] first, rather than handing it straight to
/// `Env::to_js_value` -- the encode-direction counterpart of
/// [`decode_via_core`]'s own materialize-first shape, needed for a
/// different reason: napi 3's own `Serializer` impl
/// (`napi::js_values::ser`) builds the right `{"VariantName": ...}`
/// wrapper for `serialize_tuple_variant`/`serialize_struct_variant` but
/// then discards it, returning the un-tagged inner value instead --
/// verified empirically (a multi-field tuple variant or any struct variant,
/// e.g. [`UiEvent::CompletionItemActivated`] or
/// `quadraui_binding_core::HitDetail::SplitTreeDivider`, reaches a registered
/// handler with its own tag missing entirely). [`serde_json::Value`]'s own
/// `Serialize` impl never calls those two `Serializer` methods -- by the
/// time `value` has been folded into a `Value` tree, there is no more
/// enum-variant information left to tag, only plain maps/arrays/scalars,
/// which `Env::to_js_value` converts correctly. Every call site that hands
/// a `quadraui`/`quadraui_binding_core` value to JS goes through this
/// rather than `Env::to_js_value` directly, so a future field or variant
/// addition on either side of that boundary is covered by construction
/// instead of needing this same bug rediscovered per call site.
fn encode_via_json<T: Serialize>(env: Env, what: &str, value: &T) -> Result<Unknown<'static>> {
    let json = serde_json::to_value(value).map_err(|err| {
        invalid_descriptor_error(format!("{what}: failed to convert to JSON: {err}"))
    })?;
    env.to_js_value(&json)
        .map_err(|err| invalid_descriptor_error(format!("{what}: failed to convert to JS: {err}")))
}

/// `rect`, as the flat `{x, y, width, height}` object every
/// widget-geometry accessor in this module (`QuiApp::widget_rect`,
/// `QuiApp::toolbar_button_rect`, and their `QuiShellApp` mirrors) hands
/// back to JS.
fn rect_to_json(rect: Rect) -> serde_json::Value {
    serde_json::json!({
        "x": rect.x as f64,
        "y": rect.y as f64,
        "width": rect.width as f64,
        "height": rect.height as f64,
    })
}

/// `shell`'s activity bar as the wire-shaped JSON node
/// [`QuiApp::activity_bar_wire`] returns: one `{"id", "text", "title",
/// "is_active", "is_keyboard_selected"}` entry per panel/bottom item,
/// zipped from [`quadraui::ShellView::panels`]/`bottom_items` (which carry
/// each panel's `title`) against [`quadraui::ShellView::build_activity_bar`]'s
/// resolved [`quadraui::ActivityItem`]s (which carry `tooltip`, `is_active`
/// and `is_keyboard_selected`) -- the two sides are built from the same
/// `panels`/`bottom_items` vectors in the same order, so the zip always
/// pairs a definition with its own built item.
fn activity_bar_wire_json(shell: &quadraui::ShellView) -> serde_json::Value {
    let bar = shell.build_activity_bar();
    let item_json = |def: &quadraui::PanelDefinition, item: &quadraui::ActivityItem| {
        serde_json::json!({
            "id": def.id.as_str(),
            "text": item.tooltip,
            "title": def.title,
            "is_active": item.is_active,
            "is_keyboard_selected": item.is_keyboard_selected,
        })
    };
    let top_items: Vec<_> = shell
        .panels
        .iter()
        .zip(bar.top_items.iter())
        .map(|(def, item)| item_json(def, item))
        .collect();
    let bottom_items: Vec<_> = shell
        .bottom_items
        .iter()
        .zip(bar.bottom_items.iter())
        .map(|(def, item)| item_json(def, item))
        .collect();
    serde_json::json!({
        "activity_bar": {
            "id": bar.id.as_str(),
            "top_items": top_items,
            "bottom_items": bottom_items,
        }
    })
}

/// The camelCase JS shape `QuiApp::widget_state` encodes
/// [`quadraui_binding_core::WidgetStateSnapshot`] into -- every other
/// field this crate hands to JS already reaches it camelCase (`scrollPx`,
/// `scrollOffset` on the row descriptors themselves), so this
/// mirrors that rather than exposing the snapshot's own Rust
/// `snake_case` field names verbatim.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WidgetStateJs {
    selected_path: Option<Vec<u16>>,
    selected_index: Option<usize>,
    scroll_offset: Option<usize>,
    // Widens through `serde_json::to_value`'s `f32` -> `f64` promotion on
    // its way to JS, same as every other `f32` this crate hands across the
    // boundary -- a ratio like `0.3` round-trips as `0.30000001192092896`,
    // not the shorter decimal a hand-authored `f64` literal would give.
    split_ratio: Option<f32>,
    active_tab: Option<usize>,
    expanded: Option<Vec<Vec<u16>>>,
}

impl From<quadraui_binding_core::WidgetStateSnapshot> for WidgetStateJs {
    fn from(snapshot: quadraui_binding_core::WidgetStateSnapshot) -> Self {
        Self {
            selected_path: snapshot.summary.selected_path,
            selected_index: snapshot.summary.selected_idx,
            scroll_offset: snapshot.summary.scroll_offset,
            split_ratio: snapshot.ratio,
            active_tab: snapshot.summary.active_tab,
            expanded: snapshot.summary.expanded,
        }
    }
}

/// Decodes `descriptor` by first materializing it into one
/// [`serde_json::Value`] via [`to_descriptor_value`], then handing `&value`
/// to `core` -- the shared tail of every kind-dispatched decoder this crate
/// feeds through the same medium `quadraui_binding_core`'s own tests use.
fn decode_via_core<T>(
    what: &str,
    descriptor: Unknown,
    core: impl FnOnce(&JsonValue) -> std::result::Result<T, DecodeError>,
) -> Result<T> {
    let value = to_descriptor_value(descriptor)
        .map_err(|detail| invalid_descriptor_error(format!("{what}: {detail}")))?;
    core(&value).map_err(decode_error_to_js)
}

/// Decodes `descriptor` by first materializing it into one
/// [`serde_json::Value`] via [`to_descriptor_value`], then deserializing
/// through `serde_json::Value`'s own `Deserializer` impl rather than
/// `Env::from_js_value` directly -- works around a gap in napi 3's own
/// `Deserializer` (`napi::js_values::de::De`): every method it doesn't
/// implement by hand, including `deserialize_newtype_struct`, forwards
/// straight to `deserialize_any` via serde's `forward_to_deserialize_any!`
/// macro, so a standalone one-field tuple struct with no other way to be
/// constructed from outside `quadraui` itself ([`quadraui::AcceleratorId`],
/// [`quadraui::GlobalShortcutId`] -- deliberately opaque identifiers, see
/// either type's own doc) fails to decode from the bare JS string/number
/// its single field would otherwise come from, with a confusing "invalid
/// type: string ..., expected tuple struct ..." (verified empirically).
/// `serde_json::Value`'s own `Deserializer` implements
/// `deserialize_newtype_struct` the standard way (forwarding to
/// `visit_newtype_struct` without first collapsing to a scalar), so it
/// decodes the same input correctly. Every other scalar/struct/enum shape
/// `Env::from_js_value` already decodes correctly (see [`decode_direct`]),
/// so this is reserved for exactly the newtype-struct-identifier case --
/// [`quadraui::Accelerator`] (its own `id` field is one) and
/// `GlobalShortcutId` itself, plus every descriptor that can carry one of
/// those nested inside it: [`Self::register_accelerator`] and
/// [`Self::register_global_shortcut`]/[`Self::unregister_global_shortcut`]
/// decode directly, while `pushEvent`'s [`UiEvent`] and
/// `queueDialogEvents`' `Vec<UiEvent>` need it for exactly
/// [`UiEvent::Accelerator`]'s `AcceleratorId` field and
/// [`UiEvent::GlobalShortcut`]'s `GlobalShortcutId` field.
fn decode_via_json<T: DeserializeOwned>(what: &str, descriptor: Unknown) -> Result<T> {
    let value = to_descriptor_value(descriptor)
        .map_err(|detail| invalid_descriptor_error(format!("{what}: {detail}")))?;
    serde_json::from_value(value).map_err(|err| invalid_descriptor_error(format!("{what}: {err}")))
}

/// Converts a JS value into a [`serde_json::Value`] tree -- this crate's
/// own walk, not a reuse of `quadraui_binding_core::wire`'s private
/// `materialize` visitor (not reachable from here) or napi's own
/// `FromNapiValue for serde_json::Value` (reachable, but not reused -- see
/// the module doc's "Descriptor decode adapter" section for why). Folds a
/// `Buffer`/`Uint8Array`/`ArrayBuffer` into a [`JsonValue::Array`] of its
/// byte values before any object/array branch gets a chance to see it (the
/// shape `Vec<u8>`'s own `Deserialize` impl expects, so
/// `quadraui::ImageSource::Bytes` keeps decoding through `{"Bytes": ...}`),
/// and rejects a non-finite float (`NaN`/`Infinity`) outright rather than
/// letting it alias `null`.
///
/// Every `unsafe { value.cast() }` below immediately follows the
/// `get_type()`/`is_buffer()`/`is_array()`/... check that proves `value` is
/// shaped the way the cast target expects.
fn to_descriptor_value(value: Unknown) -> std::result::Result<JsonValue, String> {
    match value.get_type().map_err(|err| err.reason)? {
        ValueType::Undefined | ValueType::Null => Ok(JsonValue::Null),
        ValueType::Boolean => {
            // SAFETY: `get_type` just confirmed this value is a JS boolean.
            let b: bool = unsafe { value.cast() }.map_err(|err| err.reason)?;
            Ok(JsonValue::Bool(b))
        }
        ValueType::Number => {
            // SAFETY: `get_type` just confirmed this value is a JS number.
            let n: f64 = unsafe { value.cast() }.map_err(|err| err.reason)?;
            if !n.is_finite() {
                return Err(format!("non-finite number {n} is not supported"));
            }
            // Mirrors napi's own `De::deserialize_any`: a whole number
            // decodes as an integer, everything else as a float.
            Ok(if (n.trunc() - n).abs() < f64::EPSILON {
                JsonValue::Number((n as i64).into())
            } else {
                serde_json::Number::from_f64(n)
                    .map(JsonValue::Number)
                    .unwrap_or(JsonValue::Null)
            })
        }
        ValueType::String => {
            // SAFETY: `get_type` just confirmed this value is a JS string.
            let s: String = unsafe { value.cast() }.map_err(|err| err.reason)?;
            Ok(JsonValue::String(s))
        }
        ValueType::Object => {
            if value.is_buffer().map_err(|err| err.reason)? {
                // SAFETY: `is_buffer` just confirmed this value is a Buffer.
                let bytes: BufferSlice = unsafe { value.cast() }.map_err(|err| err.reason)?;
                Ok(bytes_to_value(&bytes))
            } else if value.is_typedarray().map_err(|err| err.reason)? {
                // SAFETY: `is_typedarray` just confirmed this value is a
                // typed array; `Uint8Array::from_napi_value` itself still
                // rejects one whose element type isn't `Uint8`.
                let bytes: Uint8Array = unsafe { value.cast() }.map_err(|err| err.reason)?;
                Ok(bytes_to_value(&bytes))
            } else if value.is_arraybuffer().map_err(|err| err.reason)? {
                // SAFETY: `is_arraybuffer` just confirmed this value is an
                // ArrayBuffer.
                let bytes: ArrayBuffer = unsafe { value.cast() }.map_err(|err| err.reason)?;
                Ok(bytes_to_value(&bytes))
            } else if value.is_array().map_err(|err| err.reason)? {
                // SAFETY: `is_array` just confirmed this value is a JS array.
                let arr: Array = unsafe { value.cast() }.map_err(|err| err.reason)?;
                let mut elements = Vec::with_capacity(arr.len() as usize);
                for index in 0..arr.len() {
                    let element: Option<Unknown> = arr.get(index).map_err(|err| err.reason)?;
                    elements.push(match element {
                        Some(element) => to_descriptor_value(element)?,
                        None => JsonValue::Null,
                    });
                }
                Ok(JsonValue::Array(elements))
            } else {
                // SAFETY: every other `ValueType::Object` is a plain object.
                let obj: Object = unsafe { value.cast() }.map_err(|err| err.reason)?;
                let mut map = serde_json::Map::new();
                for key in Object::keys(&obj).map_err(|err| err.reason)? {
                    let property: Option<Unknown> = obj.get(&key).map_err(|err| err.reason)?;
                    if let Some(property) = property {
                        map.insert(key, to_descriptor_value(property)?);
                    }
                }
                Ok(JsonValue::Object(map))
            }
        }
        other => Err(format!(
            "{other:?} cannot be represented as a descriptor value"
        )),
    }
}

/// Folds a byte slice into the [`JsonValue::Array`] of `u8` numbers
/// `Vec<u8>`'s own `Deserialize` impl expects -- shared by
/// [`to_descriptor_value`]'s `Buffer`/`Uint8Array`/`ArrayBuffer` branches.
fn bytes_to_value(bytes: &[u8]) -> JsonValue {
    JsonValue::Array(
        bytes
            .iter()
            .map(|byte| JsonValue::Number((*byte).into()))
            .collect(),
    )
}

/// Which [`quadraui::PlatformServices`] dialog a queued [`DeferredDialog`]
/// opens.
enum DialogKind {
    FileOpen,
    FileSave,
    FolderOpen,
}

/// A file/folder dialog [`QuiAppActions::show_file_open_dialog`]/
/// [`QuiAppActions::show_file_save_dialog`]/
/// [`QuiAppActions::show_folder_dialog`] queued, for
/// [`flush_deferred_dialogs`] to open against the live backend right after
/// the dispatch that queued it finishes, then hand the resolved path (or
/// `null` on cancel) to `callback` -- see [`NodeAppLogic::deferred_dialogs`]'s
/// own doc for why this is a queue of its own rather than another
/// [`DeferredAction`] variant.
struct DeferredDialog {
    kind: DialogKind,
    opts: FileDialogOptions,
    callback: NodeCallback,
}

/// The handle [`QuiApp::shell_control`] returns. Every method only queues a
/// request on state shared with the shell content, so it is safe from inside
/// any callback.
#[napi]
pub struct QuiShellControl(Rc<RefCell<ShellRequests>>);

#[napi]
impl QuiShellControl {
    /// Makes the sidebar panel `id` active.
    #[napi(js_name = "showPanel")]
    pub fn show_panel(&self, id: String) {
        self.0.borrow_mut().request_panel(&id);
    }

    /// Makes the bottom-panel tab `id` active, showing the panel.
    #[napi(js_name = "showBottomTab")]
    pub fn show_bottom_tab(&self, id: String) {
        self.0.borrow_mut().request_tab(&id);
    }

    /// Flips the sidebar between shown and hidden.
    #[napi(js_name = "toggleSidebar")]
    pub fn toggle_sidebar(&self) {
        self.0.borrow_mut().push_op(ShellRequest::ToggleSidebar);
    }

    /// Shows or hides the sidebar.
    #[napi(js_name = "setSidebarVisible")]
    pub fn set_sidebar_visible(&self, visible: bool) {
        self.0
            .borrow_mut()
            .push_op(ShellRequest::SetSidebarVisible(visible));
    }

    /// Flips the bottom panel between shown and hidden.
    #[napi(js_name = "toggleBottomPanel")]
    pub fn toggle_bottom_panel(&self) {
        self.0.borrow_mut().push_op(ShellRequest::ToggleBottomPanel);
    }

    /// Shows or hides the bottom panel.
    #[napi(js_name = "setBottomPanelVisible")]
    pub fn set_bottom_panel_visible(&self, visible: bool) {
        self.0
            .borrow_mut()
            .push_op(ShellRequest::SetBottomPanelVisible(visible));
    }
}

/// A handle, returned by `QuiApp::actions()`, that queues a dialog/
/// context-menu/toast/notification/file action for `flush_deferred_actions`
/// (or, for a file/folder dialog, [`flush_deferred_dialogs`]) to apply
/// right after the dispatch that queued it finishes -- the napi-rs analog
/// of `quadraui-py`'s own `QuiAppActions`, exposing the subset of its
/// methods [`DeferredAction`]'s own doc names, plus
/// `showFileOpenDialog`/`showFileSaveDialog`/`showFolderDialog`, which have
/// no `quadraui-py` counterpart yet, and `viewport` (`metrics.rs`), a read
/// rather than a queued action. A registered event handler already
/// holds this `QuiApp`'s one `&mut self` for the whole dispatch that
/// invoked it, so calling, say, `app.showOverlay("toast", ...)` straight
/// from inside it raises `ReentrantCallError` -- see
/// `QuiApp::check_not_dispatching`. Calling the matching method here
/// instead touches no borrow of `QuiApp` itself: each queueing method below
/// decodes and validates its arguments immediately (so a malformed
/// descriptor still raises synchronously, from the handler's own call) and
/// records the already-decoded action on a queue shared with the owning
/// `QuiApp`, rather than applying it right away; `viewport` instead reads
/// a cached value shared the same way, with no queue involved at all.
/// `clipboardReadText`/`clipboardWriteText`/`clipboardReadPrimarySelection`/
/// `clipboardReadImage` (`clipboard.rs`) are a third shape: see
/// [`QuiAppActions::clipboard_write_text`]'s own doc for why those apply
/// straight through the shared clipboard backend instead of either of the
/// above.
///
/// Call `QuiApp::actions()` once up front, from top-level script code, and
/// share the result with whatever closure is registered as the event/tick
/// handler.
#[napi]
pub struct QuiAppActions {
    queue: Rc<RefCell<VecDeque<DeferredAction>>>,
    /// Shares [`NodeAppLogic::deferred_dialogs`] the same way `queue`
    /// shares [`NodeAppLogic::deferred_actions`] -- see
    /// `showFileOpenDialog`/`showFileSaveDialog`/`showFolderDialog`
    /// (`platform.rs`).
    dialogs: Rc<RefCell<VecDeque<DeferredDialog>>>,
    /// Shares [`QuiApp::viewport_cache`] -- see [`ViewportCache`]'s own
    /// doc and [`QuiAppActions::viewport`] (`metrics.rs`).
    viewport_cache: ViewportCache,
    /// Shares `QuiApp`'s own lazily constructed clipboard [`TuiBackend`] --
    /// see that field's doc comment on [`QuiApp`] for why clipboard access
    /// never needs to go through `queue`.
    clipboard: Rc<RefCell<Option<TuiBackend>>>,
}

#[napi]
impl QuiAppActions {
    /// Queues a [`DeferredAction::Notification`] -- same arguments, same
    /// decoding, as `quadraui-py`'s `send_notification`.
    #[napi(js_name = "sendNotification")]
    pub fn send_notification(
        &self,
        title: String,
        body: String,
        urgent: Option<bool>,
        silent: Option<bool>,
        tag: Option<String>,
    ) -> Result<()> {
        let mut n = Notification::new(title, body).with_silent(silent.unwrap_or(false));
        if let Some(tag) = tag {
            n = n.with_tag(tag);
        }
        n.urgent = urgent.unwrap_or(false);
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::Notification(n));
        Ok(())
    }

    /// Queues a [`DeferredAction::OpenPath`] -- same argument as
    /// `quadraui-py`'s `open_path`.
    #[napi(js_name = "openPath")]
    pub fn open_path(&self, path: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::OpenPath(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::RevealInFileManager`] -- same argument as
    /// `quadraui-py`'s `reveal_in_file_manager`.
    #[napi(js_name = "revealInFileManager")]
    pub fn reveal_in_file_manager(&self, path: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RevealInFileManager(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::MoveToTrash`] -- same argument as
    /// `quadraui-py`'s `move_to_trash`.
    #[napi(js_name = "moveToTrash")]
    pub fn move_to_trash(&self, path: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::MoveToTrash(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::RestoreFromTrash`] -- same argument as
    /// `quadraui-py`'s `restore_from_trash`.
    #[napi(js_name = "restoreFromTrash")]
    pub fn restore_from_trash(&self, path: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RestoreFromTrash(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::ApplyUpdateOnQuit`] -- same argument as
    /// `quadraui-py`'s `apply_on_quit`. `handle` is `i64`, not `u64`:
    /// napi-rs has no `FromNapiValue`/`ToNapiValue` for a bare `u64` (unlike
    /// `i64`, which it maps to/from a JS `number`), and every handle this
    /// crate's registries mint (see `quadraui_binding_core::services`'s
    /// module doc) fits well inside `i64::MAX` in practice.
    #[napi(js_name = "applyOnQuit")]
    pub fn apply_on_quit(&self, handle: i64) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::ApplyUpdateOnQuit(handle as u64));
        Ok(())
    }

    /// Queues a [`DeferredAction::EndPowerSaveBlock`] -- same argument as
    /// `quadraui-py`'s `end_power_save_block`. Same `i64`-not-`u64` story
    /// as [`Self::apply_on_quit`].
    #[napi(js_name = "endPowerSaveBlock")]
    pub fn end_power_save_block(&self, handle: i64) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::EndPowerSaveBlock(handle as u64));
        Ok(())
    }

    /// Queues a [`DeferredAction::SetLoginItem`] -- same arguments as
    /// `quadraui-py`'s `set_login_item`.
    #[napi(js_name = "setLoginItem")]
    pub fn set_login_item(
        &self,
        enabled: bool,
        open_hidden: Option<bool>,
        args: Option<Vec<String>>,
    ) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetLoginItem {
                enabled,
                open_hidden: open_hidden.unwrap_or(false),
                args: args.unwrap_or_default(),
            });
        Ok(())
    }

    /// Queues a [`DeferredAction::SetAsDefaultProtocolClient`] -- same
    /// argument as `quadraui-py`'s `set_as_default_protocol_client`.
    #[napi(js_name = "setAsDefaultProtocolClient")]
    pub fn set_as_default_protocol_client(&self, scheme: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetAsDefaultProtocolClient(scheme));
        Ok(())
    }

    /// Queues a [`DeferredAction::RemoveAsDefaultProtocolClient`] -- same
    /// argument as `quadraui-py`'s `remove_as_default_protocol_client`.
    #[napi(js_name = "removeAsDefaultProtocolClient")]
    pub fn remove_as_default_protocol_client(&self, scheme: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RemoveAsDefaultProtocolClient(scheme));
        Ok(())
    }

    /// Queues a [`DeferredAction::BeginDragOut`] -- same arguments as
    /// `quadraui-py`'s `begin_drag_out`.
    #[napi(js_name = "beginDragOut")]
    pub fn begin_drag_out(&self, files: Option<Vec<String>>, text: Option<String>) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::BeginDragOut {
                files: files.unwrap_or_default(),
                text,
            });
        Ok(())
    }

    /// Queues a [`DeferredAction::AddRecentDocument`] -- same argument as
    /// `quadraui-py`'s `add_recent_document`.
    #[napi(js_name = "addRecentDocument")]
    pub fn add_recent_document(&self, path: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::AddRecentDocument(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::ClearRecentDocuments`] -- same argument
    /// (none) as `quadraui-py`'s `clear_recent_documents`.
    #[napi(js_name = "clearRecentDocuments")]
    pub fn clear_recent_documents(&self) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::ClearRecentDocuments);
        Ok(())
    }

    /// Queues a [`DeferredAction::SetDockMenu`] -- same argument, same
    /// decoding, as `quadraui-py`'s `set_dock_menu`. `items` is only
    /// materialized into a [`JsonValue`] here; the actual item-list shape
    /// is decoded by `quadraui_binding_core::set_dock_menu` when
    /// [`flush_deferred_actions`] applies it -- see [`DeferredAction`]'s
    /// own doc for why.
    #[napi(js_name = "setDockMenu")]
    pub fn set_dock_menu(&self, items: Unknown) -> Result<()> {
        let items = to_descriptor_value(items)
            .map_err(|detail| invalid_descriptor_error(format!("setDockMenu: {detail}")))?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetDockMenu(items));
        Ok(())
    }

    /// Queues a [`DeferredAction::SetJumpList`] -- same argument, same
    /// decoding, as `quadraui-py`'s `set_jump_list`. Same decode-at-flush-
    /// time story as [`Self::set_dock_menu`].
    #[napi(js_name = "setJumpList")]
    pub fn set_jump_list(&self, items: Unknown) -> Result<()> {
        let items = to_descriptor_value(items)
            .map_err(|detail| invalid_descriptor_error(format!("setJumpList: {detail}")))?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetJumpList(items));
        Ok(())
    }

    /// Queues a [`DeferredAction::TrayIcon`] -- same argument, same
    /// decoding, as `quadraui-py`'s `set_tray_icon`. `icon` decodes via
    /// [`decode_via_json`], not [`decode_direct`]: a `Buffer`/`Uint8Array`
    /// `{Bytes: ...}` source needs the byte-array materialization
    /// [`to_descriptor_value`] does -- see [`QuiApp::set_tray_icon`]'s own
    /// doc.
    #[napi(js_name = "setTrayIcon")]
    pub fn set_tray_icon(&self, icon: Unknown) -> Result<()> {
        let icon: ImageSource = decode_via_json("setTrayIcon", icon)?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::TrayIcon(icon));
        Ok(())
    }

    /// Queues a [`DeferredAction::TrayTooltip`] -- same argument as
    /// `quadraui-py`'s `set_tray_tooltip`.
    #[napi(js_name = "setTrayTooltip")]
    pub fn set_tray_tooltip(&self, tooltip: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::TrayTooltip(tooltip));
        Ok(())
    }

    /// Queues a [`DeferredAction::TrayMenu`] -- same argument, same
    /// decoding, as `quadraui-py`'s `set_tray_menu`.
    #[napi(js_name = "setTrayMenu")]
    pub fn set_tray_menu(&self, env: Env, items: Unknown) -> Result<()> {
        let items: Vec<ContextMenuItem> = decode_direct(env, "setTrayMenu", items)?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::TrayMenu(items));
        Ok(())
    }

    /// Queues a [`DeferredAction::DocumentEdited`] -- same argument as
    /// `quadraui-py`'s `set_document_edited`.
    #[napi(js_name = "setDocumentEdited")]
    pub fn set_document_edited(&self, edited: bool) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::DocumentEdited(edited));
        Ok(())
    }

    /// Queues a [`DeferredAction::RepresentedFilename`] -- same argument as
    /// `quadraui-py`'s `set_represented_filename`.
    #[napi(js_name = "setRepresentedFilename")]
    pub fn set_represented_filename(&self, path: Option<String>) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RepresentedFilename(path.map(PathBuf::from)));
        Ok(())
    }

    /// Queues a [`DeferredAction::Cursor`] -- same arguments, same
    /// decoding, as `quadraui-py`'s `QuiAppActions.set_cursor`. Unlike
    /// [`QuiApp::set_cursor`], this has no return value: whether the glyph
    /// was actually applied is only observable synchronously, and a
    /// deferred action by definition isn't applied until after this call
    /// returns.
    #[napi(js_name = "setCursor")]
    pub fn set_cursor(&self, shape: String, edge: Option<String>) -> Result<()> {
        let shape: PointerShape = pointer_shape(&shape, edge.as_deref())
            .map_err(|err| invalid_descriptor_error(format!("setCursor: {err}")))?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::Cursor(shape));
        Ok(())
    }

    /// Queues a [`DeferredAction::SetFocus`] -- moves keyboard focus to
    /// the widget `id` names, same as the direct `QuiApp.setFocus`
    /// (`platform.rs`'s `QuiApp::set_focus`). The sanctioned way for
    /// application code to move focus (e.g. a sidebar filter's `Down`
    /// sending it into a tree) during a live `startTui`/`startNative`
    /// session: `app.pushEvent` raises `LiveRunnerActiveError` once one is
    /// running, and the direct `QuiApp.setFocus` can't be called from
    /// inside a handler at all (dispatch already holds this `QuiApp`'s
    /// one `&mut dyn Backend`), but this queues the move the same way
    /// every other `QuiAppActions` method does, applied once the current
    /// dispatch returns. Unlike the direct method, this has no return
    /// value: whether it actually changed anything is only observable
    /// synchronously. An `id` this frame has no tab stop for still takes
    /// effect immediately, but is corrected back to "nothing focused" by
    /// the next render's own resync -- the same outcome a click on a
    /// since-removed widget has.
    #[napi(js_name = "setFocus")]
    pub fn set_focus(&self, id: String) -> Result<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetFocus(WidgetId::new(id)));
        Ok(())
    }
}

/// A thread-safe handle, returned by [`QuiApp::waker`], that a background
/// thread calls `post`/`wake`/`postAfter` on to deliver a value into the
/// owning [`QuiApp`]'s event stream as a `{"User": value}` event and wake
/// whichever loop currently owns it -- `step`/`run`'s drain of queued user
/// events on the next call for the headless path, or promptly (not
/// waiting for the next terminal/native event) while a live `startTui`/
/// `startNative` session is running. See this module's doc's "Live run
/// loop" section and [`QuiApp::waker`]'s own doc for why this needs to be
/// a separate object rather than a method on `QuiApp` itself -- the
/// napi-rs analog of `quadraui-py`'s own `QuiAppWaker`.
///
/// Safe to call from any thread, at any time, including before the owning
/// `QuiApp` has run a single step or after it has exited (a post after
/// exit is simply never observed -- there is no receiver left to drain
/// it). Ordinary `Send + Sync` Rust state (`SharedWaker` is
/// `Arc<Mutex<Arc<dyn Fn(UserPayload) + Send + Sync>>>`), unlike `QuiApp`
/// itself, which napi-rs pins to the thread that created it. The second
/// field mirrors [`QuiApp::wake_notify`] the same way the first mirrors
/// [`QuiApp::current_waker`] -- see this module's doc's "Wake-driven
/// stepping" section.
#[napi]
pub struct QuiAppWaker(SharedWaker, WakeNotify);

impl QuiAppWaker {
    /// Delivers `value` (already materialized into a `Send`-safe
    /// [`JsonValue`]) to the owning `QuiApp`, wrapped in a
    /// [`UserPayload`] -- the plain-Rust core [`Self::post`]'s JS-facing
    /// decode step calls into, and this crate's own background-thread test
    /// coverage calls directly, with no live napi `Env` needed (see
    /// [`Self::post`]'s doc for why a raw JS value can't cross this
    /// boundary at all). Calls [`Self::notify`] afterwards, same as every
    /// other wake path on this type.
    fn post_value(&self, value: JsonValue) {
        let waker = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        waker(UserPayload::new(value));
        self.notify();
    }

    /// Fires the threadsafe function [`QuiApp::arm_wake_notify`] registered
    /// (if any), with no arguments, in non-blocking mode -- queues the call
    /// without waiting for it to actually run on the JS thread, which is
    /// what lets this be called from this method's own background-thread
    /// callers (`post_after`/`wake_after`'s spawned sleep-then-wake thread)
    /// with no risk of deadlocking against a JS thread that is itself
    /// blocked waiting on something this background thread would otherwise
    /// need to produce first.
    fn notify(&self) {
        if let Some(tsfn) = self.1.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            tsfn.call((), ThreadsafeFunctionCallMode::NonBlocking);
        }
    }
}

#[napi]
impl QuiAppWaker {
    /// Delivers `value` to the owning `QuiApp` as a `{"User": value}` event
    /// and wakes whichever loop currently owns it. `value` is converted
    /// through [`to_descriptor_value`] (the same JS-to-`JsonValue` walk
    /// every other decode in this crate uses) *before* this call returns,
    /// not inside whatever thread eventually delivers it -- `Unknown` is
    /// bound to the calling JS thread's `Env` and cannot itself cross a
    /// thread boundary, which is exactly why [`UserPayload`] wraps a plain
    /// [`JsonValue`] here rather than a raw JS value (see this module's
    /// doc's "Live run loop" section).
    #[napi]
    pub fn post(&self, value: Unknown) -> Result<()> {
        let value = to_descriptor_value(value)
            .map_err(|detail| invalid_descriptor_error(format!("post: {detail}")))?;
        self.post_value(value);
        Ok(())
    }

    /// Equivalent to `post(null)`: wakes the owning `QuiApp`'s loop with no
    /// payload of its own, just to make sure a pending state change (e.g.
    /// one a background thread just finished mutating through some other,
    /// already-synchronized channel) is noticed promptly rather than only
    /// on the next poll-interval timeout or unrelated event.
    #[napi]
    pub fn wake(&self) {
        self.post_value(JsonValue::Null);
    }

    /// Schedules `post(value)` to run `delayMs` milliseconds from now, on a
    /// spawned background thread that sleeps for that long and then
    /// delivers -- the JS-level equivalent of `Backend::request_frame_in`'s
    /// "the app itself knows it wants to be woken again in `delay`" timer
    /// contract, reusing this already-`Send + Sync` waker machinery rather
    /// than needing a `Backend` reference reachable from JS at all (there
    /// isn't one -- mirrors `quadraui-py`'s own `QuiAppWaker::post_after`
    /// doc for the same "no reachable handle" story). Returns immediately;
    /// does not block the calling thread.
    #[napi(js_name = "postAfter")]
    pub fn post_after(&self, delay_ms: u32, value: Unknown) -> Result<()> {
        let value = to_descriptor_value(value)
            .map_err(|detail| invalid_descriptor_error(format!("postAfter: {detail}")))?;
        let shared = Arc::clone(&self.0);
        let notify = Arc::clone(&self.1);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(u64::from(delay_ms)));
            let waker = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
            waker(UserPayload::new(value));
            if let Some(tsfn) = notify.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                tsfn.call((), ThreadsafeFunctionCallMode::NonBlocking);
            }
        });
        Ok(())
    }

    /// Equivalent to `postAfter(delayMs, null)` -- see [`Self::wake`]'s doc
    /// for why a payload-free wake is useful on its own.
    #[napi(js_name = "wakeAfter")]
    pub fn wake_after(&self, delay_ms: u32) {
        let shared = Arc::clone(&self.0);
        let notify = Arc::clone(&self.1);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(u64::from(delay_ms)));
            let waker = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
            waker(UserPayload::new(JsonValue::Null));
            if let Some(tsfn) = notify.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                tsfn.call((), ThreadsafeFunctionCallMode::NonBlocking);
            }
        });
    }
}

/// A headless quadraui app, driven entirely from JavaScript/TypeScript.
///
/// Construct it with a `width`/`height` cell grid, register
/// `setHandler`/`setTickHandler`/`setRender` callbacks, and inspect the
/// rendered frame with `screen()`/`screenContains()`.
///
/// A registered handler runs while `step`/`run` holds this app's one `&mut
/// self` for the whole step. napi-rs's own per-instance native-borrow
/// tracking (`napi::bindgen_runtime`'s internal `NativeBorrowState`) already
/// rejects a handler calling straight back into, say, `screen()` on the
/// same instance mid-dispatch, at the FFI boundary, before any of this
/// crate's own code runs -- but that rejection carries a generic napi-rs
/// message ("the same native value cannot be borrowed mutably while another
/// borrow is active"), not one of this crate's own tagged error kinds, and
/// is an implementation detail of the installed napi-rs version rather than
/// a contract this crate's own tests can assert against directly.
/// [`QuiApp::check_not_dispatching`] adds this crate's own explicit,
/// documented, `ReentrantCallError`-tagged guard for the same scenario --
/// defense in depth alongside napi-rs's own, not a replacement for it.
/// `actions()` is the sanctioned way for a handler to request an overlay/OS
/// action instead -- see [`QuiAppActions`]'s own doc.
#[napi]
pub struct QuiApp {
    driver: TuiDriver<AppHost>,
    /// Events queued by `pushKeyEvent`, drained one per `step`/`run` call
    /// (oldest first); a step ticks the app instead when this is empty.
    pending_events: VecDeque<UiEvent>,
    /// Set once a call into `driver` has panicked and been caught by
    /// [`QuiApp::guarded`]. Every method on a poisoned app raises instead of
    /// touching the driver again.
    poisoned: bool,
    /// Set for the duration of every [`QuiApp::guarded`] call (i.e. while a
    /// step/render triggered by this app's own `#[napi]` surface is live) --
    /// see [`QuiApp::check_not_dispatching`] and this struct's own doc for
    /// what this guards against.
    in_dispatch: Cell<bool>,
    /// The live terminal/window takeover `startTui`/`startNative` moved
    /// this app's whole [`NodeAppLogic`] into, if any -- see this module's
    /// doc's "Live run loop" section. `None` until one of them is called,
    /// and again once that runner's own `step` observes
    /// [`StepOutcome::Exited`] (or `stopLive` is called explicitly).
    live: Option<LiveRunner>,
    /// Set the instant [`Self::live`] goes from `Some` back to `None` --
    /// whether because that runner's own `step` observed
    /// [`StepOutcome::Exited`], it failed outright, or [`QuiApp::stop_live`]
    /// tore it down early -- and never cleared again. Once set,
    /// [`QuiApp::step_once`] raises `LiveRunnerExitedError` instead of
    /// falling back to ticking [`Self::driver`]'s own [`NodeAppLogic`]:
    /// `startTui` already moved that logic's handlers/descriptors into the
    /// live session and never moves them back (see `startTui`'s own doc),
    /// so a `step()` call after the session that owned them has ended --
    /// whether a stray extra call or a JS pump loop mistakenly restarted
    /// after seeing `step()` return `false` -- would otherwise silently
    /// spin on that now-empty orphan instead of raising.
    live_exited: Cell<bool>,
    /// The [`Backend::waker`] closure currently reachable through
    /// [`QuiApp::waker`]'s returned handle -- [`Self::driver`]'s own
    /// headless backend's waker until [`Self::live`] is `Some`, swapped to
    /// that live runner's own backend's waker for the duration of its
    /// session. See [`SharedWaker`]'s own doc.
    current_waker: SharedWaker,
    /// The threadsafe function [`Self::arm_wake_notify`] registers, shared
    /// with every [`QuiAppWaker`] handle [`Self::waker`] has ever returned
    /// -- see [`WakeNotify`]'s own doc.
    wake_notify: WakeNotify,
    /// Lazily constructed on the first `clipboardReadText`/
    /// `clipboardWriteText`/... call and then kept alive for this
    /// `QuiApp`'s whole lifetime, independent of whether `startTui`/
    /// `startNative` is (or has ever been) running. [`TuiBackend`]'s
    /// wrapped `TuiClipboard` holds an `arboard::Clipboard` handle that
    /// must stay alive for its Linux X11/Wayland clipboard-serving thread
    /// to keep running: constructing and dropping a fresh `TuiBackend` per
    /// call would risk the clipboard being silently cleared again right
    /// after a write.
    ///
    /// `Rc<RefCell<..>>`, not a bare field, so [`QuiApp::actions`] can hand
    /// a [`QuiAppActions`] a clone of the same cell: clipboard access never
    /// touches `self.driver` (the live `(Backend, NodeAppLogic)` pair a
    /// handler's own dispatch already holds borrowed), so
    /// `QuiAppActions`'s clipboard methods apply straight through this
    /// cell instead of going through the deferred-action queue every other
    /// `QuiAppActions` method uses.
    clipboard: Rc<RefCell<Option<TuiBackend>>>,
}

#[napi]
impl QuiApp {
    /// Creates a new headless app on a `width`x`height` cell grid. Raises if
    /// either is zero.
    ///
    /// With a `shell` config (`runShell`'s shape: `title`, `panels`, an
    /// optional `bottom_panel`, ...) the render callback paints into the main
    /// content area of that shell chrome -- an activity bar, a sidebar and an
    /// optional bottom panel -- instead of the whole viewport. Everything
    /// else on the app (handler, overlays, `startTui`/`startNative`) behaves
    /// as on a plain app; chrome events arrive through
    /// [`Self::set_on_shell_event`] and [`Self::set_on_bottom_panel_event`].
    #[napi(constructor)]
    pub fn new(width: u16, height: u16, shell: Option<Unknown>) -> Result<Self> {
        let host = match shell {
            None => AppHost::default(),
            Some(config) => {
                let diagnostics = quadraui_binding_core::DecodeDiagnostics::warn();
                let shell_config = shell_config_from_descriptor(config, &diagnostics)?;
                AppHost::Shell(shell_app_logic(
                    ShellContent(NodeAppLogic::default()),
                    shell_config,
                ))
            }
        };
        Self::with_host(width, height, host)
    }

    /// Registers `callback` for the shell chrome's `ShellEvent`s (panel
    /// switch, sidebar and bottom-panel resize or hide). Replaces any earlier
    /// callback. Only fires on an app built with [`Self::with_shell`].
    #[napi(js_name = "setOnShellEvent")]
    pub fn set_on_shell_event(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().on_shell_event = Some(callback.create_ref()?);
        Ok(())
    }

    /// Registers `callback` for the shell bottom panel's `BottomPanelEvent`s.
    /// Replaces any earlier callback.
    #[napi(js_name = "setOnBottomPanelEvent")]
    pub fn set_on_bottom_panel_event(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().on_bottom_panel_event = Some(callback.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as the render callback of the shell sidebar's
    /// panel content: a layout tree painted into the sidebar body. Only
    /// painted on an app built with a shell config.
    #[napi(js_name = "setSidebarRender")]
    pub fn set_sidebar_render(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().sidebar_callback = Some(callback.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as the render callback of the shell bottom
    /// panel's active tab: a layout tree painted under the tab strip.
    #[napi(js_name = "setBottomPanelRender")]
    pub fn set_bottom_panel_render(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().bottom_panel_callback = Some(callback.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as the render callback of the shell's title bar:
    /// a layout tree painted into the title-bar bounds. Needs
    /// `has_title_bar` in the shell config.
    #[napi(js_name = "setTitleBarRender")]
    pub fn set_title_bar_render(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().title_bar_callback = Some(callback.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as the render callback of the shell's status
    /// bar: a layout tree painted into the status-bar bounds. Needs
    /// `has_status_bar` in the shell config.
    #[napi(js_name = "setStatusBarRender")]
    pub fn set_status_bar_render(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().status_bar_callback = Some(callback.create_ref()?);
        Ok(())
    }

    /// The shell chrome's activity bar, as a wire-shaped JSON node --
    /// `{"activity_bar": {"id", "top_items", "bottom_items"}}`, each item
    /// `{"id", "text", "title", "is_active", "is_keyboard_selected"}` --
    /// or `null` on a plain app with no shell config. `js/testing.ts`'s
    /// `Harness` folds this into the same widget tree a sidebar/bottom-panel
    /// region gets, so a panel row is addressable by `id`/`text` the way a
    /// sidebar-tab click already is, instead of only by the single-cell
    /// glyph `clickText` hits.
    #[napi(js_name = "activityBarWire")]
    pub fn activity_bar_wire(&self) -> Option<serde_json::Value> {
        match self.driver.app() {
            AppHost::Plain(_) => None,
            AppHost::Shell(host) => Some(activity_bar_wire_json(host.shell_view())),
        }
    }

    /// A handle for changing the shell from app code: show or hide the
    /// sidebar and bottom panel, switch the sidebar panel or bottom-panel
    /// tab. Safe to call from any callback (like [`Self::actions`] it only
    /// queues); the shell applies the changes at its next event or tick.
    #[napi(js_name = "shellControl")]
    pub fn shell_control(&self) -> Result<QuiShellControl> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        Ok(QuiShellControl(Rc::clone(
            &self.driver.app().logic().shell_requests,
        )))
    }

    fn with_host(width: u16, height: u16, host: AppHost) -> Result<Self> {
        let (width, height) = checked_dimensions(width, height)?;
        // `TuiDriver::new` calls `app.setup()` (then an initial `render()`)
        // against this `width`x`height` backend before returning, so
        // `NodeAppLogic::viewport_cache` is already seeded correctly --
        // see `NodeAppLogic::setup`'s own doc.
        let driver = TuiDriver::new(host, width, height);
        let current_waker = Arc::new(Mutex::new(driver.backend().waker()));
        Ok(QuiApp {
            driver,
            pending_events: VecDeque::new(),
            poisoned: false,
            in_dispatch: Cell::new(false),
            live: None,
            live_exited: Cell::new(false),
            current_waker,
            wake_notify: Arc::new(Mutex::new(None)),
            clipboard: Rc::new(RefCell::new(None)),
        })
    }

    /// Registers `callback` as a threadsafe, no-argument notifier
    /// [`QuiAppWaker::notify`] fires every time a handle this app's
    /// [`Self::waker`] has ever returned delivers a post/wake/postAfter/
    /// wakeAfter, from whatever thread that happened on -- see this
    /// module's doc's "Wake-driven stepping" section. `js/index.ts`'s `run`
    /// arms this once per live session to call `step()` promptly instead of
    /// polling on a fixed interval.
    ///
    /// Replaces any callback a previous call armed; there is only ever one
    /// slot. Does **not** raise `LiveRunnerActiveError` while a live
    /// session is running (unlike most configuration methods) -- arming
    /// this is exactly what a live session's own run loop needs to do
    /// right after `startTui`/`startNative` returns.
    #[napi(js_name = "armWakeNotify")]
    pub fn arm_wake_notify(&self, callback: Function<'_, (), ()>) -> Result<()> {
        let tsfn = callback.build_threadsafe_function::<()>().build()?;
        *self.wake_notify.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(tsfn));
        Ok(())
    }

    /// Clears whatever callback [`Self::arm_wake_notify`] last registered, if
    /// any -- a harmless no-op if none is armed. Releases the underlying
    /// `napi_threadsafe_function` (once every [`QuiAppWaker`] clone holding
    /// it is also dropped), unblocking the event loop it was keeping alive.
    #[napi(js_name = "disarmWakeNotify")]
    pub fn disarm_wake_notify(&self) {
        *self.wake_notify.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Resizes the underlying cell grid to `width`x`height`. Raises if
    /// either is zero.
    #[napi]
    pub fn resize(&mut self, env: Env, width: u16, height: u16) -> Result<()> {
        let (width, height) = checked_dimensions(width, height)?;
        self.check_not_live()?;
        self.guarded(env, |app| {
            app.driver.resize(width, height);
            // `TuiDriver::resize` deliberately leaves `Backend::viewport`
            // itself stale until the next render (see that method's own
            // doc) -- read back `width`/`height` directly rather than
            // `app.driver.backend().viewport()`, which would still report
            // the pre-resize size here. Sets `NodeAppLogic::viewport_cache`
            // directly (not through `AppLogic::handle`/`tick`/`render`, none
            // of which run here) -- the "resize, then read before any
            // render" case [`ViewportCache`]'s own doc names.
            let logic = app.driver.app_mut().logic_mut();
            let (_, _, scale) = logic.viewport_cache.get();
            logic
                .viewport_cache
                .set((width as f32, height as f32, scale));
            Ok(())
        })
    }

    /// Queues a synthetic `KeyPressed` event for the character with Unicode
    /// code point `ch`, no modifiers held, not a repeat. Raises if `ch`
    /// isn't a valid Unicode scalar value. Raises `LiveRunnerActiveError`
    /// while `startTui` is active -- a live [`TuiRunner`] reads real
    /// terminal input directly, never this app's own [`Self::pending_events`]
    /// queue, so a synthetic key queued here would simply never be drained.
    #[napi(js_name = "pushKeyEvent")]
    pub fn push_key_event(&mut self, ch: u32) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        let ch = char::from_u32(ch)
            .ok_or_else(|| invalid_char_error(format!("invalid Unicode code point: {ch}")))?;
        self.pending_events.push_back(key_pressed_event(ch));
        Ok(())
    }

    /// Advances the runner by one step: dispatches the oldest event queued
    /// by `pushKeyEvent`, or ticks (invoking a registered tick handler) if
    /// none is queued. With nothing queued, this also renders once after
    /// the tick -- `quadraui_binding_core::step_driver`'s own doc has the
    /// full rationale and cost tradeoff -- so a registered render
    /// callback that raises can surface that error from this call too.
    /// Returns `true` if the app is still running afterwards, `false`
    /// once it has exited.
    #[napi]
    pub fn step(&mut self, env: Env) -> Result<bool> {
        self.guarded(env, |app| app.step_once())
    }

    /// Flushes [`Self::driver`]'s deferred-action/dialog queues against
    /// the current frame and repaints if anything applied -- the same
    /// [`flush_deferred_actions`]/[`flush_deferred_dialogs`] drain
    /// [`NodeAppLogic::handle`]/[`NodeAppLogic::tick`] run right after a
    /// dispatch, called here directly against [`Self::driver`]'s own
    /// backend/logic rather than through either of those, so this never
    /// runs a registered tick handler the way an empty-queue [`Self::step`]
    /// would. Exists for `actions.setFocus`'s own one-shot queued move
    /// (`LayoutOptions.autoFocus`'s first-render call, `js/app/runtime.ts`'s
    /// `_renderOnce`): a live `startTui`/`startNative` session already
    /// settles that move in the background, ticking long before a real key
    /// could physically arrive, but a headless caller with nothing else
    /// queued never ticks at all until its first dispatch -- by which
    /// point that dispatch's own key has already been routed with no
    /// focus to receive it. `js/testing.ts`'s `Harness` calls this once
    /// right after its first render for exactly that reason. Returns
    /// whether anything was applied. Raises `LiveRunnerActiveError` while
    /// `startTui`/`startNative` is active -- see [`Self::screen`]'s doc.
    #[napi]
    pub fn settle(&mut self, env: Env) -> Result<bool> {
        self.check_not_live()?;
        self.guarded(env, |app| {
            let applied = {
                let (backend, host) = app.driver.parts_mut();
                let logic = host.logic_mut();
                let applied = flush_deferred_actions(backend, logic);
                flush_deferred_dialogs(backend, logic) || applied
            };
            take_pending_error(app.driver.app_mut().logic_mut())?;
            if applied {
                app.driver.render();
                take_pending_error(app.driver.app_mut().logic_mut())?;
            }
            Ok(applied)
        })
    }

    /// Runs up to `max_steps` steps (default 1). Stops early once the app
    /// exits. Returns `true` if still running afterwards, `false` once
    /// exited.
    #[napi]
    pub fn run(&mut self, env: Env, max_steps: Option<u32>) -> Result<bool> {
        let steps = max_steps.unwrap_or(1).max(1);
        let mut running = true;
        for _ in 0..steps {
            running = self.guarded(env, |app| app.step_once())?;
            if !running {
                break;
            }
        }
        Ok(running)
    }

    /// Renders the current frame and returns it as a plain-text screen
    /// dump, one row per line. Raises `LiveRunnerActiveError` while
    /// `startTui` is active -- there is no headless frame to dump once this
    /// app's own `NodeAppLogic` has moved into a live [`TuiRunner`]; look
    /// at the real terminal instead.
    #[napi]
    pub fn screen(&mut self, env: Env) -> Result<String> {
        self.check_not_live()?;
        self.guarded(env, |app| {
            app.driver.render();
            take_pending_error(app.driver.app_mut().logic_mut())?;
            Ok(app.driver.screen())
        })
    }

    /// Whether `needle` appears anywhere in the current rendered frame.
    /// Raises `LiveRunnerActiveError` while `startTui` is active -- see
    /// [`Self::screen`]'s doc.
    #[napi(js_name = "screenContains")]
    pub fn screen_contains(&mut self, env: Env, needle: String) -> Result<bool> {
        self.check_not_live()?;
        self.guarded(env, |app| {
            app.driver.render();
            take_pending_error(app.driver.app_mut().logic_mut())?;
            Ok(app.driver.screen_contains(&needle))
        })
    }

    /// Registers `handler` as this app's event handler, called with the
    /// JS-converted payload for every dispatched `UiEvent` -- see
    /// [`NodeEventSink`]'s doc for the payload shape and return-value
    /// contract (only a literal `true`/`false` return has any effect; a
    /// `WindowClose` event's own default flips the other way, per
    /// `window_close_reaction`'s doc). Raises if called re-entrantly from
    /// inside an already-live dispatch, or `LiveRunnerActiveError` once
    /// `startTui` is active -- call this before `startTui`, same as
    /// `quadraui-py`'s own discipline for `run_tui`/`run_native`; see this
    /// module's doc's "Live run loop" section.
    #[napi(js_name = "setHandler")]
    pub fn set_handler(
        &mut self,
        handler: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().handler = Some(handler.create_ref()?);
        Ok(())
    }

    /// Registers `handler` as this app's tick handler, called whenever the
    /// runner advances with no event queued. Raises if called re-entrantly,
    /// or `LiveRunnerActiveError` once `startTui` is active -- see
    /// [`Self::set_handler`]'s doc.
    #[napi(js_name = "setTickHandler")]
    pub fn set_tick_handler(
        &mut self,
        handler: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().on_tick = Some(handler.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as this app's render callback, called once per
    /// frame and expected to return a plain object decodable the same way a
    /// `pushEvent` descriptor is -- a flat map of slot names to descriptors,
    /// or a layout tree (see `quadraui_binding_core::decode_render_output`'s
    /// doc for the flat-vs-tree sniff). This is the only way to show a
    /// descriptor. Raises if called re-entrantly, or
    /// `LiveRunnerActiveError` once `startTui` is active -- see
    /// [`Self::set_handler`]'s doc.
    #[napi(js_name = "setRender")]
    pub fn set_render(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver.app_mut().logic_mut().render_callback = Some(callback.create_ref()?);
        Ok(())
    }

    /// Sets this app's unknown-optional-wire-key policy: `true` turns an
    /// unrecognised *optional* key on a render callback's returned
    /// descriptor (a misspelt `"cursr"`, `"focussed"`, ...) into an
    /// `InvalidDescriptorError` raised out of the render that found it, the
    /// same way a missing required field already does. `false` (the
    /// default) instead reports it through [`Self::set_on_unknown_key`]'s
    /// registered callback, if any, and otherwise decodes unaffected.
    #[napi(js_name = "setStrict")]
    pub fn set_strict(&mut self, strict: bool) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        self.driver
            .app_mut()
            .logic_mut()
            .host
            .wire_diagnostics
            .set_strict(strict);
        Ok(())
    }

    /// Registers `callback` as this app's unknown-optional-wire-key
    /// reporting hook: called as `callback({key, path})` at most once per
    /// distinct `key` for this app's whole lifetime, whenever a render
    /// callback's returned descriptor carries one and [`Self::set_strict`]
    /// hasn't turned that into a raised error instead. Replaces any
    /// callback a previous call registered. Raises if called re-entrantly,
    /// or `LiveRunnerActiveError` once `startTui` is active -- see
    /// [`Self::set_handler`]'s doc.
    #[napi(js_name = "setOnUnknownKey")]
    pub fn set_on_unknown_key(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        let callback = callback.create_ref()?;
        let app = self.driver.app_mut().logic_mut();
        let env = app.env.clone();
        let pending_error = app.pending_error.clone();
        app.host
            .wire_diagnostics
            .set_hook(move |path: &str, key: &str| {
                let Some(env) = env.get() else {
                    return;
                };
                let payload: Unknown<'static> =
                    match env.to_js_value(&serde_json::json!({"key": key, "path": path})) {
                        Ok(value) => value,
                        Err(err) => {
                            record_error(&pending_error, err);
                            return;
                        }
                    };
                let func = match callback.borrow_back(&env) {
                    Ok(func) => func,
                    Err(err) => {
                        record_error(&pending_error, err);
                        return;
                    }
                };
                if let Err(err) = func.call(payload) {
                    record_error(&pending_error, err);
                }
            });
        Ok(())
    }

    /// Returns a [`QuiAppActions`] handle sharing this app's deferred-action
    /// queue -- the sanctioned way for a registered handler/tick callback to
    /// request a dialog/context-menu/toast/notification/file action without
    /// re-entering this `QuiApp`'s own `&mut self` mid-dispatch (which
    /// [`Self::check_not_dispatching`] rejects). Call this once, from
    /// top-level script code, before registering a handler that needs it --
    /// see [`QuiAppActions`]'s own doc. Raises if called re-entrantly (not
    /// because sharing the queue is unsafe, but for the same "obtain once,
    /// up front" discipline every other `QuiApp` method enforces), or
    /// `LiveRunnerActiveError` once `startTui` is active -- call this
    /// before `startTui`; the returned handle keeps working correctly
    /// through the live session regardless (see this module's doc's "Live
    /// run loop" section).
    #[napi]
    pub fn actions(&self) -> Result<QuiAppActions> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        Ok(QuiAppActions {
            queue: Rc::clone(&self.driver.app().logic().deferred_actions),
            dialogs: Rc::clone(&self.driver.app().logic().deferred_dialogs),
            viewport_cache: Rc::clone(&self.driver.app().logic().viewport_cache),
            clipboard: Rc::clone(&self.clipboard),
        })
    }

    /// Test-oriented override for [`BindingHost::now_ms`] -- the headless
    /// clock [`NodeAppLogic::drive_hover_tooltip`] feeds
    /// [`BindingHost::drive_hover_tooltip`]'s own `now_ms` parameter.
    /// `ms` pins it to that absolute millisecond value until the next call
    /// to this method; omitting it (`undefined`) reverts to the real wall
    /// clock. Lets a test drive the hover-tooltip delay and auto-dismiss
    /// deadlines deterministically -- advancing past
    /// `tooltipDelayMs`/`tooltipAutoDismissMs` by raising `ms` -- instead
    /// of a real `setTimeout` wait.
    #[napi(js_name = "setTestClockMs")]
    pub fn set_test_clock_ms(&mut self, env: Env, ms: Option<u32>) -> Result<()> {
        self.guarded(env, |app| {
            app.driver
                .app()
                .logic()
                .host
                .set_test_clock_ms(ms.map(u64::from));
            Ok(())
        })
    }

    /// Reads back `id`'s current widget state -- a `Tree`/`List`/
    /// `DataTable`'s cursor + scroll, a `Split`'s ratio, a `TabBar`'s
    /// active tab index, or a `Tree`'s expanded row paths, whichever apply
    /// -- the shape [`quadraui_binding_core::widget_state_snapshot`]
    /// resolves, camelCased via [`WidgetStateJs`]. `id` names exactly one
    /// widget kind in practice, so the returned object only ever has one
    /// group of fields populated. Returns `null` when no widget painted
    /// this frame keeps state under `id` and no split ratio is stored for
    /// it.
    #[napi(js_name = "widgetState")]
    pub fn widget_state(&self, env: Env, id: String) -> Result<Unknown<'static>> {
        let snapshot = widget_state_snapshot(&self.driver.app().logic().engine, WidgetId::new(id))
            .map(WidgetStateJs::from);
        encode_via_json(env, "widgetState", &snapshot)
    }

    /// The absolute rect `id` painted this frame, as `{x, y, width,
    /// height}` in cell units -- the real target a click must land inside
    /// to reach it, read from the engine's own painted-layout record
    /// ([`quadraui::primitive::PaintedWidgets::painted_layout`]) rather
    /// than re-derived from the text it renders (which can repeat
    /// elsewhere on screen, e.g. a heading above a same-named button).
    /// `null` when no widget painted `id` this frame -- hidden, never
    /// rendered, or carrying no `id` at all (an anonymous widget is never
    /// recorded, so it has no rect to report here regardless).
    #[napi(js_name = "widgetRect")]
    pub fn widget_rect(&self, id: String) -> Option<serde_json::Value> {
        let target = WidgetId::new(id);
        let rect = quadraui::primitive::with_painted_widgets(|painted| {
            painted.painted_layout(&target).map(|(rect, _)| rect)
        })?;
        Some(rect_to_json(rect))
    }

    /// The absolute rect of one [`quadraui::Toolbar`] button this frame, as
    /// `{x, y, width, height}` in cell units: top-level item `item` of
    /// `bar`'s own `buttons`, or (`child` given) that item's `Group` child
    /// `child`. Resolves through the same painted-layout record
    /// [`Self::widget_rect`] does, via
    /// [`quadraui::primitives::toolbar::ToolbarSubPart::sub_target`] --
    /// a toolbar button has no `id` of its own in the paint record (only
    /// the bar itself does), so this is the one case `widgetRect` can't
    /// cover. `null` when `bar` didn't paint this frame, or the named item/
    /// child is not currently on screen (clipped by overflow, a group with
    /// fewer children than `child` names).
    #[napi(js_name = "toolbarButtonRect")]
    pub fn toolbar_button_rect(
        &self,
        bar: String,
        item: u32,
        child: Option<u32>,
    ) -> Option<serde_json::Value> {
        let bar_id = WidgetId::new(bar);
        let part = match child {
            Some(child) => quadraui::primitives::toolbar::ToolbarSubPart::GroupChild {
                item: item as usize,
                child: child as usize,
            },
            None => quadraui::primitives::toolbar::ToolbarSubPart::Button(item as usize),
        };
        let rect = quadraui::primitive::with_painted_widgets(|painted| {
            painted.painted_sub_rect(&bar_id, part.sub_target())
        })?;
        Some(rect_to_json(rect))
    }

    /// The absolute rect of one activity-bar row this frame -- a panel's
    /// or bottom item's own icon cell, by its panel `id` -- resolved
    /// through the same painted-layout sub-rect record
    /// [`Self::toolbar_button_rect`] reads.
    ///
    /// The `SubTarget` index a row answers to is its position in *this
    /// frame's own* [`quadraui::primitives::activity_bar::ActivityBarLayout::hit_regions`]
    /// (same order as `visible_items`, which
    /// [`quadraui::primitives::activity_bar::ActivityBar::sub_regions`] enumerates
    /// verbatim), not `bottom_items.len() + <panel index>`: a bar that
    /// overflows a short viewport drops whichever rows don't fit
    /// ([`quadraui::primitives::activity_bar::ActivityBar::layout`] skips
    /// non-`Action` items and any row clipped to zero height), so a
    /// fixed arithmetic offset would point at the wrong row -- or the
    /// wrong panel's rect entirely -- once a row upstream of `id` is
    /// missing. Reading the actual painted
    /// [`quadraui::primitives::activity_bar::ActivityBarPrimitiveLayout`]
    /// back out via [`quadraui::primitive::PaintedWidgets::painted_layout`]
    /// finds `id`'s real row, or correctly answers `None` when that row
    /// didn't paint this frame.
    ///
    /// `null` on a plain app with no shell config, when `id` names
    /// neither a panel nor a bottom item, or when the row isn't currently
    /// on screen. `js/testing.ts`'s `Harness.clickPanel` clicks through
    /// this, so a panel switch in a test is driven the same real
    /// mouse-click round trip every other click helper uses.
    #[napi(js_name = "activityBarItemRect")]
    pub fn activity_bar_item_rect(&self, id: String) -> Option<serde_json::Value> {
        let AppHost::Shell(_) = self.driver.app() else {
            return None;
        };
        let target = WidgetId::new(id);
        let bar_id = WidgetId::new(quadraui::compose::app_shell::APP_SHELL_ACTIVITY_BAR_ID);
        let rect = quadraui::primitive::with_painted_widgets(|painted| {
            let (_, layout) = painted.painted_layout(&bar_id)?;
            let bar_layout = layout
                .downcast_ref::<quadraui::primitives::activity_bar::ActivityBarPrimitiveLayout>(
            )?;
            let idx = bar_layout.layout.hit_regions.iter().position(|(_, hit)| {
                matches!(hit, quadraui::ActivityBarHit::Item(hit_id) if *hit_id == target)
            })?;
            painted.painted_sub_rect(&bar_id, quadraui::interactive::SubTarget(idx as u64))
        })?;
        Some(rect_to_json(rect))
    }

    /// Queues a [`UiEvent`] decoded from a JS object, drained one per
    /// `step`/`run` call the same way a `pushKeyEvent`-queued event is.
    /// Raises `InvalidDescriptorError` on a shape mismatch. Goes through
    /// [`decode_via_json`] rather than [`decode_direct`] because `UiEvent`
    /// carries two variants ([`UiEvent::Accelerator`],
    /// [`UiEvent::GlobalShortcut`]) whose payload is a newtype-struct
    /// identifier ([`quadraui::AcceleratorId`], [`quadraui::GlobalShortcutId`]).
    /// Raises `LiveRunnerActiveError` once `startTui` is active -- a live
    /// [`TuiRunner`] drains real terminal input, never this app's own
    /// [`Self::pending_events`] queue, so a synthetic event queued here
    /// would simply never be drained; see [`Self::push_key_event`]'s doc.
    #[napi(js_name = "pushEvent")]
    pub fn push_event(&mut self, descriptor: Unknown) -> Result<()> {
        self.check_not_dispatching()?;
        self.check_not_live()?;
        let event: UiEvent = decode_via_json("pushEvent", descriptor)?;
        self.pending_events.push_back(event);
        Ok(())
    }

    /// Moves this app's whole [`NodeAppLogic`] into a real
    /// `quadraui::tui::TuiRunner` -- a live terminal takeover, the napi-rs
    /// analog of `quadraui-py`'s blocking `run_tui`, but non-blocking: this
    /// call only negotiates the terminal and swaps [`Self::current_waker`]
    /// to the new live backend's own waker, then returns immediately.
    /// Drive it forward by calling `step()`/`run()` repeatedly from JS,
    /// e.g. from a `setInterval`/`setImmediate` loop (see `js/index.ts`'s
    /// `pump` helper) -- see this module's doc's "Live run loop" section
    /// for why this must never be a blocking pump the way `quadraui-py`'s
    /// `run_tui` is.
    ///
    /// `mouse` mirrors `quadraui-py`'s own `run_tui(mouse=...)`: `true`
    /// (the default) captures the mouse for this app's own hit testing;
    /// pass `false` to leave the terminal's native text selection usable
    /// instead.
    ///
    /// Raises `LiveRunnerActiveError` if a live session is already
    /// running. Raises `InternalError` if the terminal takeover itself
    /// fails (no real tty -- see `quadraui-py/tests/test_run_tui.py`'s own
    /// doc for exactly when that happens), in which case this app's prior
    /// configuration (handlers, inserted descriptors) is lost the same way
    /// `quadraui-py`'s `run_tui` loses it on the same failure
    /// (`std::mem::take` already moved it out before the takeover
    /// attempt), leaving [`Self::driver`] usable but empty. The same data
    /// loss applies once a *successful* session ends too, whether its own
    /// `step` observes [`StepOutcome::Exited`] or [`Self::stop_live`] tears
    /// it down early: neither moves the handlers/descriptors back onto
    /// [`Self::driver`], and [`Self::live_exited`]'s sticky flag then
    /// raises `LiveRunnerExitedError` on any further `step()`/`run()`
    /// rather than silently ticking that now-empty orphan -- and, via
    /// [`Self::check_live_not_exited`], on a second `startTui`/`startNative`
    /// call too, rather than opening a second session around that same
    /// now-empty orphan.
    #[napi(js_name = "startTui")]
    pub fn start_tui(&mut self, env: Env, mouse: Option<bool>) -> Result<()> {
        self.check_not_live()?;
        self.check_live_not_exited()?;
        self.guarded(env, |app| {
            let app_logic = std::mem::take(app.driver.app_mut());
            let config = if mouse.unwrap_or(true) {
                RunConfig::default()
            } else {
                RunConfig::no_mouse()
            };
            let runner = TuiRunner::new_with(app_logic, config)
                .map_err(|err| internal_error(format!("startTui: {err}")))?;
            // Read the waker off `runner`'s own backend before it is
            // boxed/wrapped in `LiveRunner::Tui` -- `start_native`'s own
            // `gtk` arm reads `GtkRunner::waker()` the same way, just
            // through that type's own narrower accessor rather than a full
            // `backend()` seam (see `LiveRunner`'s own doc).
            let waker = runner.backend().waker();
            *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()) = waker;
            app.live = Some(LiveRunner::Tui(Box::new(runner)));
            Ok(())
        })
    }

    /// Moves this app's whole [`NodeAppLogic`] into a real native window --
    /// `quadraui::gtk::GtkRunner` on the `gtk` feature,
    /// `quadraui::macos::MacRunner` on the `macos` feature (only when also
    /// built for a macOS `target_os`), or `quadraui::win::WinRunner` on the
    /// `win` feature (only when also built for a Windows `target_os`) --
    /// `gtk` wins when more than one native feature is enabled, then
    /// `macos`, then `win`, mirroring `quadraui-py`'s own `run_native`
    /// priority. Non-blocking like [`Self::start_tui`]: this call only
    /// builds the window and returns immediately, wrapping the moved
    /// [`NodeAppLogic`] in [`NativeExitPolicy`] so a handler-less
    /// `WindowClose` still exits the window (mirroring `quadraui-py`'s own
    /// `NativeAppLogic`) -- see this module's doc's "Live run loop"
    /// section for the overall discipline.
    ///
    /// `title`/`app_id`/`icon_name`/`single_instance` mirror
    /// `quadraui-py`'s own `run_native` arguments; which ones apply
    /// depends on which native feature actually built this binary (`gtk`
    /// uses all four, `macos`/`win` ignore `app_id` -- there is no
    /// `GApplication`-style id on either platform -- and `single_instance`,
    /// since neither `MacRunner::new_with` nor this binding's own
    /// `WinRunner::new_with` call wires it).
    ///
    /// `width`/`height` request the window's initial size in the runner's
    /// native units, resolved by [`native_initial_size`]: both or neither,
    /// and a zero in either keeps the runner's default. Exactly one of the
    /// two raises `InvalidDimensionsError` before any takeover attempt. A
    /// valid request is forwarded to the active runner's
    /// `RunConfig::with_initial_size` (`gtk` via [`gtk_run_config`],
    /// `macos` and `win` directly in their arms).
    ///
    /// On the `macos` feature without `gtk` also enabled,
    /// [`NativeExitPolicy`] downgrades any other `Reaction::Exit` to a
    /// sticky `exit_requested` flag instead of letting it reach AppKit's
    /// `[NSApp terminate:]` and end the whole process before this session
    /// could; [`LiveRunner::step`] folds that flag into the
    /// [`StepOutcome`] it returns, so [`Self::step_once`]'s own
    /// [`StepOutcome::Exited`] handling already covers it.
    ///
    /// On the `gtk` feature, this swaps [`Self::current_waker`] exactly
    /// like [`Self::start_tui`] does, onto `GtkRunner::waker()` -- the one
    /// closure that runner captures off its own live `GtkBackend` before
    /// `activate` moves the rest of it into that window's event-controller
    /// closures. On the `macos`/`win` features it swaps too, just through
    /// a different seam: neither `MacRunner` nor `WinRunner` exposes a
    /// comparable post-construction accessor once the moved `AppLogic` is
    /// behind it, so [`NodeAppLogic::setup`] stashes `backend`'s own
    /// [`Backend::waker`] into [`NodeAppLogic::captured_waker`] while it
    /// still can (every runner calls `setup` synchronously, before
    /// construction returns), and this arm reads it back right after
    /// `MacRunner::new_with`/`WinRunner::new_with` returns.
    ///
    /// On the `win` feature, [`LiveRunner::step`] drives `WinRunner::step()`
    /// exactly once per call and never its blocking `pump()` -- the same
    /// non-blocking discipline this module's doc's "Live run loop" section
    /// describes for every variant. But that single call is not immune to
    /// Win32's own nested message loop: dragging this window's standard
    /// (non-CSD; see `quadraui::win::run`'s module doc) title bar or resize
    /// border sends `WM_NCLBUTTONDOWN`, which `wndproc` does not intercept,
    /// so it falls through to `DefWindowProcW` -- and `DefWindowProcW`'s own
    /// handling of that message is a synchronous modal loop that pumps
    /// `WM_SIZE`/`WM_PAINT` reentrantly (repainting the window live as the
    /// user drags) but does not return control to `WinRunner::step()`, and
    /// therefore not to the JS caller that invoked it, until the user
    /// releases the mouse button. A concurrent `setTimeout`/`setInterval`
    /// cannot fire for the whole duration of that one drag, since the one
    /// libuv reactor this process shares stays blocked inside that single
    /// `step()` call the entire time -- an OS-level property of the
    /// standard window frame, not something a future change to this
    /// binding's own pump cadence could route around without replacing
    /// that frame with a custom one `quadraui::win` paints itself.
    ///
    /// Raises `LiveRunnerActiveError` if a live session is already
    /// running. Raises `NoNativeBackendError` if this binary was built
    /// with none of the `gtk`/`macos`/`win` features; on `target_os =
    /// "linux"` that message names GTK >= 4.10 specifically rather than
    /// the generic feature list, since GTK is Linux's only native backend
    /// -- this is the error a `@quadraui/node-linux-x64-gnu` install
    /// raises once `js/index.ts`'s loader has fallen back to its GTK-free
    /// addon. On `target_os = "macos"`/`"windows"` the message instead
    /// names that platform's own `macos`/`win` feature and the
    /// `build:native` npm script that passes it -- `npm run build`'s
    /// default build carries none of the three, so this is the arm a
    /// plain from-source build on either platform hits even though a
    /// real window is one rebuild away. On the `gtk` feature,
    /// raises `NoDisplayError` if no display is reachable (no
    /// `DISPLAY`/`WAYLAND_DISPLAY`) or `InvalidAppIdError` if `appId` is
    /// given and is not a valid `GApplication` id -- both checked before
    /// `GtkRunner::new_with` is ever called, since that call has no way to
    /// fail gracefully on either condition (see [`no_display_error`]'s own
    /// doc). Raises `InternalError` if the `macos`/`win` feature is enabled
    /// but this binary was not built for that feature's own native
    /// `target_os` (a `cargo build`/`check` run that only type-checks the
    /// forwarded dependency graph -- see `Cargo.toml`'s own comment) --
    /// there is no real runner to hand off to in that case regardless of
    /// what this call passes -- or if the real takeover itself fails (not
    /// on the main thread on `macos`, a `WinRunner::new_with` failure on
    /// `win`). This app's prior configuration (handlers, inserted
    /// descriptors) is lost on any failure past the `gtk` pre-flight checks
    /// the same way [`Self::start_tui`]'s own doc describes, since
    /// `std::mem::take` already moved it out before the takeover attempt
    /// where one was actually made. Also raises `LiveRunnerExitedError`,
    /// via [`Self::check_live_not_exited`], on a second `startTui`/
    /// `startNative` call after an earlier session on this app has already
    /// ended -- see [`Self::start_tui`]'s own doc for why.
    #[napi(js_name = "startNative")]
    #[allow(clippy::too_many_arguments)]
    pub fn start_native(
        &mut self,
        env: Env,
        title: Option<String>,
        app_id: Option<String>,
        icon_name: Option<String>,
        single_instance: Option<bool>,
        width: Option<u32>,
        height: Option<u32>,
    ) -> Result<()> {
        self.check_not_live()?;
        self.check_live_not_exited()?;
        // Validated before any arm moves this app's `NodeAppLogic` out, so
        // a malformed size leaves the app exactly as configured.
        let initial_size = native_initial_size(width, height)?;
        self.guarded(env, |app| {
            #[cfg(feature = "gtk")]
            {
                // Both checked before `mem::take` moves this app's
                // `NodeAppLogic` out: either failure must leave this app's
                // handlers/descriptors exactly as configured, since there
                // is no real takeover attempt to blame the loss on --
                // mirrors `quadraui-py`'s own `run_native` ordering.
                if !quadraui::gtk::display_available() {
                    return Err(no_display_error(
                        "startNative found no display to open a window on (no \
                         DISPLAY/WAYLAND_DISPLAY)",
                    ));
                }
                if let Some(app_id) = &app_id {
                    if !quadraui::gtk::app_id_is_valid(app_id) {
                        return Err(invalid_app_id_error(format!(
                            "startNative's appId {app_id:?} is not a valid GApplication id \
                             (see https://developer.gnome.org/documentation/tutorials/application-id.html)"
                        )));
                    }
                }
                let app_logic = std::mem::take(app.driver.app_mut());
                let state = NativeLiveState {
                    env: app_logic.logic().env.clone(),
                    pending_error: app_logic.logic().pending_error.clone(),
                };
                let config = gtk_run_config(app_id, title, icon_name, single_instance, initial_size);
                let runner = quadraui::gtk::GtkRunner::new_with(
                    NativeExitPolicy { inner: app_logic },
                    config,
                );
                // Unlike `Mac`/`Win`, `GtkRunner` does expose a
                // `Backend::waker`-reachable accessor (`GtkRunner::waker`),
                // captured off its own live window before `activate` moved
                // the real `GtkBackend` into that window's event-controller
                // closures -- see that method's own doc. Swapping it in
                // here mirrors `start_tui`'s own swap, so a `waker()`
                // handle obtained before, during, or after this call
                // delivers into this session's own event stream rather
                // than the dormant headless queue -- restored by
                // `stop_live`/`step_once` once this session ends, exactly
                // like `start_tui`'s own swap is.
                let waker = runner.waker();
                *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()) = waker;
                app.live = Some(LiveRunner::Gtk(runner, state));
                Ok(())
            }

            #[cfg(all(feature = "macos", target_os = "macos", not(feature = "gtk")))]
            {
                // `app_id`/`icon_name`/`single_instance` have no macOS
                // analog; accepted for signature parity with the `gtk`
                // build and silently ignored here, mirroring
                // `quadraui-py`'s own `run_native`.
                let _ = (&app_id, &icon_name, single_instance);
                if objc2::MainThreadMarker::new().is_none() {
                    return Err(internal_error(
                        "startNative must be called from the main thread to open a window on \
                         macOS",
                    ));
                }
                let app_logic = std::mem::take(app.driver.app_mut());
                let state = NativeLiveState {
                    env: app_logic.logic().env.clone(),
                    pending_error: app_logic.logic().pending_error.clone(),
                };
                // Cloned before `MacRunner::new_with` moves `app_logic`
                // itself -- the same `Rc` `app_logic.setup()` writes into,
                // synchronously, inside that call (see
                // `NodeAppLogic::captured_waker`'s own doc). `take()` right
                // after reads back the one `Backend::waker` this live
                // session's `MacBackend` will ever hand out, since nothing
                // outside `MacRunner` can reach it again once this call
                // returns.
                let captured_waker = app_logic.logic().captured_waker.clone();
                let exit_requested = Rc::new(Cell::new(false));
                let mut config = quadraui::macos::RunConfig::new(
                    title.unwrap_or(quadraui::macos::RunConfig::default().title),
                );
                if let Some((width, height)) = initial_size {
                    config = config.with_initial_size(width, height);
                }
                let runner = quadraui::macos::MacRunner::new_with(
                    NativeExitPolicy {
                        inner: app_logic,
                        exit_requested: exit_requested.clone(),
                    },
                    config,
                );
                // Unlike `Win`, whose own runner exposes no comparable
                // hook either but is out of this issue's scope, swapping
                // this in mirrors `start_tui`'s/the `gtk` arm's own swap:
                // a `waker()` handle obtained before, during, or after
                // this call now delivers into this session's own event
                // stream rather than the dormant headless queue --
                // restored by `stop_live`/`step_once` once this session
                // ends, exactly like those swaps are.
                if let Some(waker) = captured_waker.take() {
                    *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()) = waker;
                }
                app.live = Some(LiveRunner::Mac(runner, state, exit_requested));
                Ok(())
            }

            // Reachable only when the `macos` feature is enabled on a
            // non-Apple `target_os` -- e.g. a `cargo check -p quadraui-node
            // --features macos` typecheck run on Linux or Windows.
            // `quadraui::macos` is itself gated on `target_os = "macos"`,
            // so there is no runner to hand off to here; this arm exists
            // only to keep `startNative` buildable on other hosts, never
            // to run for real.
            #[cfg(all(feature = "macos", not(feature = "gtk"), not(target_os = "macos")))]
            {
                let _ = (&app, &title, &app_id, &icon_name, single_instance, &initial_size);
                Err(internal_error(
                    "startNative with the macos feature requires building for a macOS \
                     target_os; this binary was built for a different platform",
                ))
            }

            #[cfg(all(
                feature = "win",
                target_os = "windows",
                not(feature = "gtk"),
                not(feature = "macos")
            ))]
            {
                // `app_id`/`icon_name` have no Windows analog;
                // `single_instance` has no effect on `WinRunner::new_with`
                // (only `win::run::run` wires it) -- all three accepted
                // for signature parity and silently ignored, mirroring
                // `quadraui-py`'s own `run_native`.
                let _ = (&app_id, &icon_name, single_instance);
                let app_logic = std::mem::take(app.driver.app_mut());
                let state = NativeLiveState {
                    env: app_logic.logic().env.clone(),
                    pending_error: app_logic.logic().pending_error.clone(),
                };
                // Cloned before `WinRunner::new_with` moves `app_logic`
                // itself -- the same `Rc` `app_logic.setup()` writes into,
                // synchronously, inside that call (see
                // `NodeAppLogic::captured_waker`'s own doc). `take()` right
                // after reads back the one `Backend::waker` this live
                // session's `WinBackend` will ever hand out, since nothing
                // outside `WinRunner` can reach it again once this call
                // returns.
                let captured_waker = app_logic.logic().captured_waker.clone();
                let defaults = quadraui::win::RunConfig::default();
                let mut config = quadraui::win::RunConfig::new(title.unwrap_or(defaults.title));
                if let Some((width, height)) = initial_size {
                    config = config.with_initial_size(width, height);
                }
                // SAFETY: mirrors `quadraui-py`'s own `run_native`:
                // constructed and stepped on the same OS thread for its
                // whole lifetime, with no other window on that thread --
                // exactly what this `guarded` call does.
                let runner = unsafe {
                    quadraui::win::WinRunner::new_with(
                        NativeExitPolicy { inner: app_logic },
                        &config,
                    )
                }
                .map_err(|err| internal_error(format!("startNative: {err}")))?;
                // Mirrors the `macos` arm's own swap: a `waker()` handle
                // obtained before, during, or after this call now delivers
                // into this session's own event stream rather than the
                // dormant headless queue -- restored by `stop_live`/
                // `step_once` once this session ends, exactly like those
                // swaps are.
                if let Some(waker) = captured_waker.take() {
                    *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()) = waker;
                }
                app.live = Some(LiveRunner::Win(runner, state));
                Ok(())
            }

            // Reachable only when the `win` feature is enabled on a
            // non-Windows `target_os`. `quadraui::win::WinRunner` is
            // itself gated on `target_os = "windows"`, so there is no
            // runner to hand off to here -- see the `macos` arm above's
            // own doc for why this exists.
            #[cfg(all(
                feature = "win",
                not(feature = "gtk"),
                not(feature = "macos"),
                not(target_os = "windows")
            ))]
            {
                let _ = (&app, &title, &app_id, &icon_name, single_instance, &initial_size);
                Err(internal_error(
                    "startNative with the win feature requires building for a Windows \
                     target_os; this binary was built for a different platform",
                ))
            }

            // On Linux this is the shape of the `@quadraui/node-linux-x64-gnu`
            // package's GTK-free addon: either the real `js/index.ts` loader
            // fallback (its own GTK-enabled addon failed to load -- missing
            // `libgtk-4.so.1`, a GTK older than it was built against) or a
            // from-source build with no `gtk-ext`/`gtk` feature. GTK is the
            // only native backend this crate has for Linux, so the message
            // names it and its version floor directly rather than the
            // generic `gtk`/`macos`/`win` list the other `target_os`
            // keeps below -- there is no other feature a Linux build could
            // have enabled instead.
            #[cfg(all(
                not(any(feature = "gtk", feature = "macos", feature = "win")),
                target_os = "linux"
            ))]
            {
                let _ = (&app, &title, &app_id, &icon_name, single_instance, &initial_size);
                Err(no_native_backend_error(
                    "startNative needs the system GTK 4 libraries (>= 4.10), which this build \
                     of @quadraui/node could not load -- install libgtk-4-1 (Debian/Ubuntu), \
                     gtk4 (Fedora/Arch), or use startTui() instead",
                ))
            }

            // `npm run build`'s default `napi build --platform --release`
            // carries no native feature on any platform (see `Cargo.toml`'s
            // own comment on why none of `gtk`/`macos`/`win` is a Cargo
            // `default` feature) -- a plain from-source build on macOS or
            // Windows lands here even though this host could open a real
            // window. The message names the exact feature and the
            // `build:native` script (`package.json`) that passes it, so
            // fixing this is one command rather than a guess at which of
            // the three features applies.
            #[cfg(all(
                not(any(feature = "gtk", feature = "macos", feature = "win")),
                target_os = "macos"
            ))]
            {
                let _ = (&app, &title, &app_id, &icon_name, single_instance, &initial_size);
                Err(no_native_backend_error(
                    "startNative needs this binary built with the macos feature -- run `npm \
                     run build:native` (or `napi build --platform --release --features \
                     macos`), or use startTui() instead",
                ))
            }

            #[cfg(all(
                not(any(feature = "gtk", feature = "macos", feature = "win")),
                target_os = "windows"
            ))]
            {
                let _ = (&app, &title, &app_id, &icon_name, single_instance, &initial_size);
                Err(no_native_backend_error(
                    "startNative needs this binary built with the win feature -- run `npm run \
                     build:native` (or `napi build --platform --release --features win`), or \
                     use startTui() instead",
                ))
            }

            #[cfg(all(
                not(any(feature = "gtk", feature = "macos", feature = "win")),
                not(any(target_os = "linux", target_os = "macos", target_os = "windows"))
            ))]
            {
                let _ = (&app, &title, &app_id, &icon_name, single_instance, &initial_size);
                Err(no_native_backend_error(
                    "startNative requires this binary to be built with the gtk, macos, or win \
                     feature -- none is enabled",
                ))
            }
        })
    }

    /// Tears down a live `startTui`/`startNative` session early, without
    /// waiting for its own `step` to observe [`StepOutcome::Exited`] on its
    /// own (e.g. the terminal's native close/interrupt) -- the `LiveRunner`
    /// variant's own `Drop` impl (`TuiRunner`'s restores raw mode/the
    /// alternate screen) runs as this app's [`Self::live`] is replaced with
    /// `None`. Returns whether a live session was actually running (`false`
    /// is not an error -- calling this with no live session active is a
    /// harmless no-op). This app's
    /// prior configuration (handlers/descriptors `startTui` moved out) does
    /// not come back -- see [`Self::live_exited`]'s own doc, which this
    /// also sets, so a later `step()`/`run()` raises `LiveRunnerExitedError`
    /// rather than silently ticking the now-empty orphan.
    ///
    /// On a live [`LiveRunner::Gtk`] session, calls `request_exit()` and
    /// one more `step()` before dropping the runner -- `GtkRunner` has no
    /// `Drop` teardown of its own (see that type's own doc), so without
    /// this the window would stay open, frozen and unresponsive, until the
    /// whole Node process exits, rather than actually closing. `TuiRunner`
    /// restores the terminal on `Drop` already; `MacRunner`/`WinRunner`
    /// have no comparable `request_exit()` to call here (the same
    /// asymmetry `quadraui-py`'s own native loops document).
    #[napi(js_name = "stopLive")]
    pub fn stop_live(&mut self, env: Env) -> Result<bool> {
        self.guarded(env, |app| {
            let live = app.live.take();
            let was_live = live.is_some();
            if let Some(mut live) = live {
                request_exit_before_drop(&mut live);
                drop(live);
                app.live_exited.set(true);
                app.restore_headless_waker();
            }
            Ok(was_live)
        })
    }

    /// Returns a [`QuiAppWaker`] handle: a thread-safe, `Send + Sync`
    /// object a background thread can call `post`/`wake`/`postAfter` on to
    /// deliver a value back into this app's event stream as a
    /// `{"User": value}` event, waking whichever loop currently owns it --
    /// see this module's doc's "Live run loop" section and
    /// [`QuiAppWaker`]'s own doc.
    ///
    /// Raises if this app is poisoned (an earlier caught panic -- see
    /// [`Self::guarded`]) rather than handing out a handle anyway: every
    /// other `QuiApp` method routes through `guarded`, which already
    /// refuses a poisoned app, and this is the one direct `&self` read of
    /// [`Self::current_waker`] that would otherwise skip that check.
    /// Unlike most other configuration methods, this does **not** raise
    /// while a live session is running. During a `startTui` session, or a
    /// `startNative` session on the `gtk` feature, [`Self::current_waker`]
    /// has been swapped to the live runner's own backend waker, so a
    /// handle obtained then still posts correctly -- during a
    /// `startNative` session on `macos`/`win` it has not (see
    /// [`QuiApp::start_native`]'s own doc for why), so a handle obtained
    /// then posts into the dormant headless queue instead, never actually
    /// delivered.
    #[napi]
    pub fn waker(&self) -> Result<QuiAppWaker> {
        if self.poisoned {
            return Err(poisoned_error(
                "this QuiApp is poisoned by an earlier caught panic and can no longer be used",
            ));
        }
        Ok(QuiAppWaker(
            Arc::clone(&self.current_waker),
            Arc::clone(&self.wake_notify),
        ))
    }

    /// Which native *feature* (if any) this build was compiled with -- `gtk`
    /// wins over `macos`, and both win over `win`, when more than one is
    /// enabled, mirroring [`Self::start_native`]'s own priority order. A
    /// build configuration report, not a promise that a window can
    /// actually open: `"macos"`/`"win"` is reported for any `target_os`,
    /// including a Linux/Windows typecheck build where `startNative` can
    /// only raise `InternalError` for the platform mismatch. Lets a test
    /// tell builds apart without the backend-specific side effects
    /// `startNative` itself would have (opening a real window, a
    /// `GApplication` id check that only applies to GTK, ...) -- the
    /// napi-rs analog of `quadraui-py`'s own `_NATIVE_BACKEND` module
    /// attribute. Not part of the stable JS API.
    #[napi(js_name = "nativeBackend")]
    pub fn native_backend() -> Option<String> {
        #[cfg(feature = "gtk")]
        return Some("gtk".to_string());
        #[cfg(all(feature = "macos", not(feature = "gtk")))]
        return Some("macos".to_string());
        #[cfg(all(feature = "win", not(feature = "gtk"), not(feature = "macos")))]
        return Some("win".to_string());
        #[cfg(not(any(feature = "gtk", feature = "macos", feature = "win")))]
        return None;
    }
}

impl QuiApp {
    /// Raises `ReentrantCallError` if called while a step/render triggered
    /// by this app's own `#[napi]` surface is still live (see
    /// [`Self::in_dispatch`] and this struct's own doc) -- the first thing
    /// every method on this class does, whether or not it goes on to call
    /// [`Self::guarded`] itself.
    fn check_not_dispatching(&self) -> Result<()> {
        if self.in_dispatch.get() {
            return Err(reentrant_call_error(
                "cannot call a QuiApp method from inside this same app's own registered \
                 handler/tick/render callback -- use actions() to request an overlay/OS \
                 action instead",
            ));
        }
        Ok(())
    }

    /// Raises `LiveRunnerActiveError` if `startTui`/`startNative` is
    /// currently running on this app -- see this module's doc's "Live run
    /// loop" section. Every method on `QuiApp`
    /// (in this module and in the sibling `overlays`/`accelerators`/
    /// `theme`/`metrics`/`platform` modules) that reaches into
    /// [`Self::driver`] directly -- its headless backend or the
    /// [`NodeAppLogic`] `startTui` leaves behind -- calls this first: once
    /// `startTui` has moved this app's own `NodeAppLogic` into
    /// [`Self::live`], mutating or reading [`Self::driver`] again would
    /// silently touch the emptied, orphaned logic and the dormant backend
    /// left behind instead of the live session actually running, rather
    /// than raising a clear error. `step`/`run` (which drive
    /// [`Self::live`] itself) and `waker` (which only ever reads an
    /// already-shared `Arc` that keeps working correctly regardless of
    /// where the `NodeAppLogic` it was obtained from now lives) are the
    /// only exceptions and do not call this. `clipboard.rs`'s methods are
    /// a deliberate, documented exception too: they resolve against
    /// `self.driver.backend()`'s own clipboard regardless of a live
    /// session, by design -- see that module's own doc. [`Self::widget_state`]
    /// (a read-only accessor) and [`Self::set_test_clock_ms`] (a
    /// test-only hook) also skip this call today; unlike the exceptions
    /// above, that is an acknowledged gap rather than a documented design
    /// choice -- each would read or affect the orphaned, default
    /// [`Self::driver`] rather than the live session during `startTui`/
    /// `startNative`, the same silent-wrong-answer failure mode this
    /// guard exists to turn into `LiveRunnerActiveError`.
    fn check_not_live(&self) -> Result<()> {
        if self.live.is_some() {
            return Err(live_runner_active_error(
                "cannot call this method while startTui/startNative is active -- configure \
                 handlers and descriptors, and obtain actions()/waker() handles, before \
                 calling startTui/startNative",
            ));
        }
        Ok(())
    }

    /// Raises `LiveRunnerExitedError` if a `startTui`/`startNative` session
    /// has already run to completion on this app -- [`Self::start_tui`]/
    /// [`Self::start_native`]'s own extra guard, called right after
    /// [`Self::check_not_live`]. Without this, a second call after
    /// [`Self::live_exited`] is set would pass `check_not_live` (`self.live`
    /// is `None` again by then) and `std::mem::take` an empty, `Default`-d
    /// [`NodeAppLogic`] into a brand new window/terminal session that can
    /// never be stepped -- `step()`/`run()` already refuse to drive it
    /// (see [`Self::live_exited`]'s own doc), so that window could only
    /// ever sit there inert until [`Self::stop_live`] closes it. Mirrors
    /// `quadraui-py`'s own `native_consumed` → `NativeAlreadyRunError`
    /// guard on `run_native`, reusing `LiveRunnerExitedError` rather than a
    /// new tag: both describe the same fact -- this app's one live session
    /// has already ended -- from the two sides (`step`/`run` driving it
    /// further vs. starting a second one) of the same sticky flag.
    fn check_live_not_exited(&self) -> Result<()> {
        if self.live_exited.get() {
            return Err(live_runner_exited_error(
                "startTui/startNative already ran once on this QuiApp; its handlers and \
                 descriptors were moved into the session that call opened, so there is \
                 nothing left for a second call to show",
            ));
        }
        Ok(())
    }

    /// Writes `env` into whichever cell is currently driving this app --
    /// [`LiveRunner::set_env`] if a live session is running, otherwise
    /// [`Self::driver`]'s headless [`NodeAppLogic::env`] directly -- so a
    /// registered handler/tick/render callback reached through either
    /// [`Self::step_once`] or a direct [`Self::driver`] call (gated by
    /// [`Self::check_not_live`]) has a live `Env` to call back into JS
    /// with. See [`NodeAppLogic::env`]'s doc.
    fn set_active_env(&mut self, env: Env) {
        match self.live.as_mut() {
            Some(live) => live.set_env(env),
            None => self.driver.app_mut().logic_mut().env.set(Some(env)),
        }
    }

    /// Points [`Self::current_waker`] back at [`Self::driver`]'s own
    /// headless backend's waker -- called once a live session's own `step`
    /// observes [`StepOutcome::Exited`] (or [`Self::stop_live`] tears one
    /// down early), undoing [`Self::start_tui`]'s swap to that session's
    /// own backend's waker, or [`Self::start_native`]'s `gtk` arm's
    /// equivalent swap onto `GtkRunner::waker()`. A harmless no-op on
    /// `macos`/`win`, which never swapped [`Self::current_waker`] away
    /// from this in the first place.
    fn restore_headless_waker(&self) {
        *self.current_waker.lock().unwrap_or_else(|e| e.into_inner()) =
            self.driver.backend().waker();
    }

    /// Runs `body` on `self`, catching a Rust panic instead of letting it
    /// propagate as napi-rs's own generic panic-to-`Error` conversion (which
    /// stops the process aborting but does not poison this handle). On
    /// success returns `body`'s result unchanged; on a panic, poisons this
    /// app and raises an `Error` carrying [`panic_message`]'s text. If this
    /// app is already poisoned (an earlier call panicked) or already
    /// dispatching (see [`Self::check_not_dispatching`]), raises without
    /// running `body` at all -- mirrors `quadraui-py`'s `QuiApp::guarded`,
    /// plus the reentrancy guard PyO3's own runtime borrow check makes
    /// unnecessary there. `env` is stashed via [`Self::set_active_env`]
    /// before `body` runs, so a registered handler/tick/render callback
    /// `body` reaches (via `step_once`/`driver.render()`) has a live `Env`
    /// to call back into JS with -- see [`NodeAppLogic::env`]'s doc.
    fn guarded<T>(&mut self, env: Env, body: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.check_not_dispatching()?;
        core_guarded(
            self,
            |s| s.poisoned,
            |s| s.poisoned = true,
            |s| {
                s.set_active_env(env);
                s.in_dispatch.set(true);
            },
            |s| s.in_dispatch.set(false),
            |failure| match failure {
                GuardedFailure::Poisoned => poisoned_error(
                    "this QuiApp is poisoned by an earlier caught panic and can no longer be used",
                ),
                GuardedFailure::Panic(msg) => panic_error(msg),
            },
            body,
        )
    }

    /// Dispatches the oldest queued event, or ticks if none is queued, then
    /// surfaces any pending error a callback recorded while handling it.
    /// Returns whether the app is still running. With no live session
    /// ([`Self::live`] is `None`) and none having ever ended
    /// ([`Self::live_exited`] is unset), drains [`Self::driver`]'s queue/
    /// backend via [`step_driver`], exactly as before `startTui` existed.
    /// Raises `LiveRunnerExitedError` instead if a live session once ran
    /// here and has since ended -- see [`Self::live_exited`]'s own doc.
    /// With a live session currently running, instead takes one
    /// non-blocking [`LiveRunner::step`] pass -- never a blocking `pump`,
    /// since that would freeze the one libuv reactor this whole process
    /// shares (see this module's doc's "Live run loop" section) -- and,
    /// once that pass reports [`StepOutcome::Exited`] (or itself fails),
    /// drops [`Self::live`], sets [`Self::live_exited`], and restores
    /// [`Self::current_waker`] to the headless path via
    /// [`Self::restore_headless_waker`].
    fn step_once(&mut self) -> Result<bool> {
        let Some(live) = self.live.as_mut() else {
            if self.live_exited.get() {
                return Err(live_runner_exited_error(
                    "the live startTui/startNative session this app once held has already \
                     ended -- construct a new QuiApp to run another one",
                ));
            }
            let running = step_driver(&mut self.driver, &mut self.pending_events);
            take_pending_error(self.driver.app_mut().logic_mut())?;
            return Ok(running);
        };
        let step_result = live.step();
        // Take any callback-raised error before possibly dropping `live`
        // below -- once dropped, there is no more `NodeAppLogic`/
        // `NativeLiveState` left to read it back off of.
        let pending = live.take_error();
        let outcome = match step_result {
            Ok(outcome) => outcome,
            Err(err) => {
                self.live = None;
                self.live_exited.set(true);
                self.restore_headless_waker();
                pending?;
                return Err(internal_error(format!("step: {err}")));
            }
        };
        pending?;
        // `StepOutcome` is `#[non_exhaustive]` (today: `Continue`/`Exited`)
        // -- an equality check against the one variant that needs
        // teardown, mirroring `quadraui-py`'s own `run_tui`/`run_native`
        // pump loops, stays correct against a future third variant without
        // this crate needing a wildcard arm that silently swallows it.
        if outcome == StepOutcome::Exited {
            self.live = None;
            self.live_exited.set(true);
            self.restore_headless_waker();
            Ok(false)
        } else {
            Ok(true)
        }
    }
}

// ─── ShellApp / `QuiApp.runShell` ───────────────────────────────────────────
//
// See the module doc's "ShellApp / `QuiApp.runShell`" section for the
// overall shape; the items below are its pieces.

/// `WidgetId` string `quadraui::compose::bottom_panel::BottomPanel::tab_bar`
/// gives the `TabBar` it paints -- fixed, not per-config, so
/// [`QuiShellApp::bottom_panel_tab_center`] can name it directly. Mirrors
/// `quadraui-py`'s own `BOTTOM_PANEL_TABS_WIDGET_ID`.
const BOTTOM_PANEL_TABS_WIDGET_ID: &str = "bottom-panel:tabs";

/// Registered JS callbacks, the live `Env` for whichever [`QuiShellApp`]
/// method call is currently driving it, and the last callback-raised error
/// for one [`QuiShellApp`] session. Shared (via `Rc<RefCell<_>>`) between
/// the [`QuiShellApp`] a caller holds and the [`NodeShellApp`] moved into
/// its driver -- the napi-rs analog of `quadraui-py`'s own `ShellState`;
/// see this module's "ShellApp / `QuiApp.runShell`" doc for why a side
/// channel is needed at all.
#[derive(Default)]
struct ShellState {
    /// Invoked with the JS-converted event payload for every event
    /// [`NodeShellApp::handle`] receives -- i.e. every event the shell
    /// chrome itself didn't consume. `None` leaves such events unhandled,
    /// same as a plain `QuiApp` with no `setHandler` call.
    handler: Option<NodeCallback>,
    /// Invoked with no meaningful argument whenever [`NodeShellApp::tick`]
    /// fires with no event queued, mirroring [`QuiApp::setTickHandler`].
    on_tick: Option<NodeCallback>,
    /// Invoked with no meaningful argument once per frame; its return
    /// value, if a JS array of strings, becomes the lines of a single
    /// `TextDisplay` painted into `ShellLayout::main_content_bounds`.
    /// `None` paints nothing into the main content area -- the shell
    /// chrome still renders either way.
    render_content: Option<NodeCallback>,
    /// Invoked with one JS-converted `ShellEvent` payload (via
    /// `Env::to_js_value`, using `ShellEvent`'s own `Serialize` impl)
    /// whenever [`ShellApp::on_shell_event_ctx`] fires -- a panel switch,
    /// the sidebar being hidden/resized, the bottom panel being
    /// resized/hidden, or a bottom-item (no-panel) activity-bar click.
    on_shell_event: Option<NodeCallback>,
    /// Invoked with one JS-converted `BottomPanelEvent` payload (via
    /// `Env::to_js_value`, using `BottomPanelEvent`'s own `Serialize` impl)
    /// whenever [`ShellApp::on_bottom_panel_event`] fires. Only ever fires
    /// when this app's `config` included a `"bottom_panel"` entry.
    on_bottom_panel_event: Option<NodeCallback>,
    /// The live `Env` for whichever [`QuiShellApp`] method call is
    /// currently driving this app, set by [`QuiShellApp::guarded`] right
    /// before it steps into the driver -- the `ShellState` counterpart of
    /// [`NodeAppLogic::env`], needed here because [`ErasedShellDriver`]
    /// has no `app_mut()` seam a shell driver could stash it on directly.
    env: Option<Env>,
    /// Set by any of the callbacks above when the JS callable they invoke
    /// raises, or when this binding's own JS-value conversion fails.
    /// [`QuiShellApp::step_once`] takes this and re-raises it out of
    /// `step`/`run`, mirroring [`NodeAppLogic::pending_error`]; see
    /// [`ShellState::record_error`] for the first-error-wins policy every
    /// write goes through.
    pending_error: Option<Error>,
}

impl ShellState {
    /// Records `err` as this session's pending error, but only if no
    /// earlier error already claimed the slot -- [`record_pending_error`]'s
    /// "first error wins" contract, mirroring the free [`record_error`]
    /// function's own use of it. A method here (not a free function, like
    /// [`record_error`]) since `ShellState` holds its `pending_error` as a
    /// plain field rather than its own `Rc<RefCell<_>>`.
    fn record_error(&mut self, err: Error) {
        record_pending_error(&mut self.pending_error, err);
    }
}

/// The [`ShellApp`] [`QuiApp::run_shell`] drives: a thin napi-rs bridge
/// from its hooks to the JS callables held in a shared [`ShellState`] --
/// the napi-rs analog of `quadraui-py`'s own `PyShellApp`.
struct NodeShellApp {
    state: Rc<RefCell<ShellState>>,
}

impl NodeShellApp {
    /// Borrows `state` just long enough to pull out the live `Env` (`Copy`,
    /// so no borrow survives the call) and re-borrow the callback named by
    /// `pick`, if any, converting it to a callable [`Function`] via
    /// [`FunctionRef::borrow_back`] before the borrow is dropped -- the
    /// returned `Function` holds no reference back into `state`, so a
    /// callback invoked through it is free to record an error on `state`
    /// (via [`ShellState::record_error`]) without conflicting with this
    /// borrow. Returns `None` with nothing recorded when either no `Env`
    /// is live yet or no callback is registered under `pick`; records an
    /// error and returns `None` if `borrow_back` itself fails.
    fn callback<'scope>(
        state: &Rc<RefCell<ShellState>>,
        pick: impl FnOnce(&ShellState) -> &Option<NodeCallback>,
        env: &'scope Env,
    ) -> Option<Function<'scope, Unknown<'static>, Unknown<'static>>> {
        let borrowed = state.borrow();
        let callback = pick(&borrowed).as_ref()?;
        match callback.borrow_back(env) {
            Ok(func) => Some(func),
            Err(err) => {
                drop(borrowed);
                state.borrow_mut().record_error(err);
                None
            }
        }
    }
}

impl ShellApp for NodeShellApp {
    fn render_content(&self, backend: &mut dyn Backend, layout: &ShellLayout) {
        let Some(env) = self.state.borrow().env else {
            return;
        };
        let Some(func) = Self::callback(&self.state, |s| &s.render_content, &env) else {
            return;
        };
        let placeholder: Unknown<'static> = match env.to_js_value(&JsonValue::Null) {
            Ok(value) => value,
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                return;
            }
        };
        match func.call(placeholder) {
            Ok(result) => {
                if let Ok(lines) = env.from_js_value::<Vec<String>, _>(result) {
                    let td = text_display_from_lines(WidgetId::new("shell:content"), lines);
                    backend.draw_dyn(layout.main_content_bounds, &td, &());
                }
            }
            Err(err) => self.state.borrow_mut().record_error(err),
        }
    }

    fn handle(
        &mut self,
        event: UiEvent,
        _backend: &mut dyn Backend,
        _ctx: &ShellContext,
    ) -> Reaction {
        let Some(env) = self.state.borrow().env else {
            return Reaction::Continue;
        };
        let Some(func) = Self::callback(&self.state, |s| &s.handler, &env) else {
            return Reaction::Continue;
        };
        let render_content_present = self.state.borrow().render_content.is_some();
        let payload = match encode_via_json(env, "handle", &event) {
            Ok(value) => value,
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                return Reaction::Exit;
            }
        };
        match func.call(payload) {
            Ok(result) if matches!(event, UiEvent::WindowClose) => {
                window_close_reaction(bool_from_return(result), render_content_present)
            }
            Ok(result) => {
                callback_reaction_for_render(bool_from_return(result), render_content_present)
            }
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                Reaction::Exit
            }
        }
    }

    fn on_shell_event_ctx(&mut self, event: &ShellEvent, _ctx: &ShellContext) {
        let Some(env) = self.state.borrow().env else {
            return;
        };
        let Some(func) = Self::callback(&self.state, |s| &s.on_shell_event, &env) else {
            return;
        };
        let payload: Unknown<'static> = match env.to_js_value(event) {
            Ok(value) => value,
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                return;
            }
        };
        if let Err(err) = func.call(payload) {
            self.state.borrow_mut().record_error(err);
        }
    }

    fn on_bottom_panel_event(&mut self, event: &BottomPanelEvent) {
        let Some(env) = self.state.borrow().env else {
            return;
        };
        let Some(func) = Self::callback(&self.state, |s| &s.on_bottom_panel_event, &env) else {
            return;
        };
        let payload: Unknown<'static> = match env.to_js_value(event) {
            Ok(value) => value,
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                return;
            }
        };
        if let Err(err) = func.call(payload) {
            self.state.borrow_mut().record_error(err);
        }
    }

    fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
        let Some(env) = self.state.borrow().env else {
            return Reaction::Continue;
        };
        let Some(func) = Self::callback(&self.state, |s| &s.on_tick, &env) else {
            return Reaction::Continue;
        };
        let render_content_present = self.state.borrow().render_content.is_some();
        let placeholder: Unknown<'static> = match env.to_js_value(&JsonValue::Null) {
            Ok(value) => value,
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                return Reaction::Exit;
            }
        };
        match func.call(placeholder) {
            Ok(result) => {
                callback_reaction_for_render(bool_from_return(result), render_content_present)
            }
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                Reaction::Exit
            }
        }
    }
}

/// Takes and returns this session's pending callback-raised error, if any
/// -- the `ShellState` counterpart of [`take_pending_error`].
fn take_pending_shell_error(state: &Rc<RefCell<ShellState>>) -> Result<()> {
    core_take_pending_error(&mut state.borrow_mut().pending_error)
}

/// Decodes `runShell`'s `config` object into a [`ShellConfig`] via the
/// language-neutral decoder in `quadraui_binding_core`, through the same
/// [`decode_via_core`] materialization every other kind-dispatched decoder
/// in this crate uses -- `&serde_json::Value` implements
/// `serde::Deserializer` directly, so [`decode_shell_config`] is handed the
/// materialized value with no further wrapper. The napi-rs analog of
/// `quadraui-py`'s own `shell_config_from_dict`. `diagnostics` is
/// `runShell`'s own `strict`/`onUnknownKey` session -- see
/// [`QuiApp::run_shell`]'s own doc.
fn shell_config_from_descriptor(
    descriptor: Unknown,
    diagnostics: &quadraui_binding_core::DecodeDiagnostics,
) -> Result<ShellConfig> {
    decode_via_core("runShell", descriptor, |value| {
        decode_shell_config(value, diagnostics)
    })
}

/// Headless [`ShellApp`]-backed app: a ShellView (activity bar + sidebar +
/// optional bottom-panel tab strip) around JS-registered content and event
/// handlers. Built by [`QuiApp::run_shell`] -- there is no public
/// constructor on this type itself, mirroring how `quadraui-py`'s own
/// `QuiShellApp` is only ever reached through `QuiApp.run_shell`.
#[napi]
pub struct QuiShellApp {
    driver: Box<dyn ErasedShellDriver>,
    state: Rc<RefCell<ShellState>>,
    /// Mirrors [`QuiApp::pending_events`] -- queued by `pushEvent`/
    /// `pushKeyEvent`/`pushClick`, drained one per `step`/`run` call.
    pending_events: VecDeque<UiEvent>,
    /// Mirrors [`QuiApp::poisoned`].
    poisoned: bool,
    /// Mirrors [`QuiApp::in_dispatch`].
    in_dispatch: Cell<bool>,
}

#[napi]
impl QuiShellApp {
    /// Registers `handler` as the callable invoked (with the JS-converted
    /// event payload) for every event the shell chrome itself didn't
    /// consume. Replaces any previously registered handler. Raises if
    /// called re-entrantly.
    #[napi(js_name = "setHandler")]
    pub fn set_handler(
        &mut self,
        handler: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.state.borrow_mut().handler = Some(handler.create_ref()?);
        Ok(())
    }

    /// Registers `handler` as the no-argument callable invoked by
    /// `step`/`run` whenever it advances with no event queued. Replaces
    /// any previously registered tick handler. Raises if called
    /// re-entrantly.
    #[napi(js_name = "setTickHandler")]
    pub fn set_tick_handler(
        &mut self,
        handler: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.state.borrow_mut().on_tick = Some(handler.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as the no-argument render callback invoked
    /// once per frame; its return value, if a JS array of strings, becomes
    /// the lines of a single-line-per-entry `TextDisplay` painted into the
    /// shell's main content area. Replaces any previously registered
    /// content callback. Raises if called re-entrantly.
    #[napi(js_name = "setRenderContent")]
    pub fn set_render_content(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.state.borrow_mut().render_content = Some(callback.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as the callable invoked with one JS-converted
    /// `ShellEvent` payload whenever a panel switch, sidebar show/hide/
    /// resize, or bottom-panel resize/hide occurs. Raises if called
    /// re-entrantly.
    #[napi(js_name = "setOnShellEvent")]
    pub fn set_on_shell_event(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.state.borrow_mut().on_shell_event = Some(callback.create_ref()?);
        Ok(())
    }

    /// Registers `callback` as the callable invoked with one JS-converted
    /// `BottomPanelEvent` payload whenever the bottom-panel tab strip is
    /// interacted with. Only ever fires when this app's `config` included
    /// a `"bottom_panel"` entry. Raises if called re-entrantly.
    #[napi(js_name = "setOnBottomPanelEvent")]
    pub fn set_on_bottom_panel_event(
        &mut self,
        callback: Function<'_, Unknown<'static>, Unknown<'static>>,
    ) -> Result<()> {
        self.check_not_dispatching()?;
        self.state.borrow_mut().on_bottom_panel_event = Some(callback.create_ref()?);
        Ok(())
    }

    /// Decodes `descriptor` into a `UiEvent` and queues it for the next
    /// `step`/`run` call. Raises `InvalidDescriptorError` on a shape
    /// mismatch.
    #[napi(js_name = "pushEvent")]
    pub fn push_event(&mut self, descriptor: Unknown) -> Result<()> {
        self.check_not_dispatching()?;
        let event: UiEvent = decode_via_json("pushEvent", descriptor)?;
        self.pending_events.push_back(event);
        Ok(())
    }

    /// Queues a synthetic `KeyPressed` event for the character with
    /// Unicode code point `ch`, no modifiers held, not a repeat. Raises if
    /// `ch` isn't a valid Unicode scalar value.
    #[napi(js_name = "pushKeyEvent")]
    pub fn push_key_event(&mut self, ch: u32) -> Result<()> {
        self.check_not_dispatching()?;
        let ch = char::from_u32(ch)
            .ok_or_else(|| invalid_char_error(format!("invalid Unicode code point: {ch}")))?;
        self.pending_events.push_back(key_pressed_event(ch));
        Ok(())
    }

    /// Queues a synthetic `MouseDown` + `MouseUp` left-click at `(x, y)`,
    /// in the backend's native (cell) units -- the same coordinates
    /// `ShellLayout`'s bounds (as JS-converted by `setOnShellEvent`'s
    /// payloads and this binding's own `find`) are expressed in. Use this
    /// to drive sidebar-toggle / panel-switch / bottom-panel-tab clicks
    /// from JS without hand-building two raw `pushEvent` descriptors.
    #[napi(js_name = "pushClick")]
    pub fn push_click(&mut self, x: f64, y: f64) -> Result<()> {
        self.check_not_dispatching()?;
        self.pending_events
            .extend(click_down_up_events(x as f32, y as f32));
        Ok(())
    }

    /// Resizes the underlying cell grid to `width`x`height`. Raises if
    /// either is zero.
    #[napi]
    pub fn resize(&mut self, env: Env, width: u16, height: u16) -> Result<()> {
        let (width, height) = checked_dimensions(width, height)?;
        self.guarded(env, |app| {
            app.driver.resize(width, height);
            Ok(())
        })
    }

    /// Advances the runner by one step, mirroring [`QuiApp::step`]'s
    /// queued-event / tick order (a `runShell` app has no waker/`User`
    /// event path, so there is no posted-value step to interleave). With
    /// nothing queued, this also renders once after the tick -- see
    /// [`QuiApp::step`]'s own doc for why -- so it can re-raise whatever a
    /// registered `render` callback itself raises, not only an event/tick
    /// handler's own exception. Returns `true` if still running, `false`
    /// once exited. Re-raises whatever exception a registered callback
    /// raised while handling this step.
    #[napi]
    pub fn step(&mut self, env: Env) -> Result<bool> {
        self.guarded(env, |app| app.step_once())
    }

    /// Runs up to `max_steps` steps (default 1). Stops early once the app
    /// exits. Returns `true` if still running afterwards, `false` once
    /// exited -- mirrors [`QuiApp::run`].
    #[napi]
    pub fn run(&mut self, env: Env, max_steps: Option<u32>) -> Result<bool> {
        let steps = max_steps.unwrap_or(1).max(1);
        let mut running = true;
        for _ in 0..steps {
            running = self.guarded(env, |app| app.step_once())?;
            if !running {
                break;
            }
        }
        Ok(running)
    }

    /// Returns the currently rendered screen as plain text, one line per
    /// row, mirroring `TuiDriver::screen`.
    #[napi]
    pub fn screen(&self) -> String {
        self.driver.screen()
    }

    /// Whether `needle` appears anywhere in the currently rendered screen.
    #[napi(js_name = "screenContains")]
    pub fn screen_contains(&self, needle: String) -> bool {
        self.driver.screen_contains(&needle)
    }

    /// The `(x, y)` cell position of the first occurrence of `needle` in
    /// the currently rendered screen, or `None` if it isn't present.
    #[napi]
    pub fn find(&self, needle: String) -> Option<(f64, f64)> {
        self.driver.find(&needle).map(|(x, y)| (x as f64, y as f64))
    }

    /// The `(x, y)` cell position of the center of bottom-panel tab
    /// `tab_idx` (`0` = first tab, in `config["bottom_panel"]["tabs"]`
    /// order), or `None` if this app's `config` had no `"bottom_panel"`,
    /// or `tabIdx` is out of range or scrolled out of view. A tab's label
    /// can repeat elsewhere on screen (or coincide with another tab's), so
    /// this resolves against the tab bar's own cached layout -- the same
    /// disambiguation [`Self::find`]'s doc warns a text needle can't give
    /// -- rather than `find(label)`.
    #[napi(js_name = "bottomPanelTabCenter")]
    pub fn bottom_panel_tab_center(&self, tab_idx: u32) -> Option<(f64, f64)> {
        self.driver
            .tab_center(
                &WidgetId::new(BOTTOM_PANEL_TABS_WIDGET_ID),
                tab_idx as usize,
            )
            .map(|(x, y)| (x as f64, y as f64))
    }

    /// Mirrors [`QuiApp::widget_rect`] -- see that method's own doc.
    #[napi(js_name = "widgetRect")]
    pub fn widget_rect(&self, id: String) -> Option<serde_json::Value> {
        let target = WidgetId::new(id);
        let rect = quadraui::primitive::with_painted_widgets(|painted| {
            painted.painted_layout(&target).map(|(rect, _)| rect)
        })?;
        Some(rect_to_json(rect))
    }

    /// Mirrors [`QuiApp::toolbar_button_rect`] -- see that method's own doc.
    #[napi(js_name = "toolbarButtonRect")]
    pub fn toolbar_button_rect(
        &self,
        bar: String,
        item: u32,
        child: Option<u32>,
    ) -> Option<serde_json::Value> {
        let bar_id = WidgetId::new(bar);
        let part = match child {
            Some(child) => quadraui::primitives::toolbar::ToolbarSubPart::GroupChild {
                item: item as usize,
                child: child as usize,
            },
            None => quadraui::primitives::toolbar::ToolbarSubPart::Button(item as usize),
        };
        let rect = quadraui::primitive::with_painted_widgets(|painted| {
            painted.painted_sub_rect(&bar_id, part.sub_target())
        })?;
        Some(rect_to_json(rect))
    }
}

impl QuiShellApp {
    /// Mirrors [`QuiApp::check_not_dispatching`].
    fn check_not_dispatching(&self) -> Result<()> {
        if self.in_dispatch.get() {
            return Err(reentrant_call_error(
                "cannot call a QuiShellApp method from inside this same app's own registered \
                 handler/tick/render callback",
            ));
        }
        Ok(())
    }

    /// Mirrors [`QuiApp::guarded`], stashing `env` on this app's shared
    /// [`ShellState`] (rather than on an `AppLogic` field reachable via
    /// `driver.app_mut().logic_mut()`, which `Box<dyn ErasedShellDriver>` has no seam
    /// for) before `body` runs, so a registered handler/tick/render
    /// callback `body` reaches has a live `Env` to call back into JS with.
    fn guarded<T>(&mut self, env: Env, body: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.check_not_dispatching()?;
        core_guarded(
            self,
            |s| s.poisoned,
            |s| s.poisoned = true,
            |s| {
                s.state.borrow_mut().env = Some(env);
                s.in_dispatch.set(true);
            },
            |s| s.in_dispatch.set(false),
            |failure| {
                match failure {
                GuardedFailure::Poisoned => poisoned_error(
                    "this QuiShellApp is poisoned by an earlier caught panic and can no longer be used",
                ),
                GuardedFailure::Panic(msg) => panic_error(msg),
            }
            },
            body,
        )
    }

    /// Mirrors [`QuiApp::step_once`], minus the `User`/waker path a
    /// `runShell` app doesn't have.
    fn step_once(&mut self) -> Result<bool> {
        let running = step_driver(&mut *self.driver, &mut self.pending_events);
        take_pending_shell_error(&self.state)?;
        Ok(running)
    }
}

#[napi]
impl QuiApp {
    /// Builds a [`QuiShellApp`]: a headless `ShellApp`/`ShellConfig`-backed
    /// app frame (activity bar + sidebar + optional bottom-panel tab
    /// strip) on a `width`x`height` cell grid, with `onEvent`/
    /// `renderContent`/`onShellEvent`/`onBottomPanelEvent`/`onTick`
    /// registered exactly as the matching `QuiShellApp.set*` method would
    /// right after construction -- the napi-rs analog of `quadraui-py`'s
    /// own `QuiApp.run_shell` staticmethod.
    ///
    /// This is a separate class ([`QuiShellApp`], not a mode switch on this
    /// `QuiApp`) rather than an instance method, for the same reason
    /// `quadraui-py`'s own `run_shell` is a separate class: `QuiApp` wraps
    /// a fixed `TuiDriver<NodeAppLogic>`, and `runShell` drives a
    /// different `AppLogic` (`quadraui::shell_adapter::ShellAdapter<NodeShellApp>`,
    /// erased behind `Box<dyn ErasedShellDriver>` since `driver_with_shell`
    /// returns an unnameable `TuiDriver<impl AppLogic>`).
    ///
    /// Raises if `width`/`height` is zero, or `InvalidDescriptorError` if
    /// `config` doesn't decode.
    ///
    /// `strict`/`onUnknownKey` apply to that one `config` decode, the same
    /// policy [`QuiApp::set_strict`]/[`QuiApp::set_on_unknown_key`] apply to
    /// a render callback's returned descriptor -- see those methods' own
    /// docs for the full contract. Unlike a plain `QuiApp`, `runShell`
    /// decodes `config` exactly once, synchronously, during this call, so a
    /// hook raising is surfaced as this call's own `Result::Err` rather than
    /// deferred to a later `step`/`run`.
    #[napi(js_name = "runShell")]
    #[allow(clippy::too_many_arguments)]
    pub fn run_shell(
        env: Env,
        width: u16,
        height: u16,
        config: Unknown,
        on_event: Option<Function<'_, Unknown<'static>, Unknown<'static>>>,
        render_content: Option<Function<'_, Unknown<'static>, Unknown<'static>>>,
        on_shell_event: Option<Function<'_, Unknown<'static>, Unknown<'static>>>,
        on_bottom_panel_event: Option<Function<'_, Unknown<'static>, Unknown<'static>>>,
        on_tick: Option<Function<'_, Unknown<'static>, Unknown<'static>>>,
        strict: Option<bool>,
        on_unknown_key: Option<Function<'_, Unknown<'static>, Unknown<'static>>>,
    ) -> Result<QuiShellApp> {
        let (width, height) = checked_dimensions(width, height)?;
        let diagnostics = quadraui_binding_core::DecodeDiagnostics::warn();
        diagnostics.set_strict(strict.unwrap_or(false));
        // `config` decodes exactly once, synchronously, right here -- so a
        // hook error is captured into this plain cell and raised directly
        // below, rather than queued in a `ShellState::pending_error` no
        // `QuiShellApp` exists yet to hold.
        let hook_error: Rc<RefCell<Option<Error>>> = Rc::new(RefCell::new(None));
        if let Some(callback) = on_unknown_key {
            let callback = callback.create_ref()?;
            let hook_error = hook_error.clone();
            diagnostics.set_hook(move |path: &str, key: &str| {
                let payload: Unknown<'static> =
                    match env.to_js_value(&serde_json::json!({"key": key, "path": path})) {
                        Ok(value) => value,
                        Err(err) => {
                            record_error(&hook_error, err);
                            return;
                        }
                    };
                let func = match callback.borrow_back(&env) {
                    Ok(func) => func,
                    Err(err) => {
                        record_error(&hook_error, err);
                        return;
                    }
                };
                if let Err(err) = func.call(payload) {
                    record_error(&hook_error, err);
                }
            });
        }
        let shell_config = shell_config_from_descriptor(config, &diagnostics)?;
        if let Some(err) = hook_error.borrow_mut().take() {
            return Err(err);
        }
        let state = Rc::new(RefCell::new(ShellState {
            handler: on_event.map(|f| f.create_ref()).transpose()?,
            on_tick: on_tick.map(|f| f.create_ref()).transpose()?,
            render_content: render_content.map(|f| f.create_ref()).transpose()?,
            on_shell_event: on_shell_event.map(|f| f.create_ref()).transpose()?,
            on_bottom_panel_event: on_bottom_panel_event.map(|f| f.create_ref()).transpose()?,
            // `TuiDriver::new` (via `driver_with_shell` below) paints the
            // first frame as part of construction, which can reach
            // `NodeShellApp::render_content` before `QuiShellApp::guarded`
            // ever runs -- so `env` must already be live on `state` before
            // that call, not only set lazily by `guarded` afterwards. Every
            // later dispatch refreshes this through `guarded` the normal
            // way; this is only load-bearing for frame 0.
            env: Some(env),
            pending_error: None,
        }));
        let app = NodeShellApp {
            state: state.clone(),
        };
        let driver = driver_with_shell(app, shell_config, width, height);
        Ok(QuiShellApp {
            driver: Box::new(driver),
            state,
            pending_events: VecDeque::new(),
            poisoned: false,
            in_dispatch: Cell::new(false),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A placeholder `Env` for a test that never registers a handler/tick/
    /// render callback: `QuiApp::guarded` always stashes its `env` argument
    /// on this app's `NodeAppLogic` before running its body (see
    /// `NodeAppLogic::env`'s doc), but nothing in this crate ever
    /// dereferences that value unless a callback is actually registered --
    /// and a plain Rust `#[test]`, with no live Node/V8 runtime behind it,
    /// has no real `napi_env` to construct one from anyway. Every test
    /// below that calls a method needing an `Env` registers no callback, so
    /// this value is stored but never read through.
    ///
    /// # Safety
    /// `Env::from_raw` itself performs no FFI call -- it only wraps the raw
    /// pointer -- so constructing one from a null pointer is safe by
    /// itself; the invariant this helper's callers must uphold is to never
    /// register a handler/tick/render callback on the same app, since any
    /// call made *through* this `Env` (e.g. `Env::to_js_value`) with a null
    /// `napi_env` would be undefined behaviour.
    fn null_env_for_test() -> Env {
        Env::from_raw(std::ptr::null_mut())
    }

    /// `startNative`'s `width`/`height` resolve to the runner's initial
    /// size only when both are given and non-zero; omitted or zero keeps
    /// the runner's default.
    #[test]
    fn native_initial_size_pairs_width_and_height() {
        assert_eq!(native_initial_size(None, None).unwrap(), None);
        assert_eq!(
            native_initial_size(Some(1280), Some(800)).unwrap(),
            Some((1280, 800))
        );
        assert_eq!(native_initial_size(Some(0), Some(800)).unwrap(), None);
        assert_eq!(native_initial_size(Some(1280), Some(0)).unwrap(), None);
    }

    /// A lone `width` or `height` is an `InvalidDimensionsError`, not a
    /// silent fallback to the runner's default for the missing one.
    #[test]
    fn native_initial_size_rejects_a_lone_dimension() {
        for (w, h) in [(Some(1280), None), (None, Some(800))] {
            let err = native_initial_size(w, h).unwrap_err();
            assert!(
                err.reason.starts_with("InvalidDimensionsError:"),
                "{}",
                err.reason
            );
        }
    }

    /// [`native_initial_size`]'s resolved `(width, height)` pair reaches
    /// the `quadraui::gtk::RunConfig` [`QuiApp::start_native`]'s `gtk` arm
    /// hands to `GtkRunner::new_with` -- no display needed, since
    /// `gtk_run_config` only builds the config, never a window.
    #[cfg(feature = "gtk")]
    #[test]
    fn gtk_run_config_applies_resolved_initial_size() {
        let config = gtk_run_config(None, None, None, None, Some((1280, 800)));
        assert_eq!(config.initial_size, Some((1280, 800)));

        let defaulted = gtk_run_config(None, None, None, None, None);
        assert_eq!(defaulted.initial_size, None);
    }

    /// A malformed size is rejected by `startNative` itself, before any
    /// native arm runs, so the app stays usable headlessly afterwards.
    #[test]
    fn start_native_rejects_a_lone_dimension_before_takeover() {
        let mut app = QuiApp::new(20, 5, None).unwrap();
        let err = app
            .start_native(null_env_for_test(), None, None, None, None, Some(640), None)
            .unwrap_err();
        assert!(
            err.reason.starts_with("InvalidDimensionsError:"),
            "{}",
            err.reason
        );
        assert!(app.live.is_none());
    }

    /// `QuiApp::new` rejects a zero `width`/`height` instead of constructing
    /// a driver that can never paint anything.
    #[test]
    fn new_rejects_zero_dimensions() {
        assert!(QuiApp::new(0, 10, None).is_err());
        assert!(QuiApp::new(10, 0, None).is_err());
        assert!(QuiApp::new(0, 0, None).is_err());
    }

    /// A fresh app renders a blank screen of the requested size: `height`
    /// lines, each `width` cells, every cell blank since nothing has been
    /// inserted into any slot yet.
    #[test]
    fn fresh_app_renders_blank_screen() {
        let mut app = QuiApp::new(8, 3, None).expect("valid dimensions");
        let screen = app
            .screen(null_env_for_test())
            .expect("render must not fail");
        let lines: Vec<&str> = screen.lines().collect();
        assert_eq!(lines.len(), 3);
        for line in lines {
            assert!(
                line.trim().is_empty(),
                "expected a blank line, got {line:?}"
            );
        }
    }

    /// `step`/`run` advance the app and report it as still running, since
    /// no tick handler is registered to request exit.
    #[test]
    fn step_and_run_keep_running() {
        let mut app = QuiApp::new(5, 5, None).expect("valid dimensions");
        assert!(app.step(null_env_for_test()).expect("step must not fail"));
        assert!(app
            .run(null_env_for_test(), Some(3))
            .expect("run must not fail"));
    }

    /// `pushKeyEvent` rejects a code point with no valid Unicode scalar
    /// value instead of queuing a malformed event.
    #[test]
    fn push_key_event_rejects_invalid_code_point() {
        let mut app = QuiApp::new(5, 5, None).expect("valid dimensions");
        assert!(app.push_key_event(0xD800).is_err());
    }

    /// A Rust panic raised from inside `guarded`'s body is caught and
    /// re-raised as an `Error`, and poisons the app so a later call raises
    /// without running its body -- mirrors `quadraui-py`'s
    /// `guarded_catches_panic_then_poisons`.
    #[test]
    fn guarded_catches_panic_then_poisons() {
        let mut app = QuiApp::new(10, 10, None).expect("valid dimensions");

        let panicked: Result<()> = app.guarded(null_env_for_test(), |_| panic!("boom"));
        assert!(panicked.is_err(), "a caught panic must surface as an error");
        assert!(app.poisoned);
        assert!(
            !app.in_dispatch.get(),
            "a caught panic must still clear the reentrancy guard"
        );

        let mut body_ran = false;
        let after_poison: Result<()> = app.guarded(null_env_for_test(), |_| {
            body_ran = true;
            Ok(())
        });
        assert!(!body_ran, "a poisoned app must not run the guarded body");
        assert!(after_poison.is_err(), "a poisoned app must keep erroring");
    }

    /// A [`QuiAppWaker`] wraps its posted value in a [`UserPayload`]
    /// recoverable via `downcast_ref::<JsonValue>` -- the exact mechanism
    /// [`NodeEventSink::dispatch_user`] relies on to deliver it to a
    /// registered handler as `{"User": value}`. Needs no live napi `Env`
    /// or `QuiApp` at all, unlike the end-to-end test below.
    #[test]
    fn user_payload_wraps_a_json_value_round_trippable_via_downcast() {
        let payload = UserPayload::new(serde_json::json!({"answer": 42}));
        let recovered = payload
            .downcast_ref::<JsonValue>()
            .expect("downcast to the wrapped JsonValue");
        assert_eq!(recovered, &serde_json::json!({"answer": 42}));
    }

    /// Posting through a [`QuiAppWaker`] from a background thread must not
    /// panic or poison the owning app, and the next `step()` must drain
    /// the delivered `UiEvent::User` without raising -- the napi-rs port
    /// of `quadraui-py`'s own
    /// `waker_post_from_a_background_thread_delivers_a_user_event`. No
    /// handler is registered here (constructing one needs a live napi
    /// `Env`, not available to a plain `#[test]` -- see
    /// `null_env_for_test`'s own doc), so this covers the waker/queue
    /// plumbing end to end rather than the JS-handler delivery itself,
    /// which [`user_payload_wraps_a_json_value_round_trippable_via_downcast`]
    /// and `quadraui-node/tests/`'s own black-box coverage exercise
    /// instead.
    #[test]
    fn waker_post_from_a_background_thread_delivers_a_user_event() {
        let mut app = QuiApp::new(10, 10, None).expect("valid dimensions");
        let waker = app.waker().expect("app is not poisoned");

        thread::spawn(move || {
            waker.post_value(serde_json::json!(42));
        })
        .join()
        .expect("a background thread calling post_value must not panic");

        let running = app
            .step(null_env_for_test())
            .expect("step must drain the delivered User event without raising");
        assert!(running, "delivering a User event must not exit the app");
    }

    /// `waker()` raises rather than handing out a handle once this app is
    /// poisoned by an earlier caught panic -- the one direct `&self` read
    /// of [`QuiApp::current_waker`] that bypasses [`QuiApp::guarded`]'s own
    /// poison check, so it needs this check inline instead. Delivering a
    /// stale handle obtained before the poisoning would still technically
    /// work (it only ever posts into a queue a live `step()` would drain),
    /// but every other `QuiApp` method already refuses a poisoned app, so
    /// `waker()` keeping that same promise is the contract this covers.
    #[test]
    fn waker_raises_poisoned_error_on_a_poisoned_app() {
        let mut app = QuiApp::new(10, 10, None).expect("valid dimensions");
        let panicked: Result<()> = app.guarded(null_env_for_test(), |_| panic!("boom"));
        assert!(panicked.is_err());
        assert!(app.poisoned);

        assert!(
            app.waker().is_err(),
            "waker() must raise on a poisoned app rather than handing out a handle"
        );
    }

    /// [`NodeEventSink::dispatch_user`]'s `unwrap_or(JsonValue::Null)`
    /// fallback: a [`UserPayload`] wrapping anything other than a
    /// [`JsonValue`] -- unreachable from this crate's own [`QuiAppWaker`],
    /// which only ever wraps one, but reachable from a future binding
    /// sharing this same `InteractionEngine` -- recovers as `{"User":
    /// null}` instead of panicking on the failed `downcast_ref`.
    #[test]
    fn user_event_with_a_foreign_payload_surfaces_as_user_none() {
        let payload = UserPayload::new(42_i32);
        let value = payload.downcast_ref::<JsonValue>().cloned();
        assert_eq!(value, None, "an i32 payload must not downcast to JsonValue");
        let wrapped = serde_json::json!({ "User": value.unwrap_or(JsonValue::Null) });
        assert_eq!(wrapped, serde_json::json!({ "User": null }));
    }

    // A `startTui`/`startNative` round trip (success or a failure path) is
    // deliberately not exercised as an in-process `#[test]` here:
    // `TuiRunner::new_with`'s very first step is `enable_raw_mode()`,
    // which -- if this test process happens to have a controlling
    // terminal at all, which a plain `cargo test` invocation sometimes
    // does -- would actually raw-mode it instead of failing fast, hanging
    // or corrupting whatever terminal ran the test suite; a real native
    // session needs an actual display/main-thread/window besides. `quadraui-py`'s
    // own `test_run_tui.py` sidesteps the terminal case by shelling out to a
    // detached (`setsid`) subprocess per test; `quadraui-node/tests/`'s own
    // black-box coverage does the same with `child_process.spawn`. The two
    // tests below cover the shared, backend-neutral state machine itself
    // (`check_not_live`/`live_exited`/a pending error surfacing from
    // `step()`) through the `#[cfg(test)]`-only `LiveRunner::Test` variant
    // instead, which needs none of that.

    /// `check_not_live`/`live_exited` apply the same way regardless of
    /// which concrete runner [`QuiApp::live`] wraps -- exercised here via
    /// the `#[cfg(test)]`-only [`LiveRunner::Test`] variant standing in for
    /// a real `Gtk`/`Mac`/`Win` session, so `startNative`'s own share of
    /// this state machine is covered without a display. Mirrors
    /// `startTui`'s already-covered contract: every configuration method
    /// raises `LiveRunnerActiveError` while live, a live session's own
    /// `StepOutcome::Exited` drops it, sets `live_exited`, and restores
    /// the headless waker, and a further `step()`/`run()` afterwards
    /// raises `LiveRunnerExitedError` rather than silently ticking the
    /// now-empty orphan.
    #[test]
    fn check_not_live_and_live_exited_behave_the_same_for_a_non_tui_live_runner() {
        let mut app = QuiApp::new(5, 5, None).expect("valid dimensions");
        app.live = Some(LiveRunner::Test(TestLiveRunner {
            state: NativeLiveState {
                env: Rc::new(Cell::new(None)),
                pending_error: Rc::new(RefCell::new(None)),
            },
            outcome: Cell::new(StepOutcome::Continue),
        }));

        assert!(
            app.check_not_live().is_err(),
            "a live Test runner must reject configuration the same way a live Tui runner does"
        );
        assert!(
            app.step(null_env_for_test())
                .expect("StepOutcome::Continue must not itself be an error"),
            "StepOutcome::Continue must report the app as still running"
        );
        assert!(
            app.live.is_some(),
            "a Continue outcome must not tear down the live session"
        );

        let LiveRunner::Test(test) = app.live.as_ref().expect("still live") else {
            panic!("expected the Test variant");
        };
        assert!(
            test.state.env.get().is_some(),
            "guarded's set_active_env must reach LiveRunner::set_env's NativeLiveState side \
             channel for a non-Tui variant, the one genuinely new mechanism `startNative` adds \
             (the `Rc<Cell<Option<Env>>>` rewrap -- see NativeLiveState's own doc)"
        );
        test.outcome.set(StepOutcome::Exited);

        assert!(
            !app.step(null_env_for_test())
                .expect("StepOutcome::Exited must not itself be an error"),
            "StepOutcome::Exited must report the app as no longer running"
        );
        assert!(
            app.live.is_none(),
            "StepOutcome::Exited must drop the live session"
        );
        assert!(
            app.live_exited.get(),
            "StepOutcome::Exited must set live_exited"
        );
        assert!(
            app.check_not_live().is_ok(),
            "once dropped, check_not_live must stop rejecting configuration"
        );
        assert!(
            app.step(null_env_for_test()).is_err(),
            "a further step() after live_exited must raise LiveRunnerExitedError rather than \
             silently ticking the now-empty orphan"
        );
        assert!(
            app.check_live_not_exited().is_err(),
            "check_not_live passing again once a session has ended must not also mean a \
             second startTui/startNative call is allowed -- the two checks are independent"
        );
    }

    /// [`QuiApp::check_live_not_exited`] is the extra guard
    /// [`QuiApp::start_tui`]/[`QuiApp::start_native`] run right after
    /// [`QuiApp::check_not_live`], refusing a second call once this app's
    /// one live session has already ended -- without it, `check_not_live`
    /// alone would let a second call through (`self.live` is back to
    /// `None` by then) to `mem::take` an empty, `Default`-d
    /// [`NodeAppLogic`] into a new session that `step()`/`run()` can never
    /// drive, since [`Self::live_exited`] already refuses those.
    #[test]
    fn check_live_not_exited_refuses_a_second_start_after_a_session_has_ended() {
        let app = QuiApp::new(5, 5, None).expect("valid dimensions");
        assert!(
            app.check_live_not_exited().is_ok(),
            "a fresh app with no session having run yet must not be refused"
        );

        app.live_exited.set(true);
        assert!(
            app.check_live_not_exited().is_err(),
            "once a session has ended, a second startTui/startNative call must be refused"
        );
    }

    /// A pending error recorded through [`NativeLiveState::pending_error`]
    /// while a native-shaped [`LiveRunner`] variant was stepping surfaces
    /// out of `step()` the same way [`NodeAppLogic::pending_error`] does
    /// for [`LiveRunner::Tui`] -- [`LiveRunner::take_error`]'s own
    /// contract, exercised here via [`LiveRunner::Test`] since no real
    /// native variant is safe to drive in an in-process `#[test]`.
    #[test]
    fn a_pending_error_recorded_through_native_live_state_surfaces_from_step() {
        let mut app = QuiApp::new(5, 5, None).expect("valid dimensions");
        let pending_error = Rc::new(RefCell::new(None));
        app.live = Some(LiveRunner::Test(TestLiveRunner {
            state: NativeLiveState {
                env: Rc::new(Cell::new(None)),
                pending_error: pending_error.clone(),
            },
            outcome: Cell::new(StepOutcome::Continue),
        }));
        record_error(&pending_error, internal_error("boom"));

        assert!(
            app.step(null_env_for_test()).is_err(),
            "a pending error recorded through the side channel must surface out of step()"
        );
        assert!(
            app.live.is_some(),
            "StepOutcome::Continue plus a pending error must not itself tear down the \
             session, mirroring the Tui arm's own ordering"
        );
    }

    /// `callback_reaction` (the pure function every callback-return mapping
    /// in this crate goes through -- see [`bool_from_return`]) treats only
    /// an explicit JS `true`/`false` as an opinion; `bool_from_return`
    /// narrows everything else (no explicit return, a non-boolean value) to
    /// `None`, which keeps running rather than exiting -- the napi-rs
    /// analog of `quadraui-py`'s
    /// `reaction_from_return_treats_only_explicit_false_as_exit`.
    #[test]
    fn callback_reaction_treats_only_explicit_false_as_exit() {
        assert_eq!(callback_reaction(Some(false)), Reaction::Exit);
        assert_eq!(callback_reaction(Some(true)), Reaction::Continue);
        assert_eq!(callback_reaction(None), Reaction::Continue);
    }

    /// `window_close_reaction` -- the opposite default from
    /// `callback_reaction` -- lets a `WindowClose` proceed by default (no
    /// handler, or a handler with no opinion) and only an explicit `true`
    /// vetoes it, mirroring `quadraui-py`'s own
    /// `native_app_logic_window_close_handler_veto_stays_open`/
    /// `..._confirm_exits`/`..._no_opinion_exits_by_default`/
    /// `..._with_no_handler_exits_by_default` cases.
    #[test]
    fn window_close_reaction_default_and_veto() {
        assert_eq!(
            window_close_reaction(None, false),
            Reaction::Exit,
            "no handler at all must let the close proceed"
        );
        assert_eq!(
            window_close_reaction(Some(false), false),
            Reaction::Exit,
            "an explicit false confirms the close"
        );
        assert_eq!(
            window_close_reaction(None, false),
            Reaction::Exit,
            "a handler with no opinion (no explicit return) must let the close proceed"
        );
        assert_eq!(
            window_close_reaction(Some(true), false),
            Reaction::Continue,
            "an explicit true vetoes the close and leaves the window open"
        );
        assert_eq!(
            window_close_reaction(Some(true), true),
            Reaction::Redraw,
            "a veto still redraws when a render callback is registered"
        );
    }

    /// `decode_layout_node` -- one of this crate's kind-dispatched core
    /// decoders (see the module doc) -- accepts a `&serde_json::Value`
    /// directly, exactly the medium `quadraui_binding_core`'s own tests
    /// pass it and the one [`to_descriptor_value`] would materialize a JS
    /// render-callback return value into once a render callback exists to
    /// call it from. No live napi `Env` is needed for this path, so it is
    /// covered here rather than in `quadraui-node/tests/`.
    #[test]
    fn decode_layout_node_round_trips_a_row_of_leaves() {
        let value = serde_json::json!({
            "row": [
                {"id": "left", "text_display": {"id": "text:left", "lines": []}},
                {"id": "right", "text_display": {"id": "text:right", "lines": []}},
            ]
        });
        let node = decode_layout_node("test", &value).expect("valid layout tree");
        let LayoutNode::Row(container) = node else {
            panic!("expected a row");
        };
        assert_eq!(container.children.len(), 2);
    }

    /// A `"row"`'s `"padding"`/`"gap"` spacing keys are siblings of the
    /// `"row"` key in the same node dict, decoded into
    /// [`quadraui::Spacing`] alongside the children —
    /// see [`decode_layout_node_round_trips_a_row_of_leaves`]'s doc for why
    /// this needs no live napi `Env`.
    #[test]
    fn decode_layout_node_round_trips_row_spacing_keys() {
        let value = serde_json::json!({
            "row": [
                {"id": "left", "text_display": {"id": "text:left", "lines": []}},
            ],
            "padding": 12,
            "gap": 8,
            "margin": 4,
        });
        let node = decode_layout_node("test", &value).expect("valid layout tree");
        let LayoutNode::Row(container) = node else {
            panic!("expected a row");
        };
        assert_eq!(container.spacing.padding.top, 12.0);
        assert_eq!(container.spacing.padding.left, 12.0);
        assert_eq!(container.spacing.gap, 8.0);
        assert_eq!(container.spacing.margin, 4.0);
    }

    /// A row child's own `"size"`/`"min"`/`"max"` keys are siblings of
    /// whatever key names its node kind, in the same child dict, decoded
    /// into [`quadraui::SectionSize`] alongside the row's own
    /// `"justify"`/`"align"` keys -- see
    /// [`decode_layout_node_round_trips_a_row_of_leaves`]'s doc for why
    /// this needs no live napi `Env`.
    #[test]
    fn decode_layout_node_round_trips_row_child_sizing_and_container_justify_align() {
        use quadraui::{Align, Justify};

        let value = serde_json::json!({
            "row": [
                {"id": "left", "text_display": {"id": "text:left", "lines": []}, "size": {"Fixed": 40}, "min": 10, "max": 50},
                {"id": "right", "text_display": {"id": "text:right", "lines": []}},
            ],
            "justify": "center",
            "align": "end",
        });
        let node = decode_layout_node("test", &value).expect("valid layout tree");
        let LayoutNode::Row(container) = node else {
            panic!("expected a row");
        };
        assert_eq!(container.children[0].size, quadraui::SectionSize::Fixed(40));
        assert_eq!(container.children[0].min, Some(10.0));
        assert_eq!(container.children[0].max, Some(50.0));
        // A child with no "size" key defaults to `EqualShare`, with no
        // min/max -- the pre-per-child-sizing shape.
        assert_eq!(
            container.children[1].size,
            quadraui::SectionSize::EqualShare
        );
        assert_eq!(container.justify, Justify::Center);
        assert_eq!(container.align, Align::End);
    }

    /// `decode_render_output` round-trips a flat render-callback payload
    /// into [`RenderOutput::Flat`] -- the shape [`to_descriptor_value`]
    /// would feed it once a render callback exists to call it from. See
    /// [`decode_layout_node_round_trips_a_row_of_leaves`]'s doc for why this
    /// needs no live napi `Env`.
    #[test]
    fn decode_render_output_round_trips_a_flat_frame() {
        let value = serde_json::json!({});
        let output = decode_render_output("test", &value).expect("an empty flat frame is valid");
        assert!(matches!(output, RenderOutput::Flat(_)));
    }

    /// A render-callback payload with a `"row"`/`"column"`/... key sniffs
    /// as the tree shape instead, round-tripping into
    /// [`RenderOutput::Tree`].
    #[test]
    fn decode_render_output_round_trips_a_tree_frame() {
        let value = serde_json::json!({
            "column": [
                {"id": "only", "text_display": {"id": "text:only", "lines": []}},
            ]
        });
        let output = decode_render_output("test", &value).expect("valid tree frame");
        assert!(matches!(output, RenderOutput::Tree(_)));
    }

    /// [`ShellEvent`]'s own `Serialize` impl gives every variant the
    /// same externally-tagged shape `quadraui-py`'s identical impl does --
    /// a struct-like variant's payload nested under its tag, a unit
    /// variant tagged with `null`. Pure JSON construction, so this needs
    /// no live napi `Env` and is covered here rather than in
    /// `quadraui-node/tests/`; `quadraui`'s own
    /// `app_shell_event_serializes_to_the_externally_tagged_dict_shape`
    /// pins the same shape at the source.
    #[test]
    fn app_shell_event_to_json_tags_every_variant() {
        assert_eq!(
            serde_json::to_value(ShellEvent::PanelChanged {
                panel_id: WidgetId::new("panel:files")
            })
            .unwrap(),
            serde_json::json!({"PanelChanged": {"panel_id": "panel:files"}})
        );
        assert_eq!(
            serde_json::to_value(ShellEvent::SidebarHidden).unwrap(),
            serde_json::json!({"SidebarHidden": null})
        );
        assert_eq!(
            serde_json::to_value(ShellEvent::SidebarResized { new_width: 12.5 }).unwrap(),
            serde_json::json!({"SidebarResized": {"new_width": 12.5}})
        );
        assert_eq!(
            serde_json::to_value(ShellEvent::BottomItemClicked {
                id: WidgetId::new("bottom:terminal")
            })
            .unwrap(),
            serde_json::json!({"BottomItemClicked": {"id": "bottom:terminal"}})
        );
        assert_eq!(
            serde_json::to_value(ShellEvent::Consumed).unwrap(),
            serde_json::json!({"Consumed": null})
        );
    }

    /// [`BottomPanelEvent`]'s own `Serialize` impl tags a payload-carrying
    /// variant with its bare payload (no nested object), and a unit
    /// variant with `null` -- mirrors `quadraui-py`'s identical impl;
    /// `quadraui`'s own
    /// `bottom_panel_event_serializes_to_the_externally_tagged_dict_shape`
    /// pins the same shape at the source.
    #[test]
    fn bottom_panel_event_to_json_tags_every_variant() {
        assert_eq!(
            serde_json::to_value(BottomPanelEvent::TabActivated("bp:a".to_string())).unwrap(),
            serde_json::json!({"TabActivated": "bp:a"})
        );
        assert_eq!(
            serde_json::to_value(BottomPanelEvent::TabClosed("bp:b".to_string())).unwrap(),
            serde_json::json!({"TabClosed": "bp:b"})
        );
        assert_eq!(
            serde_json::to_value(BottomPanelEvent::MaximiseToggled).unwrap(),
            serde_json::json!({"MaximiseToggled": null})
        );
        assert_eq!(
            serde_json::to_value(BottomPanelEvent::Resized(8.0)).unwrap(),
            serde_json::json!({"Resized": 8.0})
        );
    }

    /// [`ScriptedA11yWire`] decodes a `defineWidget` `a11y` return value
    /// using the exact shape `quadraui-node/examples/rating.ts`'s own
    /// `ratingWidgetSpec.a11y` emits, pinning `A11yRole`'s
    /// `#[serde(rename_all = "snake_case")]` contract (`"slider"`, not
    /// JS/PascalCase `"Slider"`) at the one boundary that actually runs
    /// this decoder -- [`NodeScriptWidget::a11y`] -- rather than only
    /// through a JS-side assertion that never crosses it.
    #[test]
    fn scripted_a11y_wire_decodes_the_rating_example_shape() {
        let value = serde_json::json!({
            "info": {
                "a11y_role": "slider",
                "a11y_label": "Rating",
                "value": "3 of 5 stars",
                "value_range": { "min": 0.0, "max": 5, "current": 3 },
            },
            "children": [],
        });
        let wire: ScriptedA11yWire =
            serde_json::from_value(value).expect("the rating example's own a11y shape must decode");
        assert_eq!(wire.info.a11y_role, Some(quadraui::A11yRole::Slider));
        assert_eq!(wire.info.a11y_label, Some("Rating".to_string()));

        let pascal_case = serde_json::json!({
            "info": { "a11y_role": "Slider" },
            "children": [],
        });
        assert!(
            serde_json::from_value::<ScriptedA11yWire>(pascal_case).is_err(),
            "A11yRole is snake_case-only -- a PascalCase token like JS-flavoured \"Slider\" \
             must fail to decode rather than silently answering no role"
        );
    }

    /// Exercises [`RenderCtxScope`]/[`RenderCtx`]/[`CURRENT_RENDER_CTX`]
    /// directly against a headless `TuiBackend`, with no live Node/V8
    /// runtime behind it -- unlike a JS callback-driven path (no
    /// `NodeCallback` is constructible from a plain `#[test]`, see
    /// [`null_env_for_test`]'s own doc), these three are plain Rust and
    /// need no `Env` at all. Covers the cell-grid surface fact, the exact
    /// cell-count `measureText` answer, a `themeToken` lookup, and the
    /// staleness guard firing once the scope has dropped.
    #[test]
    fn render_ctx_answers_from_a_real_tui_backend_and_goes_stale_after_the_scope_drops() {
        let mut app = QuiApp::new(5, 5, None).expect("valid dimensions");
        let (backend, _app_logic) = app.driver.parts_mut();

        let scope = RenderCtxScope::enter(backend);
        let ctx = CURRENT_RENDER_CTX
            .with(|cell| cell.borrow().clone())
            .expect("RenderCtxScope::enter must install a RenderCtx");
        assert!(ctx.cell_grid(), "a headless TuiBackend is a cell grid");
        assert_eq!(
            ctx.measure_text("hello".to_string(), None)
                .expect("measureText must succeed while the scope is live"),
            (5.0, 1.0),
        );
        assert!(ctx.theme_token("accent_fg".to_string()).is_some());
        assert!(ctx.theme_token("not_a_real_field".to_string()).is_none());
        drop(scope);

        assert!(
            CURRENT_RENDER_CTX.with(|cell| cell.borrow().is_none()),
            "dropping the scope must clear CURRENT_RENDER_CTX again"
        );
        let err = ctx
            .measure_text("x".to_string(), None)
            .expect_err("measureText must raise once the owning scope has dropped");
        assert!(
            err.reason.starts_with("StaleRenderCtxError:"),
            "unexpected error: {err:?}"
        );
    }

    /// `RenderCtx::cell_grid`/`measure_text` answer from whichever live
    /// backend a frame actually painted with -- a real `GtkBackend`
    /// reports `cellGrid() == false` and a pixel-shaped `measureText`
    /// width, unlike the headless `TuiBackend`'s exact cell count --
    /// mirrors `quadraui-py`'s own
    /// `render_ctx_answers_from_a_real_gtk_backend`.
    #[test]
    #[cfg(feature = "gtk")]
    fn render_ctx_answers_from_a_real_gtk_backend() {
        let mut backend = quadraui::gtk::GtkBackend::new();
        let scope = RenderCtxScope::enter(&mut backend);
        let ctx = CURRENT_RENDER_CTX
            .with(|cell| cell.borrow().clone())
            .expect("RenderCtxScope::enter must install a RenderCtx");
        assert!(!ctx.cell_grid(), "a real GtkBackend is not a cell grid");
        let (width, _height) = ctx
            .measure_text("abc".to_string(), None)
            .expect("measureText must succeed while the scope is live");
        assert!(
            width > 0.0,
            "a real GtkBackend must report a positive pixel width, got {width}"
        );
        drop(scope);
    }
}
