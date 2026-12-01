//! In-process headless test driver for [`AppLogic`] macOS apps.
//!
//! [`MacDriver`] mirrors [`crate::tui::testing::TuiDriver`] /
//! [`crate::gtk::testing::GtkDriver`]'s surface — `new`, `render`,
//! `dispatch`/`press`/`type_char`/`click` — so the same scripted
//! [`UiEvent`]s that drive those two also drive the macOS backend.
//!
//! ## Display-free (verified in-repo)
//!
//! Renders into a headless [`super::headless::BitmapSurface`]
//! (`CGBitmapContext`) via [`super::backend::MacBackend::enter_frame_scope`]
//! — no `NSApplication`, no `NSWindow`, no display server. This is the
//! same display-free path `macos/headless.rs`'s own
//! `integrates_with_mac_backend_frame_scope` test uses.
//!
//! ## No drift from production
//!
//! [`Self::render`] and [`Self::dispatch`] call the same
//! [`super::run::render_frame`] / [`super::run::dispatch_event`] the live
//! `quadraui::macos::run` runner uses, so the test path paints and
//! pre-processes events (caret-blink bump, double-click folding, global
//! accelerator dispatch, Cmd-V paste) identically to production.
//!
//! ## Limitations
//!
//! It renders into an in-memory `CGBitmapContext`, so it does **not**
//! exercise real `NSEvent` delivery — raw `NSEvent`/keycode translation
//! (`macos::events`), IME, or actual `NSResponder` wiring are out of
//! scope and need a live-window smoke test instead. `MacBackend` adopted
//! text selection, so [`Self::drag`]-based selection scenarios run here
//! same as on GTK/Win — scrollbar drag is still unsupported, so
//! [`Self::drag`]-based scenarios that depend on that are still
//! `Anchor`/`ConformanceDriver::backend_caps`-gated the same way they are
//! on every other backend without it.
//!
//! ```no_run
//! # use quadraui::macos::testing::MacDriver;
//! # use quadraui::{AppLogic, Backend, Reaction, UiEvent};
//! # fn demo<A: AppLogic + Default>() {
//! let mut driver = MacDriver::new(A::default(), 100, 30);
//! driver.type_char('x');
//! let _ = driver.pixel(0, 0);
//! # }
//! ```

use crate::backend::Backend;
use crate::runner::{AppLogic, Reaction};
use crate::shell::{ShellApp, ShellConfig};
use crate::testing::driver_core::DriverCore;
use crate::testing::{
    Anchor, ConformanceDriver, DriverInput, FrameInventory, LogicalViewport, PixelClickConformance,
};
use crate::{ButtonMask, Key, Modifiers, MouseButton, NamedKey, Point, UiEvent};

use super::backend::MacBackend;
use super::headless::BitmapSurface;
use super::run::{dispatch_event, render_frame};
use super::text::make_font;

/// Build a [`MacDriver`] that wraps `app` in the full
/// [`crate::shell_adapter::ShellAdapter`] stack, mirroring exactly what
/// [`crate::macos::shell_runner::run_with_shell`] does at runtime — but
/// returning a testable driver instead of entering the live `NSApplication`
/// run loop. The macOS twin of [`crate::tui::testing::driver_with_shell`] /
/// [`crate::gtk::testing::driver_with_shell`]; all three share the same
/// [`ShellApp`] + [`ShellConfig`] input, differing only in the native units
/// their respective drivers take (TUI cells vs GTK/macOS points/pixels).
///
/// Use this constructor in tests that need to verify the full
/// `ShellApp → ShellAdapter → dispatch_event` integration path on the macOS
/// backend — e.g. confirming that shell chrome (activity bar, sidebar
/// panel) renders and that panel switches reach the real [`ShellView`]
/// instance [`crate::shell_adapter::ShellAdapter`] paints, not a shadow
/// copy.
///
/// [`ShellView`]: crate::compose::app_shell::ShellView
///
/// # Example
///
/// ```no_run
/// # use quadraui::macos::testing::driver_with_shell;
/// # use quadraui::{ShellApp, ShellConfig, Backend, ShellContext, Reaction, UiEvent};
/// # struct MyApp;
/// # impl ShellApp for MyApp {
/// #     fn render_content(&self, _: &mut dyn Backend, _: &quadraui::compose::app_shell::ShellLayout) {}
/// #     fn handle(&mut self, _: UiEvent, _: &mut dyn Backend, _: &ShellContext) -> Reaction { Reaction::Continue }
/// # }
/// let config = ShellConfig::new("Demo", vec![]);
/// let mut driver = driver_with_shell(MyApp, config, 800, 480);
/// let _ = driver.pixel(0, 0);
/// ```
pub fn driver_with_shell<A: ShellApp + 'static>(
    app: A,
    config: ShellConfig,
    width: u32,
    height: u32,
) -> MacDriver<impl AppLogic> {
    let adapter = crate::shell_adapter::build_shell_adapter(app, config);
    MacDriver::new(adapter, width, height)
}

/// Drives an [`AppLogic`] impl headlessly against the macOS backend for
/// tests. Construct with [`Self::new`] (runs `setup` + paints the first
/// frame), poke it with [`Self::press`] / [`Self::type_char`] /
/// [`Self::click`] / [`Self::drag`], and read painted pixels back with
/// [`Self::pixel`] or locate painted text with [`Self::find`].
pub struct MacDriver<A: AppLogic> {
    core: DriverCore<MacBackend, A>,
    surface: BitmapSurface,
    width: u32,
    height: u32,
    /// Backs [`Self::note_mouse_moved`]/[`Self::flush_pending_mouse_move`]
    /// — the same [`super::events::MouseMoveCoalescer`] the live
    /// `QuadraView` responder uses, so a test exercises the exact
    /// "note many, dispatch once" contract production hover coalescing
    /// relies on.
    mouse_move_coalescer: super::events::MouseMoveCoalescer,
}

impl<A: AppLogic> MacDriver<A> {
    /// Build a driver for `app` on a `width`×`height` pixel surface, run
    /// the app's `setup` hook, and paint the first frame.
    ///
    /// Installs Menlo 14pt as the default font before `setup` runs — the
    /// same default [`super::run::run`] installs before opening a real
    /// window — so backend-trait calls inside `setup` or the first
    /// render find a font to measure against without every test needing
    /// to call `MacBackend::set_current_font` itself. `None` from
    /// [`make_font`] (a font family missing from the host) is a no-op
    /// here too, matching production.
    pub fn new(app: A, width: u32, height: u32) -> Self {
        let surface = BitmapSurface::new(width, height);
        let mut backend = MacBackend::new();
        // Record every painted text run into `MacBackend::text_runs` so
        // `find`/`find_bounds`/`screen_contains` can locate text from
        // *any* primitive — off in production, a live app never reads
        // it (mirrors `GtkBackend::set_painted_text_recording`).
        backend.set_painted_text_recording(true);
        // Entrance-slide and hover-fade animations complete instantly in
        // the test driver so `click_text` targets are at their resting
        // position on the first frame, matching the layout hit-test uses.
        backend.set_skip_animations(true);
        if let Some(font) = make_font("Menlo", 14.0) {
            backend.set_current_font(font);
        }
        // The driver observes and clicks only what paints into its own
        // surface. `MenuStyle::Auto` resolves to AppKit's native menu bar
        // on macOS, which lives outside the window and paints nothing
        // here, so the driver selects the painted in-window strip — the
        // presentation every other backend's driver exercises. Set before
        // `setup`, so an app that picks its own `MenuStyle` there still
        // wins.
        crate::Backend::set_menu_style(&mut backend, crate::backend::MenuStyle::Custom);
        // Seed the viewport from the driver's surface size BEFORE
        // setup, exactly as the live `macos::run` does before its first
        // `drawRect:` — without this, `app.setup()` would read
        // `MacBackend::new()`'s zeroed default viewport instead of the
        // requested `width`×`height`.
        backend.begin_frame(crate::Viewport::new(width as f32, height as f32, 1.0));
        let mut app = app;
        app.setup(&mut backend);
        let mut driver = Self {
            core: DriverCore::new(app, backend),
            surface,
            width,
            height,
            mouse_move_coalescer: super::events::MouseMoveCoalescer::default(),
        };
        driver.render();
        driver
    }

    /// Repaint one frame through the shared production render path.
    pub fn render(&mut self) {
        let viewport = crate::Viewport::new(self.width as f32, self.height as f32, 1.0);
        let context_ptr = self.surface.context_ptr();
        let (backend, app) = self.core.parts_mut();
        render_frame(backend, app, viewport, context_ptr);
    }

    /// Fire `AppLogic::tick` directly, the same call
    /// [`super::run::QuadraView::dispatch_tick`] makes from either the
    /// wake-scheduled `Backend::request_frame_in` timer or
    /// the repeating `idlePollTick:` idle-poll fallback the live runner
    /// now installs — see that timer's doc for why macOS needed one.
    /// Neither of those native `NSTimer`s exists in this headless driver
    /// (there's no live `NSApplication` run loop for one to fire against
    /// — see the module doc's "Limitations" section), so this is the
    /// seam a test uses to assert on `tick`'s *effect* directly: queue
    /// deferred work from [`Self::dispatch`], call this with **no**
    /// further input, and check the queued work drained. Repaints on
    /// `Reaction::Redraw` and latches `exited` on `Reaction::Exit`,
    /// mirroring [`Self::dispatch`].
    pub fn tick(&mut self) -> Reaction {
        if self.core.exited() {
            return Reaction::Exit;
        }
        let reaction = {
            let (backend, app) = self.core.parts_mut();
            app.tick(backend)
        };
        let viewport = crate::Viewport::new(self.width as f32, self.height as f32, 1.0);
        let context_ptr = self.surface.context_ptr();
        self.core.apply_outcome(reaction, |backend, app| {
            render_frame(backend, app, viewport, context_ptr);
        })
    }

    /// Feed one synthetic event through the shared production
    /// [`dispatch_event`] path. Repaints on redraw and latches `exited`.
    pub fn dispatch(&mut self, event: UiEvent) -> Reaction {
        if self.core.exited() {
            return Reaction::Exit;
        }
        let outcome = {
            let caret_visible = self.core.backend().caret_visible_handle();
            let caret_pause = self.core.backend().caret_blink_pause_handle();
            let (backend, app) = self.core.parts_mut();
            dispatch_event(event, backend, app, &caret_visible, &caret_pause)
        };
        let viewport = crate::Viewport::new(self.width as f32, self.height as f32, 1.0);
        let context_ptr = self.surface.context_ptr();
        self.core.apply_outcome(outcome, |backend, app| {
            render_frame(backend, app, viewport, context_ptr);
        })
    }

    /// Press a key (no modifiers).
    pub fn press(&mut self, key: Key) -> Reaction {
        DriverInput::press(self, key)
    }

    /// Type a single character key (no modifiers).
    pub fn type_char(&mut self, c: char) -> Reaction {
        DriverInput::type_char(self, c)
    }

    /// Press a named (non-printable) key, e.g. [`NamedKey::Enter`].
    pub fn press_named(&mut self, key: NamedKey) -> Reaction {
        DriverInput::press_named(self, key)
    }

    /// Press a character key with Ctrl held. Cmd, not Ctrl, is the Mac
    /// accelerator convention — see [`dispatch_event`]'s Cmd-V handling
    /// and [`MacBackend::register_accelerator`]'s `macos_universal_binding_modifiers`
    /// Ctrl→Cmd rewrite for *registered* accelerators, but text selection
    /// uses the shared cross-platform pipeline, so a literal Ctrl-C/Ctrl-A
    /// drives copy/select-all the same way it does on `GtkDriver`/`TuiDriver`/
    /// `WinDriver`. This is a plain `KeyPressed` with `ctrl: true`, same shape
    /// as every other driver's `ctrl_char` — `dispatch_event` resolves it.
    pub fn ctrl_char(&mut self, c: char) -> Reaction {
        DriverInput::ctrl_char(self, c)
    }

    /// Left-click at surface coordinates `(x, y)` (points).
    pub fn click(&mut self, x: f32, y: f32) -> Reaction {
        DriverInput::click(self, x, y)
    }

    /// Press the left mouse button down at `(x, y)`.
    pub fn mouse_down(&mut self, x: f32, y: f32) -> Reaction {
        self.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
            modifiers: Modifiers::default(),
        })
    }

    /// Move the cursor to `(x, y)` with the left button held.
    pub fn mouse_move(&mut self, x: f32, y: f32) -> Reaction {
        self.dispatch(UiEvent::MouseMoved {
            position: Point::new(x, y),
            buttons: ButtonMask {
                left: true,
                ..ButtonMask::default()
            },
        })
    }

    /// Note a hover-only pointer move without dispatching it — the
    /// headless counterpart of the live `QuadraView`'s
    /// `mouseMoved:`/`mouseDragged:` responders noting into their own
    /// coalescer instead of calling `dispatch` directly (see
    /// [`super::run::QuadraView::note_mouse_move`]'s doc). Unlike
    /// [`Self::mouse_move`], this performs no dispatch and no repaint by
    /// itself — call [`Self::flush_pending_mouse_move`] to actually apply
    /// it. A test that notes many positions and flushes once exercises
    /// the exact "one dispatch per batch" contract production coalescing
    /// relies on.
    pub fn note_mouse_moved(&mut self, x: f32, y: f32) {
        self.mouse_move_coalescer
            .note(x as f64, y as f64, ButtonMask::default());
    }

    /// Dispatch the latest [`Self::note_mouse_moved`]-noted position, if
    /// any, exactly once — the headless counterpart of
    /// [`super::run::QuadraView::flush_pending_mouse_move`]. A no-op
    /// (`Reaction::Continue`, no repaint) when nothing is pending.
    pub fn flush_pending_mouse_move(&mut self) -> Reaction {
        let Some(ev) = self.mouse_move_coalescer.take_pending() else {
            return Reaction::Continue;
        };
        self.dispatch(ev)
    }

    /// Release the left mouse button at `(x, y)`.
    pub fn mouse_up(&mut self, x: f32, y: f32) -> Reaction {
        self.dispatch(UiEvent::MouseUp {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
        })
    }

    /// Left-button drag from `(x0, y0)` to `(x1, y1)`: down → move → up.
    pub fn drag(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) -> Reaction {
        DriverInput::drag(self, x0, y0, x1, y1)
    }

    /// Whether the app has returned [`Reaction::Exit`].
    pub fn exited(&self) -> bool {
        self.core.exited()
    }

    /// Access the app state for test assertions.
    pub fn app(&self) -> &A {
        self.core.app()
    }

    /// Mutable access to the app state for tests that need to poke state
    /// directly rather than through a scripted [`UiEvent`].
    pub fn app_mut(&mut self) -> &mut A {
        self.core.app_mut()
    }

    /// Access the backend for test assertions.
    pub fn backend(&self) -> &MacBackend {
        self.core.backend()
    }

    /// Disjoint mutable access to both the backend and the `AppLogic` this
    /// driver wraps — for a test that needs to call a `&mut dyn Backend`
    /// method (e.g. [`crate::frame::set_frame_capture`]) and poke
    /// app-owned state in the same scope. Mirrors
    /// [`crate::tui::testing::TuiDriver::parts_mut`]/
    /// [`crate::gtk::testing::GtkDriver::parts_mut`]'s identical shape.
    pub fn parts_mut(&mut self) -> (&mut MacBackend, &mut A) {
        self.core.parts_mut()
    }

    /// Service a [`crate::control::ControlPort`] against this driver — the
    /// headless equivalent of what `macos::run::MacRunner::run_one` does
    /// once per [`crate::macos::run::MacRunner::step`]/
    /// [`crate::macos::run::MacRunner::pump`] call for a channel attached
    /// via [`crate::macos::run::MacRunner::attach_control`]. Every
    /// control-synthesized [`UiEvent`] goes through
    /// [`super::run::control_dispatch`] — the same [`Self::dispatch`]
    /// funnel — so a `ControlHandle::key`/`type_text`/`act` call behaves
    /// identically in a test driven through this method and a live
    /// `MacRunner`. Repaints on [`Reaction::Redraw`], same as
    /// [`Self::dispatch`]; the caller observes a [`Reaction::Exit`] (only
    /// reachable via `ControlRequest::Act`'s routed events, like any other
    /// dispatched event) through the returned [`Reaction`] rather than
    /// this method latching `exited` itself.
    #[cfg(feature = "control")]
    #[cfg_attr(docsrs, doc(cfg(feature = "control")))]
    pub fn service_control(&mut self, port: &crate::control::ControlPort) -> Reaction {
        let (backend, app) = self.core.parts_mut();
        let reaction = port.service(app, backend, super::run::control_dispatch);
        if reaction == Reaction::Redraw {
            self.render();
        }
        reaction
    }

    /// Access the underlying offscreen surface, e.g. for
    /// [`BitmapSurface::write_ppm_and_open`]-based visual debugging.
    pub fn surface(&self) -> &BitmapSurface {
        &self.surface
    }

    /// Read an RGBA pixel from the rendered surface at `(x, y)` — see
    /// [`BitmapSurface::pixel`] for the byte-order contract.
    pub fn pixel(&self, x: u32, y: u32) -> (u8, u8, u8, u8) {
        self.surface.pixel(x, y)
    }

    /// All text painted during the last [`Self::render`], as recorded at
    /// the [`super::text::draw_text`] choke point — shared
    /// body: [`DriverCore::painted_texts`].
    pub fn painted_texts(&self) -> Vec<&str> {
        self.core.painted_texts()
    }

    /// True if any painted text contains `needle` — the macOS analogue of
    /// [`crate::tui::testing::TuiDriver::screen_contains`] /
    /// [`crate::gtk::testing::GtkDriver::screen_contains`] — shared body:
    /// [`DriverCore::screen_contains`].
    pub fn screen_contains(&self, needle: &str) -> bool {
        self.core.screen_contains(needle)
    }

    /// Bounds (points) of the first painted text run containing `needle`
    /// — shared body: [`DriverCore::find_bounds`].
    pub fn find_bounds(&self, needle: &str) -> Option<crate::Rect> {
        self.core.find_bounds(needle)
    }

    /// Center coordinates (points) of the first painted text run
    /// containing `needle` — pass straight to [`Self::click`]. `None` if
    /// nothing painted this frame matched. Shared body:
    /// [`DriverCore::find`].
    pub fn find(&self, needle: &str) -> Option<(f32, f32)> {
        self.core.find(needle)
    }
}

/// The four raw primitives [`DriverInput`]'s default `press`/`type_char`/
/// `press_named`/`ctrl_char`/`click`/`drag` methods build on — see that
/// trait's doc for why `dispatch`/`mouse_down`/`mouse_move`/`mouse_up`
/// stay required (genuinely per-backend) rather than shared.
impl<A: AppLogic> DriverInput for MacDriver<A> {
    fn dispatch(&mut self, event: UiEvent) -> Reaction {
        self.dispatch(event)
    }

    fn mouse_down(&mut self, x: f32, y: f32) -> Reaction {
        self.mouse_down(x, y)
    }

    fn mouse_move(&mut self, x: f32, y: f32) -> Reaction {
        self.mouse_move(x, y)
    }

    fn mouse_up(&mut self, x: f32, y: f32) -> Reaction {
        self.mouse_up(x, y)
    }
}

/// Backs [`ConformanceDriver::click_text_at`]/`drag_text`/`scroll_at`'s
/// shared pixel-unit bodies.
impl<A: AppLogic> PixelClickConformance for MacDriver<A> {
    const NAME: &'static str = "MacDriver";

    fn find_bounds(&self, needle: &str) -> Option<crate::Rect> {
        self.find_bounds(needle)
    }

    fn find(&self, needle: &str) -> Option<(f32, f32)> {
        self.find(needle)
    }

    fn conformance_line_height(&self) -> f32 {
        crate::Backend::line_height(self.core.backend())
    }
}

impl<A: AppLogic> ConformanceDriver for MacDriver<A> {
    type App = A;

    fn new_fixture(app: Self::App, viewport: LogicalViewport) -> Self {
        // macOS's native unit is the point (≈pixel at 1.0 backing
        // scale). Scale the logical cols/rows by the same nominal
        // char_width/line_height `MacBackend::new()` starts with — the
        // driver's first frame (and therefore the app's real font
        // metrics) doesn't exist yet to measure from, so this is the
        // same nominal default the backend itself starts with. Mirrors
        // `GtkDriver::new_fixture`.
        const NOMINAL_CHAR_WIDTH: u32 = 8;
        const NOMINAL_LINE_HEIGHT: u32 = 16;
        MacDriver::new(
            app,
            viewport.cols * NOMINAL_CHAR_WIDTH,
            viewport.rows * NOMINAL_LINE_HEIGHT,
        )
    }

    fn backend_caps(&self) -> crate::BackendCaps {
        // Straight off the real `MacBackend` this driver wraps — never a
        // re-statement.
        crate::Backend::backend_caps(self.core.backend())
    }

    fn press_named(&mut self, key: NamedKey) {
        MacDriver::press_named(self, key);
    }

    fn type_char(&mut self, c: char) {
        MacDriver::type_char(self, c);
    }

    fn ctrl_char(&mut self, c: char) {
        MacDriver::ctrl_char(self, c);
    }

    fn click_text_at(&mut self, needle: &str, at: Anchor) {
        PixelClickConformance::click_text_at(self, needle, at)
    }

    fn drag_text(&mut self, from: &str, to: &str) {
        PixelClickConformance::drag_text(self, from, to)
    }

    fn scroll_at(&mut self, needle: &str, lines: i32) {
        PixelClickConformance::scroll_at(self, needle, lines)
    }

    fn inventory(&self) -> FrameInventory {
        FrameInventory {
            text_runs: self.core.backend().text_runs().to_vec(),
            zones: self.core.backend().zones().to_vec(),
        }
    }

    fn screen_has(&self, needle: &str) -> bool {
        self.screen_contains(needle)
    }

    fn exited(&self) -> bool {
        MacDriver::exited(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::status_bar::{StatusBar, StatusBarSegment};
    use crate::types::{Color, WidgetId};
    use crate::Rect;

    const W: u32 = 120;
    const H: u32 = 24;
    // Distinct from the default theme background so a match can only
    // come from the segment actually being painted.
    const KNOWN_BG: Color = Color::rgb(0, 255, 0);

    /// Minimal app that draws one `StatusBar` segment filling the whole
    /// surface with [`KNOWN_BG`].
    struct StatusBarApp;

    impl AppLogic for StatusBarApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            crate::DrawsPrimitives::draw_dyn(
                backend,
                Rect::new(0.0, 0.0, W as f32, H as f32),
                &StatusBar {
                    id: WidgetId::new("status"),
                    left_segments: vec![StatusBarSegment {
                        text: "known-pixel".to_string(),
                        fg: Color::rgb(255, 255, 255),
                        bg: KNOWN_BG,
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: vec![],
                },
                &(),
            );
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    /// Acceptance test: build an `AppLogic`, render a frame offscreen (no
    /// window, no `NSApplication`), and read back the segment's fill
    /// colour sampled across its whole bounds — the dominant colour, not
    /// a single hardcoded coordinate, since a lone pixel could land on an
    /// anti-aliased glyph stroke instead of the background fill. Mirrors
    /// `GtkDriver`'s `find_locates_status_bar_segment_by_text`.
    #[test]
    fn find_locates_status_bar_segment_by_text_and_reads_back_known_pixel() {
        let driver = MacDriver::new(StatusBarApp, W, H);

        let bounds = driver
            .find_bounds("known-pixel")
            .expect("find_bounds should locate the painted segment");
        // `find_bounds` here is backed purely by the glyph draw position
        // `macos::text::record_if_active` records — not a re-recorded
        // "logical" fill rect. The shared `native_surface_paint::paint`
        // insets that draw position by `PIXEL_EDGE_INSET` (outer bar edge)
        // *and* `PIXEL_SEGMENT_PADDING` (per-segment text inset), so the
        // lone left segment's label starts at their sum on the x axis.
        assert_eq!(
            bounds.x,
            crate::primitives::status_bar::PIXEL_EDGE_INSET
                + crate::primitives::status_bar::PIXEL_SEGMENT_PADDING,
            "the only segment's label should start `PIXEL_EDGE_INSET + \
             PIXEL_SEGMENT_PADDING` in from the bar's left edge, not flush at its \
             origin"
        );
        // On the y axis the text is vertically centred within the bar
        // (here the whole `H`-tall surface, since this app passes its full
        // rect as the bar's bounds) rather than anchored to its top edge —
        // `H` is taller than the chrome font's own line height, so a
        // flush-top label would sit at `y == 0.0`.
        assert!(
            bounds.y > 0.0,
            "the segment label should be vertically centred within the \
             {H}px-tall bar, not flush at y=0"
        );

        let (x, y) = driver
            .find("known-pixel")
            .expect("find should locate the painted segment label");
        assert!(x >= bounds.x && x <= bounds.x + bounds.width);
        assert!(y >= bounds.y && y <= bounds.y + bounds.height);

        let (r, g, b, _a) = dominant_pixel(&driver, bounds);
        assert_eq!(
            (r, g, b),
            (KNOWN_BG.r, KNOWN_BG.g, KNOWN_BG.b),
            "dominant colour within find_bounds() should be the segment's bg, got ({r}, {g}, {b})"
        );

        assert!(driver.screen_contains("known-pixel"));
        assert!(!driver.screen_contains("no such label"));
    }

    /// Panics on its first `render` call, then paints a `StatusBar`
    /// segment on every call after that — lets one test drive both "the
    /// panicking frame" and "the recovered frame" through the same
    /// `AppLogic` impl. Used by
    /// `render_frame_survives_a_panicking_app_render_and_the_next_frame_still_paints`
    /// below.
    struct PanicsOnceThenPaints {
        panicked_yet: std::cell::Cell<bool>,
    }

    impl AppLogic for PanicsOnceThenPaints {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            if !self.panicked_yet.replace(true) {
                panic!("PanicsOnceThenPaints: deliberate panic for #922 coverage");
            }
            crate::DrawsPrimitives::draw_dyn(
                backend,
                Rect::new(0.0, 0.0, W as f32, H as f32),
                &StatusBar {
                    id: WidgetId::new("status"),
                    left_segments: vec![StatusBarSegment {
                        text: "known-pixel".to_string(),
                        fg: Color::rgb(255, 255, 255),
                        bg: KNOWN_BG,
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: vec![],
                },
                &(),
            );
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    /// `render_frame`'s `catch_unwind` around `app.render` must (a) survive
    /// a panicking render — if it didn't, `MacDriver::new` (which paints the
    /// first frame as part of construction) would itself panic — and
    /// (b) leave `MacBackend::enter_frame_scope`'s bracket balanced, so the
    /// *next* frame still paints.
    ///
    /// This drives the real `super::run::render_frame` the live `drawRect:`
    /// calls, but not `drawRect:`/objc2's dispatch trampoline itself: that
    /// only exists on a live `NSView`, which `MacDriver` deliberately never
    /// constructs. This is the closest reachable seam.
    #[test]
    fn render_frame_survives_a_panicking_app_render_and_the_next_frame_still_paints() {
        // Frame 1 happens inside `MacDriver::new` (it paints the first
        // frame as part of construction) and panics.
        let mut driver = MacDriver::new(
            PanicsOnceThenPaints {
                panicked_yet: std::cell::Cell::new(false),
            },
            W,
            H,
        );

        // Frame 2 — the acceptance criterion: painting must still work
        // after the caught panic in frame 1.
        driver.render();
        let bounds = driver
            .find_bounds("known-pixel")
            .expect("frame 2 (after a caught panic in frame 1) must still paint");
        let (r, g, b, _a) = dominant_pixel(&driver, bounds);
        assert_eq!(
            (r, g, b),
            (KNOWN_BG.r, KNOWN_BG.g, KNOWN_BG.b),
            "frame 2's dominant colour within find_bounds() must be the segment's bg — the \
             BeginDraw/EndDraw-equivalent frame-scope bracket must have stayed balanced \
             despite frame 1's panic, got ({r}, {g}, {b})"
        );
    }

    /// Most common `(r, g, b, a)` pixel within `bounds` — the background
    /// colour, since it covers far more area than a label's thin
    /// anti-aliased glyph strokes.
    fn dominant_pixel<A: AppLogic>(driver: &MacDriver<A>, bounds: Rect) -> (u8, u8, u8, u8) {
        use std::collections::HashMap;

        let mut counts: HashMap<(u8, u8, u8, u8), u32> = HashMap::new();
        for py in bounds.y as u32..(bounds.y + bounds.height) as u32 {
            for px in bounds.x as u32..(bounds.x + bounds.width) as u32 {
                *counts.entry(driver.pixel(px, py)).or_insert(0) += 1;
            }
        }
        counts
            .into_iter()
            .max_by_key(|(_, count)| *count)
            .map(|(color, _)| color)
            .expect("bounds should contain at least one pixel")
    }

    /// Paints a full-width `StatusBar` segment in [`KNOWN_BG`] on the first
    /// frame, then a half-width one on every frame after a `handle` call —
    /// the ghosting-regression fixture: the right half the second frame
    /// stops painting is exactly the region a per-frame background clear
    /// must scrub.
    struct ShrinkingApp {
        wide: bool,
    }

    impl AppLogic for ShrinkingApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let width = if self.wide { W as f32 } else { (W / 2) as f32 };
            crate::DrawsPrimitives::draw_dyn(
                backend,
                Rect::new(0.0, 0.0, width, H as f32),
                &StatusBar {
                    id: WidgetId::new("status"),
                    left_segments: vec![StatusBarSegment {
                        text: "wide-pixel".to_string(),
                        fg: Color::rgb(255, 255, 255),
                        bg: KNOWN_BG,
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: vec![],
                },
                &(),
            );
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.wide = false;
            Reaction::Redraw
        }
    }

    /// `render_frame` must clear the surface to the theme background at
    /// the start of every frame, not just the first — otherwise a region
    /// one frame stops painting keeps showing whatever the *previous*
    /// frame left there. Regression coverage for the gallery capture
    /// ghosting (stale chrome from a previously-rendered demo bleeding
    /// through into the next).
    #[test]
    fn render_frame_clears_the_previous_frames_paint_before_the_next_render() {
        let mut driver = MacDriver::new(ShrinkingApp { wide: true }, W, H);

        // Frame 1 paints KNOWN_BG across the full width, including the
        // right-half probe point the second frame leaves unpainted.
        let probe_x = W - 5;
        let probe_y = H / 2;
        let (r0, g0, b0, _) = driver.pixel(probe_x, probe_y);
        assert_eq!(
            (r0, g0, b0),
            (KNOWN_BG.r, KNOWN_BG.g, KNOWN_BG.b),
            "frame 1 should paint KNOWN_BG across the full surface width"
        );

        // Frame 2 paints only the left half — the probe point above is no
        // longer touched by `app.render` this frame.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Char('x'),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let (r1, g1, b1, _) = driver.pixel(probe_x, probe_y);
        let bg = crate::Theme::default().background;
        assert_eq!(
            (r1, g1, b1),
            (bg.r, bg.g, bg.b),
            "frame 2 must clear frame 1's KNOWN_BG from the region it no longer paints \
             (ghosting from the previous frame must not survive), got ({r1}, {g1}, {b1})"
        );
    }

    /// Fixture analogous to `GtkDriver`'s `ToggleStatusBarApp`: one
    /// clickable `StatusBar` segment that flips its background colour on
    /// click. No live app, no example wiring — just an `AppLogic` a test
    /// can hand straight to [`MacDriver::new`].
    struct ToggleStatusBarApp {
        on: bool,
    }

    impl ToggleStatusBarApp {
        const OFF_BG: Color = Color::rgb(40, 40, 40);
        const ON_BG: Color = Color::rgb(0, 200, 0);

        fn bar(&self) -> StatusBar {
            StatusBar {
                id: WidgetId::new("status"),
                left_segments: vec![StatusBarSegment {
                    text: "Toggle".to_string(),
                    fg: Color::rgb(255, 255, 255),
                    bg: if self.on { Self::ON_BG } else { Self::OFF_BG },
                    bold: false,
                    action_id: Some(WidgetId::new("toggle")),
                }],
                right_segments: vec![],
            }
        }
    }

    impl AppLogic for ToggleStatusBarApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            crate::DrawsPrimitives::draw_dyn(
                backend,
                Rect::new(0.0, 0.0, W as f32, H as f32),
                &self.bar(),
                &(),
            );
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            if let UiEvent::MouseDown { .. } = event {
                self.on = !self.on;
                return Reaction::Redraw;
            }
            Reaction::Continue
        }
    }

    /// Click round-trips paint → hit_test-by-text → `handle` → re-render,
    /// with no hardcoded coordinates — `find` locates the painted
    /// "Toggle" label and `click` lands on its center.
    #[test]
    fn click_toggles_segment_colour() {
        let mut driver = MacDriver::new(ToggleStatusBarApp { on: false }, W, H);
        let bounds = driver
            .find_bounds("Toggle")
            .expect("Toggle segment should be painted");
        let (r0, g0, b0, _) = dominant_pixel(&driver, bounds);
        assert_eq!(
            (r0, g0, b0),
            (
                ToggleStatusBarApp::OFF_BG.r,
                ToggleStatusBarApp::OFF_BG.g,
                ToggleStatusBarApp::OFF_BG.b
            )
        );

        let (x, y) = driver.find("Toggle").expect("Toggle label painted");
        let reaction = driver.click(x, y);
        assert_eq!(reaction, Reaction::Redraw, "click should trigger a redraw");
        // The pointer is still pressed on the segment; clear the ambient
        // press and repaint so the probe reads the resting ON colour.
        crate::interaction::reset_ambient_interaction();
        driver.render();

        let bounds = driver
            .find_bounds("Toggle")
            .expect("Toggle segment still painted after click");
        let (r1, g1, b1, _) = dominant_pixel(&driver, bounds);
        assert_eq!(
            (r1, g1, b1),
            (
                ToggleStatusBarApp::ON_BG.r,
                ToggleStatusBarApp::ON_BG.g,
                ToggleStatusBarApp::ON_BG.b
            ),
            "after the click the segment should read back the ON colour"
        );
    }

    /// `q` typed through [`MacDriver::type_char`] round-trips through the
    /// same [`super::run::dispatch_event`] preprocessing production uses.
    #[test]
    fn type_char_reaches_app_handle() {
        struct QuitsOnQ {
            quit: bool,
        }
        impl AppLogic for QuitsOnQ {
            type AreaId = ();
            fn render(&self, _backend: &mut dyn Backend, _area: ()) {}
            fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
                if let UiEvent::KeyPressed {
                    key: Key::Char('q'),
                    ..
                } = event
                {
                    self.quit = true;
                    return Reaction::Exit;
                }
                Reaction::Continue
            }
        }

        let mut driver = MacDriver::new(QuitsOnQ { quit: false }, W, H);
        assert!(!driver.exited());
        driver.type_char('q');
        assert!(driver.app().quit, "app.handle should have run");
        assert!(driver.exited(), "'q' should make the app exit");
    }

    // ── ActivityBar keyboard-focus redirect ───────────────────────────

    /// App that paints one [`crate::primitives::activity_bar::ActivityBar`]
    /// whose `is_keyboard_focused` flag is fixed at construction, and
    /// records every event `dispatch_event` hands it.
    struct ActivityBarApp {
        focused: bool,
        seen: Vec<UiEvent>,
    }

    impl AppLogic for ActivityBarApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            use crate::primitives::activity_bar::{ActivityBar, ActivityItem};
            crate::DrawsPrimitives::draw_dyn(
                backend,
                Rect::new(0.0, 0.0, W as f32, H as f32),
                &ActivityBar {
                    id: WidgetId::new("bar"),
                    top_items: vec![ActivityItem {
                        id: WidgetId::new("panel:explorer"),
                        icon: "E".into(),
                        tooltip: "Explorer".into(),
                        is_active: true,
                        is_keyboard_selected: self.focused,
                    }],
                    bottom_items: Vec::new(),
                    active_accent: None,
                    selection_bg: None,
                    is_keyboard_focused: self.focused,
                    style: Default::default(),
                },
                &(),
            );
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.seen.push(event);
            Reaction::Continue
        }
    }

    /// When a painted `ActivityBar` declares `is_keyboard_focused`,
    /// `dispatch_event` must hand the app
    /// `UiEvent::ActivityBar(bar_id, ActivityBarEvent::KeyPressed { … })`
    /// — the synthesized form `ShellAdapter`'s built-in activity-bar
    /// navigation matches on — rather than the raw `KeyPressed`.
    /// TUI (`TuiBackend::apply_dispatch`) and GTK (`gtk::run::dispatch_event`)
    /// already did this; macOS must as well.
    #[test]
    fn keypress_redirects_to_focused_activity_bar() {
        let mut driver = MacDriver::new(
            ActivityBarApp {
                focused: true,
                seen: Vec::new(),
            },
            W,
            H,
        );

        driver.type_char('j');
        driver.press_named(crate::NamedKey::Enter);

        let keys: Vec<String> = driver
            .app()
            .seen
            .iter()
            .filter_map(|ev| match ev {
                UiEvent::ActivityBar(id, crate::ActivityBarEvent::KeyPressed { key, .. }) => {
                    Some(format!("{}:{key}", id.as_str()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            keys,
            vec!["bar:j".to_string(), "bar:Enter".to_string()],
            "focused bar must receive normalised ActivityBar key events, got {:?}",
            driver.app().seen
        );
        assert!(
            !driver
                .app()
                .seen
                .iter()
                .any(|ev| matches!(ev, UiEvent::KeyPressed { .. })),
            "no raw KeyPressed should leak through while the bar is focused"
        );
    }

    /// The complement: with no keyboard-focused bar painted, keys reach the
    /// app unchanged — the redirect must not swallow ordinary typing.
    #[test]
    fn keypress_untouched_when_no_activity_bar_is_focused() {
        let mut driver = MacDriver::new(
            ActivityBarApp {
                focused: false,
                seen: Vec::new(),
            },
            W,
            H,
        );

        driver.type_char('j');

        assert!(
            driver.app().seen.iter().any(|ev| matches!(
                ev,
                UiEvent::KeyPressed {
                    key: Key::Char('j'),
                    ..
                }
            )),
            "unfocused bar must not intercept: {:?}",
            driver.app().seen
        );
    }

    // ── Text selection ───────────────────────────────────────────────
    //
    // Drag a selection through the full live-runner pipeline (`MacDriver::drag`
    // → `mouse_down`/`mouse_move`/`mouse_up` → `super::run::dispatch_event`),
    // assert the rendered highlight actually paints, then Ctrl-C and assert
    // the real clipboard content.

    const SELECTABLE_LINE: &str = "hello world";
    const SELECTABLE_BG: Color = Color::rgb(10, 10, 10);

    /// One line of selectable text filling the whole surface, registered
    /// as a single `TextRegion` each frame — a minimal fixture exercising
    /// the same drag-select-and-copy pipeline `tests/tui_example_driver.rs`'s
    /// `shell_runner_path_drag_and_ctrl_c_copies_text` proves end-to-end;
    /// this is the pixel-level twin that asserts the highlight itself,
    /// not just the app's confirmation text.
    struct SelectableApp;

    impl AppLogic for SelectableApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let bounds = Rect::new(0.0, 0.0, W as f32, H as f32);
            crate::DrawsPrimitives::draw_dyn(
                backend,
                bounds,
                &StatusBar {
                    id: WidgetId::new("bg"),
                    left_segments: vec![StatusBarSegment {
                        // Leading/trailing space so the pixel probe below
                        // (near the region's top-left corner) lands on
                        // glyph-free background fill, not a glyph stroke
                        // — same trick `status_bar.rs`'s own tests use.
                        // The extra padding is paint-only: the
                        // `TextRegion` below still registers the raw
                        // `SELECTABLE_LINE`, which is what gets extracted
                        // and copied.
                        text: format!(" {SELECTABLE_LINE} "),
                        fg: Color::rgb(255, 255, 255),
                        bg: SELECTABLE_BG,
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: vec![],
                },
                &(),
            );
            backend.register_text_region(crate::TextRegion {
                id: WidgetId::new("bg"),
                bounds,
                lines: vec![SELECTABLE_LINE.to_string()],
            });
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            Reaction::Continue
        }
    }

    #[test]
    fn drag_select_paints_highlight_then_ctrl_c_copies_to_clipboard() {
        // The Ctrl-C assertion at the bottom reads the *real* systemwide
        // `NSPasteboard`. Hold the shared lock for the whole test — see
        // `crate::macos::lock_real_pasteboard`.
        let _pasteboard = crate::macos::lock_real_pasteboard();
        let mut driver = MacDriver::new(SelectableApp, W, H);

        // Sample a glyph-free padding pixel before any selection exists —
        // same probe-point trick `dominant_pixel`'s callers use elsewhere
        // in this file, but a single pixel suffices here since the
        // highlight is a flat translucent fill with no anti-aliased edge
        // this close to the region's top-left corner.
        let before = driver.pixel(2, 2);

        // Drag across the whole line — left edge to (near) the right edge
        // of the surface, comfortably past "hello world"'s real width at
        // any reasonable Menlo advance.
        driver.drag(0.0, 4.0, (W - 4) as f32, 4.0);

        assert!(
            driver.backend().active_text_selection().is_some(),
            "dragging across the registered TextRegion must produce an active selection"
        );

        let after = driver.pixel(2, 2);
        assert_ne!(
            before, after,
            "apply_selection_highlight must have painted over the background by the time \
             the drag finishes: before={before:?} after={after:?}"
        );
        assert!(
            after.2 > before.2 + 20,
            "the highlight is translucent blue, so the blue channel must rise noticeably \
             at a selected pixel: before={before:?} after={after:?}"
        );

        driver.ctrl_char('c');

        assert!(
            driver.backend().active_text_selection().is_none(),
            "Ctrl-C must clear the selection after copying it"
        );
        assert_eq!(
            driver
                .backend()
                .services()
                .clipboard()
                .read_text()
                .as_deref(),
            Some(SELECTABLE_LINE),
            "Ctrl-C must copy the dragged text to the real OS clipboard"
        );
    }

    /// Models vimcode's `PendingFileDialog` pattern: a
    /// host's event handler can't call `Backend::services().
    /// show_file_open_dialog` directly — that needs the runner-owned
    /// `MacBackend` handle `handle` doesn't have — so it queues the
    /// request and drains it from `tick` instead. `handle` here queues
    /// on any `KeyPressed` and deliberately returns `Reaction::Continue`,
    /// not `Redraw`: nothing about the triggering event forces a repaint
    /// on its own. On GTK/TUI the next coarse idle tick drains `pending`
    /// regardless of that, but macOS needs an explicit `tick` call.
    struct DeferredWorkApp {
        pending: std::cell::Cell<bool>,
        drained: std::cell::Cell<bool>,
    }

    impl AppLogic for DeferredWorkApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            if !self.drained.get() {
                return;
            }
            crate::DrawsPrimitives::draw_dyn(
                backend,
                Rect::new(0.0, 0.0, W as f32, H as f32),
                &StatusBar {
                    id: WidgetId::new("status"),
                    left_segments: vec![StatusBarSegment {
                        text: "dialog-open".to_string(),
                        fg: Color::rgb(255, 255, 255),
                        bg: KNOWN_BG,
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: vec![],
                },
                &(),
            );
        }

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            self.pending.set(true);
            Reaction::Continue
        }

        fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
            if self.pending.replace(false) {
                self.drained.set(true);
                return Reaction::Redraw;
            }
            Reaction::Continue
        }
    }

    /// `MacDriver` invokes `AppLogic::tick` by calling it directly,
    /// since the production mechanisms that reach it in live code —
    /// [`crate::backend::Backend::request_frame_in`]'s scheduled `NSTimer`
    /// and `run_with`'s repeating `idlePollTick:` — are both
    /// live-`NSApplication` timer machinery a headless driver cannot run.
    /// Without this, a host that queues deferred work in `handle` and
    /// marks the frame dirty, with no further input, cannot be tested.
    ///
    /// Asserts on the drained work's observable paint effect.
    #[test]
    fn tick_drains_deferred_work_queued_with_no_further_input() {
        let mut driver = MacDriver::new(
            DeferredWorkApp {
                pending: std::cell::Cell::new(false),
                drained: std::cell::Cell::new(false),
            },
            W,
            H,
        );

        assert!(!driver.screen_contains("dialog-open"));

        let reaction = driver.dispatch(UiEvent::KeyPressed {
            key: Key::Char('o'),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        assert_eq!(
            reaction,
            Reaction::Continue,
            "queuing deferred work must not force an immediate redraw — that's the whole \
             reason this pattern needs `tick` at all"
        );
        assert!(
            !driver.screen_contains("dialog-open"),
            "the deferred work must not already be drained by dispatch itself"
        );

        let tick_reaction = driver.tick();
        assert_eq!(
            tick_reaction,
            Reaction::Redraw,
            "tick must drain the queued work and force a redraw"
        );
        assert!(
            driver.screen_contains("dialog-open"),
            "tick's Redraw must actually repaint the drained work's effect, not just report it"
        );
    }
}
