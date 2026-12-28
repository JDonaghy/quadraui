//! Win-GUI runner: Win32 message loop driving an [`AppLogic`] impl.
//!
//! The runner creates a Win32 window (`RegisterClassEx` + `CreateWindowEx`),
//! initialises a Direct2D render target via [`WinBackend::attach_surface`],
//! enters the message loop, and translates window-lifecycle `WM_*`
//! messages → [`UiEvent`] → `app.handle()`, redrawing via `app.render()`
//! on `WM_PAINT`.
//!
//! Mirrors `quadraui::gtk::run` and `quadraui::tui::run` — consumers
//! call `quadraui::win::run(MyApp::new())` and the same `AppLogic`
//! impl drives every backend. [`run_with`] takes a [`RunConfig`] for the
//! one value a `ShellConfig`-driven consumer needs that [`run`] hardcodes
//! (the window title) — see `win::shell_runner::run_with_shell`,
//! mirroring `gtk::run::RunConfig`.
//!
//! # Window chrome: standard frame, not CSD — `desktop::WindowDragArm` N/A
//!
//! `create_window` creates its window with `WS_OVERLAPPEDWINDOW` (below) —
//! the standard Windows title bar, system menu, and non-client resize
//! border, not a client-side-decorated one quadraui paints itself.
//! Title-bar drag-to-move and edge-resize are therefore already handled
//! entirely by Windows' own non-client (`WM_NC*`) message processing
//! before this `wndproc` ever sees them, the same way GTK's `gtk4::
//! WindowHandle`/edge-resize gesture needs [`crate::desktop::WindowDragArm`]
//! specifically *because* GTK's `DrawingArea`-filled window has no native
//! frame to delegate to. #702's audit considered adopting
//! `WindowDragArm` here and concluded it doesn't apply for exactly this
//! reason — see that type's doc comment for the fuller rationale. This
//! is a deliberate "not applicable", not an unfinished gap: adopt it only
//! if a future issue gives `win::run` a custom (CSD-style) frame.
//!
//! # Scope
//!
//! Issue #19 landed the window + render-target *bootstrap* and exactly
//! the three window-lifecycle events the message loop itself needs to
//! stay alive and responsive: `WM_SIZE` → [`UiEvent::WindowResized`],
//! `WM_DPICHANGED` → [`UiEvent::DpiChanged`], `WM_CLOSE` →
//! [`UiEvent::WindowClose`]. Issue #20 adds the rest of the input table
//! this `wndproc` dispatches: mouse buttons/motion/wheel, `WM_KEYDOWN` +
//! `WM_CHAR`, and focus — decoded by [`super::msg`], translated by
//! [`super::events`]. Issue #743 adds `WM_SYSKEYDOWN` + `WM_SYSCHAR` (the
//! Alt-held twins of `WM_KEYDOWN`/`WM_CHAR` — Alt+F4, menu mnemonics,
//! app-registered Alt accelerators), reusing the exact same translators —
//! see the `WM_SYSKEYDOWN`/`WM_SYSCHAR` arms below for the Alt+F4
//! dispatch-vs-`DefWindowProcW` decision. `WM_KEYUP`/`WM_SYSKEYUP` and the
//! double-click family remain unhandled (no quadraui `UiEvent` counterpart
//! exists yet for the former pair; see `super::events`' module docs for
//! the latter).
//!
//! # Dispatch model: direct, not `poll_events`/`wait_events`
//!
//! A Win32 message loop is callback-driven (`DispatchMessageW` calls
//! `WndProc` synchronously), not poll-driven like the TUI runner's
//! `wait_events(timeout)`. This mirrors the GTK runner: GTK's live
//! signal handlers call `dispatch_event`/`app.handle` directly from
//! each signal callback rather than routing through
//! `Backend::poll_events` (see `gtk::run`'s module docs, "single-DA
//! model"); `Backend::poll_events`/`wait_events` exist as a
//! forward-compat seam for future headless-driver parity, not as this
//! runner's hot path.
//!
//! quadraui#806 gave `WinBackend::poll_events`/`wait_events` a real
//! `docs/BACKEND.md` queue-adapter implementation — draining
//! `WinBackend::events`, non-panicking — instead of the `todo!()` stubs
//! that made any polling caller (a headless driver, quadraui#785's
//! shared `DriverCore`, quadraweb) crash. This `wndproc` still does not
//! feed that queue: it keeps calling [`dispatch_event`]/`app.handle`
//! directly per message, same as before, and the two paths are mutually
//! exclusive today (nothing both runs a live window through this
//! function *and* polls the same `WinBackend` for events). Wiring
//! `wndproc` to also push translated events onto `WinBackend::events`
//! (`events_handle`/`push_event`) so a future consumer can observe the
//! live pump through the adapter — the way `docs/BACKEND.md` describes
//! GTK's signal handlers eventually doing — is follow-up work, not
//! required to stop the panic this issue was filed for.
//!
//! # Per-window state without closures
//!
//! `WndProc` must be a plain `extern "system" fn` — it cannot capture
//! `app`/`backend` as a closure. `WindowState` (wrapping `RunState` in a
//! `RefCell`, alongside a reentrancy-guard counter — see "Reentrancy
//! guard" below) is heap-allocated once via `Box::into_raw` *before*
//! `CreateWindowExW` runs, and its address is
//! threaded through as `CreateWindowExW`'s last parameter
//! (`lpCreateParams`), which Windows hands back inside `WM_NCCREATE`'s
//! `CREATESTRUCTW`. `wndproc::<A>` stashes that pointer in
//! `GWLP_USERDATA` on `WM_NCCREATE` and reads it back on every
//! subsequent message — the same raw-pointer-in-`GWLP_USERDATA` pattern
//! every Win32 Rust binding uses, since the OS API predates closures by
//! three decades.
//!
//! `wndproc::<A>` is a generic function monomorphized once per
//! concrete `A: AppLogic` — each instantiation is a distinct
//! `extern "system" fn` with its own address, so `RegisterClassExW`
//! (which needs one concrete function pointer) can register the right
//! one for whatever app type `run::<A>` was called with.
//!
//! # Reentrancy guard
//!
//! `wndproc` dispatches `app.handle`/`app.render` while holding
//! `WindowState::state`'s `RefCell` borrow. A `wndproc` invoked by
//! `DispatchMessageW` never nests directly, but a *synchronous* native
//! re-entry onto this same thread is possible — a future `AppLogic` that
//! shows a native modal (which internally pumps messages) or
//! `SendMessage`s its own `hwnd` from inside `handle`/`render` — and
//! would otherwise double-borrow the same `RefCell` and panic (quadraui
//! #702, following up on #498/#427, which hit the identical hazard in
//! `gtk::services`'s async-dialog pump first). [`guarded_call`] plus the
//! `ws.pump_depth.is_pumping()` check at the top of `wndproc` close it:
//! [`crate::desktop::ModalPumpDepth`]/[`crate::desktop::ModalPumpGuard`]
//! (extracted backend-neutral by #498) track whether a guarded call is
//! already in flight, and a reentrant message is ceded to
//! `DefWindowProcW` rather than ever touching `WindowState::state`.
//! [`guarded_call`] itself has no WinAPI dependency, so it — and the
//! double-borrow scenario it prevents — are unit-tested off Windows; see
//! the `tests` module below.
//!
//! Ceding a *message* this way is safe for input — the next one simply
//! arrives later — but `WM_SIZE`/`WM_DPICHANGED` are one-shot state
//! notifications with no later arrival to fall back on:
//! `ShowWindow(SW_MAXIMIZE)`, called synchronously from
//! `WinBackend::toggle_window_maximize` inside a guarded `app.handle`,
//! sends `WM_SIZE` re-entrantly, and ceding it outright left the render
//! target stretched over the new client area with stale hit-testing.
//! `WindowState::pending_resize_resync` plus `win32::resync_pending_resize`
//! close that gap: the top-of-`wndproc` check records the ceded
//! notification instead of dropping it, and the next non-reentrant
//! `wndproc` call replays it — via `GetClientRect`, since the original
//! `lparam` is long gone — before doing its own work.
//!
//! # Headless smoke mode (#702, adopting `desktop::SmokeConfig`)
//!
//! Mirrors `gtk::run`'s "Headless smoke mode" (quadraui#450, GD-5): two
//! environment variables, read once at startup via
//! [`crate::desktop::SmokeConfig::from_env`], let any `win_*` example run
//! unattended and exit with a deterministic, checkable status instead of
//! sitting in the message loop forever waiting for a user who isn't
//! there.
//!
//! - `QUADRAUI_WIN_SMOKE_MS=<u64>` — enables smoke mode. `after_ms`
//!   milliseconds after the window is shown, a one-shot `WM_TIMER`
//!   (`win32::SMOKE_TIMER_ID`) fires `win32::run_smoke_check`, which
//!   checks the client area's size against a sane floor
//!   ([`crate::desktop::smoke_size_ok`] — the same #437 tiny-window
//!   regression class GTK's smoke lane guards against), then closes the
//!   window.
//! - `QUADRAUI_WIN_SMOKE_PASTE=<text>` — optional. If set, the same timer
//!   round-trips `<text>` through the real OS clipboard
//!   (`WinPlatformServices::clipboard()`, the same object the live Ctrl-V
//!   handler below reads) and checks it byte-for-byte via
//!   [`crate::desktop::smoke_clipboard_round_trip_ok`], then — since
//!   #728 gave `dispatch_event` a real Ctrl-V → `ClipboardPaste`
//!   interception path — dispatches a synthetic Ctrl-V `KeyPressed`
//!   through it, mirroring `gtk::run::schedule_smoke_check`'s identical
//!   round-trip-then-replay sequence. Note this replay's `dispatch`
//!   return value is never inspected here (same as GTK's equivalent
//!   fire-and-forget call) — it exercises the interception code path so
//!   a panic there would fail the smoke, but on its own it cannot tell
//!   "recognised as paste" apart from "fell through to `app.handle`
//!   unchanged," since nothing asserts on the outcome. Real coverage of
//!   `is_paste_keypress` matching is `crate::desktop`'s pure-predicate
//!   unit tests, not this smoke check.
//!
//! Any assertion failure is printed to stderr (`win32::run_smoke_check`
//! is exempted from the crate-wide `print_stderr` deny for the same
//! reason `gtk::run`'s equivalent is) and flips [`run`]'s return value to
//! `Err(`[`crate::RunError::Code`]`(1))`. Disabled (zero runtime cost —
//! no timer is ever armed) unless `QUADRAUI_WIN_SMOKE_MS` is set.

use crate::backend::Backend;
use crate::event::{Point, Viewport};
use crate::primitives::image::ImageSource;
use crate::runner::AppLogic;
#[cfg(feature = "control")]
use crate::runner::Reaction;
// `EventOutcome` — what the caller should do after `dispatch_event`
// handles one event — is defined once in `crate::runtime` and shared by
// every backend runner; re-exported (not just imported)
// so `win::testing` reaches it through this path, mirroring
// `tui::run`/`macos::run`.
pub(crate) use crate::runtime::EventOutcome;
// `StepOutcome` — what happened during one non-blocking `step`/`pump`
// call — is defined once in `crate::runner` and shared by every
// backend's embedding-friendly runner (`WinRunner` here, `TuiRunner` on
// TUI, `crate::gtk::run::GtkRunner` on GTK), the same way `Reaction`
// already is; re-exported (not just imported) so existing in-crate
// callers that reach it through this module keep working. Deliberately
// *not* `target_os`-gated: `StepOutcome` itself is a plain enum with no
// WinAPI dependency, so this compiles identically on every host even
// though `WinRunner` (the type that actually produces one) only exists
// inside `mod win32` below.
pub use crate::runner::StepOutcome;
use crate::win::backend::WinBackend;
use crate::{ButtonMask, Modifiers, MouseButton, UiEvent};

/// Dispatch one already-translated [`UiEvent`] through the app, applying
/// the shared runner pre-processing pipeline first. This is the funnel
/// both the live `wndproc`'s `dispatch` helper (`mod win32`, below) and
/// [`super::testing::WinDriver`] route through, so a test
/// exercises the exact pre-processing a real keypress gets.
///
/// The pre-processing itself — double-click folding, ActivityBar
/// keyboard-focus redirect, Tab/Shift+Tab focus cycling,
/// global accelerator rewrite, Ctrl-C copy,
/// Ctrl-V/Ctrl-Shift-V paste, middle-click PRIMARY-selection paste
/// (a no-op on Windows — see
/// [`crate::backend::Clipboard::read_primary_selection`]'s default),
/// Ctrl-A select-all, selection-display clearing, `TextSelectionChanged`
/// — lives in [`crate::runtime::preprocess_event`], shared
/// with TUI/GTK/macOS; see that function's doc for the exact priority
/// order.
///
/// Not `target_os`-gated: none of `WinBackend`'s `PreprocessBackend`
/// methods touch Direct2D/Win32 directly (they read plain `Option`/`Vec`
/// fields populated by `register_accelerator`/`end_frame`, or
/// forward to `dispatch::DoubleClickDetector`/`text_selection`, neither
/// of which has a WinAPI dependency), so this compiles and behaves
/// identically on every host — same "compiles everywhere" posture as
/// [`RunConfig`] above. The paste/middle-click steps keep that posture
/// too: `WinPlatformServices::clipboard()`'s `read_text()`/
/// `read_primary_selection()` are real Win32 clipboard reads under
/// `target_os = "windows"` and an unconditional `None` everywhere else
/// (see `win::services`'s `Clipboard` impl), so off-Windows those arms
/// always fall through to `EventOutcome::Continue` with nothing
/// forwarded to the app — never a compile-time or behavioral surprise on
/// the `ubuntu-latest` `--features win` leg.
///
/// `#[allow(dead_code)]`: this function's only callers — `mod win32`'s
/// live `wndproc`/`dispatch` and [`super::testing::WinDriver`] — are both
/// `#[cfg(target_os = "windows")]`-gated (the former directly, the
/// latter because `mod testing` only exists on Windows — see
/// `win::mod`'s doc). On a non-Windows host (`cargo check`/`cargo test
/// --features win` on the `ubuntu-latest` CI leg) neither caller exists,
/// so without this it — and everything it calls in turn
/// (`WinBackend::focused_activity_bar_id`/`match_keypress`,
/// `key_to_activity_bar_string`, `EventOutcome`) — would trip `-D
/// warnings`' dead-code lint on that leg despite being genuinely used on
/// the `windows-latest` leg where it matters.
///
/// # Panic safety
///
/// This is the one funnel every message `wndproc` dispatches to
/// `app.handle` passes through (directly, or via
/// [`route_mouse_down`]/[`route_mouse_move`]/[`route_mouse_up`] below,
/// which call back into this same function). `wndproc` is a Win32
/// `WNDPROC` — a C ABI callback that cannot unwind — so a panic
/// anywhere in `preprocess_event`/`app.handle` (an app bug, or a
/// `WinBackend` rasteriser's reachable `todo!()`) would otherwise
/// escalate straight to `abort()` instead of staying a recoverable
/// panic (see the module-level issue this closes: quadraui#922,
/// following the real-world vimcode#896 incident on macOS's equivalent
/// unguarded boundary). `catch_unwind` here converts that into "this one
/// event is dropped, everything else keeps running": on a caught panic,
/// `backend`/`app` may be left in a partially-mutated state (unavoidable
/// — that's what makes catching correct instead of merely convenient,
/// not a claim that the state is fine), but no `BeginDraw`/`EndDraw`
/// bracket is open at this call site (that's [`render_frame`]'s
/// concern), so there is nothing here that needs unwinding to leave
/// balanced. `AssertUnwindSafe` is required because `backend: &mut
/// WinBackend` is not `UnwindSafe` — see [`crate::desktop::report_caught_panic_once`]'s
/// doc for the once-per-site reporting this uses instead of logging
/// every single frame's re-panic.
///
/// # Caret-blink bump
///
/// Any `KeyPressed`/`CharTyped` calls [`WinBackend::note_caret_activity`]
/// first, holding the `MultiSectionView` aux-row caret solid for the
/// typing-pause window — mirrors `gtk::run::dispatch_event`'s identical
/// bump. The recurring blink timer that ticks the caret while idle is
/// `CARET_BLINK_TIMER_ID`, armed once by `win32::create_window`.
#[allow(dead_code)]
pub(crate) fn dispatch_event<A: AppLogic>(
    event: UiEvent,
    backend: &mut WinBackend,
    app: &mut A,
) -> EventOutcome {
    if matches!(event, UiEvent::KeyPressed { .. } | UiEvent::CharTyped(_)) {
        backend.note_caret_activity(std::time::Instant::now());
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::runtime::preprocess_event(event, backend, app)
    })) {
        Ok(outcome) => outcome,
        Err(payload) => {
            crate::desktop::report_caught_panic_once(
                "win::run::dispatch_event (app.handle)",
                payload.as_ref(),
            );
            EventOutcome::Continue
        }
    }
}

/// The dispatch callback [`control::ControlPort::service`] runs for every
/// [`UiEvent`] a `ControlRequest` synthesizes — the same funnel real
/// Win32 input goes through via [`dispatch_event`]. This is what makes a
/// [`ControlHandle::act`]/`key`/`type_text` call behave like real input
/// on Win-GUI — Tab focus cycling, declared accelerators, Ctrl-C/Ctrl-V/
/// Ctrl-A — instead of a direct `AppLogic::handle` call that bypasses
/// all of it, mirroring `gtk::run::control_dispatch`'s and
/// `macos::run::control_dispatch`'s identical contract (see
/// `quadraui::control`'s module doc).
///
/// Mouse routing (`route_mouse_down`/`route_mouse_move`/`route_mouse_up`,
/// above) stays out of this funnel on purpose: no `ControlRequest`
/// variant synthesizes a raw `MouseDown`/`MouseMoved`/`MouseUp` that
/// would need it (`Key`/`Type` synthesize `KeyPressed`/`CharTyped`;
/// `Act`'s routed events are already app-level, via
/// `crate::a11y::route_action`) — mirrors `macos::run::control_dispatch`'s
/// identical reasoning.
///
/// Not itself `#[cfg(target_os = "windows")]`: same "compiles everywhere"
/// posture as [`dispatch_event`] — `win::testing`'s `WinDriver::service_control`
/// calls this on every host whenever the `control` feature is on, so it is
/// genuinely used (not just type-checked) outside `target_os = "windows"` too.
#[cfg(feature = "control")]
pub(crate) fn control_dispatch<A: AppLogic>(
    event: UiEvent,
    app: &mut A,
    backend: &mut WinBackend,
) -> Reaction {
    match dispatch_event(event, backend, app) {
        EventOutcome::Continue => Reaction::Continue,
        EventOutcome::Redraw => Reaction::Redraw,
        EventOutcome::RedrawAfter(d) => Reaction::RedrawAfter(d),
        EventOutcome::Exit => Reaction::Exit,
    }
}

/// Route a `MouseDown` through the shared pointer-routing pipeline
/// ([`crate::dispatch::route_pointer`], issue #1088) before handing the
/// resulting event(s) to [`dispatch_event`] — the Win-GUI twin of
/// `gtk::run`'s `connect_pressed` closure / `TuiBackend::apply_dispatch`'s
/// `MouseDown` arm. `route_pointer` also tracks the clicked region
/// so Ctrl-A can resolve it even before the first drag-move fires a
/// `TextSelectionChanged` event.
///
/// Not itself `#[cfg(target_os = "windows")]`: same posture as
/// [`dispatch_event`] — its only callers (`mod win32`'s `WM_*BUTTONDOWN`
/// handler and `super::testing::WinDriver::mouse_down`) are both
/// windows-gated, so this stays `#[allow(dead_code)]` on every other host
/// rather than cfg-gated, keeping it type-checked (and unit-testable,
/// below) everywhere — see `dispatch_event`'s doc for the identical
/// rationale.
#[allow(dead_code)]
pub(crate) fn route_mouse_down<A: AppLogic>(
    backend: &mut WinBackend,
    app: &mut A,
    position: Point,
    button: MouseButton,
    modifiers: Modifiers,
) -> EventOutcome {
    let events = {
        let stack_rc = backend.modal_stack_handle();
        let drag_rc = backend.drag_state_handle();
        let stack = stack_rc.borrow();
        let mut drag = drag_rc.borrow_mut();
        crate::dispatch::route_pointer(
            &stack,
            &mut drag,
            backend.text_selection_state_mut(),
            UiEvent::MouseDown {
                widget: None,
                button,
                position,
                modifiers,
            },
        )
    };

    let mut outcome = EventOutcome::Continue;
    for ev in events {
        let step = dispatch_event(ev, backend, app);
        if matches!(step, EventOutcome::Exit) {
            return EventOutcome::Exit;
        }
        // Keep the *earliest* `RedrawAfter` deadline seen in
        // this batch rather than the first non-`Continue` one — see
        // `Reaction::merge`'s doc for why that distinction matters.
        outcome = outcome.merge(step);
    }
    outcome
}

/// Route a `MouseMoved` (button held) through
/// [`crate::dispatch::route_pointer`] so a `TextSelection`/scrollbar
/// drag armed by [`route_mouse_down`] emits `TextSelectionChanged`/
/// scroll events — the Win-GUI twin of `gtk::run`'s motion-controller
/// closure. See [`route_mouse_down`]'s doc for why this isn't
/// `#[cfg(target_os = "windows")]`-gated.
#[allow(dead_code)]
pub(crate) fn route_mouse_move<A: AppLogic>(
    backend: &mut WinBackend,
    app: &mut A,
    position: Point,
    buttons: ButtonMask,
) -> EventOutcome {
    let events = {
        let stack_rc = backend.modal_stack_handle();
        let drag_rc = backend.drag_state_handle();
        let stack = stack_rc.borrow();
        let mut drag = drag_rc.borrow_mut();
        crate::dispatch::route_pointer(
            &stack,
            &mut drag,
            backend.text_selection_state_mut(),
            UiEvent::MouseMoved { position, buttons },
        )
    };

    let mut outcome = EventOutcome::Continue;
    for ev in events {
        let step = dispatch_event(ev, backend, app);
        if matches!(step, EventOutcome::Exit) {
            return EventOutcome::Exit;
        }
        // Keep the *earliest* `RedrawAfter` deadline seen in
        // this batch rather than the first non-`Continue` one — see
        // `Reaction::merge`'s doc for why that distinction matters.
        outcome = outcome.merge(step);
    }
    outcome
}

/// Route a `MouseUp` through [`crate::dispatch::route_pointer`] (issue
/// #1088) so an in-progress scrollbar/text-selection drag ends cleanly —
/// the Win-GUI twin of `gtk::run`'s `connect_released` closure. See
/// [`route_mouse_down`]'s doc for why this isn't
/// `#[cfg(target_os = "windows")]`-gated.
#[allow(dead_code)]
pub(crate) fn route_mouse_up<A: AppLogic>(
    backend: &mut WinBackend,
    app: &mut A,
    position: Point,
    button: MouseButton,
) -> EventOutcome {
    let events = {
        let stack_rc = backend.modal_stack_handle();
        let drag_rc = backend.drag_state_handle();
        let stack = stack_rc.borrow();
        let mut drag = drag_rc.borrow_mut();
        crate::dispatch::route_pointer(
            &stack,
            &mut drag,
            backend.text_selection_state_mut(),
            UiEvent::MouseUp {
                widget: None,
                button,
                position,
            },
        )
    };

    let mut outcome = EventOutcome::Continue;
    for ev in events {
        let step = dispatch_event(ev, backend, app);
        if matches!(step, EventOutcome::Exit) {
            return EventOutcome::Exit;
        }
        // Keep the *earliest* `RedrawAfter` deadline seen in
        // this batch rather than the first non-`Continue` one — see
        // `Reaction::merge`'s doc for why that distinction matters.
        outcome = outcome.merge(step);
    }
    outcome
}

/// Render one frame: `begin_frame` + `app.render` + `end_frame` — the
/// exact body `mod win32`'s `WM_PAINT` handler used to run inline,
/// extracted so it never depends on a live `HWND`, only a [`WinBackend`]
/// with *some* surface attached (a real one via
/// [`WinBackend::attach_surface`], or a headless one via
/// [`WinBackend::attach_headless`]). Shared by the live runner and
/// [`super::testing::WinDriver`] — mirrors
/// [`crate::gtk::run::render_frame`] / [`crate::macos::run::render_frame`].
///
/// `#[allow(dead_code)]`: same reasoning as [`dispatch_event`]'s doc —
/// both its callers only exist on `target_os = "windows"`.
///
/// # Panic safety
///
/// `WM_PAINT`'s handler in `mod win32` runs this from inside `wndproc` —
/// a Win32 `WNDPROC`, a C ABI callback that cannot unwind — so `app.render`
/// (arbitrary consumer code, or a `WinBackend` rasteriser's reachable
/// `todo!()`) is wrapped in its own `catch_unwind` rather than being
/// allowed to unwind through that boundary into `abort()` (quadraui#922,
/// following the vimcode#896 incident on macOS's equivalent unguarded
/// `drawRect:`). A caught panic skips the rest of this frame — no focus
/// ring, no selection highlight, both of which read state a panicking
/// `render` may have left inconsistent — but `backend.end_frame()` below
/// still always runs, so the `BeginDraw`/`EndDraw` bracket stays
/// balanced for the next `WM_PAINT` whether or not this one panicked.
#[allow(dead_code)]
pub(crate) fn render_frame<A: AppLogic>(backend: &mut WinBackend, app: &A, viewport: Viewport) {
    backend.begin_frame(viewport);
    let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.render(&mut *backend, Default::default());
    }));
    if let Err(payload) = rendered {
        crate::desktop::report_caught_panic_once(
            "win::run::render_frame (app.render)",
            payload.as_ref(),
        );
        backend.end_frame();
        return;
    }
    // After app.render: paint the focus-ring convention — mirrors
    // the other three runners' post-render overlay ordering.
    // `focused_stop_rect` is the one implementation of this
    // lookup; every runner used to carry its own copy.
    let focus_ring_rect =
        crate::runtime::focused_stop_rect(backend, app, <A as AppLogic>::AreaId::default());
    if let Some(rect) = focus_ring_rect {
        backend.draw_focus_ring(rect);
    }
    // After app.render: overlay the text-selection highlight on top of the
    // rendered content — mirrors `gtk::run::render_frame`'s
    // `apply_selection_highlight(cr)` call and `TuiBackend::run`'s
    // `apply_selection_highlight(buf)` call, both made at this same point
    // in the frame.
    backend.apply_selection_highlight();
    // Open popups paint above the frame, the ring and the highlight.
    crate::popup::paint_open_popups_caught(&mut *backend);
    backend.end_frame();
}

/// Configuration for [`run_with`]: the window title [`run`] hardcodes to
/// a generic default (`"quadraui"`).
///
/// A `ShellConfig`-driven consumer (`win::shell_runner::run_with_shell`)
/// needs its own window title to reach the real Win32 window instead of
/// always showing `"quadraui"` — mirrors `gtk::run::RunConfig`, minus the
/// GTK-specific `app_id`/`icon_name` fields Win32 has no equivalent
/// concept for.
///
/// Deliberately *not* `#[cfg(target_os = "windows")]`: it must type-check
/// under a plain `cargo check --features win` on Linux, since
/// `win::shell_runner::run_with_shell` constructs one unconditionally
/// (same "compiles everywhere, only *works* on Windows" posture as the
/// rest of `src/win/` — see `Cargo.toml`'s `win`-example comments).
///
/// ## Downstream impact (CLAUDE.md rule 8): `single_instance`/`custom_caption` fields
///
/// `RunConfig` is a plain, all-`pub`-field struct with no
/// `#[non_exhaustive]`, so adding [`Self::single_instance`] or
/// [`Self::custom_caption`] is only safe if no consumer builds one with
/// an exhaustive struct literal. Blast radius, per CLAUDE.md's mandatory
/// rule 1:
///
/// ```text
/// $ grep -rn 'RunConfig' ~/src/coord-tui/src ~/src/vimcode/src
/// (no output — zero hits in both)
/// ```
///
/// Both consumers reach this backend exclusively through
/// `run_with_shell(app, ShellConfig)` (`shell_runner`), which builds its
/// own `RunConfig` internally — neither consumer constructs or names
/// `win::RunConfig` at all. Adding this field is a no-op for both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunConfig {
    /// Window title shown by the title bar, taskbar, and Alt-Tab switcher.
    ///
    /// Encoded as a `\0`-terminated wide string before reaching Win32
    /// (see `create_window`'s `title_nul`) — an embedded `'\0'` character in
    /// this string silently truncates the displayed title at that point
    /// rather than erroring, since Win32 treats the first NUL as the
    /// terminator. Not a concern for any title a real app would set, but
    /// worth knowing if this is ever built from untrusted input.
    pub title: String,
    /// Whether a second launch of this app is forwarded to the
    /// already-running instance instead of opening a second window.
    /// `false` (the default — see [`Self::default`]) reproduces every
    /// pre-single-instance launch: one independent window per process.
    ///
    /// When `true`, `run`/`run_with` creates a named `CreateMutexW`
    /// keyed off [`Self::title`] (Win has no `app_id` concept the way
    /// `gtk::RunConfig` does, so the title doubles as this backend's
    /// stable app identity) before opening a window. If that mutex
    /// already exists — another instance of this same app is already
    /// running — this process forwards its own `argv` to the existing
    /// instance's window via `WM_COPYDATA`, brings that window to the
    /// foreground, and exits without ever creating a window of its own.
    /// The receiving instance decodes the forwarded `argv` the same way
    /// it decodes its own at startup — through
    /// [`crate::event::classify_open_args`] — and dispatches the result
    /// as [`crate::UiEvent::OpenRequested`].
    ///
    /// The registered window class (what `FindWindowW` searches by to
    /// locate that existing instance's window) is scoped by this same
    /// `title` too — via a hash, not `title` embedded verbatim, see
    /// `instance_identity`'s doc comment in `win/run.rs` — so two
    /// different-titled quadraui apps running at once never collide on
    /// either name.
    pub single_instance: bool,
    /// App icon applied to the window's titlebar and taskbar entry via
    /// `WM_SETICON` (`ICON_BIG` + `ICON_SMALL`) — issue #1142. `None`
    /// (the default) reproduces every pre-#1142 launch: no icon set,
    /// same as before this field existed. Set via
    /// [`Self::with_app_icon`]; a `ShellConfig`-driven consumer reaches
    /// this through [`crate::shell::ShellConfig::with_app_icon`] via
    /// `win::shell_runner::run_with_shell`.
    pub app_icon: Option<ImageSource>,
    /// `(width, height)` in DIPs the window opens at; `None` (the
    /// default) means 800x600, mirroring `gtk::RunConfig::initial_size`.
    /// Only the starting size — the window stays resizable. Set via
    /// [`Self::with_initial_size`].
    pub initial_size: Option<(u32, u32)>,
    /// Whether this window folds a host-drawn title-bar row into the
    /// client area instead of reserving the native caption. `false` (the
    /// default — see [`Self::default`]) keeps the OS caption exactly as
    /// Windows draws it, for every app that never opts in.
    /// `set_decorated`/`WS_CAPTION` is a different knob — it removes the
    /// caption *and* the border together — this one only ever changes
    /// whether the caption band is reserved.
    ///
    /// When `true`, `win::run`'s `WM_NCCALCSIZE` handler zeroes the
    /// caption-height reservation so the client area (and so a host's
    /// own drawn title-bar band) extends to the window's outer top edge,
    /// and `WinBackend::nc_hit_test` reclassifies a plain `HTCLIENT`
    /// point inside the registered [`crate::backend::TITLE_BAR_DRAG_ZONE_ID`]
    /// zone as `HTCAPTION` (`win::run`'s `WM_NCHITTEST` handler) so that
    /// band still drags/maximizes the window like a real titlebar. Set
    /// via [`Self::with_custom_caption`]; a `ShellConfig`-driven consumer
    /// reaches the GTK/macOS twin of this through
    /// [`crate::shell::ShellConfig::client_side_titlebar`], which has no
    /// equivalent effect on this backend until this field is also set.
    pub custom_caption: bool,
}

impl RunConfig {
    /// Build a config with the given window title. Single-instance
    /// forwarding is off — see [`Self::with_single_instance`] to opt in.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            single_instance: false,
            app_icon: None,
            initial_size: None,
            custom_caption: false,
        }
    }

    /// Opt in/out of single-instance dedup + `WM_COPYDATA` `argv`
    /// forwarding — see [`Self::single_instance`]'s doc for
    /// the full contract. Defaults to `false`.
    pub fn with_single_instance(mut self, single_instance: bool) -> Self {
        self.single_instance = single_instance;
        self
    }

    /// Opt in/out of folding a host-drawn title-bar row into the client
    /// area instead of reserving the native caption — see
    /// [`Self::custom_caption`]'s doc for the full contract. Defaults to
    /// `false`.
    pub fn with_custom_caption(mut self, custom_caption: bool) -> Self {
        self.custom_caption = custom_caption;
        self
    }

    /// Set the window/taskbar icon applied via `WM_SETICON` — see
    /// [`Self::app_icon`].
    pub fn with_app_icon(mut self, icon: ImageSource) -> Self {
        self.app_icon = Some(icon);
        self
    }

    /// Open the window at `width` x `height` DIPs — see
    /// [`Self::initial_size`]. A zero dimension leaves the config unchanged.
    pub fn with_initial_size(mut self, width: u32, height: u32) -> Self {
        if width > 0 && height > 0 {
            self.initial_size = Some((width, height));
        }
        self
    }

    /// The size `create_window`'s `CreateWindowExW` call opens the window
    /// at, saturated to Win32's `i32` range — `None` (the default) falls
    /// back to 800x600.
    ///
    /// Not itself `#[cfg(target_os = "windows")]`: same posture as
    /// [`route_mouse_down`] — its only caller (`mod win32`'s
    /// `WinRunner::new_with`) is windows-gated, so this stays
    /// `#[allow(dead_code)]` on every other host rather than cfg-gated,
    /// keeping it type-checked (and unit-testable, below) everywhere.
    #[allow(dead_code)]
    fn window_size(&self) -> (i32, i32) {
        match self.initial_size {
            Some((w, h)) => (
                i32::try_from(w).unwrap_or(i32::MAX),
                i32::try_from(h).unwrap_or(i32::MAX),
            ),
            None => (800, 600),
        }
    }
}

impl Default for RunConfig {
    /// Mirrors [`run`]'s previously-hardcoded window title, so
    /// `run_with(app, RunConfig::default())` and `run(app)` behave
    /// identically.
    fn default() -> Self {
        Self {
            title: "quadraui".to_string(),
            single_instance: false,
            app_icon: None,
            initial_size: None,
            custom_caption: false,
        }
    }
}

/// Encode `args` as a `WM_COPYDATA` payload body: joined on
/// `'\0'`, not `'\n'` — a NUL byte can never appear inside a real `argv`
/// entry on any platform (C-style `argv` strings are themselves
/// NUL-terminated), whereas `'\n'` is a legal, if unusual, path
/// character. [`decode_copydata_argv`] is this function's inverse.
///
/// Pure string joining, no WinAPI dependency, so it's unit-tested off
/// Windows below.
///
/// `#[allow(dead_code)]`: this function's only caller,
/// `forward_argv_to_existing_instance`, is `#[cfg(target_os =
/// "windows")]`-gated (it lives inside `mod win32`), so on a non-Windows
/// host (`cargo check`/`cargo test --features win` on the
/// `ubuntu-latest` CI leg) it has no caller and would trip `-D warnings`'
/// dead-code lint despite being genuinely used on the `windows-latest`
/// leg — same rationale as [`dispatch_event`]'s identical attribute
/// above.
#[allow(dead_code)]
fn encode_copydata_argv(args: &[String]) -> String {
    args.join("\0")
}

/// Inverse of [`encode_copydata_argv`]: splits a decoded `WM_COPYDATA`
/// payload body back into the original `argv` entries. Trims trailing
/// NUL(s) first — `forward_argv_to_existing_instance` appends one
/// defensively even though `cbData`'s exact byte count means Win32
/// doesn't strictly need it — then drops any empty entry a trailing
/// separator would otherwise turn into a bogus empty path.
///
/// Pure string splitting, no WinAPI dependency, so it's unit-tested off
/// Windows below.
///
/// `#[allow(dead_code)]`: same rationale as [`encode_copydata_argv`] —
/// its only caller (`wndproc`'s `WM_COPYDATA` arm) is Windows-only.
#[allow(dead_code)]
fn decode_copydata_argv(payload: &str) -> Vec<String> {
    payload
        .trim_end_matches('\0')
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Prefix for [`window_class_name_string`]'s per-title window class name.
const CLASS_NAME_PREFIX: &str = "QuadrauiWin32WindowClass";

/// A deterministic identity derived from `RunConfig::title`, shared
/// by the single-instance mutex and the window class name
/// ([`window_class_name_string`]). This ensures both names are
/// locked together by construction — two different quadraui-based
/// apps running at once never collide on either name.
///
/// A hash (rather than embedding `title` verbatim in the class name)
/// sidesteps Win32's ~256-character class-name limit and any
/// characters in an arbitrary title that Win32 class names can't
/// carry, and sidesteps the embedded-`\`/embedded-`\0` mutex
/// namespace hazard [`RunConfig::title`]'s doc flags too.
///
/// `DefaultHasher`'s `SipHash` keys have been fixed (not
/// process-randomized) since Rust 1.36, so this is deterministic
/// across the two separate process launches that need to agree on
/// it. It is *not* guaranteed stable across different Rust/std
/// versions — irrelevant here, since both launches being compared
/// are always the same build of the same binary.
///
/// Pure hashing, no WinAPI dependency, so it's unit-tested off
/// Windows below.
fn instance_identity(title: &str) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    title.hash(&mut hasher);
    hasher.finish()
}

/// Window class name for `title`'s instance family — see
/// [`instance_identity`]. Not `\0`-terminated or wide-encoded; callers in
/// `mod win32` do both before handing this to `lpszClassName`/
/// `FindWindowW`.
///
/// Pure string formatting, no WinAPI dependency, so it's unit-tested off
/// Windows below.
///
/// `#[allow(dead_code)]`: same rationale as [`encode_copydata_argv`] —
/// its only callers (`win32::create_window`'s `RegisterClassExW` and
/// `win32::forward_argv_to_existing_instance`'s `FindWindowW`) are
/// Windows-only.
#[allow(dead_code)]
fn window_class_name_string(title: &str) -> String {
    format!("{CLASS_NAME_PREFIX}-{:016x}", instance_identity(title))
}

/// Prefix for [`aumid_string`]'s per-title AppUserModelID.
///
/// `#[allow(dead_code)]`: same rationale as [`window_class_name_string`]
/// — its only use (`win32::create_window`, wiring the AUMID into
/// `SetCurrentProcessExplicitAppUserModelID` and [`WinBackend::set_aumid`])
/// is Windows-only.
#[allow(dead_code)]
const AUMID_PREFIX: &str = "Quadraui.App";

/// AppUserModelID (AUMID) for `title`'s instance family, keyed off the
/// same [`instance_identity`] the window class name and
/// single-instance mutex already use — same rationale: Win has no
/// `app_id` concept the way `gtk::RunConfig` does, so the window title
/// doubles as this backend's identity everywhere one is needed. Kept
/// well under the documented 129-character AUMID limit and free of
/// characters an arbitrary `title` might carry that AUMIDs can't.
///
/// `win32::run` registers this once via
/// `SetCurrentProcessExplicitAppUserModelID` before any window exists —
/// needed so a WinRT toast is attributed to this process at all — and
/// `win32::create_window` hands the same string to
/// [`WinBackend::set_aumid`], which also writes the
/// `HKCU\Software\Classes\AppUserModelId\<aumid>\DisplayName` registry
/// key an unpackaged app needs before Windows will actually render a
/// toast for that AUMID (see `services::win_register_aumid_display_name`).
/// `SetCurrentProcessExplicitAppUserModelID` alone does not guarantee a
/// toast shows — without that registry key the WinRT calls still return
/// `Ok` and the toast is discarded — so `set_aumid` only lets
/// `send_notification` attempt the toast path once that write succeeds,
/// falling back to the legacy balloon otherwise.
///
/// Pure string formatting, no WinAPI dependency, so it's unit-tested off
/// Windows below.
///
/// `#[allow(dead_code)]`: same rationale as [`window_class_name_string`]
/// — its only callers (`win32::run`'s
/// `SetCurrentProcessExplicitAppUserModelID` call and
/// `win32::create_window`'s [`WinBackend::set_aumid`] call) are
/// Windows-only.
#[allow(dead_code)]
fn aumid_string(title: &str) -> String {
    format!("{AUMID_PREFIX}.{:016x}", instance_identity(title))
}

// `ModalPumpDepth`/`ModalPumpGuard`/`RefCell` are only reachable from
// `guarded_call` and its test module below — both `#[cfg(any(target_os
// = "windows", test))]`, matching `win32`'s own `target_os = "windows"`
// gate plus an off-Windows `test`-only carve-out (see `guarded_call`'s
// doc for why it, unlike `win32`, is unit-testable off Windows). Gating
// these imports identically avoids an unresolved-import error on a
// plain, non-test `cargo check --features win` build on a non-Windows
// host, where neither `guarded_call` nor `win32::dispatch` exist to
// consume them.
#[cfg(any(target_os = "windows", test))]
use crate::desktop::{ModalPumpDepth, ModalPumpGuard};
#[cfg(any(target_os = "windows", test))]
use std::cell::RefCell;

/// Runs `f` against a mutable borrow of `*state`, guarded by
/// `pump_depth` against the `wndproc` reentrancy hazard this module used
/// to just document rather than close (#702, following up on #498): if
/// `pump_depth` already shows a guarded call in flight on this thread —
/// i.e. something reachable from `f` re-enters this same call path
/// synchronously, the way `win32::dispatch`'s doc comment describes a
/// future `AppLogic` pumping a native modal or `SendMessage`ing its own
/// `hwnd` from inside `handle` — this returns `None` *without ever
/// taking `state`'s `RefCell` borrow*, instead of panicking on a double
/// `borrow_mut()`.
///
/// Pure `RefCell`/[`ModalPumpDepth`] logic with no WinAPI dependency of
/// its own, so — unlike its production caller, `win32::dispatch`
/// (Windows-only, since `wndproc` itself is) — this is unit-testable off
/// Windows; see the `tests` module below for a from-scratch reproduction
/// of the double-borrow panic this guards against.
#[cfg(any(target_os = "windows", test))]
fn guarded_call<T, R>(
    state: &RefCell<T>,
    pump_depth: &ModalPumpDepth,
    f: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    if pump_depth.is_pumping() {
        return None;
    }
    let _guard = ModalPumpGuard::new(pump_depth);
    Some(f(&mut state.borrow_mut()))
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use windows::core::{Error as WinError, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        InvalidateRect, ScreenToClient, UpdateWindow, ValidateRect,
    };
    // `WM_COPYDATA`'s payload struct lives in `System::DataExchange`,
    // not `WindowsAndMessaging` (the message id itself, and every other
    // API this feature needs — `FindWindowW`/`SendMessageW`/
    // `SetForegroundWindow`/`SW_RESTORE` — do).
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
        GetClientRect, GetWindowLongPtrW, IsIconic, IsZoomed, KillTimer, LoadCursorW,
        MsgWaitForMultipleObjects, PeekMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
        SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        TranslateMessage, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, GWLP_USERDATA,
        HTCAPTION, HTCLIENT, ICON_BIG, ICON_SMALL, IDC_ARROW, MSG, NCCALCSIZE_PARAMS, PM_REMOVE,
        QS_ALLINPUT, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE, WM_CHAR,
        WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES,
        WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
        WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE, WM_NCHITTEST,
        WM_PAINT, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SETICON,
        WM_SETTINGCHANGE, WM_SIZE, WM_SYSCHAR, WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN,
        WM_XBUTTONUP, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };
    // `SW_MAXIMIZE`/`SW_MINIMIZE`/`WM_NULL` are only referenced from
    // `os_change_event_tests` below, which drives real window-state
    // transitions through `ShowWindow` rather than forging a `WM_SIZE`
    // wparam, so they're imported only for `#[cfg(test)]` builds to avoid
    // an unused-import warning on a normal (non-test) build.
    #[cfg(test)]
    use windows::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, SW_MINIMIZE, WM_NULL};
    // `WM_DROPFILES` decode (`HDROP`, `DragAcceptFiles`/
    // `DragQueryFileW`/`DragQueryPoint`/`DragFinish`) — all real Shell32
    // calls against a live drag session, so (unlike `super::events`'
    // pure translators) this stays inside `mod win32` rather than a
    // cross-platform-testable module. `SetCurrentProcessExplicitAppUserModelID`
    // registers this process's AUMID so WinRT toast
    // notifications are attributed to it rather than silently dropped.
    use windows::Win32::UI::Shell::{
        DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint,
        SetCurrentProcessExplicitAppUserModelID, HDROP,
    };

    use crate::backend::Backend;
    #[cfg(feature = "control")]
    use crate::control::{self, ControlHandle, ControlPort};
    use crate::desktop::{
        smoke_clipboard_round_trip_ok, smoke_size_ok, ModalPumpDepth, ModalPumpGuard, SmokeConfig,
    };
    use crate::event::{classify_open_args, UiEvent};
    use crate::primitives::image::ImageSource;
    use crate::runner::{AppLogic, Reaction, StepOutcome};
    use crate::win::backend::WinBackend;
    // Reuses the tray icon's WIC → `HICON` decode for the
    // titlebar/taskbar icon — see [`decode_hicon`]'s doc for why this is
    // a shared pipeline rather than a second decoder.
    use crate::win::tray::decode_hicon;
    // Message → `UiEvent` translation lives in `super::events` so it can
    // be unit-tested off Windows (pure functions over already-decoded
    // ints/floats/bools) — see that module's docs.
    use crate::win::events::{
        is_theme_setting_change, win_button_down, win_button_up, win_files_dropped,
        win_focus_to_uievent, win_modifiers, win_mouse_button_for_message, win_mouse_moved,
        win_wheel_to_uievent, wm_char_to_uievent, wm_keydown_to_uievent,
    };
    // The high-contrast action code is only named by
    // `os_change_event_tests` below, which forges the `WM_SETTINGCHANGE`
    // that carries it; production code reaches it through
    // `is_theme_setting_change`, so importing it unconditionally would
    // warn as unused on a normal build.
    #[cfg(test)]
    use crate::win::events::SPI_SETHIGHCONTRAST;
    // Payload decoding lives in `super::msg` so it can be unit-tested off
    // Windows — see that module's docs for why the shifts aren't inlined
    // here.
    use crate::runtime::{ResizeDebouncer, RESIZE_SETTLE};
    use crate::win::msg::{
        dpi_scale_from_wparam, is_repeat_from_lparam, point_from_lparam, size_from_lparam,
        wheel_delta_from_wparam,
    };
    use crate::{BackendError, ButtonMask, Key, Modifiers, RunError};

    use super::RunConfig;

    /// Window class name for `title`'s instance family, wide-encoded and
    /// `\0`-terminated, ready for `lpszClassName`/`FindWindowW`. The pure
    /// identity/formatting logic lives in `super::window_class_name_string`
    /// (unit-tested off Windows below its definition) — this just adds
    /// the Win32-specific encoding, which needs `mod win32`'s own `wide`.
    fn window_class_name(title: &str) -> Vec<u16> {
        wide(&format!("{}\0", super::window_class_name_string(title)))
    }

    /// `COPYDATASTRUCT::dwData` tag identifying an argv-forward payload.
    /// Checked by `wndproc`'s `WM_COPYDATA` arm on receipt so a
    /// `WM_COPYDATA` message from something other than
    /// [`forward_argv_to_existing_instance`] isn't mistaken for one and
    /// acted on as `UiEvent::OpenRequested`. This is a same-process-
    /// family sanity tag, not an authentication mechanism — any local
    /// process that can `FindWindowW` this window can read this constant
    /// from the source and forge a matching one. `WM_COPYDATA` has no
    /// stronger built-in provenance check; see the module docs for the
    /// accepted tradeoff.
    const ARGV_FORWARD_TAG: usize = 0x957;

    // ─── Headless smoke mode ────────────────────────────────────────────
    //
    // See the module doc's "Headless smoke mode" section. Env var names
    // mirror GTK's `QUADRAUI_GTK_SMOKE_MS`/`_PASTE` with a `WIN` infix —
    // `SmokeConfig::from_env` is parameterised over the name specifically
    // so a second backend's adoption never collides with GTK's.
    const SMOKE_MS_VAR: &str = "QUADRAUI_WIN_SMOKE_MS";
    const SMOKE_PASTE_VAR: &str = "QUADRAUI_WIN_SMOKE_PASTE";
    /// Comfortably below [`super::RunConfig`]'s 800x600 default — see
    /// [`super::RunConfig::with_initial_size`] — so a normal (even heavily
    /// letterboxed) window passes, but still catches the tiny/wrapped-window
    /// regression class.
    const SMOKE_MIN_WIDTH: i32 = 200;
    const SMOKE_MIN_HEIGHT: i32 = 150;
    /// `SetTimer`/`KillTimer`'s `nIDEvent`. Only ever one timer live on a
    /// given `hwnd` in this runner, so any nonzero id is fine — Win32
    /// scopes timer ids per-window, not per-process.
    const SMOKE_TIMER_ID: usize = 1;
    /// `SetTimer`/`KillTimer`'s `nIDEvent` for the resize-settle debounce.
    /// Distinct from [`SMOKE_TIMER_ID`] — Win32 timer ids
    /// are scoped per-`hwnd`, and both can legitimately be armed on the
    /// same window (a headless smoke run that also resizes).
    const RESIZE_TIMER_ID: usize = 2;
    /// `SetTimer`'s `nIDEvent` for the coarse idle-poll safety net — see
    /// [`crate::runtime::IDLE_POLL_CEILING`]'s doc and
    /// [`AppLogic::tick`][crate::runner::AppLogic::tick]'s per-backend
    /// table. Distinct from [`SMOKE_TIMER_ID`]/[`RESIZE_TIMER_ID`]/
    /// [`crate::win::backend::FRAME_TIMER_ID`] — all four can legitimately
    /// be live on the same `hwnd` at once (Win32 scopes timer ids
    /// per-window). Unlike the other three, this one is armed once with
    /// `SetTimer`'s native repeat behaviour and never killed — Win32
    /// keeps re-posting `WM_TIMER` for it every `IDLE_POLL_CEILING` until
    /// the window itself is destroyed, which is exactly the "fires
    /// whether or not anything explicitly asked to be woken" contract
    /// this safety net exists for.
    const IDLE_POLL_TIMER_ID: usize = 4;
    /// `SetTimer`'s `nIDEvent` for the caret-blink tick — see
    /// [`crate::caret_blink::CaretBlinkState`]'s doc. Distinct from
    /// [`SMOKE_TIMER_ID`]/[`RESIZE_TIMER_ID`]/[`IDLE_POLL_TIMER_ID`]/
    /// [`crate::win::backend::FRAME_TIMER_ID`] — all five can legitimately
    /// be live on the same `hwnd` at once. Armed once at startup with
    /// `SetTimer`'s native repeat behaviour, at
    /// `WinBackend::caret_blink_period()`, and never killed — same
    /// always-on posture as `IDLE_POLL_TIMER_ID`. Its `WM_TIMER` arm ticks
    /// `WinBackend::tick_caret_blink` directly rather than going through
    /// the shared `tick()`/`AppLogic::tick` wake path, so it can never
    /// double-tick against that path's own frame/idle timers.
    const CARET_BLINK_TIMER_ID: usize = 5;

    /// Everything a live window needs, reachable from `wndproc::<A>` via
    /// `GWLP_USERDATA` (see module docs).
    struct RunState<A: AppLogic> {
        app: A,
        backend: WinBackend,
    }

    /// Per-window state stashed in `GWLP_USERDATA` (see module docs).
    /// `pump_depth` deliberately lives *outside* `state`'s `RefCell`
    /// rather than as a `RunState` field: `super::guarded_call` (used by
    /// [`dispatch`] and the `WM_PAINT` handler below) must be able to
    /// read it without itself needing a borrow of the very `RefCell` a
    /// reentrant `wndproc` call would already be fighting over — see
    /// `super::guarded_call`'s docs.
    struct WindowState<A: AppLogic> {
        state: RefCell<RunState<A>>,
        pump_depth: ModalPumpDepth,
        /// `Some` only when `QUADRAUI_WIN_SMOKE_MS` is set — see
        /// the module doc's "Headless smoke mode" section. Read once by
        /// the `WM_TIMER` handler in [`wndproc`]; never mutated.
        smoke: Option<SmokeConfig>,
        /// `Rc`, not a plain `Cell`, so [`create_window`]'s caller (a
        /// [`WinRunner`], or `run_inner`'s loop) can hold a clone that
        /// survives past `WindowState` itself being freed (`finish`'s
        /// `Box::from_raw` happens before `run_inner`'s final exit-code
        /// decision needs this value) — same reason `gtk::run::run_with`'s
        /// `smoke_failed` is an `Rc<Cell<bool>>` shared with the
        /// `Application`, not a plain local.
        smoke_failed: Rc<Cell<bool>>,
        /// Pending-viewport store for the resize-settle debounce
        /// — see `crate::runtime::ResizeDebouncer`'s doc.
        /// `WM_SIZE` calls `note()` on every message; the `RESIZE_TIMER_ID`
        /// `WM_TIMER` arm calls `take()` once `SetTimer` proves the drag
        /// has settled (`SetTimer` replaces an already-armed timer of the
        /// same id rather than stacking a new one, so a live drag keeps
        /// rescheduling the same timer and only the final call's deadline
        /// ever actually fires).
        resize_debouncer: RefCell<ResizeDebouncer>,
        /// Set by the top-of-`wndproc` `pump_depth.is_pumping()`
        /// re-entrancy check when the message it just ceded to
        /// `DefWindowProcW` was `WM_SIZE` or `WM_DPICHANGED` — i.e. a
        /// synchronous Win32 call made from inside a live `guarded_call`
        /// (`ShowWindow(SW_MAXIMIZE)` from a drawn maximize-button click,
        /// chiefly) sent a size/DPI notification that re-entered `wndproc`
        /// and got bounced before `wndproc`'s own `WM_SIZE`/`WM_DPICHANGED`
        /// arms ever ran. Those arms are a one-shot state notification, not
        /// input — ceding them without remembering the attempt silently
        /// drops the resize for good (the bug this issue reports: a
        /// stretched render target and stale hit-testing after the OS
        /// window maximizes). Checked at the top of every *non-reentrant*
        /// `wndproc` call (right after the `is_pumping()` check that would
        /// itself otherwise cede again) and cleared there: by that point
        /// `pump_depth` is back to 0, so `GetClientRect` reads the real,
        /// settled post-maximize/post-DPI-change size and the normal
        /// `WM_SIZE` path (`resize_surface`, debouncer `note`,
        /// `RESIZE_TIMER_ID`, `InvalidateRect`) runs against it — the same
        /// ordering a posted `WM_APP` message would give for free, without
        /// needing one.
        pending_resize_resync: Cell<bool>,
        /// Last `(maximized, fullscreen, minimized)` tri-state dispatched
        /// via [`UiEvent::WindowStateChanged`]. `WM_SIZE` fires on every
        /// resize, including an ordinary drag that leaves all three flags
        /// at `SIZE_RESTORED`/unmaximized/non-fullscreen — comparing
        /// against this field before dispatching keeps the event to actual
        /// maximize/restore/minimize/fullscreen transitions, matching the
        /// "OS toggled one of the window's tri-state chrome flags" framing
        /// in the variant's own doc.
        window_tristate: Cell<(bool, bool, bool)>,
    }

    /// Encode a Rust `&str` (already `\0`-terminated by its caller) as
    /// UTF-16 for a Win32 wide-string API.
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    // `WM_MOUSEMOVE`'s `wparam` key-state flags (`<winuser.h>`'s
    // `MK_LBUTTON`/`MK_RBUTTON`/`MK_MBUTTON`). Defined locally rather than
    // pulled from the `windows` crate — same reasoning `super::events`'
    // module docs give for its local `WM_*` consts: only the arithmetic
    // mask is needed, and it's one less binding-crate detail to get right.
    const MK_LBUTTON: usize = 0x0001;
    const MK_RBUTTON: usize = 0x0002;
    const MK_MBUTTON: usize = 0x0010;

    // `WM_QUADRAUI_USER_EVENT` is defined in
    // `crate::win::backend` (`WinBackend::waker` — the producer — needs
    // it too, so it lives next to that field rather than being
    // duplicated). `FRAME_TIMER_ID` is its
    // `request_frame_in` sibling, same rationale.
    use crate::win::backend::{FRAME_TIMER_ID, WM_QUADRAUI_TRAY_CALLBACK, WM_QUADRAUI_USER_EVENT};

    /// Live modifier state for the message currently being dispatched,
    /// via `GetKeyState` — see `super::events`' module docs on why Win32
    /// needs a per-message read here rather than a bitmask carried on the
    /// message itself (the one exception, `WM_MOUSEMOVE`'s `MK_*` button
    /// flags, is handled separately above).
    fn win_key_modifiers() -> Modifiers {
        win_modifiers(
            key_is_down(VK_CONTROL),
            key_is_down(VK_SHIFT),
            key_is_down(VK_MENU),
            key_is_down(VK_LWIN) || key_is_down(VK_RWIN),
        )
    }

    /// `GetKeyState`'s return value has its high bit set when the key is
    /// currently down — reading it as a signed `i16` and comparing `< 0`
    /// is the standard idiom (matches `IS_KEY_DOWN`-style macros other
    /// Win32 bindings define for this).
    fn key_is_down(vk: VIRTUAL_KEY) -> bool {
        // SAFETY: `GetKeyState` takes a plain `i32` virtual-key code and
        // returns a status word by value — no pointer, no handle, no
        // precondition beyond being called on a thread with a message
        // queue (true for every caller here, all of which run inside
        // `wndproc` or its dispatch helpers).
        unsafe { GetKeyState(vk.0 as i32) < 0 }
    }

    /// Single-instance gate. Creates a named `CreateMutexW` keyed off
    /// [`super::instance_identity`] (Win has no `app_id` concept the way
    /// `gtk::RunConfig` does, so the window title doubles as this
    /// backend's stable app identity) and reports whether *this* call is
    /// the one that actually created it.
    ///
    /// `CreateMutexW` itself succeeds either way — whether the name is
    /// new or already held by another process, it returns a handle
    /// referring to whichever instance owns it — so telling "I created
    /// this" apart from "this already existed" needs the standard Win32
    /// idiom: check `GetLastError()` for `ERROR_ALREADY_EXISTS`
    /// immediately after a successful call, before anything else can run
    /// and clobber the thread-local error code.
    ///
    /// The returned handle is deliberately never closed: Win32 releases
    /// every handle a process still holds open when it exits, and a
    /// single-instance guard is meant to live exactly that long.
    ///
    /// A `CreateMutexW` failure for any other reason fails open —
    /// returns `true` — so a `RunConfig` opting into this convenience
    /// never silently refuses to open a window over it; it degrades to
    /// "act as the primary instance", not "don't start".
    ///
    /// Named via [`super::instance_identity`] rather than `title`
    /// embedded verbatim: a raw title could contain `\`, which the
    /// kernel-object namespace treats as a hierarchy separator, or an
    /// embedded `\0`, which would silently truncate the effective
    /// name — hashing sidesteps both.
    fn is_primary_instance(title: &str) -> bool {
        let name = wide(&format!(
            "Local\\quadraui-single-instance-{:016x}\0",
            super::instance_identity(title)
        ));
        // SAFETY: `name` is a `Vec<u16>` built by `wide()` just above and
        // still in scope for the duration of this call, so `name.as_ptr()`
        // stays valid; `CreateMutexW(None, false, ...)` requests no
        // security-attributes override and no initial ownership, so there
        // is no handle-ownership precondition on the caller beyond
        // eventually letting the returned `HANDLE` drop.
        //
        // `_handle` is deliberately dropped immediately rather than kept
        // alive in a `static` or leaked on the heap — that is intentional,
        // not an oversight (see this function's doc comment above:
        // "deliberately never closed"). `windows::Win32::Foundation::HANDLE`
        // is `Copy`/non-owning in this crate's bindings — dropping the
        // Rust value does **not** call `CloseHandle`, so the underlying
        // kernel mutex object stays alive and held by this process exactly
        // as long as the process itself runs, which is what a
        // single-instance guard needs. Windows closes every handle a
        // process still holds when it exits, so there is no leak in the
        // OS-resource sense either — only in the sense that no Rust value
        // holds onto it, which is the desired lifetime here.
        match unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
            // SAFETY: `GetLastError()` reads the calling thread's
            // thread-local last-error code, set by the `CreateMutexW` call
            // immediately above and not yet clobbered by any other Win32
            // call on this thread — no pointer, no handle, nothing to
            // uphold beyond that ordering.
            Ok(_handle) => (unsafe { GetLastError() }) != ERROR_ALREADY_EXISTS,
            Err(_) => true,
        }
    }

    /// Forwards this process's own `argv` to another instance that
    /// already holds the single-instance mutex. Finds that instance's
    /// window — by [`window_class_name`], scoped to this same `title`
    /// the mutex check just used — and forwards this process's own
    /// `argv` to it via `WM_COPYDATA`, the same message [`wndproc`]'s
    /// `WM_COPYDATA` arm decodes back into a `UiEvent::OpenRequested`
    /// on the receiving end. `SendMessageW` (unlike `PostMessageW`)
    /// blocks until the receiver has processed the message, so it's safe
    /// to let `payload_wide`/`cds` drop right after this call returns.
    ///
    /// A `FindWindowW` failure (the mutex's owner exited in the narrow
    /// window between creating it and this call reaching it) silently
    /// does nothing further — there's no window left to forward to.
    fn forward_argv_to_existing_instance(title: &str) {
        let class_name = window_class_name(title);
        // SAFETY: `class_name` is a `Vec<u16>` from `window_class_name`,
        // still in scope so `class_name.as_ptr()` stays valid for the
        // duration of the call; `FindWindowW` performs no write through
        // either pointer argument and `PCWSTR::null()` is the documented
        // way to say "don't filter on window title".
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) }) else {
            return;
        };
        // `argv[0]` is this process's own executable path, not part of
        // the open request — every other backend's argv-classification
        // (see `classify_open_args`'s callers) skips it the same way.
        //
        // Encoded via `super::encode_copydata_argv`, not a raw
        // `"\n"`.join`: an argv entry could itself contain a literal
        // newline, which would silently split into two bogus entries on
        // the receiving end — see that function's doc for why `'\0'`
        // is the separator that can't collide with real argv content.
        let payload = super::encode_copydata_argv(&std::env::args().skip(1).collect::<Vec<_>>());
        let payload_wide = wide(&format!("{payload}\0"));
        let cds = COPYDATASTRUCT {
            // Tag checked on the receiving end: `wndproc`'s `WM_COPYDATA`
            // arm rejects any payload that doesn't carry this exact tag.
            dwData: ARGV_FORWARD_TAG,
            cbData: (payload_wide.len() * size_of::<u16>()) as u32,
            lpData: payload_wide.as_ptr() as *mut c_void,
        };
        // SAFETY: `hwnd` came from the successful `FindWindowW` just above
        // and `SendMessageW` blocks until the receiver has processed the
        // message (see this function's doc comment), so `hwnd` cannot be
        // destroyed out from under this call by anything on *this*
        // thread. `cds` (and the `payload_wide` buffer its `lpData` points
        // into) are stack-local and outlive the call, which is all
        // `WM_COPYDATA` requires — the receiving `wndproc` only reads
        // `*lparam` synchronously during dispatch, per `WM_COPYDATA`'s
        // documented contract, and never retains the pointer.
        // `SetForegroundWindow`/`ShowWindow` below take only `hwnd`, still
        // valid for the same reason.
        unsafe {
            SendMessageW(
                hwnd,
                WM_COPYDATA,
                Some(WPARAM(0)),
                Some(LPARAM(std::ptr::addr_of!(cds) as isize)),
            );
            // Best-effort: the receiving instance is what the user
            // actually wanted to see come forward. A failure here
            // (e.g. the foreground-lock restrictions Windows applies to
            // background processes) still leaves the `WM_COPYDATA`
            // delivery itself intact.
            let _ = SetForegroundWindow(hwnd);
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }

    pub(super) fn run<A: AppLogic + 'static>(
        app: A,
        config: super::RunConfig,
    ) -> Result<(), RunError> {
        // DPI scale factor plumbed to Viewport::scale. Without
        // per-monitor-v2 awareness, Windows silently bitmap-scales the
        // whole window on HiDPI displays and `GetDpiForWindow` always
        // reports 96 (100%) — this must run before the window (and its
        // DPI-aware render target) is created. Best-effort: an older
        // Windows build lacking this API, or a manifest that already
        // declared DPI awareness, both make this call fail harmlessly.
        //
        // SAFETY: `SetProcessDpiAwarenessContext` takes a plain enum
        // value (no pointer, no handle) and has no precondition beyond
        // "call it before creating any window", which this function
        // does.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }

        // Attributes this process to an AppUserModelID so a
        // WinRT toast notification shows up in Action Center under this
        // app rather than being silently dropped or attributed to a
        // generic host. Best-effort, same idiom as the DPI call above:
        // this call alone is not enough to make an unpackaged app's toast
        // render (see `create_window`'s `backend.set_aumid` call below,
        // which also registers the AUMID in the registry), and
        // `WinPlatformServices::send_notification` falls back to the
        // legacy balloon tip whenever that registration or the WinRT
        // toast call itself doesn't pan out, so a failure here isn't
        // fatal to the app.
        //
        // SAFETY: `SetCurrentProcessExplicitAppUserModelID` takes an
        // owned, null-terminated wide string (via `HSTRING`'s `Param`
        // impl) and has no precondition beyond "call before creating any
        // window that wants to be attributed to this AUMID", which this
        // function does.
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(super::aumid_string(
                &config.title,
            )));
        }

        // Checked *before* any window/backend/`A` setup below — if
        // another instance already holds the single-instance mutex, this
        // process's only job is to forward its own `argv` to that
        // instance's window and get out of the way, never touching `app`
        // (dropped unused) or opening a `WNDCLASSEXW` of its own.
        if config.single_instance && !is_primary_instance(&config.title) {
            forward_argv_to_existing_instance(&config.title);
            return Ok(());
        }

        // SAFETY: `run_inner`'s contract (its `# Safety` doc above) is
        // "must construct and step the resulting `WinRunner` from the
        // same thread". `run` itself never spawns a thread — it is the
        // public `run(app)`/`run_with(app, config)` entry point (bottom
        // of this file) called directly on the caller's thread, and
        // everything below this point (window creation, `wndproc`
        // dispatch, `WinRunner::pump`'s drain loop) happens inline
        // within this same call, so the thread that reaches here is
        // exactly the thread that steps the runner.
        match unsafe { run_inner(app, &config) } {
            // `Ok(smoke_ok)`: `smoke_ok` is `true` unless
            // `QUADRAUI_WIN_SMOKE_MS` was set *and* `run_smoke_check`
            // found a failure — see the module doc's "Headless
            // smoke mode" section. Always `true` when smoke mode is off.
            Ok(smoke_ok) => {
                if smoke_ok {
                    Ok(())
                } else {
                    Err(RunError::Code(1))
                }
            }
            // `windows::core::Error` already carries an HRESULT plus a
            // human-readable message, folded into
            // `BackendError::PlatformFailure`'s `context` the same way
            // every other Win32 call site in this backend does (see
            // `win::backend`'s `SetWindowPos`/`GetWindowRect` call sites)
            // so the cause survives into the caller's `RunError` instead
            // of being summarized away into a bare exit code.
            Err(e) => Err(RunError::Backend(BackendError::PlatformFailure {
                context: format!("win::run: {e}"),
            })),
        }
    }

    /// The live [`HWND`], its heap-owned `WindowState<A>` (freed by the
    /// caller via `Box::from_raw`, as [`WinRunner::finish`] does), and a
    /// clone of the headless-smoke `smoke_failed` flag — the return of
    /// [`create_window`], named to keep the tuple out of its signature.
    type CreatedWindow<A> = (HWND, *mut WindowState<A>, Rc<Cell<bool>>);

    /// # Safety
    ///
    /// Must run on the thread that will pump the resulting message loop
    /// (via [`WinRunner::step`]/[`WinRunner::pump`]) to completion — Win32
    /// windows are thread-affine, and `wndproc` below assumes it's only
    /// ever invoked by `DispatchMessageW` on this same thread (no
    /// synchronization guards `RunState`'s `RefCell`). The returned
    /// [`WinRunner`] inherits this same-thread contract: it must be
    /// constructed and stepped from one thread only (enforced for free —
    /// `HWND` wraps a raw pointer, so `WinRunner` is `!Send`/`!Sync`).
    /// [`WinBackend::waker`](crate::win::backend::WinBackend::waker) is
    /// the one piece of this surface that is explicitly any-thread: it
    /// may be called from a background thread to nudge the runner's
    /// thread without busy-polling.
    ///
    /// Returns the live [`HWND`], the heap-allocated `state_ptr` (owned —
    /// the caller becomes responsible for eventually freeing it via
    /// `Box::from_raw`, which [`WinRunner::finish`] does), and a clone of
    /// `smoke_failed`: `smoke_failed.get()` is always `false` unless
    /// `QUADRAUI_WIN_SMOKE_MS` armed the headless smoke check and it found
    /// a failure — see the module doc's "Headless smoke mode" section and
    /// [`run_smoke_check`].
    unsafe fn create_window<A: AppLogic + 'static>(
        mut app: A,
        title: &str,
        app_icon: Option<&ImageSource>,
        (window_width, window_height): (i32, i32),
        custom_caption: bool,
    ) -> windows::core::Result<CreatedWindow<A>> {
        // SAFETY: `GetModuleHandleW(PCWSTR::null())` is the documented
        // idiom for "give me this process's own module handle" — the
        // null pointer is an explicit sentinel the API defines, not a
        // dereference, and the returned `HMODULE` is process-lifetime
        // (never needs freeing).
        let hinstance: HINSTANCE = unsafe { GetModuleHandleW(PCWSTR::null())?.into() };

        // Scoped by `title` via `window_class_name`, matching
        // `is_primary_instance`'s mutex scope.
        let class_name = window_class_name(title);
        // `wide()` expects an already-`\0`-terminated string (see its doc
        // comment) — `title` (from `RunConfig::title`) carries no
        // terminator of its own, unlike the `\0`-suffixed string literals
        // this module builds everywhere else.
        let title_nul = format!("{title}\0");
        let window_title = wide(&title_nul);

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc::<A>),
            hInstance: hinstance,
            // SAFETY: `LoadCursorW(None, IDC_ARROW)` loads a built-in
            // system cursor by its predefined `PCWSTR` id (`None` means
            // "no module — this is a system resource, not an app
            // resource"); the returned `HCURSOR` is a shared system handle
            // that outlives the process and needs no explicit release.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        // `RegisterClassExW` returns 0 (a Win32 `ATOM` is never zero on
        // success) on failure — there's no `Result`-returning wrapper for
        // it in `windows-rs`, so this reaches for `GetLastError()` via
        // `Error::from_thread()` the same way the crate's own `Result`
        // wrappers do internally.
        //
        // SAFETY: `wc` is a fully-initialized `WNDCLASSEXW` on the stack,
        // still in scope; `RegisterClassExW` reads it synchronously and
        // does not retain the pointer past the call. `class_name.as_ptr()`
        // (via `lpszClassName`) stays valid because `class_name` outlives
        // this call. `wndproc::<A>` is `extern "system"`-callable with the
        // exact signature `WNDPROC` requires — enforced by the compiler at
        // the `Some(wndproc::<A>)` assignment above, not by this call.
        if unsafe { RegisterClassExW(&wc) } == 0 {
            return Err(WinError::from_thread());
        }

        // Backend + app setup happens *before* the window exists — same
        // ordering as `gtk::run` (`GtkBackend::new()` then `app.setup()`
        // before the `ApplicationWindow` is realized) and `tui::run`.
        // `backend.viewport()` reads `WinBackend::new`'s zeroed seed
        // until `WM_SIZE`/`attach_surface` populate it below; apps
        // reading it from `setup()` for immediate sizing decisions won't
        // see the real window size yet, matching the other two runners'
        // same limitation.
        let mut backend = WinBackend::new();
        backend.custom_caption = custom_caption;
        // Needs no `HWND` (unlike `attach_surface` below), so this can — and
        // must — run before `app.setup`: a `send_notification` call from
        // inside `AppLogic::setup` needs the AUMID already set and
        // registered, or it falls straight through to the balloon
        // fallback. Same string `win32::run` separately registers
        // process-wide via `SetCurrentProcessExplicitAppUserModelID`;
        // recomputed here rather than threaded through `RunConfig` since
        // `aumid_string` is pure and cheap.
        backend.set_aumid(super::aumid_string(title), title.to_string());
        app.setup(&mut backend);

        // `None` (zero runtime cost — no timer ever armed below)
        // unless `QUADRAUI_WIN_SMOKE_MS` is set. See the module doc's
        // "Headless smoke mode" section.
        let smoke = SmokeConfig::from_env(SMOKE_MS_VAR, SMOKE_PASTE_VAR);
        let smoke_failed = Rc::new(Cell::new(false));

        let state_ptr: *mut WindowState<A> = Box::into_raw(Box::new(WindowState {
            state: RefCell::new(RunState { app, backend }),
            pump_depth: ModalPumpDepth::new(),
            smoke,
            smoke_failed: smoke_failed.clone(),
            resize_debouncer: RefCell::new(ResizeDebouncer::new()),
            pending_resize_resync: Cell::new(false),
            window_tristate: Cell::new((false, false, false)),
        }));

        // SAFETY: `class_name`/`window_title` are `Vec<u16>`s that outlive
        // this call, so their `as_ptr()`s stay valid; `state_ptr` (passed
        // as `lpCreateParams`) was just leaked via `Box::into_raw` above
        // and is not otherwise aliased yet. `CreateWindowExW` synchronously
        // dispatches `WM_NCCREATE`/`WM_CREATE` to `wndproc::<A>` (registered
        // above) before returning; `wndproc`'s `WM_NCCREATE` arm (below)
        // stores `lpCreateParams` into `GWLP_USERDATA` and never
        // dereferences it during that same call, so `state_ptr` doesn't
        // need to be readable-as-`WindowState<A>` until *after*
        // `CreateWindowExW` returns.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(window_title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                window_width,
                window_height,
                None,
                None,
                Some(hinstance),
                Some(state_ptr as *const c_void),
            )
        };
        let hwnd = match hwnd {
            Ok(hwnd) => hwnd,
            Err(e) => {
                // SAFETY: `state_ptr` came from `Box::into_raw` above and
                // hasn't been freed yet — `CreateWindowExW` failing means
                // `wndproc` never got far enough to need it again.
                drop(unsafe { Box::from_raw(state_ptr) });
                return Err(e);
            }
        };

        // The window exists now, so `WinBackend` can create its
        // `ID2D1HwndRenderTarget` sized to the real client rect.
        // `WM_SIZE` fired synchronously during `CreateWindowExW` above
        // already ran with `surface: None` (see
        // `WinBackend::resize_surface`'s docs) — this is the first
        // point a surface can exist at all.
        let attach_result = {
            // SAFETY: `state_ptr` is valid and no other reference to it
            // exists yet — `wndproc` only reads it starting with the
            // `WM_NCCREATE` this same `CreateWindowExW` call already
            // dispatched (synchronously, before returning), and that
            // path only stores the pointer in `GWLP_USERDATA`, never
            // dereferences it.
            let ws: &WindowState<A> = unsafe { &*state_ptr };
            // A call inside `attach_surface` that synchronously
            // re-enters `wndproc` with a nested message before returning
            // — while `ws.state` is still borrowed on this same stack —
            // is the same reentrancy hazard `ModalPumpGuard` already
            // guards every `guarded_call` against. This call happens
            // during window creation, before the first `guarded_call`
            // has ever run — nothing had armed `pump_depth` yet — so a
            // nested message here would sail through to a second,
            // panicking `ws.state.borrow_mut()` without this guard.
            // Arm it explicitly so any such message bounces to
            // `DefWindowProcW` instead.
            let _guard = ModalPumpGuard::new(&ws.pump_depth);
            ws.state.borrow_mut().backend.attach_surface(hwnd)
        };
        if let Err(e) = attach_result {
            // SAFETY: `state_ptr` must stay valid until `DestroyWindow`
            // returns. `DestroyWindow` synchronously re-enters `wndproc`
            // on this thread (at minimum for `WM_DESTROY`/`WM_NCDESTROY`,
            // potentially others), and `wndproc` unconditionally
            // dereferences `GWLP_USERDATA` before matching on `msg` — so
            // freeing the box first would leave that pointer dangling
            // for every message `DestroyWindow` generates, not just the
            // ones that read `state`. `DestroyWindow` completes its
            // entire synchronous dispatch before returning — the same
            // guarantee the normal-shutdown path below relies on when it
            // frees `state_ptr` only after the message loop has exited —
            // so freeing it here, after `DestroyWindow` returns, is safe.
            let _ = unsafe { DestroyWindow(hwnd) };
            // SAFETY: `DestroyWindow` above has returned, so its
            // synchronous `wndproc` dispatch (the reason this box must
            // stay alive, per the comment above) is complete — nothing
            // left running on this thread still holds `state_ptr`, and
            // it was never handed to another thread.
            drop(unsafe { Box::from_raw(state_ptr) });
            return Err(e);
        }

        // Opt the window into `WM_DROPFILES` — off by default for
        // every `HWND`. Without this, `WM_DROPFILES` never
        // arrives at all (rather than arriving with an empty `HDROP`),
        // so a missing call here is silent, not a visible failure.
        //
        // SAFETY: `hwnd` is the just-created, still-live window from
        // `CreateWindowExW` above; `DragAcceptFiles` takes only a handle
        // and a bool, no pointer.
        unsafe {
            DragAcceptFiles(hwnd, true);
        }

        // Apply `RunConfig::app_icon` (from `ShellConfig::with_app_icon`)
        // to the titlebar/taskbar via `WM_SETICON` — before `ShowWindow`
        // below, so the icon is already in place for the window's first
        // paint rather than flashing the generic default first. Both
        // `ICON_BIG` (Alt-Tab switcher, taskbar) and `ICON_SMALL`
        // (titlebar) are set from the same decoded `HICON`: unlike a
        // `.ico` resource, `ImageSource` carries no separate small-size
        // variant, and Windows itself scales one bitmap for both uses.
        // A decode failure (missing file, corrupt bytes, unrecognised
        // format) silently leaves the window with no icon — same
        // collapse-to-nothing posture `TrayService::set_icon`'s
        // `decode_hicon` documents — rather than failing window creation
        // over a cosmetic detail.
        //
        // The `HICON` this builds is intentionally never destroyed: it is
        // a `CreateIconIndirect` handle, not a shared system resource, and
        // this window's icon is set exactly once at startup with no
        // `set_app_icon` API to replace it later — same "left for the
        // process lifetime" posture `WinBackend::registered_font_bytes`
        // documents for DirectWrite's font-file loader.
        if let Some(source) = app_icon {
            if let Some(hicon) = decode_hicon(source) {
                // SAFETY: `hwnd` is the live window from `CreateWindowExW`
                // above; `hicon` is a valid `HICON` `decode_hicon` just
                // produced and (per the comment above) is intentionally
                // kept alive for the process lifetime, so it is still
                // valid for both `WM_SETICON` sends below.
                unsafe {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_BIG as usize)),
                        Some(LPARAM(hicon.0 as isize)),
                    );
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_SMALL as usize)),
                        Some(LPARAM(hicon.0 as isize)),
                    );
                }
            }
        }

        // Paint the real first frame into the swap chain *before* the
        // window becomes visible, not after. `attach_surface` above
        // only creates the `ID2D1HwndRenderTarget` — nothing has called
        // `BeginDraw`/`Clear`/`EndDraw` on it yet, so the backing
        // surface DWM would composite the instant `ShowWindow` (below)
        // makes this window visible still holds whatever undefined
        // contents a brand-new swap-chain backbuffer starts with.
        // `render_frame` — the same `begin_frame`/`app.render`/
        // `end_frame` bracket `WM_PAINT`'s handler below runs — works
        // on any `WinBackend` with a surface attached regardless of
        // whether its `HWND` is visible yet, so calling it here, while
        // the window is still hidden, guarantees the current theme's
        // background (and whatever `app.render` paints on top of it)
        // is already the first thing DWM ever composites for this
        // window — the standard mitigation for the Win32/Direct2D
        // "first-frame white flash" class of bug.
        //
        // Routed through the same `super::guarded_call`/`ModalPumpGuard`
        // bracket the `WM_PAINT` handler below uses, for the same
        // reentrancy reason `attach_surface` above is guarded: `app.render`
        // is arbitrary consumer code, and nothing yet guarantees it
        // can't synchronously trigger a nested message on this thread.
        // A `None` result just means this priming frame is skipped —
        // the first real `WM_PAINT` after `ShowWindow` below still
        // recovers it, same as any other missed frame.
        //
        // One retry if `EndDraw` itself failed (device lost): `ensure_surface`
        // rebuilds the render target exactly the way the next `WM_PAINT`
        // would, so a transient failure right here gets the same
        // recovery a transient failure mid-session already gets, instead
        // of this window showing with nothing painted after all.
        {
            // SAFETY: `state_ptr` is valid and not concurrently referenced
            // here — same as the `attach_surface`/app-icon/smoke-timer
            // borrows above and below.
            let ws: &WindowState<A> = unsafe { &*state_ptr };
            let _ = super::guarded_call(&ws.state, &ws.pump_depth, |run_state| {
                let viewport = run_state.backend.viewport();
                let RunState { app, backend } = run_state;
                super::render_frame(backend, app, viewport);
                if matches!(
                    Backend::last_error(backend),
                    Some(crate::backend::BackendError::SurfaceLost)
                ) && backend.ensure_surface().is_ok()
                {
                    let viewport = backend.viewport();
                    super::render_frame(backend, app, viewport);
                }
            });
        }

        // SAFETY: `hwnd` is the live window created above; both calls
        // take only a handle (plus, for `ShowWindow`, a plain show-command
        // enum) — no pointer.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        // The priming render above already painted the real first frame
        // into the surface while the window was still hidden, so this
        // is now belt-and-suspenders rather than the primary mechanism
        // it used to be: it still forces a synchronous repaint of
        // whatever became invalid between the priming render and here.
        //
        // SAFETY: same as `ShowWindow` immediately above.
        let _ = unsafe { UpdateWindow(hwnd) };

        // Arm the coarse idle-poll safety net, unconditionally and
        // independent of `RunConfig`/smoke mode — see `IDLE_POLL_TIMER_ID`'s
        // doc above and `AppLogic::tick`'s per-backend table. `SetTimer`
        // itself re-posts `WM_TIMER` for this id every `IDLE_POLL_CEILING`
        // until the window is destroyed, so this is armed exactly once,
        // unlike `FRAME_TIMER_ID`'s re-arm-on-every-fire one-shot pattern.
        //
        // SAFETY: `hwnd` is the live window just shown above; `SetTimer`
        // with `lpTimerFunc: None` posts `WM_TIMER` through the normal
        // message queue to `wndproc` rather than calling a raw function
        // pointer, so there is no callback-signature precondition here.
        unsafe {
            SetTimer(
                Some(hwnd),
                IDLE_POLL_TIMER_ID,
                crate::runtime::IDLE_POLL_CEILING
                    .as_millis()
                    .min(u32::MAX as u128) as u32,
                None,
            );
        }

        // Arm the caret-blink timer, unconditionally — see
        // `CARET_BLINK_TIMER_ID`'s doc above. Same once-armed,
        // native-repeat, never-killed posture as `IDLE_POLL_TIMER_ID`
        // immediately above, just at `WinBackend::caret_blink_period()`
        // instead of `IDLE_POLL_CEILING`.
        {
            // SAFETY: `state_ptr` is valid and not concurrently
            // referenced here — same as the other `state_ptr` borrows in
            // this function.
            let ws: &WindowState<A> = unsafe { &*state_ptr };
            let period_ms = ws
                .state
                .borrow()
                .backend
                .caret_blink_period()
                .as_millis()
                .min(u32::MAX as u128) as u32;
            // SAFETY: `hwnd` is the live window just shown above;
            // `SetTimer` with `lpTimerFunc: None` posts `WM_TIMER`
            // through the normal message queue to `wndproc` rather than
            // calling a raw function pointer, so there is no
            // callback-signature precondition here.
            unsafe {
                SetTimer(Some(hwnd), CARET_BLINK_TIMER_ID, period_ms, None);
            }
        }

        // Arm the one-shot smoke-check timer, if enabled. See the
        // module doc's "Headless smoke mode" section and
        // `run_smoke_check`'s `WM_TIMER` handler in `wndproc` below.
        {
            // SAFETY: same as the `attach_surface` borrow above —
            // `state_ptr` is valid and not concurrently referenced here.
            let ws: &WindowState<A> = unsafe { &*state_ptr };
            if let Some(cfg) = &ws.smoke {
                // SAFETY: `hwnd` is the live window; `SetTimer` with
                // `lpTimerFunc: None` posts `WM_TIMER` through the normal
                // message queue to `wndproc` rather than calling a raw
                // function pointer, so there is no callback-signature
                // precondition here.
                unsafe {
                    SetTimer(Some(hwnd), SMOKE_TIMER_ID, cfg.after_ms as u32, None);
                }
            }
        }

        // Dispatch `argv` (skipping `argv[0]`, the executable path
        // itself) as an `OpenRequested` right away, unconditionally —
        // independent of `RunConfig::single_instance`, which only gates
        // *runtime* forwarding from a second launch. A document app
        // registered as a file/URL handler is launched with the
        // file/URL as a plain command-line argument the same way on its
        // very first run as on every subsequent one, so this needs no
        // opt-in.
        {
            let args: Vec<String> = std::env::args().skip(1).collect();
            if !args.is_empty() {
                // SAFETY: same as the smoke-timer borrow just above.
                let ws: &WindowState<A> = unsafe { &*state_ptr };
                // `dispatch` (via `dispatch_with`) acts on `Reaction::Exit`
                // itself — `DestroyWindow` posts `WM_QUIT` via
                // `WM_DESTROY`, so the message loop (now driven by
                // `WinRunner`) still sees it immediately and exits cleanly.
                dispatch(ws, hwnd, classify_open_args(args));
            }
        }

        Ok((hwnd, state_ptr, smoke_failed))
    }

    /// A non-blocking, steppable Win32 message-loop runner.
    ///
    /// Mirrors [`crate::tui::run::TuiRunner`] and
    /// [`crate::gtk::run::GtkRunner`]'s shape: [`WinRunner::new`] /
    /// [`WinRunner::new_with`] create the window (via [`create_window`])
    /// but never block; [`WinRunner::step`] drains whatever Win32
    /// messages are already queued and returns immediately;
    /// [`WinRunner::pump`] blocks for up to a given timeout waiting for
    /// the next message (via `MsgWaitForMultipleObjects`) before
    /// draining. [`run_inner`]'s blocking `run()`/`run_with()` entry
    /// points are now just `loop { pump(IDLE_POLL_CEILING)? }`.
    ///
    /// # Thread affinity
    ///
    /// Must be constructed and stepped from one thread only — see
    /// [`create_window`]'s `# Safety` doc. This is enforced by the type
    /// system with no explicit `unsafe impl` needed: `HWND` wraps a raw
    /// pointer (`*mut c_void`) and `state_ptr` is itself a raw pointer,
    /// so `WinRunner` is automatically `!Send`/`!Sync`.
    /// [`WinBackend::waker`](crate::win::backend::WinBackend::waker),
    /// by contrast, is explicitly safe to call from *any* thread — that
    /// is how a background thread nudges this runner's thread without
    /// busy-polling.
    pub struct WinRunner<A: AppLogic + 'static> {
        hwnd: HWND,
        state_ptr: *mut WindowState<A>,
        smoke_failed: Rc<Cell<bool>>,
        /// Set once `WM_QUIT` has been observed and `state_ptr` freed.
        /// Further `step`/`pump` calls become no-ops that report
        /// [`StepOutcome::Exited`] instead of touching the dangling
        /// pointer again.
        finished: bool,
        /// Backend-neutral waker [`Self::attach_control`] hands to
        /// [`control::channel`], captured in [`Self::new_with`] while
        /// `state_ptr` is still provably live rather than re-derived from
        /// it later — the same shape
        /// [`crate::macos::run::MacRunner`]'s `_boot.waker` field uses.
        /// Cloning an `Arc` is cheap enough to pay even when no caller
        /// ever attaches a control channel.
        #[cfg(feature = "control")]
        waker: std::sync::Arc<dyn Fn(crate::UserPayload) + Send + Sync>,
        /// See [`Self::attach_control`]. `None` until a caller opts in —
        /// most apps never do, so this stays a plain `Option` rather than
        /// an always-constructed channel nobody drains. Drained once per
        /// [`Self::run_one`] iteration by `service_control`, above.
        #[cfg(feature = "control")]
        control: Option<ControlPort>,
    }

    impl<A: AppLogic + 'static> WinRunner<A> {
        /// # Safety
        ///
        /// See [`create_window`]'s `# Safety` doc — must be called on,
        /// and the returned `WinRunner` must be stepped from, a single
        /// thread.
        pub unsafe fn new(app: A) -> windows::core::Result<Self> {
            // SAFETY: delegates to `new_with`, which carries the exact
            // same single-thread contract documented on this function's
            // own `# Safety` doc above.
            unsafe { Self::new_with(app, &RunConfig::default()) }
        }

        /// # Safety
        ///
        /// See [`create_window`]'s `# Safety` doc.
        pub unsafe fn new_with(app: A, config: &RunConfig) -> windows::core::Result<Self> {
            // SAFETY: forwards this function's own `# Safety` contract
            // (documented above) unchanged to `create_window`.
            let created = unsafe {
                create_window(
                    app,
                    &config.title,
                    config.app_icon.as_ref(),
                    config.window_size(),
                    config.custom_caption,
                )?
            };
            let (hwnd, state_ptr, smoke_failed) = created;
            // Capture the waker now, while `state_ptr` is provably live
            // (it was just returned by `create_window` above) — see
            // `Self::waker`'s doc for why `attach_control` does not
            // re-derive this from `state_ptr` itself.
            #[cfg(feature = "control")]
            let waker = {
                // SAFETY: `state_ptr` was just produced by `create_window`
                // on this same line and has not been freed or otherwise
                // invalidated yet.
                let ws: &WindowState<A> = unsafe { &*state_ptr };
                ws.state.borrow().backend.waker()
            };
            Ok(Self {
                hwnd,
                state_ptr,
                smoke_failed,
                finished: false,
                #[cfg(feature = "control")]
                waker,
                #[cfg(feature = "control")]
                control: None,
            })
        }

        /// Attach a backend-neutral control channel (see
        /// [`crate::control`]'s module doc) to this runner, returning the
        /// cloneable [`ControlHandle`] a thread that does not own this
        /// event loop uses to drive it — snapshot the current
        /// [`crate::A11yTree`], route an assistive-technology-style
        /// action against it, or synthesize key input through the same
        /// pipeline real keyboard input goes through (see
        /// [`super::control_dispatch`]'s doc). Serviced once per
        /// [`Self::step`]/[`Self::pump`] call, in [`Self::run_one`] — the
        /// Win-GUI counterpart of
        /// [`crate::tui::run::TuiRunner::attach_control`]/
        /// [`crate::gtk::run::GtkRunner::attach_control`]/
        /// [`crate::macos::run::MacRunner::attach_control`]. Replaces any
        /// previously attached channel — only the most recently attached
        /// one is serviced. Safe to call at any point in this runner's
        /// lifetime, including after it has observed `WM_QUIT` — it only
        /// clones [`Self::waker`], never touches `state_ptr`, so there is
        /// no dangling-pointer concern even though [`Self::finish`] may
        /// already have freed it. A channel attached that late is simply
        /// never serviced, since nothing left calls [`Self::step`]/
        /// [`Self::pump`].
        ///
        /// Repaint latency is one `step`/`pump` turn deeper than
        /// [`crate::tui::run::TuiRunner::attach_control`]: a request that
        /// yields [`Reaction::Redraw`] only calls `InvalidateRect` in the
        /// servicing turn, so the actual repaint happens on `WM_PAINT` in
        /// the *next* turn. A caller pairing an `Act` with a `Snapshot`
        /// should pump twice, not once, before reading the fresh frame.
        #[cfg(feature = "control")]
        #[cfg_attr(docsrs, doc(cfg(feature = "control")))]
        pub fn attach_control(&mut self) -> ControlHandle {
            let (handle, port) = control::channel(self.waker.clone());
            self.control = Some(port);
            handle
        }

        /// Drain any Win32 messages already queued and return
        /// immediately — never blocks. The non-blocking half of the
        /// `step()`/`pump()` seam (see `crate::runner`'s module doc).
        pub fn step(&mut self) -> windows::core::Result<StepOutcome> {
            self.run_one(None)
        }

        /// Block for up to `timeout` waiting for the next Win32 message
        /// (via `MsgWaitForMultipleObjects`), then drain whatever is
        /// queued. Returns early the moment a message arrives — `timeout`
        /// is a ceiling, not a fixed sleep.
        pub fn pump(&mut self, timeout: Duration) -> windows::core::Result<StepOutcome> {
            self.run_one(Some(timeout))
        }

        fn run_one(&mut self, block_for: Option<Duration>) -> windows::core::Result<StepOutcome> {
            if self.finished {
                return Ok(StepOutcome::Exited);
            }

            if let Some(timeout) = block_for {
                let timeout_ms = timeout.as_millis().min(u32::MAX as u128) as u32;
                // SAFETY: `phandles: None` with `fwaitall: false` just
                // waits on the calling thread's own message queue (via
                // `dwwakemask`); no handles are passed so there is
                // nothing for the caller to keep alive. The return value
                // is deliberately not matched on: `WAIT_TIMEOUT` just
                // means the `PeekMessageW` drain below finds nothing to
                // do, which is the correct, harmless outcome for a
                // `pump()` whose ceiling elapsed with no message.
                unsafe {
                    let _ = MsgWaitForMultipleObjects(None, false, timeout_ms, QS_ALLINPUT);
                }
            }

            let mut msg = MSG::default();
            loop {
                // SAFETY: `msg` is stack-local and live for the whole
                // loop; `hwnd: None` means "any message belonging to a
                // window owned by this thread", which is exactly the
                // one window this runner created on this same thread
                // (this type's thread-affinity contract, documented on
                // `new`/`new_with`).
                let peeked = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) };
                let has_message = peeked.as_bool();
                if !has_message {
                    // Drain whatever a background thread queued via
                    // `Self::attach_control`'s `ControlHandle` since the
                    // last iteration — a no-op until something attaches.
                    // Only reached once the native-message queue is
                    // empty, same cadence as `TuiRunner::run_one`'s
                    // control drain relative to its own native-event
                    // batch.
                    #[cfg(feature = "control")]
                    if self.drain_control() == Reaction::Exit {
                        // `apply_reaction`'s `DestroyWindow` call inside
                        // `drain_control` already ran synchronously,
                        // which posted `WM_QUIT` onto this thread's
                        // queue via `WM_DESTROY`'s handler — loop back
                        // to pick it up in this same call rather than
                        // waiting for the next `step`/`pump`.
                        continue;
                    }
                    return Ok(StepOutcome::Continue);
                }
                if msg.message == WM_QUIT {
                    self.finish();
                    return Ok(StepOutcome::Exited);
                }
                // SAFETY: `msg` was just populated by the successful
                // `PeekMessageW` above; both calls route it back into
                // `wndproc::<A>` on this same thread, which is exactly
                // what `state_ptr` (stored in `GWLP_USERDATA`) is alive
                // for.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        /// Service [`Self::control`] against this runner's live
        /// `state_ptr`, applying the resulting [`Reaction`] through
        /// [`service_control`] — a no-op returning [`Reaction::Continue`]
        /// if nothing has attached via [`Self::attach_control`] yet.
        #[cfg(feature = "control")]
        fn drain_control(&self) -> Reaction {
            let Some(port) = &self.control else {
                return Reaction::Continue;
            };
            // SAFETY: `state_ptr` is valid — this is only reached from
            // `run_one`, which already returns early for a `finished`
            // runner above, so `state_ptr` has not yet been freed.
            let ws: &WindowState<A> = unsafe { &*self.state_ptr };
            service_control(ws, self.hwnd, port)
        }

        /// Idempotent: frees `state_ptr` (if not already freed) and
        /// marks `self` finished. Called both when `WM_QUIT` is observed
        /// in `run_one` and from `Drop` for a runner dropped before the
        /// app asked to exit.
        fn finish(&mut self) {
            if self.finished {
                return;
            }
            self.finished = true;
            // SAFETY: `WM_DESTROY`'s handler is the only other place
            // that could still touch `state_ptr`, and it doesn't — by
            // the time this runs (either `WM_QUIT` observed, or `Drop`
            // tearing down a runner that never saw one) there is no
            // `wndproc` invocation left that could observe this free.
            drop(unsafe { Box::from_raw(self.state_ptr) });
        }
    }

    impl<A: AppLogic + 'static> Drop for WinRunner<A> {
        fn drop(&mut self) {
            if !self.finished {
                // Ask the window to close; `WM_DESTROY`'s `PostQuitMessage`
                // then leaves a `WM_QUIT` in the queue that nothing will
                // ever drain, which is fine — the queue itself is torn
                // down with the thread/window.
                //
                // SAFETY: `self.hwnd` is live (`finished` is only set
                // after this same `DestroyWindow` or an equivalent
                // app-initiated one has already run).
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            self.finish();
        }
    }

    /// # Safety
    ///
    /// Must run on the thread that will pump the returned message loop
    /// to completion — see [`create_window`]'s `# Safety` doc, which
    /// this function inherits unchanged.
    ///
    /// Returns `Ok(smoke_ok)` rather than plain `Ok(())`:
    /// `smoke_ok` is always `true` unless `QUADRAUI_WIN_SMOKE_MS` armed
    /// the headless smoke check and it found a failure — see the module
    /// doc's "Headless smoke mode" section and [`run_smoke_check`].
    unsafe fn run_inner<A: AppLogic + 'static>(
        app: A,
        config: &super::RunConfig,
    ) -> windows::core::Result<bool> {
        // SAFETY: forwards this function's own `# Safety` contract
        // (documented above) unchanged to `WinRunner::new_with`.
        let mut runner = unsafe { WinRunner::new_with(app, config)? };
        while let StepOutcome::Continue = runner.pump(crate::runtime::IDLE_POLL_CEILING)? {}
        Ok(!runner.smoke_failed.get())
    }

    /// Dispatch `event` through [`super::dispatch_event`] (the shared
    /// pre-processing funnel — ActivityBar keyboard-focus redirect,
    /// Tab/Shift+Tab focus cycling, global accelerator matching, then
    /// `app.handle`), then honour the returned outcome via
    /// [`dispatch_with`]: a redraw invalidates the whole client area
    /// so the next message-loop iteration repaints via `WM_PAINT`, and
    /// an exit destroys the window there — `dispatch_with` is the
    /// single place any caller's `Reaction` gets acted on.
    ///
    /// Routes the `state.borrow_mut()` that spans `super::dispatch_event`
    /// through `super::guarded_call(&ws.state, &ws.pump_depth, ...)` so
    /// a reentrant message is ceded to `DefWindowProcW` rather than
    /// panicking on a double `borrow_mut()`. When that happens,
    /// `dispatch` returns `Reaction::Continue` for the dropped message:
    /// no redraw, no exit, matching every other message this `wndproc`
    /// doesn't otherwise handle.
    fn dispatch<A: AppLogic>(ws: &WindowState<A>, hwnd: HWND, event: UiEvent) -> Reaction {
        dispatch_with(ws, hwnd, |backend, app| {
            super::dispatch_event(event, backend, app)
        })
    }

    /// [`dispatch`]'s generalisation: runs `f` — any of `super::dispatch_event`,
    /// [`super::route_mouse_down`], [`super::route_mouse_move`], or
    /// [`super::route_mouse_up`] — under the same `guarded_call`
    /// re-entrancy guard and `InvalidateRect`-on-redraw handling `dispatch`
    /// already provided. `dispatch` itself is now a one-line wrapper around
    /// this; the mouse handlers below call this directly so a `MouseDown`/
    /// `MouseMoved`/`MouseUp` message routes through the shared
    /// `dispatch_click`/`dispatch_mouse_drag`/`dispatch_mouse_up` pipeline
    /// (text-region hit-testing, scrollbar drags) before any resulting
    /// event reaches `dispatch_event` — the same split `gtk::run`'s signal
    /// handlers keep between click-routing and `dispatch_event`'s own
    /// pre-processing.
    fn dispatch_with<A: AppLogic>(
        ws: &WindowState<A>,
        hwnd: HWND,
        f: impl FnOnce(&mut WinBackend, &mut A) -> super::EventOutcome,
    ) -> Reaction {
        let outcome = super::guarded_call(&ws.state, &ws.pump_depth, |run_state| {
            let RunState { app, backend } = run_state;
            f(backend, app)
        });
        let Some(outcome) = outcome else {
            return Reaction::Continue;
        };
        let reaction = match outcome {
            super::EventOutcome::Continue => Reaction::Continue,
            super::EventOutcome::Redraw => Reaction::Redraw,
            super::EventOutcome::RedrawAfter(delay) => Reaction::RedrawAfter(delay),
            super::EventOutcome::Exit => Reaction::Exit,
        };
        apply_reaction(ws, hwnd, reaction)
    }

    /// Act on a [`Reaction`] against the live window — the shared tail
    /// [`dispatch_with`] above and [`service_control`] below both funnel
    /// into, so a `Reaction` reaches the same `InvalidateRect`/
    /// `request_frame_in`/`DestroyWindow` handling regardless of whether
    /// it came from real Win32 input or a serviced
    /// [`crate::control::ControlPort`] request.
    fn apply_reaction<A: AppLogic>(
        ws: &WindowState<A>,
        hwnd: HWND,
        reaction: Reaction,
    ) -> Reaction {
        // Arm the scheduled-wake timer and report `Continue` upward —
        // the collapse applied to `EventOutcome::RedrawAfter`, shared by
        // `dispatch_with` and `service_control`.
        let reaction = match reaction {
            Reaction::RedrawAfter(delay) => {
                ws.state.borrow().backend.request_frame_in(delay);
                Reaction::Continue
            }
            other => other,
        };
        if reaction == Reaction::Redraw {
            // SAFETY: `hwnd` is a caller-supplied still-live window (every
            // call site passes the `hwnd` `wndproc` was itself invoked
            // with, or — for `service_control` — the same `hwnd` the
            // owning `WinRunner` created); `InvalidateRect` takes only
            // handles/rects, no raw pointer arithmetic.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        // This is the only place a `Reaction::Exit` gets acted on: every
        // `wndproc` arm that routes through `dispatch`/`dispatch_with`,
        // and every serviced control request, gets the exit handled
        // here, so an app returning `Exit` from any of them — a
        // drawn-menu "Quit" click delivered as `WM_LBUTTONUP`, `:q` via
        // `WM_KEYDOWN`, a control-channel `Act` routed to the same
        // "Quit" button, just as much as `WM_CLOSE` — tears the window
        // down the same way.
        if reaction == Reaction::Exit {
            // SAFETY: `hwnd` is a caller-supplied still-live window (see
            // above); `DestroyWindow` re-enters `wndproc` synchronously
            // for `WM_DESTROY`/`WM_NCDESTROY` on this same thread, which
            // is fine — `ws`/`state_ptr` stay valid for the whole of
            // the owning `WinRunner`'s lifetime, and a second
            // `DestroyWindow` on an already-destroyed handle (e.g. if a
            // caller also checks the returned `Reaction` itself) just
            // fails harmlessly.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        reaction
    }

    /// Service whatever a background thread queued via
    /// [`WinRunner::attach_control`]'s [`ControlHandle`] since the last
    /// call — every [`UiEvent`] a request synthesizes dispatches through
    /// [`super::control_dispatch`], the same pre-processing pipeline
    /// real Win32 input goes through (see that function's doc), and the
    /// resulting [`Reaction`] is applied through [`apply_reaction`], the
    /// same tail `dispatch_with` uses for real input. Called from
    /// [`WinRunner::run_one`] once per non-blocking drain, mirroring
    /// `TuiRunner::attach_control`'s once-per-`step`/`pump` cadence and
    /// `GtkRunner::attach_control`'s once-per-main-context-iteration one.
    #[cfg(feature = "control")]
    fn service_control<A: AppLogic>(
        ws: &WindowState<A>,
        hwnd: HWND,
        port: &ControlPort,
    ) -> Reaction {
        let reaction = super::guarded_call(&ws.state, &ws.pump_depth, |run_state| {
            let RunState { app, backend } = run_state;
            port.service(app, backend, super::control_dispatch)
        })
        .unwrap_or(Reaction::Continue);
        apply_reaction(ws, hwnd, reaction)
    }

    /// Fire [`AppLogic::tick`] — the target of both the
    /// [`crate::win::backend::FRAME_TIMER_ID`] `WM_TIMER` arm (once the timer
    /// [`crate::win::backend::WinBackend::request_frame_in`] armed has
    /// elapsed) and the [`IDLE_POLL_TIMER_ID`] arm (the unconditional
    /// `IDLE_POLL_CEILING` safety net). Deferred work that only marks
    /// state dirty with no explicit `Reaction::RedrawAfter`/
    /// `request_frame_in` of its own still gets picked up within
    /// `IDLE_POLL_CEILING`, same as on every other backend — see
    /// [`AppLogic::tick`]'s per-backend table.
    fn tick<A: AppLogic>(ws: &WindowState<A>, hwnd: HWND) -> Reaction {
        let reaction = super::guarded_call(&ws.state, &ws.pump_depth, |run_state| {
            let RunState { app, backend } = run_state;
            app.tick(backend)
        });
        let Some(reaction) = reaction else {
            return Reaction::Continue;
        };
        match reaction {
            // SAFETY: same as `dispatch_with`'s identical call above —
            // `hwnd` is caller-supplied and still live.
            Reaction::Redraw => unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            },
            Reaction::RedrawAfter(delay) => {
                ws.state.borrow().backend.request_frame_in(delay);
            }
            // Mirrors `dispatch_with`'s `DestroyWindow` handling: `tick`
            // is reached from both the scheduled-wake timer and the
            // unconditional idle-poll safety net (this function's own
            // doc), and both need an app's `Exit` to tear the window down.
            Reaction::Exit => {
                // SAFETY: same as `dispatch_with`'s identical call above
                // — `hwnd` is caller-supplied and still live.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            Reaction::Continue => {}
        }
        reaction
    }

    /// Fired once by [`wndproc`]'s `WM_TIMER` handler `cfg.after_ms`
    /// after the window is shown — see the module doc's "Headless smoke
    /// mode" section. No-ops (does nothing, sets nothing) if `ws.smoke`
    /// is `None`, though in practice the `WM_TIMER` handler never fires
    /// without it (no timer is ever armed unless `ws.smoke.is_some()`).
    ///
    /// This *is* the headless smoke harness's own diagnostic output,
    /// opt-in via `QUADRAUI_WIN_SMOKE_MS`, never reached by a host
    /// embedding a live quadraui backend — so printing here doesn't
    /// fight the crate-wide `print_stderr` deny's actual purpose.
    #[allow(clippy::print_stderr)]
    fn run_smoke_check<A: AppLogic>(ws: &WindowState<A>, hwnd: HWND) {
        let Some(cfg) = ws.smoke.as_ref() else {
            return;
        };

        let mut rect = RECT::default();
        // SAFETY: `rect` is stack-local and outlives the call; `hwnd` is
        // caller-supplied and still live (this only runs from the
        // `WM_TIMER` handler while `wndproc` is dispatching for it).
        let (width, height) = unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
            (rect.right - rect.left, rect.bottom - rect.top)
        };
        if !smoke_size_ok(width, height, SMOKE_MIN_WIDTH, SMOKE_MIN_HEIGHT) {
            eprintln!(
                "quadraui smoke: client area size looks broken ({width}x{height}px, expected \
                 at least {SMOKE_MIN_WIDTH}x{SMOKE_MIN_HEIGHT}px) — this is the quadraui#437 \
                 tiny-window regression class"
            );
            ws.smoke_failed.set(true);
        }

        if let Some(text) = &cfg.paste_text {
            let read_back = {
                let state = ws.state.borrow();
                let clipboard = state.backend.services().clipboard();
                clipboard.write_text(text);
                clipboard.read_text()
            };
            if !smoke_clipboard_round_trip_ok(text, read_back.as_deref()) {
                eprintln!(
                    "quadraui smoke: OS clipboard round-trip failed — wrote {text:?}, read back \
                     {read_back:?}"
                );
                ws.smoke_failed.set(true);
            } else {
                // Also exercise the real Ctrl-V interception path
                // (the exact code `WM_CHAR`'s live dispatch calls) —
                // mirrors `gtk::run::schedule_smoke_check`'s identical
                // follow-up dispatch. Note: the return value below isn't
                // inspected, so this alone can't distinguish "recognised
                // as paste" from "fell through to `app.handle`
                // unchanged" — it only guards against a panic in the
                // interception path itself. The predicate's actual
                // matching behavior is covered by `crate::desktop`'s
                // pure-predicate unit tests, not here.
                dispatch(
                    ws,
                    hwnd,
                    UiEvent::KeyPressed {
                        key: Key::Char('v'),
                        modifiers: Modifiers {
                            ctrl: true,
                            shift: false,
                            alt: false,
                            cmd: false,
                        },
                        repeat: false,
                    },
                );
            }
        }
    }

    /// Decode a `WM_DROPFILES` `HDROP` into the dropped file paths plus
    /// the client-area device-pixel drop position.
    ///
    /// `DragQueryFileW(hdrop, u32::MAX, None)` is the documented sentinel
    /// for "return the number of dropped files" rather than a path;
    /// `DragQueryFileW(hdrop, i, None)` (for a real index) returns the
    /// required buffer length (UTF-16 code units, excluding the NUL
    /// terminator) so the buffer can be sized exactly before the real
    /// call fills it. `DragFinish` releases the `HDROP` — per its own
    /// docs the handle is invalid afterwards, so this is the only
    /// function allowed to touch it, and it always runs before
    /// returning.
    fn paths_from_dropfiles(hdrop: HDROP) -> (Vec<std::path::PathBuf>, i16, i16) {
        let mut pt = POINT::default();
        // SAFETY: `hdrop` is the live `HDROP` this `WM_DROPFILES` message
        // carried; `DragQueryPoint` doesn't consume it.
        unsafe {
            let _ = DragQueryPoint(hdrop, &mut pt);
        }

        // SAFETY: `hdrop` is still valid — `DragFinish` hasn't run yet.
        let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            // SAFETY: `hdrop`/`i` valid; `None` just asks for the
            // required length.
            let len = unsafe { DragQueryFileW(hdrop, i, None) };
            let mut buf = vec![0u16; len as usize + 1];
            // SAFETY: `buf` is sized to hold `len` code units plus the
            // NUL terminator `DragQueryFileW` writes.
            let written = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf[..])) };
            buf.truncate(written as usize);
            paths.push(std::path::PathBuf::from(String::from_utf16_lossy(&buf)));
        }

        // SAFETY: `hdrop` came from this `WM_DROPFILES` message and has
        // not been finished yet; this is its one and only `DragFinish`.
        unsafe {
            DragFinish(hdrop);
        }

        (paths, pt.x as i16, pt.y as i16)
    }

    /// The actual work of `wndproc`'s `WM_SIZE` arm — `resize_surface`,
    /// debounce `note`, (re)arm [`RESIZE_TIMER_ID`], `InvalidateRect` —
    /// factored out so the resync path (below) can run the
    /// identical sequence against a size read from `GetClientRect` rather
    /// than `WM_SIZE`'s own `lparam`, once a ceded `WM_SIZE`/
    /// `WM_DPICHANGED` notification needs replaying after the fact. See
    /// `WindowState::pending_resize_resync`'s doc for why that replay is
    /// necessary at all.
    fn apply_resize<A: AppLogic>(ws: &WindowState<A>, hwnd: HWND, width: u32, height: u32) {
        let viewport = {
            let mut s = ws.state.borrow_mut();
            // Recreate the render target first if a prior `EndDraw`
            // failure (see `backend.rs`'s `end_frame`) dropped it —
            // `resize_surface` alone is a no-op on the render-target side
            // while `surface` is `None`.
            let _ = s.backend.ensure_surface();
            // Best-effort: a failed resize (device lost mid-drag) leaves
            // the old-sized target in place for this frame; the next
            // `WM_PAINT`/`WM_SIZE` tries `ensure_surface` again.
            let _ = s.backend.resize_surface(width, height);
            s.backend.viewport()
        };
        // Debounce the `WindowResized` *dispatch* to the app
        // — painting stays live regardless, via
        // `resize_surface` above and `InvalidateRect` below on every call.
        // `note()` stashes the latest size; `SetTimer` (re)arms the
        // shared `RESIZE_TIMER_ID` timer, which Win32 resets rather than
        // stacking when it's already pending on this `hwnd` — so a live
        // resize drag keeps pushing the deadline out and only the final
        // `WM_TIMER`, once the drag settles for `RESIZE_SETTLE`, actually
        // fires and dispatches.
        ws.resize_debouncer.borrow_mut().note(viewport);
        // SAFETY: `hwnd` is this dispatch's own window; `SetTimer` with
        // `lpTimerFunc: None` posts `WM_TIMER` through the normal message
        // queue rather than invoking a raw function pointer.
        unsafe {
            SetTimer(
                Some(hwnd),
                RESIZE_TIMER_ID,
                RESIZE_SETTLE.as_millis() as u32,
                None,
            );
        }
        // SAFETY: `hwnd` is this dispatch's own window; `InvalidateRect`
        // takes only handles/rects.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    /// Replays a `WM_SIZE`/`WM_DPICHANGED` notification that
    /// the top-of-`wndproc` `pump_depth.is_pumping()` check ceded
    /// to `DefWindowProcW` instead of handling, because it arrived
    /// re-entrantly while a `super::guarded_call` borrow was already live
    /// on this thread (chiefly: `ShowWindow(SW_MAXIMIZE)`, called
    /// synchronously from `WinBackend::toggle_window_maximize` inside
    /// `app.handle`, sends `WM_SIZE` before it returns). Called from the
    /// top of `wndproc`, *after* the `is_pumping()` check has already
    /// confirmed no guard is live — so `ws.state.borrow_mut()` here can't
    /// collide with anything, and `GetClientRect` reads the real, settled
    /// post-maximize/post-DPI-change size rather than whatever `lparam`
    /// the (ceded, now-stale) original message carried.
    fn resync_pending_resize<A: AppLogic>(ws: &WindowState<A>, hwnd: HWND) {
        if !ws.pending_resize_resync.replace(false) {
            return;
        }
        let mut rect = RECT::default();
        // SAFETY: `rect` is stack-local and outlives this call; `hwnd` is
        // caller-supplied and still live.
        let (width, height) = unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
            // `GetClientRect` always yields `left`/`top` of `0`, so
            // `right`/`bottom` are the client size and never negative —
            // the cast to `u32` is a plain narrow, not a truncation of a
            // meaningfully negative value.
            (
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32,
            )
        };
        apply_resize(ws, hwnd, width, height);
        // The `WM_SIZE`/`WM_DPICHANGED` being replayed is the one ceded
        // while re-entrant (see this function's doc), so
        // `ws.window_tristate` still holds the state from *before* the
        // transition it announced. Dispatch from here, exactly as the live
        // `WM_SIZE` arm does: the ceded message may have been
        // WM-initiated (a user double-clicking the title bar while a
        // modal pump is running), and dropping it would swallow that
        // transition entirely. `dispatch_window_state_change` compares
        // against the cached tri-state first, so an app-initiated
        // transition reports the snapshot the app just asked for and a
        // no-op resize reports nothing at all.
        dispatch_window_state_change(ws, hwnd);
    }

    /// Re-queries the window's current `(maximized, fullscreen, minimized)`
    /// tri-state directly from Win32 — `IsZoomed`/`IsIconic`, not `WM_SIZE`'s
    /// `wParam` — and stores it in `ws.window_tristate` unconditionally.
    /// Returns the new tri-state so [`dispatch_window_state_change`] can
    /// compare it against the prior value without a second read.
    ///
    /// `IsZoomed`/`IsIconic` rather than `wParam`: `WM_SIZE` also delivers
    /// `SIZE_MAXSHOW`/`SIZE_MAXHIDE` (an *other* window's maximize/restore
    /// affecting this one's visibility) alongside `SIZE_MAXIMIZED`/
    /// `SIZE_MINIMIZED`/`SIZE_RESTORED`; treating those as "not maximized,
    /// not minimized" via a live state query is correct for all five cases
    /// a plain wparam-equality check would not be.
    ///
    /// `IsZoomed` reports `WS_MAXIMIZE`, which Win32 keeps set while a
    /// maximized window is minimized (so that restoring it returns it to
    /// maximized). Minimizing a maximized window therefore yields
    /// `(maximized: true, minimized: true)` — both flags true at once, as
    /// [`UiEvent::WindowStateChanged`]'s own doc records.
    fn refresh_window_tristate<A: AppLogic>(ws: &WindowState<A>, hwnd: HWND) -> (bool, bool, bool) {
        // SAFETY: `hwnd` is this dispatch's own window; `IsZoomed`/
        // `IsIconic` take only a handle.
        let maximized = unsafe { IsZoomed(hwnd) }.as_bool();
        // SAFETY: same as the `IsZoomed` query above.
        let minimized = unsafe { IsIconic(hwnd) }.as_bool();
        // `window()` takes `&mut self`, so this borrow must be dropped
        // (the block ends here) before any later borrow (e.g. `dispatch`'s
        // `app.handle`) is taken.
        let fullscreen = {
            let mut s = ws.state.borrow_mut();
            s.backend
                .window()
                .and_then(|w| w.is_fullscreen().ok())
                .unwrap_or(false)
        };
        let tristate = (maximized, fullscreen, minimized);
        ws.window_tristate.set(tristate);
        tristate
    }

    /// Dispatches [`UiEvent::WindowStateChanged`] when the window's live
    /// `(maximized, fullscreen, minimized)` tri-state (see
    /// [`refresh_window_tristate`]) crossed a boundary the app hasn't
    /// already seen — skipping the dispatch for an ordinary resize drag
    /// that leaves all three flags unchanged.
    ///
    /// Called from the top-level `WM_SIZE` match arm below and from
    /// [`resync_pending_resize`], which replays a `WM_SIZE` that arrived
    /// re-entrantly while `pump_depth` was pumping. Both paths are
    /// dispatching paths because a deferred `WM_SIZE` can be either
    /// app-initiated (`WinBackend::toggle_window_maximize` /
    /// `WindowControl::set_fullscreen` calling `ShowWindow` from inside
    /// `app.handle`) or WM-initiated (the user double-clicking the title
    /// bar while a modal pump runs), and the two are indistinguishable
    /// once the message has been ceded to `DefWindowProcW`. The event is
    /// a state snapshot, so emitting it for an app-initiated transition
    /// is accurate rather than spurious, and the tri-state comparison
    /// keeps a plain resize drag from emitting anything at all.
    fn dispatch_window_state_change<A: AppLogic>(ws: &WindowState<A>, hwnd: HWND) {
        let previous = ws.window_tristate.get();
        let tristate = refresh_window_tristate(ws, hwnd);
        if previous == tristate {
            return;
        }
        let (maximized, fullscreen, minimized) = tristate;
        dispatch(
            ws,
            hwnd,
            UiEvent::WindowStateChanged {
                maximized,
                fullscreen,
                minimized,
            },
        );
    }

    /// Longest setting name this decodes before giving up. Every real
    /// `SystemParametersInfo` area name (`"ImmersiveColorSet"`,
    /// `"Environment"`, `"intl"`, ...) is a handful of ASCII characters;
    /// this exists only to bound how far a forged, non-OS-originated
    /// `WM_SETTINGCHANGE` (any process in this session can `SendMessageW`
    /// one) can walk looking for a terminator it may never provide.
    const MAX_SETTING_NAME_LEN: usize = 256;

    /// Decodes `WM_SETTINGCHANGE`'s `lParam` — a pointer to a
    /// nul-terminated UTF-16 string naming the `SystemParametersInfo`
    /// area that changed — into an owned `String`. Returns an empty
    /// string for a null pointer (some `WM_SETTINGCHANGE` sends carry no
    /// name at all) or once [`MAX_SETTING_NAME_LEN`] `u16`s have been read
    /// without finding a terminator.
    ///
    /// # Safety
    ///
    /// `ptr`, if non-null, must be valid for reads of at least
    /// `min(MAX_SETTING_NAME_LEN, distance to its nul terminator)` `u16`s
    /// — the contract a genuine `WM_SETTINGCHANGE`'s `lParam` satisfies
    /// (OS-originated setting names are short and always terminated), and
    /// the one a forged same-session `SendMessageW` can still violate by
    /// pointing at fewer than `MAX_SETTING_NAME_LEN` readable `u16`s with
    /// no nul among them; the cap bounds how far such a message can read,
    /// it does not make an arbitrary pointer safe.
    unsafe fn decode_setting_name(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        // SAFETY: per this function's contract, within `MAX_SETTING_NAME_LEN`
        // `u16`s this either hits the nul terminator the contract
        // guarantees or the loop bound below stops the walk first.
        while len < MAX_SETTING_NAME_LEN && unsafe { *ptr.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `len` is at most `MAX_SETTING_NAME_LEN` and is either the
        // distance to the nul terminator just found or the loop bound
        // above, so `[ptr, ptr + len)` is in-bounds per the same contract.
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        String::from_utf16_lossy(slice)
    }

    /// The Win32 window procedure. Monomorphized once per concrete `A`
    /// (see module docs) so `RegisterClassExW` gets a real function
    /// pointer despite `run` being generic.
    ///
    /// # Safety
    ///
    /// Called only by Windows via `DispatchMessageW`/directly during
    /// `CreateWindowExW` (`WM_NCCREATE`), per the standard `WNDPROC`
    /// contract. `GWLP_USERDATA` is trusted to hold either `0` (no state
    /// yet — every message before `WM_NCCREATE` sets it) or a valid
    /// `*const WindowState<A>` that outlives every message this function
    /// will ever receive for this `hwnd` (guaranteed by `WinRunner::finish`
    /// freeing it only after `WM_QUIT` — for this same `hwnd` — has
    /// already been observed, or `run_inner`'s/`WinRunner::drop`'s
    /// teardown for an earlier exit).
    unsafe extern "system" fn wndproc<A: AppLogic + 'static>(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            // SAFETY: `WM_NCCREATE`'s `lparam` always points at a live
            // `CREATESTRUCTW` for the duration of this call — that's the
            // OS's own contract for this message.
            let cs = lparam.0 as *const CREATESTRUCTW;
            if !cs.is_null() {
                // SAFETY: `cs` was just null-checked and, per the comment
                // above, the OS guarantees it points at a live
                // `CREATESTRUCTW` for the duration of this `WM_NCCREATE`
                // dispatch; `lpCreateParams` is a plain field read.
                let create_params = unsafe { (*cs).lpCreateParams };
                // SAFETY: `hwnd` is this call's own window (`WM_NCCREATE`
                // is dispatched with the window that's still being
                // created); `SetWindowLongPtrW` stores an opaque `isize`
                // — no dereference happens here, only later reads via
                // `GetWindowLongPtrW` below, gated by this function's own
                // `# Safety` contract on what that stored value means.
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, create_params as isize);
                }
            }
            // SAFETY: `hwnd`/`msg`/`wparam`/`lparam` are this call's own
            // parameters, forwarded unchanged — `DefWindowProcW` is the
            // OS's own fallback handler and imposes no precondition beyond
            // "a live `wndproc` invocation", true by construction here.
            // Every other `DefWindowProcW` call in this function has the
            // same argument shape and the same justification; later ones
            // in this file just say "see `WM_NCCREATE`'s `DefWindowProcW`
            // above" rather than repeating this paragraph.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        // SAFETY: `hwnd` is this call's own window; `GWLP_USERDATA`
        // either still holds the `0` `WNDCLASSEXW`/`CreateWindowExW`
        // implicitly initialize it to, or the `*const WindowState<A>` the
        // `WM_NCCREATE` arm above stored — both are valid `isize` values
        // to read back, per `GetWindowLongPtrW`'s own contract. The cast
        // to `*const WindowState<A>` that follows is not itself unsafe;
        // it's only dereferenced past the `is_null()` check below.
        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowState<A>;
        if state_ptr.is_null() {
            // Messages Windows can send before `WM_NCCREATE` populates
            // `GWLP_USERDATA` (rare, but the contract allows it) — no
            // app/backend to dispatch to yet.
            //
            // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW` above.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        // SAFETY: see this function's contract above.
        let ws: &WindowState<A> = unsafe { &*state_ptr };

        // A message re-entering `wndproc` while a `super::
        // guarded_call` borrow (`dispatch`'s `app.handle`, or `WM_PAINT`'s
        // `app.render`, below) is already live on this same thread — see
        // `super::guarded_call`'s and `dispatch`'s docs for the hazard
        // this closes. Cede to the default window proc rather than ever
        // touching `ws.state` while that's a live possibility; the next
        // non-reentrant message (once the outer guarded call returns)
        // handles normally.
        //
        // `WM_SIZE`/`WM_DPICHANGED` are a one-shot state
        // notification, not input — unlike every other message this
        // cedes, there is no later arrival of the *same* notification to
        // fall back on, so ceding one silently loses it (the "stretched,
        // mis-hit-tested window after a drawn maximize button" bug this
        // issue reports). Record that a resync is owed instead; the
        // `resync_pending_resize` call below, run from the next
        // non-reentrant invocation of this function, replays it once it's
        // actually safe to touch `ws.state` again.
        if ws.pump_depth.is_pumping() {
            if msg == WM_SIZE || msg == WM_DPICHANGED {
                ws.pending_resize_resync.set(true);
            }
            // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW` above.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        // Replay any `WM_SIZE`/`WM_DPICHANGED` the branch
        // above deferred while a guarded call was in flight. Must run
        // before `match msg` below so a resize that settles exactly on
        // this message (e.g. this very message is the first `WM_PAINT`
        // after a maximize) still sees the corrected surface size.
        resync_pending_resize(ws, hwnd);

        match msg {
            WM_SIZE => {
                // `lparam`'s low/high words are the new client width/height
                // in pixels — the standard `WM_SIZE` payload shape.
                let (width, height) = size_from_lparam(lparam.0);
                apply_resize(ws, hwnd, width, height);
                dispatch_window_state_change(ws, hwnd);
                LRESULT(0)
            }
            WM_DPICHANGED => {
                // `wparam`'s low word is the new DPI (`x` and `y` are
                // always equal on Windows) — see `WM_DPICHANGED`'s docs.
                let scale = dpi_scale_from_wparam(wparam.0);
                {
                    let mut s = ws.state.borrow_mut();
                    s.backend.set_dpi_scale(scale);
                }
                // `lparam` points at Windows' suggested new window rect
                // for the new DPI — applying it keeps the window's
                // *physical* on-screen size roughly constant across the
                // monitor change instead of staying pinned to its old
                // pixel dimensions (which would now be the wrong physical
                // size on the new monitor).
                let suggested = lparam.0 as *const RECT;
                if !suggested.is_null() {
                    // SAFETY: `suggested` was just null-checked and, per
                    // `WM_DPICHANGED`'s documented contract, `lparam`
                    // points at a live `RECT` for the duration of this
                    // dispatch; `*suggested` is a plain-old-data copy, not
                    // a retained reference.
                    let r = unsafe { *suggested };
                    // SAFETY: `hwnd` is this dispatch's own window; `r`
                    // (copied above) supplies plain integer coordinates,
                    // no pointer.
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                dispatch(ws, hwnd, UiEvent::DpiChanged(scale));
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                if let Some(button) = win_mouse_button_for_message(msg, wparam.0) {
                    let (x, y) = point_from_lparam(lparam.0);
                    let scale = ws.state.borrow().backend.viewport().scale;
                    let modifiers = win_key_modifiers();
                    // Route through `dispatch_click` (text-region/
                    // scrollbar drag hit-testing) before `dispatch_event`'s
                    // own pre-processing, instead of handing the raw
                    // `MouseDown` straight to `dispatch` — see
                    // `dispatch_with`'s doc.
                    // `win_button_down` is an unconditional constructor —
                    // it always returns `MouseDown` — so this destructure
                    // can never take the `else` branch.
                    let UiEvent::MouseDown { position, .. } =
                        win_button_down(button, x, y, scale, modifiers)
                    else {
                        unreachable!("win_button_down always returns UiEvent::MouseDown")
                    };
                    dispatch_with(ws, hwnd, |backend, app| {
                        super::route_mouse_down(backend, app, position, button, modifiers)
                    });
                }
                // `WM_XBUTTONDOWN`/`WM_XBUTTONUP` are the one pair in this
                // group whose docs require returning `TRUE` when handled —
                // every other message here (and everywhere else in this
                // `wndproc`) wants `0`.
                if msg == WM_XBUTTONDOWN {
                    LRESULT(1)
                } else {
                    LRESULT(0)
                }
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {
                if let Some(button) = win_mouse_button_for_message(msg, wparam.0) {
                    let (x, y) = point_from_lparam(lparam.0);
                    let scale = ws.state.borrow().backend.viewport().scale;
                    // Route through `dispatch_mouse_up` (ends an
                    // in-progress scrollbar/text-selection drag) — see
                    // `dispatch_with`'s doc.
                    // `win_button_up` is an unconditional constructor — it
                    // always returns `MouseUp` — so this destructure can
                    // never take the `else` branch.
                    let UiEvent::MouseUp { position, .. } = win_button_up(button, x, y, scale)
                    else {
                        unreachable!("win_button_up always returns UiEvent::MouseUp")
                    };
                    dispatch_with(ws, hwnd, |backend, app| {
                        super::route_mouse_up(backend, app, position, button)
                    });
                }
                if msg == WM_XBUTTONUP {
                    LRESULT(1)
                } else {
                    LRESULT(0)
                }
            }
            WM_MOUSEMOVE => {
                let (x, y) = point_from_lparam(lparam.0);
                let scale = ws.state.borrow().backend.viewport().scale;
                let buttons = ButtonMask {
                    left: wparam.0 & MK_LBUTTON != 0,
                    right: wparam.0 & MK_RBUTTON != 0,
                    middle: wparam.0 & MK_MBUTTON != 0,
                };
                // Route through `dispatch_mouse_drag` so a
                // `TextSelection`/scrollbar drag armed by the button-down
                // handler above emits `TextSelectionChanged`/scroll events
                // — see `dispatch_with`'s doc.
                // `win_mouse_moved` is an unconditional constructor — it
                // always returns `MouseMoved` — so this destructure can
                // never take the `else` branch.
                let UiEvent::MouseMoved { position, .. } = win_mouse_moved(x, y, scale, buttons)
                else {
                    unreachable!("win_mouse_moved always returns UiEvent::MouseMoved")
                };
                dispatch_with(ws, hwnd, |backend, app| {
                    super::route_mouse_move(backend, app, position, buttons)
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                // Unlike every other mouse message, `WM_MOUSEWHEEL`'s
                // `lparam` carries **screen** coordinates — `ScreenToClient`
                // converts before handing off to `win_wheel_to_uievent`,
                // which (like every other translator here) expects
                // client-area pixels. See `super::events`' module docs.
                // Forward every message's own delta immediately and in full
                // — no per-axis accumulation, no gating on a full notch.
                // `win_wheel_to_uievent` already divides by `WHEEL_DELTA`
                // into a fractional-notch `ScrollDelta`, so a high-
                // resolution wheel/trackpad message smaller than one notch
                // still produces a proportional sub-row `UiEvent::Scroll`
                // rather than being withheld until several messages sum to
                // a full notch. This matches the GTK/macOS translators,
                // which likewise forward the native delta with only a
                // sign/precision cast (see `super::events`' module docs);
                // reducing any nonzero magnitude to a whole row is a
                // decision the shared `primitives::scrollbar::wheel_row_delta`
                // makes once for every backend, not something this
                // translator should pre-empt by withholding events.
                let raw_delta = wheel_delta_from_wparam(wparam.0);
                let horizontal = msg == WM_MOUSEHWHEEL;
                let (screen_x, screen_y) = point_from_lparam(lparam.0);
                let mut pt = POINT {
                    x: screen_x as i32,
                    y: screen_y as i32,
                };
                // SAFETY: `hwnd` is this dispatch's own window; `pt` is
                // stack-local and outlives the call, `ScreenToClient`
                // writes through it in place.
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut pt);
                }
                let scale = ws.state.borrow().backend.viewport().scale;
                // Reset the overlay scrollbar idle-fade clock on every
                // delta — same "every message, not just whole notches"
                // posture as the forwarding above — so the bar snaps to
                // full opacity for the hold window regardless of which
                // axis or precision this message carries. Mirrors
                // `macos::run`'s `scrollWheel:` handler.
                ws.state.borrow_mut().backend.note_scroll_activity();
                let event =
                    win_wheel_to_uievent(raw_delta, pt.x as i16, pt.y as i16, scale, horizontal);
                dispatch(ws, hwnd, event);
                LRESULT(0)
            }
            WM_KEYDOWN => {
                // `WM_KEYUP` isn't separately dispatched: quadraui's
                // `UiEvent` has no key-release variant (mirroring the GTK
                // translator, which only wires `key-press-event`) — a
                // future release-tracking need should add that variant
                // rather than inventing one here. `TranslateMessage` in
                // `WinRunner::run_one`'s drain loop reads the raw
                // `WM_KEYDOWN` from the queue regardless of what this arm
                // returns, so intercepting it here doesn't suppress the
                // `WM_CHAR` it generates for printable keys.
                // Truncate rather than trust the upper `WPARAM` bits are
                // zero — a virtual-key code is always a single byte, same
                // masking discipline `super::msg`'s decoders use for
                // `LPARAM`.
                let vk = (wparam.0 & 0xFF) as u32;
                let repeat = is_repeat_from_lparam(lparam.0);
                let modifiers = win_key_modifiers();
                if let Some(event) = wm_keydown_to_uievent(vk, modifiers, repeat) {
                    dispatch(ws, hwnd, event);
                }
                LRESULT(0)
            }
            WM_CHAR => {
                // `wparam`'s low word is the UTF-16 code unit
                // `TranslateMessage` resolved through the active keyboard
                // layout. Surrogate-pair characters (outside the BMP) are
                // dropped here — `char::from_u32` returns `None` for a
                // lone surrogate half — same scope boundary
                // `wm_char_to_uievent`'s docs describe.
                let repeat = is_repeat_from_lparam(lparam.0);
                // Truncate to the 16-bit code unit before widening — same
                // reasoning as `WM_KEYDOWN`'s `vk` above.
                if let Some(c) = char::from_u32((wparam.0 & 0xFFFF) as u32) {
                    let modifiers = win_key_modifiers();
                    if let Some(event) = wm_char_to_uievent(c, modifiers, repeat) {
                        dispatch(ws, hwnd, event);
                    }
                }
                LRESULT(0)
            }
            WM_SYSKEYDOWN => {
                // Alt-held twin of `WM_KEYDOWN` — fires for Alt+F4,
                // menu mnemonics, and any Alt accelerator an app
                // registers. Reuses the exact same translator; the only
                // new decision is what to do about `DefWindowProcW`.
                //
                // Deliberately forwarded to `DefWindowProcW` (not
                // swallowed by returning `LRESULT(0)`, unlike every other
                // handled arm in this `wndproc`): `DefWindowProcW`'s own
                // `WM_SYSKEYDOWN` handling is what turns Alt+F4 into
                // `WM_SYSCOMMAND(SC_CLOSE)` -> `WM_CLOSE` (see the
                // `WM_CLOSE` arm below, which owns the actual close/veto
                // decision via `UiEvent::WindowClose`) and what opens the
                // system menu on Alt+Space — this runner reimplements
                // neither. So `Alt+F4` reaches the app as a `KeyPressed`
                // (`NamedKey::F(4)`, `modifiers.alt == true`) *and* still
                // closes the window through the normal `WM_CLOSE` veto
                // path — an app that wants to prevent the close does so
                // there, exactly as it already vetoes a mouse-driven
                // close, not by intercepting this message.
                let vk = (wparam.0 & 0xFF) as u32;
                let repeat = is_repeat_from_lparam(lparam.0);
                let modifiers = win_key_modifiers();
                if let Some(event) = wm_keydown_to_uievent(vk, modifiers, repeat) {
                    dispatch(ws, hwnd, event);
                }
                // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW` (top of
                // this function) — forwarded unchanged, deliberately, per
                // the comment above.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SYSCHAR => {
                // Alt-held twin of `WM_CHAR` — menu-mnemonic
                // characters (Alt+letter). Same translator, same
                // forward-to-`DefWindowProcW` reasoning as `WM_SYSKEYDOWN`
                // above (this runner has no menu, so `DefWindowProcW`'s
                // own handling here is just the system beep for an
                // unmatched mnemonic — harmless).
                let repeat = is_repeat_from_lparam(lparam.0);
                if let Some(c) = char::from_u32((wparam.0 & 0xFFFF) as u32) {
                    let modifiers = win_key_modifiers();
                    if let Some(event) = wm_char_to_uievent(c, modifiers, repeat) {
                        dispatch(ws, hwnd, event);
                    }
                }
                // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW` (top of
                // this function) — forwarded unchanged, deliberately, per
                // the comment above.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETFOCUS => {
                dispatch(ws, hwnd, win_focus_to_uievent(true));
                LRESULT(0)
            }
            WM_KILLFOCUS => {
                dispatch(ws, hwnd, win_focus_to_uievent(false));
                LRESULT(0)
            }
            WM_PAINT => {
                // Routed through `super::guarded_call` for the same
                // reason as `dispatch`: `app.render` can hit the
                // same synchronous-reentrancy hazard `app.handle` can.
                // The top-of-`wndproc` `is_pumping()` check above already
                // guarantees `WM_PAINT` itself is never the *reentrant*
                // call, but `guarded_call` still has to be the one
                // holding `ws.pump_depth`'s guard for the duration of
                // `app.render` — otherwise a nested pump triggered *from
                // inside* `render` wouldn't be caught by that same check.
                let _ = super::guarded_call(&ws.state, &ws.pump_depth, |run_state| {
                    // Recreate the render target if a prior `EndDraw`
                    // failure dropped it (device lost, RDP session
                    // change — see `backend.rs`'s `end_frame` docs).
                    // Best-effort: if recreation fails again (surface
                    // still unavailable), `begin_frame`/`end_frame`
                    // below are no-ops while `surface` stays `None`, and
                    // the next `WM_PAINT`/`WM_SIZE` tries again.
                    let _ = run_state.backend.ensure_surface();
                    let viewport = run_state.backend.viewport();
                    let RunState { app, backend } = run_state;
                    super::render_frame(backend, app, viewport);
                });
                // Direct2D draws straight to the swap chain via the
                // `ID2D1HwndRenderTarget` — no GDI `HDC`/`PAINTSTRUCT`
                // involved, so this validates the update region directly
                // instead of the usual `BeginPaint`/`EndPaint` pair (the
                // standard pattern for D2D-only `WM_PAINT` handlers).
                //
                // SAFETY: `hwnd` is this dispatch's own window;
                // `ValidateRect(hwnd, None)` validates the whole client
                // area, no pointer beyond the handle.
                unsafe {
                    let _ = ValidateRect(Some(hwnd), None);
                }
                LRESULT(0)
            }
            WM_NCCALCSIZE => {
                // Fold a host's drawn title-bar band into the native
                // caption instead of stacking a second, always-drawn row
                // underneath a still-real native one — the custom-caption
                // half of this window's chrome (the other half is
                // `WM_NCHITTEST`, below). Only reached when the app
                // opted into `custom_caption` via `RunConfig` — with it
                // off (the default), this falls straight through to
                // `DefWindowProcW`'s own answer and the native caption
                // stays exactly as Windows draws it.
                //
                // `wparam != 0` is the "validate/adjust the proposed
                // client rect" form (the one this window ever receives);
                // the `NCCALCSIZE_PARAMS` it points at is in/out, and
                // `rgrc[0]` starts out holding the *proposed new window
                // rect* (screen coordinates) before any adjustment.
                let custom_caption = ws.state.borrow().backend.custom_caption;
                if custom_caption && wparam.0 != 0 {
                    // SAFETY: `WM_NCCALCSIZE`'s contract guarantees
                    // `lparam` points at a live `NCCALCSIZE_PARAMS` for
                    // the duration of this call when `wparam != 0`.
                    let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                    // Capture the window's own outer top edge before
                    // `DefWindowProcW` shrinks `rgrc[0]` for the standard
                    // caption + resize-border reservation.
                    let outer_top = params.rgrc[0].top;
                    // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW` (top
                    // of this function) — forwarded unchanged; `params`
                    // above is a live borrow of the same `*mut
                    // NCCALCSIZE_PARAMS` this call also writes through
                    // (that's the point — this lets `DefWindowProcW` do
                    // its own in-place adjustment before `outer_top` is
                    // reapplied below), which is fine since nothing reads
                    // `params` again until after this call returns.
                    unsafe {
                        DefWindowProcW(hwnd, msg, wparam, lparam);
                    }
                    // Push `top` back out to that outer edge — zeroing
                    // the caption-height reservation entirely (keeps the
                    // window's outer bounds but zeroes the caption height)
                    // while leaving whatever `DefWindowProcW` just did to
                    // `left`/`right`/`bottom` (the resize-border inset)
                    // alone. The client area — and so the app's own drawn
                    // band, painted at its top — now extends all the way
                    // to the window's top edge instead of stopping below
                    // a reserved native caption strip.
                    params.rgrc[0].top = outer_top;
                    LRESULT(0)
                } else {
                    // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW`
                    // (top of this function) — forwarded unchanged.
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_NCHITTEST => {
                // The `WM_NCHITTEST` half of the custom-caption
                // extension. Ask Windows for its own answer first — it
                // still owns the resize-border edges and anything else
                // outside the client area — and only reclassify an
                // ordinary `HTCLIENT` answer into `HTCAPTION` when the
                // point falls inside a host-registered title-bar drag
                // band that isn't itself covered by a smaller zone.
                // See `WinBackend::nc_hit_test`'s doc for the exact
                // classification this defers to.
                // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW`.
                let default = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                if default.0 as u32 != HTCLIENT {
                    return default;
                }
                // `lparam` carries **screen** coordinates for this
                // message (same as `WM_MOUSEWHEEL` above) —
                // `ScreenToClient` converts before handing off to
                // `WinBackend::nc_hit_test`, which (like every other
                // consumer of a `Rect` in this crate) expects DIPs.
                let (screen_x, screen_y) = point_from_lparam(lparam.0);
                let mut pt = POINT {
                    x: screen_x as i32,
                    y: screen_y as i32,
                };
                // SAFETY: `hwnd` is this dispatch's own window; `pt` is
                // stack-local and outlives the call.
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut pt);
                }
                let scale = ws.state.borrow().backend.viewport().scale;
                // Guards the same way `win::events::to_dip` does — an
                // (in-practice-impossible) zero scale degrades to
                // unscaled rather than producing `inf`/`NaN`.
                let (dip_x, dip_y) = if scale == 0.0 {
                    (pt.x as f32, pt.y as f32)
                } else {
                    (pt.x as f32 / scale, pt.y as f32 / scale)
                };
                match ws.state.borrow().backend.nc_hit_test(dip_x, dip_y) {
                    Some(true) => LRESULT(HTCAPTION as isize),
                    Some(false) | None => default,
                }
            }
            WM_SETCURSOR => {
                // Windows asks "what cursor belongs here?" via this
                // message on every mouse move over the window, including
                // moves that never reach `WM_MOUSEMOVE` (e.g. the pointer
                // re-entering after a click elsewhere). The low word of
                // `lparam` is the hit-test code from the preceding
                // `WM_NCHITTEST`; only handle the client area
                // (`HTCLIENT`) ourselves and re-apply
                // `WinBackend::current_pointer_shape` there — everywhere
                // else (the resize border, titlebar, …) is native
                // `WS_OVERLAPPEDWINDOW` chrome, so `DefWindowProcW`
                // already draws the right cursor for it and must stay in
                // control.
                let hit_test = (lparam.0 as usize) & 0xFFFF;
                if hit_test == HTCLIENT as usize {
                    ws.state.borrow().backend.apply_current_cursor();
                    LRESULT(1)
                } else {
                    // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW`
                    // (top of this function) — forwarded unchanged.
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_TIMER => {
                // The one-shot headless-smoke timer armed by
                // `create_window`, if `QUADRAUI_WIN_SMOKE_MS` was set —
                // see the module doc's "Headless smoke mode" section.
                // The resize-settle debounce timer armed by the
                // `WM_SIZE` arm above.
                // `FRAME_TIMER_ID` — the scheduled-wake timer armed
                // by `WinBackend::request_frame_in`, itself reached via
                // `Reaction::RedrawAfter`/`EventOutcome::RedrawAfter`.
                // `IDLE_POLL_TIMER_ID` — the coarse idle-poll safety net
                // armed once by `create_window`, mirroring the
                // `IDLE_POLL_CEILING` fallback TUI/GTK/macOS also keep.
                // `CARET_BLINK_TIMER_ID` — the caret-blink tick armed once
                // by `create_window`, ticking `WinBackend::tick_caret_blink`
                // directly rather than going through `tick`.
                // Any other timer id is none of this runner's business
                // and falls through to `DefWindowProcW` untouched.
                //
                // SAFETY: (every `unsafe` block in this arm) `hwnd` is
                // this dispatch's own, still-live window. `KillTimer`
                // takes only a handle and a timer id — it is a documented
                // no-op, not an error, if that id isn't currently armed
                // (e.g. two timers racing to fire the same tick), so
                // there's no "must be armed" precondition to uphold.
                // `tick`/`dispatch` below act on `Reaction::Exit`
                // themselves (see `dispatch_with`'s doc), so this arm
                // needs no `Reaction::Exit`/`DestroyWindow` check of its
                // own.
                if wparam.0 == SMOKE_TIMER_ID {
                    // SAFETY: see this arm's opening comment above.
                    unsafe {
                        let _ = KillTimer(Some(hwnd), SMOKE_TIMER_ID);
                    }
                    run_smoke_check(ws, hwnd);
                    // SAFETY: see this arm's opening comment above.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    LRESULT(0)
                } else if wparam.0 == RESIZE_TIMER_ID {
                    // SAFETY: see this arm's opening comment above.
                    unsafe {
                        let _ = KillTimer(Some(hwnd), RESIZE_TIMER_ID);
                    }
                    // The drag settled with no new `WM_SIZE` for
                    // `RESIZE_SETTLE` — dispatch the coalesced size now.
                    if let Some(viewport) = ws.resize_debouncer.borrow_mut().take() {
                        dispatch(ws, hwnd, UiEvent::WindowResized { viewport });
                    }
                    LRESULT(0)
                } else if wparam.0 == FRAME_TIMER_ID {
                    // SAFETY: see this arm's opening comment above.
                    unsafe {
                        let _ = KillTimer(Some(hwnd), FRAME_TIMER_ID);
                    }
                    // The scheduled wake this timer existed for has
                    // arrived — run `tick`. `tick` itself
                    // re-arms a fresh timer via `request_frame_in` if it
                    // wants to be woken again (the chained-rearm pattern
                    // `Reaction::RedrawAfter`'s doc describes), and acts
                    // on `Reaction::Exit` itself.
                    tick(ws, hwnd);
                    LRESULT(0)
                } else if wparam.0 == IDLE_POLL_TIMER_ID {
                    // The coarse safety-net fire. Deliberately never
                    // `KillTimer`'d — `SetTimer`'s own repeat keeps
                    // re-posting this every `IDLE_POLL_CEILING`
                    // regardless of whether `tick`/anything else asked to
                    // be woken, exactly like TUI/GTK's unconditional idle
                    // poll and macOS's repeating `idlePollTick:` `NSTimer`.
                    tick(ws, hwnd);
                    LRESULT(0)
                } else if wparam.0 == CARET_BLINK_TIMER_ID {
                    // Deliberately never `KillTimer`'d, same posture as
                    // `IDLE_POLL_TIMER_ID` immediately above. Ticks
                    // `WinBackend::tick_caret_blink` directly instead of
                    // going through `tick`/`AppLogic::tick`, so this can
                    // never double-tick against that path's own
                    // frame/idle timers; only invalidates the window when
                    // the blink state actually flipped phase.
                    let redraw = ws
                        .state
                        .borrow_mut()
                        .backend
                        .tick_caret_blink(Instant::now());
                    if redraw {
                        // SAFETY: `hwnd` is this dispatch's own, still-live
                        // window; `InvalidateRect` takes only
                        // handles/rects, no raw pointer arithmetic.
                        unsafe {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                    LRESULT(0)
                } else {
                    // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW`
                    // (top of this function) — forwarded unchanged.
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_QUADRAUI_USER_EVENT => {
                // Woke by `WinBackend::waker()` after a background
                // thread queued one or more `UiEvent::User` payloads, or
                // by a toast's `Activated` handler
                // (`win::services::win_send_notification_toast`) after
                // queueing a `UiEvent::NotificationActivated`. `wndproc`
                // already holds everything a live producer would need
                // (`ws`, `hwnd`), so this drains both queues and
                // dispatches directly, the same `dispatch` helper every
                // other message in this match uses.
                let events = {
                    let mut state = ws.state.borrow_mut();
                    let mut events = state.backend.drain_user_events();
                    events.extend(state.backend.drain_notification_events());
                    events
                };
                for event in events {
                    // `dispatch` acts on `Reaction::Exit` itself (see
                    // `dispatch_with`'s doc); this `break` just stops
                    // feeding the app further queued events once it has
                    // asked to exit.
                    if dispatch(ws, hwnd, event) == Reaction::Exit {
                        break;
                    }
                }
                LRESULT(0)
            }
            WM_QUADRAUI_TRAY_CALLBACK => {
                // Posted by `Shell_NotifyIconW` on every mouse event
                // over the tray icon. Classic (pre-`NOTIFYICON_VERSION_4`)
                // contract: `lparam` carries the raw Win32 mouse message
                // that fired (`WM_LBUTTONUP`/`WM_RBUTTONUP`/etc — see
                // `win::tray::tray_click_button`'s doc); `wparam` carries
                // the icon's `uID`, unread here since this backend owns
                // exactly one tray icon.
                let Some(button) = crate::win::tray::tray_click_button(lparam.0 as u32) else {
                    return LRESULT(0);
                };
                let menu = ws.state.borrow().backend.tray_menu();
                if let Some(menu) = menu {
                    // A menu is attached — show it and stop there,
                    // mirroring `NSStatusItem.menu`'s "the menu
                    // supersedes the plain click" behaviour (see
                    // `win::tray`'s module doc). `track_menu` blocks
                    // synchronously on `TrackPopupMenuEx`, the same
                    // modal-pop-up posture
                    // `macos::menu_bar_install::show_context_menu` has.
                    // `dispatch` acts on `Reaction::Exit` itself (see
                    // `dispatch_with`'s doc); the early `return` below
                    // just skips the `ContextMenuDismissed` dispatch once
                    // the app has asked to exit.
                    if let Some(id) = crate::win::tray::track_menu(hwnd, &menu) {
                        if dispatch(ws, hwnd, UiEvent::ContextMenuItemActivated(id))
                            == Reaction::Exit
                        {
                            return LRESULT(0);
                        }
                    }
                    dispatch(ws, hwnd, UiEvent::ContextMenuDismissed);
                } else {
                    dispatch(ws, hwnd, crate::win::tray::plain_click_event(button));
                }
                LRESULT(0)
            }
            WM_DROPFILES => {
                // `wparam` carries the `HDROP` handle — `DragAcceptFiles`
                // (called once after the window is shown, in
                // `create_window`) is what makes this message arrive at
                // all. Decode via
                // the real Shell32 calls (`paths_from_dropfiles`, below)
                // then hand off to the pure `win_files_dropped`
                // translator, same "decode raw params, then translate"
                // split every other message arm here uses.
                let hdrop = HDROP(wparam.0 as *mut c_void);
                let (paths, x, y) = paths_from_dropfiles(hdrop);
                if !paths.is_empty() {
                    let scale = ws.state.borrow().backend.viewport().scale;
                    dispatch(ws, hwnd, win_files_dropped(paths, x, y, scale));
                }
                LRESULT(0)
            }
            WM_COPYDATA => {
                // Arrives from `forward_argv_to_existing_instance` — a
                // second launch of this app, with
                // `RunConfig::single_instance` on, detected this instance
                // already holds the single-instance mutex and forwarded
                // its own `argv` here instead of opening a second window.
                //
                // SAFETY: `WM_COPYDATA`'s contract guarantees `lparam`
                // is a valid `*const COPYDATASTRUCT` for the duration of
                // this call — `SendMessageW` (unlike `PostMessageW`)
                // blocks the sender until this handler returns, so the
                // buffer it points into can't be freed out from under us.
                let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
                // Reject anything that isn't tagged as an argv-forward
                // before touching `cds.lpData`/bringing this window
                // forward. `LRESULT(0)` here means "unhandled", the
                // same as any other `WM_COPYDATA` this window doesn't
                // recognize.
                if cds.dwData != ARGV_FORWARD_TAG {
                    return LRESULT(0);
                }
                let code_units = cds.cbData as usize / size_of::<u16>();
                let units =
                    // SAFETY: `cds.lpData`/`cds.cbData` describe the same
                    // live buffer `cds` itself points into, per the same
                    // `WM_COPYDATA` contract above.
                    unsafe { std::slice::from_raw_parts(cds.lpData.cast::<u16>(), code_units) };
                let payload = String::from_utf16_lossy(units);
                // Decoded via `super::decode_copydata_argv`, the exact
                // inverse of `forward_argv_to_existing_instance`'s
                // `super::encode_copydata_argv` — see that function's doc
                // for why the separator is `'\0'`, not `'\n'`.
                let args = super::decode_copydata_argv(&payload);
                // A bare relaunch with no `argv` (the user just wants
                // the existing window brought forward) forwards an empty
                // payload — don't bother the app with a no-op
                // `OpenRequested { urls: [], files: [] }` for that case.
                if !args.is_empty() {
                    dispatch(ws, hwnd, classify_open_args(args));
                }
                // The whole point of forwarding rather than silently
                // dropping a second launch: the user should see *this*
                // window respond, not wonder why nothing happened.
                //
                // SAFETY: `hwnd` is this dispatch's own, still-live
                // window; both calls take only a handle (plus, for
                // `ShowWindow`, a plain show-command enum).
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                // Win32 convention: a `WM_COPYDATA` receiver returns
                // nonzero (`TRUE`) to report the message was handled.
                LRESULT(1)
            }
            WM_CLOSE => {
                // Reached both from the title bar's close button and
                // (since #743) from Alt+F4: `WM_SYSKEYDOWN`'s arm above
                // forwards to `DefWindowProcW`, whose own `VK_F4` handling
                // posts `WM_SYSCOMMAND(SC_CLOSE)`, which `DefWindowProcW`
                // in turn resolves to this same `WM_CLOSE`. `dispatch`
                // acts on `Reaction::Exit` itself by destroying the
                // window. An app returning `Reaction::Continue`/`Redraw`
                // here vetoes the close, matching the GTK runner's
                // `Reaction::Exit => window.close()`.
                dispatch(ws, hwnd, UiEvent::WindowClose);
                LRESULT(0)
            }
            WM_DESTROY => {
                // SAFETY: `PostQuitMessage` posts to the calling thread's
                // own message queue by value (an exit code) — no pointer,
                // no handle, no precondition beyond having a message
                // queue, which every `wndproc`-dispatching thread has.
                unsafe {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                // `lParam` points to the (possibly null) nul-terminated
                // UTF-16 name of the `SystemParametersInfo` area that
                // changed, and `wParam` carries the raw `SPI_*` action
                // code for settings (high-contrast, chiefly) that change
                // with no name at all; Windows sends this for dozens of
                // unrelated settings (fonts, metrics, `Environment`,
                // ...), so `is_theme_setting_change` filters it down to
                // the ones that mean a light/dark, accent-color, or
                // high-contrast flip, keeping `SystemThemeChanged` from
                // firing on every other settings change too.
                //
                // SAFETY: `lparam.0` is the raw `WM_SETTINGCHANGE` payload
                // Windows just delivered to this `wndproc` call; per that
                // message's documented contract it is either null or a
                // valid pointer to a nul-terminated UTF-16 string, which
                // is exactly `decode_setting_name`'s precondition.
                let name = unsafe { decode_setting_name(lparam.0 as *const u16) };
                if !is_theme_setting_change(wparam.0, &name) {
                    // Not a theme flip, so this dispatch did not process
                    // the message: hand it to the default handler, which
                    // owns the behaviour attached to the other areas
                    // (`"Policy"`, `"Environment"`, metrics, ...).
                    // SAFETY: forwarding the `wndproc` arguments verbatim
                    // to `DefWindowProcW`, which is what every unhandled
                    // message in this dispatch does.
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                let theme = ws.state.borrow().backend.services().system_theme().ok();
                if let Some(theme) = theme {
                    dispatch(ws, hwnd, UiEvent::SystemThemeChanged(theme));
                }
                // Per `WM_SETTINGCHANGE`'s own docs: an application that
                // processes this message should return zero — matching
                // `WM_DPICHANGED`'s handling above.
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                // Fired on monitor connect/disconnect and on a resolution
                // or scale change; no payload to decode — an app that
                // cares re-reads `PlatformServices::displays()`.
                dispatch(ws, hwnd, UiEvent::DisplaysChanged);
                // Per `WM_DISPLAYCHANGE`'s own docs: an application that
                // processes this message should return zero.
                LRESULT(0)
            }
            // SAFETY: same as `WM_NCCREATE`'s `DefWindowProcW` (top of
            // this function) — forwarded unchanged; this is the final
            // catch-all for every message this `wndproc` doesn't
            // otherwise handle.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    /// A live-window `WM_NCHITTEST` round trip. Every other test in
    /// this file proves the Rust-side half — `nc_hit_test`'s
    /// classification, and (in `win::backend`'s own test module) that
    /// widget-contract menu bars', status bars' and command centres'
    /// painted sub-regions read as client area — but the regression only showed up once a
    /// real `WM_NCHITTEST` round-trips through a real `wndproc` on a
    /// real `HWND`. This module creates a real top-level window, paints
    /// real menu-bar / status-bar / command-centre widgets into its
    /// title-bar band via the real `WinBackend` paint calls (so it
    /// exercises the actual fix, not a hand-registered zone), then
    /// drives `WM_NCHITTEST` with `SendMessageW` at each widget's real
    /// resolved centre and at an empty strip of the band between them.
    #[cfg(test)]
    mod live_window_nchittest_tests {
        use super::*;
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};
        use windows::Win32::Graphics::Gdi::ClientToScreen;

        /// Real DIP centre points [`LiveWindowApp::render`] resolves each
        /// frame from the real `MenuBarLayout`/`StatusBarLayout`/
        /// `CommandCenterLayout` the real `WinBackend` paint calls hand
        /// back, plus the real `Viewport::scale` those bounds are in —
        /// shared with the probing thread so it computes real screen
        /// coordinates instead of guessing font-metric-dependent pixel
        /// offsets.
        #[derive(Clone, Copy, Debug, Default)]
        struct ProbeTargets {
            file_item: Option<(f32, f32)>,
            close_button: Option<(f32, f32)>,
            search_box: Option<(f32, f32)>,
            empty_band: (f32, f32),
            scale: f32,
        }

        struct LiveWindowApp {
            targets: Arc<Mutex<ProbeTargets>>,
        }

        impl AppLogic for LiveWindowApp {
            type AreaId = ();

            fn render(&self, backend: &mut dyn Backend, _area: ()) {
                let viewport = backend.viewport();
                let band_height = 32.0_f32;
                let band = crate::event::Rect::new(0.0, 0.0, viewport.width, band_height);
                Backend::register_zone(
                    backend,
                    crate::types::WidgetId::new(WinBackend::TITLE_BAR_DRAG_ZONE),
                    band,
                );

                let bar = crate::MenuBar {
                    id: crate::types::WidgetId::new("probe:bar"),
                    items: vec![crate::MenuBarItem {
                        id: crate::types::WidgetId::new("probe:bar:file"),
                        label: "&File".into(),
                        disabled: false,
                        submenu: None,
                    }],
                    open_item: None,
                    focused_item: None,
                };
                let bar_rect = crate::event::Rect::new(0.0, 0.0, 100.0, band_height);
                let _ = crate::DrawsPrimitives::draw_dyn(&mut *backend, bar_rect, &bar, &());
                let menu_layout =
                    crate::DrawsPrimitives::layout_primitive(&*backend, bar_rect, &bar).layout;

                let status = crate::StatusBar {
                    id: crate::types::WidgetId::new("probe:status"),
                    left_segments: vec![],
                    right_segments: vec![crate::StatusBarSegment {
                        text: "X".into(),
                        fg: crate::types::Color::rgb(255, 255, 255),
                        bg: crate::types::Color::rgb(0, 0, 0),
                        bold: false,
                        action_id: Some(crate::types::WidgetId::new("probe:close")),
                    }],
                };
                let status_rect =
                    crate::event::Rect::new(viewport.width - 40.0, 0.0, 40.0, band_height);
                let status_layout =
                    crate::backend::DrawsPrimitives::draw_dyn(backend, status_rect, &status, &())
                        .downcast_ref::<crate::primitives::status_bar::StatusBarPrimitiveLayout>()
                        .map(|painted| painted.layout.clone())
                        .expect("a StatusBar lays out as StatusBarPrimitiveLayout");

                let cc = crate::CommandCenter {
                    id: crate::types::WidgetId::new("probe:cc"),
                    back_enabled: true,
                    forward_enabled: true,
                    search_label: "probe".into(),
                };
                let cc_rect = crate::event::Rect::new(160.0, 0.0, 240.0, band_height);
                let cc_layout =
                    crate::backend::DrawsPrimitives::draw_dyn(backend, cc_rect, &cc, &())
                        .downcast_ref::<crate::CommandCenterLayout>()
                        .cloned()
                        .expect("a CommandCenter lays out as a CommandCenterLayout");

                let file_item = menu_layout
                    .visible_items
                    .iter()
                    .find(|v| v.clickable)
                    .map(|v| {
                        (
                            v.bounds.x + v.bounds.width / 2.0,
                            v.bounds.y + v.bounds.height / 2.0,
                        )
                    });
                // `status_layout`'s `hit_regions` bounds are bar-local,
                // so the real absolute probe point needs `status_rect`'s
                // own origin added back in — deriving it from the
                // bar-local bounds alone would land near this band's
                // *left* edge instead of the close button's real position
                // near the right edge.
                let close_button = status_layout.hit_regions.iter().find_map(|(r, hit)| {
                    matches!(hit, crate::primitives::status_bar::StatusBarHit::Segment(_)).then(
                        || {
                            (
                                status_rect.x + r.x + r.width / 2.0,
                                status_rect.y + r.y + r.height / 2.0,
                            )
                        },
                    )
                });
                let search_box = cc_layout
                    .search_bounds
                    .map(|r| (r.x + r.width / 2.0, r.y + r.height / 2.0));

                let mut targets = self.targets.lock().unwrap();
                targets.file_item = file_item;
                targets.close_button = close_button;
                targets.search_box = search_box;
                // Between the 100-wide menu-bar rect and the
                // 160-starting command-centre rect — guaranteed clear of
                // every widget above regardless of real glyph metrics,
                // since both rects are fixed-width independent of what
                // text happened to measure inside them.
                targets.empty_band = (130.0, band_height / 2.0);
                targets.scale = viewport.scale;
            }

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                match event {
                    UiEvent::WindowClose => Reaction::Exit,
                    _ => Reaction::Continue,
                }
            }
        }

        /// DIP → screen-point conversion for `SendMessageW(WM_NCHITTEST)`:
        /// scales by the window's real DPI ratio (captured from the same
        /// `render` call the target point came from) and maps through
        /// `ClientToScreen` — the exact inverse of `wndproc`'s own
        /// `WM_NCHITTEST` arm (`ScreenToClient` then unscale).
        fn dip_to_screen_lparam(hwnd: HWND, dip: (f32, f32), scale: f32) -> LPARAM {
            let mut pt = POINT {
                x: (dip.0 * scale).round() as i32,
                y: (dip.1 * scale).round() as i32,
            };
            // SAFETY: `hwnd` is the live test window, still open for the
            // duration of this call; `pt` is stack-local.
            unsafe {
                let _ = ClientToScreen(hwnd, &mut pt);
            }
            LPARAM((((pt.y as u16 as u32) << 16) | (pt.x as u16 as u32)) as i32 as isize)
        }

        /// Self-guarding (stderr diagnostic + early return, same posture
        /// as `ctrl_v_delivers_real_clipboard_text_as_clipboard_paste`
        /// above) if the window never becomes findable/painted within
        /// the timeout — this test's contract is "a live interactive
        /// window station", not every CI sandbox.
        #[test]
        #[allow(clippy::print_stderr)]
        fn real_wm_nchittest_excludes_band_widgets_and_caps_the_empty_strip() {
            let targets = Arc::new(Mutex::new(ProbeTargets::default()));
            let app = LiveWindowApp {
                targets: targets.clone(),
            };
            let title = format!(
                "quadraui-nchittest-probe-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let config = crate::win::run::RunConfig::new(title.clone());

            let runner = std::thread::spawn(move || run(app, config));

            // Poll for the window (`FindWindowW`), bounded — an
            // environment with no interactive window station (window
            // creation fails) reports a diagnostic and returns instead of
            // hanging forever.
            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for the
                // duration of this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping \
                     real_wm_nchittest_excludes_band_widgets_and_caps_the_empty_strip — \
                     the test window never became findable within 10s (no interactive \
                     window station on this host?)"
                );
                return;
            };

            // Poll for the first full paint — `ProbeTargets` populated by
            // `LiveWindowApp::render`, same bounded/self-guarding posture.
            let ready = loop {
                let snapshot = *targets.lock().unwrap();
                if snapshot.file_item.is_some()
                    && snapshot.close_button.is_some()
                    && snapshot.search_box.is_some()
                {
                    break Some(snapshot);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(snapshot) = ready else {
                eprintln!(
                    "quadraui: skipping \
                     real_wm_nchittest_excludes_band_widgets_and_caps_the_empty_strip — \
                     the window never painted a full frame within 10s"
                );
                // SAFETY: `hwnd` is still the live test window; `WM_CLOSE`
                // is this window's normal user-close path.
                unsafe {
                    SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
                }
                let _ = runner.join();
                return;
            };

            let assert_hit = |label: &str, dip: (f32, f32), expect_caption: bool| {
                let lparam = dip_to_screen_lparam(hwnd, dip, snapshot.scale);
                let result = {
                    // SAFETY: `hwnd` is still the live test window;
                    // `WM_NCHITTEST` is a pure query with no side effects
                    // to uphold beyond a live window.
                    unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(lparam)) }
                };
                let is_caption = result.0 as u32 == HTCAPTION;
                assert_eq!(
                    is_caption,
                    expect_caption,
                    "{label}: expected {} but WM_NCHITTEST returned {:#x}",
                    if expect_caption {
                        "HTCAPTION"
                    } else {
                        "not HTCAPTION (HTCLIENT)"
                    },
                    result.0
                );
            };

            // The real fix this issue is about: each widget excludes its
            // own footprint from the OS caption-drag gesture.
            assert_hit("File menu item", snapshot.file_item.unwrap(), false);
            assert_hit(
                "status-bar close segment",
                snapshot.close_button.unwrap(),
                false,
            );
            assert_hit(
                "command-centre search box",
                snapshot.search_box.unwrap(),
                false,
            );
            // The other half of the same acceptance scenario: empty band
            // space still drags/maximizes like a native titlebar.
            assert_hit("empty band strip", snapshot.empty_band, true);

            // SAFETY: `hwnd` is still the live test window; `WM_CLOSE` is
            // the normal user-close path this window's `wndproc` already
            // handles (the `WM_CLOSE` arm above) — `LiveWindowApp::handle`
            // always resolves it to `Reaction::Exit`, so this ends the
            // message loop `runner`'s thread is pumping.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner.join();
        }

        /// A real click at the File menu's position inside a combined
        /// title/menu band must reach the app as an ordinary `MouseDown`,
        /// not get swallowed as a title-bar drag. The test above proves
        /// `nc_hit_test`'s classification when the band's widgets are
        /// painted directly (`LiveWindowApp::render` calls
        /// `Backend::register_zone`/`draw_dyn` itself); this one proves the
        /// same real `WM_NCHITTEST` round trip when the band comes from a
        /// consumer-shaped composition: `ShellView`'s title-bar band
        /// (`ShellConfig::with_title_bar`) hosting an `AppMenu` menu bar,
        /// run through `win::shell_runner::run_with_shell` as
        /// `examples/win_shell_menu.rs` does. A gap in how `ShellView`/
        /// `AppMenu` register their band-content zones shows up here.
        struct ShellProbeTargets {
            file_item: Option<(f32, f32)>,
            scale: f32,
        }

        struct LiveShellMenuApp {
            menu: (crate::AppMenu, crate::AppMenuState),
            targets: Arc<Mutex<ShellProbeTargets>>,
        }

        impl crate::ShellApp for LiveShellMenuApp {
            fn render_content(&self, backend: &mut dyn Backend, layout: &crate::ShellLayout) {
                let Some(bar_rect) = layout.title_bar_bounds else {
                    return;
                };
                self.menu.0.render(backend, bar_rect);

                let bar = self.menu.0.build_menu_bar();
                let menu_layout =
                    crate::DrawsPrimitives::layout_primitive(&*backend, bar_rect, &bar).layout;
                let file_item = menu_layout
                    .visible_items
                    .iter()
                    .find(|v| v.clickable)
                    .map(|v| {
                        (
                            v.bounds.x + v.bounds.width / 2.0,
                            v.bounds.y + v.bounds.height / 2.0,
                        )
                    });

                let mut targets = self.targets.lock().unwrap();
                targets.file_item = file_item;
                targets.scale = backend.viewport().scale;
            }

            fn handle(
                &mut self,
                event: UiEvent,
                backend: &mut dyn Backend,
                ctx: &crate::ShellContext,
            ) -> Reaction {
                if let UiEvent::WindowClose = event {
                    return Reaction::Exit;
                }
                let Some(bar_rect) = ctx.title_bar_bounds() else {
                    return Reaction::Continue;
                };
                let (menu, state) = &mut self.menu;
                match menu.handle_ui_event(state, &event, backend, bar_rect) {
                    crate::Handled::Ignored => Reaction::Continue,
                    _ => Reaction::Redraw,
                }
            }
        }

        /// Self-guarding, same posture as
        /// `real_wm_nchittest_excludes_band_widgets_and_caps_the_empty_strip`
        /// above.
        #[test]
        #[allow(clippy::print_stderr)]
        fn real_wm_nchittest_reaches_the_file_menu_through_a_composed_shell() {
            let targets = Arc::new(Mutex::new(ShellProbeTargets {
                file_item: None,
                scale: 1.0,
            }));
            let menus = vec![crate::MenuDef {
                id: crate::types::WidgetId::new("probe:file"),
                label: "&File".into(),
                disabled: false,
                items: vec![crate::ContextMenuItem {
                    id: Some(crate::types::WidgetId::new("probe:new")),
                    label: crate::StyledText::plain("New File"),
                    ..Default::default()
                }],
            }];
            let menu = crate::AppMenu::new("probe".into(), menus);
            let app = LiveShellMenuApp {
                menu: (menu, Default::default()),
                targets: targets.clone(),
            };
            let title = format!(
                "quadraui-shell-nchittest-probe-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let config = crate::ShellConfig::new(
                title.clone(),
                vec![crate::PanelDefinition {
                    id: crate::types::WidgetId::new("probe:panel"),
                    icon: "E".into(),
                    tooltip: "Explorer".into(),
                    title: "EXPLORER".into(),
                }],
            )
            .with_title_bar(1.0);

            let runner =
                std::thread::spawn(move || crate::win::shell_runner::run_with_shell(app, config));

            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for the
                // duration of this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping \
                     real_wm_nchittest_reaches_the_file_menu_through_a_composed_shell — \
                     the test window never became findable within 10s (no interactive \
                     window station on this host?)"
                );
                return;
            };

            let ready = loop {
                let snapshot_file = targets.lock().unwrap().file_item;
                if let Some(file_item) = snapshot_file {
                    break Some(file_item);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(file_item) = ready else {
                eprintln!(
                    "quadraui: skipping \
                     real_wm_nchittest_reaches_the_file_menu_through_a_composed_shell — \
                     the window never painted a full frame within 10s"
                );
                // SAFETY: `hwnd` is still the live test window; `WM_CLOSE`
                // is this window's normal user-close path.
                unsafe {
                    SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
                }
                let _ = runner.join();
                return;
            };
            let scale = targets.lock().unwrap().scale;

            let lparam = dip_to_screen_lparam(hwnd, file_item, scale);
            let result = {
                // SAFETY: `hwnd` is still the live test window;
                // `WM_NCHITTEST` is a pure query with no side effects to
                // uphold beyond a live window.
                unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(lparam)) }
            };
            let is_caption = result.0 as u32 == HTCAPTION;

            // SAFETY: `hwnd` is still the live test window; `WM_CLOSE` is
            // the normal user-close path `LiveShellMenuApp::handle` always
            // resolves to `Reaction::Exit`.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner.join();

            assert!(
                !is_caption,
                "File menu item (through ShellView + AppMenu): expected \
                 not HTCAPTION (HTCLIENT) but WM_NCHITTEST returned {:#x} — \
                 a real click here would be swallowed as a title-bar drag \
                 instead of opening the dropdown (quadraui#1307)",
                result.0
            );
        }
    }

    /// Proves the `IDLE_POLL_CEILING` safety net on a real `WM_TIMER`
    /// round-trip through a real message loop: an app whose `tick` only
    /// marks state dirty with no `Reaction::RedrawAfter`/
    /// `request_frame_in` of its own still gets picked up. `WinDriver::tick`
    /// alone can't cover this — it calls `AppLogic::tick` directly and
    /// proves nothing about whether a live `SetTimer` would ever have
    /// fired it; see that method's doc.
    #[cfg(test)]
    mod idle_poll_fallback_tests {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        /// Counts `tick` calls and deliberately never returns
        /// `Reaction::RedrawAfter` and never calls `request_frame_in` —
        /// the "deferred work with no explicit re-arm" shape that is
        /// otherwise stranded forever with no idle-poll fallback.
        struct IdlePollApp {
            tick_count: Arc<AtomicUsize>,
        }

        impl AppLogic for IdlePollApp {
            type AreaId = ();

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                match event {
                    UiEvent::WindowClose => Reaction::Exit,
                    _ => Reaction::Continue,
                }
            }

            fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
                self.tick_count.fetch_add(1, Ordering::SeqCst);
                Reaction::Continue
            }
        }

        /// Self-guarding (stderr diagnostic + early return, same posture
        /// as `real_wm_nchittest_excludes_band_widgets_and_caps_the_empty_strip`
        /// above) if the window never becomes findable within the
        /// timeout — this test's contract is "a live interactive window
        /// station", not every CI sandbox.
        #[test]
        #[allow(clippy::print_stderr)]
        fn idle_poll_ceiling_fires_tick_with_no_explicit_rearm() {
            let tick_count = Arc::new(AtomicUsize::new(0));
            let app = IdlePollApp {
                tick_count: tick_count.clone(),
            };
            let title = format!(
                "quadraui-idle-poll-probe-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let config = crate::win::run::RunConfig::new(title.clone());

            let runner = std::thread::spawn(move || run(app, config));

            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for the
                // duration of this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping \
                     idle_poll_ceiling_fires_tick_with_no_explicit_rearm — \
                     the test window never became findable within 10s (no \
                     interactive window station on this host?)"
                );
                return;
            };

            // Bounded well above `IDLE_POLL_CEILING` (250ms) so this isn't
            // a hair-trigger race against scheduler jitter, but still far
            // short of the 10s self-guard above — a regression back to
            // "no fallback at all" would never satisfy this within the
            // deadline, not merely arrive a little late.
            let tick_deadline = Instant::now() + Duration::from_secs(5);
            let fired = loop {
                if tick_count.load(Ordering::SeqCst) > 0 {
                    break true;
                }
                if Instant::now() >= tick_deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(20));
            };

            // SAFETY: `hwnd` is still the live test window; `WM_CLOSE` is
            // the normal user-close path this window's `wndproc` already
            // handles (the `WM_CLOSE` arm above) — `IdlePollApp::handle`
            // always resolves it to `Reaction::Exit`, so this ends the
            // message loop `runner`'s thread is pumping.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner.join();

            assert!(
                fired,
                "AppLogic::tick was never called within 5s of the window \
                 appearing, with no explicit RedrawAfter/request_frame_in — \
                 the IDLE_POLL_TIMER_ID safety net (quadraui#1265) isn't \
                 firing"
            );
        }
    }

    /// Proves `dispatch_with`'s `Reaction::Exit` handling is reached from
    /// a real mouse-up and a real key-down, not just `WM_CLOSE`/the
    /// exit-timer arms this file already checks: an app returning `Exit`
    /// from either path (e.g. a drawn-menu "Quit" click, or `:q`) must
    /// tear the window down, not leave it alive with a "frozen window"
    /// symptom. `WinDriver` can't cover this: it calls
    /// `dispatch_event`/`route_mouse_*` directly and latches `exited`
    /// itself, never going through `wndproc`'s own `dispatch`/
    /// `dispatch_with` call sites — so this needs a real message loop,
    /// same posture as `live_window_nchittest_tests` and
    /// `idle_poll_fallback_tests` above.
    #[cfg(test)]
    mod mouse_and_key_exit_tests {
        use super::*;
        use std::time::{Duration, Instant};

        /// Exits on `MouseUp`/`KeyPressed`, continues on everything else —
        /// the two event families whose `Reaction::Exit` `wndproc` must
        /// not silently drop.
        struct ExitOnInputApp;

        impl AppLogic for ExitOnInputApp {
            type AreaId = ();

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                match event {
                    // `WindowClose` is included only so a failing test's
                    // own `WM_CLOSE` cleanup (see
                    // `assert_exit_reaction_destroys_window`'s `else`
                    // branch) can still tear the window down — it isn't
                    // part of the `MouseUp`/`KeyPressed` behaviour under
                    // test here.
                    UiEvent::MouseUp { .. } | UiEvent::KeyPressed { .. } | UiEvent::WindowClose => {
                        Reaction::Exit
                    }
                    _ => Reaction::Continue,
                }
            }
        }

        /// Spins up a real window running `ExitOnInputApp`, waits for it
        /// to become findable (self-guarding — stderr diagnostic + early
        /// return, same posture as this module's siblings above — if
        /// there's no interactive window station on this host), calls
        /// `trigger` with the live `HWND`, then asserts the window is
        /// actually torn down within a bound well above any plausible
        /// dispatch latency: a regression back to "Exit is dropped"
        /// leaves the window sitting there indefinitely, not merely
        /// destroys it a little late.
        #[allow(clippy::print_stderr)]
        fn assert_exit_reaction_destroys_window(test_name: &str, trigger: impl FnOnce(HWND)) {
            let title = format!(
                "quadraui-exit-reaction-probe-{test_name}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let config = crate::win::run::RunConfig::new(title.clone());

            let runner = std::thread::spawn(move || run(ExitOnInputApp, config));

            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for the
                // duration of this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping {test_name} — the test window never \
                     became findable within 10s (no interactive window \
                     station on this host?)"
                );
                return;
            };

            trigger(hwnd);

            let exit_deadline = Instant::now() + Duration::from_secs(5);
            let destroyed = loop {
                // SAFETY: `class_name` is still the live `Vec<u16>` from
                // above.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                let still_there = found.is_ok();
                if !still_there {
                    break true;
                }
                if Instant::now() >= exit_deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(20));
            };

            if destroyed {
                // `WM_DESTROY`'s `PostQuitMessage` already ended
                // `run_inner`'s loop by this point, so this returns
                // promptly rather than hanging the test process.
                let _ = runner.join();
            } else {
                // SAFETY: `hwnd` is still the live (never-destroyed, per
                // `destroyed == false` above) test window; `WM_CLOSE` is
                // its normal user-close path (`ExitOnInputApp::handle`
                // exits on it too, specifically so this cleanup still
                // works when the real `MouseUp`/`KeyPressed` assertion
                // below is about to fail) — used here only to tear the
                // window down after an already-failing test rather than
                // leak a window and a blocked thread past this test's own
                // scope.
                unsafe {
                    SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
                }
                let _ = runner.join();
            }

            assert!(
                destroyed,
                "{test_name}: window was never destroyed within 5s of an \
                 app `handle` returning Reaction::Exit — the reaction was \
                 dropped (quadraui#1278)"
            );
        }

        #[test]
        fn mouse_up_exit_reaction_destroys_window() {
            assert_exit_reaction_destroys_window(
                "mouse_up_exit_reaction_destroys_window",
                |hwnd| {
                    // A plain left click: down then up at an arbitrary client
                    // point. `ExitOnInputApp::handle` exits on the `MouseUp`
                    // this produces via `route_mouse_up` -> `dispatch_event`
                    // (no scrollbar/text-selection drag state to intercept
                    // it).
                    let lparam = LPARAM((20i32 << 16 | 20i32) as isize);
                    // SAFETY: `hwnd` is the live test window from the caller's
                    // `FindWindowW` poll; `SendMessageW` blocks until
                    // `wndproc` returns, so there's no re-entrancy/lifetime
                    // hazard beyond the ones `wndproc` itself already
                    // documents.
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(0)), Some(lparam));
                        SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(lparam));
                    }
                },
            );
        }

        #[test]
        fn key_down_exit_reaction_destroys_window() {
            assert_exit_reaction_destroys_window(
                "key_down_exit_reaction_destroys_window",
                |hwnd| {
                    // `VK_ESCAPE` (0x1B) is one of `wm_keydown_to_uievent`'s
                    // named-key cases, so it reaches `ExitOnInputApp::handle`
                    // as `KeyPressed` directly off `WM_KEYDOWN` — no
                    // `WM_CHAR`/keyboard-layout resolution needed, unlike a
                    // printable key.
                    const VK_ESCAPE: usize = 0x1B;
                    // SAFETY: same as the mouse case above.
                    unsafe {
                        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE)), Some(LPARAM(0)));
                    }
                },
            );
        }
    }

    /// Proves the OS-change producers actually fire through a real
    /// `wndproc`, not just through `dispatch`'s own plumbing:
    /// `WindowStateChanged` off a real `ShowWindow`
    /// maximize/minimize/restore transition, `SystemThemeChanged` off a real
    /// `WM_SETTINGCHANGE` carrying `"ImmersiveColorSet"`, and
    /// `DisplaysChanged` off a real `WM_DISPLAYCHANGE`. `WinDriver` can't
    /// cover any of this — it calls `dispatch_event` directly and never
    /// visits these `wndproc` match arms (see that module's docs) — so,
    /// same posture as `live_window_nchittest_tests`/
    /// `idle_poll_fallback_tests`/`mouse_and_key_exit_tests` above, this
    /// needs a real message loop.
    #[cfg(test)]
    mod os_change_event_tests {
        use super::*;
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        /// Records every `UiEvent` `wndproc` dispatches to it, and exits
        /// on `WindowClose` so the probe's own `WM_CLOSE` teardown (same
        /// pattern as `mouse_and_key_exit_tests::ExitOnInputApp`) can
        /// destroy the window regardless of which assertion runs.
        struct RecordingApp {
            events: Arc<Mutex<Vec<UiEvent>>>,
        }

        impl AppLogic for RecordingApp {
            type AreaId = ();

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                if event == UiEvent::WindowClose {
                    return Reaction::Exit;
                }
                self.events.lock().unwrap().push(event);
                Reaction::Continue
            }
        }

        /// Spins up a real window running `RecordingApp`, waits for it to
        /// become findable (self-guarding — stderr diagnostic + early
        /// return, same posture as this module's siblings above — if
        /// there's no interactive window station on this host), calls
        /// `drive` with the live `HWND`, tears the window down via
        /// `WM_CLOSE`, then hands back whatever got recorded for the
        /// caller to assert on.
        #[allow(clippy::print_stderr)]
        fn probe_os_change_event(
            test_name: &str,
            drive: impl FnOnce(HWND),
        ) -> Option<Vec<UiEvent>> {
            probe_os_change_event_with(test_name, |events| RecordingApp { events }, drive)
        }

        /// [`probe_os_change_event`]'s generalisation: builds the probe's
        /// app via `make_app` (handed the same `events` sink
        /// `RecordingApp` itself records into) instead of always using
        /// `RecordingApp` directly — lets a test exercise custom
        /// `handle` logic (e.g. reentrantly calling
        /// `Backend::toggle_window_maximize`) while still getting every
        /// dispatched `UiEvent` back to assert on.
        #[allow(clippy::print_stderr)]
        fn probe_os_change_event_with<A: AppLogic + Send + 'static>(
            test_name: &str,
            make_app: impl FnOnce(Arc<Mutex<Vec<UiEvent>>>) -> A,
            drive: impl FnOnce(HWND),
        ) -> Option<Vec<UiEvent>> {
            let title = format!(
                "quadraui-os-change-probe-{test_name}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let config = crate::win::run::RunConfig::new(title.clone());
            let events: Arc<Mutex<Vec<UiEvent>>> = Arc::new(Mutex::new(Vec::new()));
            let app = make_app(events.clone());

            let runner = std::thread::spawn(move || run(app, config));

            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for the
                // duration of this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping {test_name} — the test window never \
                     became findable within 10s (no interactive window \
                     station on this host?)"
                );
                return None;
            };

            drive(hwnd);

            // SAFETY: `hwnd` is the live test window found above;
            // `WM_CLOSE` is its normal close path, and `RecordingApp`
            // exits on the `WindowClose` it produces.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner.join();

            let recorded = events.lock().unwrap().clone();
            Some(recorded)
        }

        /// Every `WindowStateChanged` in `recorded`, as
        /// `(maximized, minimized)` pairs in dispatch order — the shape
        /// these tests assert on (`fullscreen` stays `false` throughout:
        /// nothing here calls `set_fullscreen`).
        fn window_state_sequence(recorded: &[UiEvent]) -> Vec<(bool, bool)> {
            recorded
                .iter()
                .filter_map(|e| match e {
                    UiEvent::WindowStateChanged {
                        maximized,
                        minimized,
                        ..
                    } => Some((*maximized, *minimized)),
                    _ => None,
                })
                .collect()
        }

        #[test]
        fn maximize_dispatches_window_state_changed() {
            let test_name = "maximize_dispatches_window_state_changed";
            let Some(recorded) = probe_os_change_event(test_name, |hwnd| {
                // A real maximize, not a forged `WM_SIZE` wparam: the
                // handler classifies from live `IsZoomed`/`IsIconic`
                // queries, so only an actual state change is visible to
                // it. `ShowWindow` from this (non-owning) thread is
                // synchronous with respect to the owning thread
                // processing the `WM_SIZE` it generates, exactly as
                // `SendMessageW` is.
                //
                // SAFETY: `hwnd` is the live test window from the
                // caller's `FindWindowW` poll; `ShowWindow` takes only a
                // handle and a command.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                }
            }) else {
                return;
            };

            assert!(
                window_state_sequence(&recorded).contains(&(true, false)),
                "{test_name}: a real ShowWindow(SW_MAXIMIZE) never produced \
                 a UiEvent::WindowStateChanged{{maximized: true, \
                 minimized: false, ..}}, got {recorded:?}"
            );
        }

        #[test]
        fn theme_setting_change_dispatches_system_theme_changed() {
            let test_name = "theme_setting_change_dispatches_system_theme_changed";
            let Some(recorded) = probe_os_change_event(test_name, |hwnd| {
                // `WM_SETTINGCHANGE`'s `lParam` is a pointer to a
                // nul-terminated UTF-16 string naming the
                // `SystemParametersInfo` area that changed —
                // `"ImmersiveColorSet"` is the one name
                // `is_theme_setting_change` recognises as a light/dark or
                // accent-color flip.
                let mut name: Vec<u16> = "ImmersiveColorSet".encode_utf16().collect();
                name.push(0);
                let lparam = LPARAM(name.as_ptr() as isize);
                // SAFETY: `name` is a live `Vec<u16>` for the duration of
                // this call; `SendMessageW` blocks until `wndproc`
                // returns, so `name` outlives the read `wndproc`'s
                // `decode_setting_name` call performs inside it.
                unsafe {
                    SendMessageW(hwnd, WM_SETTINGCHANGE, Some(WPARAM(0)), Some(lparam));
                }
            }) else {
                return;
            };

            assert!(
                recorded
                    .iter()
                    .any(|e| matches!(e, UiEvent::SystemThemeChanged(_))),
                "{test_name}: a real WM_SETTINGCHANGE(\"ImmersiveColorSet\") \
                 never produced a UiEvent::SystemThemeChanged"
            );
        }

        #[test]
        fn display_change_dispatches_displays_changed() {
            let test_name = "display_change_dispatches_displays_changed";
            let Some(recorded) = probe_os_change_event(test_name, |hwnd| {
                // SAFETY: `WM_DISPLAYCHANGE` carries no pointer payload —
                // both `wparam`/`lparam` are plain integers (new bit
                // depth / packed width+height), unused by this arm.
                unsafe {
                    SendMessageW(hwnd, WM_DISPLAYCHANGE, Some(WPARAM(0)), Some(LPARAM(0)));
                }
            }) else {
                return;
            };

            assert!(
                recorded.contains(&UiEvent::DisplaysChanged),
                "{test_name}: a real WM_DISPLAYCHANGE never produced a \
                 UiEvent::DisplaysChanged"
            );
        }

        #[test]
        fn minimize_dispatches_window_state_changed() {
            let test_name = "minimize_dispatches_window_state_changed";
            let Some(recorded) = probe_os_change_event(test_name, |hwnd| {
                // A real minimize of a window that was never maximized,
                // so `IsZoomed` stays false and only `minimized` flips.
                // SAFETY: same as `maximize_dispatches_window_state_changed`
                // above.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
            }) else {
                return;
            };

            assert!(
                window_state_sequence(&recorded).contains(&(false, true)),
                "{test_name}: a real ShowWindow(SW_MINIMIZE) never produced \
                 a UiEvent::WindowStateChanged{{maximized: false, \
                 minimized: true, ..}}, got {recorded:?}"
            );
        }

        #[test]
        fn repeated_maximize_dispatches_window_state_changed_once() {
            let test_name = "repeated_maximize_dispatches_window_state_changed_once";
            let Some(recorded) = probe_os_change_event(test_name, |hwnd| {
                // Maximize twice: the second call finds the window
                // already maximized, so it reports the same live
                // tri-state and `dispatch_window_state_change`'s dedup
                // cache (`WindowState::window_tristate`) must swallow it.
                for _ in 0..2 {
                    // SAFETY: same as
                    // `maximize_dispatches_window_state_changed` above.
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                    }
                }
                // Windows may coalesce the redundant maximize away before
                // it ever reaches `wndproc`, which would make the count
                // below pass without the dedup cache doing any work. So
                // force the `WM_SIZE` arm to run one more time with a
                // forged `SIZE_RESTORED` wparam on a window that is
                // really still maximized: the arm definitely executes,
                // and the only two things that can keep it quiet are
                // classifying from `IsZoomed` (not from the wparam) and
                // the dedup cache.
                //
                // SAFETY: `lParam` is `0` (no pointer payload), so
                // there's no pointee lifetime to uphold.
                unsafe {
                    SendMessageW(hwnd, WM_SIZE, Some(WPARAM(0)), Some(LPARAM(0)));
                }
            }) else {
                return;
            };

            assert_eq!(
                window_state_sequence(&recorded),
                vec![(true, false)],
                "{test_name}: a maximize, a redundant maximize and a \
                 redundant WM_SIZE should dispatch WindowStateChanged \
                 exactly once, for the first maximize only; got {recorded:?}"
            );
        }

        #[test]
        fn maximize_then_restore_twice_dispatches_each_transition_once() {
            let test_name = "maximize_then_restore_twice_dispatches_each_transition_once";
            let Some(recorded) = probe_os_change_event(test_name, |hwnd| {
                // Maximize, restore, then restore again. The first two
                // are genuine transitions and each must be reported; the
                // third asks an already-restored window to restore, so it
                // must report nothing.
                for command in [SW_MAXIMIZE, SW_RESTORE, SW_RESTORE] {
                    // SAFETY: same as
                    // `maximize_dispatches_window_state_changed` above.
                    unsafe {
                        let _ = ShowWindow(hwnd, command);
                    }
                }
            }) else {
                return;
            };

            assert_eq!(
                window_state_sequence(&recorded),
                vec![(true, false), (false, false)],
                "{test_name}: a real maximize → restore → restore should \
                 dispatch WindowStateChanged for the maximize and the \
                 restore and nothing for the redundant restore; got \
                 {recorded:?}"
            );
        }

        #[test]
        fn high_contrast_setting_change_dispatches_system_theme_changed() {
            let test_name = "high_contrast_setting_change_dispatches_system_theme_changed";
            let Some(recorded) = probe_os_change_event(test_name, |hwnd| {
                // `SPI_SETHIGHCONTRAST` arrives as a raw `wParam` action
                // code with no setting name at all in `lParam` — unlike
                // `"ImmersiveColorSet"`, which is a named setting.
                // SAFETY: `lParam` is `0` (no setting-name pointer), so
                // there's no pointee lifetime to uphold.
                unsafe {
                    SendMessageW(
                        hwnd,
                        WM_SETTINGCHANGE,
                        Some(WPARAM(SPI_SETHIGHCONTRAST)),
                        Some(LPARAM(0)),
                    );
                }
            }) else {
                return;
            };

            assert!(
                recorded
                    .iter()
                    .any(|e| matches!(e, UiEvent::SystemThemeChanged(_))),
                "{test_name}: a real WM_SETTINGCHANGE(SPI_SETHIGHCONTRAST) \
                 never produced a UiEvent::SystemThemeChanged"
            );
        }

        /// Toggles the window's maximized state via
        /// `Backend::toggle_window_maximize` on the first `KeyPressed` it
        /// sees, then just records everything else — lets a test drive a
        /// *reentrant* `WM_SIZE` (the synchronous `ShowWindow` inside
        /// `toggle_window_maximize`, called from inside this very
        /// `handle`, which is itself already running inside the
        /// `guarded_call` `dispatch_with` wraps it in) instead of only
        /// ever seeing resizes injected from outside `wndproc`.
        struct ToggleOnKeyApp {
            events: Arc<Mutex<Vec<UiEvent>>>,
        }

        impl AppLogic for ToggleOnKeyApp {
            type AreaId = ();

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

            fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
                if event == UiEvent::WindowClose {
                    return Reaction::Exit;
                }
                if matches!(event, UiEvent::KeyPressed { .. }) {
                    backend.toggle_window_maximize();
                }
                self.events.lock().unwrap().push(event);
                Reaction::Continue
            }
        }

        #[test]
        fn reentrant_maximize_then_live_restore_dispatches_the_restore() {
            let test_name = "reentrant_maximize_then_live_restore_dispatches_the_restore";
            let Some(recorded) = probe_os_change_event_with(
                test_name,
                |events| ToggleOnKeyApp { events },
                |hwnd| {
                    const VK_ESCAPE: usize = 0x1B;
                    // Step 1: `WM_KEYDOWN` dispatches through
                    // `dispatch_with`'s `guarded_call`, and
                    // `ToggleOnKeyApp::handle` reentrantly calls
                    // `toggle_window_maximize` from *inside* that
                    // `guarded_call` — its synchronous `ShowWindow`
                    // produces a `WM_SIZE` that `pump_depth.is_pumping()`
                    // catches and cedes to `DefWindowProcW`, setting
                    // `pending_resize_resync` instead of handling it
                    // here.
                    //
                    // SAFETY: `hwnd` is the live test window; `SendMessageW`
                    // blocks until `wndproc` (and everything reentrant it
                    // triggers) returns.
                    unsafe {
                        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE)), Some(LPARAM(0)));
                    }

                    // Step 2: any further non-reentrant message makes
                    // `resync_pending_resize` run at the top of the next
                    // `wndproc` call, replaying the ceded resize — which
                    // both reports the maximize to the app and brings
                    // `window_tristate` up to date. `WM_NULL` carries no
                    // payload and every arm here ignores it, so it
                    // exercises exactly that resync path with no side
                    // effect of its own.
                    // SAFETY: `lParam` is `0` (no pointer payload), so there's
                    // no pointee lifetime to uphold.
                    unsafe {
                        SendMessageW(hwnd, WM_NULL, Some(WPARAM(0)), Some(LPARAM(0)));
                    }

                    // Step 3: a genuine restore, issued directly (not
                    // through `SendMessageW`) so it's a first-class,
                    // non-reentrant call on this test thread; Win32
                    // marshals it across to the window's owning thread the
                    // same way `SendMessageW` does. This produces a real
                    // `WM_SIZE`, which must compare against the maximize
                    // `window_tristate` was brought up to date with in
                    // step 2 — not the stale "never maximized" state from
                    // window creation, which would make the restore look
                    // like no change at all and swallow it.
                    //
                    // SAFETY: `hwnd` is the live test window.
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                },
            ) else {
                return;
            };

            assert_eq!(
                window_state_sequence(&recorded),
                vec![(true, false), (false, false)],
                "{test_name}: a reentrant maximize (ceded to a deferred \
                 resync) followed by a live restore should report the \
                 maximize from the resync path and then the restore; got \
                 {recorded:?}"
            );
        }
    }

    /// A real window must never report itself visible (`IsWindowVisible`)
    /// before its first real frame has actually painted. This proves the
    /// *ordering* directly by racing a tight polling thread against
    /// `IsWindowVisible` — rather than reading back composited pixel
    /// colour, which `ID2D1HwndRenderTarget`'s own presentation path
    /// makes unreliable to sample through plain GDI `GetPixel`.
    #[cfg(test)]
    mod first_paint_before_show_tests {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

        struct PaintFlagApp {
            painted: Arc<AtomicBool>,
        }

        impl AppLogic for PaintFlagApp {
            type AreaId = ();

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {
                self.painted.store(true, Ordering::SeqCst);
            }

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                match event {
                    UiEvent::WindowClose => Reaction::Exit,
                    _ => Reaction::Continue,
                }
            }
        }

        /// Self-guarding (stderr diagnostic + early return, same posture
        /// as `live_window_nchittest_tests` above) if the window never
        /// becomes visible within the timeout — this test's contract is
        /// "a live interactive window station", not every CI sandbox.
        #[test]
        #[allow(clippy::print_stderr)]
        fn window_is_never_visible_before_its_first_frame_has_painted() {
            let painted = Arc::new(AtomicBool::new(false));
            let app = PaintFlagApp {
                painted: painted.clone(),
            };
            let title = format!(
                "quadraui-first-paint-probe-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let config = crate::win::run::RunConfig::new(title.clone());

            let runner = std::thread::spawn(move || run(app, config));

            // Tight, unslept poll — this must catch `IsWindowVisible`
            // flipping true as close to the instant it happens as
            // possible; sleeping between checks (the other live-window
            // tests' usual posture) would give `render` ample time to
            // run regardless of which order the real code uses, erasing
            // exactly the signal this test exists to catch.
            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let mut observed: Option<(HWND, bool)> = None;
            loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for the
                // duration of this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    // SAFETY: `hwnd` is the handle `FindWindowW` just
                    // returned as live.
                    if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                        observed = Some((hwnd, painted.load(Ordering::SeqCst)));
                        break;
                    }
                }
                if Instant::now() >= deadline {
                    break;
                }
            }

            let Some((hwnd, painted_before_visible)) = observed else {
                eprintln!(
                    "quadraui: skipping \
                     window_is_never_visible_before_its_first_frame_has_painted — \
                     the test window never became visible within 10s (no \
                     interactive window station on this host?)"
                );
                return;
            };

            assert!(
                painted_before_visible,
                "the window reported `IsWindowVisible` before \
                 `AppLogic::render` ever ran — the swap chain's backbuffer \
                 had nothing real painted into it the instant DWM could \
                 first composite it, reopening issue #1263's white-flash \
                 gap"
            );

            // SAFETY: `hwnd` is still the live test window; `WM_CLOSE` is
            // its normal user-close path.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner.join();
        }
    }

    /// [`WinRunner::step`] / [`WinRunner::pump`] drive an app from a
    /// thread that never calls [`run`] / [`run_with`] at all — the whole
    /// point of exposing the runner separately. This constructs a
    /// [`WinRunner`] directly, calls `step()` once (must return
    /// immediately with nothing queued), then loops `pump()` until
    /// `WM_CLOSE` surfaces as `StepOutcome::Exited`.
    #[cfg(test)]
    mod winrunner_step_pump_tests {
        use super::*;
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        struct StepPumpApp {
            painted: Arc<AtomicBool>,
            closed: Arc<AtomicBool>,
        }

        impl AppLogic for StepPumpApp {
            type AreaId = ();

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {
                self.painted.store(true, Ordering::SeqCst);
            }

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                if matches!(event, UiEvent::WindowClose) {
                    self.closed.store(true, Ordering::SeqCst);
                    return Reaction::Exit;
                }
                Reaction::Continue
            }
        }

        /// Self-guarding (stderr diagnostic + early return) if the window
        /// never becomes findable — same posture as the other live-window
        /// tests in this file.
        #[test]
        #[allow(clippy::print_stderr)]
        fn step_then_pump_drive_app_without_run() {
            let painted = Arc::new(AtomicBool::new(false));
            let closed = Arc::new(AtomicBool::new(false));
            let first_step_elapsed_ms = Arc::new(AtomicU64::new(u64::MAX));

            let title = format!(
                "quadraui-step-pump-probe-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );

            let painted_for_thread = painted.clone();
            let closed_for_thread = closed.clone();
            let first_step_elapsed_for_thread = first_step_elapsed_ms.clone();
            let title_for_thread = title.clone();

            let runner_thread = std::thread::spawn(move || {
                let config = RunConfig::new(title_for_thread);
                let app = StepPumpApp {
                    painted: painted_for_thread,
                    closed: closed_for_thread,
                };
                // SAFETY: constructed and stepped entirely within this
                // one thread, matching `WinRunner::new_with`'s `# Safety`
                // contract.
                let mut runner = unsafe { WinRunner::new_with(app, &config) }
                    .expect("WinRunner::new_with failed");

                let step_start = Instant::now();
                let outcome = runner.step().expect("step() failed");
                first_step_elapsed_for_thread
                    .store(step_start.elapsed().as_millis() as u64, Ordering::SeqCst);
                debug_assert!(matches!(
                    outcome,
                    StepOutcome::Continue | StepOutcome::Exited
                ));

                loop {
                    match runner
                        .pump(Duration::from_millis(50))
                        .expect("pump() failed")
                    {
                        StepOutcome::Continue => {}
                        StepOutcome::Exited => break,
                    }
                }
            });

            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping step_then_pump_drive_app_without_run — \
                     the test window never became findable within 10s (no \
                     interactive window station on this host?)"
                );
                return;
            };

            let paint_deadline = Instant::now() + Duration::from_secs(5);
            let saw_paint = loop {
                if painted.load(Ordering::SeqCst) {
                    break true;
                }
                if Instant::now() >= paint_deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(20));
            };

            // SAFETY: `hwnd` is still the live test window; `WM_CLOSE` is
            // its normal user-close path.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner_thread.join();

            assert!(
                saw_paint,
                "AppLogic::render never ran within 5s of a WinRunner stepped \
                 directly (not via run()) becoming findable"
            );
            assert!(
                closed.load(Ordering::SeqCst),
                "WM_CLOSE never reached AppLogic::handle as a dispatched \
                 UiEvent::WindowClose through a directly-stepped WinRunner"
            );
            let first_step_elapsed = first_step_elapsed_ms.load(Ordering::SeqCst);
            assert!(
                first_step_elapsed < 1000,
                "WinRunner::step() took {first_step_elapsed}ms on its very \
                 first call with nothing queued — it must never block"
            );
        }
    }

    /// [`Backend::waker`] must be callable from any thread and must wake
    /// a [`WinRunner::pump`] that is currently blocked waiting on
    /// `MsgWaitForMultipleObjects`, without the caller having to wait out
    /// `pump`'s own timeout — that round trip is what lets a background
    /// thread nudge processing of a [`UiEvent::User`] instead of the app
    /// busy-polling for it.
    #[cfg(test)]
    mod winrunner_waker_tests {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        struct Ping(u32);

        struct WakerApp {
            waker_slot: Arc<Mutex<Option<Arc<dyn Fn(crate::UserPayload) + Send + Sync>>>>,
            got_ping: Arc<AtomicBool>,
        }

        impl AppLogic for WakerApp {
            type AreaId = ();

            fn setup(&mut self, backend: &mut dyn Backend) {
                *self.waker_slot.lock().unwrap() = Some(backend.waker());
            }

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                match event {
                    UiEvent::User(payload) => {
                        if let Some(ping) = payload.downcast_ref::<Ping>() {
                            if ping.0 == 42 {
                                self.got_ping.store(true, Ordering::SeqCst);
                            }
                        }
                        Reaction::Continue
                    }
                    UiEvent::WindowClose => Reaction::Exit,
                    _ => Reaction::Continue,
                }
            }
        }

        /// Uses a long (5s) `pump` timeout on the runner thread — if the
        /// waker round trip is broken and the event only ever arrives via
        /// the independent idle-poll fallback or sheer luck, this test's
        /// own much shorter (3s) assertion deadline below fails reliably
        /// instead of passing by accident.
        #[test]
        #[allow(clippy::print_stderr)]
        fn waker_wakes_a_blocked_pump_without_waiting_out_the_timeout() {
            let waker_slot: Arc<Mutex<Option<Arc<dyn Fn(crate::UserPayload) + Send + Sync>>>> =
                Arc::new(Mutex::new(None));
            let got_ping = Arc::new(AtomicBool::new(false));

            let title = format!(
                "quadraui-waker-probe-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );

            let waker_slot_for_thread = waker_slot.clone();
            let got_ping_for_thread = got_ping.clone();
            let title_for_thread = title.clone();

            let runner_thread = std::thread::spawn(move || {
                let config = RunConfig::new(title_for_thread);
                let app = WakerApp {
                    waker_slot: waker_slot_for_thread,
                    got_ping: got_ping_for_thread,
                };
                // SAFETY: constructed and pumped entirely within this one
                // thread.
                let mut runner = unsafe { WinRunner::new_with(app, &config) }
                    .expect("WinRunner::new_with failed");

                loop {
                    match runner.pump(Duration::from_secs(5)).expect("pump() failed") {
                        StepOutcome::Continue => {}
                        StepOutcome::Exited => break,
                    }
                }
            });

            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping \
                     waker_wakes_a_blocked_pump_without_waiting_out_the_timeout — \
                     the test window never became findable within 10s (no \
                     interactive window station on this host?)"
                );
                return;
            };

            let waker_deadline = Instant::now() + Duration::from_secs(5);
            let waker = loop {
                if let Some(w) = waker_slot.lock().unwrap().clone() {
                    break Some(w);
                }
                if Instant::now() >= waker_deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            let Some(waker) = waker else {
                // SAFETY: `hwnd` is still the live test window.
                unsafe {
                    SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
                }
                let _ = runner_thread.join();
                panic!(
                    "AppLogic::setup never captured backend.waker() within 5s \
                     of the window becoming findable"
                );
            };

            (waker)(crate::UserPayload::new(Ping(42)));

            let ping_deadline = Instant::now() + Duration::from_secs(3);
            let saw_ping = loop {
                if got_ping.load(Ordering::SeqCst) {
                    break true;
                }
                if Instant::now() >= ping_deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(10));
            };

            // SAFETY: `hwnd` is still the live test window; `WM_CLOSE` is
            // its normal user-close path.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner_thread.join();

            assert!(
                saw_ping,
                "UiEvent::User(Ping(42)) from Backend::waker() never reached \
                 AppLogic::handle within 3s of the waker being called from \
                 another thread — the waker's wake round trip isn't waking a \
                 blocked WinRunner::pump()"
            );
        }
    }

    /// `Reaction::RedrawAfter(delay)` returned from `AppLogic::handle`
    /// must schedule exactly one wake at `delay`, not zero (dropped) and
    /// not more than one (double-fired or confused with the independent
    /// `IDLE_POLL_TIMER_ID` safety-net timer). The arm is triggered by a
    /// real `WM_MOUSEMOVE` dispatch rather than relying on the idle-poll
    /// timer's own uncontrolled phase, so the test has a precisely known
    /// instant to measure the wake against.
    #[cfg(test)]
    mod winrunner_redraw_after_tests {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        struct RedrawAfterApp {
            delay: Duration,
            armed: Arc<AtomicBool>,
            arm_instant: Arc<Mutex<Option<Instant>>>,
            tick_instants: Arc<Mutex<Vec<Instant>>>,
        }

        impl AppLogic for RedrawAfterApp {
            type AreaId = ();

            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                match event {
                    UiEvent::WindowClose => Reaction::Exit,
                    UiEvent::MouseMoved { .. } => {
                        if self.armed.swap(true, Ordering::SeqCst) {
                            Reaction::Continue
                        } else {
                            *self.arm_instant.lock().unwrap() = Some(Instant::now());
                            Reaction::RedrawAfter(self.delay)
                        }
                    }
                    _ => Reaction::Continue,
                }
            }

            fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
                self.tick_instants.lock().unwrap().push(Instant::now());
                Reaction::Continue
            }
        }

        /// The 230ms window below is comfortably under the independent
        /// `IDLE_POLL_TIMER_ID`'s 250ms period, so a tick from that
        /// unrelated safety-net timer firing at its own uncontrolled
        /// phase is unlikely to land inside this specific post-arm
        /// window and be miscounted as a second `RedrawAfter`-caused
        /// tick.
        #[test]
        #[allow(clippy::print_stderr)]
        fn redraw_after_wakes_exactly_once_near_its_deadline() {
            let delay = Duration::from_millis(60);
            let armed = Arc::new(AtomicBool::new(false));
            let arm_instant: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
            let tick_instants: Arc<Mutex<Vec<Instant>>> = Arc::new(Mutex::new(Vec::new()));

            let title = format!(
                "quadraui-redraw-after-probe-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );

            let armed_for_thread = armed.clone();
            let arm_instant_for_thread = arm_instant.clone();
            let tick_instants_for_thread = tick_instants.clone();
            let title_for_thread = title.clone();

            let runner_thread = std::thread::spawn(move || {
                let config = RunConfig::new(title_for_thread);
                let app = RedrawAfterApp {
                    delay,
                    armed: armed_for_thread,
                    arm_instant: arm_instant_for_thread,
                    tick_instants: tick_instants_for_thread,
                };
                // SAFETY: constructed and pumped entirely within this one
                // thread.
                let mut runner = unsafe { WinRunner::new_with(app, &config) }
                    .expect("WinRunner::new_with failed");
                loop {
                    match runner
                        .pump(Duration::from_millis(50))
                        .expect("pump() failed")
                    {
                        StepOutcome::Continue => {}
                        StepOutcome::Exited => break,
                    }
                }
            });

            let deadline = Instant::now() + Duration::from_secs(10);
            let class_name = window_class_name(&title);
            let hwnd = loop {
                // SAFETY: `class_name` is a live `Vec<u16>` for this call.
                let found = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) };
                if let Ok(hwnd) = found {
                    break Some(hwnd);
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let Some(hwnd) = hwnd else {
                eprintln!(
                    "quadraui: skipping \
                     redraw_after_wakes_exactly_once_near_its_deadline — the \
                     test window never became findable within 10s (no \
                     interactive window station on this host?)"
                );
                return;
            };

            // `WM_MOUSEMOVE`'s `lParam` packs the client-area point as
            // (y << 16 | x), the same idiom `mouse_and_key_exit_tests`
            // uses above.
            let lparam = LPARAM((30i32 << 16 | 30i32) as isize);
            // SAFETY: `hwnd` is still the live test window.
            unsafe {
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(0)), Some(lparam));
            }

            std::thread::sleep(Duration::from_millis(180));

            // SAFETY: `hwnd` is still the live test window; `WM_CLOSE` is
            // its normal user-close path.
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
            let _ = runner_thread.join();

            let armed_at = arm_instant
                .lock()
                .unwrap()
                .expect("RedrawAfterApp::handle never saw the WM_MOUSEMOVE as MouseMoved");
            let ticks = tick_instants.lock().unwrap();
            let near_deadline: Vec<Duration> = ticks
                .iter()
                .filter(|t| **t >= armed_at)
                .map(|t| t.duration_since(armed_at))
                .filter(|elapsed| *elapsed < Duration::from_millis(230))
                .collect();

            assert_eq!(
                near_deadline.len(),
                1,
                "expected exactly one AppLogic::tick within 230ms of arming \
                 Reaction::RedrawAfter({delay:?}), saw {near_deadline:?} — \
                 RedrawAfter is either dropping the wake entirely or firing \
                 it more than once"
            );
            assert!(
                near_deadline[0] >= delay.saturating_sub(Duration::from_millis(20)),
                "RedrawAfter's wake fired after only {:?}, well before its \
                 {delay:?} deadline",
                near_deadline[0]
            );
        }
    }
}

// `WinRunner` exists only when `mod win32` compiles — it needs a real
// `HWND`/`WindowState<A>`, unlike `RunConfig`/`run`/`run_with`, which have
// off-Windows fallback stubs below — so, unlike `StepOutcome`'s
// unconditional re-export above, this one is necessarily
// `target_os = "windows"`-gated. `pub` (not `pub(super)`) because this
// re-export chain is what lets anything outside the crate reach
// `crate::win::WinRunner` directly, mirroring
// `crate::tui::run::TuiRunner` and `crate::gtk::run::GtkRunner`'s
// embedding-friendly, non-blocking shape
// (`new`/`new_with`/`step`/`pump`/`StepOutcome`) rather than only the
// blocking `run`/`run_with` convenience loop.
#[cfg(target_os = "windows")]
pub use win32::WinRunner;

#[cfg(target_os = "windows")]
pub fn run<A: AppLogic + 'static>(app: A) -> Result<(), crate::RunError> {
    win32::run(app, RunConfig::default())
}

/// Like [`run`], but with a custom window title via [`RunConfig`] instead
/// of the hardcoded `"quadraui"` default. `run(app)` is equivalent to
/// `run_with(app, RunConfig::default())`.
#[cfg(target_os = "windows")]
pub fn run_with<A: AppLogic + 'static>(app: A, config: RunConfig) -> Result<(), crate::RunError> {
    win32::run(app, config)
}

#[cfg(not(target_os = "windows"))]
pub fn run<A: AppLogic + 'static>(_app: A) -> Result<(), crate::RunError> {
    todo!(
        "Win32 message loop: RegisterClassEx, CreateWindowEx, \
         Direct2D render target, translate WM_* → UiEvent, \
         dispatch to app.handle(), redraw via app.render()"
    )
}

/// Like [`run`], but with a custom window title via [`RunConfig`] — see
/// [`run`]'s non-Windows stub for why this is `todo!()` off Windows too.
#[cfg(not(target_os = "windows"))]
pub fn run_with<A: AppLogic + 'static>(_app: A, _config: RunConfig) -> Result<(), crate::RunError> {
    todo!(
        "Win32 message loop: RegisterClassEx, CreateWindowEx, \
         Direct2D render target, translate WM_* → UiEvent, \
         dispatch to app.handle(), redraw via app.render() — with a \
         custom window title from RunConfig"
    )
}

// `RunConfig` itself is deliberately not `target_os = "windows"`-gated
// (see its doc comment), so these run on every host — including plain
// `cargo test -p quadraui --features win` on Linux, same as the rest of
// this crate's `win` compile/test gate. Mirrors `gtk::run`'s
// `run_config_tests` module.
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The 2026-09-26 framework audit flagged "6 non-test
    /// `todo!()` in `win/run.rs`" as unverified. Re-measured at this
    /// commit there are 2 (the count has moved since the audit's
    /// snapshot, not grown) — [`run`] and [`run_with`]'s
    /// `#[cfg(not(target_os = "windows"))]` stand-ins a few lines above
    /// this module, never reachable on an actual Windows build. This
    /// source scan (same technique `tests/conformance/caps.rs` uses for
    /// backend-honesty checks) pins both claims as a regression guard: a
    /// future `todo!()` added to this file outside a `#[cfg(test)]`
    /// module, with no `cfg(not(target_os = "windows"))` guard directly
    /// above its function, fails this test instead of silently shipping
    /// a reachable panic on Windows.
    #[test]
    fn every_non_test_todo_in_this_file_is_a_cfg_not_windows_stand_in() {
        let src = include_str!("run.rs");
        // Everything from the first `#[cfg(test)]` module onward is test
        // code (verified by eye above: `mod tests`, `paste_dispatch_tests`,
        // `text_selection_dispatch_tests`, `panic_guard_tests` are the
        // only things left in the file after this point). Scanning only
        // the prefix before it is what "non-test" means here.
        let test_mod_start = src
            .find("\n#[cfg(test)]\nmod tests {")
            .expect("this file must still have its `mod tests` block");
        let non_test_src = &src[..test_mod_start];

        let lines: Vec<&str> = non_test_src.lines().collect();
        let mut todo_count = 0;
        for (idx, line) in lines.iter().enumerate() {
            if !line.trim_start().starts_with("todo!(") {
                continue;
            }
            todo_count += 1;
            // Walk back from the `todo!(` call to the nearest preceding
            // `#[cfg(...)]` line (skipping the `fn` signature line and any
            // doc comments in between) and require it to be the
            // non-Windows guard.
            let guard = lines[..idx]
                .iter()
                .rev()
                .find(|l| l.trim_start().starts_with("#[cfg("))
                .unwrap_or_else(|| {
                    panic!(
                        "todo!() at non-test line {} has no preceding #[cfg(...)] guard at all",
                        idx + 1
                    )
                });
            assert_eq!(
                guard.trim(),
                r#"#[cfg(not(target_os = "windows"))]"#,
                "todo!() at non-test line {} must be guarded by \
                 #[cfg(not(target_os = \"windows\"))], found {:?} instead — \
                 a todo!() reachable on a real Windows build must become a \
                 real BackendError::Unsupported instead (#1131)",
                idx + 1,
                guard.trim()
            );
        }
        assert_eq!(
            todo_count, 2,
            "expected exactly 2 non-test todo!() call sites in win/run.rs \
             (run/run_with's non-Windows stand-ins) — if this changed, \
             re-verify #1131's claim and update this test's expectation"
        );
    }

    #[test]
    fn new_sets_the_title() {
        let config = RunConfig::new("kubeui");
        assert_eq!(config.title, "kubeui");
        assert!(
            !config.single_instance,
            "single-instance forwarding defaults off — see RunConfig::single_instance's doc"
        );
    }

    #[test]
    fn new_accepts_owned_and_borrowed_strings() {
        assert_eq!(RunConfig::new("borrowed").title, "borrowed");
        assert_eq!(RunConfig::new(String::from("owned")).title, "owned");
    }

    #[test]
    fn default_matches_runs_previously_hardcoded_title() {
        // `run(app)` used to always show a `"quadraui\0"`-derived
        // window title; `RunConfig::default()` must reproduce that exact
        // value so `run(app)` staying `run_with(app, RunConfig::default())`
        // doesn't change existing behaviour.
        assert_eq!(RunConfig::default().title, "quadraui");
        assert!(!RunConfig::default().single_instance);
    }

    /// `with_single_instance(true)` is how an app opts into
    /// `CreateMutexW` + `WM_COPYDATA` single-instance forwarding.
    #[test]
    fn with_single_instance_overrides_the_default() {
        let config = RunConfig::new("kubeui").with_single_instance(true);
        assert!(config.single_instance);
    }

    /// A fresh `RunConfig` sets no app icon — every existing consumer
    /// keeps the pre-single-instance behaviour (no `WM_SETICON` call).
    #[test]
    fn new_and_default_set_no_app_icon() {
        assert_eq!(RunConfig::new("kubeui").app_icon, None);
        assert_eq!(RunConfig::default().app_icon, None);
    }

    /// `with_app_icon` stores the source verbatim for
    /// `create_window`'s `WM_SETICON` call site to decode via
    /// `win::tray::decode_hicon`.
    #[test]
    fn with_app_icon_sets_the_source() {
        let config = RunConfig::new("kubeui").with_app_icon(ImageSource::Bytes(vec![0xde, 0xad]));
        assert_eq!(config.app_icon, Some(ImageSource::Bytes(vec![0xde, 0xad])));
    }

    /// A fresh `RunConfig` opens at the 800x600 default — mirrors
    /// `gtk::run::RunConfig`'s identical defaults.
    #[test]
    fn new_and_default_leave_initial_size_unset() {
        assert_eq!(RunConfig::new("kubeui").initial_size, None);
        assert_eq!(RunConfig::default().initial_size, None);
        assert_eq!(RunConfig::new("kubeui").window_size(), (800, 600));
        assert_eq!(RunConfig::default().window_size(), (800, 600));
    }

    #[test]
    fn with_initial_size_sets_the_window_size() {
        let config = RunConfig::new("kubeui").with_initial_size(1024, 700);
        assert_eq!(config.initial_size, Some((1024, 700)));
        assert_eq!(config.window_size(), (1024, 700));
    }

    /// Either dimension being zero leaves the config at its unset default
    /// — mirrors `gtk::run::RunConfig::with_initial_size`'s identical
    /// contract, so a caller building both from the same width/height
    /// pair (e.g. `quadraui-py`'s `run_native`) gets consistent behaviour
    /// across backends.
    #[test]
    fn with_initial_size_ignores_a_zero_dimension() {
        for (w, h) in [(0, 480), (640, 0), (0, 0)] {
            let config = RunConfig::new("kubeui").with_initial_size(w, h);
            assert_eq!(config.initial_size, None, "({w}, {h}) must be ignored");
        }
        let kept = RunConfig::new("kubeui").with_initial_size(640, 480);
        assert_eq!(kept.with_initial_size(0, 9).initial_size, Some((640, 480)));
    }

    /// `window_size` saturates to `i32`'s range rather than panicking or
    /// wrapping — a `u32` beyond `i32::MAX` can't be handed to
    /// `CreateWindowExW`'s `i32` width/height parameters directly.
    #[test]
    fn window_size_saturates_past_i32_max() {
        let config = RunConfig::new("kubeui").with_initial_size(u32::MAX, 10);
        assert_eq!(config.window_size(), (i32::MAX, 10));
    }

    /// Round-tripping an ordinary
    /// argv through the `WM_COPYDATA` wire encoding must reproduce it
    /// exactly.
    #[test]
    fn copydata_argv_round_trips() {
        let args = vec!["file.txt".to_string(), "--flag".to_string()];
        let payload = encode_copydata_argv(&args);
        assert_eq!(decode_copydata_argv(&payload), args);
    }

    /// The bug this replaced a `'\n'`-joined payload to fix: an argv
    /// entry containing a literal newline (an unusual but legal path
    /// character on both Windows and POSIX) must not be split into two
    /// bogus entries.
    #[test]
    fn copydata_argv_survives_embedded_newline() {
        let args = vec!["weird\npath.txt".to_string(), "second.txt".to_string()];
        let payload = encode_copydata_argv(&args);
        assert_eq!(decode_copydata_argv(&payload), args);
    }

    /// `forward_argv_to_existing_instance` appends a defensive trailing
    /// `'\0'` terminator on top of whatever `encode_copydata_argv`
    /// produced — decoding must still land on the original entries, not
    /// a bogus trailing empty one.
    #[test]
    fn decode_copydata_argv_ignores_trailing_terminator() {
        let payload = format!("{}\0", encode_copydata_argv(&["a.txt".to_string()]));
        assert_eq!(decode_copydata_argv(&payload), vec!["a.txt".to_string()]);
    }

    /// A bare relaunch (no argv beyond the executable path, which callers
    /// already skip before encoding) must decode to an empty list, not a
    /// list containing one bogus empty string.
    #[test]
    fn decode_copydata_argv_of_empty_payload_is_empty() {
        assert!(decode_copydata_argv("").is_empty());
        assert!(decode_copydata_argv("\0").is_empty());
    }

    /// The core scoping guarantee this
    /// fix exists for — two different `RunConfig::title`s must never
    /// collide on [`instance_identity`], since that's what the
    /// single-instance mutex name and the window class name are both
    /// keyed off. Before the fix, the window class name was one literal
    /// shared by every title, which is exactly the bug this asserts
    /// against.
    #[test]
    fn instance_identity_differs_across_titles() {
        assert_ne!(instance_identity("kubeui"), instance_identity("vimcode"));
    }

    /// [`instance_identity`] must be a pure function of `title` — the two
    /// separate process launches that need to agree on it (the one
    /// holding the mutex, and the one calling
    /// `forward_argv_to_existing_instance`) call it independently, with
    /// no shared state between them.
    #[test]
    fn instance_identity_is_deterministic() {
        assert_eq!(instance_identity("kubeui"), instance_identity("kubeui"));
    }

    /// [`window_class_name_string`] must embed [`instance_identity`]
    /// verbatim (as lowercase hex) so `win32::create_window`'s
    /// `RegisterClassExW` and `win32::forward_argv_to_existing_instance`'s
    /// `FindWindowW` — which both build their class name from this same
    /// function — always agree for the same `title`.
    #[test]
    fn window_class_name_string_embeds_instance_identity() {
        let title = "kubeui";
        let expected = format!("{CLASS_NAME_PREFIX}-{:016x}", instance_identity(title));
        assert_eq!(window_class_name_string(title), expected);
    }

    /// The other half of the blocking finding: two different titles must
    /// produce two different window class names, or `FindWindowW` in
    /// `forward_argv_to_existing_instance` can still find a different
    /// app's window.
    #[test]
    fn window_class_name_string_differs_across_titles() {
        assert_ne!(
            window_class_name_string("kubeui"),
            window_class_name_string("vimcode")
        );
    }

    /// [`aumid_string`] must embed [`instance_identity`] verbatim (as
    /// lowercase hex), same rationale as [`window_class_name_string`]: the
    /// AUMID registered once in `win32::run` and the one stored per-backend
    /// in `win32::create_window` must agree for the same `title`.
    #[test]
    fn aumid_string_embeds_instance_identity() {
        let title = "kubeui";
        let expected = format!("{AUMID_PREFIX}.{:016x}", instance_identity(title));
        assert_eq!(aumid_string(title), expected);
    }

    /// Two different titles must produce two different AUMIDs, or a toast
    /// from one app family could be attributed to — or collapse a tag
    /// alongside — another app's notifications.
    #[test]
    fn aumid_string_differs_across_titles() {
        assert_ne!(aumid_string("kubeui"), aumid_string("vimcode"));
    }

    /// [`aumid_string`] is a pure function of `title`, called independently
    /// from both `win32::run` (process-wide registration) and
    /// `win32::create_window` (per-backend storage) — they must agree
    /// without sharing state.
    #[test]
    fn aumid_string_is_deterministic() {
        assert_eq!(aumid_string("kubeui"), aumid_string("kubeui"));
    }

    /// Reproduces the exact hazard `guarded_call` guards against: a
    /// synchronous reentrant call while the outer call's
    /// `state.borrow_mut()` is still live. Without the
    /// `pump_depth.is_pumping()` check, the inner `state.borrow_mut()`
    /// would panic ("already mutably borrowed"); with it, the inner
    /// call is skipped and the outer one completes normally.
    #[test]
    fn reentrant_call_is_skipped_not_double_borrowed() {
        let state = RefCell::new(0i32);
        let depth = ModalPumpDepth::new();
        let outer = guarded_call(&state, &depth, |v| {
            *v += 1;
            // Simulate `wndproc` re-entering while this closure — the
            // stand-in for `app.handle`/`app.render` — is still running
            // with `state`'s `RefCell` mutably borrowed.
            let inner = guarded_call(&state, &depth, |v2| {
                *v2 += 100;
                *v2
            });
            assert_eq!(
                inner, None,
                "a reentrant guarded_call must be skipped, not run"
            );
            *v
        });
        assert_eq!(
            outer,
            Some(1),
            "the outer call must still complete normally"
        );
        assert_eq!(
            *state.borrow(),
            1,
            "the skipped reentrant call must not have mutated state"
        );
    }

    /// Models a reentrancy hazard in `wndproc`: a synchronous nested
    /// message arriving while a direct `borrow_mut()` of `ws.state` is
    /// live. Without a `ModalPumpGuard` around the outer borrow,
    /// `wndproc`'s `WM_SIZE` arm (which borrows `ws.state` directly)
    /// can attempt a second `borrow_mut()` on the same `RefCell` while
    /// the outer one is still live, panicking with "already mutably
    /// borrowed". `ModalPumpGuard` arms `pump_depth.is_pumping()`,
    /// which `wndproc`'s top-of-function check bounces to
    /// `DefWindowProcW` instead, avoiding the double borrow.
    #[test]
    fn reentrant_message_during_a_direct_borrow_is_deferred_not_double_borrowed() {
        let state = RefCell::new(0i32);
        let depth = ModalPumpDepth::new();

        // A closure standing in for `wndproc`'s `WM_SIZE` arm: it must
        // check `is_pumping()` (the same check `wndproc` runs before
        // ever matching on `msg`) and defer to `DefWindowProcW` (`None`
        // here) instead of touching `state` when a pump is already in
        // flight on this thread.
        let fake_wndproc_arm = |state: &RefCell<i32>, depth: &ModalPumpDepth| -> Option<i32> {
            if depth.is_pumping() {
                return None;
            }
            let mut v = state.borrow_mut();
            *v += 100;
            Some(*v)
        };

        // Mirrors `create_window`'s
        // `let _guard = ModalPumpGuard::new(&ws.pump_depth); ws.state.borrow_mut().backend.attach_surface(hwnd)` —
        // a direct borrow, not routed through `guarded_call`, wrapped in
        // its own `ModalPumpGuard`.
        let outer_result = {
            let _guard = ModalPumpGuard::new(&depth);
            let mut s = state.borrow_mut();
            *s += 1;

            // Mirrors `SetMenu` synchronously re-entering `wndproc` with
            // a nested `WM_SIZE` while the borrow above (`attach_surface`'s
            // `&mut self`) is still live.
            let nested = fake_wndproc_arm(&state, &depth);
            assert_eq!(
                nested, None,
                "a nested message arriving while the outer direct borrow is \
                 live must be deferred, never touch `state` a second time"
            );

            *s
        };
        assert_eq!(
            outer_result, 1,
            "the outer direct-borrow call must still complete normally"
        );
        assert!(
            !depth.is_pumping(),
            "depth must return to 0 once the guard around the outer call drops"
        );

        // Once the guard is gone, the same fake `wndproc` arm behaves
        // like an ordinary, non-reentrant message and runs normally.
        assert_eq!(fake_wndproc_arm(&state, &depth), Some(101));
    }

    /// The ceded-but-lossless-resync contract.
    /// Before the fix, `wndproc`'s top-of-function `is_pumping()` check
    /// (reproduced above by `fake_wndproc_arm`/the two tests just above
    /// this one) ceded a reentrant `WM_SIZE` to `DefWindowProcW` and
    /// forgot it ever happened — fine for input, which arrives again,
    /// but `WM_SIZE` is a one-shot state notification: dropping it left
    /// the render target at the old pixel size after a drawn maximize
    /// button's synchronous `ShowWindow(SW_MAXIMIZE)` sent `WM_SIZE`
    /// re-entrantly from inside `app.handle`.
    ///
    /// Models the fix's two halves at the same pure-logic seam the tests
    /// above use (no real `wndproc`/`WinBackend`, both Windows-only):
    /// `pending_resize_resync` stands in for `WindowState`'s new
    /// `Cell<bool>` field, and `fake_wndproc` stands in for `wndproc`'s
    /// new shape — set the flag instead of silently dropping a ceded
    /// `WM_SIZE`, then replay it (against the *current* size, like
    /// `resync_pending_resize`'s `GetClientRect` read) from the next
    /// non-reentrant call, before that call does its own work. Fails
    /// before the fix: the old shape never remembered the ceded message,
    /// so the final `surface_size`/`resized_dispatched` assertions below
    /// would see the stale 800×600 size and no resize reaching the app.
    #[test]
    fn ceded_resize_is_replayed_once_the_guard_releases() {
        let depth = ModalPumpDepth::new();
        let pending_resize_resync = Cell::new(false);
        // Stand-ins for `WinBackend`'s surface size and whether
        // `UiEvent::WindowResized` reached the app — plain `Cell`s, not a
        // real backend/app, because this test is proving the *replay
        // contract* `wndproc` must uphold, not re-exercising
        // `apply_resize`'s WinAPI calls (those only compile and run on
        // real Windows; see this issue's "Acceptance" section for that
        // coverage).
        let surface_size = Cell::new((800, 600));
        let resized_dispatched = Cell::new(false);

        // Mirrors `wndproc`'s shape end to end: cede-and-remember while a
        // guard is held (the top-of-function `is_pumping()` check,
        // extended to remember size notifications); otherwise replay any
        // pending resync first (`resync_pending_resize`), then handle `msg`
        // itself.
        let fake_wndproc = |is_size: bool, current_size: (i32, i32)| {
            if depth.is_pumping() {
                if is_size {
                    pending_resize_resync.set(true);
                }
                return; // DefWindowProcW stand-in: never touches `surface_size`.
            }
            if pending_resize_resync.replace(false) {
                surface_size.set(current_size);
                resized_dispatched.set(true);
            }
            if is_size {
                surface_size.set(current_size);
                resized_dispatched.set(true);
            }
        };

        // The maximize-button click handler (`app.handle` →
        // `toggle_window_maximize`) holds the guard and, from inside it,
        // synchronously triggers `WM_SIZE` — `ShowWindow(SW_MAXIMIZE)`'s
        // real reentrancy, per this issue's root-cause trace.
        {
            let _guard = ModalPumpGuard::new(&depth);
            fake_wndproc(true, (1920, 1080));
            assert_eq!(
                surface_size.get(),
                (800, 600),
                "a WM_SIZE arriving while the guard is held must not touch \
                 the surface yet — only the next non-reentrant call may"
            );
            assert!(
                !resized_dispatched.get(),
                "must not dispatch WindowResized while the guard is held"
            );
        }
        assert!(
            !depth.is_pumping(),
            "depth must return to 0 once the guard around the click handler drops"
        );

        // The next message — a mouse move, `WM_PAINT`, anything — must
        // replay the deferred resize before doing its own work, not lose
        // it.
        fake_wndproc(false, (1920, 1080));
        assert_eq!(
            surface_size.get(),
            (1920, 1080),
            "the resize ceded during the guarded call must be replayed, \
             not dropped, once the guard releases"
        );
        assert!(
            resized_dispatched.get(),
            "the app must still learn the window was resized"
        );
    }

    #[test]
    fn sequential_non_reentrant_calls_both_run() {
        let state = RefCell::new(0i32);
        let depth = ModalPumpDepth::new();
        assert_eq!(
            guarded_call(&state, &depth, |v| {
                *v += 1;
                *v
            }),
            Some(1)
        );
        assert_eq!(
            guarded_call(&state, &depth, |v| {
                *v += 1;
                *v
            }),
            Some(2)
        );
        assert!(
            !depth.is_pumping(),
            "depth must return to 0 once each guarded call completes"
        );
    }
}

/// Coverage for clipboard-paste interception in [`dispatch_event`].
/// `dispatch_event` itself is deliberately not `target_os`-gated
/// (see its doc comment), so this runs on every host.
///
/// **Which assertions are host-independent, and why that matters here.**
/// `WinPlatformServices::clipboard()` has no test seam: `read_text()`
/// is an unconditional `None` off Windows and a *real, uncontrolled*
/// Win32 `CF_UNICODETEXT` read on Windows — the machine's live
/// systemwide clipboard. So "the app received nothing at all" is a
/// claim only non-Windows hosts can make. The tests below are split
/// accordingly:
///
/// - `ctrl_v_is_never_forwarded_to_the_app_as_a_raw_keypress` runs on
///   every host and asserts the invariant that holds for both branches:
///   once `is_paste_keypress` recognises the chord, the raw `KeyPressed`
///   is consumed.
/// - `ctrl_v_with_nothing_to_paste_is_consumed_not_forwarded` is gated
///   to non-Windows, where "nothing to paste" is a property of
///   `WinClipboard::read_text`.
/// - `ctrl_v_delivers_real_clipboard_text_as_clipboard_paste` is gated
///   to Windows and seeds the clipboard first, covering the "reads real
///   clipboard text" branch on the CI leg that can.
#[cfg(test)]
mod paste_dispatch_tests {
    use super::*;
    use crate::runner::Reaction;
    use crate::{Key, Modifiers, UiEvent};

    /// Payload for the Windows-only round-trip below. Distinctive enough
    /// that a stale clipboard entry can't be mistaken for it.
    #[cfg(target_os = "windows")]
    const PASTE_PAYLOAD: &str = "quadraui#728 ctrl-v round trip";

    /// Records every event `handle` receives, so tests can assert an
    /// intercepted paste trigger does NOT also forward the raw key event
    /// underneath it — mirrors `gtk::run::paste_tests::RecordingApp`.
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

    fn ctrl_v() -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Char('v'),
            modifiers: Modifiers {
                ctrl: true,
                shift: false,
                alt: false,
                cmd: false,
            },
            repeat: false,
        }
    }

    /// The one paste-interception claim that is true on every host, with
    /// any clipboard contents: `dispatch_event` swallows the recognised
    /// chord. Whether the clipboard had text (Windows, maybe) or not
    /// (everywhere else, always) only changes *what else* the app sees —
    /// a `ClipboardPaste`, or nothing — never whether the raw key event
    /// leaks through underneath it.
    ///
    /// Takes [`crate::win::lock_real_clipboard`] even though its own
    /// assertion tolerates any clipboard contents: on Windows the Ctrl-V
    /// interception *reads* the real clipboard, and a read that lands
    /// while another test holds the clipboard open fails rather than
    /// blocking — see that function's doc for the whole invariant.
    #[test]
    fn ctrl_v_is_never_forwarded_to_the_app_as_a_raw_keypress() {
        let _clipboard = crate::win::lock_real_clipboard();
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        let _ = dispatch_event(ctrl_v(), &mut backend, &mut app);
        assert!(
            app.events
                .iter()
                .all(|e| matches!(e, UiEvent::ClipboardPaste(_))),
            "once is_paste_keypress recognises the chord, the raw Ctrl-V \
             KeyPressed must never reach the app — the only thing that may \
             is a ClipboardPaste; got {:?}",
            app.events
        );
    }

    /// The "nothing to paste" branch, asserted only where it is a
    /// compile-time property rather than a guess about the host:
    /// `WinClipboard::read_text` is an unconditional `None` off Windows
    /// (`win::services`'s `Clipboard` impl), so the app must see nothing
    /// at all and the outcome must be `Continue`.
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn ctrl_v_with_nothing_to_paste_is_consumed_not_forwarded() {
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        let outcome = dispatch_event(ctrl_v(), &mut backend, &mut app);
        assert!(
            matches!(outcome, EventOutcome::Continue),
            "an intercepted paste keypress with an empty clipboard must \
             resolve to Continue, not fall through to app.handle"
        );
        assert!(
            app.events.is_empty(),
            "the raw Ctrl-V KeyPressed must never reach the app once \
             is_paste_keypress recognises it — got {:?}",
            app.events
        );
    }

    /// The branch that only a live Windows host can reach: a real
    /// `CF_UNICODETEXT` clipboard read feeding `UiEvent::ClipboardPaste`.
    /// Seeds the clipboard itself rather than assuming what is on it.
    ///
    /// Self-guarding: if the round-trip write→read doesn't come back
    /// intact, this host's clipboard is unavailable to the process
    /// (`OpenClipboard` fails on a non-interactive window station, for
    /// one), which is a property of the environment and not of
    /// `dispatch_event`. The `ctrl_v_is_never_forwarded_to_the_app_as_a_raw_keypress`
    /// test above still covers the interception path unconditionally on this
    /// same host.
    ///
    /// The seed → read-back → `dispatch_event` sequence is only sound while
    /// nothing else writes the systemwide clipboard in between, so it runs
    /// under [`crate::win::lock_real_clipboard`] to avoid races with other
    /// tests that write the clipboard.
    ///
    /// `#[allow(clippy::print_stderr)]`: this is test-harness diagnostic
    /// output, never reached by a host embedding a live quadraui backend.
    #[cfg(target_os = "windows")]
    #[test]
    #[allow(clippy::print_stderr)]
    fn ctrl_v_delivers_real_clipboard_text_as_clipboard_paste() {
        let _clipboard = crate::win::lock_real_clipboard();
        let mut backend = WinBackend::new();
        backend.services().clipboard().write_text(PASTE_PAYLOAD);
        let seeded = backend.services().clipboard().read_text();
        if seeded.as_deref() != Some(PASTE_PAYLOAD) {
            eprintln!(
                "quadraui: skipping ctrl_v_delivers_real_clipboard_text_as_clipboard_paste — \
                 this host's clipboard is not usable from the test process (wrote \
                 {PASTE_PAYLOAD:?}, read back {seeded:?})"
            );
            return;
        }

        let mut app = RecordingApp::default();
        let _ = dispatch_event(ctrl_v(), &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![UiEvent::ClipboardPaste(PASTE_PAYLOAD.to_string())],
            "Ctrl-V with text on the clipboard must deliver exactly one \
             ClipboardPaste carrying that text, and no raw KeyPressed"
        );
    }

    #[test]
    fn non_paste_keypress_still_reaches_the_app() {
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        let ev = UiEvent::KeyPressed {
            key: Key::Char('x'),
            modifiers: Modifiers::default(),
            repeat: false,
        };
        let _ = dispatch_event(ev.clone(), &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![ev],
            "a non-paste keypress must fall through to app.handle unchanged"
        );
    }
}

/// Coverage for Ctrl-chord accelerator dispatch: does a registered
/// accelerator actually reach the app once the *translated* `WM_CHAR`
/// payload Windows delivers for each chord is fed through the real,
/// shared `dispatch_event` → `crate::runtime::preprocess_event` →
/// `BackendCore::match_keypress` pipeline?
///
/// Unlike `win::testing::WinDriver` (which builds an already-decoded
/// `UiEvent::KeyPressed` directly, bypassing `events.rs`'s `WM_CHAR`
/// translation by design), this module chains the translation step
/// genuinely: it builds the raw `char` + modifiers payload a real
/// `wndproc` would hand [`crate::win::events::wm_char_to_uievent`] for
/// each chord, translates it through that function, and only then feeds
/// the result to [`dispatch_event`]. `dispatch_event` is deliberately
/// not `target_os`-gated (see its doc comment), so this one **genuinely
/// executes**, including on plain `cargo test --features win` on Linux.
#[cfg(test)]
mod ctrl_accelerator_dispatch_tests_1674 {
    use super::*;
    use crate::runner::Reaction;
    use crate::{Accelerator, AcceleratorId, AcceleratorScope, KeyBinding, Modifiers, UiEvent};

    /// Records every event `handle` receives — same shape as
    /// `paste_dispatch_tests::RecordingApp` above.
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

    fn global_accelerator(id: &str, binding: &str) -> Accelerator {
        Accelerator {
            id: AcceleratorId::new(id),
            binding: KeyBinding::Literal(binding.to_string()),
            scope: AcceleratorScope::Global,
            label: None,
        }
    }

    /// Ctrl+B: Windows' keyboard driver converts Ctrl+letter to its C0
    /// control code (`0x02` for B) via `TranslateMessage` before
    /// `WM_CHAR` delivers it — `events::tests::char_ctrl_letter_recovers_base_letter`
    /// already proves the translator recovers `Key::Char('b')` with
    /// `ctrl == true` from that payload; this test carries the recovered
    /// event one step further,
    /// through a registered `<C-b>` accelerator, and asserts the app
    /// sees `UiEvent::Accelerator`, not the raw keypress.
    #[test]
    fn ctrl_b_accelerator_reaches_the_app_via_dispatch_event() {
        let mut backend = WinBackend::new();
        backend.register_accelerator(&global_accelerator("toggle-sidebar", "<C-b>"));

        let modifiers = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let event = crate::win::events::wm_char_to_uievent('\u{0002}', modifiers, false)
            .expect("Ctrl+B's WM_CHAR payload must translate to a KeyPressed event");

        let mut app = RecordingApp::default();
        let _ = dispatch_event(event, &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![UiEvent::Accelerator(
                AcceleratorId::new("toggle-sidebar"),
                modifiers
            )],
            "a registered Ctrl+B accelerator must reach the app as \
             UiEvent::Accelerator once WM_CHAR's '\\x02' payload is \
             translated — got {:?}",
            app.events
        );
    }

    /// Ctrl+`: backtick is not a control character, so
    /// `wm_char_to_uievent` never reaches its Ctrl-recovery branch — it
    /// passes the literal backtick straight through with `ctrl` still
    /// set on `modifiers`. That is already exactly the event a
    /// registered `<C-`>` accelerator matches, so this chord needs no
    /// special-case recovery at all once Windows delivers the `WM_CHAR`.
    #[test]
    fn ctrl_backtick_accelerator_reaches_the_app_via_dispatch_event() {
        let mut backend = WinBackend::new();
        backend.register_accelerator(&global_accelerator("toggle-terminal", "<C-`>"));

        let modifiers = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let event = crate::win::events::wm_char_to_uievent('`', modifiers, false)
            .expect("Ctrl+`'s WM_CHAR payload must translate to a KeyPressed event");

        let mut app = RecordingApp::default();
        let _ = dispatch_event(event, &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![UiEvent::Accelerator(
                AcceleratorId::new("toggle-terminal"),
                modifiers
            )],
            "a registered Ctrl+` accelerator must reach the app as \
             UiEvent::Accelerator once WM_CHAR's literal backtick payload \
             is translated with ctrl held — got {:?}",
            app.events
        );
    }
}

/// Coverage for text-selection pre-processing in `dispatch_event`, plus
/// [`route_mouse_down`]/[`route_mouse_move`]/[`route_mouse_up`]'s routing.
/// None of this depends on a live Direct2D surface or `target_os =
/// "windows"` — the state machine, `dispatch_event`, and the three
/// `route_mouse_*` helpers are all plain `WinBackend`/`crate::dispatch`
/// logic — so this runs and is asserted on every host.
#[cfg(test)]
mod text_selection_dispatch_tests {
    use super::*;
    use crate::dispatch::TextRegion;
    use crate::runner::Reaction;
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

    /// End-to-end round trip: click-drag across a registered `TextRegion`,
    /// then Ctrl-C. `WinBackend::new()`'s default metrics (16.0 line
    /// height, 8.0 char width) make the pixel math easy: a region one line
    /// tall and 88 DIPs wide covers exactly 11 columns.
    ///
    /// The Ctrl-C at the end writes to the **real** systemwide clipboard on
    /// Windows, so this takes [`crate::win::lock_real_clipboard`] for its
    /// whole body to avoid races with other tests that access the clipboard.
    #[test]
    fn drag_select_then_ctrl_c_copies_the_selection() {
        let _clipboard = crate::win::lock_real_clipboard();
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        backend.register_text_region(region("body", 0.0, 0.0, 88.0, 16.0, &["hello world"]));

        // Press inside the region (row 0, col 0).
        let outcome = route_mouse_down(
            &mut backend,
            &mut app,
            crate::event::Point::new(0.0, 4.0),
            MouseButton::Left,
            Modifiers::default(),
        );
        assert!(matches!(
            outcome,
            EventOutcome::Continue | EventOutcome::Redraw
        ));

        // Drag to the far right of the region (row 0, col 11 — "hello world" in full).
        let outcome = route_mouse_move(
            &mut backend,
            &mut app,
            crate::event::Point::new(88.0, 4.0),
            ButtonMask {
                left: true,
                ..ButtonMask::default()
            },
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
        let _ = route_mouse_up(
            &mut backend,
            &mut app,
            crate::event::Point::new(88.0, 4.0),
            MouseButton::Left,
        );
        assert!(
            backend.active_text_selection().is_some(),
            "MouseUp must not clear the finalised selection"
        );

        // Ctrl-C copies it, clears it, and delivers TextCopied.
        let outcome = dispatch_event(ctrl_char('c'), &mut backend, &mut app);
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
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        let ev = ctrl_char('c');
        let _ = dispatch_event(ev.clone(), &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![ev],
            "Ctrl-C with no active selection must fall through to app.handle unchanged, \
             matching gtk::run::dispatch_event/TuiBackend::apply_dispatch"
        );
    }

    #[test]
    fn ctrl_a_selects_the_sole_registered_region() {
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        backend.register_text_region(region("body", 0.0, 0.0, 40.0, 16.0, &["hi"]));
        let outcome = dispatch_event(ctrl_char('a'), &mut backend, &mut app);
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
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        let ev = ctrl_char('a');
        let _ = dispatch_event(ev.clone(), &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![ev],
            "Ctrl-A with no registered TextRegion must fall through to app.handle unchanged"
        );
    }

    #[test]
    fn mouse_down_clears_the_displayed_selection() {
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        backend.set_active_text_selection(
            WidgetId::new("r"),
            crate::event::Point::new(0.0, 0.0),
            crate::event::Point::new(10.0, 0.0),
        );
        assert!(backend.active_text_selection().is_some());
        let ev = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: crate::event::Point::new(0.0, 0.0),
            modifiers: Modifiers::default(),
        };
        let _ = dispatch_event(ev, &mut backend, &mut app);
        assert!(
            backend.active_text_selection().is_none(),
            "a MouseDown reaching dispatch_event must clear the displayed selection"
        );
    }

    #[test]
    fn text_selection_changed_updates_active_selection_and_forces_redraw() {
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        backend.register_text_region(region("body", 0.0, 0.0, 40.0, 16.0, &["hi there"]));
        let ev = UiEvent::TextSelectionChanged {
            region: WidgetId::new("body"),
            anchor: crate::event::Point::new(0.0, 0.0),
            focus: crate::event::Point::new(40.0, 0.0),
        };
        let outcome = dispatch_event(ev, &mut backend, &mut app);
        assert!(matches!(outcome, EventOutcome::Redraw));
        assert!(backend.active_text_selection().is_some());
    }

    /// Before this, `win::run::dispatch_event` had no
    /// middle-click step at all — only GTK read the PRIMARY selection.
    /// `WinClipboard` never overrides
    /// [`crate::backend::Clipboard::read_primary_selection`] (Windows has
    /// no PRIMARY-selection concept), so the shared
    /// `preprocess_event` step this backend now runs is always the
    /// "nothing to paste" branch — the middle-click event must fall
    /// through unchanged, on *every* host including a real
    /// `windows-latest` run, not just off-Windows.
    #[test]
    fn middle_click_falls_through_to_the_app_no_primary_selection_on_windows() {
        let mut backend = WinBackend::new();
        let mut app = RecordingApp::default();
        let ev = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Middle,
            position: crate::event::Point::new(5.0, 5.0),
            modifiers: Modifiers::default(),
        };
        let _ = dispatch_event(ev.clone(), &mut backend, &mut app);
        assert_eq!(
            app.events,
            vec![ev],
            "middle-click must fall through to app.handle unchanged when there is no \
             PRIMARY selection to paste, matching gtk::run's identical fallthrough branch"
        );
    }
}

/// Coverage for panic safety in `dispatch_event`: it must catch a panic
/// from `app.handle` rather than let it propagate out to `wndproc`'s C
/// ABI boundary (see `dispatch_event`'s "Panic safety" doc). Runs on
/// every host: `dispatch_event` itself isn't `target_os`-gated (see its
/// doc), and this module proves the Rust-side half of the fix — the
/// shared funnel every `WM_*` message dispatches `app.handle` through.
#[cfg(test)]
mod panic_guard_tests {
    use super::*;
    use crate::runner::Reaction;
    use crate::{Key, Modifiers, UiEvent};

    struct PanicsOnHandle;

    impl AppLogic for PanicsOnHandle {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn Backend, _area: ()) {}

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            panic!("PanicsOnHandle: deliberate panic for #922 coverage");
        }
    }

    fn some_key() -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Char('z'),
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }

    #[test]
    fn a_panicking_handle_does_not_unwind_past_dispatch_event() {
        let mut backend = WinBackend::new();
        let mut app = PanicsOnHandle;
        // If `dispatch_event` didn't catch this, the panic would unwind
        // out of this call and fail the test with an uncaught panic
        // rather than a normal assertion failure — the test process
        // reaching the assertion below at all is part of what's proven.
        let outcome = dispatch_event(some_key(), &mut backend, &mut app);
        assert!(
            matches!(outcome, EventOutcome::Continue),
            "a caught panic in app.handle must resolve to Continue (no \
             redraw, no exit), matching wndproc's fallthrough for every \
             message it doesn't otherwise handle"
        );
    }

    #[test]
    fn a_panicking_handle_keeps_working_across_repeated_frames() {
        let mut backend = WinBackend::new();
        let mut app = PanicsOnHandle;
        // A reachable panic in app logic is re-entered on every repaint —
        // assert `dispatch_event` keeps degrading gracefully rather than
        // aborting or hanging on repeated occurrences.
        for _ in 0..5 {
            let outcome = dispatch_event(some_key(), &mut backend, &mut app);
            assert!(matches!(outcome, EventOutcome::Continue));
        }
    }

    #[test]
    fn a_non_panicking_handle_is_unaffected_by_the_guard() {
        struct RecordingApp {
            seen: bool,
        }
        impl AppLogic for RecordingApp {
            type AreaId = ();
            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}
            fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                self.seen = true;
                Reaction::Continue
            }
        }
        let mut backend = WinBackend::new();
        let mut app = RecordingApp { seen: false };
        let _ = dispatch_event(some_key(), &mut backend, &mut app);
        assert!(
            app.seen,
            "catch_unwind must not swallow or alter a non-panicking call"
        );
    }
}
