//! TUI runner — drives a [`crate::AppLogic`] implementation against
//! [`TuiBackend`].
//!
//! The runner absorbs every per-app-but-not-app-logic boilerplate
//! piece:
//! - Terminal raw-mode + alternate screen + mouse + bracketed-paste
//!   setup / teardown.
//! - Best-effort kitty keyboard-protocol push
//!   (`REPORT_ALL_KEYS_AS_ESCAPE_CODES` so Ctrl+Shift+L is unambiguous from
//!   Ctrl+L, `REPORT_ALTERNATE_KEYS` so a shifted symbol still arrives as
//!   the glyph the user typed), with the outcome exposed
//!   via [`crate::backend::BackendCaps::kitty_keyboard`] so
//!   an app can tell whether it actually worked instead of finding out by
//!   a gesture silently never firing.
//! - `Terminal::new` + `TuiBackend` construction.
//! - Frame loop: [`render_frame`] (`terminal.draw(|f|
//!   backend.enter_frame_scope(f, |b| app.render(b)))`).
//! - Event drain via [`crate::Backend::wait_events`], dispatched through
//!   [`dispatch_event`].
//! - [`Reaction`] dispatch (Continue / Redraw / Exit).
//! - Best-effort Kitty-graphics-protocol detection (env heuristic or live
//!   probe, plus a measured cell pixel size), exposed via
//!   [`crate::tui::backend::TuiBackend::kitty_graphics`] — see
//!   `crate::tui::caps`'s module doc ("Kitty graphics protocol" section)
//!   for the full detection story. No rendering depends on this yet.
//!
//! The app implements [`crate::AppLogic`] and calls
//! [`run`] with its instance. See `examples/tui_app.rs` for an
//! end-to-end usage.
//!
//! ## Shared with the headless test driver
//!
//! [`render_frame`] and [`dispatch_event`] are `pub(crate)` so the
//! in-process [`crate::tui::testing::TuiDriver`] renders + dispatches
//! through the *exact same* code as the live runner. The driver swaps
//! `CrosstermBackend` for ratatui's `TestBackend` and supplies scripted
//! events instead of polling crossterm — but the frame paint and the
//! event pre-processing (text selection, Ctrl-C copy) cannot drift,
//! because there is only one implementation of each.

use std::cell::RefCell;
use std::io;
use std::io::Write as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::Terminal;

use crate::backend::Backend;
#[cfg(feature = "control")]
use crate::control::{self, ControlHandle, ControlPort};
use crate::runner::{AppLogic, Reaction};
use crate::runtime::{ResizeDebouncer, RESIZE_SETTLE};
// Re-exported (not just imported) so `tui::testing` — and any other
// in-crate caller that reaches `EventOutcome` through this module —
// resolves it here even though the type itself lives in
// `crate::runtime`.
pub(crate) use crate::runtime::EventOutcome;
use crate::tui::backend::TuiBackend;
use crate::tui::color::DepthLimitedBackend;
use crate::{RunError, UiEvent};

/// The concrete backend the live runner paints through: a real
/// `CrosstermBackend` over stdout, wrapped in [`DepthLimitedBackend`] so
/// every frame's SGR output is quantised to the terminal's actual colour
/// depth — [`ColorDepth::TrueColor`] making that wrapper a
/// no-op pass-through for the common truecolor case.
///
/// [`ColorDepth::TrueColor`]: crate::backend::ColorDepth::TrueColor
type LiveBackend = DepthLimitedBackend<CrosstermBackend<io::Stdout>>;

/// Idle-poll ceiling — see [`crate::runtime::IDLE_POLL_CEILING`]'s doc
/// for the full rationale. This is only the upper bound the loop falls
/// back to when nothing has called [`Backend::request_frame_in`] (directly,
/// or via [`crate::runner::Reaction::RedrawAfter`]) — a scheduled frame
/// shortens the actual `wait_events` timeout to just the remaining time
/// until its deadline.
const POLL_TIMEOUT_CEILING: Duration = crate::runtime::IDLE_POLL_CEILING;

/// Runtime configuration for [`run_with`]. `Default` matches [`run`]'s
/// current behaviour, so `run_with(app, RunConfig::default())` and
/// `run(app)` behave identically.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct RunConfig {
    /// Whether to negotiate mouse reporting with the terminal
    /// (`EnableMouseCapture`/`DisableMouseCapture`).
    ///
    /// Defaults to `true`. Set to `false` for **`no-mouse` mode**:
    /// a host where mouse capture is refused or
    /// unavailable (e.g. some multiplexers, restrictive SSH sessions, a
    /// screen reader driving the terminal) never gets the capture escape
    /// sequences at all — instead of getting them and then discarding
    /// whatever the terminal sends back. An app can read the live
    /// answer via [`crate::tui::backend::TuiBackend::mouse_enabled`]
    /// (kept separate from [`crate::backend::BackendCaps::mouse`], which
    /// stays a static per-backend-type fact — see that accessor's doc).
    /// Every Tier-1 gesture in this crate's own examples has a key path
    /// that works with this flag off — see
    /// `tests/conformance/scenarios/**/*_keyboard.scn.json` — so turning
    /// it off costs an app nothing that a conformant `AppLogic` needs.
    pub mouse: bool,
    /// Whether every unpainted or `bg: None`/`fg: None` cell shows the
    /// theme's background/foreground (default) rather than the terminal's
    /// own default colours (`false`, e.g. for a transparent terminal).
    pub fill_theme_background: bool,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            mouse: true,
            fill_theme_background: true,
        }
    }
}

impl RunConfig {
    /// Convenience constructor for **`no-mouse` mode**:
    /// equivalent to `RunConfig { mouse: false, ..Default::default() }`.
    ///
    /// `RunConfig` is `#[non_exhaustive]` so future fields can be added
    /// without breaking downstream callers — but that same attribute means
    /// a struct-literal expression (even one using `..Default::default()`)
    /// is rejected by rustc (`E0639`) from *outside* this crate. Without
    /// this constructor, no consumer could actually build a non-default
    /// `RunConfig` at all: the field is `pub`, but the type would be
    /// write-only from any caller that isn't `quadraui` itself. This method
    /// is the one supported way in.
    pub fn no_mouse() -> Self {
        Self {
            mouse: false,
            ..Default::default()
        }
    }

    /// `Default`, with [`Self::fill_theme_background`] off.
    pub fn transparent_background() -> Self {
        Self {
            fill_theme_background: false,
            ..Default::default()
        }
    }
}

/// Drive `app` to completion in a TUI environment, using the default
/// [`RunConfig`] (mouse capture enabled). See [`run_with`] for a version
/// that takes an explicit config, e.g. to opt into `no-mouse` mode.
///
/// Returns `Ok(())` on graceful exit (the app returned [`Reaction::Exit`]
/// from its `handle` method), or [`RunError::Io`] from terminal setup /
/// tear-down. Panics inside the app propagate after the runner restores
/// the terminal so the user doesn't end up with a broken terminal state.
///
/// # Single-frame contract
///
/// The runner ships with a single-frame model: one `terminal.draw`
/// call per redraw, one `app.render(backend)` invocation inside it.
/// Apps with multiple independently-drawn surfaces (vimcode's
/// per-DrawingArea GTK model) are out of scope today; the
/// single-frame model covers most TUI apps cleanly.
pub fn run<A: AppLogic>(app: A) -> Result<(), RunError> {
    run_with(app, RunConfig::default())
}

/// Like [`run`], but with an explicit [`RunConfig`] — the entry point for
/// **`no-mouse` mode** ([`RunConfig::no_mouse`]). See
/// `examples/tui_no_mouse.rs` for a runnable demo and
/// `tests/tui_pty_smoke.rs`'s `no_mouse` module for the black-box proof
/// that mouse capture is actually withheld over a real pty.
pub fn run_with<A: AppLogic>(app: A, config: RunConfig) -> Result<(), RunError> {
    let mut runner = TuiRunner::new_with(app, config)?;

    // Run the app inside `catch_unwind` so a panic in app code doesn't
    // leave the terminal in a broken state. `runner` is *borrowed* into
    // the closure below, not moved into it, so it's still here afterwards
    // regardless of whether the closure returned or panicked — that's
    // what lets the explicit `runner.finish()` below run on every exit
    // path, panic included.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loop {
        match runner.pump(POLL_TIMEOUT_CEILING)? {
            StepOutcome::Continue => {}
            StepOutcome::Exited => return io::Result::Ok(()),
        }
    }));

    // Idempotent (see `TuiRunner::finish`): a no-op if the loop above
    // already exited cleanly and tore the terminal down itself on its way
    // out; the safety net for a panic, which leaves `runner.finished`
    // false.
    runner.finish();

    match result {
        Ok(io_result) => io_result.map_err(RunError::from),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Terminal state produced by [`setup_terminal`] — shared by the blocking
/// [`run_with`] and non-blocking [`TuiRunner`], so the
/// negotiation (raw mode, alternate screen, mouse capture, bracketed
/// paste, kitty keyboard protocol, SGR-Pixels mouse mode) can't drift
/// between the two.
struct TerminalSetup {
    terminal: Rc<RefCell<Terminal<LiveBackend>>>,
    backend: TuiBackend,
    kbd_enhanced: bool,
    sgr_pixel_mouse: bool,
}

/// Negotiate the real terminal (raw mode, alternate screen, mouse
/// capture, bracketed paste, best-effort kitty keyboard protocol,
/// best-effort SGR-Pixels mouse mode) and construct the live
/// [`TuiBackend`] and ratatui [`Terminal`]. Extracted out of [`run_with`]
/// — see [`TerminalSetup`]'s doc.
fn setup_terminal(config: RunConfig) -> io::Result<TerminalSetup> {
    use ratatui::crossterm::event::{EnableBracketedPaste, EnableMouseCapture};

    // ── Terminal setup ──────────────────────────────────────────
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    if config.mouse {
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
    } else {
        // `no-mouse` mode: never negotiate mouse capture with the
        // terminal at all, rather than enabling it and then discarding
        // mouse events — a host that refuses capture (or has none to
        // give) should see no capture request in the first place.
        execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
    }

    // Best-effort kitty keyboard enhancement push. Apps that
    // override this can call the crossterm functions before
    // `run()` and the runner won't double-push.
    let kbd_enhanced = push_keyboard_enhancement(&mut stdout);

    // SGR-Pixels mouse mode — only attempted when mouse
    // capture itself is on. Requires *both* the live DECRQM probe saying
    // the terminal supports mode 1016 *and* a real, non-zero pixel cell
    // size — a terminal that would happily report pixel coordinates but
    // whose `window_size()` can't tell us how big a cell actually is (or
    // doesn't fill `ws_xpixel`/`ws_ypixel` at all) must never have `?1016h`
    // sent to it, since there would be no correct way to divide the
    // resulting coordinates back into cells. See `tui::caps`'s module doc
    // for why this probe (unlike the kitty-keyboard one) never falls back
    // to a heuristic guess on an ambiguous/absent answer.
    // Skip the live DECRQM round trip entirely on a multiplexer already
    // known not to forward mode 1016 (tmux, `TERM=screen*`/`tmux*`) —
    // The cheap heuristic already has a hard-`false`
    // answer for these, so paying the probe's up-to-2s wait (stacked on top
    // of the kitty-keyboard probe's own) buys nothing but startup latency
    // and a second window where a real keystroke could be read and
    // discarded as a candidate probe reply. See
    // `caps::sgr_pixel_mouse_blocked_by_multiplexer`'s doc.
    let probed_cell_pixel_size = if config.mouse
        && !super::caps::sgr_pixel_mouse_blocked_by_multiplexer()
        && super::caps::probe_sgr_pixel_mouse()
    {
        query_cell_pixel_size()
    } else {
        None
    };
    let sgr_pixel_mouse = probed_cell_pixel_size.is_some();
    let cell_pixel_size = probed_cell_pixel_size.unwrap_or(crate::TerminalCellSize::new(1.0, 1.0));
    if sgr_pixel_mouse {
        let _ = enable_sgr_pixel_mouse(&mut stdout);
    }

    // ── Image transport (Kitty graphics or Sixel) ───────────────────────
    // Chosen in one place, `caps::choose_graphics_transport`: the
    // `QUADRAUI_TUI_GRAPHICS` override, then the environment fast paths,
    // then one live probe whose DA1 sentinel answers for Sixel too — unless
    // a multiplexer that forwards neither protocol sits in between. See
    // `caps`'s module doc, "Kitty graphics protocol" and "Sixel graphics".
    let transport = super::caps::choose_graphics_transport(
        super::caps::graphics_override(),
        super::caps::detect_kitty_graphics(),
        super::caps::detect_sixel_graphics(),
        super::caps::sgr_pixel_mouse_blocked_by_multiplexer(),
        super::caps::probe_graphics,
    );
    let graphics_cell_px = transport.and_then(|_| query_graphics_cell_px());
    // No usable pixel size means there is no correct way to place a
    // graphic, so the capability collapses to unsupported regardless of
    // the transport chosen above — see `TuiBackend::kitty_graphics`'s doc.
    let transport = transport.filter(|_| graphics_cell_px.is_some());
    let kitty_graphics_supported = transport == Some(super::caps::GraphicsTransport::Kitty);
    let sixel_graphics_supported = transport == Some(super::caps::GraphicsTransport::Sixel);

    let mut backend = TuiBackend::new();
    // Overwrite `TuiBackend::new()`'s environment-only guess with the live
    // answer: whether the enhancement flags were actually pushed just now.
    // Before this line, `kbd_enhanced` was consulted only
    // to decide whether to pop the flags on exit below — an app had no way
    // to read it at all, so a gesture built on the assumption the push
    // worked would silently never fire on a terminal where it didn't. See
    // `crate::backend::BackendCaps::kitty_keyboard`'s doc.
    backend.set_kitty_keyboard(kbd_enhanced);
    // Record the `no-mouse` choice so an app can tell —
    // via `TuiBackend::mouse_enabled()` — that no mouse events will ever
    // arrive this session, instead of finding out by a mouse gesture
    // silently never firing.
    backend.set_mouse_enabled(config.mouse);
    backend.set_fill_theme_background(config.fill_theme_background);
    // Record the SGR-Pixels negotiation outcome — see
    // `crate::backend::BackendCaps::sgr_pixel_mouse`'s doc. `cell_pixel_size`
    // stays the identity `(1.0, 1.0)` whenever `sgr_pixel_mouse` is `false`,
    // so `TuiBackend::poll_events`/`wait_events` dividing by it is always a
    // no-op in that (overwhelmingly common) case.
    backend.set_sgr_pixel_mouse(sgr_pixel_mouse);
    backend.set_cell_pixel_size(cell_pixel_size);
    // Record the image-transport negotiation outcome — see
    // `TuiBackend::kitty_graphics`'s and `TuiBackend::sixel_graphics`'s docs.
    backend.set_kitty_graphics_supported(kitty_graphics_supported);
    backend.set_sixel_graphics_supported(sixel_graphics_supported);
    backend.set_kitty_graphics_cell_px(graphics_cell_px);
    let crossterm_backend = CrosstermBackend::new(stdout);
    // Quantise every frame's SGR to what this terminal actually supports
    // — `backend.color_depth()` was detected from
    // `COLORTERM`/`TERM` inside `TuiBackend::new()` above.
    let depth_limited = DepthLimitedBackend::new(crossterm_backend, backend.color_depth());
    let mut terminal = Terminal::new(depth_limited)?;
    terminal.clear()?;
    // Shared, not owned outright: nested dialog loops need to draw
    // through this *same* `Terminal` instance — a second, independently
    // constructed one would desync ratatui's diff cache from the
    // physical screen the moment control returns here (see
    // `tui::services`'s module doc, "Dialogs" section, for exactly why).
    let terminal = Rc::new(RefCell::new(terminal));
    let dialog_surface: Rc<RefCell<dyn crate::tui::services::DialogSurface>> = terminal.clone();
    backend.tui_services().set_dialog_surface(dialog_surface);
    backend
        .tui_services()
        .set_terminal_suspend(Box::new(LiveTerminalSuspend {
            terminal: terminal.clone(),
            kbd_enhanced,
            sgr_pixel_mouse,
            mouse: config.mouse,
        }));

    Ok(TerminalSetup {
        terminal,
        backend,
        kbd_enhanced,
        sgr_pixel_mouse,
    })
}

/// Restore the terminal to its pre-[`setup_terminal`] state: pop the
/// kitty keyboard enhancement flags, disable SGR-Pixels mouse mode,
/// delete every Kitty-graphics image this session transmitted, disable
/// raw mode, disable mouse capture / bracketed paste, leave the
/// alternate screen, and show the cursor — the exact reverse of
/// [`setup_terminal`]'s negotiation. Every step is best-effort (`let _ =`):
/// a terminal that refused one of these on the way in isn't going to
/// error usefully on the way out either, and a caller tearing down mid-
/// panic (see [`run_with`]) needs this to never itself panic.
fn teardown_terminal(
    terminal: &Rc<RefCell<Terminal<LiveBackend>>>,
    kbd_enhanced: bool,
    sgr_pixel_mouse: bool,
    mouse: bool,
    kitty_graphics: bool,
) {
    use ratatui::crossterm::event::{DisableBracketedPaste, DisableMouseCapture};

    let mut terminal = terminal.borrow_mut();
    if kbd_enhanced {
        let _ = pop_keyboard_enhancement(terminal.backend_mut());
    }
    if sgr_pixel_mouse {
        // `?1016l` ahead of `DisableMouseCapture`, mirroring the enable
        // order — this runs on every exit path (including
        // a panic), so a session that turned pixel mode on always turns
        // it back off.
        let _ = disable_sgr_pixel_mouse(terminal.backend_mut());
    }
    if kitty_graphics {
        // `a=d,d=A`: free every image id this session ever transmitted,
        // not just the ones still placed — a terminal that doesn't
        // understand the APC sequence at all simply ignores it.
        let backend = terminal.backend_mut();
        let _ = backend.write_all(super::kitty_graphics::delete_all().as_bytes());
        let _ = backend.flush();
    }
    let _ = disable_raw_mode();
    if mouse {
        let _ = execute!(
            terminal.backend_mut(),
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
    } else {
        let _ = execute!(
            terminal.backend_mut(),
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
    }
    let _ = terminal.show_cursor();
}

/// Live [`crate::tui::services::TerminalSuspend`]: shares `setup_terminal`'s
/// own `Terminal` plus the modes it negotiated, so suspend/resume touch
/// exactly what this session enabled.
struct LiveTerminalSuspend {
    terminal: Rc<RefCell<Terminal<LiveBackend>>>,
    kbd_enhanced: bool,
    sgr_pixel_mouse: bool,
    mouse: bool,
}

impl super::services::TerminalSuspend for LiveTerminalSuspend {
    fn suspend(&mut self) -> io::Result<()> {
        use ratatui::crossterm::event::{DisableBracketedPaste, DisableMouseCapture};

        let mut terminal = self.terminal.borrow_mut();
        if self.kbd_enhanced {
            pop_keyboard_enhancement(terminal.backend_mut())?;
        }
        if self.sgr_pixel_mouse {
            disable_sgr_pixel_mouse(terminal.backend_mut())?;
        }
        disable_raw_mode()?;
        if self.mouse {
            execute!(
                terminal.backend_mut(),
                DisableMouseCapture,
                DisableBracketedPaste,
                LeaveAlternateScreen
            )?;
        } else {
            execute!(
                terminal.backend_mut(),
                DisableBracketedPaste,
                LeaveAlternateScreen
            )?;
        }
        terminal.show_cursor()?;
        terminal.backend_mut().flush()
    }

    fn resume(&mut self) -> io::Result<()> {
        use ratatui::crossterm::event::{EnableBracketedPaste, EnableMouseCapture};

        enable_raw_mode()?;
        let mut terminal = self.terminal.borrow_mut();
        if self.mouse {
            execute!(
                terminal.backend_mut(),
                EnterAlternateScreen,
                EnableMouseCapture,
                EnableBracketedPaste
            )?;
        } else {
            execute!(
                terminal.backend_mut(),
                EnterAlternateScreen,
                EnableBracketedPaste
            )?;
        }
        if self.kbd_enhanced {
            push_keyboard_enhancement_flags(terminal.backend_mut())?;
        }
        if self.sgr_pixel_mouse {
            enable_sgr_pixel_mouse(terminal.backend_mut())?;
        }
        terminal.hide_cursor()?;
        // The child was free to overwrite the whole screen; ratatui's own
        // diff cache has no way to know that, so force a full repaint on
        // the next frame rather than diffing against stale content.
        terminal.clear()
    }
}

// `StepOutcome` — what happened during one non-blocking `step`/`pump` call
// — is defined once in `crate::runner` and shared by every backend's
// embedding-friendly runner (`TuiRunner` here,
// `crate::gtk::run::GtkRunner` on GTK), the same way `Reaction` already is;
// re-exported (not just imported) so existing in-crate callers that reach
// it through this module keep working.
pub use crate::runner::StepOutcome;

/// Non-blocking / bounded-wait entry points for a host that owns its own
/// event loop.
///
/// [`run`]/[`run_with`] each own the whole process: they block forever
/// (subject only to [`Reaction::Exit`]) inside a loop that waits on
/// crossterm, renders, and dispatches. That's the right shape for a
/// process whose only job is running one quadraui app, but it can't be
/// embedded inside a host that already owns its own loop and needs to
/// interleave quadraui's work with its own — Node's libuv reactor, a .NET
/// `SynchronizationContext`, Python's `asyncio` loop, a game engine's
/// per-frame tick. `TuiRunner` is the exact same setup, frame paint, and
/// event dispatch [`run_with`] uses (`run_with` is now written in terms of
/// it — see its body), split into a constructor plus two single-iteration
/// entry points a host calls at whatever cadence suits it:
///
/// - [`TuiRunner::step`] — never blocks. Repaints if needed, drains
///   whatever events are already queued ([`Backend::poll_events`]),
///   dispatches them, ticks, and returns. The counterpart of a
///   non-blocking `crossterm::event::poll(Duration::ZERO)` iteration.
/// - [`TuiRunner::pump`] — like `step`, but if nothing is queued yet,
///   blocks for up to `timeout` waiting for the first native event (or a
///   background [`Backend::waker`] payload) before giving up — bounded
///   the same way `crossterm::event::poll(timeout)` is.
///
/// Both return a [`StepOutcome`] rather than looping internally, so the
/// host decides what "call it again" means: a libuv idle handle, an
/// `asyncio` task rescheduled on its own loop, a fixed per-frame budget in
/// a game loop.
///
/// A background thread's [`Backend::waker`] call needs no extra wiring to
/// reach a `TuiRunner`-driven loop: TUI's `waker()` implementation simply
/// pushes the payload into a queue that [`Backend::poll_events`]/
/// [`Backend::wait_events`] already drain unconditionally on every call
/// (see that method's doc) — the same drain `step`/`pump` use internally.
/// A host polling via `step()` on its own timer observes the payload on
/// its next call; a host blocked in `pump(timeout)` observes it once
/// `timeout` elapses at the latest (TUI has no way to interrupt
/// crossterm's blocking read early — see [`Backend::waker`]'s "simplest of
/// the four" note — so a host that wants tighter wake latency than its own
/// poll cadence should keep `timeout` short rather than relying on an
/// early wake).
///
/// Terminal teardown (raw mode, alternate screen, mouse capture, kitty/
/// SGR-Pixels negotiation) happens automatically the moment `step`/`pump`
/// observes [`Reaction::Exit`] (surfaced as [`StepOutcome::Exited`]), and
/// again — idempotently — on [`Drop`], so a host that stops calling
/// `step`/`pump` early (abandons the runner, or lets a panic unwind
/// through it) still gets its terminal back.
pub struct TuiRunner<A: AppLogic> {
    terminal: Rc<RefCell<Terminal<LiveBackend>>>,
    backend: TuiBackend,
    app: A,
    needs_redraw: bool,
    // Trailing-edge resize debounce state (see `crate::runtime::ResizeDebouncer`).
    // Holds the most recent viewport from a burst of `WindowResized` events and
    // dispatches a single settled resize once `RESIZE_SETTLE` elapses with
    // no newer one.
    resize_debouncer: ResizeDebouncer,
    resize_deadline: Option<Instant>,
    kbd_enhanced: bool,
    sgr_pixel_mouse: bool,
    mouse: bool,
    finished: bool,
    // See `Self::attach_control`. `None` until a caller opts in — most
    // apps never do, so this stays a plain `Option` rather than an
    // always-constructed channel nobody drains.
    #[cfg(feature = "control")]
    control: Option<ControlPort>,
}

impl<A: AppLogic> TuiRunner<A> {
    /// Build a runner with the default [`RunConfig`] (mouse capture
    /// enabled). Negotiates the terminal (see [`setup_terminal`]), seeds
    /// the viewport from the real terminal size, and calls `app.setup()`
    /// before returning — exactly what [`run`]/[`run_with`] do before
    /// entering their internal loop.
    pub fn new(app: A) -> io::Result<Self> {
        Self::new_with(app, RunConfig::default())
    }

    /// Like [`Self::new`], but with an explicit [`RunConfig`] — e.g.
    /// [`RunConfig::no_mouse`].
    pub fn new_with(mut app: A, config: RunConfig) -> io::Result<Self> {
        let mouse = config.mouse;
        let TerminalSetup {
            terminal,
            mut backend,
            kbd_enhanced,
            sgr_pixel_mouse,
        } = setup_terminal(config)?;

        // Seed the viewport from the real terminal size BEFORE `setup()`.
        // `TuiBackend::new()` alone seeds a fixed `Viewport::default()`
        // (80×24); if `app.setup()` reads `backend.viewport()` to size a
        // side effect (e.g. spawning an embedded PTY at the viewport's
        // cell dimensions) it would otherwise always see 80×24 until the
        // first `WindowResized` event.
        let size = terminal.borrow().size()?;
        backend.begin_frame(crate::Viewport::new(
            size.width as f32,
            size.height as f32,
            1.0,
        ));

        app.setup(&mut backend);

        Ok(Self {
            terminal,
            backend,
            app,
            needs_redraw: true,
            resize_debouncer: ResizeDebouncer::new(),
            resize_deadline: None,
            kbd_enhanced,
            sgr_pixel_mouse,
            mouse,
            finished: false,
            #[cfg(feature = "control")]
            control: None,
        })
    }

    /// Attach a backend-neutral control channel (see [`crate::control`]'s
    /// module doc) to this runner, returning the cloneable
    /// [`ControlHandle`] a thread that does not own this event loop uses
    /// to drive it — snapshot the current [`crate::A11yTree`], route an
    /// assistive-technology-style action against it, or synthesize key
    /// input through the same pipeline real keyboard input goes through
    /// (see [`control_dispatch`]'s doc), all serviced once per
    /// [`Self::step`]/[`Self::pump`] iteration alongside native events.
    /// Replaces any previously attached channel — only the most recently
    /// attached one is serviced.
    #[cfg(feature = "control")]
    #[cfg_attr(docsrs, doc(cfg(feature = "control")))]
    pub fn attach_control(&mut self) -> ControlHandle {
        let (handle, port) = control::channel(self.backend.waker());
        self.control = Some(port);
        handle
    }

    /// Shared access to the app — e.g. for a host inspecting state between
    /// `step`/`pump` calls.
    pub fn app(&self) -> &A {
        &self.app
    }

    /// Mutable access to the app.
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// Shared access to the backend.
    pub fn backend(&self) -> &TuiBackend {
        &self.backend
    }

    /// Mutable access to the backend — e.g. to call
    /// [`Backend::request_frame_in`] directly from host code.
    pub fn backend_mut(&mut self) -> &mut TuiBackend {
        &mut self.backend
    }

    /// Disjoint mutable access to both the backend and the `AppLogic` this
    /// runner drives — for host code that needs to call a `&mut dyn
    /// Backend` method (e.g. [`crate::compose::ContextMenuController::open`])
    /// and mutate `AppLogic`-owned controller state in the same call,
    /// outside [`Self::step`]/[`Self::pump`] where both are normally
    /// threaded through together. Mirrors [`Self::backend_mut`]/
    /// [`Self::app_mut`]'s split halves, and
    /// [`crate::tui::testing::TuiDriver::parts_mut`]'s identical shape for
    /// the headless driver.
    pub fn parts_mut(&mut self) -> (&mut TuiBackend, &mut A) {
        (&mut self.backend, &mut self.app)
    }

    /// One non-blocking pass: repaint if needed, drain whatever events are
    /// already queued (never blocks), dispatch them, tick, and return. See
    /// the type-level doc for the full contract.
    pub fn step(&mut self) -> io::Result<StepOutcome> {
        self.run_one(None)
    }

    /// One pass, blocking for up to `timeout` if nothing is queued yet.
    /// See the type-level doc for the full contract.
    pub fn pump(&mut self, timeout: Duration) -> io::Result<StepOutcome> {
        self.run_one(Some(timeout))
    }

    /// Paint one frame (clearing first on `full_repaint`), flush its
    /// Kitty-graphics bytes, and clear [`Self::needs_redraw`].
    fn redraw_now(&mut self, full_repaint: bool) -> io::Result<()> {
        let mut guard = self.terminal.borrow_mut();
        if full_repaint {
            guard.clear()?;
            self.backend.invalidate_sixel_images();
        }
        render_frame(&mut guard, &mut self.backend, &self.app)?;
        flush_kitty_graphics_writes(&mut self.backend, guard.backend_mut())?;
        self.needs_redraw = false;
        Ok(())
    }

    fn run_one(&mut self, block_for: Option<Duration>) -> io::Result<StepOutcome> {
        if self.finished {
            return Ok(StepOutcome::Exited);
        }

        // A pending `Backend::request_full_repaint` forces a
        // redraw even if nothing else asked for one this iteration — see
        // `Backend::request_full_repaint`'s doc. A pending
        // `TuiPlatformServices::take_pending_full_repaint` does the same
        // after `run_in_terminal`'s resume or a nested dialog loop drew
        // over the physical screen outside ratatui's own diff.
        let full_repaint = self.backend.take_full_repaint_requested()
            | self.backend.tui_services().take_pending_full_repaint();
        self.needs_redraw |= full_repaint;
        if self.needs_redraw {
            self.redraw_now(full_repaint)?;
        }

        // `step` (`block_for: None`) never blocks — `Backend::poll_events`
        // drains whatever's already queued. `pump` (`block_for:
        // Some(ceiling)`) blocks for up to the nearer of `ceiling`, any
        // pending `Backend::request_frame_in`/`Reaction::RedrawAfter`
        // deadline, and the still-pending debounced-resize deadline below.
        let events = match block_for {
            Some(ceiling) => {
                let mut timeout = self.backend.frame_poll_timeout(ceiling);
                if let Some(d) = self.resize_deadline {
                    timeout = timeout.min(d.saturating_duration_since(Instant::now()));
                }
                self.backend.wait_events(timeout)
            }
            None => self.backend.poll_events(),
        };
        // Clear an elapsed frame deadline *before* dispatching this
        // batch's events or calling `tick` — see
        // `crate::runtime::FrameScheduler::clear_if_due`'s doc for why the
        // order matters (a fresh request made by either must survive
        // this).
        self.backend.clear_frame_deadline_if_due();

        for event in events {
            if let Some(outcome) = self.handle_native_event(event)? {
                return Ok(outcome);
            }
            // A batch's later events must see the state this one produced
            // (e.g. a binding's controlled `TextInput` value), as in
            // `TuiDriver::dispatch`.
            if self.needs_redraw {
                self.redraw_now(false)?;
            }
        }

        // Stdin is permanently gone (see `Backend::poll_events`'s
        // `stdin_hung_up` guard): no native event will ever arrive again,
        // so exit cleanly instead of polling forever.
        if self.backend.input_gone() {
            return Ok(self.finish());
        }

        // Fire the debounced resize once the drag has settled.
        if self.resize_deadline.is_some_and(|d| Instant::now() >= d) {
            self.resize_deadline = None;
            if let Some(viewport) = self.resize_debouncer.take() {
                if let Some(outcome) = self.dispatch_and_map(UiEvent::WindowResized { viewport })? {
                    return Ok(outcome);
                }
            }
        }

        // Periodic tick — called after every event batch (including an
        // empty one, whether from an empty `poll_events` drain or a
        // `pump` timeout). Lets apps drive timer logic without synthetic
        // event injection.
        match self.app.tick(&mut self.backend) {
            Reaction::Continue => {}
            Reaction::Redraw => self.needs_redraw = true,
            Reaction::RedrawAfter(d) => self.backend.request_frame_in(d),
            Reaction::Exit => return Ok(self.finish()),
        }

        // Service whatever a background thread queued via `attach_control`'s
        // `ControlHandle` since the last iteration — snapshot/act/key/type
        // requests dispatch through `control_dispatch`, the same backend
        // translation + pre-processing pipeline real input goes through
        // (see that function's doc), so their `Reaction` is applied the
        // same way the tick's is just above.
        #[cfg(feature = "control")]
        if let Some(port) = &self.control {
            match port.service(&mut self.app, &mut self.backend, control_dispatch) {
                Reaction::Continue => {}
                Reaction::Redraw => self.needs_redraw = true,
                Reaction::RedrawAfter(d) => self.backend.request_frame_in(d),
                Reaction::Exit => return Ok(self.finish()),
            }
        }

        Ok(StepOutcome::Continue)
    }

    /// Debounce a `WindowResized` burst: coalesce to the latest size
    /// and defer dispatch until the drag settles (painting stays live
    /// regardless — [`render_frame`] re-reads the real terminal size every
    /// frame). Everything else dispatches through
    /// [`Self::dispatch_and_map`].
    fn handle_native_event(&mut self, event: UiEvent) -> io::Result<Option<StepOutcome>> {
        if let UiEvent::WindowResized { viewport } = event {
            // A font-size change resizes the terminal in
            // *pixels* without necessarily changing its row/column count,
            // silently invalidating the cached `TuiBackend::cell_pixel_size`
            // divisor SGR-Pixels mouse scaling depends on — re-query on
            // every resize, not just at startup.
            if self.backend.sgr_pixel_mouse() {
                match query_cell_pixel_size() {
                    Some(size) => self.backend.set_cell_pixel_size(size),
                    None => {
                        // The terminal stopped reporting a usable pixel
                        // size mid-session but is still in `?1016h` mode —
                        // turn it off at the terminal itself (mirroring
                        // teardown), not just in our own state, so we
                        // don't keep dividing raw pixel offsets by the
                        // identity divisor.
                        let _ = disable_sgr_pixel_mouse(self.terminal.borrow_mut().backend_mut());
                        self.backend.set_sgr_pixel_mouse(false);
                        self.backend
                            .set_cell_pixel_size(crate::TerminalCellSize::new(1.0, 1.0));
                    }
                }
            }
            // Same invalidation for the image-transport cell pixel size —
            // only worth re-measuring when a transport is actually in
            // use, since `query_graphics_cell_px` falls all the way
            // through to a live `CSI 16 t` round trip when `TIOCGWINSZ`
            // comes back empty.
            if self.backend.kitty_graphics().is_some() || self.backend.sixel_graphics().is_some() {
                self.backend
                    .set_kitty_graphics_cell_px(query_graphics_cell_px());
            }
            self.resize_debouncer.note(viewport);
            self.resize_deadline = Some(Instant::now() + RESIZE_SETTLE);
            self.needs_redraw = true;
            return Ok(None);
        }
        self.dispatch_and_map(event)
    }

    fn dispatch_and_map(&mut self, event: UiEvent) -> io::Result<Option<StepOutcome>> {
        match dispatch_event(event, &mut self.backend, &mut self.app) {
            EventOutcome::Continue => Ok(None),
            EventOutcome::Redraw => {
                self.needs_redraw = true;
                Ok(None)
            }
            EventOutcome::RedrawAfter(d) => {
                self.backend.request_frame_in(d);
                Ok(None)
            }
            EventOutcome::Exit => Ok(Some(self.finish())),
        }
    }

    /// Idempotent terminal teardown. Called internally the moment
    /// `Reaction::Exit`/`EventOutcome::Exit` is observed, and again (as a
    /// no-op by then) from [`Drop`] — the safety net for a host that
    /// abandons the runner, or a panic that unwinds through it, without
    /// ever seeing [`StepOutcome::Exited`].
    fn finish(&mut self) -> StepOutcome {
        if !self.finished {
            teardown_terminal(
                &self.terminal,
                self.kbd_enhanced,
                self.sgr_pixel_mouse,
                self.mouse,
                self.backend.kitty_graphics().is_some(),
            );
            self.finished = true;
        }
        StepOutcome::Exited
    }
}

impl<A: AppLogic> Drop for TuiRunner<A> {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Every cell under a popup painted this frame, with its position.
fn painted_popup_cells(buf: &ratatui::buffer::Buffer) -> Vec<((u16, u16), ratatui::buffer::Cell)> {
    let mut cells = Vec::new();
    for popup in crate::popup::painted_popups() {
        let r = popup.rect;
        let rect =
            ratatui::layout::Rect::new(r.x as u16, r.y as u16, r.width as u16, r.height as u16);
        for p in rect.intersection(buf.area).positions() {
            cells.push(((p.x, p.y), buf[(p.x, p.y)].clone()));
        }
    }
    cells
}

/// Render one frame.
///
/// Runs `app.render` inside the backend's frame scope, overlays the active
/// text-selection highlight, applies any editor cursor position painted
/// this frame, and finalises the frame. Generic over the ratatui backend
/// `B` so every caller — the live runner (`CrosstermBackend` wrapping real
/// stdout), the headless `TestBackend` driver, and the headless *vt100*
/// driver (`CrosstermBackend` wrapping an in-memory ANSI sink)
/// — share one paint path.
///
/// The viewport fed to `begin_frame` is derived from `frame.area()` inside
/// the `terminal.draw` closure, which needs no size query — it reads
/// whatever `Terminal::draw`'s internal `autoresize()` just resized the
/// buffer to. This is strictly more correct than a size passed in by the
/// caller: a stale caller-supplied size could diverge from the buffer's
/// real extent and panic.
pub(crate) fn paint_frame<A, B>(
    terminal: &mut Terminal<B>,
    backend: &mut TuiBackend,
    app: &A,
) -> io::Result<()>
where
    A: AppLogic,
    B: ratatui::backend::Backend,
{
    terminal
        .draw(|frame| {
            // Derive the layout-sizing viewport from the *actual*
            // frame area `Terminal::draw`'s internal `autoresize()` just
            // computed for this call. Between such a pre-closure query and
            // `terminal.draw` running, the real terminal can shrink; `autoresize()`
            // reallocates `frame.buffer_mut()` for the new, smaller size right before
            // this closure runs, so `frame.area()` is always in sync with
            // the buffer `app.render` is about to paint into. Sizing the
            // layout pass from a stale, larger size produced panics: window rects
            // computed against the old size indexed past the already-shrunk buffer's
            // real extent.
            let frame_area = frame.area();
            backend.begin_frame(crate::Viewport::new(
                frame_area.width as f32,
                frame_area.height as f32,
                1.0,
            ));
            // Before render, so `tint_bg` blends onto the theme, not `Reset`.
            backend.resolve_reset_cells_to_theme(frame.buffer_mut());
            backend.enter_frame_scope(frame, |b| {
                // TUI is single-area; always pass the default `AreaId`,
                // then paint open popups above the frame.
                app.render(b, A::AreaId::default());
                crate::popup::paint_open_popups(b);
            });
            // Clear any `underline_color` ConPTY would misparse as
            // blink/faint before any further
            // post-processing touches the buffer — see
            // `TuiBackend::strip_unsupported_underline_colors`'s doc for
            // why this single per-frame sweep, not a parameter threaded
            // through each rasteriser, is the chosen choke point.
            backend.strip_unsupported_underline_colors(frame.buffer_mut());
            // Again after, for cells a widget painted `bg: None`/`fg: None`.
            backend.resolve_reset_cells_to_theme(frame.buffer_mut());
            // Open popups stay above the selection highlight and focus
            // ring painted below: their cells are put back afterwards.
            let popup_cells = painted_popup_cells(frame.buffer_mut());
            // Selection highlight before the focus ring: a focused
            // `TextDisplay`'s tab-stop rect and its selection's bounds are
            // the same rect, and caching the selection's text after the
            // ring had overwritten those cells with border glyphs would
            // make Ctrl-C copy the ring's glyphs. Both run after
            // `enter_frame_scope`, so the frame borrow does not conflict.
            backend.apply_selection_highlight(frame.buffer_mut());
            // The ring overlays the widget's content and the highlight.
            // Its rect is resolved from this frame's own tab stops, after
            // `app.render`: an engine backing a `"form"` extra excludes
            // the form's own stop only once `InteractionEngine::sync_forms`
            // (run from `app.render`) has recorded that focus landed on
            // it, so a rect resolved before `render` would ring the form's
            // whole multi-row rect, one frame early, over its field rows.
            let focus_ring_rect =
                crate::runtime::focused_stop_rect(backend, app, A::AreaId::default());
            if let Some(rect) = focus_ring_rect {
                backend.draw_focus_ring_on_buffer(frame.buffer_mut(), rect);
            }
            let buf = frame.buffer_mut();
            for (at, cell) in popup_cells {
                buf[at] = cell;
            }
            // Last buffer pass: every overlay has painted, so each Sixel
            // image knows which of its cells are still its own.
            backend.finish_sixel_frame(buf);
            // Apply the caret whatever last called `CellSurface::set_cursor`
            // this frame placed (an editor's bar or underline caret). A
            // widget paints only the buffer, not the `Frame`, so the
            // position is stashed on `TuiBackend` for this one place per
            // frame with access to the real `Frame::set_cursor_position`.
            // `run_with_shell` and `TuiDriver` both go through this same
            // `render_frame`, so they pick up the behavior for free.
            backend.apply_last_cell_surface_cursor(frame);
        })
        .map_err(|e| io::Error::other(e.to_string()))?;
    backend.end_frame();
    Ok(())
}

/// Write every Kitty-graphics transmit/placement/delete escape sequence
/// `backend` queued while painting the most recent frame (see
/// [`crate::tui::backend::TuiBackend::take_pending_kitty_graphics_writes`])
/// to `writer`, then flush.
///
/// A sibling of [`paint_frame`], not a step inside it: `paint_frame`
/// stays generic over plain `ratatui::backend::Backend` alone, since
/// `TestBackend` — what the headless `TuiDriver` paints through — has
/// no raw `io::Write` of its own to write a bare APC escape sequence
/// into, only a retained cell buffer. The live runner (and any other
/// real-terminal caller) calls this right after `render_frame`/
/// `paint_frame` returns, against `terminal.backend_mut()`, which does
/// implement `io::Write`. A no-op (nothing queued) on a build without
/// the `tui-images` feature.
pub(crate) fn flush_kitty_graphics_writes(
    backend: &mut TuiBackend,
    writer: &mut impl io::Write,
) -> io::Result<()> {
    let bytes = backend.take_pending_kitty_graphics_writes();
    if bytes.is_empty() {
        return Ok(());
    }
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Render one frame.
///
/// Thin, name-preserving wrapper over [`paint_frame`] for the live runner
/// (real stdout) and the headless `TestBackend` driver — both call sites
/// that previously needed explicit size handling. `paint_frame` derives
/// the viewport from `frame.area()` internally, so this wrapper's only
/// remaining job is giving the two live-ish callers a name distinct from
/// the vt100 driver's direct [`paint_frame`] call.
pub(crate) fn render_frame<A, B>(
    terminal: &mut Terminal<B>,
    backend: &mut TuiBackend,
    app: &A,
) -> io::Result<()>
where
    A: AppLogic,
    B: ratatui::backend::Backend,
{
    paint_frame(terminal, backend, app)
}

// `EventOutcome` — what the frame loop should do after [`dispatch_event`]
// handles one event — is defined once in `crate::runtime` and shared by
// every backend runner; imported at the top of this file.

/// Dispatch one [`UiEvent`] through the app, applying the shared runner
/// pre-processing pipeline first.
///
/// The pre-processing itself — ActivityBar keyboard-focus redirect,
/// Tab/Shift+Tab focus cycling, Ctrl-C copy, Ctrl-V/Ctrl-Shift-V paste,
/// middle-click PRIMARY-selection paste (a no-op on TUI — see
/// [`crate::backend::Clipboard::read_primary_selection`]'s default),
/// Ctrl-A select-all, selection-display clearing, `TextSelectionChanged`
/// — lives in [`crate::runtime::preprocess_event`],
/// shared with GTK/macOS/Windows; see that function's doc for the exact
/// priority order and `TuiBackend`'s `PreprocessBackend` impl for TUI's
/// two documented differences (a lenient Ctrl-C guard, and a no-op
/// `fold_double_click` — TUI already folds double-clicks upstream, in
/// [`TuiBackend::apply_dispatch`]/`translate_injected`).
pub(crate) fn dispatch_event<A: AppLogic>(
    event: UiEvent,
    backend: &mut TuiBackend,
    app: &mut A,
) -> EventOutcome {
    crate::runtime::preprocess_event(event, backend, app)
}

/// The dispatch callback [`crate::control::ControlPort::service`] runs for
/// every [`UiEvent`] a [`ControlRequest`] synthesizes — the same two-stage
/// pipeline [`crate::tui::testing::TuiDriver::dispatch`] runs for a
/// scripted test event: backend translation
/// ([`TuiBackend::translate_injected`] — drag state, accelerator
/// matching, double-click folding) followed by [`dispatch_event`] per
/// resulting event. This is what makes `ControlHandle::key`/`type_text`
/// behave like real keyboard input — Tab focus cycling, declared
/// accelerators, Ctrl-C/V/A — instead of a direct `AppLogic::handle` call
/// that bypasses all of it. Shared by [`TuiRunner::run_one`]'s
/// control-channel servicing and
/// [`crate::tui::testing::TuiDriver::service_control`], so a control
/// request behaves identically on a live and a headless runner.
///
/// [`ControlRequest`]: crate::control::ControlRequest
#[cfg(feature = "control")]
pub(crate) fn control_dispatch<A: AppLogic>(
    event: UiEvent,
    app: &mut A,
    backend: &mut TuiBackend,
) -> Reaction {
    let mut reaction = Reaction::Continue;
    for translated in backend.translate_injected(vec![event]) {
        reaction = reaction.merge(dispatch_event(translated, backend, app));
    }
    reaction
}

/// Push kitty keyboard protocol flags (best-effort). Returns whether
/// the push succeeded; the caller pops on exit only if so, and
/// records this on [`TuiBackend`] via
/// [`crate::tui::backend::TuiBackend::set_kitty_keyboard`] so an app can
/// read it before relying on a gesture that needs it.
///
/// `REPORT_ALTERNATE_KEYS` is part of the set because the other flags on
/// their own make a shifted symbol *less* usable, not more: with
/// `REPORT_ALL_KEYS_AS_ESCAPE_CODES` the terminal reports `:` as the base
/// key `;` plus a `SHIFT` modifier, and the shifted glyph is only
/// recoverable from the CSI-u `alternate-key-codes` field this flag asks
/// for — which crossterm reads, substituting the glyph and clearing
/// `SHIFT` itself. [`super::events::crossterm_key_to_uievent`] brings what
/// arrives to one shape either way.
///
/// The support check itself is [`crate::tui::caps::probe_kitty_keyboard`],
/// not a direct `supports_keyboard_enhancement()` call — see that
/// function's doc for why the fallback to the environment heuristic
/// matters (a terminal that supports the protocol but sits behind a
/// multiplexer/relay that swallows the query/response round trip must not
/// collapse to "unsupported").
fn push_keyboard_enhancement(stdout: &mut io::Stdout) -> bool {
    if !super::caps::probe_kitty_keyboard() {
        return false;
    }
    push_keyboard_enhancement_flags(stdout).is_ok()
}

/// The `PushKeyboardEnhancementFlags` write without the capability probe,
/// shared by [`push_keyboard_enhancement`] and [`LiveTerminalSuspend::resume`].
fn push_keyboard_enhancement_flags(w: &mut impl io::Write) -> io::Result<()> {
    use ratatui::crossterm::event::{KeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
    execute!(
        w,
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
        )
    )
}

fn pop_keyboard_enhancement(backend: &mut LiveBackend) -> io::Result<()> {
    use ratatui::crossterm::event::PopKeyboardEnhancementFlags;
    execute!(backend, PopKeyboardEnhancementFlags)
}

/// Resolve this terminal's real per-cell pixel size from a live
/// `window_size()` query, or `None` when it can't be
/// determined: the query itself fails (always the case on Windows —
/// crossterm's own doc says pixel size "is not implemented for the Windows
/// API"), or it succeeds but reports a `0` for any of `rows`/`columns`/
/// `width`/`height` — a real terminal that simply doesn't fill
/// `ws_xpixel`/`ws_ypixel` (documented as "unused" by
/// <https://man7.org/linux/man-pages/man4/tty_ioctl.4.html> on unix). Either
/// way, SGR-Pixels mode must not be enabled without a real, non-zero
/// divisor to scale its coordinates back into cells — see
/// [`run_with`]'s call site.
fn query_cell_pixel_size() -> Option<crate::TerminalCellSize> {
    let ws = ratatui::crossterm::terminal::window_size().ok()?;
    if ws.rows == 0 || ws.columns == 0 || ws.width == 0 || ws.height == 0 {
        return None;
    }
    Some(crate::TerminalCellSize::new(
        ws.width as f32 / ws.columns as f32,
        ws.height as f32 / ws.rows as f32,
    ))
}

/// Resolve the per-cell pixel size image placement (Kitty or Sixel) needs, as a
/// whole-pixel `(width, height)` pair. Prefers the already-available
/// `TIOCGWINSZ`-backed [`query_cell_pixel_size`] (rounded to the nearest
/// whole pixel), falling back to a live `CSI 16 t` query —
/// `caps::query_cell_pixel_size_csi16t`'s doc — when that's unavailable
/// (always the case on Windows) or reports a non-positive dimension.
fn query_graphics_cell_px() -> Option<(u16, u16)> {
    if let Some(size) = query_cell_pixel_size() {
        if size.width > 0.0 && size.height > 0.0 {
            return Some((size.width.round() as u16, size.height.round() as u16));
        }
    }
    super::caps::query_cell_pixel_size_csi16t()
}

/// Enable SGR-Pixels mouse mode (`CSI ? 1016 h`). Crossterm has no typed
/// `Command` for mode 1016 (only 1006, via `EnableMouseCapture`), so this
/// writes the raw DEC private-mode sequence directly — the same escape-sequence
/// shape [`ratatui::crossterm::event::EnableMouseCapture`] itself would use
/// for a mode crossterm did model.
fn enable_sgr_pixel_mouse(w: &mut impl io::Write) -> io::Result<()> {
    w.write_all(b"\x1b[?1016h")?;
    w.flush()
}

/// Disable SGR-Pixels mouse mode (`CSI ? 1016 l`) — the teardown-time
/// inverse of [`enable_sgr_pixel_mouse`]. Called ahead of
/// `DisableMouseCapture` in [`run_with`]'s teardown, mirroring the enable
/// order.
fn disable_sgr_pixel_mouse(w: &mut impl io::Write) -> io::Result<()> {
    w.write_all(b"\x1b[?1016l")?;
    w.flush()
}

// ── Selection pipeline tests ──────────────────────────────────────────────────
//
// These use `TuiDriver` to exercise the full dispatch_event + render_frame
// path (the same code the live runner and `run_with_shell` both use).
// Each test builds a minimal app that registers a text region, then
// verifies the selection pipeline's observable behaviour.

#[cfg(test)]
mod tests {
    use ratatui::style::Color as RatatuiColor;

    use crate::runner::{AppLogic, Reaction};
    use crate::tui::testing::TuiDriver;
    use crate::{Backend, Key, Point, Rect, TextRegion, UiEvent, WidgetId};

    // ── Minimal test app ──────────────────────────────────────────────────────

    /// Records `TextCopied` payloads and `TextSelectionChanged` anchor/focus
    /// so tests can assert on them without a real clipboard. Also records
    /// every event `handle` receives so tests can assert an
    /// intercepted event never reaches the app at all — the empty-clipboard
    /// half of the Ctrl-V/middle-click paste contract.
    struct SelectionRecorder {
        last_copied: Option<String>,
        selection_changes: Vec<(Point, Point)>,
        events: Vec<UiEvent>,
    }

    impl SelectionRecorder {
        fn new() -> Self {
            Self {
                last_copied: None,
                selection_changes: Vec::new(),
                events: Vec::new(),
            }
        }

        fn config_rect() -> Rect {
            // 20-wide × 5-tall text region at the top-left corner.
            Rect::new(0.0, 0.0, 20.0, 5.0)
        }
    }

    impl AppLogic for SelectionRecorder {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            // Register the text region every frame so dispatch_click can find it.
            backend.register_text_region(TextRegion {
                id: WidgetId::new("test-region"),
                bounds: Self::config_rect(),
                lines: vec![
                    "line one".into(),
                    "line two".into(),
                    "line three".into(),
                    "line four".into(),
                    "line five".into(),
                ],
            });
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.events.push(event.clone());
            match event {
                UiEvent::TextCopied(text) => {
                    self.last_copied = Some(text);
                    Reaction::Redraw
                }
                UiEvent::TextSelectionChanged { anchor, focus, .. } => {
                    self.selection_changes.push((anchor, focus));
                    Reaction::Redraw
                }
                UiEvent::KeyPressed {
                    key: Key::Char('q'),
                    ..
                } => Reaction::Exit,
                _ => Reaction::Continue,
            }
        }
    }

    // ── Tests ─────────────────────────────────────────────────────────────────

    /// Dragging across a registered `TextRegion` emits `TextSelectionChanged`.
    ///
    /// This exercises the full pipeline:
    ///   `MouseDown` → `dispatch_click` starts drag →
    ///   `MouseMoved` → `dispatch_mouse_drag` → `TextSelectionChanged` →
    ///   `dispatch_event` calls `set_active_text_selection`.
    #[test]
    fn drag_over_text_region_emits_selection_changed() {
        let mut driver = TuiDriver::new(SelectionRecorder::new(), 40, 10);

        // Start drag at (2, 0), move to (2, 2) — two rows.
        driver.mouse_down(2.0, 0.0);
        driver.mouse_move(2.0, 2.0);

        assert!(
            !driver.app().selection_changes.is_empty(),
            "drag over a text region must emit TextSelectionChanged"
        );
        let (anchor, _focus) = driver.app().selection_changes[0];
        // Anchor should be close to where the drag started.
        assert!(
            anchor.y < 1.0,
            "anchor row should be 0 (drag started at y=0), got y={}",
            anchor.y
        );
    }

    /// `Ctrl-C` with an active selection emits `TextCopied` to the app
    /// instead of forwarding the raw key press.
    #[test]
    fn ctrl_c_with_selection_emits_text_copied() {
        let mut driver = TuiDriver::new(SelectionRecorder::new(), 40, 10);

        // Build a selection by dragging.
        driver.mouse_down(0.0, 0.0);
        driver.mouse_move(0.0, 1.0);
        driver.mouse_up(0.0, 1.0);

        // Ctrl-C should fire TextCopied, not a raw KeyPressed.
        driver.ctrl_char('c');

        assert!(
            driver.app().last_copied.is_some(),
            "Ctrl-C with active selection must emit TextCopied to the app"
        );
    }

    /// `Ctrl-C` without any selection does NOT emit `TextCopied` — the raw
    /// `KeyPressed` is forwarded to the app instead (exit handled by 'q',
    /// but Ctrl-C without selection stays as a KeyPressed for the app).
    #[test]
    fn ctrl_c_without_selection_does_not_emit_text_copied() {
        let mut driver = TuiDriver::new(SelectionRecorder::new(), 40, 10);

        // No drag — no active selection.
        driver.ctrl_char('c');

        assert!(
            driver.app().last_copied.is_none(),
            "Ctrl-C without an active selection must NOT emit TextCopied"
        );
    }

    /// `DpiChanged` forces a repaint even when the app's own `handle`
    /// ignores it. `SelectionRecorder`'s catch-all arm
    /// returns `Reaction::Continue` for any event it doesn't recognise —
    /// exactly the "app has no opinion on this event" shape most
    /// existing examples have for a brand-new variant. Without
    /// `crate::runtime::preprocess_event`'s dedicated force-redraw step
    /// this would leave whatever pixels were on screen before the DPI
    /// change untouched. This is a shared-runtime test (not a
    /// GTK/macOS/Win-specific one) because `preprocess_event` is the one
    /// piece of plumbing all four backends funnel `DpiChanged` through —
    /// proving it here proves it for all three GUI runners at once.
    #[test]
    fn dpi_changed_forces_redraw_even_when_app_ignores_it() {
        let mut driver = TuiDriver::new(SelectionRecorder::new(), 40, 10);

        let reaction = driver.dispatch(UiEvent::DpiChanged(2.0));

        assert_eq!(
            reaction,
            Reaction::Redraw,
            "DpiChanged must force a redraw regardless of the app's own Reaction"
        );
        assert!(
            driver.app().events.iter().any(
                |e| matches!(e, UiEvent::DpiChanged(scale) if (*scale - 2.0).abs() < f32::EPSILON)
            ),
            "the app must still observe the DpiChanged event itself, not just the forced redraw"
        );
    }

    /// `Ctrl-A` selects the entire registered text region and subsequent
    /// `Ctrl-C` copies the full content.
    #[test]
    fn ctrl_a_then_ctrl_c_copies_full_region() {
        let mut driver = TuiDriver::new(SelectionRecorder::new(), 40, 10);

        driver.ctrl_char('a'); // select-all
        driver.ctrl_char('c'); // copy

        assert!(
            driver.app().last_copied.is_some(),
            "Ctrl-A + Ctrl-C must copy the region content"
        );
        let text = driver.app().last_copied.as_deref().unwrap_or("");
        // The content must contain at least some of the region's lines.
        assert!(
            !text.is_empty(),
            "copied text must not be empty after Ctrl-A"
        );
    }

    /// A `MouseDown` clears the displayed selection without ending an ongoing
    /// drag (so the new drag can replace the old selection).
    #[test]
    fn mouse_down_clears_selection_display() {
        let mut driver = TuiDriver::new(SelectionRecorder::new(), 40, 10);

        // Build a selection.
        driver.mouse_down(0.0, 0.0);
        driver.mouse_move(0.0, 2.0);
        driver.mouse_up(0.0, 2.0);

        // Verify selection exists (active_selection is Some after mouse-up
        // because the TUI runner preserves the finalised selection).
        assert!(
            driver.backend().active_text_selection().is_some(),
            "drag should have established a selection before the test"
        );

        // A new MouseDown should clear the displayed selection.
        driver.mouse_down(0.0, 4.0);

        // After the new MouseDown the old highlight should be gone.
        assert!(
            driver.backend().active_text_selection().is_none(),
            "MouseDown must clear the previously displayed selection"
        );
    }

    /// Before this, TUI's `dispatch_event` never intercepted
    /// Ctrl-V at all (real terminals deliver a paste as crossterm's
    /// bracketed-paste `Event::Paste` → `UiEvent::ClipboardPaste` directly,
    /// a separate translation-layer path this test doesn't exercise). The
    /// shared `preprocess_event` pipeline now adds the same Ctrl-V/
    /// Ctrl-Shift-V keypress interception GTK/macOS/Windows already had, as
    /// a supplementary path (e.g. for a terminal/multiplexer that doesn't
    /// negotiate bracketed paste, or a scripted `KeyPressed` like this
    /// test's).
    ///
    /// Unlike `gtk::run::paste_tests`, this can't assert on the swallowed-
    /// vs-forwarded distinction against a *specific* clipboard payload:
    /// `TuiBackend` has no `install_test_clipboard` fake (GTK's is backed
    /// by a swappable `GtkClipboard` service; TUI's `TuiClipboard` always
    /// goes straight to a real `arboard::Clipboard`), and asserting on the
    /// host's real clipboard contents would be exactly the environment-
    /// dependent test `gtk::run::paste_tests`'s own doc comment warns
    /// against — green on headless CI, red (or silently wrong) on a
    /// developer desktop with something already copied. What *is* safe to
    /// pin here, on any host: Ctrl-V must never panic and must never reach
    /// `app.handle` as a literal `'v'` `KeyPressed` — whichever clipboard
    /// branch it takes, the raw keypress is always swallowed.
    #[test]
    fn ctrl_v_is_never_forwarded_as_a_raw_keypress() {
        let mut driver = TuiDriver::new(SelectionRecorder::new(), 40, 10);
        driver.ctrl_char('v');
        assert!(
            !driver.app().events.iter().any(|e| matches!(
                e,
                UiEvent::KeyPressed {
                    key: Key::Char('v'),
                    ..
                }
            )),
            "Ctrl-V must never fall through to app.handle as a raw 'v' \
             keypress, got {:?}",
            driver.app().events
        );
    }

    /// `cancel_text_selection_drag` ends an in-progress drag without
    /// clearing the active selection display.
    #[test]
    fn cancel_text_selection_drag_does_not_clear_display() {
        use crate::DragTarget;

        let mut backend = crate::tui::backend::TuiBackend::new();

        // Manually start a TextSelection drag (simulates what apply_dispatch
        // does on MouseDown inside a text region).
        backend
            .drag_state_handle()
            .borrow_mut()
            .begin(DragTarget::TextSelection {
                region: WidgetId::new("r"),
                anchor: Point::new(0.0, 0.0),
            });

        // Also set an active (finalised) selection.
        backend.set_active_text_selection(
            WidgetId::new("r"),
            Point::new(0.0, 0.0),
            Point::new(5.0, 0.0),
        );

        // Cancel the drag (PTY forwarding path).
        backend.cancel_text_selection_drag();

        // Drag state should be cleared.
        assert!(
            !backend.drag_state_handle().borrow().is_active(),
            "cancel_text_selection_drag must end the active drag"
        );

        // But the displayed selection should still be there.
        assert!(
            backend.active_text_selection().is_some(),
            "cancel_text_selection_drag must NOT clear the active selection display"
        );
    }

    // ── Editor cursor-position pipeline ────────────────────────────────────────
    //
    // An editor's bar or underline caret is applied to the real ratatui
    // `Frame` by `render_frame`, observable via `TestBackend`'s own cursor
    // state.

    /// Minimal app that paints a single-line `Editor` with a `Bar`-shaped
    /// cursor at a configurable column. `Bar`/`Underline` cursors are the
    /// shapes the editor's cell painter places through
    /// `CellSurface::set_cursor` (a `Block` cursor is drawn as an inverted
    /// cell instead).
    struct EditorCursorApp {
        cursor_col: usize,
        /// When false, `render` paints no editor at all — used to verify the
        /// cursor position doesn't linger from a previous frame.
        show_editor: bool,
    }

    impl EditorCursorApp {
        fn new(cursor_col: usize) -> Self {
            Self {
                cursor_col,
                show_editor: true,
            }
        }

        fn build_editor(&self) -> crate::Editor {
            crate::Editor {
                id: WidgetId::new("editor"),
                rect: Rect::new(0.0, 0.0, 20.0, 5.0),
                lines: vec![crate::EditorLine {
                    raw_text: "hello world".into(),
                    gutter_text: String::new(),
                    spans: vec![],
                    line_idx: 0,
                    is_current_line: true,
                    is_fold_header: false,
                    folded_line_count: 0,
                    git_diff: None,
                    diff_status: None,
                    diagnostics: vec![],
                    spell_errors: vec![],
                    is_breakpoint: false,
                    is_conditional_bp: false,
                    is_dap_current: false,
                    is_wrap_continuation: false,
                    segment_col_offset: 0,
                    annotation: None,
                    annotation_runs: Vec::new(),
                    ghost_suffix: None,
                    is_ghost_continuation: false,
                    indent_guides: vec![],
                    colorcolumns: vec![],
                }],
                cursor: Some(crate::EditorCursor {
                    pos: crate::EditorCursorPos {
                        view_line: 0,
                        col: self.cursor_col,
                    },
                    shape: crate::EditorCursorShape::Bar,
                }),
                extra_cursors: vec![],
                selection: None,
                extra_selections: vec![],
                yank_highlight: None,
                scroll_top: 0,
                scroll_left: 0,
                total_lines: 1,
                max_col: 11,
                gutter_char_width: 0,
                is_active: true,
                show_active_bg: false,
                has_git_diff: false,
                has_breakpoints: false,
                diagnostic_gutter: Default::default(),
                code_action_lines: Default::default(),
                bracket_match_positions: vec![],
                active_indent_col: None,
                tabstop: 4,
                cursorline: false,
                lightbulb_glyph: '\0',
                paint_options: Default::default(),
            }
        }
    }

    impl AppLogic for EditorCursorApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            if self.show_editor {
                let editor = self.build_editor();
                crate::DrawsPrimitives::draw_primitive(backend, editor.rect, &editor);
            }
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    /// A `Bar`-cursor `Editor` paints its `cursor_position` onto the real
    /// `Frame` — `render_frame` must apply it via `Frame::set_cursor_position`,
    /// observable through `TestBackend`'s own cursor state.
    #[test]
    fn editor_bar_cursor_position_reaches_the_terminal_frame() {
        let mut driver = TuiDriver::new(EditorCursorApp::new(3), 40, 10);

        // Gutter width 0, scroll_left 0 → screen x == cursor_col, screen y ==
        // the editor rect's origin row (0).
        assert_eq!(
            driver.terminal_cursor_position(),
            Some((3, 0)),
            "the editor's caret must reach Frame::set_cursor_position"
        );
    }

    /// Moving the cursor and re-rendering updates the applied terminal
    /// position — confirms the handoff isn't a one-shot artifact of the
    /// first frame.
    #[test]
    fn editor_bar_cursor_position_updates_across_frames() {
        let mut driver = TuiDriver::new(EditorCursorApp::new(3), 40, 10);
        assert_eq!(driver.terminal_cursor_position(), Some((3, 0)));

        driver.app_mut().cursor_col = 7;
        driver.render();

        assert_eq!(
            driver.terminal_cursor_position(),
            Some((7, 0)),
            "a later frame's editor paint must overwrite the previous cursor position"
        );
    }

    /// Calls `Backend::cell_surface()` then `CellSurface::set_cursor`
    /// directly — a seam verb `DrawsPrimitives::draw_primitive`'s default
    /// body never drives itself, so this is the only exerciser of the raw-pointer round trip
    /// `TuiBackend::cell_surface` sets up: the pointer surviving a
    /// `&mut self` reborrow and the per-frame scratch-field rebuild.
    struct CellSurfaceCursorApp {
        pos: std::cell::Cell<(u16, u16)>,
    }

    impl CellSurfaceCursorApp {
        fn new(x: u16, y: u16) -> Self {
            Self {
                pos: std::cell::Cell::new((x, y)),
            }
        }
    }

    impl AppLogic for CellSurfaceCursorApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let (x, y) = self.pos.get();
            if let Some(surface) = backend.cell_surface() {
                surface.set_cursor(x, y, crate::CursorShape::Bar);
            }
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    /// `CellSurface::set_cursor` must reach `Frame::set_cursor_position`
    /// through `TuiBackend::last_cell_surface_cursor`, the same
    /// buffer-only-paint-to-frame-level-side-effect handoff an editor's
    /// caret uses.
    #[test]
    fn cell_surface_set_cursor_reaches_the_terminal_frame() {
        let mut driver = TuiDriver::new(CellSurfaceCursorApp::new(5, 2), 40, 10);
        assert_eq!(driver.terminal_cursor_position(), Some((5, 2)));
    }

    /// Re-rendering with a new position updates the applied terminal
    /// cursor — confirms the handoff survives `TuiBackend::cell_surface`
    /// rebuilding its scratch `TuiCellSurface` on every call, not just the
    /// first.
    #[test]
    fn cell_surface_set_cursor_updates_across_frames() {
        let mut driver = TuiDriver::new(CellSurfaceCursorApp::new(5, 2), 40, 10);
        assert_eq!(driver.terminal_cursor_position(), Some((5, 2)));

        driver.app_mut().pos.set((9, 4));
        driver.render();

        assert_eq!(driver.terminal_cursor_position(), Some((9, 4)));
    }

    // ── Theme owns the frame ────────────────────────────────────────

    /// Paints one `bg: None` text run at row 0 via the raw
    /// `CellSurface` seam and leaves every other cell of the frame
    /// untouched by any rasteriser — the "unpainted gap" and "bg-less
    /// text" shapes `paint_frame`'s pre-render fill and post-render sweep
    /// both exist to cover.
    struct ThemeFillApp;

    impl AppLogic for ThemeFillApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            if let Some(surface) = backend.cell_surface() {
                surface.put_str_clipped(
                    0,
                    0,
                    "hi",
                    40,
                    crate::CellSurfaceStyle {
                        fg: Some(crate::Color::rgb(255, 0, 0)),
                        bg: None,
                        ..Default::default()
                    },
                );
            }
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    /// Every cell — the `bg: None` text run and the untouched gap below
    /// it alike — paints the theme's background, never
    /// `RatatuiColor::Reset` (the terminal's own default background).
    #[test]
    fn unpainted_gap_and_bg_less_text_paint_the_theme_background() {
        let driver = TuiDriver::new(ThemeFillApp, 10, 4);
        let expected_bg = crate::tui::ratatui_color(crate::Theme::default().background);
        for y in 0..4 {
            for (_, style) in driver.styled_row(y) {
                assert_ne!(
                    style.bg,
                    RatatuiColor::Reset,
                    "row {y} has a cell left at the terminal's own default background"
                );
                assert_eq!(
                    style.bg, expected_bg,
                    "row {y} is not the theme's background"
                );
            }
        }
    }

    /// `fg: None` on the same text run resolves to the theme's
    /// foreground too, not `RatatuiColor::Reset` — the `fg` is set in
    /// [`ThemeFillApp`], so only the untouched gap rows exercise this;
    /// assert on one of those directly.
    #[test]
    fn unpainted_gap_paints_the_theme_foreground() {
        let driver = TuiDriver::new(ThemeFillApp, 10, 4);
        let expected_fg = crate::tui::ratatui_color(crate::Theme::default().foreground);
        for (_, style) in driver.styled_row(2) {
            assert_ne!(style.fg, RatatuiColor::Reset);
            assert_eq!(style.fg, expected_fg);
        }
    }

    /// `TuiBackend::set_fill_theme_background(false)` — the opt-out
    /// `RunConfig::fill_theme_background`/`transparent_background` drives
    /// on a live host — leaves every `bg: None` cell and every
    /// untouched gap cell at the terminal's own default background/
    /// foreground instead. `ThemeFillApp`'s text run sets an explicit
    /// `fg`, so only its `bg` (left `None`) is asserted on row 0; the
    /// fully untouched row 2 asserts both.
    #[test]
    fn fill_theme_background_opt_out_keeps_the_terminal_default() {
        let mut driver = TuiDriver::new(ThemeFillApp, 10, 4);
        driver.parts_mut().0.set_fill_theme_background(false);
        driver.render();
        for y in 0..4 {
            for (_, style) in driver.styled_row(y) {
                assert_eq!(style.bg, RatatuiColor::Reset);
            }
        }
        for (_, style) in driver.styled_row(2) {
            assert_eq!(style.fg, RatatuiColor::Reset);
        }
    }
}

// ── Kitty-graphics escape-byte flush ────────────────────────────────────────
//
// Exercises the real `render_frame` + `flush_kitty_graphics_writes` pair
// against a `CrosstermBackend` over a recording `io::Write` sink — the
// production shape (minus the real tty), so the captured bytes are exactly
// what a live terminal would receive, unlike `TuiDriver`'s `TestBackend`
// (which `flush_kitty_graphics_writes` deliberately cannot write into — see
// that function's doc).

#[cfg(all(test, feature = "tui-images"))]
mod kitty_graphics_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use ratatui::backend::CrosstermBackend;
    use ratatui::layout::Rect as RtRect;
    use ratatui::{Terminal, TerminalOptions, Viewport as RtViewport};

    use super::*;
    use crate::backend::ColorDepth;
    use crate::primitives::image::{Image, ImageFit, ImageSource};
    use crate::runner::{AppLogic, Reaction};
    use crate::{Backend, Rect as QRect, UiEvent, WidgetId};

    /// `io::Write` sink that also keeps a byte count a test can inspect —
    /// `CrosstermBackend::writer()` is itself `#[unstable]` upstream, so this
    /// avoids depending on that rather than working around it.
    #[derive(Clone, Default)]
    struct RecordingSink(Rc<RefCell<Vec<u8>>>);

    impl RecordingSink {
        fn len(&self) -> usize {
            self.0.borrow().len()
        }
    }

    impl io::Write for RecordingSink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn tiny_png_bytes() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 128, 0, 255]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .expect("encode tiny test PNG");
        out
    }

    /// Paints a 4×4 `Image` only while `visible` is `true` — lets a test
    /// move the image in and out of the layout across frames without
    /// rebuilding the app.
    struct ImageApp {
        visible: bool,
    }

    impl AppLogic for ImageApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            if !self.visible {
                return;
            }
            let image = Image {
                id: WidgetId::new("photo"),
                source: ImageSource::Bytes(tiny_png_bytes()),
                intrinsic_size: Some((4, 4)),
                fit: ImageFit::Fill,
                fallback_text: "[PHOTO]".into(),
            };
            crate::DrawsPrimitives::draw_primitive(backend, QRect::new(0.0, 0.0, 4.0, 4.0), &image);
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    /// `Terminal::with_options` + `Viewport::Fixed` never queries a real
    /// terminal (see `TuiVtDriver::new`'s identical reasoning), so this is
    /// safe to build under `cargo test` with no controlling tty.
    fn fixed_terminal(sink: RecordingSink) -> Terminal<CrosstermBackend<RecordingSink>> {
        Terminal::with_options(
            CrosstermBackend::new(sink),
            TerminalOptions {
                viewport: RtViewport::Fixed(RtRect::new(0, 0, 20, 5)),
            },
        )
        .expect("CrosstermBackend + Viewport::Fixed never queries a real terminal")
    }

    fn kitty_backend() -> TuiBackend {
        let mut backend = TuiBackend::new();
        backend.set_color_depth(ColorDepth::TrueColor);
        backend.set_kitty_graphics_supported(true);
        backend.set_kitty_graphics_cell_px(Some((8, 16)));
        backend
    }

    /// The full acceptance shape: a new image transmits once, an identical
    /// second frame re-transmits nothing, and the image leaving the layout
    /// queues a delete — all observed as real bytes written to the
    /// terminal's writer, not just `TuiBackend`'s internal bookkeeping.
    ///
    /// Measures bytes written by `flush_kitty_graphics_writes` alone (sink
    /// length just before that call vs. just after), not `render_frame`'s
    /// own ratatui cell-diff bytes landing in the same sink — the two share
    /// a writer in the live runner too (see `TuiRunner::run_one`), so
    /// isolating `flush_kitty_graphics_writes`'s own contribution is what
    /// actually tests this issue's behaviour.
    #[test]
    fn transmits_once_then_deletes_once_the_image_leaves_the_layout() {
        let sink = RecordingSink::default();
        let mut terminal = fixed_terminal(sink.clone());
        let mut backend = kitty_backend();
        let mut app = ImageApp { visible: true };

        render_frame(&mut terminal, &mut backend, &app).expect("paint frame 1");
        let before_flush_1 = sink.len();
        flush_kitty_graphics_writes(&mut backend, terminal.backend_mut()).expect("flush frame 1");
        let kitty_bytes_1 = sink.len() - before_flush_1;
        assert!(
            kitty_bytes_1 > 0,
            "a newly transmitted image must write transmit + placement bytes"
        );

        render_frame(&mut terminal, &mut backend, &app).expect("paint frame 2");
        let before_flush_2 = sink.len();
        flush_kitty_graphics_writes(&mut backend, terminal.backend_mut()).expect("flush frame 2");
        assert_eq!(
            sink.len() - before_flush_2,
            0,
            "an identical second frame must not re-transmit an id already live"
        );

        app.visible = false;
        render_frame(&mut terminal, &mut backend, &app).expect("paint frame 3");
        let before_flush_3 = sink.len();
        flush_kitty_graphics_writes(&mut backend, terminal.backend_mut()).expect("flush frame 3");
        assert!(
            sink.len() - before_flush_3 > 0,
            "the image leaving the layout must queue and flush a delete sequence"
        );
    }

    /// The Sixel transport through the same production pair: the first
    /// frame writes one Sixel DCS at the image's cell, an identical frame
    /// writes no image bytes, and the image leaving the layout has ratatui rewrite its
    /// cells (which erases the pixels) with no new image sent.
    #[test]
    fn sixel_sends_once_and_its_cells_are_rewritten_when_it_leaves() {
        let sink = RecordingSink::default();
        let mut terminal = fixed_terminal(sink.clone());
        let mut backend = TuiBackend::new();
        backend.set_color_depth(ColorDepth::TrueColor);
        backend.set_kitty_graphics_supported(false);
        backend.set_sixel_graphics_supported(true);
        backend.set_kitty_graphics_cell_px(Some((8, 16)));
        assert!(backend.sixel_graphics().is_some());
        let mut app = ImageApp { visible: true };
        let written = |from: usize| sink.0.borrow()[from..].to_vec();

        render_frame(&mut terminal, &mut backend, &app).expect("paint frame 1");
        let before_flush_1 = sink.len();
        flush_kitty_graphics_writes(&mut backend, terminal.backend_mut()).expect("flush frame 1");
        let image_bytes = String::from_utf8(written(before_flush_1)).expect("ASCII");
        assert!(
            image_bytes.starts_with("\x1b7\x1b[1;1H\x1bP0;1;0q"),
            "{image_bytes:?}"
        );
        assert_eq!(image_bytes.matches("\x1bP").count(), 1);

        let before_render_2 = sink.len();
        render_frame(&mut terminal, &mut backend, &app).expect("paint frame 2");
        flush_kitty_graphics_writes(&mut backend, terminal.backend_mut()).expect("flush frame 2");
        let frame_2 = String::from_utf8_lossy(&written(before_render_2)).into_owned();
        assert!(!frame_2.contains("\x1bP"), "{frame_2:?}");

        app.visible = false;
        let before_render_3 = sink.len();
        render_frame(&mut terminal, &mut backend, &app).expect("paint frame 3");
        let cells_3 = sink.len() - before_render_3;
        flush_kitty_graphics_writes(&mut backend, terminal.backend_mut()).expect("flush frame 3");
        assert!(cells_3 > 0, "the vacated cells must be rewritten");
        assert_eq!(sink.len() - before_render_3, cells_3, "no image is sent");
    }
}
