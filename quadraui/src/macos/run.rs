//! macOS runner — boots `NSApplication`, opens an `NSWindow`, installs
//! a custom `NSView` (`QuadraView`) that bridges AppKit's
//! responder-chain + `drawRect:` model into [`crate::AppLogic`]'s
//! `setup` / `render` / `handle` shape.
//!
//! ## Type-erasure shape
//!
//! `QuadraView` is declared via [`objc2::define_class!`], which
//! doesn't accept generic parameters. So we type-erase `A` through
//! two closures stored on the view's ivars:
//!
//! - `paint: Box<dyn Fn(Viewport, CGContextRef) + 'static>` — invoked
//!   from `drawRect:` after we resolve the viewport + grab the CG
//!   context. The closure captures `Rc<RefCell<A>>` +
//!   `Rc<RefCell<MacBackend>>`, runs
//!   `backend.enter_frame_scope(ctx, |b| app.render(b, area))`, and
//!   manages `begin_frame` / `end_frame`.
//!
//! - `handle: Rc<dyn Fn(UiEvent) -> Reaction + 'static>` — invoked by
//!   every responder override (mouse, scroll, key) after the
//!   [`super::events`] translator produces a `UiEvent`. Calls
//!   `app.handle(ev, &mut *backend)` and returns the reaction. The
//!   responder dispatches `Reaction` synchronously through
//!   [`QuadraView::apply_reaction`] — `Redraw` → `setNeedsDisplay`,
//!   `Exit` → `[NSApp terminate:]`. `Rc`, not `Box`: the
//!   same closure is also handed to [`QuadraAppDelegate`], so
//!   `applicationShouldTerminate:` (Cmd-Q / the app-menu Quit item) can
//!   run the exact `UiEvent::WindowClose` veto decision
//!   `QuadraView::windowShouldClose:` runs for the traffic-light button —
//!   see that method's doc.
//!
//!   These two hooks are **not** disjoint paths. *Two* separate routes
//!   land back in `applicationShouldTerminate:` after the app has already
//!   granted an exit:
//!
//!   1. Closing the app's one window via the traffic light returns `true`
//!      from `windowShouldClose:`, and
//!      `applicationShouldTerminateAfterLastWindowClosed: → true` carries
//!      that last-window close straight into AppKit's ordinary termination
//!      sequence.
//!   2. *Any* event whose handler returns `Reaction::Exit` (the `q`/Escape
//!      idiom nearly every `examples/common/*.rs` uses) reaches
//!      [`QuadraView::apply_reaction`] → `ReactionSink::request_exit` →
//!      `[NSApp terminate:]`, and `terminate:` is documented to always ask
//!      the delegate `applicationShouldTerminate:` first.
//!
//!   Both would otherwise dispatch `UiEvent::WindowClose` to the app for
//!   something it already decided (route 2 for an event that isn't a
//!   window close at all — and since those handlers have no `WindowClose`
//!   arm, the synthetic re-dispatch answers `Reaction::Continue` →
//!   `TerminateCancel` and the app silently refuses to quit). A shared
//!   [`ExitGate`] (constructed once in [`run_with`] alongside `handle`
//!   itself, held by both the view and the delegate) closes both routes:
//!   whoever grants the exit records it, and the delegate skips
//!   re-dispatching when it sees that record. GTK and Win avoid the same
//!   hazard structurally — `GtkSink::request_exit` uses
//!   `window.destroy()` rather than `close()`, and Win's uses
//!   `DestroyWindow` rather than resending `WM_CLOSE` — but AppKit offers
//!   no "terminate without asking the delegate" entry point, so macOS
//!   guards it with state instead. See [`ExitGate`]'s doc.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::rc::Rc;
// Unconditional (not `#[cfg(feature = "control")]` like the `control`
// feature's own `MacBootstrap::waker`/`WinRunner::waker` fields): also
// used unconditionally by `RunConfig::single_instance`'s
// `spawn_single_instance_listener`, below.
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use core_graphics::sys::CGContextRef;
// objc2 0.6 removed `declare_class!` in favour of `define_class!`
// (superclass/mutability move from a `ClassType` impl block onto struct
// attributes), renamed `DeclaredClass` to `DefinedClass`, and deprecated
// `msg_send_id!` in favour of `msg_send!` (which now performs the same
// `Retained` conversion itself — see that macro's own doc).
use objc2::encode::{Encoding, RefEncode};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    define_class, msg_send, sel, AnyThread, ClassType, DefinedClass, MainThreadOnly, Message,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSBackingStoreType, NSDragOperation, NSDraggingContext,
    NSDraggingInfo, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSEventMask,
    NSGraphicsContext, NSPasteboardTypeFileURL, NSPasteboardWriting, NSTrackingArea,
    NSTrackingAreaOptions, NSView, NSViewFrameDidChangeNotification, NSWindow, NSWindowDelegate,
    NSWindowDidChangeBackingPropertiesNotification, NSWindowStyleMask, NSWindowTitleVisibility,
    NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSDate, NSDefaultRunLoopMode, NSNotification, NSNotificationCenter,
    NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer, NSURL,
};

use super::backend::{mac_cursor_for_shape, MacBackend};
use super::events::{
    ease_out_cubic, fold_wheel_momentum_remaining, ns_files_dropped, ns_key_to_uievent,
    ns_modifier_flags_to_quadraui, ns_mouse_down, ns_mouse_up, route_wheel_event,
    wheel_momentum_quantized_target, WheelRouting, WHEEL_MOMENTUM_DURATION, WHEEL_MOMENTUM_TICK,
};
use super::text::make_font;
// Reuses the tray icon's AppKit-decoder for the Dock/app-switcher
// icon — see `decode_ns_image`'s doc for why this is a shared pipeline
// rather than a second decoder.
use super::tray::decode_ns_image;
use crate::backend::Backend;
#[cfg(feature = "control")]
use crate::control::{self, ControlHandle};
use crate::event::{classify_open_args, Viewport};
use crate::physical_key::mac_option_letter_physical_key;
use crate::primitives::image::ImageSource;
use crate::runner::{AppLogic, Reaction};
// Re-exported so `quadraui::macos::run::StepOutcome` names the same type
// `tui::run` and `gtk::run` expose beside their own runners.
pub use crate::runner::StepOutcome;
use crate::runtime::{self, ReactionSink, ResizeDebouncer, RESIZE_SETTLE};
// Re-exported (not just imported) so `macos::testing` — and any other
// in-crate caller that historically reached `EventOutcome` through this
// module — keeps working unchanged after the type moved to
// `crate::runtime`.
pub(crate) use crate::runtime::EventOutcome;
use crate::transition::Transition;
use crate::{MouseButton, Point, RunError, ScrollDelta, UiEvent};

/// Opaque stand-in for the C type `CGContext`. We only ever hold a
/// `*mut OpaqueCGContext`, which we then cast to `core-graphics`'
/// `CGContextRef`. The custom `RefEncode` impl is what makes
/// `msg_send![gctx, CGContext]` accept the return type — objc2's
/// debug-mode encoding check matches `^{CGContext=}` exactly, so
/// `*mut c_void` (encoded as `^v`) panics at runtime.
#[repr(C)]
struct OpaqueCGContext {
    _unused: [u8; 0],
}

unsafe impl RefEncode for OpaqueCGContext {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGContext", &[]));
}

// Direct CoreGraphics bindings. `core-graphics::context` exposes safe
// wrappers that take ownership of a `CGContextRef`; we need to *borrow*
// the pointer AppKit hands us inside `drawRect:` so we drop to FFI.
// The CoreGraphics framework is linked by the `core-graphics` crate so
// no `#[link]` attribute is needed here.
extern "C" {
    fn CGContextSetRGBFillColor(
        c: CGContextRef,
        red: core_graphics::base::CGFloat,
        green: core_graphics::base::CGFloat,
        blue: core_graphics::base::CGFloat,
        alpha: core_graphics::base::CGFloat,
    );
    fn CGContextFillRect(c: CGContextRef, rect: CGRect);
}

/// Fill `rect` with `bg` — the whole-frame backdrop [`render_frame`] paints
/// at the start of each frame, before the app's own `render`. Extracted so
/// it's exercised by a headless [`super::headless::BitmapSurface`] test
/// with no live `NSView`/`NSWindow`.
///
/// # Safety
///
/// `cg_ref` must be a non-null `CGContextRef` borrowed for the duration
/// of this call.
pub(crate) unsafe fn fill_frame_background(
    cg_ref: CGContextRef,
    rect: CGRect,
    bg: crate::types::Color,
) {
    let (r, g, b, a) = super::cg::color_to_cg(bg);
    CGContextSetRGBFillColor(cg_ref, r, g, b, a);
    CGContextFillRect(cg_ref, rect);
}

/// Type-erased closures the view invokes from its responder + draw
/// callbacks. Built once per [`run`] call from the concrete `A:
/// AppLogic`; from `define_class!`'s perspective they're just two
/// `Box<dyn Fn>` smart pointers.
type PaintFn = Box<dyn Fn(Viewport, CGContextRef) -> bool + 'static>;
/// `Rc`, not `Box` — the `handle` closure is shared between
/// `QuadraView` (every responder-method dispatch) and `QuadraAppDelegate`
/// (`applicationShouldTerminate:`), so both can run the same
/// `UiEvent::WindowClose` veto decision. See this file's module doc.
type HandleFn = Rc<dyn Fn(UiEvent) -> Reaction + 'static>;
/// Bridges `QuadraView::dispatch_tick` to `AppLogic::tick`
/// — the third leg of the type-erased-closure trio, alongside `paint`/
/// `handle` above. Fired by [`MacBackend::request_frame_in`]'s
/// scheduled-wake timer via [`MacBackend::set_tick_callback`] *and* by
/// [`run_with`]'s repeating `idlePollTick:` timer (quadraui#940 — see
/// that method's doc for why the wake-only path alone left deferred
/// host work stranded).
type TickFn = Box<dyn Fn() -> Reaction + 'static>;

// `EventOutcome` — what the caller should do after [`dispatch_event`]
// handles one event — is defined once in `crate::runtime` and shared by
// every backend runner; imported at the top of this file
// (re-exported so `macos::testing` keeps reaching it through this path).

/// Dispatch one already-translated [`UiEvent`] through the app, applying
/// the shared runner pre-processing pipeline first — same funnel both the
/// live `QuadraView` responder methods (via [`run`]'s `handle` closure)
/// and [`super::testing::MacDriver`] route through, so a
/// test exercises the exact pre-processing a real keypress/click gets.
///
/// Pre-processing handled here, in order:
/// - Caret-blink bump: any `KeyPressed`/`CharTyped` makes the caret solid
///   for ~500ms (`caret_visible`/`caret_pause`), matching AppKit's
///   text-field typing convention. macOS-only — no other backend paints
///   a blinking caret through this mechanism.
/// - Modal click dispatch: `MouseDown` routes through
///   [`crate::dispatch::dispatch_click`] so the backend's `ModalStack`
///   arbitrates first — a click inside an open modal is tagged with the
///   modal's `WidgetId`, and a click outside every modal dismisses the
///   topmost instead of falling through to the widget underneath.
///   Scroll surfaces are not tracked by `MacBackend` yet (see its
///   `capabilities` doc), hence the empty slice. Mirrors
///   `TuiBackend::apply_dispatch` and `gtk::run`'s `connect_pressed`
///   closure. Each resulting event (e.g. dismiss emits `MouseDown` +
///   `Palette(Closed)`) is routed through [`crate::runtime::preprocess_event`]
///   (quadraui#813) — the same shared pipeline every other backend's
///   `MouseDown` routing uses — and the outcomes are folded the way
///   `gtk::run`'s click loop folds them: `Exit` wins immediately, else
///   `Redraw` wins over `Continue`.
/// - `MouseMoved`: routes through
///   [`crate::dispatch::dispatch_mouse_drag`] so an in-progress
///   `TextSelection`/scrollbar/split-divider drag (armed by the
///   `MouseDown` branch above) emits its synthetic event alongside the
///   plain `MouseMoved`, mirroring `gtk::run`'s motion controller /
///   `win::run::route_mouse_move`, then on to `preprocess_event`.
/// - `MouseUp`: routes through [`crate::dispatch::dispatch_mouse_up`]
///   so a drag ends cleanly, then on to `preprocess_event`.
///
/// Everything else — double-click folding, ActivityBar keyboard-focus
/// redirect, Tab/Shift+Tab focus cycling, global accelerator
/// rewrite, Ctrl-C copy, Cmd-V/Cmd-Shift-V
/// paste, middle-click PRIMARY-selection paste (a no-op on macOS — see
/// [`crate::backend::Clipboard::read_primary_selection`]'s default),
/// Ctrl-A select-all, selection-display clearing, `TextSelectionChanged`
/// — lives in [`crate::runtime::preprocess_event`], shared
/// with TUI/GTK/Windows; see that function's doc for the exact priority
/// order and `MacBackend`'s `PreprocessBackend` impl for macOS's one
/// documented difference: pasting on Cmd-V rather than Ctrl-V, the
/// platform convention. Ctrl-C stays literal Ctrl everywhere (not
/// remapped to Cmd the way [`macos_universal_binding_modifiers`] rewrites
/// *registered* accelerators) — a deliberate cross-platform choice per
/// #803's brief, not an oversight.
///
/// Anything not matched above falls through to `app.handle` unchanged.
pub(crate) fn dispatch_event<A: AppLogic>(
    event: UiEvent,
    backend: &mut MacBackend,
    app: &mut A,
    caret_visible: &Rc<Cell<bool>>,
    caret_pause: &Rc<Cell<std::time::Instant>>,
) -> EventOutcome {
    if matches!(event, UiEvent::KeyPressed { .. } | UiEvent::CharTyped(_)) {
        caret_visible.set(true);
        caret_pause.set(std::time::Instant::now() + std::time::Duration::from_millis(500));
    }

    // Modal click dispatch: every mouse-down consults the
    // `ModalStack` via the shared dispatch layer before the app sees it,
    // so a click inside an open dialog stays inside the dialog and a
    // click outside dismisses it — instead of falling straight through
    // to whatever widget is underneath. `route_pointer` may
    // return 0..n events (e.g. dismiss emits `MouseDown` +
    // `Palette(Closed)`); each goes through the shared `preprocess_event`
    // (which folds double-clicks, clears the selection display, etc. —
    // see this function's doc), and the outcomes are folded the way
    // `gtk::run`'s click loop folds them: `Exit` wins immediately, else
    // `Redraw` wins over `Continue`.
    if let UiEvent::MouseDown { .. } = &event {
        let dispatched = {
            let stack_rc = backend.modal_stack_handle();
            let drag_rc = backend.drag_state_handle();
            let stack = stack_rc.borrow();
            let mut drag = drag_rc.borrow_mut();
            crate::dispatch::route_pointer(
                &stack,
                &mut drag,
                backend.text_selection_state_mut(),
                event,
            )
        };
        let mut outcome = EventOutcome::Continue;
        for ev in dispatched {
            let step = runtime::preprocess_event(ev, backend, app);
            if matches!(step, EventOutcome::Exit) {
                return EventOutcome::Exit;
            }
            // Keep the *earliest* `RedrawAfter` deadline seen
            // in this batch rather than the first non-`Continue` one — see
            // `Reaction::merge`'s doc for why that distinction matters.
            outcome = outcome.merge(step);
        }
        return outcome;
    }

    // Route a `MouseMoved` through `route_pointer` so
    // an in-progress `TextSelection`/scrollbar/split-divider drag (armed
    // by the `MouseDown` branch above) emits its synthetic event
    // (`TextSelectionChanged`/`ScrollOffsetChanged`/`SplitDividerDragged`)
    // alongside the plain `MouseMoved` — mirrors gtk::run's motion
    // controller / win::run::route_mouse_move. The plain `MouseMoved`
    // goes to `preprocess_event` (pointer hover, widget Enter/Leave); the
    // extra event, if any, recurses into `dispatch_event` so its own
    // pre-processing applies uniformly — safe because
    // `dispatch_mouse_drag` never emits a second `MouseMoved`.
    if let UiEvent::MouseMoved { .. } = &event {
        let events = {
            let stack_rc = backend.modal_stack_handle();
            let drag_rc = backend.drag_state_handle();
            let stack = stack_rc.borrow();
            let mut drag = drag_rc.borrow_mut();
            crate::dispatch::route_pointer(
                &stack,
                &mut drag,
                backend.text_selection_state_mut(),
                event,
            )
        };
        let mut outcome = EventOutcome::Continue;
        for ev in events {
            let step = if matches!(ev, UiEvent::MouseMoved { .. }) {
                runtime::preprocess_event(ev, backend, app)
            } else {
                dispatch_event(ev, backend, app, caret_visible, caret_pause)
            };
            if matches!(step, EventOutcome::Exit) {
                return EventOutcome::Exit;
            }
            // Earliest `RedrawAfter` wins — see
            // `Reaction::merge`'s doc.
            outcome = outcome.merge(step);
        }
        return outcome;
    }

    // Route a `MouseUp` through `route_pointer` so an
    // in-progress drag ends cleanly — mirrors gtk::run's
    // `connect_released` / win::run::route_mouse_up. `dispatch_mouse_up`
    // always returns exactly one `MouseUp` (see its doc), rewritten with
    // `widget` when the release lands inside an open modal, then goes to
    // `preprocess_event` like every other backend's release.
    if let UiEvent::MouseUp { .. } = &event {
        let ev = {
            let stack_rc = backend.modal_stack_handle();
            let drag_rc = backend.drag_state_handle();
            let stack = stack_rc.borrow();
            let mut drag = drag_rc.borrow_mut();
            crate::dispatch::route_pointer(
                &stack,
                &mut drag,
                backend.text_selection_state_mut(),
                event,
            )
            .into_iter()
            .next()
            .expect("dispatch_mouse_up always returns exactly one MouseUp")
        };
        return runtime::preprocess_event(ev, backend, app);
    }

    // Everything else — double-click folding, ActivityBar redirect,
    // Tab/Shift+Tab focus cycling, accelerators,
    // Ctrl-C/Cmd-V/middle-click/Ctrl-A, selection-display
    // clearing, TextSelectionChanged — is the shared pipeline. See this
    // function's doc.
    runtime::preprocess_event(event, backend, app)
}

/// The dispatch callback [`control::ControlPort::service`] runs for every
/// [`UiEvent`] a `ControlRequest` synthesizes — the same funnel
/// [`crate::macos::testing::MacDriver::dispatch`] runs for a scripted test
/// event, [`dispatch_event`] above. This is what makes
/// `ControlHandle::key`/`type_text` behave like real keyboard input on
/// macOS — Tab focus cycling, declared accelerators, Ctrl-C/Cmd-V/Ctrl-A —
/// instead of a direct `AppLogic::handle` call that bypasses all of it.
///
/// Like [`crate::gtk::run::control_dispatch`] and unlike
/// [`crate::tui::run::control_dispatch`], there is no extra backend-
/// translation stage to run first: macOS's mouse-routing (`route_pointer`)
/// and double-click folding already happen inside [`dispatch_event`]
/// itself, not as a shared step every event re-enters — and no
/// `ControlRequest` variant synthesizes a raw `MouseDown`/`MouseMoved`/
/// `MouseUp` that would need it (`Key`/`Type` synthesize `KeyPressed`;
/// `Act`'s routed events are already app-level, via
/// `crate::a11y::route_action`). Fetches fresh caret-blink handles from
/// `backend` on every call rather than threading them through, mirroring
/// [`crate::macos::testing::MacDriver::dispatch`]'s identical pattern —
/// cheap `Rc` clones, not a reallocation.
#[cfg(feature = "control")]
pub(crate) fn control_dispatch<A: AppLogic>(
    event: UiEvent,
    app: &mut A,
    backend: &mut MacBackend,
) -> Reaction {
    let caret_visible = backend.caret_visible_handle();
    let caret_pause = backend.caret_blink_pause_handle();
    dispatch_event(event, backend, app, &caret_visible, &caret_pause)
}

/// Render one frame: `begin_frame` + [`MacBackend::enter_frame_scope`] +
/// `end_frame` — the whole body of `run`'s `paint` closure, depending on
/// no live `NSView`, only a [`Viewport`] + a borrowed `CGContextRef`.
/// Shared by the live runner and [`super::testing::MacDriver`] — mirrors
/// [`crate::gtk::run::render_frame`].
///
/// # Panic safety
///
/// `drawRect:` (below) runs this from inside objc2's `define_class!`
/// dispatch trampoline — a C ABI callback that cannot unwind — so
/// `app.render` (arbitrary consumer code, or a `MacBackend` rasteriser's
/// reachable `todo!()`, the exact shape of the vimcode#896 incident that
/// prompted quadraui#922) is wrapped in its own `catch_unwind` instead of
/// being allowed to unwind through that boundary into `abort()`.
///
/// This catches specifically *inside* the closure passed to
/// [`MacBackend::enter_frame_scope`], not around the call to
/// `enter_frame_scope` itself: `enter_frame_scope`'s own cleanup (restoring
/// `current_cg_ptr`, stopping text-run recording) runs as plain code after
/// its closure argument returns, with no `Drop` guard backing it — if the
/// closure unwound instead of returning, that cleanup would never run and
/// `current_cg_ptr` would stay stuck non-null past this frame. Catching
/// here means the closure always returns normally (the panic is already
/// resolved to `Err` before the closure's body ends), so
/// `enter_frame_scope` never sees an unwind and its cleanup runs exactly
/// as it would for a successful frame — this is the "frame scope opened
/// by `enter_frame_scope` must be closed" half of #922's requirements.
/// `draw_rect`'s own outer `catch_unwind` around this whole function is
/// separate defense-in-depth for the code *outside* this closure (the
/// `tab_stops` call below, `begin_frame`/`end_frame` themselves) — see
/// that method's doc.
pub(crate) fn render_frame<A: AppLogic>(
    backend: &mut MacBackend,
    app: &A,
    viewport: Viewport,
    ctx: CGContextRef,
) {
    backend.begin_frame(viewport);
    // The focused widget's rect, resolved before the frame scope opens.
    let focus_ring_rect =
        runtime::focused_stop_rect(backend, app, <A as AppLogic>::AreaId::default());
    backend.enter_frame_scope(ctx, |b| {
        // Background fill so the area between rasterised chrome
        // (e.g. tab_bar at the top + status_bar at the bottom) has a
        // consistent backdrop until all content is rasterised, and so
        // this frame's unpainted regions don't composite with whatever
        // the *previous* frame (possibly a different `AppLogic`, in a
        // test driver that swaps apps between `render` calls) left
        // behind. Uses the current theme's background instead of a
        // fixed shade so unpainted areas match the theme. Lives inside
        // this shared `render_frame` — rather than the live
        // `QuadraView::draw_rect` caller alone — so [`super::testing::MacDriver`]
        // gets the same per-frame clear the live runner does.
        let rect = CGRect::new(
            &CGPoint::new(0.0, 0.0),
            &CGSize::new(viewport.width as f64, viewport.height as f64),
        );
        // SAFETY: `ctx` is a non-null `CGContextRef` borrowed for the
        // duration of this `enter_frame_scope` call.
        unsafe {
            fill_frame_background(ctx, rect, b.current_theme().background);
        }
        let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.render(&mut *b, <A as AppLogic>::AreaId::default());
        }));
        if let Err(payload) = rendered {
            crate::desktop::report_caught_panic_once(
                "macos::run::render_frame (app.render)",
                payload.as_ref(),
            );
            // Skip the rest of this frame — the focus ring / selection
            // highlight below both read state a panicking `render` may
            // have left inconsistent.
            return;
        }
        // After app.render: paint the focus-ring convention, same
        // reasoning as `apply_selection_highlight` below for staying
        // inside this closure — `MacBackend::current_cg` is only
        // non-null here.
        if let Some(rect) = focus_ring_rect {
            b.draw_focus_ring(rect);
        }
        // After app.render: overlay the text-selection highlight on top of
        // the rendered content — mirrors gtk::run::render_frame's
        // `apply_selection_highlight(cr)` call and win::run::render_frame's
        // `apply_selection_highlight()` call, both made at this same point
        // in the frame. Stays inside this closure (unlike GTK/Win, which
        // call it just after their own render_frame's paint step) because
        // `MacBackend::current_cg` — which the highlight paint needs — is
        // only non-null inside `enter_frame_scope`.
        b.apply_selection_highlight();
        // Open popups paint above the frame, the ring and the highlight.
        crate::popup::paint_open_popups_caught(&mut *b);
    });
    backend.end_frame();
}

/// One-way "this runner's window is gone for good" latch, shared by the
/// same `Rc` between [`QuadraViewIvars::window_closed`] and
/// [`MacBootstrap::window_closed`].
///
/// It exists because AppKit has no predicate that answers "does this
/// window still exist". The obvious candidates all answer a *different*
/// question:
///
/// - `NSWindow::isVisible` answers "is this window onscreen", which is
///   `NO` for an `orderOut:`-ed window ([`crate::backend::WindowControl::hide`]),
///   for a miniaturized one ([`crate::backend::WindowControl::minimize`],
///   the yellow traffic light, or Cmd-M), and for every window of an app
///   the user hid with Cmd-H. All of those are states a window
///   legitimately comes back from, via
///   [`crate::backend::WindowControl::show`]/[`crate::backend::WindowControl::restore`].
/// - `NSApplication::windows()` is process-global: it answers "does the
///   *process* still have any window", which stays `true` for a host's
///   own AppKit windows long after quadraui's is gone.
///
/// `windowWillClose:` is the exact signal: AppKit posts it once, when
/// the window really is closing, and never for a hide or a miniaturize.
/// [`MacRunner::window_open`] reads this latch so a host driving
/// `step`/`pump` keeps getting [`StepOutcome::Continue`] — and therefore
/// keeps pumping the very events that drive `deminiaturize:`/`show` —
/// while the window is merely offscreen.
#[derive(Default)]
pub(crate) struct WindowCloseFlag {
    closed: Cell<bool>,
}

impl WindowCloseFlag {
    /// Latch the window as closed. Idempotent: AppKit may post
    /// `windowWillClose:` only once, but a second call must not
    /// un-close anything.
    fn note_closed(&self) {
        self.closed.set(true);
    }

    /// [`StepOutcome::Continue`] until [`Self::note_closed`] has run,
    /// [`StepOutcome::Exited`] forever after.
    fn outcome(&self) -> StepOutcome {
        if self.closed.get() {
            StepOutcome::Exited
        } else {
            StepOutcome::Continue
        }
    }
}

/// In-flight synthetic momentum glide for one discrete (non-trackpad)
/// wheel notch, animated via [`Transition`] rather than dispatched as a
/// single lump — see `events.rs`'s "Precise vs. discrete deltas" doc.
///
/// `total_dx`/`total_dy` is the total delta this glide must deliver;
/// `delivered_dx`/`delivered_dy` is the whole-unit amount already
/// dispatched out of it (the previous tick's
/// [`wheel_momentum_quantized_target`] result), read back by
/// [`fold_wheel_momentum_remaining`] if another notch arrives before
/// this glide finishes.
struct WheelMomentum {
    transition: Transition,
    total_dx: f32,
    total_dy: f32,
    delivered_dx: f32,
    delivered_dy: f32,
    x: f32,
    y: f32,
}

/// `QuadraView`'s per-instance state. `last_viewport` is retained for
/// diagnostics + future paint↔click harness work; `paint` / `handle`
/// are the AppLogic bridge.
pub(crate) struct QuadraViewIvars {
    last_viewport: Cell<Viewport>,
    /// Concrete (not type-erased) — unlike `paint`/`handle`, `MacBackend`
    /// doesn't depend on the app's `A: AppLogic`, so responder methods
    /// can reach it directly. Used by `mouseDown:` to stash the
    /// raw press `NSEvent` for `Backend::begin_window_drag` before the
    /// press is translated to a portable `UiEvent`.
    backend: Rc<RefCell<MacBackend>>,
    paint: PaintFn,
    handle: HandleFn,
    /// See [`TickFn`]'s doc.
    tick: TickFn,
    /// Resize-settle debounce state — see
    /// [`crate::runtime::ResizeDebouncer`]'s doc. `view_frame_did_change`
    /// calls `note()` on every AppKit frame-change notification;
    /// `resize_debounce_fired` calls `take()` once `resize_timer` proves
    /// the drag has settled.
    resize_debouncer: RefCell<ResizeDebouncer>,
    /// The in-flight one-shot resize-settle timer, if any — invalidated
    /// and replaced on every `view_frame_did_change` so a live drag keeps
    /// pushing the deadline out, mirroring `SetTimer`'s
    /// replace-if-already-armed semantics on Windows (`win::run`'s
    /// `WM_SIZE`/`WM_TIMER` arms) and GTK's cancel-and-reschedule
    /// `glib::SourceId`.
    resize_timer: RefCell<Option<Retained<NSTimer>>>,
    /// One-shot double-dispatch guard — shared
    /// with [`QuadraAppDelegateIvars::exit_gate`] via the same `Rc`
    /// (constructed once in [`run_with`]). Marked granted by
    /// [`QuadraView::evaluate_window_should_close`] the moment it resolves
    /// a close to `Reaction::Exit`, and by this view's
    /// [`ReactionSink::request_exit`] before it calls `[NSApp terminate:]`;
    /// checked by [`QuadraAppDelegate::evaluate_should_terminate`] so
    /// neither route re-dispatches `UiEvent::WindowClose` for an exit the
    /// app already granted. See [`ExitGate`]'s doc for both sequences.
    exit_gate: Rc<ExitGate>,
    /// Latched by this view's `windowWillClose:` and read by
    /// [`MacRunner::window_open`] through the same `Rc`, held as
    /// [`MacBootstrap::window_closed`]. See [`WindowCloseFlag`]'s doc.
    window_closed: Rc<WindowCloseFlag>,
    /// The currently-animating discrete-wheel momentum glide, if any.
    /// `None` whenever no synthetic glide is in flight (trackpad
    /// scrolling never touches this — see [`WheelMomentum`]'s doc).
    wheel_momentum: RefCell<Option<WheelMomentum>>,
    /// The in-flight *repeating* momentum timer, if any. Unlike
    /// `resize_timer` (one-shot, re-armed from scratch on every
    /// notification), this timer is armed once per glide and left
    /// running across folded notches — see
    /// `start_or_extend_wheel_momentum`'s doc.
    momentum_timer: RefCell<Option<Retained<NSTimer>>>,
    /// `false` until `viewDidChangeEffectiveAppearance` has fired once.
    /// AppKit calls that hook once during [`run_with`]'s
    /// `window.setContentView(Some(&view))` — before the window is even
    /// key — when the view's effective appearance first resolves
    /// against its window; that call carries no real OS change. See
    /// the hook's own doc for why the first call is swallowed rather
    /// than dispatched.
    appearance_change_seen: Cell<bool>,
    /// The `NSTrackingArea` installed by `update_tracking_areas` the
    /// first time AppKit calls it, kept alive here so it isn't
    /// deallocated out from under AppKit's tracking-area list. `None`
    /// until that first call — see that method's doc for why one
    /// `NSTrackingAreaOptions::InVisibleRect` area, installed once,
    /// never needs replacing on resize.
    cursor_tracking_area: RefCell<Option<Retained<NSTrackingArea>>>,
    /// A frame skipped under re-entrant borrow contention — see [`app_closures`].
    paint_deferred: crate::desktop::DeferredPaint,
    /// Pointer moves not yet dispatched — see [`QuadraView::note_move`].
    mouse_moves: crate::desktop::MouseMoveCoalescer,
    /// The latest left-button `mouseDragged:` event of the press in
    /// progress, cleared on its `mouseUp:`. `beginDraggingSessionWithItems:
    /// event:source:` needs the mouse event driving the drag, and the
    /// drag-out request arrives through `AppLogic::handle`, where the
    /// `NSEvent` itself is long gone — see
    /// [`QuadraView::begin_drag_out_session`].
    last_drag_event: RefCell<Option<Retained<NSEvent>>>,
}

define_class!(
    /// Quadraui's custom `NSView`. `drawRect:` resolves viewport +
    /// CG context, paints the frame background,
    /// then delegates to the stored `paint` closure so the active
    /// [`AppLogic`] can render on top. Responder methods translate
    /// `NSEvent` → [`UiEvent`] and route through the stored `handle`
    /// closure for `AppLogic::handle`.
    //
    // SAFETY:
    // - NSView is documented to be subclassable for custom drawing.
    // - MainThreadOnly: AppKit views must be created + used on the
    //   main thread; `QuadraView::new` enforces this via the
    //   `MainThreadMarker` argument.
    // - `QuadraView` doesn't implement Drop — its ivars hold owned
    //   `Box<dyn Fn>` smart pointers that drop cleanly when the
    //   class instance is finalized by the Obj-C runtime.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "QuadraUiView"]
    #[ivars = QuadraViewIvars]
    pub(crate) struct QuadraView;

    impl QuadraView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.flush_moves();
            let bounds = self.bounds();
            let scale = self
                .window()
                .map(|w| w.backingScaleFactor())
                .unwrap_or(1.0);

            let viewport = Viewport::new(
                bounds.size.width as f32,
                bounds.size.height as f32,
                scale as f32,
            );
            self.ivars().last_viewport.set(viewport);

            // `currentContext` is a safe method. `drawRect:` is always
            // invoked inside a valid graphics scope, so it always returns
            // `Some` here.
            let Some(gctx) = NSGraphicsContext::currentContext() else {
                return;
            };
            // Custom opaque return type makes objc2's encoding check
            // accept the `CGContext` selector — see the long-form
            // explanation on [`OpaqueCGContext`].
            let cg_opaque: *mut OpaqueCGContext = unsafe { msg_send![&*gctx, CGContext] };
            if cg_opaque.is_null() {
                return;
            }
            let cg_ref: CGContextRef = cg_opaque.cast();

            // Background fill happens inside `render_frame` (shared by
            // this live path and `super::testing::MacDriver`), not here.
            //
            // Now run the app's render via the stored closure. `paint`
            // owns the `begin_frame` / frame-scope / `end_frame`
            // orchestration, so this method knows nothing about `A`.
            //
            // `drawRect:` is objc2's `define_class!`-generated dispatch
            // trampoline invoking this method directly — a C ABI callback
            // that cannot unwind. `catch_unwind` here is the outermost
            // guard for everything `paint` does (the primary guard,
            // around `app.render` specifically, lives inside
            // `render_frame` itself — see its doc for why that inner
            // placement keeps `MacBackend::enter_frame_scope`'s
            // frame-scope bracket balanced); this one is defense-in-depth
            // for anything else `paint` runs (`tab_stops`, `begin_frame`/
            // `end_frame`), so a panic there degrades to "this frame is
            // blank" instead of aborting the host process.
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (self.ivars().paint)(viewport, cg_ref)
            })) {
                Ok(painted) => self.ivars().paint_deferred.record(painted),
                Err(payload) => crate::desktop::report_caught_panic_once(
                    "macos::run::QuadraView::draw_rect (paint)",
                    payload.as_ref(),
                ),
            }
        }

        /// Top-left origin to match TUI + GTK conventions.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// Required so AppKit routes `keyDown:` here.
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        // ── Pointer cursor ────────────────────────────────────────
        //
        // `Backend::set_cursor` (see `MacBackend::set_cursor`'s doc)
        // applies the requested shape immediately via a one-shot
        // `NSCursor::set()`, which only lasts until AppKit's own
        // cursor machinery next decides what the pointer should show.
        // These three overrides are what makes that machinery agree
        // with the shape the app asked for instead of silently
        // reverting to the arrow on the next mouse move:
        //
        // - `updateTrackingAreas` installs one `NSTrackingArea`
        //   covering the view (`InVisibleRect`, so it never needs
        //   recreating on resize) with the `CursorUpdate` option —
        //   this is what makes AppKit call `cursorUpdate:` on every
        //   subsequent mouse move.
        //   `EnabledDuringMouseDrag` keeps those calls coming while a
        //   mouse button is held, so a divider drag that calls
        //   `set_cursor` on `MouseDown` keeps its resize cursor for
        //   the whole drag instead of only the first frame.
        //   `ActiveAlways` (rather than the conventional
        //   `ActiveInKeyWindow`) keeps this view re-asserting its own
        //   cursor even while another app is frontmost — matching
        //   `NSCursor::set()`'s own global, not-key-window-scoped
        //   behavior, which the rest of this mechanism exists to keep
        //   current.
        // - `cursorUpdate:` re-applies `MacBackend::requested_cursor()`
        //   every time AppKit invokes it.
        // - `resetCursorRects` is AppKit's older, rect-based cursor
        //   mechanism — invoked independently of the tracking area
        //   above (e.g. when the window becomes key). Registering the
        //   same shape there too means a code path that only
        //   triggers *that* mechanism still shows the right cursor.

        /// See the "Pointer cursor" section doc above.
        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            unsafe {
                let _: () = msg_send![super(self), updateTrackingAreas];
            }
            if self.ivars().cursor_tracking_area.borrow().is_some() {
                return;
            }
            // SAFETY: `owner` points at this live `QuadraView`, which
            // implements `cursorUpdate:` below — the selector
            // `NSTrackingArea` sends it. The cast is a no-op upcast
            // through the Obj-C class chain (`QuadraView` → `NSView` →
            // `NSResponder` → `NSObject`), the same one [`run_with`]'s
            // `view_obj` performs for its own notification-observer
            // registrations.
            let owner: &AnyObject = unsafe { &*(self as *const Self as *const AnyObject) };
            // `InVisibleRect` makes the `rect` argument itself
            // irrelevant — AppKit recomputes the tracked region from
            // the view's own visible rect on every geometry change —
            // so the view's current bounds are just a reasonable
            // initial value.
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    self.bounds(),
                    NSTrackingAreaOptions::CursorUpdate
                        | NSTrackingAreaOptions::ActiveAlways
                        | NSTrackingAreaOptions::InVisibleRect
                        | NSTrackingAreaOptions::EnabledDuringMouseDrag,
                    Some(owner),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().cursor_tracking_area.borrow_mut() = Some(area);
        }

        /// See the "Pointer cursor" section doc above. `try_borrow`, not
        /// `borrow`: AppKit can dispatch this selector while
        /// `AppLogic::handle` is still holding `backend.borrow_mut()`
        /// further up this exact call stack — `MacBackend::show_context_menu`
        /// blocks in `popUpMenuPositioningItem:atLocation:inView:` and
        /// `services.rs`'s `NSOpenPanel`/`NSSavePanel`/`NSAlert` all block in
        /// `runModal()`, each spinning a *nested* AppKit run loop that keeps
        /// delivering `cursorUpdate:` (the tracking area above is
        /// `ActiveAlways` + `EnabledDuringMouseDrag`) while the mouse moves
        /// over the view. A plain `.borrow()` here would hit
        /// `BorrowMutError` and panic straight across this `define_class!`
        /// trampoline's C ABI boundary — no `catch_unwind` sits between here
        /// and the nested run loop's caller, so that panic aborts the
        /// process instead of unwinding — the same hazard
        /// `viewDidChangeEffectiveAppearance` documents and guards against
        /// above. Dropping one cursor re-apply under contention is
        /// invisible; aborting the host process is not.
        #[unsafe(method(cursorUpdate:))]
        fn objc_cursor_update(&self, _event: &NSEvent) {
            let Ok(backend) = self.ivars().backend.try_borrow() else {
                return;
            };
            let shape = backend.requested_cursor();
            drop(backend);
            mac_cursor_for_shape(shape).set();
        }

        /// See the "Pointer cursor" section doc above, and
        /// `cursorUpdate:`'s doc for why this borrows with `try_borrow`
        /// rather than `borrow`.
        #[unsafe(method(resetCursorRects))]
        fn objc_reset_cursor_rects(&self) {
            let Ok(backend) = self.ivars().backend.try_borrow() else {
                return;
            };
            let shape = backend.requested_cursor();
            drop(backend);
            self.addCursorRect_cursor(self.bounds(), &mac_cursor_for_shape(shape));
        }

        // ── Mouse press / release ────────────────────────────────

        #[unsafe(method(mouseDown:))]
        fn objc_mouse_down(&self, event: &NSEvent) {
            // Stash the raw press before it's translated to a
            // portable `UiEvent`, so `Backend::begin_window_drag` (called
            // later, from `AppLogic::handle`, if the app decides this
            // press landed in its CSD titlebar band) has the
            // *originating* `NSEvent` `performWindowDragWithEvent:`
            // requires — mirrors `gtk::run`'s `GestureClick::connect_pressed`
            // stashing the raw GDK press context the same way.
            //
            // `ClassType::retain` (safe: `NSEvent` is immutable, so it
            // satisfies `IsRetainable`) bumps the refcount and hands back
            // an owned `Retained<NSEvent>` that can outlive this call,
            // unlike the borrowed `event: &NSEvent` parameter.
            let retained: Retained<NSEvent> = event.retain();
            if let Ok(mut backend) = self.ivars().backend.try_borrow_mut() {
                backend.stash_window_press(retained);
            }

            let (x, y, flags) = self.locate(event);
            self.dispatch(ns_mouse_down(event.buttonNumber() as i64, x, y, flags));
        }

        #[unsafe(method(rightMouseDown:))]
        fn objc_right_mouse_down(&self, event: &NSEvent) {
            let (x, y, flags) = self.locate(event);
            self.dispatch(ns_mouse_down(event.buttonNumber() as i64, x, y, flags));
        }

        #[unsafe(method(otherMouseDown:))]
        fn objc_other_mouse_down(&self, event: &NSEvent) {
            let (x, y, flags) = self.locate(event);
            self.dispatch(ns_mouse_down(event.buttonNumber() as i64, x, y, flags));
        }

        #[unsafe(method(mouseUp:))]
        fn objc_mouse_up(&self, event: &NSEvent) {
            self.ivars().last_drag_event.borrow_mut().take();
            let (x, y, _flags) = self.locate(event);
            self.dispatch(ns_mouse_up(event.buttonNumber() as i64, x, y));
        }

        #[unsafe(method(rightMouseUp:))]
        fn objc_right_mouse_up(&self, event: &NSEvent) {
            let (x, y, _flags) = self.locate(event);
            self.dispatch(ns_mouse_up(event.buttonNumber() as i64, x, y));
        }

        #[unsafe(method(otherMouseUp:))]
        fn objc_other_mouse_up(&self, event: &NSEvent) {
            let (x, y, _flags) = self.locate(event);
            self.dispatch(ns_mouse_up(event.buttonNumber() as i64, x, y));
        }

        // ── Mouse move / drag ────────────────────────────────────

        #[unsafe(method(mouseMoved:))]
        fn objc_mouse_moved(&self, event: &NSEvent) {
            self.note_move(event, None);
        }

        /// Also stashes the event for a drag-out session (see
        /// `last_drag_event`). A drag past the view's bounds is dispatched
        /// at once instead of waiting for the next paint's coalesced
        /// flush, so a drag-out it triggers starts from inside this
        /// `mouseDragged:` callback, with this event as its driver.
        #[unsafe(method(mouseDragged:))]
        fn objc_mouse_dragged(&self, event: &NSEvent) {
            *self.ivars().last_drag_event.borrow_mut() = Some(event.retain());
            self.note_move(event, Some(MouseButton::Left));
            let (x, y, _flags) = self.locate(event);
            if !self.bounds_contain(x, y) {
                self.flush_moves();
            }
        }

        #[unsafe(method(rightMouseDragged:))]
        fn objc_right_mouse_dragged(&self, event: &NSEvent) {
            self.note_move(event, Some(MouseButton::Right));
        }

        #[unsafe(method(otherMouseDragged:))]
        fn objc_other_mouse_dragged(&self, event: &NSEvent) {
            self.note_move(event, Some(MouseButton::Middle));
        }

        // ── Scroll wheel + key down ──────────────────────────────

        /// Trackpad ("precise") deltas are dispatched straight through —
        /// AppKit already drives a decaying stream of real `scrollWheel:`
        /// calls during a momentum-phase flick, so animating them again
        /// here would double the glide. A discrete wheel notch
        /// (`hasPreciseScrollingDeltas() == false`) has no such native
        /// follow-up, so it's wired through `start_or_extend_wheel_momentum`
        /// to glide via `Transition` instead of landing as a single lump.
        /// `route_wheel_event` makes that decision as a pure function; see
        /// `events.rs`'s "Precise vs. discrete deltas" doc for the full
        /// rationale and the pure math behind the glide.
        #[unsafe(method(scrollWheel:))]
        fn objc_scroll_wheel(&self, event: &NSEvent) {
            let (x, y, _flags) = self.locate(event);
            // SAFETY: scrollingDeltaX/Y/hasPreciseScrollingDeltas are safe
            // on a scroll event.
            let dx = event.scrollingDeltaX();
            let dy = event.scrollingDeltaY();
            let precise = event.hasPreciseScrollingDeltas();
            // Reset the overlay scrollbar idle-fade clock on every
            // delta — precise trackpad and discrete wheel notch alike —
            // so the bar snaps to full opacity for the hold window
            // regardless of which `WheelRouting` arm handles delivery.
            // `line_height` is also what `route_wheel_event` scales an
            // imprecise (discrete wheel) delta by to land it in points.
            let mut line_height = 1.0_f32;
            if let Ok(mut backend) = self.ivars().backend.try_borrow_mut() {
                backend.note_scroll_activity();
                line_height = backend.line_height();
            }
            match route_wheel_event(precise, dx, dy, x, y, line_height) {
                WheelRouting::Immediate(ev) => {
                    self.cancel_wheel_momentum();
                    self.dispatch(ev);
                }
                WheelRouting::Glide { dx, dy, x, y } => {
                    self.start_or_extend_wheel_momentum(dx, dy, x, y);
                }
            }
        }

        #[unsafe(method(keyDown:))]
        fn objc_key_down(&self, event: &NSEvent) {
            let flags = event.modifierFlags().0;
            let key_code = event.keyCode();
            let repeat = event.isARepeat();
            // Dispatched before the composed `KeyPressed` so a
            // layout-independent Option+letter chord is matchable.
            let mods = ns_modifier_flags_to_quadraui(flags);
            if let Some(physical) = mac_option_letter_physical_key(key_code, mods, repeat) {
                self.dispatch(physical);
            }
            let chars_ns = event.characters();
            let chars_str = chars_ns.as_ref().map(|s| s.to_string());
            if let Some(ev) = ns_key_to_uievent(chars_str.as_deref(), key_code, flags, repeat) {
                self.dispatch(ev);
            }
        }

        // ── Window resize ────────────────────────────────────────

        /// Registered (in [`run`]) as the observer for
        /// `NSViewFrameDidChangeNotification`, which fires whenever this
        /// view's `frame` changes — live window resize, programmatic
        /// resize, and the split-second the window first opens. Compares
        /// against `last_viewport` (also updated here) so a notification
        /// that doesn't actually change the size — AppKit can post one
        /// on origin-only moves — doesn't spam the debouncer with a
        /// same-size note.
        ///
        /// The `WindowResized` *dispatch* itself is debounced
        /// (quadraui#780, mirroring TUI/GTK's `RESIZE_SETTLE` — see
        /// `crate::runtime::RESIZE_SETTLE`'s doc for the full
        /// rationale): a live window drag delivers a burst of these
        /// notifications, so this stashes the latest size in
        /// `resize_debouncer` and (re)arms a one-shot `NSTimer` rather
        /// than dispatching immediately. Painting stays live regardless
        /// — `drawRect:` re-resolves the view's real `bounds` every
        /// frame independent of whether the debounced event has fired.
        #[unsafe(method(viewFrameDidChange:))]
        fn view_frame_did_change(&self, _note: &NSNotification) {
            let bounds = self.bounds();
            let scale = self
                .window()
                .map(|w| w.backingScaleFactor())
                .unwrap_or(1.0);
            let viewport = Viewport::new(
                bounds.size.width as f32,
                bounds.size.height as f32,
                scale as f32,
            );
            if self.ivars().last_viewport.get() == viewport {
                return;
            }
            self.ivars().last_viewport.set(viewport);
            self.ivars().resize_debouncer.borrow_mut().note(viewport);

            // Cancel any not-yet-fired settle timer from an earlier
            // notification in this same burst, then arm a fresh one —
            // the drag keeps pushing the deadline out until it settles.
            if let Some(old) = self.ivars().resize_timer.borrow_mut().take() {
                old.invalidate();
            }
            // SAFETY: `self` is a valid, live `QuadraView` (an `NSObject`
            // subclass via `NSView`/`NSResponder`) for at least as long as
            // this method call — same no-op upcast [`run`] uses to
            // register the `viewFrameDidChange:` observer itself.
            let self_obj: &AnyObject = unsafe { &*(self as *const Self as *const AnyObject) };
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    RESIZE_SETTLE.as_secs_f64(),
                    self_obj,
                    sel!(resizeDebounceFired:),
                    None,
                    false,
                )
            };
            self.ivars().resize_timer.borrow_mut().replace(timer);
        }

        /// Fires once `RESIZE_SETTLE` after the last `viewFrameDidChange:`
        /// in a burst — see that method's doc. Dispatches the coalesced
        /// size, if any, as a single `WindowResized`.
        #[unsafe(method(resizeDebounceFired:))]
        fn resize_debounce_fired(&self, _timer: &NSTimer) {
            self.ivars().resize_timer.borrow_mut().take();
            if let Some(viewport) = self.ivars().resize_debouncer.borrow_mut().take() {
                self.dispatch(UiEvent::WindowResized { viewport });
            }
        }

        /// Fires every [`WHEEL_MOMENTUM_TICK`] while a discrete-wheel
        /// momentum glide is in flight — see `start_or_extend_wheel_momentum`
        /// for how it's armed and `WheelMomentum`'s doc for the state it
        /// reads. Samples the glide's eased progress, computes the
        /// whole-unit cumulative target via
        /// [`wheel_momentum_quantized_target`], dispatches only the
        /// incremental (always whole-unit) delta since the last tick, and
        /// tears the glide down once it finishes.
        #[unsafe(method(wheelMomentumTick:))]
        fn wheel_momentum_tick(&self, _timer: &NSTimer) {
            let now = Instant::now();
            let (tick_dx, tick_dy, x, y, finished) = {
                let mut momentum = self.ivars().wheel_momentum.borrow_mut();
                let Some(state) = momentum.as_mut() else {
                    return;
                };
                let eased = ease_out_cubic(state.transition.progress_at(now));
                let target_dx = wheel_momentum_quantized_target(state.total_dx, eased);
                let target_dy = wheel_momentum_quantized_target(state.total_dy, eased);
                let tick_dx = target_dx - state.delivered_dx;
                let tick_dy = target_dy - state.delivered_dy;
                let (x, y) = (state.x, state.y);
                let finished = state.transition.is_finished_at(now);
                state.delivered_dx = target_dx;
                state.delivered_dy = target_dy;
                (tick_dx, tick_dy, x, y, finished)
            };
            if tick_dx != 0.0 || tick_dy != 0.0 {
                self.dispatch(UiEvent::Scroll {
                    widget: None,
                    delta: ScrollDelta::new(tick_dx, tick_dy),
                    position: Point::new(x, y),
                });
            }
            if finished {
                self.cancel_wheel_momentum();
            }
        }

        // ── Idle-poll fallback: drain, then tick ─────────────────────
        //
        // Target of [`run_with`]'s repeating `NSTimer`, armed at
        // `crate::runtime::IDLE_POLL_CEILING` (250ms) — the macOS twin
        // of GTK's `glib::timeout_add_local(IDLE_POLL_CEILING, ...)` →
        // `drain_and_tick` idle safety net, draining the queue first for
        // the same reason GTK's does. `AppLogic::tick` otherwise fires
        // only off a native event or an explicit
        // `Backend::request_frame_in` deadline, so a host that queues
        // deferred work with no further input and no re-arm has it
        // stranded; this picks it up within a quarter second.
        #[unsafe(method(idlePollTick:))]
        fn idle_poll_tick(&self, _timer: &NSTimer) {
            self.dispatch_queued_events();
            self.dispatch_tick();
        }

        // ── HiDPI runtime change ────────────────────────────────────
        //
        // Registered (in [`run`]) as the observer for
        // `NSWindowDidChangeBackingPropertiesNotification`, which AppKit
        // posts on the *window* whenever its `backingScaleFactor`
        // changes — a monitor drag across a DPI boundary, or the
        // system/external-display scaling setting changing live. Unlike
        // `viewFrameDidChange:` this needs no debounce: a DPI change
        // doesn't arrive as a rapid-fire burst the way a live resize
        // drag does. `drawRect:` already re-reads `backingScaleFactor()`
        // fresh on every paint (see its doc), so dispatching this and
        // letting the shared `crate::runtime::preprocess_event` force a
        // redraw is sufficient to re-measure — no separate
        // cached-scale field to update here the way `WinBackend`/
        // `GtkBackend` need.
        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn window_did_change_backing_properties(&self, _note: &NSNotification) {
            let scale = self
                .window()
                .map(|w| w.backingScaleFactor())
                .unwrap_or(1.0);
            self.dispatch(UiEvent::DpiChanged(scale as f32));
        }

        // ── System theme change ──────────────────────────────────────
        //
        // `NSView`'s own override point for "the effective appearance of
        // the receiver changing" — AppKit invokes this directly (no
        // `NSNotificationCenter` registration needed, unlike
        // `viewFrameDidChange:`/`windowDidChangeBackingProperties:`
        // above) whenever the OS Light/Dark setting flips or the app's
        // own `NSApplication.appearance` override changes, and (per
        // `NSControlTintDidChangeNotification`'s own deprecation note,
        // which points here as the replacement) is asserted to fire on
        // an accent-colour change too — unconfirmed in-repo; drop that
        // claim if a hardware smoke test shows otherwise. Loosely
        // mirrors `win::run::dispatch_event`'s `WM_SETTINGCHANGE` arm,
        // which folds the same light/dark + accent signal (plus
        // high-contrast) into one `SystemThemeChanged` — "loosely"
        // because that Win arm filters on `is_theme_setting_change` and
        // explicitly covers `SPI_SETHIGHCONTRAST`, where this arm needs
        // no filter and has no producer at all yet for reduce-motion
        // (`NSWorkspace.accessibilityDisplayOptionsDidChangeNotification`
        // would be the hook). Re-reads the full `SystemTheme` through
        // `PlatformServices::system_theme` rather than caching a stale
        // copy, the same way that `WM_SETTINGCHANGE` arm does via
        // `backend.services().system_theme()`. That read goes through
        // `NSApp.effectiveAppearance`, not this view's own
        // `effectiveAppearance` (see `MacPlatformServices::system_theme`'s
        // doc) — an ordering assumption that the app's appearance has
        // already resolved by the time AppKit reaches this view's
        // callback; true in every observed case, since the view's
        // effective appearance derives from the app's, but the one
        // place in this method that could silently report the *old*
        // theme for a single notification if a future AppKit ever
        // reorders it.
        //
        // No AppKit documentation states `NSView`'s default
        // implementation of this hook does anything, but forwarding to
        // it first — the way `init`/`retain`/`release` overrides
        // elsewhere in this crate do — costs nothing and survives a
        // future AppKit release giving it one.
        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn view_did_change_effective_appearance(&self) {
            unsafe {
                let _: () = msg_send![super(self), viewDidChangeEffectiveAppearance];
            }

            // AppKit fires this once during `run_with`'s
            // `window.setContentView(Some(&view))` — before the window
            // is even key, let alone visible — when the view's
            // effective appearance first resolves against its window.
            // That call is a startup artifact, not an OS change;
            // Win-GUI never emits a `SystemThemeChanged` at launch, so
            // swallow this one call to keep the two backends' event
            // streams aligned.
            if !self.ivars().appearance_change_seen.replace(true) {
                return;
            }

            // `backend` may already be mutably borrowed further up
            // this exact call stack: a file/folder picker's
            // `NSOpenPanel`/`NSSavePanel` `runModal` (see
            // `services.rs`'s module doc) spins a *nested* AppKit run
            // loop while `dispatch` → `AppLogic::handle` still holds
            // `backend.borrow_mut()` (see `dispatch`'s doc), and AppKit
            // propagates an appearance flip to every view behind that
            // modal panel during the nested loop. A plain `.borrow()`
            // here would hit `BorrowMutError` and panic straight across
            // this `define_class!` trampoline's C ABI boundary — before
            // `dispatch`'s own `catch_unwind` ever gets a chance to run
            // — aborting the process. `try_borrow` instead drops the
            // notification under contention, the same trade the GTK
            // runner makes for its own re-entrant
            // `MainContext::iteration` case (`gtk::run`'s `pump_depth` +
            // `try_borrow_mut`/`try_borrow_both` guards): a best-effort
            // live update beats a guaranteed abort, and the theme is
            // still available on the next real callback or the next
            // on-demand `system_theme()` poll. The borrowed `Ref` is a
            // temporary that drops at this statement's `;`, before
            // `dispatch` (→ `handle` → `backend.borrow_mut()`) ever
            // runs — collapsing this into a single `if let` would hold
            // the `Ref` across that call and panic instead.
            let theme = self
                .ivars()
                .backend
                .try_borrow()
                .ok()
                .and_then(|b| b.services().system_theme().ok());
            if let Some(theme) = theme {
                self.dispatch(UiEvent::SystemThemeChanged(theme));
            }
        }

        // ── OS file drop ─────────────────────────────────────────────
        //
        // `NSDraggingDestination`'s methods are informal/optional
        // protocol overrides on `NSView` — AppKit dispatches them by
        // selector once `registerForDraggedTypes:` (called in [`run`])
        // opts this view in, the same way `mouseDown:`/`scrollWheel:`
        // above are plain `NSResponder` overrides with no separate
        // protocol `impl` block needed.

        /// Accept a drag iff it carries at least one file-URL pasteboard
        /// item — see [`Self::drag_operation`].
        ///
        /// The answer itself lives in the plain `impl QuadraView` block
        /// below rather than here, because `define_class!` rewrites the
        /// signatures it generates (an ObjC `_cmd: Sel` is threaded in as
        /// the first argument, and a `-> bool` becomes `-> Bool`), so a
        /// method defined *inside* the macro is awkward to call from a
        /// sibling method inside it. Shared logic goes in the ordinary
        /// impl; the macro arms stay thin selector adapters.
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(
            &self,
            sender: &ProtocolObject<dyn NSDraggingInfo>,
        ) -> NSDragOperation {
            self.drag_operation(sender)
        }

        /// Same accept/reject answer as `draggingEntered:`, re-evaluated
        /// as AppKit calls this continuously while the drag hovers.
        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(
            &self,
            sender: &ProtocolObject<dyn NSDraggingInfo>,
        ) -> NSDragOperation {
            self.drag_operation(sender)
        }

        /// The user released the mouse button over this view — decode
        /// the dropped paths + drop location and dispatch
        /// `UiEvent::FilesDropped`. Returns `false` (declining the
        /// operation) if the drag turns out to carry no file paths after
        /// all, mirroring `draggingEntered:`'s reject case.
        ///
        /// Written as a single tail `if`/`else` rather than an early
        /// `return false`: `define_class!` declares the generated method
        /// as returning ObjC's `Bool` and converts the *tail* expression
        /// for us, so an early `return` of a Rust `bool` would not
        /// type-check.
        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let paths = self.dropped_paths_guarded(sender);
            if paths.is_empty() {
                false
            } else {
                let loc = sender.draggingLocation();
                let view_pt = self.convertPoint_fromView(loc, None);
                self.dispatch(ns_files_dropped(paths, view_pt.x, view_pt.y));
                true
            }
        }
    }

    // Needed to adopt `NSWindowDelegate` below — `QuadraView` inherits
    // from `NSView` (which already conforms), but that conformance
    // doesn't carry over to this distinct Rust type without saying so
    // explicitly (the same requirement `QuadraAppDelegate` — a bare
    // `NSObject` subclass — already states below).
    unsafe impl NSObjectProtocol for QuadraView {}

    // ── OS drag-out source ──────────────────────────────────────────
    //
    // The view is the `NSDraggingSource` of every session
    // `begin_drag_out_session` starts.
    unsafe impl NSDraggingSource for QuadraView {
        /// Copy outside this app, nothing inside it: a drag the OS took
        /// over has already ended this window's own gesture, so dropping
        /// it back here would land as a stray `FilesDropped` of the app's
        /// own files.
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_source_operation_mask(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            drag_out_operation(context)
        }

        /// The session took the press's `mouseUp:` (AppKit never delivers
        /// it to this view once a session starts), so the release is
        /// dispatched here instead, at the pointer's last position, to
        /// end the press for the app and the runtime alike.
        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn dragging_session_ended(
            &self,
            _session: &NSDraggingSession,
            _screen_point: NSPoint,
            _operation: NSDragOperation,
        ) {
            self.ivars().last_drag_event.borrow_mut().take();
            if let Some(window) = self.window() {
                let win_pt = window.mouseLocationOutsideOfEventStream();
                let view_pt = self.convertPoint_fromView(win_pt, None);
                self.dispatch(ns_mouse_up(0, view_pt.x, view_pt.y));
            }
        }
    }

    // ── Window close ─────────────────────────────────────────────────
    //
    // Before this, the red traffic-light button, Cmd-W, and the
    // AppKit-native "Close" menu item all closed the window directly —
    // no `UiEvent` in between — so an app's unsaved-changes guard,
    // written against `UiEvent::WindowClose`'s documented "required on
    // every windowed backend" contract (D-010), simply never ran on
    // macOS. `windowShouldClose:` fires before the window is torn down
    // and lets the delegate veto it by returning `false` — the same
    // "ask first" hook GTK's `connect_close_request` and Win's
    // `WM_CLOSE` already use (see `gtk::run`'s window-close wiring and
    // `win::run::wnd_proc`'s `WM_CLOSE` arm).
    //
    // `run_with` makes the view its own window delegate
    // (`window.setDelegate`), so this reuses the exact `handle` closure
    // (now `Rc`-shared, see `HandleFn`'s doc) every mouse/key/scroll
    // responder above dispatches through — a real `AppLogic::handle`
    // call, not a synthetic stand-in.
    //
    // When this is the app's last open window, returning `true` here
    // does not end the story: AppKit carries the close straight into
    // `applicationShouldTerminate:` next (see this file's module doc and
    // `QuadraAppDelegate::evaluate_should_terminate`'s doc for the
    // one-shot guard that stops that from re-dispatching `WindowClose`).
    //
    // `windowWillClose:` is the other half: it fires once the close is
    // settled and the window really is going away, which is precisely
    // the signal `MacRunner`'s `StepOutcome` needs. AppKit never posts
    // it for `orderOut:` or `miniaturize:`, so latching it — rather
    // than polling `isVisible` — keeps a hidden or minimized window
    // reporting `StepOutcome::Continue`. See `WindowCloseFlag`'s doc.
    unsafe impl NSWindowDelegate for QuadraView {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            self.evaluate_window_should_close()
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _note: &NSNotification) {
            self.ivars().window_closed.note_closed();
        }
    }
);

/// The drag operation a drag-out session offers in `context`: `Copy` to
/// another app (Finder copies the files), `None` back into this one.
fn drag_out_operation(context: NSDraggingContext) -> NSDragOperation {
    if context == NSDraggingContext::OutsideApplication {
        NSDragOperation::Copy
    } else {
        NSDragOperation::None
    }
}

/// Side of the square each dragged item's image occupies, in points.
const DRAG_ITEM_SIZE: f64 = 32.0;

/// Where the `index`th dragged item's image starts, in view coordinates:
/// centred on the pointer at `(x, y)`, each later item offset a few points
/// down-right so a multi-file drag reads as a stack.
fn drag_item_frame(x: f64, y: f64, index: usize) -> NSRect {
    let offset = 4.0 * index as f64;
    NSRect::new(
        NSPoint::new(
            x - DRAG_ITEM_SIZE / 2.0 + offset,
            y - DRAG_ITEM_SIZE / 2.0 + offset,
        ),
        NSSize::new(DRAG_ITEM_SIZE, DRAG_ITEM_SIZE),
    )
}

impl QuadraView {
    fn new(
        mtm: MainThreadMarker,
        backend: Rc<RefCell<MacBackend>>,
        paint: PaintFn,
        handle: HandleFn,
        tick: TickFn,
        exit_gate: Rc<ExitGate>,
        window_closed: Rc<WindowCloseFlag>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>();
        let this = this.set_ivars(QuadraViewIvars {
            last_viewport: Cell::new(Viewport::default()),
            backend,
            paint,
            handle,
            tick,
            resize_debouncer: RefCell::new(ResizeDebouncer::new()),
            resize_timer: RefCell::new(None),
            exit_gate,
            window_closed,
            wheel_momentum: RefCell::new(None),
            momentum_timer: RefCell::new(None),
            appearance_change_seen: Cell::new(false),
            cursor_tracking_area: RefCell::new(None),
            paint_deferred: Default::default(),
            mouse_moves: Default::default(),
            last_drag_event: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    /// Whether view-local `(x, y)` lies inside this view's bounds.
    fn bounds_contain(&self, x: f64, y: f64) -> bool {
        let b = self.bounds();
        x >= 0.0 && y >= 0.0 && x < b.size.width && y < b.size.height
    }

    /// Starts an `NSDraggingSession` from this view carrying `payload`'s
    /// files as file URLs (each shown with its Finder icon) and its text
    /// as a string item — what [`PlatformServices::begin_drag_out`]
    /// reaches through the starter [`run_with`] installs. Driven by the
    /// press's latest `mouseDragged:` event, falling back to
    /// `NSApp.currentEvent`; with neither there is no drag to hand over
    /// and this is a `PlatformFailure`.
    ///
    /// [`PlatformServices::begin_drag_out`]: crate::PlatformServices::begin_drag_out
    fn begin_drag_out_session(&self, payload: &crate::DragOutPayload) -> crate::ServiceResult<()> {
        let mtm = self.mtm();
        let event = self
            .ivars()
            .last_drag_event
            .borrow()
            .clone()
            .or_else(|| NSApplication::sharedApplication(mtm).currentEvent());
        let Some(event) = event else {
            return Err(crate::BackendError::PlatformFailure {
                context: "begin_drag_out: no mouse event to drag from".into(),
            });
        };
        let (x, y, _flags) = self.locate(&event);
        let workspace = NSWorkspace::sharedWorkspace();
        let mut items: Vec<Retained<NSDraggingItem>> = Vec::new();
        for (i, path) in payload.files().iter().enumerate() {
            let ns_path = NSString::from_str(&path.to_string_lossy());
            let url = NSURL::fileURLWithPath(&ns_path);
            let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*url);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let icon = workspace.iconForFile(&ns_path);
            let frame = drag_item_frame(x, y, i);
            // SAFETY: `contents` must be an `NSImage` (or `CGImageRef`);
            // `iconForFile:` always returns one.
            unsafe { item.setDraggingFrame_contents(frame, Some(&icon)) };
            items.push(item);
        }
        if let Some(text) = payload.text() {
            let string = NSString::from_str(text);
            let writer: &ProtocolObject<dyn NSPasteboardWriting> =
                ProtocolObject::from_ref(&*string);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            item.setDraggingFrame(drag_item_frame(x, y, items.len()));
            items.push(item);
        }
        let items = NSArray::from_retained_slice(&items);
        let source: &ProtocolObject<dyn NSDraggingSource> = ProtocolObject::from_ref(self);
        let _session = self.beginDraggingSessionWithItems_event_source(&items, &event, source);
        Ok(())
    }

    /// Convert `NSEvent.locationInWindow` into view-local coordinates
    /// and return `(x, y, modifier_flags)`. Top-left origin matches
    /// the rest of quadraui because `isFlipped` is true.
    fn locate(&self, event: &NSEvent) -> (f64, f64, usize) {
        // SAFETY: NSResponder callbacks run on the main thread inside
        // an active event scope.
        let win_pt = event.locationInWindow();
        let view_pt = self.convertPoint_fromView(win_pt, None);
        let flags = event.modifierFlags().0;
        (view_pt.x, view_pt.y, flags)
    }

    /// The accept/reject answer both `draggingEntered:` and
    /// `draggingUpdated:` give AppKit: `Copy` for a drag
    /// carrying at least one file URL, `None` for anything else — a
    /// text or colour drag gets no drop cursor and never reaches
    /// `performDragOperation:`.
    ///
    /// Lives here, outside `define_class!`, so both selector arms can
    /// share it — see `draggingEntered:`'s doc for why one macro-defined
    /// method can't simply call another.
    fn drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        if self.dropped_paths_guarded(sender).is_empty() {
            NSDragOperation::None
        } else {
            NSDragOperation::Copy
        }
    }

    /// Panic-guarded wrapper around [`Self::dropped_paths`].
    ///
    /// `draggingEntered:`/`draggingUpdated:` (via [`Self::drag_operation`])
    /// and `performDragOperation:` are, like `drawRect:` and the responder
    /// methods `dispatch` guards, C-ABI entry points objc2's
    /// `define_class!` trampoline invokes directly off AppKit's
    /// drag-tracking loop — a boundary that cannot unwind. `dropped_paths`
    /// is written defensively today (all `?`-chained `Option`s, no
    /// `unwrap`/indexing), but that can silently stop being true after an
    /// innocuous future edit, so it gets the same `catch_unwind` treatment
    /// as `draw_rect`'s `paint` call and `dispatch`'s `handle` call rather
    /// than relying on that property holding forever.
    ///
    /// On a caught panic, report it once (deduped by call site, so a
    /// hovering drag re-entering `draggingUpdated:` every frame doesn't
    /// spam the log) and answer as if the drag carried no files — the
    /// same "reject this drag" outcome `dropped_paths` itself returns for
    /// a drag with no file-URL pasteboard item.
    fn dropped_paths_guarded(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.dropped_paths(sender)))
        {
            Ok(paths) => paths,
            Err(payload) => {
                crate::desktop::report_caught_panic_once(
                    "macos::run::QuadraView::dropped_paths",
                    payload.as_ref(),
                );
                Vec::new()
            }
        }
    }

    /// Decode a drag's file-URL pasteboard items into filesystem paths.
    /// Empty (not an error) for a drag that carries no
    /// `NSPasteboardTypeFileURL` item — e.g. a text or color drag —
    /// which `draggingEntered:`/`performDragOperation:` both treat as
    /// "reject this drag." Never call this directly from a
    /// `define_class!` selector arm — go through
    /// [`Self::dropped_paths_guarded`] (or [`Self::drag_operation`],
    /// which already does) so a panic here can't escape the C ABI
    /// boundary.
    fn dropped_paths(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
        let pasteboard = sender.draggingPasteboard();
        let Some(items) = pasteboard.pasteboardItems() else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| {
                // SAFETY: `NSPasteboardTypeFileURL` is a valid extern
                // global AppKit initialises before any drag can reach
                // this callback.
                let file_url_type = unsafe { NSPasteboardTypeFileURL };
                let url_string = item.stringForType(file_url_type)?;
                let url = NSURL::URLWithString(&url_string)?;
                let path = url.path()?;
                Some(PathBuf::from(path.to_string()))
            })
            .collect()
    }

    /// Defers a pointer move to the next paint ([`crate::desktop::MouseMoveCoalescer`]).
    fn note_move(&self, event: &NSEvent, held: Option<MouseButton>) {
        let (x, y, _flags) = self.locate(event);
        self.ivars().mouse_moves.note(x, y, held);
        self.setNeedsDisplay(true);
    }

    /// Dispatches the deferred pointer move, if any, before a paint or event.
    fn flush_moves(&self) {
        if let Some(ev) = self.ivars().mouse_moves.take_pending() {
            self.dispatch(ev);
        }
    }

    /// Route a translated [`UiEvent`] through `AppLogic::handle` and
    /// act on the returned [`Reaction`].
    ///
    /// # Panic safety
    ///
    /// Every responder override in the `define_class!` block above that
    /// ends up feeding `AppLogic::handle` (`mouseDown:`, `keyDown:`,
    /// `scrollWheel:`, the resize/DPI notification handlers, and
    /// `performDragOperation:`'s `FilesDropped` dispatch) funnels through
    /// this one method, itself called directly from objc2's dispatch
    /// trampoline — a C ABI boundary that cannot unwind. A single
    /// `catch_unwind` here guards every one of those call sites at once,
    /// including every branch inside `handle` → `dispatch_event`'s own
    /// internal `app.handle` calls, rather than needing a guard
    /// duplicated into each of `dispatch_event`'s several match arms. On
    /// a caught panic this falls back to `Reaction::Continue` — no
    /// redraw, no exit — the same safe default `win::run::dispatch_event`
    /// uses for the identical case.
    ///
    /// `draggingEntered:`/`draggingUpdated:` are the exception: they
    /// answer AppKit synchronously with an `NSDragOperation` and never
    /// call `handle` at all, so they can't route through here. They (and
    /// `performDragOperation:`'s own `dropped_paths` call, before it
    /// reaches the `dispatch` this method serves) are guarded separately
    /// by [`Self::dropped_paths_guarded`] — see its doc.
    fn dispatch(&self, ev: UiEvent) {
        if !matches!(ev, UiEvent::MouseMoved { .. }) {
            self.flush_moves();
        }
        let reaction = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.ivars().handle)(ev)
        })) {
            Ok(reaction) => reaction,
            Err(payload) => {
                crate::desktop::report_caught_panic_once(
                    "macos::run::QuadraView::dispatch (app.handle)",
                    payload.as_ref(),
                );
                Reaction::Continue
            }
        };
        self.apply_reaction(reaction);
    }

    /// Tear down any in-flight discrete-wheel momentum glide: drop the
    /// [`WheelMomentum`] state and invalidate the repeating timer driving
    /// it. Called both when a trackpad gesture starts (precise deltas
    /// never need a synthetic glide — see `objc_scroll_wheel`'s doc) and
    /// once `wheel_momentum_tick`'s [`Transition`] finishes.
    fn cancel_wheel_momentum(&self) {
        self.ivars().wheel_momentum.borrow_mut().take();
        if let Some(timer) = self.ivars().momentum_timer.borrow_mut().take() {
            timer.invalidate();
        }
    }

    /// Start (or extend) a discrete-wheel momentum glide for one
    /// `scrollWheel:` notch at view-local `(x, y)`.
    ///
    /// If a glide is already in flight, its undelivered remainder is
    /// folded into this new notch via [`fold_wheel_momentum_remaining`]
    /// rather than discarded or queued — so a quick run of repeated
    /// notches reads as one continuously-extending glide, not a stutter.
    /// The [`Transition`] always restarts from `0.0` on a fresh notch
    /// (whether folded or not), since the folded *amount* already
    /// accounts for what's left to deliver. The repeating `NSTimer`
    /// itself is armed once and left running across folded notches —
    /// only a from-scratch glide (no timer yet armed) needs a new one.
    fn start_or_extend_wheel_momentum(&self, dx: f32, dy: f32, x: f32, y: f32) {
        let now = Instant::now();
        let (total_dx, total_dy) = {
            let momentum = self.ivars().wheel_momentum.borrow();
            match momentum.as_ref() {
                Some(state) => (
                    fold_wheel_momentum_remaining(state.total_dx, state.delivered_dx, dx),
                    fold_wheel_momentum_remaining(state.total_dy, state.delivered_dy, dy),
                ),
                None => (dx, dy),
            }
        };
        self.ivars()
            .wheel_momentum
            .borrow_mut()
            .replace(WheelMomentum {
                transition: Transition::starting_at(now, WHEEL_MOMENTUM_DURATION),
                total_dx,
                total_dy,
                delivered_dx: 0.0,
                delivered_dy: 0.0,
                x,
                y,
            });
        if self.ivars().momentum_timer.borrow().is_some() {
            return;
        }
        // SAFETY: `self` is a valid, live `QuadraView` for at least as
        // long as this method call — same no-op upcast
        // `view_frame_did_change` uses to arm its own timer.
        let self_obj: &AnyObject = unsafe { &*(self as *const Self as *const AnyObject) };
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                WHEEL_MOMENTUM_TICK.as_secs_f64(),
                self_obj,
                sel!(wheelMomentumTick:),
                None,
                true,
            )
        };
        self.ivars().momentum_timer.borrow_mut().replace(timer);
    }

    /// Backing logic for `windowShouldClose:` — the
    /// `NSWindowDelegate` override above. Deliberately separate from
    /// [`Self::dispatch`]: that method always runs [`Self::apply_reaction`]
    /// and returns nothing, but `windowShouldClose:` must hand AppKit a
    /// `bool` instead, and must *not* run `apply_reaction`'s
    /// `Reaction::Exit` branch — that calls `request_exit` →
    /// `[NSApp terminate:]`, which is redundant here (returning `true`
    /// already lets AppKit's own close sequence proceed) and would risk
    /// re-entering this same delegate callback via `terminate:`'s own
    /// window-closing machinery.
    ///
    /// Only `Reaction::Exit` answers `true` (let the close proceed) —
    /// every other reaction, including the `Reaction::Continue` an app
    /// with no `WindowClose` opinion returns, vetoes it. Matches the veto
    /// rule `gtk::run`'s `connect_close_request` documents: an app must
    /// explicitly return `Reaction::Exit` from its `WindowClose` handler
    /// to let the window close at all.
    ///
    /// # Panic safety
    ///
    /// Same C-ABI-boundary guard as [`Self::dispatch`], with one
    /// difference in the fallback: a caught panic here vetoes the close
    /// (`false`) rather than defaulting to `Reaction::Continue`'s usual
    /// "apply nothing" behaviour, because `Reaction::Continue` already
    /// means "veto" for this method — closing the window anyway after
    /// `handle` panicked would silently skip the very unsaved-changes
    /// guard this method exists to make reliable.
    ///
    /// # One-shot guard against a second dispatch
    ///
    /// When this returns `true` and this is the app's last open window,
    /// AppKit doesn't stop here — `applicationShouldTerminateAfterLastWindowClosed:`
    /// (unconditionally `true`, see [`QuadraAppDelegate::should_terminate_after_last_window`])
    /// carries the close straight into its ordinary termination sequence,
    /// which calls `applicationShouldTerminate:` on the very same app
    /// delegate before the process actually exits. Left alone, that would
    /// dispatch `UiEvent::WindowClose` to `app.handle` a *second* time for
    /// what the user experienced as one action — showing a synchronous
    /// unsaved-changes dialog twice, or worse, answering
    /// `NSApplicationTerminateReply::TerminateCancel` after the window has
    /// already visually closed if the handler's second answer differs
    /// from its first. Calling [`ExitGate::note_exit_granted`] here, the
    /// moment this method itself resolves the close to `Reaction::Exit`,
    /// lets [`QuadraAppDelegate::evaluate_should_terminate`] recognise
    /// that this exact close was already fully decided moments earlier in
    /// the same call chain and skip re-dispatching entirely. A veto
    /// (`false`) never marks the gate: the window stays open, so no
    /// last-window termination sequence follows, and a *later*,
    /// independent Cmd-Q must still get its own fresh dispatch.
    fn evaluate_window_should_close(&self) -> bool {
        let reaction = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.ivars().handle)(UiEvent::WindowClose)
        })) {
            Ok(reaction) => reaction,
            Err(payload) => {
                crate::desktop::report_caught_panic_once(
                    "macos::run::QuadraView::evaluate_window_should_close (app.handle)",
                    payload.as_ref(),
                );
                return false;
            }
        };
        // Non-`Exit` reactions still need their usual effect (a `Redraw`
        // shouldn't be silently dropped just because it arrived via
        // `WindowClose`) — `apply_reaction` on `Reaction::Continue` is a
        // documented no-op (`runtime::apply_outcome`), so this is safe to
        // call unconditionally for every reaction except `Exit`, which
        // must NOT go through `apply_reaction`'s `request_exit` path (see
        // this method's doc for the re-entrancy hazard that would cause).
        if window_should_close_for_reaction(reaction) {
            // See "One-shot guard" above: mark this close resolved before
            // AppKit's last-window-close path can reach
            // `applicationShouldTerminate:` and ask again.
            self.ivars().exit_gate.note_exit_granted();
            true
        } else {
            self.apply_reaction(reaction);
            false
        }
    }

    /// Fire `AppLogic::tick` and act on the returned [`Reaction`].
    /// The [`MacBackend::set_tick_callback`] target a
    /// [`MacBackend::request_frame_in`] timer invokes once its delay
    /// elapses, *and* the target of `run_with`'s own repeating
    /// `idlePollTick:` timer — see that timer's comment for why a
    /// wake-only path isn't enough on its own. Mirrors
    /// [`Self::dispatch`]'s "translate, then apply" shape for a tick.
    ///
    /// Guarded the same way as [`Self::dispatch`] — this is also
    /// invoked directly from an objc2/AppKit callback (the `NSTimer`
    /// target set up in [`run`]), the same non-unwindable boundary.
    fn dispatch_tick(&self) {
        let reaction = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.ivars().tick)()
        })) {
            Ok(reaction) => reaction,
            Err(payload) => {
                crate::desktop::report_caught_panic_once(
                    "macos::run::QuadraView::dispatch_tick (app.tick)",
                    payload.as_ref(),
                );
                Reaction::Continue
            }
        };
        self.apply_reaction(reaction);
    }

    /// Drain events queued outside the responder chain through
    /// [`Self::dispatch`] — what applies File > Quit's `Exit`.
    /// `try_borrow_mut`, guarded like `objc_cursor_update`: a nested
    /// popup run loop can re-fire this while `backend` is borrowed.
    fn dispatch_queued_events(&self) {
        let Ok(mut backend) = self.ivars().backend.try_borrow_mut() else {
            return;
        };
        let queued = backend.poll_events();
        drop(backend);
        for ev in queued {
            self.dispatch(ev);
        }
    }

    /// Apply a [`Reaction`] — delegates to the shared
    /// [`runtime::apply_outcome`] via this view's
    /// [`ReactionSink`] impl below.
    fn apply_reaction(&self, reaction: Reaction) {
        runtime::apply_outcome(reaction, self);
        if self
            .ivars()
            .paint_deferred
            .take_if_free(&self.ivars().backend)
        {
            self.setNeedsDisplay(true);
        }
    }
}

impl ReactionSink for QuadraView {
    fn request_redraw(&self) {
        // SAFETY: `setNeedsDisplay:` on the main thread is the documented
        // way to schedule a repaint.
        self.setNeedsDisplay(true)
    }

    /// The app asked to exit — every `Reaction::Exit` returned from any
    /// event or tick funnels here through [`runtime::apply_outcome`].
    ///
    /// # Why the gate is marked before `terminate:` (issue #951 review fix)
    ///
    /// `[NSApp terminate:]` is documented to always ask the delegate
    /// `applicationShouldTerminate:` first, and since #951 quadraui
    /// *implements* that hook — so without this line, the overwhelmingly
    /// common `Key::Char('q') => Reaction::Exit` idiom used by nearly
    /// every `examples/common/*.rs` would take this path:
    ///
    /// ```text
    /// handle(KeyPressed('q')) -> Exit -> request_exit -> terminate:
    ///   -> applicationShouldTerminate: -> handle(WindowClose)   // never happened!
    ///   -> Continue (no WindowClose arm) -> TerminateCancel     // app refuses to quit
    /// ```
    ///
    /// i.e. the app would silently fail to quit on `q`, and an app that
    /// *does* handle `WindowClose` would run that handler a second,
    /// spurious time (duplicate confirmation dialog, double state
    /// mutation) for an event the user never triggered.
    ///
    /// [`ExitGate::note_exit_granted`] records that the app has *already*
    /// granted this exit, so [`QuadraAppDelegate::evaluate_should_terminate`]
    /// answers `TerminateNow` without asking again. GTK and Win dodge the
    /// same hazard structurally (`window.destroy()` / `DestroyWindow`,
    /// neither of which re-enters their close-veto hook); AppKit has no
    /// equivalent "terminate without consulting the delegate" call, so
    /// macOS records the grant instead. Marking it *before* the call
    /// matters: `terminate:` runs the delegate callback synchronously.
    fn request_exit(&self) {
        self.ivars().exit_gate.note_exit_granted();
        let mtm = MainThreadMarker::from(self);
        let app = NSApplication::sharedApplication(mtm);
        // SAFETY: `terminate:` on NSApp on the main thread is the
        // documented exit path.
        app.terminate(None);
    }

    fn request_frame_in(&self, delay: std::time::Duration) {
        match self.ivars().backend.try_borrow() {
            Ok(backend) => backend.request_frame_in(delay),
            Err(_) => self.ivars().paint_deferred.defer(),
        }
    }
}

/// `QuadraAppDelegate`'s ivars — the shared `handle` closure,
/// so `applicationShouldTerminate:` can run the exact same
/// `UiEvent::WindowClose` veto decision `QuadraView::windowShouldClose:`
/// runs. See [`HandleFn`]'s doc for why this is an `Rc`, not a `Box`.
pub(crate) struct QuadraAppDelegateIvars {
    handle: HandleFn,
    /// The other half of [`QuadraViewIvars::exit_gate`] — the same `Rc`,
    /// shared so this delegate can tell whether the app already granted
    /// this exit moments earlier in the same call chain (either from the
    /// window's own `windowShouldClose:` or from a `Reaction::Exit` that
    /// reached `ReactionSink::request_exit`). See [`ExitGate`]'s doc.
    exit_gate: Rc<ExitGate>,
}

define_class!(
    /// `NSApplicationDelegate` — terminates the process when the last
    /// window closes (red traffic-light → exit), and asks
    /// the app before honouring Cmd-Q / the auto-prepended app-menu Quit
    /// item / a Dock "Quit".
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "QuadraUiAppDelegate"]
    #[ivars = QuadraAppDelegateIvars]
    pub(crate) struct QuadraAppDelegate;

    unsafe impl NSObjectProtocol for QuadraAppDelegate {}

    unsafe impl NSApplicationDelegate for QuadraAppDelegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window(&self, _sender: &NSApplication) -> bool {
            true
        }

        // ── Stale-session activation hint ────────────────────────────
        //
        // Schedules the one-shot delayed check below. Can't sample
        // `NSApp.isActive()`/`keyWindow()` right here: this method fires
        // partway through AppKit's own launch sequence (per Apple's doc,
        // "at `-[NSApplication finishLaunching]`"), before the window this
        // same `bootstrap` call opens has had a chance to become key —
        // every launch, healthy or not, reads as "not yet active" at this
        // exact point. See `schedule_session_hint_check`'s doc for the
        // delay this schedules and `sessionHintCheck:` for what it reads.
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _notification: &NSNotification) {
            self.schedule_session_hint_check();
        }

        // ── Cmd-Q / menu Quit, and the last-window-closed follow-up ──
        //
        // `[NSApp terminate:]` — which Cmd-Q and the auto-prepended app
        // menu's Quit item both send directly — asks the delegate this
        // one question and, absent an override, defaults to
        // `NSTerminateNow`: it does NOT walk open windows and ask each
        // one `windowShouldClose:` the way an ordinary window-manager
        // close does. Left unhandled, an app's unsaved-changes guard
        // (written against `UiEvent::WindowClose`) would run for the
        // traffic-light button but not for Cmd-Q — a gap this method
        // closes by dispatching the same event here and vetoing on
        // anything but `Reaction::Exit`.
        //
        // This method is also reached two other ways, both *after* the
        // app has already granted an exit: (1) closing the app's last
        // window via the traffic light returns `true` from
        // `windowShouldClose:`, and because
        // `should_terminate_after_last_window` above is unconditionally
        // `true`, AppKit carries that straight into its normal
        // termination sequence, landing right back here; (2) any
        // `Reaction::Exit` from any event reaches
        // `ReactionSink::request_exit` → `[NSApp terminate:]`, which by
        // contract always asks this method first. See `ExitGate`'s doc
        // for the guard that stops either from asking the app twice.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            self.evaluate_should_terminate()
        }

        // ── Deep links / file associations ─────────────────────────
        //
        // Fires for any URL this app is asked to open — a registered
        // `CFBundleURLTypes` scheme (`myapp://...`, an OAuth-callback
        // redirect) or a `CFBundleDocumentTypes` document with no
        // associated `NSDocument` subclass — both at launch (Launch
        // Services starts the process *with* the URL already queued)
        // and at runtime (the app is already running and gets
        // reactivated with a new one; macOS's own single-instance
        // activation for a bundled `.app` is what delivers that
        // reactivation, not any mechanism quadraui installs itself).
        // Per Apple's own doc on this method,
        // implementing it means `application:openFiles:` below is
        // never actually called — kept anyway as a defensive fallback.
        //
        // **Known gap**: this only fires once AppKit has finished
        // enough of its own launch sequence to deliver the delegate
        // callback. A URL that arrives *before* that point (a cold
        // launch racing Launch Services) needs a raw
        // `NSAppleEventManager`/`kAEGetURL` handler registered even
        // earlier — that requires the `objc2-core-services` crate,
        // which was not available at the time of this implementation.
        #[unsafe(method(application:openURLs:))]
        fn application_open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
            self.dispatch_open_requested(ns_urls_to_open_requested(urls));
        }

        /// See `application_open_urls`'s doc — per Apple's documented
        /// contract this is never actually invoked while that method is
        /// implemented, but it is wired the same way as a defensive fallback.
        #[unsafe(method(application:openFiles:))]
        fn application_open_files(&self, _sender: &NSApplication, filenames: &NSArray<NSString>) {
            self.dispatch_open_requested(ns_filenames_to_open_requested(filenames));
        }
    }

    impl QuadraAppDelegate {
        /// Fires once, [`SESSION_HINT_DELAY`] after
        /// `applicationDidFinishLaunching:` scheduled it — see
        /// [`QuadraAppDelegate::schedule_session_hint_check`]'s doc for
        /// why a plain delayed check, not a polling loop, is enough.
        #[unsafe(method(sessionHintCheck:))]
        fn session_hint_check(&self, _timer: &NSTimer) {
            self.run_session_hint_check();
        }
    }
);

impl QuadraAppDelegate {
    fn new(mtm: MainThreadMarker, handle: HandleFn, exit_gate: Rc<ExitGate>) -> Retained<Self> {
        let this = mtm.alloc::<Self>();
        let this = this.set_ivars(QuadraAppDelegateIvars { handle, exit_gate });
        unsafe { msg_send![super(this), init] }
    }

    /// Backing logic for `applicationShouldTerminate:` — see that
    /// method's doc for why Cmd-Q needs its own hook at all rather than
    /// relying on `QuadraView::windowShouldClose:`, and for the second
    /// path (last-window-closed) that also reaches this method.
    ///
    /// # One-shot guard against a second dispatch
    ///
    /// Delegates the whole decision to [`ExitGate::terminate_reply`],
    /// which consults [`QuadraAppDelegateIvars::exit_gate`] before
    /// running the `app.handle` closure passed in below. If the app
    /// already granted this exit — either
    /// [`QuadraView::evaluate_window_should_close`] resolved a close to
    /// `Reaction::Exit` (traffic light → last window closed → here), or a
    /// `Reaction::Exit` from *any* event reached
    /// [`ReactionSink::request_exit`] → `[NSApp terminate:]` (the `q`/
    /// Escape idiom) — the closure is never called and the reply is
    /// `TerminateNow`. A standalone Cmd-Q/menu-Quit request is preceded
    /// by neither (see `should_terminate`'s doc), so the gate is still
    /// unmarked for that gesture and it dispatches fresh exactly as
    /// before.
    ///
    /// # Panic safety
    ///
    /// Same C-ABI-boundary guard as [`QuadraView::dispatch`]: this is
    /// invoked directly from objc2's dispatch trampoline off AppKit's
    /// termination machinery, which cannot unwind. A caught panic
    /// answers `TerminateCancel` — same "veto, don't lose work" fallback
    /// [`QuadraView::evaluate_window_should_close`] uses for the
    /// identical case.
    ///
    /// # Known asymmetry: non-`Exit` side effects
    ///
    /// For a *fresh* dispatch (the guard above didn't short-circuit — a
    /// standalone Cmd-Q/menu-Quit, unrelated to any window close), this
    /// method only ever returns [`terminate_reply_for_reaction`]'s verdict
    /// and never calls [`QuadraView::apply_reaction`]: unlike
    /// `evaluate_window_should_close`, this delegate has no view reference
    /// to call it on. So a `Reaction::Redraw`/`RedrawAfter` returned from a
    /// `WindowClose` handler is honoured (`setNeedsDisplay`/timer
    /// scheduling) when the veto came from the traffic light, but not when
    /// it came from Cmd-Q. This is unrelated to the double-dispatch guard
    /// above (the guarded path never calls `app.handle` a second time at
    /// all, so it has no side effects to apply either way) — it's a
    /// pre-existing, independent gap for the *first* dispatch of a
    /// standalone Cmd-Q, considered low-risk (most `WindowClose` handlers
    /// only care about `Exit` vs. not) and left as a documented follow-up
    /// rather than plumbing a `QuadraView` reference into the delegate for
    /// this one case.
    fn evaluate_should_terminate(&self) -> NSApplicationTerminateReply {
        self.ivars().exit_gate.terminate_reply(|| {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (self.ivars().handle)(UiEvent::WindowClose)
            })) {
                Ok(reaction) => reaction,
                Err(payload) => {
                    crate::desktop::report_caught_panic_once(
                        "macos::run::QuadraAppDelegate::evaluate_should_terminate (app.handle)",
                        payload.as_ref(),
                    );
                    // `Reaction::Continue` maps to `TerminateCancel` —
                    // the same "veto, don't lose work" fallback
                    // `evaluate_window_should_close` uses (see the
                    // "Panic safety" section above).
                    Reaction::Continue
                }
            }
        })
    }

    /// Dispatch a [`UiEvent::OpenRequested`] through the
    /// shared `handle` closure — the delegate-side counterpart of
    /// [`QuadraView::dispatch`], for the two entry points
    /// (`application:openURLs:`/`application:openFiles:`) that reach
    /// this delegate directly instead of through the view.
    ///
    /// # Panic safety
    ///
    /// Entered directly from AppKit's delegate dispatch trampoline — a
    /// C ABI boundary that cannot unwind — same posture as
    /// [`Self::evaluate_should_terminate`]. Unlike that method, both
    /// Objective-C selectors this backs return `void`: there is no
    /// veto/reply value to degrade to, so a caught panic is reported
    /// and otherwise silently swallowed rather than answered with
    /// anything.
    fn dispatch_open_requested(&self, event: UiEvent) {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.ivars().handle)(event)
        })) {
            crate::desktop::report_caught_panic_once(
                "macos::run::QuadraAppDelegate::dispatch_open_requested (app.handle)",
                payload.as_ref(),
            );
        }
    }

    /// Arms the one-shot [`SESSION_HINT_DELAY`] timer that lands on
    /// [`QuadraAppDelegate::session_hint_check`] — called from
    /// `applicationDidFinishLaunching:` (see that method's doc for why
    /// the check can't just run inline there). A fixed delay rather than
    /// polling: this is a diagnostic for a condition that, once true, is
    /// true for the rest of the process's life (AppKit does not revoke
    /// activation moments after granting it), so one sample well after
    /// launch has settled is enough — no case has been observed where
    /// activation arrives late and this would need to retry.
    ///
    /// No-op when [`crate::macos_session_hint::session_hint_disabled`]
    /// — set by a headless build/test lane so it stays quiet about a
    /// condition that's expected there, not a regression.
    fn schedule_session_hint_check(&self) {
        if crate::macos_session_hint::session_hint_disabled() {
            return;
        }
        // SAFETY: `self` is a valid, live `QuadraAppDelegate` (an
        // `NSObject` subclass) for at least as long as this method
        // call — the same no-op upcast `QuadraView`'s own timer-arming
        // call sites use (e.g. `view_frame_did_change`'s `self_obj`).
        let self_obj: &AnyObject = unsafe { &*(self as *const Self as *const AnyObject) };
        // The returned `Retained<NSTimer>` is intentionally dropped:
        // once scheduled on the run loop (the non-`with_invocation`
        // `scheduled...` constructor registers it there directly), the
        // run loop itself retains a non-repeating timer until it fires
        // — nothing here needs to invalidate it early the way a
        // superseded resize/momentum timer does.
        let _timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                SESSION_HINT_DELAY.as_secs_f64(),
                self_obj,
                sel!(sessionHintCheck:),
                None,
                false,
            )
        };
    }

    /// Samples `NSApp.isActive()`/`keyWindow()`, consults
    /// [`crate::macos_session_hint::activation_hint`], and `eprintln!`s
    /// the result — the backing logic for `sessionHintCheck:`.
    ///
    /// `print_stderr` is denied crate-wide (see `lib.rs`'s module doc) so
    /// a stray print from library code never corrupts a host's live TUI
    /// screen — but here `eprintln!` reaches the terminal that launched
    /// this binary, straight to the person sitting at it: the exact
    /// "human running a tool directly" case that deny's doc carves out.
    #[allow(clippy::print_stderr)]
    fn run_session_hint_check(&self) {
        let mtm = MainThreadMarker::from(self);
        let ns_app = NSApplication::sharedApplication(mtm);
        let is_active = ns_app.isActive();
        let has_key_window = ns_app.keyWindow().is_some();
        let tmux = std::env::var("TMUX").ok();
        if let Some(hint) =
            crate::macos_session_hint::activation_hint(is_active, has_key_window, tmux.as_deref())
        {
            eprintln!("{hint}");
        }
    }
}

/// Delay between `applicationDidFinishLaunching:` and
/// [`QuadraAppDelegate::run_session_hint_check`]'s sample — long enough
/// that a normal launch's activation has settled (the stale-tmux failure
/// this diagnoses is a hard failure, not a slow one: activation never
/// arrives, it doesn't just arrive late), short enough that a person
/// staring at a window that isn't responding sees the hint promptly.
const SESSION_HINT_DELAY: Duration = Duration::from_millis(1500);

/// Translate `application:openURLs:`'s `NSArray<NSURL>` into
/// [`UiEvent::OpenRequested`]. `NSURL::isFileURL` splits
/// each entry the same way `gtk::run`'s `connect_open` splits
/// `gio::File::path()` vs `File::uri()`: a local file URL becomes a
/// `files` entry (`NSURL::path`); anything else (a custom app scheme, an
/// `https://` URL) becomes a `urls` entry (`NSURL::absoluteString`). A
/// URL that reports `isFileURL() == true` but has no decodable `path()`
/// (shouldn't happen in practice) is dropped rather than guessed at.
fn ns_urls_to_open_requested(urls: &NSArray<NSURL>) -> UiEvent {
    let mut open_urls = Vec::new();
    let mut files = Vec::new();
    for url in urls.iter() {
        if url.isFileURL() {
            if let Some(path) = url.path() {
                files.push(PathBuf::from(path.to_string()));
            }
        } else if let Some(absolute) = url.absoluteString() {
            open_urls.push(absolute.to_string());
        }
    }
    UiEvent::OpenRequested {
        urls: open_urls,
        files,
    }
}

/// Translate `application:openFiles:`'s `NSArray<NSString>` (plain
/// filesystem paths, not URLs — see that method's doc) into
/// [`UiEvent::OpenRequested`] with an empty `urls` list. See
/// `application_open_urls`'s doc for why this path is only ever a
/// defensive fallback in practice.
fn ns_filenames_to_open_requested(filenames: &NSArray<NSString>) -> UiEvent {
    UiEvent::OpenRequested {
        urls: Vec::new(),
        files: filenames
            .iter()
            .map(|name| PathBuf::from(name.to_string()))
            .collect(),
    }
}

// ── Single-instance `argv` forwarding (`RunConfig::single_instance`) ───────
//
// AppKit has no `WM_COPYDATA`-style cross-process message a second launch
// can rely on, so this mirrors `win::run`'s mutex-and-postback shape with
// what macOS actually offers: a Unix-domain socket, bound exclusively by
// whichever process gets there first, at a path keyed off `RunConfig::title`
// (see `single_instance_identity`). The bind itself *is* the dedup lock —
// the kernel refuses a second `bind` on a path already bound — so there is
// no separate lock object the way Win's named mutex is one thing and its
// window-class lookup is another.

/// A deterministic identity derived from `RunConfig::title`, used to name
/// the single-instance socket ([`single_instance_socket_path`]) — mirrors
/// `win::run::instance_identity` exactly, including the reasoning for
/// hashing rather than embedding `title` verbatim (a raw title could
/// contain `/`, which a filesystem path treats as a hierarchy separator,
/// or exceed `sockaddr_un`'s ~104-byte path limit).
///
/// `DefaultHasher`'s `SipHash` keys have been fixed (not
/// process-randomized) since Rust 1.36, so this is deterministic across
/// the two separate process launches that need to agree on it.
fn single_instance_identity(title: &str) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    title.hash(&mut hasher);
    hasher.finish()
}

/// Filesystem path for `title`'s single-instance socket — see
/// [`single_instance_identity`]. Rooted under [`std::env::temp_dir`] (not
/// a per-user "app support" directory): every launch of the same binary
/// agrees on `$TMPDIR` without either process needing to know the other's
/// bundle/install location, matching the ephemeral, no-cleanup-required
/// lifetime a `bind`-as-lock already gives this path.
fn single_instance_socket_path(title: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "quadraui-single-instance-{:016x}.sock",
        single_instance_identity(title)
    ))
}

/// Outcome of [`claim_single_instance`]: who gets to open a window.
enum SingleInstanceClaim {
    /// This process is the primary instance for `title` and should
    /// proceed to open a window. Carries the bound listener to install
    /// via [`spawn_single_instance_listener`] — `None` only when the
    /// bind itself failed for a reason *other* than "another instance
    /// already owns this path" (e.g. `$TMPDIR` unwritable). That case
    /// fails open, same posture as `win::run::is_primary_instance`'s
    /// doc: behave like `single_instance: false` for this one launch
    /// rather than refuse to start.
    Primary(Option<UnixListener>),
    /// Another live instance already owns `title`'s socket; this
    /// process's own `argv` was forwarded to it (best-effort — see
    /// [`forward_argv_to_existing_instance`]). The caller must return
    /// without opening a window of its own.
    Forwarded,
}

/// Single-instance gate for [`RunConfig::single_instance`]. Tries to
/// `bind` the socket at [`single_instance_socket_path`]; a successful
/// bind *is* the claim (the kernel's exclusivity on that path is the
/// lock), so unlike `win::run::is_primary_instance` this needs no
/// separate "who created it" check.
///
/// A bind failure is `AddrInUse` in exactly two cases: a live instance
/// already has it bound, or a previous instance left the socket file
/// behind without unbinding it (crash, `SIGKILL` — Unix domain sockets
/// are not cleaned up by the kernel when their owning process dies,
/// unlike Win32's named-mutex equivalent). [`forward_argv_to_existing_instance`]
/// tells the two apart: a successful connect means a live instance is
/// listening (forward and report `Forwarded`); a refused connect means
/// the file is stale, so it's removed and the bind retried once.
fn claim_single_instance(title: &str) -> SingleInstanceClaim {
    let path = single_instance_socket_path(title);
    match UnixListener::bind(&path) {
        Ok(listener) => SingleInstanceClaim::Primary(Some(listener)),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if forward_argv_to_existing_instance(&path) {
                SingleInstanceClaim::Forwarded
            } else {
                // Stale socket file — nothing answered. Safe to remove:
                // a `bind` on an existing path only succeeds once the
                // path is gone, same as any other `AF_UNIX` server's
                // startup cleanup of its own prior run.
                let _ = std::fs::remove_file(&path);
                SingleInstanceClaim::Primary(UnixListener::bind(&path).ok())
            }
        }
        Err(_) => SingleInstanceClaim::Primary(None),
    }
}

/// Forwards this process's own `argv` to the instance already listening
/// on `path`. Returns `true` once connected — whether or not the write
/// itself fully lands, there is nothing more for this short-lived
/// forwarding process to do either way, matching
/// `win::run::forward_argv_to_existing_instance`'s "best-effort past
/// this point" posture. Returns `false` when nothing answers the
/// connect at all, the signal [`claim_single_instance`] uses to tell a
/// live owner apart from a stale socket file.
fn forward_argv_to_existing_instance(path: &std::path::Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    // `argv[0]` is this process's own executable path, not part of the
    // open request — every other backend's argv-classification (see
    // `classify_open_args`'s callers) skips it the same way.
    //
    // Joined on `'\0'`, not `'\n'`: a C-style `argv` entry can never
    // contain an embedded NUL (it is itself NUL-terminated at the OS
    // level), whereas `'\n'` is a legal, if unusual, path character —
    // same rationale as `win::run::encode_copydata_argv`'s doc. The
    // connection's own EOF (via `shutdown`) marks the end of the
    // payload, so no length prefix is needed the way `WM_COPYDATA`'s
    // fixed-size struct requires one.
    let payload = std::env::args().skip(1).collect::<Vec<_>>().join("\0");
    let _ = stream.write_all(payload.as_bytes());
    let _ = stream.shutdown(std::net::Shutdown::Write);
    true
}

/// Services `listener` for the lifetime of the app: accepts forwarded
/// `argv` connections from later launches and dispatches each one as
/// [`UiEvent::OpenRequested`] through `delegate`'s
/// [`QuadraAppDelegate::dispatch_open_requested`] — the same entry point
/// `application:openURLs:`/`application:openFiles:` use.
///
/// Runs the accept loop on a plain background thread (never joined —
/// the process owns it for exactly as long as it runs, same posture as
/// every other fire-and-forget listener thread in this crate) because
/// `UnixListener::accept` blocks, and nothing here may block the AppKit
/// main thread. `delegate` is `!Send` (an `NSObject` subclass), so it
/// crosses onto that thread wrapped in `dispatch2::MainThreadBound` —
/// the identical main-thread handoff `MacBackend::waker`'s doc
/// justifies in full — and is only ever unwrapped back on the main
/// thread, inside the `DispatchQueue::main().exec_async` closure below.
fn spawn_single_instance_listener(
    listener: UnixListener,
    delegate: Retained<QuadraAppDelegate>,
    mtm: MainThreadMarker,
) {
    let bound = Arc::new(dispatch2::MainThreadBound::new(delegate, mtm));
    std::thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(mut stream) = incoming else {
                continue;
            };
            let mut payload = String::new();
            if stream.read_to_string(&mut payload).is_err() || payload.is_empty() {
                continue;
            }
            let args: Vec<String> = payload.split('\0').map(str::to_string).collect();
            let bound = Arc::clone(&bound);
            dispatch2::DispatchQueue::main().exec_async(move || {
                // SAFETY: `exec_async`'s closure is guaranteed by GCD's
                // own contract to run on the main queue's thread — the
                // real, OS-level main thread for a process that has a
                // live `NSApplication`, which this closure can only ever
                // be scheduled for: `listener` is installed solely from
                // `run_with`, after `bootstrap` has already built one.
                let mtm = unsafe { MainThreadMarker::new_unchecked() };
                bound
                    .get(mtm)
                    .dispatch_open_requested(classify_open_args(args));
            });
        }
    });
}

/// The veto rule `QuadraView::windowShouldClose:` applies to whatever
/// [`Reaction`] the app's `UiEvent::WindowClose` handler returns: only
/// `Reaction::Exit` lets AppKit's close proceed. Pulled out as a pure
/// function so the actual veto decision is unit-testable without a live
/// `NSWindow`/`NSView`, which can't be constructed outside a real host.
fn window_should_close_for_reaction(reaction: Reaction) -> bool {
    matches!(reaction, Reaction::Exit)
}

/// Same rule as [`window_should_close_for_reaction`], answered in the
/// shape `applicationShouldTerminate:` needs instead of a bare `bool`
/// — the Cmd-Q / menu-Quit twin of the traffic-light veto.
/// Deliberately never returns `NSApplicationTerminateReply::TerminateLater`:
/// that variant exists for a delegate that needs to run an async sheet
/// before answering (see its doc), which no quadraui backend does today —
/// an app that wants a confirmation dialog first shows it synchronously
/// inside its own `WindowClose` handler and returns `Reaction::Continue`
/// (implicit veto) or `Reaction::Exit` (proceed) once it's decided.
fn terminate_reply_for_reaction(reaction: Reaction) -> NSApplicationTerminateReply {
    if window_should_close_for_reaction(reaction) {
        NSApplicationTerminateReply::TerminateNow
    } else {
        NSApplicationTerminateReply::TerminateCancel
    }
}

/// The one-shot double-dispatch guard shared by [`QuadraView`] and
/// [`QuadraAppDelegate`].
///
/// # The problem
///
/// `applicationShouldTerminate:` is the *only* hook AppKit offers for
/// Cmd-Q / the app-menu Quit item, so this backend must implement it to
/// make `UiEvent::WindowClose` reliable. But once implemented, it is
/// reached by three routes, and only one of them is a fresh user request
/// the app hasn't answered yet:
///
/// | Route | App already decided? |
/// |---|---|
/// | Cmd-Q / menu Quit / Dock Quit | **no** — dispatch `WindowClose` |
/// | traffic light → last window closed → `applicationShouldTerminateAfterLastWindowClosed: → true` | yes, in `windowShouldClose:` |
/// | any `Reaction::Exit` → [`ReactionSink::request_exit`] → `[NSApp terminate:]` | yes, in the handler that returned `Exit` |
///
/// Re-dispatching on either of the last two rows asks the app about a
/// `UiEvent::WindowClose` it already answered — or, for the third row,
/// one that never happened at all. The third is the worse of the two and
/// by far the more common: `Key::Char('q') | Key::Escape =>
/// Reaction::Exit` with no `WindowClose` arm is the exit idiom in nearly
/// every `examples/common/*.rs`, so the synthetic re-dispatch hits their
/// catch-all `_ => Reaction::Continue`, [`terminate_reply_for_reaction`]
/// turns that into `TerminateCancel`, and **the app silently refuses to
/// quit** despite its own handler having just granted the exit.
///
/// # The fix
///
/// Whoever grants an exit says so ([`Self::note_exit_granted`]);
/// [`Self::terminate_reply`] — the entire `applicationShouldTerminate:`
/// decision — skips the dispatch and answers `TerminateNow` when it sees
/// a grant already on record. One `Rc<ExitGate>` is built in [`run_with`]
/// and shared by the view and the app delegate.
///
/// GTK and Win avoid this hazard structurally rather than with state
/// (`GtkSink::request_exit` calls `window.destroy()`, not `close()`;
/// Win's calls `DestroyWindow` rather than resending `WM_CLOSE` — neither
/// re-enters that backend's close-veto hook). AppKit has no "terminate
/// without consulting the delegate" entry point, so macOS records the
/// grant instead.
///
/// # Lifetime and multi-window
///
/// The flag is set once and never reset. That is correct *only* because
/// [`run_with`] builds exactly one `NSWindow`/[`QuadraView`]: every route
/// that marks the gate is already on its way out of the process, so
/// there is no later, independent termination request left to suppress.
/// **If this backend ever grows multi-window support, this must become
/// per-window / reset-aware** — otherwise closing one non-last window
/// would mark the gate permanently and silently swallow the app's
/// `WindowClose` opinion on a genuinely unrelated Cmd-Q later on.
///
/// Kept as a plain non-`objc2` struct (like [`window_should_close_for_reaction`]
/// and [`window_title`]/[`window_style_mask`]) so the guard protocol
/// is unit-testable without a live `NSWindow`/`NSApplication`.
#[derive(Debug, Default)]
pub(crate) struct ExitGate {
    /// `true` once the app has granted an exit through *any* route (see
    /// the table above). Never reset — see "Lifetime and multi-window".
    exit_granted: Cell<bool>,
}

impl ExitGate {
    /// Record that the app has granted an exit, so a subsequent
    /// `applicationShouldTerminate:` doesn't ask it again. Idempotent.
    fn note_exit_granted(&self) {
        self.exit_granted.set(true);
    }

    /// `true` when some route already recorded the app's grant.
    fn exit_already_granted(&self) -> bool {
        self.exit_granted.get()
    }

    /// The whole `applicationShouldTerminate:` decision
    /// ([`QuadraAppDelegate::evaluate_should_terminate`]'s body).
    ///
    /// `dispatch_window_close` performs the real `app.handle(
    /// UiEvent::WindowClose)` call and is invoked **only** for a fresh
    /// request — a genuine Cmd-Q / menu-Quit the app hasn't answered.
    /// Taking it as a closure (rather than a `Reaction` computed by the
    /// caller) is what lets the guard prove, in a unit test, that no
    /// second dispatch happens at all, instead of merely that its result
    /// was discarded.
    fn terminate_reply(
        &self,
        dispatch_window_close: impl FnOnce() -> Reaction,
    ) -> NSApplicationTerminateReply {
        if self.exit_already_granted() {
            return NSApplicationTerminateReply::TerminateNow;
        }
        terminate_reply_for_reaction(dispatch_window_close())
    }
}

/// Configuration for [`run_with`]: the window title [`run`] hardcodes to
/// a generic default (`"quadraui (macos)"`).
///
/// A `ShellConfig`-driven consumer (`macos::shell_runner::run_with_shell`)
/// needs its own window title to reach the real AppKit window instead of
/// always showing `"quadraui (macos)"` — mirrors `gtk::run::RunConfig` /
/// `win::run::RunConfig`, minus the GTK-specific `app_id`/`icon_name`
/// fields AppKit has no equivalent concept for.
///
/// ## Downstream impact (CLAUDE.md rule 8): `single_instance` field
///
/// `RunConfig` is a plain, all-`pub`-field struct with no
/// `#[non_exhaustive]`, so adding [`Self::single_instance`] is only safe
/// if no consumer builds one with an exhaustive struct literal. Blast
/// radius, per CLAUDE.md's mandatory rule 1:
///
/// ```text
/// $ grep -rn 'macos::run::RunConfig\|macos::RunConfig' ~/src/coord-tui/src ~/src/vimcode/src
/// (no output — zero hits in both)
/// ```
///
/// Both consumers reach this backend exclusively through
/// `run_with_shell(app, ShellConfig)` (`shell_runner`), which builds its
/// own `RunConfig` internally via [`Self::new`] — neither consumer
/// constructs or names `macos::RunConfig` at all. Adding this field is a
/// no-op for both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunConfig {
    /// Window title shown by the titlebar, Mission Control, and the Dock.
    pub title: String,
    /// Mirrors [`crate::shell::ShellConfig::client_side_titlebar`]
    /// — `false` (the default) reproduces the exact style mask this
    /// module hardcoded before. See [`window_style_mask`] for what
    /// setting it changes.
    pub client_side_titlebar: bool,
    /// App icon applied via `NSApplication::setApplicationIconImage`
    /// right after `setActivationPolicy` in [`run_with`].
    /// `None` (the default) reproduces every pre-#1142 launch: no call
    /// at all, so a bare unbundled binary keeps showing the generic
    /// executable icon in the Dock and Cmd-Tab switcher. Set via
    /// [`Self::with_app_icon`]; a `ShellConfig`-driven consumer reaches
    /// this through [`crate::shell::ShellConfig::with_app_icon`] via
    /// `macos::shell_runner::run_with_shell`.
    pub app_icon: Option<ImageSource>,
    /// Whether a second launch of this app is forwarded to the
    /// already-running instance instead of opening a second window.
    /// `false` (the default — see [`Self::default`]) reproduces every
    /// pre-single-instance launch: one independent window per process,
    /// same as before this field existed.
    ///
    /// AppKit's `application:openURLs:`/`application:openFiles:`
    /// delegate methods (see [`ns_urls_to_open_requested`]) only fire
    /// for a Launch-Services-mediated open (double-clicking a
    /// registered document, `open -a`) — never for a second plain
    /// terminal invocation of a non-bundled executable, which is a
    /// brand new process with no relationship to the first. `run_with`
    /// has no window-manager-level signal to detect that case on its
    /// own, so this field opts into a userspace mechanism built for it:
    /// a Unix-domain socket at a path keyed off [`Self::title`] (AppKit
    /// has no `app_id` concept the way `gtk::RunConfig` does, so the
    /// title doubles as this backend's stable app identity, same as
    /// `win::run::RunConfig::single_instance`'s title-keyed mutex).
    ///
    /// When `true`, `run_with` tries to bind that socket before opening
    /// a window. If the bind fails because another live instance
    /// already owns it, this process instead connects to it, writes
    /// its own `argv` (skipping `argv[0]`, the executable path) to the
    /// socket, and exits without ever creating a window of its own —
    /// never touching `app`. The receiving instance decodes the
    /// forwarded `argv` the same way it decodes a Launch-Services open
    /// — through [`crate::event::classify_open_args`] — and dispatches
    /// the result as [`crate::UiEvent::OpenRequested`] via
    /// [`QuadraAppDelegate::dispatch_open_requested`], from a
    /// background thread marshalled onto the main thread through
    /// `dispatch2::DispatchQueue::main().exec_async` (the same
    /// main-thread handoff [`super::backend::MacBackend::waker`] uses).
    ///
    /// A stale socket file left behind by a previous instance that
    /// didn't exit cleanly (crash, `SIGKILL`) is detected — a bind
    /// failure with nothing actually listening — and removed before
    /// this process claims the socket for itself and proceeds as the
    /// primary instance. See [`claim_single_instance`]'s doc for the
    /// full state machine, including the other "fail open" cases.
    pub single_instance: bool,
    /// Initial window content size in points, `(width, height)`. `None`
    /// opens the default 800x600 window. Set via
    /// [`Self::with_initial_size`].
    pub initial_size: Option<(u32, u32)>,
}

impl RunConfig {
    /// Build a config with the given window title. Single-instance
    /// forwarding is off — see [`Self::with_single_instance`] to opt in.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            client_side_titlebar: false,
            app_icon: None,
            single_instance: false,
            initial_size: None,
        }
    }

    /// Open the window with this content size in points instead of the
    /// default 800x600. A zero width or height is ignored.
    pub fn with_initial_size(mut self, width: u32, height: u32) -> Self {
        self.initial_size = (width > 0 && height > 0).then_some((width, height));
        self
    }

    /// Opt into the client-side-titlebar style mask — see
    /// [`crate::shell::ShellConfig::client_side_titlebar`] for the
    /// mechanism and why the native traffic lights stay put on macOS.
    pub fn with_client_side_titlebar(mut self, enabled: bool) -> Self {
        self.client_side_titlebar = enabled;
        self
    }

    /// Set the Dock/app-switcher icon applied via
    /// `NSApplication::setApplicationIconImage` — see [`Self::app_icon`].
    pub fn with_app_icon(mut self, icon: ImageSource) -> Self {
        self.app_icon = Some(icon);
        self
    }

    /// Opt in/out of single-instance dedup + Unix-domain-socket `argv`
    /// forwarding — see [`Self::single_instance`]'s doc for the full
    /// contract. Defaults to `false`.
    pub fn with_single_instance(mut self, single_instance: bool) -> Self {
        self.single_instance = single_instance;
        self
    }
}

impl Default for RunConfig {
    /// Default title reproduces the previously-hardcoded window title,
    /// so `run_with(app, RunConfig::default())` and `run(app)` behave
    /// identically.
    fn default() -> Self {
        Self {
            title: "quadraui (macos)".to_string(),
            client_side_titlebar: false,
            app_icon: None,
            single_instance: false,
            initial_size: None,
        }
    }
}

/// The window title [`run_with`] sets via `NSWindow::setTitle` — pulled
/// out of the AppKit call site so the config→window-creation seam is
/// testable off the main thread. Window creation itself
/// still needs a live `NSApplication` on the real main thread and can't be
/// exercised by a plain `#[test]`; this function is the pure "which string
/// do we hand AppKit" decision, mirroring the split `macos::backend`'s
/// `mac_cursor_kind` / `mac_cursor_for_shape` uses for the same reason.
fn window_title(config: &RunConfig) -> String {
    config.title.clone()
}

/// The `NSWindow` style mask [`run_with`]'s window-creation call site applies —
/// pulled out for the same off-main-thread testability reason as
/// [`window_title`]: `NSWindowStyleMask` is a plain `NSUInteger` bitflags
/// wrapper (see its `objc2_app_kit` definition), so comparing bit patterns needs
/// no live `NSApplication`, unlike window *construction* itself.
///
/// `config.client_side_titlebar` unset (the default) yields the plain
/// titled/closable/resizable/miniaturizable mask. Set, it additionally carries
/// `FullSizeContentView`: the content view extends under the full titlebar
/// region while the native traffic lights float on top of it, keeping the native
/// controls rather than emulating GTK's undecorated model. [`run_with`]'s call
/// site pairs this with `setTitlebarAppearsTransparent(true)` +
/// `NSWindowTitleVisibility::Hidden` to complete the look — neither is part of
/// the mask, so this pure function can't cover them; they're exercised by the
/// same operator-run smoke tier as the rest of live AppKit window creation (see
/// [`window_title`]'s doc).
fn window_style_mask(config: &RunConfig) -> NSWindowStyleMask {
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::Miniaturizable;
    if config.client_side_titlebar {
        style | NSWindowStyleMask::FullSizeContentView
    } else {
        style
    }
}

/// Open an AppKit window, install a [`MacBackend`], and drive `app` against it
/// with the default [`RunConfig`] — a generic window title, so any app but
/// quadraui itself wants [`run_with`] instead. Returns when the user closes the
/// window (red traffic-light) or `app.handle` returns [`Reaction::Exit`].
///
/// **Must be called from the main thread** — enforced by the
/// [`MainThreadMarker::new`] check at entry.
///
/// # Example
///
/// ```ignore
/// use quadraui::runner::{AppLogic, Reaction};
/// use quadraui::{Backend, UiEvent};
///
/// struct Hello;
/// impl AppLogic for Hello {
///     type AreaId = ();
///     fn render(&self, _b: &mut dyn Backend, _: ()) {}
///     fn handle(&mut self, _ev: UiEvent, _b: &mut dyn Backend) -> Reaction {
///         Reaction::Continue
///     }
/// }
///
/// fn main() -> Result<(), quadraui::RunError> {
///     quadraui::macos::run(Hello)
/// }
/// ```
pub fn run<A: AppLogic + 'static>(app: A) -> Result<(), RunError> {
    run_with(app, RunConfig::default())
}

/// Same as [`run`], but with a caller-supplied [`RunConfig`] (window
/// title) instead of the generic quadraui default.
///
/// **Must be called from the main thread** — enforced by the
/// [`MainThreadMarker::new`] check at entry.
///
/// Returns `Result<(), RunError>` for call-site parity with `tui::run` /
/// `gtk::run`, and always resolves `Ok(())`: `NSApplication::run()` reports no
/// status at all (unlike GLib's `Application::run`, which feeds `gtk::run_with`
/// the [`RunError::Code`] it returns), and there is no headless self-check like
/// `QUADRAUI_GTK_SMOKE_MS` to fold in. The shape gives a future native-call
/// failure in [`bootstrap`] somewhere to land, as [`RunError::Backend`].
pub fn run_with<A: AppLogic + 'static>(app: A, config: RunConfig) -> Result<(), RunError> {
    let mtm =
        MainThreadMarker::new().expect("quadraui::macos::run must be called from the main thread");

    // Checked before any AppKit setup / window creation — mirrors
    // `win::run::run`'s identical mutex check ahead of `run_inner`. If
    // another instance already owns this title's single-instance
    // socket, this process's only job is to forward its own `argv` to
    // it and get out of the way, never touching `app` (dropped unused)
    // or opening a window of its own. See `RunConfig::single_instance`'s
    // doc for the full contract.
    let listener = if config.single_instance {
        match claim_single_instance(&config.title) {
            SingleInstanceClaim::Forwarded => return Ok(()),
            SingleInstanceClaim::Primary(listener) => listener,
        }
    } else {
        None
    };

    let boot = bootstrap(app, config, mtm);

    if let Some(listener) = listener {
        spawn_single_instance_listener(listener, Retained::clone(&boot._delegate), mtm);
    }

    // SAFETY: blocks on AppKit run loop; returns when the last
    // window closes or `[NSApp terminate:]` is invoked.
    boot.ns_app.run();

    Ok(())
}

/// Everything [`run_with`] builds before it hands control to AppKit's own
/// run loop: the window, the view, the app delegate, and every timer/
/// observer wired against them. Shared verbatim with [`MacRunner::new_with`]
/// — the only difference between the two entry points is what drives the
/// run loop afterwards (`ns_app.run()` blocking the whole process here vs.
/// `MacRunner::step`/[`MacRunner::pump`] servicing it non-blockingly, one
/// pass at a time, from inside a host that owns its own loop).
///
/// Every field but `ns_app` is held only to stay alive for as long as the
/// app runs — AppKit's object graph keeps working references to the
/// window/view/delegate/timers via the responder chain, the notification
/// center, and the run loop's own timer list, but nothing *here* reaches
/// back into them after bootstrap finishes, so a leading `_` on most fields
/// (matching the local-variable convention `run_with` already used for the
/// same values) says so.
struct MacBootstrap {
    ns_app: Retained<NSApplication>,
    _window: Retained<NSWindow>,
    _view: Retained<QuadraView>,
    _delegate: Retained<QuadraAppDelegate>,
    _idle_poll_timer: Retained<NSTimer>,
    _blink_target: Retained<super::caret_blink::QuadraBlinkTarget>,
    _blink_timer: Retained<NSTimer>,
    /// The `_window`-is-gone latch [`MacRunner::window_open`] reads —
    /// the same `Rc` the view sets from `windowWillClose:`. See
    /// [`WindowCloseFlag`]'s doc for why this is a latch rather than a
    /// query on `_window` itself.
    window_closed: Rc<WindowCloseFlag>,
    /// See [`ControlSlot`]. Filled by [`MacRunner::attach_control`];
    /// serviced once per [`MacRunner::step`]/[`MacRunner::pump`] call via
    /// `service_control` below — `run_with`'s blocking loop never attaches
    /// anything to it, mirroring `gtk::run::ControlSlot`'s identical
    /// "always constructed, usually empty" shape.
    #[cfg_attr(not(feature = "control"), allow(dead_code))]
    control_slot: ControlSlot,
    /// Backend-neutral waker [`MacRunner::attach_control`] hands to
    /// [`control::channel`], so a background thread's
    /// [`ControlHandle::send`] wakes this app the same way any other
    /// [`crate::Backend::waker`] call does.
    #[cfg(feature = "control")]
    waker: Arc<dyn Fn(crate::UserPayload) + Send + Sync>,
    /// Type-erased closure servicing whatever [`control::ControlPort`] is
    /// attached via [`MacRunner::attach_control`], applying the resulting
    /// [`Reaction`] through the live `QuadraView` the same way a native
    /// event's does — see [`MacRunner::run_one`]'s call site. A no-op when
    /// the `control` feature is off or nothing has attached yet.
    service_control: Rc<dyn Fn()>,
}

/// Shared slot a [`control::ControlPort`] gets dropped into once attached
/// (see [`MacRunner::attach_control`]), and the one `service_control`
/// checks on every [`MacRunner::run_one`] call to service it — see that
/// field's doc for why servicing happens there rather than inside
/// `QuadraView::dispatch_tick`. An `Rc<RefCell<_>>`-backed field rather
/// than a plain one because [`bootstrap`] moves `app`/`backend` into
/// several other closures before returning, so there is no struct left
/// for a caller to reach into afterwards; this is the one piece of that
/// state [`MacBootstrap`] keeps a handle to. Always constructible (not
/// only when the `control` feature is on) so [`bootstrap`]'s return type
/// doesn't need a second, `cfg`-gated shape — mirrors
/// `gtk::run::ControlSlot` exactly.
#[derive(Clone, Default)]
struct ControlSlot {
    #[cfg(feature = "control")]
    port: Rc<RefCell<Option<control::ControlPort>>>,
}

/// Build the `paint`/`handle`/`tick` closures. A modal service called from
/// `tick`/`handle` (`NSAlert`, open/save panels, `NSMenu` popups) runs a nested
/// loop that repaints and re-dispatches while `backend`/`app` are still held,
/// so each closure skips under contention: `paint` returns `false`
/// (re-requested once the borrow ends), `handle`/`tick` `Continue`.
fn app_closures<A: AppLogic + 'static>(
    app: Rc<RefCell<A>>,
    backend: Rc<RefCell<MacBackend>>,
    caret_visible: Rc<Cell<bool>>,
    caret_pause: Rc<Cell<std::time::Instant>>,
) -> (PaintFn, HandleFn, TickFn) {
    use crate::desktop::{try_with_both, try_with_both_ref};
    let (b, a) = (backend.clone(), app.clone());
    let paint: PaintFn = Box::new(move |viewport, cg| {
        try_with_both_ref(&b, &a, |b, a| render_frame(b, a, viewport, cg)).is_some()
    });
    let (b, a) = (backend.clone(), app.clone());
    let handle: HandleFn = Rc::new(move |ev| {
        try_with_both(&b, &a, |b, a| {
            dispatch_event(ev, b, a, &caret_visible, &caret_pause)
        })
        .unwrap_or(Reaction::Continue)
    });
    // See `TickFn`'s doc for what this closure bridges.
    let tick: TickFn = Box::new(move || {
        try_with_both(&backend, &app, |b, a| a.tick(b)).unwrap_or(Reaction::Continue)
    });
    (paint, handle, tick)
}

fn bootstrap<A: AppLogic + 'static>(
    app: A,
    config: RunConfig,
    mtm: MainThreadMarker,
) -> MacBootstrap {
    let app = Rc::new(RefCell::new(app));
    let backend = Rc::new(RefCell::new(MacBackend::new()));

    // ── Default font ──────────────────────────────────────────────
    // Install Menlo 14pt before `setup` so backend-trait calls inside
    // the app's setup or first render frame find a font to measure
    // against. Apps that want a different family / size override via
    // `MacBackend::set_current_font` from their own `setup` hook —
    // but the shared backend-agnostic examples (`MiniApp`, `AppState`,
    // etc.) work with no per-app font wiring this way, matching the
    // ergonomics of `tui::run` and `gtk::run`.
    if let Some(font) = make_font("Menlo", 14.0) {
        backend.borrow_mut().set_current_font(font);
    }

    // ── App setup hook ────────────────────────────────────────────
    // Run `AppLogic::setup` once before the window opens. Accelerator
    // registration / cache warming happens here.
    {
        let mut backend_mut = backend.borrow_mut();
        let mut app_mut = app.borrow_mut();
        app_mut.setup(&mut *backend_mut);
    }

    // ── Build the type-erased paint + handle + tick closures ─────
    // Caret-blink state is shared between the backend (read each
    // frame in paint_aux), the blink timer (toggled every ~530 ms),
    // and the key handler (which pauses the blink during typing).
    let caret_visible = backend.borrow().caret_visible_handle();
    let caret_pause = backend.borrow().caret_blink_pause_handle();
    let (paint, handle, tick) = app_closures(
        app.clone(),
        backend.clone(),
        caret_visible.clone(),
        caret_pause.clone(),
    );

    // ── AppKit bootstrap ─────────────────────────────────────────
    let ns_app = NSApplication::sharedApplication(mtm);
    let _ = ns_app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    // `config.app_icon` (from `ShellConfig::with_app_icon`) becomes
    // the Dock/app-switcher icon — right after `setActivationPolicy`,
    // before the window opens, so the icon is already in place by the
    // time the app first appears in the Dock rather than flashing the
    // generic executable icon first. This is what makes a bare,
    // unbundled binary (no `Info.plist`/`.icns` bundle resource) show its
    // own icon at all. A decode failure (missing file, corrupt bytes,
    // unrecognised format) silently leaves the generic icon in place —
    // same collapse-to-nothing posture `TrayService::set_icon`'s
    // `decode_ns_image` documents — rather than failing startup over a
    // cosmetic detail.
    if let Some(source) = &config.app_icon {
        if let Some(image) = decode_ns_image(source) {
            // SAFETY: `image` is a live, owned `NSImage` for the
            // duration of this call; `ns_app` is the live, main-thread
            // `NSApplication` singleton obtained just above.
            unsafe { ns_app.setApplicationIconImage(Some(&image)) };
        }
    }

    // The app delegate needs its own handle to `handle` (Cmd-Q /
    // menu Quit routes through `applicationShouldTerminate:`, not
    // through any window's `windowShouldClose:`) — `handle` is `Rc`-
    // shared for exactly this, see `HandleFn`'s doc. Cloned here, before
    // `QuadraView::new` below moves the original into the view's ivars.
    //
    // The `ExitGate` is the one-shot double-dispatch guard (see its
    // doc for the three routes into `applicationShouldTerminate:` and
    // which two it suppresses). Shared the same way as `handle`: cloned
    // into the delegate here, moved into the view below.
    let exit_gate = Rc::new(ExitGate::default());
    let delegate = QuadraAppDelegate::new(mtm, handle.clone(), exit_gate.clone());
    let delegate_proto = ProtocolObject::from_ref(&*delegate);
    ns_app.setDelegate(Some(delegate_proto));

    let (initial_w, initial_h) = config.initial_size.unwrap_or((800, 600));
    let content_rect = NSRect::new(
        NSPoint::new(120.0, 120.0),
        NSSize::new(f64::from(initial_w), f64::from(initial_h)),
    );
    let style = window_style_mask(&config);
    let window: Retained<NSWindow> = unsafe {
        msg_send![
            mtm.alloc::<NSWindow>(),
            initWithContentRect: content_rect,
            styleMask: style,
            backing: NSBackingStoreType::Buffered,
            defer: false,
        ]
    };
    window.setTitle(&NSString::from_str(&window_title(&config)));
    // Client-side titlebar — keep the native traffic lights (they
    // come along with `NSWindowStyleMask::Titled`, which
    // `window_style_mask` still sets) but hide the native title text and
    // stop the titlebar drawing an opaque background, so an app-painted
    // band in `ShellLayout::title_bar_bounds` shows through instead of
    // being double-drawn under it. Must run after `FullSizeContentView`
    // is already in `style` above — `setTitlebarAppearsTransparent` only
    // has an effect when that mask bit is set (see its doc).
    if config.client_side_titlebar {
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    }

    // Stash the window handle so `Backend::begin_window_drag` /
    // `Backend::toggle_window_maximize` / `Backend::set_cursor` have
    // something to drive. Harmless for apps that never call them
    // (default no-op on every other backend, and macOS apps that don't
    // opt into a CSD titlebar).
    backend.borrow_mut().set_window(window.clone());

    let window_closed = Rc::new(WindowCloseFlag::default());
    let view = QuadraView::new(
        mtm,
        backend.clone(),
        paint,
        handle,
        tick,
        exit_gate,
        window_closed.clone(),
    );
    window.setContentView(Some(&view));
    // `PlatformServices::begin_drag_out` starts its session from this
    // view. Held weakly: the backend outlives nothing here, but the view
    // owns the backend (its ivar), so a strong ref would be a cycle.
    let drag_view = objc2::rc::Weak::from_retained(&view);
    backend
        .borrow()
        .set_drag_out_starter(Box::new(move |payload| match drag_view.load() {
            Some(view) => view.begin_drag_out_session(payload),
            None => Err(crate::BackendError::Unsupported),
        }));
    window.setAcceptsMouseMovedEvents(true);
    window.makeFirstResponder(Some(view.as_super()));
    // The view doubles as its own window delegate so
    // `windowShouldClose:` (the red traffic-light button, Cmd-W, the
    // native "Close" menu item) can veto the close via `UiEvent::WindowClose`
    // — see `QuadraView`'s `NSWindowDelegate` impl above.
    window.setDelegate(Some(ProtocolObject::from_ref(&*view)));
    window.makeKeyAndOrderFront(None);

    // OS file drop: opt the view into `NSDraggingDestination`
    // for file-URL drags. Without this call `draggingEntered:`/
    // `performDragOperation:` are simply never invoked — AppKit only
    // considers a view a drop target for the pasteboard types it
    // registered.
    // SAFETY: `NSPasteboardTypeFileURL` is a valid extern global AppKit
    // initialises before this runs.
    let file_url_type = unsafe { NSPasteboardTypeFileURL };
    let dragged_types: Retained<NSArray<NSString>> = NSArray::from_slice(&[file_url_type]);
    view.registerForDraggedTypes(&dragged_types);

    // Install the wake target `MacBackend::waker()` invokes (via
    // `dispatch2::DispatchQueue::main().exec_async`) when a background
    // thread delivers a `UiEvent::User`, and that
    // `MacBackend::redraw_kicker` hands to the native menu/tray action
    // selectors. It drains the queue through `dispatch_queued_events`
    // (see its doc), then requests the repaint any other event's
    // `Reaction::Redraw` would.
    let view_for_wake = view.clone();
    let wake: Rc<dyn Fn()> = Rc::new(move || {
        view_for_wake.dispatch_queued_events();
        view_for_wake.request_redraw();
    });
    backend.borrow().set_wake_callback(wake, mtm);

    // Install the tick target `MacBackend::request_frame_in`'s
    // scheduled timer invokes once its delay elapses — mirrors the wake
    // wiring immediately above, but reaches `dispatch_tick` (fires
    // `AppLogic::tick`) instead of a bare repaint request.
    let view_for_tick = view.clone();
    backend
        .borrow()
        .set_tick_callback(Rc::new(move || view_for_tick.dispatch_tick()), mtm);

    // WindowResized wiring: opt the view into frame-change
    // notifications and observe them on itself via `viewFrameDidChange:`.
    // SAFETY: `view` is a valid, retained `QuadraView` (an `NSObject`
    // subclass) for the lifetime of the app; the observer registration
    // and the object being observed share that lifetime, and
    // `NSNotificationCenter` doesn't retain the observer, matching the
    // `target`-registration pattern `menu_bar_install` uses for menu
    // actions. The cast to `&AnyObject` is a no-op upcast through the
    // Obj-C class chain (`QuadraView` → `NSView` → `NSResponder` →
    // `NSObject`).
    view.setPostsFrameChangedNotifications(true);
    let view_obj: &AnyObject = unsafe { &*(&*view as *const QuadraView as *const AnyObject) };
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            view_obj,
            sel!(viewFrameDidChange:),
            Some(NSViewFrameDidChangeNotification),
            Some(view_obj),
        );
    }

    // Coarse idle-poll fallback — see `idlePollTick:`'s doc
    // on `QuadraView` and `crate::runtime::IDLE_POLL_CEILING`'s doc for
    // the full rationale. Mirrors `gtk::run::run_with`'s
    // `glib::timeout_add_local(IDLE_POLL_CEILING, ...)` install site:
    // a repeating timer targeting the view itself, kept alive for the
    // app's lifetime as a local binding (same pattern as
    // `_blink_timer`/`_blink_target` below) rather than stored on
    // `QuadraViewIvars` — nothing needs to reach it again after this
    // point, unlike `resize_timer`, which a live drag replaces.
    let _idle_poll_timer: Retained<NSTimer> = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            crate::runtime::IDLE_POLL_CEILING.as_secs_f64(),
            view_obj,
            sel!(idlePollTick:),
            None,
            true,
        )
    };

    // HiDPI runtime change: unlike the frame-change
    // notification above (which the *view* posts about itself), it's the
    // *window* that posts `NSWindowDidChangeBackingPropertiesNotification`
    // — the drag-to-a-different-DPI-monitor / live scaling-setting-change
    // case `DpiChanged` exists for. `windowDidChangeBackingProperties:`
    // is still handled on `view_obj` (the only object here with a
    // `dispatch` method); this just tells `NSNotificationCenter` which
    // object's notifications to route there.
    let window_obj: &AnyObject = unsafe { &*(&*window as *const NSWindow as *const AnyObject) };
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            view_obj,
            sel!(windowDidChangeBackingProperties:),
            Some(NSWindowDidChangeBackingPropertiesNotification),
            Some(window_obj),
        );
    }

    // Drive the InlineInput caret blink. The pair is held as
    // locals for the lifetime of the app — when this function
    // eventually returns, the NSTimer's `Retained` drops, the timer
    // is released by the run loop, and the target finalises.
    let (_blink_target, _blink_timer) =
        super::caret_blink::install_blink_timer(mtm, caret_visible, caret_pause);

    // `activate()` is the non-deprecated replacement for
    // `activateIgnoringOtherApps:`, but it's a macOS 14+ selector — on
    // older systems sending it aborts with `doesNotRecognizeSelector:`.
    // Activation on 14+ is cooperative (a request, not a guarantee);
    // `activateIgnoringOtherApps:` is the unconditionally-available
    // fallback for everything older.
    if ns_app.respondsToSelector(sel!(activate)) {
        ns_app.activate();
    } else {
        #[allow(deprecated)]
        ns_app.activateIgnoringOtherApps(true);
    }

    // `run`/`run_with` own the process end to end and return nothing a
    // caller could later attach a control channel to — mirrors
    // `tui::run`/`run_with`, which likewise never call
    // `TuiRunner::attach_control`. `MacRunner::new_with` is the one path
    // that threads a real slot through via `MacRunner::attach_control`.
    let control_slot = ControlSlot::default();
    #[cfg(feature = "control")]
    let waker = backend.borrow().waker();

    // Services whatever `control::ControlPort` a later
    // `MacRunner::attach_control` call drops into `control_slot`, once
    // per `MacRunner::run_one` iteration — see that call site and
    // `ControlSlot`'s doc. `run_with`'s blocking loop builds this closure
    // too (so `MacBootstrap`'s shape doesn't need a second, feature-gated
    // version) but never calls it, since nothing can reach `control_slot`
    // once `ns_app.run()` takes over.
    #[cfg(feature = "control")]
    let service_control: Rc<dyn Fn()> = {
        let app = app.clone();
        let backend = backend.clone();
        let control_slot = control_slot.clone();
        let view = view.clone();
        Rc::new(move || {
            let reaction = {
                let port_guard = control_slot.port.borrow();
                let Some(port) = port_guard.as_ref() else {
                    return;
                };
                let mut backend_mut = backend.borrow_mut();
                let mut app_mut = app.borrow_mut();
                port.service(&mut *app_mut, &mut *backend_mut, control_dispatch)
            };
            view.apply_reaction(reaction);
        })
    };
    #[cfg(not(feature = "control"))]
    let service_control: Rc<dyn Fn()> = Rc::new(|| {});

    MacBootstrap {
        ns_app,
        _window: window,
        _view: view,
        _delegate: delegate,
        _idle_poll_timer,
        _blink_target,
        _blink_timer,
        window_closed,
        control_slot,
        #[cfg(feature = "control")]
        waker,
        service_control,
    }
}

// Suppress unused warning for the c_void import — kept available for
// future opaque-pointer dancing in this file as it grows.
#[allow(dead_code)]
fn _unused_imports(_p: *mut c_void) {}

/// Non-blocking / bounded-wait entry points for a host that owns its own
/// event loop — the macOS counterpart of [`crate::tui::run::TuiRunner`] and
/// [`crate::gtk::run::GtkRunner`].
///
/// [`run`]/[`run_with`] each own the whole process: `NSApplication::run()`
/// blocks the calling thread inside AppKit's run loop until the app quits.
/// [`MacRunner::new`]/[`MacRunner::new_with`] call the exact same
/// [`bootstrap`] function `run_with` does — the window, view, delegate, and
/// every timer/observer are wired identically either way. What differs is
/// only how the run loop gets serviced afterwards:
///
/// - [`MacRunner::step`] — one non-blocking pass: pulls at most one pending
///   event via `nextEventMatchingMask_untilDate_inMode_dequeue` with an
///   expiration of `NSDate::distantPast()` (AppKit's idiom for "don't wait —
///   return immediately if nothing's queued"), dispatches it if present via
///   `sendEvent`, then calls `updateWindows` so any `setNeedsDisplay` queued
///   by that dispatch (or by a prior `Backend::waker`/tick callback) actually
///   paints before this call returns.
/// - [`MacRunner::pump`] — the same single pass, but with the expiration
///   date bounded to `timeout` from now (`NSDate::dateWithTimeIntervalSinceNow`)
///   instead of `distantPast()`, so the call blocks until either a real event
///   arrives or `timeout` elapses, whichever is first.
///
/// Both return a [`StepOutcome`]: `Continue` while this runner's own window
/// is still open, `Exited` once *it* closes — read from the
/// [`WindowCloseFlag`] this runner's own view latches from
/// `windowWillClose:`, scoped to the single window [`bootstrap`] created
/// rather than `NSApplication::windows()` (the whole process's window list),
/// mirroring `GtkRunner::outcome`'s per-`Application` scoping. A host
/// embedding quadraui alongside its own AppKit windows therefore sees
/// `Exited` exactly when quadraui's window goes away, independent of what
/// else the host has open.
///
/// That latch tracks *closing*, not onscreen-ness, so hiding
/// ([`crate::backend::WindowControl::hide`], Cmd-H, "Hide Others") or
/// minimizing ([`crate::backend::WindowControl::minimize`], the yellow
/// traffic light, Cmd-M) keeps returning `Continue`. That matters beyond
/// the return value: [`Self::step`]/[`Self::pump`] stop pumping AppKit
/// events once the outcome is `Exited`, so a predicate that treated an
/// offscreen window as gone would strand the app — the unhide /
/// deminiaturize event could never be dispatched, and
/// [`crate::backend::WindowControl::show`]/[`crate::backend::WindowControl::restore`]
/// could never bring it back. See [`WindowCloseFlag`]'s doc.
///
/// A background thread's [`crate::backend::Backend::waker`] call reaches a
/// `MacRunner`-driven loop with no extra wiring: `MacBackend::waker()` posts
/// through `dispatch2::DispatchQueue::main().exec_async`, which — like any
/// other GCD main-queue block — becomes a source AppKit's run loop wakes for,
/// so a blocking `pump(timeout)` call returns as soon as the waker's posted
/// block runs, not only once `timeout` elapses.
///
/// **Caveat for `StepOutcome::Exited`:** `Reaction::Exit` and the
/// last-window-close path both route to `[NSApp terminate:]` (see this
/// module's top-level doc), and `terminate:` ends the process rather than
/// returning control to Rust. In practice this means a host driving a
/// `MacRunner` loop never actually observes `StepOutcome::Exited` from a
/// quadraui-initiated quit (Cmd-Q, the native Quit menu item, or
/// `Reaction::Exit`) — the process exits first. `Exited` is reachable today
/// only via the window's own close button/`Cmd-W`/`windowShouldClose:`
/// returning true without going through `terminate:`. A host that needs a
/// reliable non-terminating shutdown signal should treat this as a known
/// gap rather than relying on `pump`/`step` to report it.
pub struct MacRunner {
    _boot: MacBootstrap,
}

impl MacRunner {
    /// Build a runner with the default [`RunConfig`]. Builds the window,
    /// view, and delegate, and calls `app.setup()` — exactly what [`run`]
    /// does before handing control to `NSApplication::run()`.
    ///
    /// **Must be called from the main thread** — enforced by the
    /// [`MainThreadMarker::new`] check at entry, matching [`run_with`].
    pub fn new<A: AppLogic + 'static>(app: A) -> Self {
        Self::new_with(app, RunConfig::default())
    }

    /// Like [`Self::new`], but with an explicit [`RunConfig`].
    ///
    /// Sends `[NSApp finishLaunching]` unless the process's
    /// `NSApplication` reports it is already running. `bootstrap` never
    /// calls `ns_app.run()`, so on the step()/pump() path nothing else
    /// sends `finishLaunching`: without it `NSApp.isRunning` stays `NO`
    /// and `NSApplicationWillFinishLaunching`/`DidFinishLaunching` never
    /// post, whose usual symptom is a dead app menu (
    /// `Backend::install_menu_bar`'s `setMainMenu` call expects a fully
    /// launched application). Sending it here puts a step()/pump()-driven
    /// app in the same AppKit launch state `ns_app.run()` would have
    /// produced for free.
    ///
    /// The `isRunning` guard is what keeps that safe for the embedding
    /// case this type exists to serve: a host that already launched
    /// AppKit itself would otherwise get a *second*
    /// `NSApplicationWillFinishLaunching`/`DidFinishLaunching` pair
    /// posted to every observer in the process, re-triggering its own
    /// launch handlers.
    ///
    /// Does not act on `config.single_instance` — that check (and the
    /// listener it installs) lives in [`run_with`] only, ahead of this
    /// function's own `bootstrap` call, mirroring
    /// `win::run::WinRunner::new_with`'s identical omission: a host
    /// embedding this runner already owns process lifecycle and
    /// argument handling, so forwarding `argv` to "the other instance"
    /// is this function's caller's decision, not this type's.
    pub fn new_with<A: AppLogic + 'static>(app: A, config: RunConfig) -> Self {
        let mtm = MainThreadMarker::new()
            .expect("quadraui::macos::run::MacRunner must be built on the main thread");
        let boot = bootstrap(app, config, mtm);
        if !boot.ns_app.isRunning() {
            boot.ns_app.finishLaunching();
        }
        Self { _boot: boot }
    }

    /// Attach a backend-neutral control channel (see [`crate::control`]'s
    /// module doc) to this runner, returning the cloneable
    /// [`ControlHandle`] a thread that does not own this event loop uses
    /// to drive it — snapshot the current [`crate::A11yTree`], route an
    /// assistive-technology-style action against it, or synthesize key
    /// input through the same pipeline real keyboard input goes through
    /// (see [`control_dispatch`]'s doc). Serviced once per
    /// [`Self::step`]/[`Self::pump`] call, in [`Self::run_one`] — the
    /// macOS counterpart of
    /// [`crate::tui::run::TuiRunner::attach_control`]/
    /// [`crate::gtk::run::GtkRunner::attach_control`]. Replaces any
    /// previously attached channel — only the most recently attached one
    /// is serviced.
    #[cfg(feature = "control")]
    #[cfg_attr(docsrs, doc(cfg(feature = "control")))]
    pub fn attach_control(&mut self) -> ControlHandle {
        let (handle, port) = control::channel(self._boot.waker.clone());
        *self._boot.control_slot.port.borrow_mut() = Some(port);
        handle
    }

    /// Whether the app's own window is still open — see the type-level
    /// doc's third and fourth paragraphs for why this reads a
    /// `windowWillClose:` latch scoped to the single window
    /// [`bootstrap`] created, rather than the process-wide window list
    /// or the window's own onscreen-ness.
    fn window_open(&self) -> bool {
        self.outcome() == StepOutcome::Continue
    }

    fn outcome(&self) -> StepOutcome {
        self._boot.window_closed.outcome()
    }

    /// Pulls at most one event with the given expiration date, dispatches it
    /// if present, then flushes a queued redraw of this runner's own window
    /// only — the shared body of [`Self::step`] (`NSDate::distantPast()`)
    /// and [`Self::pump`] (a bounded future date).
    ///
    /// `updateWindows` alone only refreshes window-level chrome (titles,
    /// menu validation); a `setNeedsDisplay` queued by this pass's dispatch
    /// (or by a prior [`MacBackend::waker`]/tick callback reaching the main
    /// queue while nothing is pumping events) otherwise waits for AppKit's
    /// own idle-time display pass — which a `step()`/`pump()` caller driving
    /// the loop one pass at a time never reaches on its own. `displayIfNeeded`
    /// forces that pass to happen synchronously, inside this call, so the
    /// caller observes the resulting frame before `step`/`pump` returns.
    /// Scoped to `_boot._window` rather than `NSApplication::windows()` so a
    /// host embedding its own AppKit windows alongside this one never has
    /// them repainted on quadraui's behalf.
    fn run_one(&mut self, expiration: &NSDate) -> StepOutcome {
        if !self.window_open() {
            return StepOutcome::Exited;
        }

        // SAFETY: `expiration` is a live `NSDate`; `NSDefaultRunLoopMode` is
        // an extern global AppKit initialises before this ever runs — the
        // same global `run_with`'s own bootstrap (and every other AppKit
        // frame-tick path in this module) relies on being already set up by
        // the time any app code runs.
        let event = unsafe {
            self._boot
                .ns_app
                .nextEventMatchingMask_untilDate_inMode_dequeue(
                    NSEventMask::Any,
                    Some(expiration),
                    NSDefaultRunLoopMode,
                    true,
                )
        };
        if let Some(event) = event {
            self._boot.ns_app.sendEvent(&event);
        }

        // Drain whatever a background thread queued via
        // `Self::attach_control`'s `ControlHandle` since the last
        // iteration — a no-op until something attaches. Runs before the
        // `displayIfNeeded` sweep below so a `Reaction::Redraw` this
        // produces (e.g. an `Act`-routed click) is painted in the same
        // pass `step`/`pump` returns from, not deferred to the next call.
        (self._boot.service_control)();

        self._boot.ns_app.updateWindows();
        self._boot._window.displayIfNeeded();

        self.outcome()
    }

    /// One non-blocking pass — returns immediately whether or not an event
    /// was waiting.
    pub fn step(&mut self) -> StepOutcome {
        let expiration = NSDate::distantPast();
        self.run_one(&expiration)
    }

    /// One pass, blocking for up to `timeout` if nothing is ready yet.
    pub fn pump(&mut self, timeout: Duration) -> StepOutcome {
        let expiration = NSDate::dateWithTimeIntervalSinceNow(timeout.as_secs_f64());
        self.run_one(&expiration)
    }
}

/// Coverage for [`WindowCloseFlag`] — the predicate behind
/// [`MacRunner::step`]/[`MacRunner::pump`]'s [`StepOutcome`]. Plain Rust
/// and display-free: the latch itself has no AppKit dependency, so
/// unlike `step_pump_tests` below these actually execute under a normal
/// `cargo test --features macos` run.
#[cfg(test)]
mod window_close_flag_tests {
    use super::*;

    #[test]
    fn a_fresh_flag_reports_continue() {
        assert_eq!(WindowCloseFlag::default().outcome(), StepOutcome::Continue);
    }

    /// Only a real close latches the flag. AppKit posts `windowWillClose:`
    /// — the sole caller of `note_closed` — for a close and nothing else,
    /// so every offscreen-but-alive state (`orderOut:` from
    /// [`crate::backend::WindowControl::hide`], `miniaturize:` from
    /// [`crate::backend::WindowControl::minimize`] or the yellow traffic
    /// light, an app-level Cmd-H) leaves the flag untouched and the
    /// outcome `Continue` — which is what keeps `step`/`pump` dispatching
    /// the events that bring such a window back.
    #[test]
    fn an_untouched_flag_keeps_reporting_continue() {
        let flag = WindowCloseFlag::default();
        for _ in 0..5 {
            assert_eq!(flag.outcome(), StepOutcome::Continue);
        }
    }

    #[test]
    fn note_closed_latches_exited() {
        let flag = WindowCloseFlag::default();
        flag.note_closed();
        assert_eq!(flag.outcome(), StepOutcome::Exited);
    }

    /// Idempotent in both directions: repeated `note_closed` calls stay
    /// `Exited`, and nothing resets the latch.
    #[test]
    fn the_latch_is_one_way() {
        let flag = WindowCloseFlag::default();
        flag.note_closed();
        flag.note_closed();
        assert_eq!(flag.outcome(), StepOutcome::Exited);
    }

    /// The view and the runner hold the *same* latch through an `Rc`
    /// clone, so a `windowWillClose:` reaching the view's copy is what
    /// the runner's `outcome()` reads.
    #[test]
    fn clones_share_one_latch() {
        let view_side = Rc::new(WindowCloseFlag::default());
        let runner_side = view_side.clone();
        assert_eq!(runner_side.outcome(), StepOutcome::Continue);
        view_side.note_closed();
        assert_eq!(runner_side.outcome(), StepOutcome::Exited);
    }
}

/// Coverage for [`MacRunner::step`]/[`MacRunner::pump`] against a real,
/// live `NSApplication` — the one place in this module that actually
/// drives AppKit's run loop from a test rather than only exercising the
/// plain-Rust routing around it (see `window_close_tests`'s doc for why
/// most coverage here avoids a live app). Each test is gated behind
/// `MainThreadMarker::new()`, the same skip-rather-than-panic guard
/// `macos::menu_bar_install`'s and `macos::backend`'s live-AppKit tests use
/// (there are no other `MainThreadMarker`-gated tests in this file).
///
/// That gate is a *skip*, not a pass, under the standard test harness:
/// `MainThreadMarker::new()` checks the OS-level main thread, and
/// `cargo test`'s default harness always runs a test body on a thread it
/// spawns — never the process's actual main thread — regardless of
/// `--test-threads`. So under any plain `cargo test --features macos`
/// invocation, including a serial one, all four tests below return
/// early and report as passed without executing a single assertion.
/// There is currently no `cargo test` invocation that runs them for
/// real; doing so needs a custom `harness = false` binary whose `main`
/// calls these functions directly from the process's own main thread,
/// which this module does not provide. Treat a green `cargo test` run
/// here as "did not regress the skip path", not as evidence the
/// step/pump behaviour itself still works — that needs an operator
/// manually invoking them from a main-thread harness.
#[cfg(test)]
mod step_pump_tests {
    use super::*;
    use std::sync::Arc;

    /// The waker handed to [`AppLogic::setup`], parked where the test can
    /// pick it up and hand it to a background thread.
    type WakerSlot = Rc<RefCell<Option<Arc<dyn Fn(crate::UserPayload) + Send + Sync>>>>;

    /// Shared instrumentation an [`AppLogic`] fixture records into —
    /// cloned into the fixture before it's moved into [`MacRunner::new_with`]
    /// so the test keeps its own handle after the runner owns the app.
    #[derive(Default, Clone)]
    struct Recorder {
        render_calls: Rc<Cell<usize>>,
        tick_calls: Rc<Cell<usize>>,
        events: Rc<RefCell<Vec<UiEvent>>>,
        waker: WakerSlot,
    }

    /// An [`AppLogic`] that does nothing but feed a [`Recorder`] — no
    /// test below needs any particular `Reaction` other than `Continue`,
    /// since driving a real `Reaction::Exit` through `MacRunner` would
    /// reach `[NSApp terminate:]` and end the test process (see
    /// `window_close_tests::app_driven_exit_does_not_resurface_as_a_synthetic_window_close`'s
    /// doc for the same constraint).
    struct StepTestApp {
        recorder: Recorder,
        /// When set, `setup` asks the backend to schedule exactly one
        /// wake at this delay — the vehicle for the `RedrawAfter` test.
        redraw_after: Option<Duration>,
    }

    impl AppLogic for StepTestApp {
        type AreaId = ();

        fn setup(&mut self, backend: &mut dyn Backend) {
            *self.recorder.waker.borrow_mut() = Some(backend.waker());
            if let Some(delay) = self.redraw_after {
                backend.request_frame_in(delay);
            }
        }

        fn render(&self, _backend: &mut dyn Backend, _area: ()) {
            self.recorder
                .render_calls
                .set(self.recorder.render_calls.get() + 1);
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.recorder.events.borrow_mut().push(event);
            Reaction::Continue
        }

        fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
            self.recorder
                .tick_calls
                .set(self.recorder.tick_calls.get() + 1);
            Reaction::Continue
        }
    }

    /// [`MacRunner::step`] must both keep the window alive
    /// (`StepOutcome::Continue`) and force at least one real paint —
    /// a freshly ordered-front window starts out needing display, and
    /// `run_one`'s `displayIfNeeded` sweep is what turns that into an
    /// observed `app.render` call before `step` returns.
    #[test]
    fn step_observes_a_rendered_frame() {
        let Some(_mtm) = MainThreadMarker::new() else {
            return;
        };

        let recorder = Recorder::default();
        let app = StepTestApp {
            recorder: recorder.clone(),
            redraw_after: None,
        };
        let mut runner = MacRunner::new(app);

        let outcome = runner.step();

        assert_eq!(outcome, StepOutcome::Continue);
        assert!(
            recorder.render_calls.get() >= 1,
            "step() must force a synchronous repaint of the freshly opened window"
        );
    }

    /// A background thread's [`Backend::waker`] call must reach
    /// `app.handle` as a `UiEvent::User` through a single bounded
    /// `pump()` — the "without busy-polling" half of the acceptance
    /// criteria: one blocking call, not a `step()` retry loop, is enough
    /// because GCD's main-queue dispatch is itself a run-loop source
    /// `nextEventMatchingMask_untilDate_inMode_dequeue` wakes for.
    #[test]
    fn waker_delivers_a_user_event_without_busy_polling() {
        let Some(_mtm) = MainThreadMarker::new() else {
            return;
        };

        let recorder = Recorder::default();
        let app = StepTestApp {
            recorder: recorder.clone(),
            redraw_after: None,
        };
        let mut runner = MacRunner::new(app);

        let waker = recorder
            .waker
            .borrow_mut()
            .take()
            .expect("setup() must capture a waker before MacRunner::new returns");
        let handle = std::thread::spawn(move || {
            waker(crate::UserPayload::new(7_i32));
        });
        handle.join().expect("background thread must not panic");

        let outcome = runner.pump(Duration::from_secs(2));

        assert_eq!(outcome, StepOutcome::Continue);
        let events = recorder.events.borrow();
        assert_eq!(
            events.len(),
            1,
            "expected exactly the one waker-delivered event"
        );
        match &events[0] {
            UiEvent::User(payload) => {
                assert_eq!(payload.downcast_ref::<i32>(), Some(&7));
            }
            other => panic!("expected UiEvent::User, got {other:?}"),
        }
    }

    /// `Reaction::RedrawAfter`'s underlying mechanism —
    /// `Backend::request_frame_in` — schedules exactly one wake at the
    /// deadline, not a repeating timer: once it fires, `tick` runs once
    /// and never again on its own. Both `pump` windows here stay well
    /// under `crate::runtime::IDLE_POLL_CEILING` (250ms) so the
    /// always-on idle-poll fallback — a separate, already-covered
    /// mechanism — can't fire in between and confound the count.
    #[test]
    fn redraw_after_schedules_exactly_one_wake_at_the_deadline() {
        let Some(_mtm) = MainThreadMarker::new() else {
            return;
        };

        let recorder = Recorder::default();
        let app = StepTestApp {
            recorder: recorder.clone(),
            redraw_after: Some(Duration::from_millis(30)),
        };
        let mut runner = MacRunner::new(app);

        // `pump` returns after the *first* event of any kind, so a single
        // 80ms call can come back at t≈0 on an activation or mouse-moved
        // event with the 30ms deadline still in the future. Keep pumping
        // until the wall clock proves the deadline has passed.
        pump_until(&mut runner, Duration::from_millis(80));
        assert_eq!(
            recorder.tick_calls.get(),
            1,
            "the scheduled wake must fire exactly once by the deadline"
        );

        // Same bound again: the one-shot wake must not repeat on its own.
        pump_until(&mut runner, Duration::from_millis(80));
        assert_eq!(
            recorder.tick_calls.get(),
            1,
            "a RedrawAfter wake must not re-fire without a fresh request_frame_in call"
        );
    }

    /// An offscreen-but-alive window is still an open window: after
    /// `orderOut:` (what [`crate::backend::WindowControl::hide`] does)
    /// and after `miniaturize:` (what
    /// [`crate::backend::WindowControl::minimize`], the yellow traffic
    /// light and Cmd-M do), `step` must keep returning
    /// [`StepOutcome::Continue`] and keep pumping — otherwise the
    /// unhide/deminiaturize event could never be dispatched and the
    /// window could never come back.
    #[test]
    fn a_hidden_or_minimized_window_still_reports_continue() {
        let Some(_mtm) = MainThreadMarker::new() else {
            return;
        };

        let recorder = Recorder::default();
        let app = StepTestApp {
            recorder: recorder.clone(),
            redraw_after: None,
        };
        let mut runner = MacRunner::new(app);
        let window = runner._boot._window.clone();

        window.orderOut(None);
        assert!(
            !window.isVisible(),
            "orderOut: must take the window offscreen"
        );
        assert_eq!(
            runner.step(),
            StepOutcome::Continue,
            "a hidden window has not been closed"
        );

        window.makeKeyAndOrderFront(None);
        window.miniaturize(None);
        assert_eq!(
            runner.step(),
            StepOutcome::Continue,
            "a minimized window has not been closed"
        );

        window.deminiaturize(None);
        assert_eq!(runner.step(), StepOutcome::Continue);
    }

    /// Pump for at least `window` of wall-clock time, however many
    /// early-returning passes that takes. Each `pump` is bounded by the
    /// time still left so the whole helper stays under `window` plus one
    /// event's latency — and well under
    /// [`crate::runtime::IDLE_POLL_CEILING`] for the 80ms windows above,
    /// so the always-on idle poll can't confound the tick count.
    fn pump_until(runner: &mut MacRunner, window: Duration) {
        let deadline = std::time::Instant::now() + window;
        loop {
            let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
                return;
            };
            if left.is_zero() || runner.pump(left) == StepOutcome::Exited {
                return;
            }
        }
    }
}

/// Coverage for [`RunConfig`] / [`window_title`] / [`window_style_mask`]
/// — display-free, since all three are plain Rust (or, for `window_style_mask`,
/// plain-Rust-comparable `NSWindowStyleMask` bit patterns) with no
/// live-AppKit dependency. `run_with`'s actual wiring (title → `NSWindow::setTitle`,
/// and the `setTitlebarAppearsTransparent`/`setTitleVisibility` pair) can't be
/// exercised without a live main-thread `NSApplication`; that's covered by the
/// operator-run smoke tier instead, same posture as `gtk::run::run_config_tests` /
/// `win::run::tests`.
#[cfg(test)]
mod run_config_tests {
    use super::*;

    #[test]
    fn new_sets_the_title() {
        let config = RunConfig::new("kubeui");
        assert_eq!(config.title, "kubeui");
    }

    #[test]
    fn new_accepts_owned_and_borrowed_strings() {
        assert_eq!(RunConfig::new("borrowed").title, "borrowed");
        assert_eq!(RunConfig::new(String::from("owned")).title, "owned");
    }

    #[test]
    fn new_defaults_client_side_titlebar_to_false() {
        // Every pre-existing `RunConfig::new(title)` call site
        // (including `shell_runner::run_with_shell` before it started
        // threading `ShellConfig::client_side_titlebar` through) must keep
        // getting today's style mask, not silently opt into the new one.
        assert!(!RunConfig::new("kubeui").client_side_titlebar);
    }

    #[test]
    fn new_and_default_set_single_instance_to_false() {
        assert!(
            !RunConfig::new("kubeui").single_instance,
            "single-instance forwarding defaults off — see RunConfig::single_instance's doc"
        );
        assert!(!RunConfig::default().single_instance);
    }

    /// `with_single_instance(true)` is how an app opts into the
    /// Unix-domain-socket single-instance forwarding
    /// [`RunConfig::single_instance`]'s doc describes.
    #[test]
    fn with_single_instance_overrides_the_default() {
        let config = RunConfig::new("kubeui").with_single_instance(true);
        assert!(config.single_instance);
    }

    #[test]
    fn with_client_side_titlebar_sets_the_flag() {
        let config = RunConfig::new("kubeui").with_client_side_titlebar(true);
        assert!(config.client_side_titlebar);
    }

    /// A fresh `RunConfig` sets no app icon — every existing
    /// consumer keeps the pre-#1142 behaviour (no
    /// `setApplicationIconImage` call at all).
    #[test]
    fn new_and_default_set_no_app_icon() {
        assert_eq!(RunConfig::new("kubeui").app_icon, None);
        assert_eq!(RunConfig::default().app_icon, None);
    }

    /// `with_app_icon` stores the source verbatim for
    /// `run_with`'s AppKit-bootstrap call site to decode via
    /// `macos::tray::decode_ns_image`.
    #[test]
    fn with_app_icon_sets_the_source() {
        let config = RunConfig::new("kubeui").with_app_icon(ImageSource::Bytes(vec![0xde, 0xad]));
        assert_eq!(config.app_icon, Some(ImageSource::Bytes(vec![0xde, 0xad])));
    }

    #[test]
    fn default_matches_runs_previously_hardcoded_title() {
        // `run(app)` used to always show a `"quadraui (macos)"` window
        // title; `RunConfig::default()` must reproduce that exact value
        // so `run(app)` staying `run_with(app, RunConfig::default())`
        // doesn't change existing behaviour.
        assert_eq!(RunConfig::default().title, "quadraui (macos)");
    }

    /// Before quadraui#933, `run_with`'s window-creation call site
    /// handed AppKit the literal `"quadraui (macos)"` no matter what the
    /// caller configured. This pins `window_title` — the pure function
    /// that call site now delegates to — to `config.title`, so a future
    /// edit that goes back to hardcoding the string at that call site
    /// (bypassing this function, or reintroducing a literal inside it)
    /// fails here instead of only being discoverable by running a real app.
    #[test]
    fn window_title_comes_from_config_not_a_literal() {
        let config = RunConfig::new("vimcode");
        assert_eq!(window_title(&config), "vimcode");
        assert_ne!(
            window_title(&config),
            "quadraui (macos)",
            "a custom RunConfig title must not fall back to the generic default"
        );
    }

    /// With `client_side_titlebar` unset, the style mask
    /// [`window_style_mask`] returns must stay byte-identical to what
    /// `run_with`'s call site hardcoded before — exactly
    /// `Titled | Closable | Resizable | Miniaturizable`, no
    /// `FullSizeContentView` bit.
    #[test]
    fn style_mask_unset_matches_pre_947_hardcoded_mask() {
        let config = RunConfig::new("kubeui");
        let expected = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::Miniaturizable;
        assert_eq!(window_style_mask(&config), expected);
        assert!(!window_style_mask(&config).contains(NSWindowStyleMask::FullSizeContentView));
    }

    /// `client_side_titlebar` ORs in `FullSizeContentView` on top of
    /// the base mask — it must not drop `Titled`/`Closable`/
    /// `Resizable`/`Miniaturizable`, since dropping `Titled` in particular
    /// would take the native traffic lights away entirely.
    #[test]
    fn style_mask_set_adds_full_size_content_view_without_losing_the_rest() {
        let config = RunConfig::new("kubeui").with_client_side_titlebar(true);
        let mask = window_style_mask(&config);
        assert!(mask.contains(NSWindowStyleMask::FullSizeContentView));
        assert!(mask.contains(NSWindowStyleMask::Titled));
        assert!(mask.contains(NSWindowStyleMask::Closable));
        assert!(mask.contains(NSWindowStyleMask::Resizable));
        assert!(mask.contains(NSWindowStyleMask::Miniaturizable));
    }

    #[test]
    fn initial_size_defaults_to_unset_and_ignores_a_zero_dimension() {
        assert_eq!(RunConfig::default().initial_size, None);
        assert_eq!(
            RunConfig::new("t")
                .with_initial_size(1200, 800)
                .initial_size,
            Some((1200, 800))
        );
        assert_eq!(
            RunConfig::new("t").with_initial_size(0, 800).initial_size,
            None
        );
    }
}

/// Coverage for [`RunConfig::single_instance`]'s state machine.
///
/// Exercises [`single_instance_identity`], [`single_instance_socket_path`],
/// and [`claim_single_instance`] — all three are plain
/// `std::os::unix::net` + filesystem logic with no AppKit/
/// `NSApplication` dependency, unlike `spawn_single_instance_listener`
/// (which needs a live main thread to hand `dispatch2::MainThreadBound`
/// and is exercised by the operator-run smoke tier instead, same
/// posture as `run_config_tests`'s doc for the AppKit-only half of
/// `RunConfig`).
#[cfg(test)]
mod single_instance_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A title unique to this process and this call, so parallel test
    /// threads — and a second `cargo test` invocation running at the
    /// same time on the same machine — never fight over the same
    /// socket path under `std::env::temp_dir()`.
    fn unique_title(case: &str) -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        format!(
            "quadraui-single-instance-test-{case}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        )
    }

    #[test]
    fn identity_is_deterministic_and_title_scoped() {
        assert_eq!(
            single_instance_identity("same"),
            single_instance_identity("same")
        );
        assert_ne!(
            single_instance_identity("one"),
            single_instance_identity("other")
        );
    }

    #[test]
    fn socket_path_is_scoped_by_title_under_temp_dir() {
        let a = single_instance_socket_path("a");
        let b = single_instance_socket_path("b");
        assert_ne!(a, b, "different titles must not collide on one socket");
        assert!(
            a.starts_with(std::env::temp_dir()),
            "socket path must live under the process-wide temp dir, \
             not a per-bundle location neither launch can agree on"
        );
        assert_eq!(a.extension().and_then(|e| e.to_str()), Some("sock"));
    }

    /// The full `claim_single_instance` state machine end to end: a
    /// first claim becomes primary; a second claim against that still-
    /// live primary forwards instead of stealing the socket; and once
    /// the primary disappears without unlinking its socket file (the
    /// same state a crashed/`SIGKILL`ed process leaves behind), a third
    /// claim detects the stale file, recovers it, and becomes primary
    /// itself.
    #[test]
    fn claim_single_instance_forwards_then_recovers_a_stale_socket() {
        let title = unique_title("claim");
        let path = single_instance_socket_path(&title);

        let listener = match claim_single_instance(&title) {
            SingleInstanceClaim::Primary(Some(listener)) => listener,
            SingleInstanceClaim::Primary(None) => {
                panic!("first claim on a fresh title must bind cleanly")
            }
            SingleInstanceClaim::Forwarded => {
                panic!("first claim on a fresh title has nothing to forward to")
            }
        };

        match claim_single_instance(&title) {
            SingleInstanceClaim::Forwarded => {}
            SingleInstanceClaim::Primary(_) => {
                panic!("a second claim against a still-live primary must forward, not steal it")
            }
        }

        // Drop the primary without unlinking its socket file — the
        // same state a crashed/`SIGKILL`ed process leaves behind; the
        // file lingers on disk even though nothing is listening on it
        // anymore.
        drop(listener);

        match claim_single_instance(&title) {
            SingleInstanceClaim::Primary(Some(_)) => {}
            SingleInstanceClaim::Primary(None) => {
                panic!("stale-socket recovery must successfully rebind, not fail open")
            }
            SingleInstanceClaim::Forwarded => {
                panic!("a stale socket file must not be mistaken for a live primary")
            }
        }

        let _ = std::fs::remove_file(&path);
    }
}

/// Headless coverage for [`fill_frame_background`] — the
/// whole-frame backdrop `QuadraView::draw_rect` paints before delegating
/// to the app's own render closure. Uses
/// [`super::headless::BitmapSurface`] rather than a live `NSView`, so it
/// exercises the exact FFI call `drawRect:` makes with no window/display
/// dependency (see this file's module doc + `headless.rs`'s doc for why
/// that pairing works).
#[cfg(test)]
mod background_fill_tests {
    use super::*;
    use crate::macos::headless::BitmapSurface;
    use crate::types::Color;

    /// A light theme's background must show through verbatim — this is
    /// the exact regression #1179 reports: pre-fix, this pixel would be
    /// `#1F1F24` (31, 31, 36) regardless of the theme, because the fill
    /// colour was a hard-coded literal instead of the theme background.
    #[test]
    fn fill_frame_background_paints_the_given_background_not_a_fixed_dark_literal() {
        const W: u32 = 120;
        const H: u32 = 80;
        // vscode-light-like background — nothing close to #1F1F24.
        let light_bg = Color::rgb(236, 236, 236);

        let surface = BitmapSurface::new(W, H);
        let rect = CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(W as f64, H as f64));
        // SAFETY: `surface.context_ptr()` is a valid bitmap context for
        // the surface's lifetime, borrowed only for this call.
        unsafe {
            fill_frame_background(surface.context_ptr(), rect, light_bg);
        }

        // Sample points across the window: traffic-light inset (top-left),
        // breadcrumb/status-bar gap, and scrollbar gutter — verifying every
        // unpainted pixel uses the correct background color.
        for (x, y, label) in [
            (10, 10, "traffic-light inset"),
            (5, H - 3, "breadcrumb/status-bar gap"),
            (W - 5, H / 2, "scrollbar gutter"),
        ] {
            let (r, g, b, _a) = surface.pixel(x, y);
            assert_eq!(
                (r, g, b),
                (light_bg.r, light_bg.g, light_bg.b),
                "{label} pixel ({x}, {y}) must show the theme background {light_bg:?}, \
                 not a hard-coded dark literal: got ({r}, {g}, {b})"
            );
        }
    }
}

/// macOS event-dispatch logic: the [`window_should_close_for_reaction`]
/// and [`terminate_reply_for_reaction`] functions decide whether to permit
/// window close or app termination based on the reaction; [`ExitGate`]
/// ensures a double-dispatch guard prevents redundant termination when both
/// a traffic-light close and `Reaction::Exit` arrive. These are pulled out
/// as pure functions (same pattern as [`window_title`]/[`window_style_mask`])
/// so the decision logic has unit coverage without needing a live
/// `NSWindow`/`NSView` pair or real `NSApplication`. `dispatch_event`
/// delivers `UiEvent::WindowClose` the same way [`super::testing::MacDriver::dispatch`]
/// does, proving the event reaches `app.handle` unrewritten before veto logic
/// runs. [`ExitGate::terminate_reply`] takes the dispatch as a closure so
/// tests can assert the app is not called again rather than only that its
/// answer was ignored.
#[cfg(test)]
mod window_close_tests {
    use super::*;

    #[test]
    fn only_exit_permits_the_window_to_close() {
        assert!(window_should_close_for_reaction(Reaction::Exit));
        assert!(!window_should_close_for_reaction(Reaction::Continue));
        assert!(!window_should_close_for_reaction(Reaction::Redraw));
        assert!(!window_should_close_for_reaction(Reaction::RedrawAfter(
            std::time::Duration::from_millis(50)
        )));
    }

    #[test]
    fn only_exit_answers_terminate_now() {
        assert_eq!(
            terminate_reply_for_reaction(Reaction::Exit),
            NSApplicationTerminateReply::TerminateNow
        );
        assert_eq!(
            terminate_reply_for_reaction(Reaction::Continue),
            NSApplicationTerminateReply::TerminateCancel
        );
        assert_eq!(
            terminate_reply_for_reaction(Reaction::Redraw),
            NSApplicationTerminateReply::TerminateCancel
        );
        assert_eq!(
            terminate_reply_for_reaction(Reaction::RedrawAfter(std::time::Duration::from_millis(
                50
            ))),
            NSApplicationTerminateReply::TerminateCancel
        );
    }

    struct RecordingApp {
        events: Vec<UiEvent>,
        reaction: Reaction,
    }

    impl RecordingApp {
        /// `reaction` is what every `handle` call answers with — the
        /// tests below only care about the one `WindowClose` dispatch
        /// each drives, so a single fixed reaction (rather than a
        /// per-event script) keeps each test's setup to one line.
        fn new(reaction: Reaction) -> Self {
            Self {
                events: Vec::new(),
                reaction,
            }
        }
    }

    impl AppLogic for RecordingApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.events.push(event);
            self.reaction
        }
    }

    fn dispatch(ev: UiEvent, backend: &mut MacBackend, app: &mut RecordingApp) -> EventOutcome {
        let caret_visible = backend.caret_visible_handle();
        let caret_pause = backend.caret_blink_pause_handle();
        dispatch_event(ev, backend, app, &caret_visible, &caret_pause)
    }

    /// `WindowClose` doesn't match any of `dispatch_event`'s special-cased
    /// arms (`MouseDown`/`MouseMoved`/`MouseUp`), so it must fall all the
    /// way through to the shared `runtime::preprocess_event` → `app.handle`
    /// unrewritten — not silently dropped, and not folded into some other
    /// event the way a double-click gets folded.
    #[test]
    fn window_close_reaches_the_app_unrewritten() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::new(Reaction::Continue);
        let _ = dispatch(UiEvent::WindowClose, &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![UiEvent::WindowClose],
            "WindowClose must reach app.handle unchanged, matching gtk::run::dispatch_event/ \
             win::run::dispatch_event"
        );
    }

    /// The default reaction an app with no `WindowClose` opinion returns
    /// (`Reaction::Continue`, from its catch-all match arm) must produce
    /// `EventOutcome::Continue` — the implicit veto every other backend
    /// applies too (see `window_should_close_for_reaction`'s doc).
    #[test]
    fn unhandled_window_close_does_not_exit() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::new(Reaction::Continue);
        let outcome = dispatch(UiEvent::WindowClose, &mut backend, &mut app);
        assert_eq!(outcome, EventOutcome::Continue);
    }

    /// An app that explicitly returns `Reaction::Exit` from its
    /// `WindowClose` handler — the only way `window_should_close_for_reaction`/
    /// `terminate_reply_for_reaction` let the window/process actually
    /// close — must see that reaction survive the round trip through
    /// `dispatch_event` as `EventOutcome::Exit`.
    #[test]
    fn exit_reaction_survives_the_round_trip() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::new(Reaction::Exit);
        let outcome = dispatch(UiEvent::WindowClose, &mut backend, &mut app);
        assert_eq!(outcome, EventOutcome::Exit);
    }

    /// Counts how many times `ExitGate::terminate_reply`'s dispatch
    /// closure actually ran, standing in for `app.handle(WindowClose)`.
    /// A count of 0 is the assertion that matters for the guarded routes:
    /// the app is never *asked* a second time, not merely that its answer
    /// was thrown away.
    struct DispatchCounter {
        calls: Cell<usize>,
        reaction: Reaction,
    }

    impl DispatchCounter {
        fn new(reaction: Reaction) -> Self {
            Self {
                calls: Cell::new(0),
                reaction,
            }
        }

        fn dispatch(&self) -> Reaction {
            self.calls.set(self.calls.get() + 1);
            self.reaction
        }
    }

    /// Route 2 of [`ExitGate`]'s table: `windowShouldClose:`
    /// (`evaluate_window_should_close`) resolved the close to
    /// `Reaction::Exit`, AppKit's last-window-closed follow-up then
    /// reaches `applicationShouldTerminate:`. The app must not be asked
    /// again, and the process must still be allowed to exit.
    #[test]
    fn resolved_window_close_tells_terminate_to_skip_a_second_dispatch() {
        let gate = ExitGate::default();
        assert!(
            !gate.exit_already_granted(),
            "a fresh app lifetime must not start with the gate already marked"
        );

        // Mirrors `evaluate_window_should_close`'s own body: only a
        // reaction that permits the close (`Reaction::Exit`) marks it.
        if window_should_close_for_reaction(Reaction::Exit) {
            gate.note_exit_granted();
        }

        let counter = DispatchCounter::new(Reaction::Continue);
        assert_eq!(
            gate.terminate_reply(|| counter.dispatch()),
            NSApplicationTerminateReply::TerminateNow,
            "the close was already granted — the follow-up must not veto it"
        );
        assert_eq!(
            counter.calls.get(),
            0,
            "applicationShouldTerminate: must not re-dispatch WindowClose once \
             windowShouldClose: already resolved this close to Exit"
        );
    }

    /// Route 3 of [`ExitGate`]'s table, and the review-blocking one: an
    /// app-driven `Reaction::Exit` from an *ordinary* event (the
    /// `Key::Char('q') => Reaction::Exit` idiom in nearly every
    /// `examples/common/*.rs`, which has no `WindowClose` arm at all)
    /// funnels through `runtime::apply_outcome` → `request_exit` →
    /// `[NSApp terminate:]`, and `terminate:` always asks
    /// `applicationShouldTerminate:` first.
    ///
    /// Unguarded, that hook would dispatch a synthetic
    /// `UiEvent::WindowClose` the user never triggered, the example's
    /// catch-all would answer `Reaction::Continue`, and
    /// `terminate_reply_for_reaction` would turn that into
    /// `TerminateCancel` — the app silently failing to quit on `q`.
    ///
    /// `ExitTestSink` mirrors `QuadraView`'s real `ReactionSink::request_exit`
    /// with its one untestable line removed: the `[NSApp terminate:]` call
    /// needs a live `NSApplication` (see this module's doc). The
    /// `apply_outcome` leg in front of it is the real shared routing, so
    /// this covers `Reaction::Exit` → `request_exit` → gate → reply.
    #[test]
    fn app_driven_exit_does_not_resurface_as_a_synthetic_window_close() {
        struct ExitTestSink {
            gate: Rc<ExitGate>,
        }

        impl ReactionSink for ExitTestSink {
            fn request_redraw(&self) {}
            fn request_exit(&self) {
                // The line under test, verbatim from `QuadraView`.
                self.gate.note_exit_granted();
            }
            fn request_frame_in(&self, _delay: std::time::Duration) {}
        }

        let gate = Rc::new(ExitGate::default());
        let sink = ExitTestSink { gate: gate.clone() };

        // `q` pressed: the app's handler returned `Reaction::Exit`.
        runtime::apply_outcome(Reaction::Exit, &sink);

        // AppKit now calls `applicationShouldTerminate:` on the way out.
        // The example has no `WindowClose` arm, so a re-dispatch would
        // answer `Continue` → `TerminateCancel` and cancel the quit.
        let counter = DispatchCounter::new(Reaction::Continue);
        assert_eq!(
            gate.terminate_reply(|| counter.dispatch()),
            NSApplicationTerminateReply::TerminateNow,
            "an app that already returned Reaction::Exit must actually quit, not \
             be vetoed by a synthetic WindowClose its catch-all answers Continue to"
        );
        assert_eq!(
            counter.calls.get(),
            0,
            "no synthetic WindowClose may be dispatched for an event the user never \
             triggered — an app that *does* handle WindowClose would otherwise run \
             its unsaved-changes guard a second, spurious time"
        );
    }

    /// The inverse of the first route: a veto (anything but
    /// `Reaction::Exit`) must never mark the gate, because the window
    /// stays open — there is no last-window termination follow-up to
    /// guard against, and a later, independent Cmd-Q must still get its
    /// own fresh `UiEvent::WindowClose` dispatch.
    #[test]
    fn vetoed_window_close_leaves_terminate_dispatching_fresh() {
        let gate = ExitGate::default();
        for reaction in [
            Reaction::Continue,
            Reaction::Redraw,
            Reaction::RedrawAfter(std::time::Duration::from_millis(50)),
        ] {
            if window_should_close_for_reaction(reaction) {
                gate.note_exit_granted();
            }
        }
        assert!(
            !gate.exit_already_granted(),
            "a vetoed windowShouldClose: must not suppress a later, \
             independent applicationShouldTerminate: dispatch"
        );

        let counter = DispatchCounter::new(Reaction::Continue);
        assert_eq!(
            gate.terminate_reply(|| counter.dispatch()),
            NSApplicationTerminateReply::TerminateCancel
        );
        assert_eq!(counter.calls.get(), 1, "the app must be asked afresh");
    }

    /// Route 1 — a standalone Cmd-Q / menu-Quit request is preceded by
    /// neither `windowShouldClose:` nor `request_exit` (see
    /// `should_terminate`'s doc), so the gate is unmarked and the app is
    /// asked for real. `Reaction::Exit` from that fresh dispatch lets the
    /// process go.
    #[test]
    fn cmd_q_with_no_prior_grant_dispatches_fresh() {
        let gate = ExitGate::default();
        let counter = DispatchCounter::new(Reaction::Exit);
        assert_eq!(
            gate.terminate_reply(|| counter.dispatch()),
            NSApplicationTerminateReply::TerminateNow
        );
        assert_eq!(
            counter.calls.get(),
            1,
            "Cmd-Q must reach the app's WindowClose handler — that's the hole #951 exists to close"
        );
    }

    /// A fresh Cmd-Q whose handler vetoes (no explicit `Exit`) must keep
    /// the process alive *and* must not leave the gate marked, so a
    /// second Cmd-Q is still asked properly rather than silently granted.
    #[test]
    fn a_vetoed_cmd_q_does_not_grant_a_later_one() {
        let gate = ExitGate::default();
        let first = DispatchCounter::new(Reaction::Continue);
        assert_eq!(
            gate.terminate_reply(|| first.dispatch()),
            NSApplicationTerminateReply::TerminateCancel
        );

        let second = DispatchCounter::new(Reaction::Continue);
        assert_eq!(
            gate.terminate_reply(|| second.dispatch()),
            NSApplicationTerminateReply::TerminateCancel
        );
        assert_eq!(
            second.calls.get(),
            1,
            "each fresh Cmd-Q gets its own dispatch — a veto never marks the gate"
        );
    }
}

/// Coverage for `dispatch_event`'s `MouseDown`/`MouseMoved`/`MouseUp`
/// text-selection routing plus its Ctrl-C/Ctrl-A/`TextSelectionChanged`
/// pre-processing. None of this needs a live `CGContext` or running
/// `NSApplication` — the state machine and `dispatch_event` are plain Rust
/// logic once a `MacBackend` exists. `MacBackend::new()`'s default metrics
/// (16.0 line height, 8.0 char width) match other backends exactly, so the
/// same pixel math applies unchanged.
#[cfg(test)]
mod text_selection_dispatch_tests {
    use super::*;
    use crate::dispatch::TextRegion;
    use crate::event::Point;
    use crate::types::WidgetId;
    use crate::{ButtonMask, Key, Modifiers, MouseButton, UiEvent};

    #[derive(Default)]
    struct RecordingApp {
        events: Vec<UiEvent>,
    }

    impl AppLogic for RecordingApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.events.push(event);
            Reaction::Continue
        }
    }

    fn region(id: &str, x: f32, y: f32, w: f32, h: f32, lines: &[&str]) -> TextRegion {
        TextRegion {
            id: WidgetId::new(id),
            bounds: crate::event::Rect::new(x, y, w, h),
            lines: lines.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn ctrl_char(c: char) -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Char(c),
            modifiers: Modifiers {
                ctrl: true,
                shift: false,
                alt: false,
                cmd: false,
            },
            repeat: false,
        }
    }

    /// Drive `dispatch_event` with a fresh caret-blink handle pair each
    /// call — the tests here don't care about caret-blink state, only
    /// about the text-selection pre-processing, so a scratch pair per
    /// call keeps each test's call sites terse (mirrors `MacDriver::dispatch`,
    /// which does the same thing against the live backend's own handles).
    fn dispatch(ev: UiEvent, backend: &mut MacBackend, app: &mut RecordingApp) -> EventOutcome {
        let caret_visible = backend.caret_visible_handle();
        let caret_pause = backend.caret_blink_pause_handle();
        dispatch_event(ev, backend, app, &caret_visible, &caret_pause)
    }

    /// End-to-end round trip: click-drag across a registered `TextRegion`,
    /// then Ctrl-C — the sequence for text selection and copy.
    #[test]
    fn drag_select_then_ctrl_c_copies_the_selection() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::default();
        backend.register_text_region(region("body", 0.0, 0.0, 88.0, 16.0, &["hello world"]));

        // Press inside the region (row 0, col 0).
        let outcome = dispatch(
            UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(0.0, 4.0),
                modifiers: Modifiers::default(),
            },
            &mut backend,
            &mut app,
        );
        assert!(matches!(
            outcome,
            EventOutcome::Continue | EventOutcome::Redraw
        ));

        // Drag to the far right of the region (row 0, col 11 — "hello world" in full).
        let outcome = dispatch(
            UiEvent::MouseMoved {
                position: Point::new(88.0, 4.0),
                buttons: ButtonMask {
                    left: true,
                    ..ButtonMask::default()
                },
            },
            &mut backend,
            &mut app,
        );
        assert!(
            matches!(outcome, EventOutcome::Redraw),
            "a TextSelectionChanged event must force a redraw"
        );
        assert!(
            backend.active_text_selection().is_some(),
            "dragging across a registered TextRegion must produce an active selection"
        );

        // Release — ends the drag, does not clear the selection.
        let _ = dispatch(
            UiEvent::MouseUp {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(88.0, 4.0),
            },
            &mut backend,
            &mut app,
        );
        assert!(
            backend.active_text_selection().is_some(),
            "MouseUp must not clear the finalised selection"
        );

        // Ctrl-C copies it, clears it, and delivers TextCopied.
        let outcome = dispatch(ctrl_char('c'), &mut backend, &mut app);
        assert!(matches!(
            outcome,
            EventOutcome::Redraw | EventOutcome::Continue
        ));
        assert!(
            backend.active_text_selection().is_none(),
            "Ctrl-C must clear the selection after copying it"
        );
        assert!(
            app.events
                .iter()
                .any(|e| matches!(e, UiEvent::TextCopied(text) if text == "hello world")),
            "Ctrl-C over a full-region selection must deliver TextCopied(\"hello world\"); \
             got {:?}",
            app.events
        );
    }

    #[test]
    fn ctrl_c_without_a_selection_falls_through_to_the_app() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::default();
        let ev = ctrl_char('c');
        let _ = dispatch(ev.clone(), &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![ev],
            "Ctrl-C with no active selection must fall through to app.handle unchanged, \
             matching gtk::run::dispatch_event/win::run::dispatch_event"
        );
    }

    #[test]
    fn ctrl_a_selects_the_sole_registered_region() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::default();
        backend.register_text_region(region("body", 0.0, 0.0, 40.0, 16.0, &["hi"]));
        let outcome = dispatch(ctrl_char('a'), &mut backend, &mut app);
        assert!(matches!(outcome, EventOutcome::Redraw));
        assert!(
            backend.active_text_selection().is_some(),
            "Ctrl-A must select the sole registered TextRegion"
        );
        assert!(
            app.events.is_empty(),
            "a recognised Ctrl-A must not also forward the raw KeyPressed to the app"
        );
    }

    #[test]
    fn ctrl_a_with_no_regions_falls_through_to_the_app() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::default();
        let ev = ctrl_char('a');
        let _ = dispatch(ev.clone(), &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![ev],
            "Ctrl-A with no registered TextRegion must fall through to app.handle unchanged"
        );
    }

    #[test]
    fn mouse_down_clears_the_displayed_selection() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::default();
        backend.set_active_text_selection(
            WidgetId::new("r"),
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
        );
        assert!(backend.active_text_selection().is_some());
        let ev = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(0.0, 0.0),
            modifiers: Modifiers::default(),
        };
        let _ = dispatch(ev, &mut backend, &mut app);
        assert!(
            backend.active_text_selection().is_none(),
            "a MouseDown reaching dispatch_event must clear the displayed selection"
        );
    }

    #[test]
    fn text_selection_changed_updates_active_selection_and_forces_redraw() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::default();
        backend.register_text_region(region("body", 0.0, 0.0, 40.0, 16.0, &["hi there"]));
        let ev = UiEvent::TextSelectionChanged {
            region: WidgetId::new("body"),
            anchor: Point::new(0.0, 0.0),
            focus: Point::new(40.0, 0.0),
        };
        let outcome = dispatch(ev, &mut backend, &mut app);
        assert!(matches!(outcome, EventOutcome::Redraw));
        assert!(backend.active_text_selection().is_some());
    }

    /// Before this, `macos::run::dispatch_event` had no
    /// middle-click step at all — only GTK read the PRIMARY selection.
    /// `MacClipboard` never overrides
    /// [`crate::backend::Clipboard::read_primary_selection`] (macOS has
    /// no PRIMARY-selection concept), so the shared `preprocess_event`
    /// step this backend now runs via `dispatch_event`'s `MouseDown`
    /// routing is always the "nothing to paste" branch — the click must
    /// still reach the app as an ordinary `MouseDown`, matching
    /// `gtk::run`/`win::run`'s identical fallthrough.
    #[test]
    fn middle_click_falls_through_to_the_app_no_primary_selection_on_macos() {
        let mut backend = MacBackend::new();
        let mut app = RecordingApp::default();
        let ev = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Middle,
            position: Point::new(5.0, 5.0),
            modifiers: Modifiers::default(),
        };
        let _ = dispatch(ev, &mut backend, &mut app);
        assert!(
            app.events.iter().any(|e| matches!(
                e,
                UiEvent::MouseDown {
                    button: MouseButton::Middle,
                    ..
                }
            )),
            "middle-click must fall through to app.handle as an ordinary MouseDown when \
             there is no PRIMARY selection to paste, got {:?}",
            app.events
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts every call the closures forward, so a test can prove a
    /// contended call never reached the app.
    #[derive(Default)]
    struct CountingApp {
        calls: Rc<Cell<usize>>,
    }

    impl AppLogic for CountingApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn Backend, _area: ()) {
            self.calls.set(self.calls.get() + 1);
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.calls.set(self.calls.get() + 1);
            Reaction::Redraw
        }

        fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
            self.calls.set(self.calls.get() + 1);
            Reaction::Redraw
        }
    }

    type Fixture = (
        Rc<RefCell<CountingApp>>,
        Rc<RefCell<MacBackend>>,
        (PaintFn, HandleFn, TickFn),
    );

    fn closures() -> Fixture {
        let app = Rc::new(RefCell::new(CountingApp::default()));
        let backend = Rc::new(RefCell::new(MacBackend::new()));
        let (visible, pause) = {
            let b = backend.borrow();
            (b.caret_visible_handle(), b.caret_blink_pause_handle())
        };
        let trio = app_closures(app.clone(), backend.clone(), visible, pause);
        (app, backend, trio)
    }

    /// vimcode#2206: `tick` showed an `NSAlert`, whose nested run loop
    /// repainted the window while `tick` still held `backend` mutably —
    /// `paint`'s `borrow_mut` panicked. Every closure must skip instead.
    #[test]
    fn closures_skip_while_backend_is_held_by_an_outer_tick() {
        let (app, backend, (paint, handle, tick)) = closures();
        let calls = app.borrow().calls.clone();
        let _outer = backend.borrow_mut();

        // The contended path returns before touching the context.
        assert!(!paint(Viewport::default(), std::ptr::null_mut()));
        assert_eq!(tick(), Reaction::Continue);
        assert_eq!(handle(UiEvent::WindowClose), Reaction::Continue);
        assert_eq!(calls.get(), 0, "no contended call may reach the app");
    }

    /// Same, with only `app` held — `backend` is free, so this proves the
    /// closures don't take `backend` and then panic on `app`.
    #[test]
    fn closures_skip_while_app_is_held_by_an_outer_tick() {
        let (app, _backend, (paint, handle, tick)) = closures();
        let calls = app.borrow().calls.clone();
        let _outer = app.borrow_mut();

        assert!(!paint(Viewport::default(), std::ptr::null_mut()));
        assert_eq!(tick(), Reaction::Continue);
        assert_eq!(handle(UiEvent::WindowClose), Reaction::Continue);
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn uncontended_tick_reaches_the_app() {
        let (app, _backend, (_paint, _handle, tick)) = closures();
        assert_eq!(tick(), Reaction::Redraw);
        assert_eq!(app.borrow().calls.get(), 1);
    }
}

#[cfg(test)]
mod drag_out_source_tests {
    use super::*;

    #[test]
    fn a_drag_out_copies_to_other_apps_and_offers_nothing_back_inside() {
        assert_eq!(
            drag_out_operation(NSDraggingContext::OutsideApplication),
            NSDragOperation::Copy
        );
        assert_eq!(
            drag_out_operation(NSDraggingContext::WithinApplication),
            NSDragOperation::None
        );
    }

    #[test]
    fn drag_item_frames_centre_on_the_pointer_and_stack_down_right() {
        let first = drag_item_frame(100.0, 50.0, 0);
        assert_eq!(first.size, NSSize::new(DRAG_ITEM_SIZE, DRAG_ITEM_SIZE));
        assert_eq!(
            first.origin,
            NSPoint::new(100.0 - DRAG_ITEM_SIZE / 2.0, 50.0 - DRAG_ITEM_SIZE / 2.0)
        );
        let second = drag_item_frame(100.0, 50.0, 1);
        assert!(second.origin.x > first.origin.x && second.origin.y > first.origin.y);
    }
}
