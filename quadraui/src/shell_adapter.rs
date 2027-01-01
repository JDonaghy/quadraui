//! Shared [`ShellAdapter`] that wraps a [`ShellApp`] in a [`ShellView`]
//! and implements [`AppLogic`] against it.
//!
//! Both the TUI and GTK shell runners instantiate this struct and pass it to
//! their respective `run()` entry point. All runtime logic — bottom-panel
//! height initialisation, panel-changed routing, resize fraction recalc, and
//! bottom-panel click dispatch — lives here once, avoiding per-backend drift.
//!
//! Backend-specific differences (line-height units, pixel vs cell sizes) are
//! encapsulated in [`crate::Backend`] method calls; the adapter only uses the
//! trait surface.

use std::cell::RefCell;

use crate::compose::app_shell::{ShellEvent, ShellLayout, ShellView, ShellViewState};
use crate::compose::bottom_panel::{
    BottomPanel, BottomPanelConfig, BottomPanelEvent, BottomPanelPrimitiveLayout, BottomPanelState,
    BottomPanelTab,
};
use crate::compose::Handled;
use crate::event::{Point, Rect};
use crate::primitives::status_bar::{StatusBar, StatusBarSegment};
use crate::runner::{AppLogic, Reaction};
use crate::shell::{ShellApp, ShellConfig, ShellContext, ShellRequest};
use crate::types::WidgetId;
use crate::{ActivityBarEvent, Backend, MouseButton, PointerShape, ResizeEdge, UiEvent};

/// Adapts a [`ShellApp`] into an [`AppLogic`] by composing it with a
/// [`ShellView`] and an optional [`DockedBottomPanel`].
///
/// The struct and its fields are `pub(crate)` so only the in-crate shell
/// runners can construct it. Downstream consumers drive the shell through
/// [`crate::tui::shell_runner::run_with_shell`] /
/// [`crate::gtk::shell_runner::run_with_shell`] + [`ShellApp`] callbacks —
/// they never touch the adapter directly.
pub(crate) struct ShellAdapter<A: ShellApp> {
    pub(crate) app: A,
    pub(crate) shell: ShellView,
    /// The shell's gesture state: a divider drag and the activity bar's
    /// hover.
    pub(crate) shell_state: ShellViewState,
    pub(crate) active_panel_id: Option<WidgetId>,
    /// The tabbed bottom panel. Present when `ShellConfig.bottom_panel`
    /// was `Some`. Wrapped in `RefCell` because `render(&self)` records the
    /// layout it painted, which clicks resolve against.
    pub(crate) bottom_panel: Option<RefCell<DockedBottomPanel>>,
    /// Editor font override from `ShellConfig::with_editor_font`
    /// (family, size_pt), applied once in `setup()` via
    /// `Backend::set_editor_font`. `None` leaves the backend's own
    /// default font in place.
    pub(crate) editor_font: Option<(String, f32)>,
    /// True while the sidebar divider's resize cursor is the one showing,
    /// so the pointer leaving the divider hands the arrow back.
    divider_cursor_shown: bool,
}

impl<A: ShellApp> ShellAdapter<A> {
    /// Construct a new [`ShellAdapter`] from its parts. Only called by the
    /// in-crate TUI / GTK shell runners; downstream consumers should use
    /// `run_with_shell` rather than building an adapter directly.
    pub(crate) fn new(
        app: A,
        shell: ShellView,
        active_panel_id: Option<WidgetId>,
        bottom_panel: Option<RefCell<DockedBottomPanel>>,
        editor_font: Option<(String, f32)>,
    ) -> Self {
        Self {
            app,
            shell,
            shell_state: ShellViewState::default(),
            active_panel_id,
            bottom_panel,
            editor_font,
            divider_cursor_shown: false,
        }
    }

    /// Apply a pending [`ShellApp::take_requested_panel`] switch, if any.
    /// Updates the underlying `ShellView`'s active panel (ActivityBar
    /// highlight + sidebar header), mirrors it into `active_panel_id`, and
    /// re-notifies the app via `on_shell_event_ctx` — the same notification a
    /// mouse-driven switch produces. Returns `true` iff a switch was
    /// applied (the caller should redraw).
    fn apply_requested_panel(&mut self, backend: &mut dyn Backend, area: Rect) -> bool {
        let Some(panel_id) = self.app.take_requested_panel() else {
            return false;
        };
        self.shell.show_panel(&panel_id);
        self.active_panel_id = Some(panel_id);
        self.notify_shell_event(backend, area, &ShellEvent::PanelChanged { panel_id });
        true
    }

    /// Apply a pending [`ShellApp::take_requested_bottom_panel_tab`]
    /// switch, if any — [`Self::apply_requested_panel`]'s own counterpart
    /// for the bottom panel's tab strip. Activates the tab on the
    /// underlying [`DockedBottomPanel`], shows the panel (a hidden panel
    /// activating a tab with nothing visible to show it would be a
    /// contradiction), and notifies the app the same way a tab-strip
    /// click does. Returns `true` iff a switch was applied (the caller
    /// should redraw).
    fn apply_requested_bottom_panel_tab(&mut self) -> bool {
        let Some(tab_id) = self.app.take_requested_bottom_panel_tab() else {
            return false;
        };
        let Some(ref ctrl_cell) = self.bottom_panel else {
            return false;
        };
        let ev = BottomPanelEvent::TabActivated(tab_id.as_str().to_string());
        ctrl_cell.borrow_mut().panel.apply(&ev);
        self.shell.show_bottom_panel();
        self.app.on_bottom_panel_event(&ev);
        true
    }

    /// Apply every pending [`ShellApp::take_requested_shell_ops`] request to
    /// the shell, in order. Returns `true` iff any applied (the caller should
    /// redraw).
    fn apply_requested_shell_ops(&mut self) -> bool {
        let ops = self.app.take_requested_shell_ops();
        for op in &ops {
            match *op {
                ShellRequest::ToggleSidebar => self.shell.toggle_sidebar(),
                ShellRequest::SetSidebarVisible(true) => self.shell.show_sidebar(),
                ShellRequest::SetSidebarVisible(false) => self.shell.hide_sidebar(),
                ShellRequest::ToggleBottomPanel => self.shell.toggle_bottom_panel(),
                ShellRequest::SetBottomPanelVisible(true) => self.shell.show_bottom_panel(),
                ShellRequest::SetBottomPanelVisible(false) => self.shell.hide_bottom_panel(),
            }
        }
        !ops.is_empty()
    }

    /// Build a [`ShellContext`] for the current dispatch and notify
    /// [`ShellApp::on_shell_event_ctx`] with it, then return
    /// `Reaction::Redraw` — the shape every `ShellEvent` arm in
    /// [`Self::handle`] needs.
    ///
    /// Built fresh per call (rather than once before the caller's match)
    /// so it picks up any state the caller already applied to
    /// `self.active_panel_id` / `self.shell` for this event — the
    /// `PanelChanged` arm, for instance, sets `active_panel_id` before
    /// calling this, and the context must reflect that, not the
    /// pre-update value.
    fn notify_shell_event(
        &mut self,
        backend: &mut dyn Backend,
        area: Rect,
        ev: &ShellEvent,
    ) -> Reaction {
        let layout = self.shell.layout_for(backend, area);
        let sidebar_visible = self.shell.sidebar_visible();
        let bands = self.shell.bottom_band_bounds_for(backend, area);
        let ctx = ShellContext::new(
            self.active_panel_id.as_ref(),
            sidebar_visible,
            &layout,
            &mut self.shell,
            bands,
            self.shell_state.activity.hovered_idx,
        );
        self.app.on_shell_event_ctx(ev, &ctx);
        Reaction::Redraw
    }

    /// `true` iff the OS horizontal-resize cursor should be showing right
    /// now for the sidebar/main-content divider — either `position` is
    /// over it, or a drag of it (`dragging`) is already in progress (so
    /// the cursor doesn't flicker back to the arrow mid-drag if the
    /// pointer briefly outruns the divider's own, narrower hit rect).
    /// Mirrors VS Code's own divider affordance.
    ///
    /// Split from the two call sites that act on it (see [`Self::handle`])
    /// rather than folding the decision and the [`Backend::set_cursor`]
    /// call into one method, for two reasons: it's testable without a
    /// `set_cursor` spy, and the divider is shell chrome the app knows
    /// nothing about — an app with its own `MouseMoved` cursor logic
    /// (e.g. `examples/common/full_chrome_demo.rs`'s window-edge resize
    /// cursor) must not have its choice silently erased by a
    /// `PointerShape::Default` reset for every point that isn't the
    /// divider, which a single "divider shape, else the default arrow"
    /// method would do.
    fn divider_resize_cursor_active(
        &self,
        backend: &dyn Backend,
        area: Rect,
        position: Point,
        dragging: bool,
    ) -> bool {
        dragging
            || self
                .shell
                .layout_for(backend, area)
                .divider_bounds
                .is_some_and(|d| d.contains(position))
    }
}

/// Assemble the [`ShellView`] + [`ShellAdapter`] stack for a [`ShellApp`].
///
/// This is the single source of truth for shell construction across every
/// backend — the live runners ([`crate::tui::shell_runner::run_with_shell`],
/// [`crate::gtk::shell_runner::run_with_shell`]) and the headless test
/// drivers ([`crate::tui::testing::driver_with_shell`],
/// [`crate::gtk::testing::driver_with_shell`]) all call this so they cannot
/// drift apart as [`ShellConfig`] grows. It takes only
/// backend-neutral inputs (`ShellConfig` + the app), so a future backend
/// (macOS, win) adopts it by calling it directly — no per-backend copy
/// needed.
/// A [`ShellApp`] wrapped in its shell chrome, as an [`AppLogic`] that can
/// also hand back the app it wraps. Built by [`shell_app_logic`].
pub trait ShellHost: AppLogic<AreaId = ()> {
    /// The wrapped [`ShellApp`], for a host that needs to reach it between
    /// frames; downcast it to the concrete type that was passed in.
    fn app_any(&self) -> &dyn std::any::Any;
    /// Mutable form of [`Self::app_any`].
    fn app_any_mut(&mut self) -> &mut dyn std::any::Any;
    /// The chrome's own [`ShellView`] — panels, bottom items, active
    /// panel, sidebar visibility — for a host that needs to read the
    /// activity bar's current items (id, tooltip, title, active state)
    /// without reaching into backend-specific layout. A language
    /// binding's test harness reads this to make the activity bar's rows
    /// addressable the same way a sidebar or bottom-panel tab is.
    fn shell_view(&self) -> &ShellView;
}

impl<A: ShellApp + 'static> ShellHost for ShellAdapter<A> {
    fn app_any(&self) -> &dyn std::any::Any {
        &self.app
    }
    fn app_any_mut(&mut self) -> &mut dyn std::any::Any {
        &mut self.app
    }
    fn shell_view(&self) -> &ShellView {
        &self.shell
    }
}

/// Wraps `app` in the shell chrome `config` describes and returns it as a
/// [`ShellHost`], for a host that runs the result through its own driver or
/// runner (a language binding, a test harness) instead of
/// `run_with_shell`.
pub fn shell_app_logic<A: ShellApp + 'static>(app: A, config: ShellConfig) -> Box<dyn ShellHost> {
    Box::new(build_shell_adapter(app, config))
}

pub(crate) fn build_shell_adapter<A: ShellApp + 'static>(
    app: A,
    config: ShellConfig,
) -> ShellAdapter<A> {
    let editor_font = config.editor_font.clone();
    let mut shell = ShellView::new(config.panels, config.default_sidebar_width)
        .with_bottom_items(config.bottom_items)
        .with_min_width(config.min_sidebar_width)
        .with_max_width(config.max_sidebar_width)
        .with_activity_bar_width(config.activity_bar_width)
        .with_position(config.position)
        .with_bottom_bands(config.bottom_bands)
        .with_title(config.title);

    // Replay every `ShellConfig::with_panel_icon` override onto the
    // built `ShellView`. `ShellView::with_panel_icon` is a consuming
    // `mut self -> Self` builder, and this is the only place a `ShellView`
    // is constructed from a `ShellConfig`. Covers both `config.panels` and
    // `config.bottom_items` — `ShellView::with_panel_icon` does not
    // distinguish the two.
    for (id, icon) in config.panel_icons {
        shell = shell.with_panel_icon(id, icon);
    }

    if let Some(color) = config.active_accent {
        shell = shell.with_active_accent(color);
    }
    if let Some(color) = config.selection_bg {
        shell = shell.with_selection_bg(color);
    }

    // Fixed-pixel override wins over the line-height multiple set just
    // above — see `ShellView::with_activity_bar_width_px`.
    if let Some(width_px) = config.activity_bar_width_px {
        shell = shell.with_activity_bar_width_px(width_px);
    }

    // Configure the height unconditionally and let `has_title_bar` control
    // only initial visibility. Gating the whole call on `has_title_bar`
    // (as before) silently discarded `title_bar_height_lh` whenever the
    // bar started hidden — exactly the case where it matters later: a
    // consumer that reveals the bar at runtime via `set_title_bar_visible`
    // got the `ShellView` struct default (1.5 line-heights) instead of the
    // height it configured.
    shell = shell.with_title_bar(config.title_bar_height_lh);
    if let Some(min_px) = config.title_bar_min_px {
        shell = shell.with_title_bar_min_px(min_px);
    }
    shell = shell.with_title_bar_leading_padding_px(config.title_bar_leading_padding_px);
    shell.set_title_bar_visible(config.has_title_bar);

    // Seed initial sidebar visibility before the first render.
    // `ShellView::new` already starts visible, so hiding is the only
    // transition this needs.
    if !config.sidebar_visible {
        shell.hide_sidebar();
    }

    // Bottom panel does NOT share this defect, despite the parallel shape:
    // `ShellView` has no runtime setter that flips `has_bottom_panel` alone
    // the way `set_title_bar_visible` flips `has_title_bar`. The only way
    // to enable it is `with_bottom_panel(height)`, which sets the flag and
    // height together — `show_bottom_panel`/`hide_bottom_panel`/
    // `toggle_bottom_panel` only touch the independent `bottom_panel_visible`
    // flag and are no-ops while `has_bottom_panel` is false. So gating this
    // call on `config.has_bottom_panel` cannot later reveal a stale height.
    if config.has_bottom_panel {
        shell = shell
            .with_bottom_panel(config.bottom_panel_height_lh)
            .with_bottom_panel_limits(
                config.min_bottom_panel_height_lh,
                config.max_bottom_panel_height_lh,
            );
    }
    if config.has_command_line {
        shell = shell.with_command_line();
    }
    if config.has_status_bar {
        shell = shell.with_status_bar();
    }
    if let Some(height_px) = config.status_bar_height_px {
        shell = shell.with_status_bar_height_px(height_px);
    }
    if config.status_bar_under_main_column {
        shell = shell.with_status_bar_under_main_column();
    }

    // When a BottomPanelConfig is present, enable the bottom panel region
    // and create the controller. Initial height is set in setup() once we
    // have the backend's viewport + line_height.
    let bottom_panel = if let Some(bp_config) = config.bottom_panel {
        // Enable the panel with a generous initial height; setup() will
        // recalculate from height_fraction once the backend is ready.
        shell = shell
            .with_bottom_panel(10.0)
            .with_bottom_panel_limits(3.0, 40.0);
        Some(RefCell::new(DockedBottomPanel::new(bp_config)))
    } else {
        None
    };

    let active_panel_id = shell.active_panel_id().cloned();

    ShellAdapter::new(app, shell, active_panel_id, bottom_panel, editor_font)
}

/// Fills the title-bar band behind the backend's own native window
/// controls (macOS's traffic lights) plus `leading_padding_px` of extra
/// breathing room with [`crate::Theme::title_bar_band_fill`] — the strip
/// an app's own `ShellApp::render_content` can leave unpainted (by
/// starting its content from [`ShellLayout::title_bar_content_bounds`]
/// instead of `title_bar_bounds`) and still have it read as part of one
/// continuous themed bar instead of a default system-grey patch.
///
/// A no-op when there is no title bar, or the carve is empty — every
/// backend but macOS's client-side titlebar, with no leading padding
/// configured (the default), leaves every pre-existing consumer's paint
/// byte-for-byte unchanged.
///
/// Reuses [`StatusBar`] (a single, blank, same-colour segment) rather
/// than a bespoke fill call: its own paint already fills its whole area
/// with the first segment's background before drawing segment text (see
/// that primitive's module doc), so this is the same "paint a solid
/// chrome rect" idiom every shell-chrome label in this crate's examples
/// already uses, not new backend painting code.
fn paint_title_bar_band_fill(
    backend: &mut dyn Backend,
    layout: &ShellLayout,
    leading_padding_px: f32,
) {
    let Some(tb) = layout.title_bar_bounds else {
        return;
    };
    let content = layout
        .title_bar_content_bounds(backend, leading_padding_px)
        .unwrap_or(tb);
    let band_width = (content.x - tb.x).max(0.0);
    if band_width <= 0.0 {
        return;
    }
    let band = Rect::new(tb.x, tb.y, band_width, tb.height);
    let fill = backend.theme().title_bar_band_fill();
    let bar = StatusBar {
        id: WidgetId::new("app-shell:title-bar-band-fill"),
        left_segments: vec![StatusBarSegment {
            text: String::new(),
            fg: fill,
            bg: fill,
            bold: false,
            action_id: None,
        }],
        right_segments: Vec::new(),
    };
    crate::DrawsPrimitives::draw_dyn(backend, band, &bar, &());
}

/// Paints [`ShellView::title`] into the title bar's content band on a
/// backend with no native window ([`crate::Backend::backend_caps`]'s
/// `window_chrome` is `false` — TUI today). A no-op when `title` is
/// empty, there is no title bar, or `window_chrome` is `true`: there, the
/// same title string already reaches the OS window title through each
/// native shell runner's own `RunConfig`, so painting it again in the band
/// would duplicate it.
///
/// Called right after [`paint_title_bar_band_fill`], before the app's own
/// [`ShellApp::render_content`] — but only when
/// [`ShellApp::paints_title_bar`] reports `false`. An app whose title-bar
/// content fills the whole band can instead rely on being painted over the
/// same way it already overrides the band fill; one that doesn't (a narrow
/// or right-aligned title-bar view) reports `true` and the caller skips
/// this call entirely, so there is nothing left for the default text to
/// bleed through underneath.
fn paint_default_title_text(
    backend: &mut dyn Backend,
    layout: &ShellLayout,
    title: &str,
    leading_padding_px: f32,
) {
    if title.is_empty() || backend.backend_caps().window_chrome {
        return;
    }
    let Some(tb) = layout.title_bar_bounds else {
        return;
    };
    let content = layout
        .title_bar_content_bounds(backend, leading_padding_px)
        .unwrap_or(tb);
    let theme = backend.theme();
    let bar = StatusBar {
        id: WidgetId::new("app-shell:title-bar-default-text"),
        left_segments: vec![StatusBarSegment {
            text: format!(" {title} "),
            fg: theme.title_fg,
            bg: theme.title_bar_band_fill(),
            bold: false,
            action_id: None,
        }],
        right_segments: Vec::new(),
    };
    crate::DrawsPrimitives::draw_dyn(backend, content, &bar, &());
}

impl<A: ShellApp> AppLogic for ShellAdapter<A> {
    type AreaId = ();

    fn setup(&mut self, backend: &mut dyn Backend) {
        // Apply the configured editor font before anything else so
        // it's in place for the app's own `setup()` and the very first
        // frame. `Backend::set_editor_font` no-ops on backends without a
        // font concept (TUI).
        if let Some((family, size_pt)) = &self.editor_font {
            backend.set_editor_font(family, *size_pt);
        }

        // Initialise bottom panel height from height_fraction on first setup.
        if let Some(ref ctrl_cell) = self.bottom_panel {
            let ctrl = ctrl_cell.borrow();
            let viewport = backend.viewport();
            let lh = backend.line_height().max(1.0);
            let panel_lh = (viewport.height / lh * ctrl.height_fraction).clamp(3.0, 30.0);
            drop(ctrl);
            self.shell.set_bottom_panel_height(panel_lh);
        }
        self.app.setup(backend);

        // Give the app a second, `ShellContext`-equipped chance to
        // reconcile the real `ShellView` before the first `render()` paints.
        // `self.app.setup` above only received a `Backend` — no shell
        // access — so any decision depending on live backend/startup
        // state (not just the static `ShellConfig` seed already applied
        // above) could previously only reach the shell one frame late, via
        // the next `on_shell_event_ctx`/`take_requested_panel` dispatch.
        let viewport = backend.viewport();
        let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        let layout = self.shell.layout_for(backend, area);
        let sidebar_visible = self.shell.sidebar_visible();
        let bands = self.shell.bottom_band_bounds_for(backend, area);
        let ctx = ShellContext::new(
            self.active_panel_id.as_ref(),
            sidebar_visible,
            &layout,
            &mut self.shell,
            bands,
            self.shell_state.activity.hovered_idx,
        );
        self.app.setup_shell(&ctx);
    }

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        self.app.pre_render(backend);
        let viewport = backend.viewport();
        let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        let layout = self.shell.render(&self.shell_state, backend, area);

        // Fill the title-bar band behind the backend's own native window
        // controls (macOS's traffic lights) plus the configured leading
        // padding, then paint the app title into the band's content area
        // on a backend with no native window of its own — both before the
        // app paints its own content on top. See `paint_title_bar_band_fill`
        // and `paint_default_title_text`'s own docs. Skipped entirely when
        // the app reports it paints its own title-bar content this frame
        // (`ShellApp::paints_title_bar`): a partial-width or right-aligned
        // title-bar view wouldn't otherwise cover every cell the default
        // text occupies.
        paint_title_bar_band_fill(backend, &layout, self.shell.title_bar_leading_padding_px);
        if !self.app.paints_title_bar() {
            paint_default_title_text(
                backend,
                &layout,
                &self.shell.title,
                self.shell.title_bar_leading_padding_px,
            );
        }

        if let Some(ref ctrl_cell) = self.bottom_panel {
            let maximised = ctrl_cell.borrow().panel.maximised;

            if maximised {
                // Expand panel to cover main content area too.
                let main = layout.main_content_bounds;
                let bp_h = layout.bottom_panel_bounds.map(|r| r.height).unwrap_or(0.0);
                let full_panel = Rect::new(main.x, main.y, main.width, main.height + bp_h);
                ctrl_cell.borrow_mut().render(backend, full_panel);

                // Pass a layout with zeroed main area so app skips rendering it.
                let maximised_layout = ShellLayout {
                    main_content_bounds: Rect::new(
                        main.x,
                        main.y + main.height + bp_h,
                        main.width,
                        0.0,
                    ),
                    bottom_panel_bounds: Some(full_panel),
                    ..layout
                };
                self.app.render_content(backend, &maximised_layout);
            } else if let Some(panel_bounds) = layout.bottom_panel_bounds {
                ctrl_cell.borrow_mut().render(backend, panel_bounds);
                self.app.render_content(backend, &layout);
            } else {
                self.app.render_content(backend, &layout);
            }
        } else {
            self.app.render_content(backend, &layout);
        }

        // Independently-gated bottom bands render after main content,
        // in bottom-up stacking order. No-op for apps that never called
        // `ShellConfig::with_bottom_bands` (empty by default).
        for (id, bounds) in self.shell.bottom_band_bounds_for(backend, area) {
            self.app.render_bottom_band(backend, &id, bounds);
        }
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        let viewport = backend.viewport();
        let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);

        // On viewport resize, recalculate the bottom panel height from fraction.
        if matches!(event, UiEvent::WindowResized { .. }) {
            if let Some(ref ctrl_cell) = self.bottom_panel {
                let height_fraction = ctrl_cell.borrow().height_fraction;
                let lh = backend.line_height().max(1.0);
                let panel_lh = (viewport.height / lh * height_fraction).clamp(3.0, 30.0);
                self.shell.set_bottom_panel_height(panel_lh);
            }
        }

        // An app-level modal (AppMenu dropdown, Palette, Dialog, ...) can
        // visually overlap shell chrome (activity bar, sidebar, dividers,
        // bottom-panel grip). `ShellView::handle_event` below — and the
        // bottom-panel tab-strip click check further down — both hit-test
        // purely on screen position, so an open modal that overlaps chrome
        // would otherwise have its `MouseDown` / `MouseUp` silently
        // swallowed by the chrome. Consult the backend's
        // `ModalStack` directly — the same source `dispatch_click` /
        // `dispatch_mouse_down` (`crate::dispatch`) used to tag the event's
        // `widget` field — and route straight to the app when the position
        // lands inside an open modal. This upholds the modal-stack contract
        // ("events landing inside an open modal cannot fall through to the
        // base layer", see `crate::dispatch` module docs) for shell chrome
        // too, not just base-layer widgets.
        if let Some(position) = mouse_event_position(&event) {
            let modal_hit = {
                let stack_rc = backend.modal_stack_handle();
                let stack = stack_rc.borrow();
                stack.hit_test(position).is_some()
            };
            if modal_hit {
                let layout = self.shell.layout_for(backend, area);
                let sidebar_visible = self.shell.sidebar_visible();
                let bands = self.shell.bottom_band_bounds_for(backend, area);
                let ctx = ShellContext::new(
                    self.active_panel_id.as_ref(),
                    sidebar_visible,
                    &layout,
                    &mut self.shell,
                    bands,
                    self.shell_state.activity.hovered_idx,
                );
                return self.app.handle(event, backend, &ctx);
            }
        }

        let shell_ev = self
            .shell
            .handle_event(&mut self.shell_state, &event, backend, area);

        // The sidebar/main-content resize divider gets the OS resize
        // cursor while the pointer hovers or drags it — mirrors VS Code's
        // own divider affordance. `divider_active` alone decides *whether*
        // the resize cursor is showing; applying it is split into two
        // sites so an ordinary hover frame only ever pays for one
        // `Backend::set_cursor` call:
        //
        // - Here, only for an in-progress drag (`SidebarResized`): the
        //   `match` below returns early for that case via
        //   `notify_shell_event`, before `self.app.handle` ever runs, so
        //   nothing downstream would apply it otherwise.
        // - At the bottom of this function, after `self.app.handle` runs,
        //   for the hover-only case (`dragging` false) — see
        //   that call site's comment for why the shell needs the last
        //   word there too.
        //
        // Applying it in both places on every active frame (rather than
        // just the one each case needs) would double the
        // `Backend::set_cursor` cost (an `NSCursor::set()`/
        // `gdk_surface_set_cursor` call) for every ordinary hover move.
        let mut divider_active = false;
        if let UiEvent::MouseMoved { position, .. } = &event {
            let dragging = matches!(shell_ev, ShellEvent::SidebarResized { .. });
            divider_active = self.divider_resize_cursor_active(backend, area, *position, dragging);
            if !divider_active && self.divider_cursor_shown {
                // Before `self.app.handle`, so an app or widget that sets
                // its own cursor for this move still wins.
                backend.set_cursor(PointerShape::Default);
            }
            self.divider_cursor_shown = divider_active;
            if dragging {
                backend.set_cursor(PointerShape::Resize(ResizeEdge::East));
            }
        }

        match &shell_ev {
            ShellEvent::PanelChanged { panel_id } => {
                self.active_panel_id = Some(*panel_id);
                return self.notify_shell_event(backend, area, &shell_ev);
            }
            ShellEvent::SidebarHidden => {
                return self.notify_shell_event(backend, area, &shell_ev);
            }
            ShellEvent::SidebarResized { .. } => {
                return self.notify_shell_event(backend, area, &shell_ev);
            }
            ShellEvent::BottomPanelResized { new_height } => {
                // Forward as BottomPanelEvent::Resized to app when a controller is present.
                // Also update `height_fraction` so a subsequent WindowResized doesn't snap
                // the panel back to its initial proportion: the drag is the new intent.
                if let Some(ref ctrl_cell) = self.bottom_panel {
                    let new_fraction = resized_to_fraction(*new_height, viewport.height);
                    ctrl_cell.borrow_mut().height_fraction = new_fraction;
                    let ev = BottomPanelEvent::Resized(*new_height);
                    self.app.on_bottom_panel_event(&ev);
                }
                return self.notify_shell_event(backend, area, &shell_ev);
            }
            ShellEvent::BottomPanelHidden => {
                return self.notify_shell_event(backend, area, &shell_ev);
            }
            ShellEvent::BottomItemClicked { .. } => {
                return self.notify_shell_event(backend, area, &shell_ev);
            }
            ShellEvent::Consumed | ShellEvent::ActivityCursorMoved { .. } => {
                return Reaction::Redraw
            }
            ShellEvent::Ignored => {}
        }

        // ── Built-in activity-bar keyboard navigation ─────────────────────
        //
        // `ShellView::build_activity_bar()` (compose/app_shell.rs) already
        // implements the full keyboard-cursor API (select_next/prev,
        // activate_selected, ...) and the backends already translate a
        // `KeyPressed` into `UiEvent::ActivityBar(id, KeyPressed { key, .. })`
        // once `activity_keyboard_focused()` is true — see
        // `TuiBackend::apply_dispatch`. But `ShellApp` consumers had no path
        // to reach any of it (the raw `AppLogic` pattern in
        // `examples/common/shell_app.rs` owns `ShellView` directly and wires
        // this itself). Mirror that pattern here, once, for every `ShellApp`
        // consumer: intercept the synthesized `ActivityBar` event before it
        // would otherwise reach `ShellApp::handle` (which never sees this
        // event type — there is nothing for a consumer to opt into or
        // conflict with) and drive `ShellView` directly. Resulting
        // `ShellEvent`s are reported through the existing
        // `on_shell_event_ctx` notification, exactly like a mouse-driven panel
        // switch.
        if let UiEvent::ActivityBar(_, ActivityBarEvent::KeyPressed { ref key, .. }) = event {
            return match key.as_str() {
                "j" | "Down" => {
                    self.shell.activity_select_next();
                    Reaction::Redraw
                }
                "k" | "Up" => {
                    self.shell.activity_select_prev();
                    Reaction::Redraw
                }
                "l" | "Enter" | " " | "Space" => {
                    if let Some(ev) = self.shell.activity_activate_selected() {
                        self.shell.set_activity_keyboard_focused(false);
                        if let ShellEvent::PanelChanged { ref panel_id } = ev {
                            self.active_panel_id = Some(*panel_id);
                        }
                        self.notify_shell_event(backend, area, &ev);
                    }
                    Reaction::Redraw
                }
                "Escape" | "h" | "Left" => {
                    self.shell.set_activity_keyboard_focused(false);
                    Reaction::Redraw
                }
                _ => Reaction::Continue,
            };
        }

        // If the shell didn't consume the event, check the bottom panel tab strip.
        if let Some(ref ctrl_cell) = self.bottom_panel {
            if let UiEvent::MouseDown {
                button: MouseButton::Left,
                position,
                ..
            } = &event
            {
                let bp_ev = ctrl_cell.borrow_mut().click(*position).into_event();
                if let Some(bp_ev) = bp_ev {
                    // Auto-hide the panel once its last tab is closed.
                    if matches!(bp_ev, BottomPanelEvent::TabClosed(_))
                        && ctrl_cell.borrow().panel.tabs.is_empty()
                    {
                        self.shell.hide_bottom_panel();
                    }
                    self.app.on_bottom_panel_event(&bp_ev);
                    return Reaction::Redraw;
                }
            }
        }

        let layout = self.shell.layout_for(backend, area);
        let sidebar_visible = self.shell.sidebar_visible();
        let bands = self.shell.bottom_band_bounds_for(backend, area);
        let ctx = ShellContext::new(
            self.active_panel_id.as_ref(),
            sidebar_visible,
            &layout,
            &mut self.shell,
            bands,
            self.shell_state.activity.hovered_idx,
        );
        let mut reaction = self.app.handle(event, backend, &ctx);

        // The app may have called `ctx.request_activity_keyboard_focus()`
        // (e.g. in response to its own `Tab` / `Ctrl+W` binding) to enter
        // the keyboard-cursor mode the block above then drives.
        if ctx.take_activity_focus_requested() {
            self.shell.set_activity_keyboard_focused(true);
            self.shell.activity_set_cursor(0);
            if reaction == Reaction::Continue {
                reaction = Reaction::Redraw;
            }
        }

        if self.apply_requested_panel(backend, area) && reaction == Reaction::Continue {
            reaction = Reaction::Redraw;
        }

        if self.apply_requested_bottom_panel_tab() && reaction == Reaction::Continue {
            reaction = Reaction::Redraw;
        }

        if self.apply_requested_shell_ops() && reaction == Reaction::Continue {
            reaction = Reaction::Redraw;
        }

        // Reaching here with `divider_active` true means the pointer is
        // hovering the divider but not dragging it (a drag returned early
        // above, via the `SidebarResized` match arm), so `self.app.handle`
        // above just ran with no cursor applied yet for this move — and
        // may have set its own, e.g. `examples/common/full_chrome_demo.rs`'s
        // `MouseMoved` arm, which sets `PointerShape::Default` for every
        // point that isn't a window edge, including the divider. Assert
        // the shell's own cursor last, so its chrome keeps the word over
        // the app's blanket default; a no-op whenever the divider isn't
        // active, leaving the app's choice alone.
        if divider_active {
            backend.set_cursor(PointerShape::Resize(ResizeEdge::East));
        }

        reaction
    }

    fn frame_tree(&self, _area: ()) -> crate::frame_tree::FrameTree {
        self.app.frame_tree()
    }

    fn take_injected_events(&mut self) -> Vec<UiEvent> {
        self.app.take_injected_events()
    }

    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        self.app.extra_tab_stops()
    }

    fn tick(&mut self, backend: &mut dyn Backend) -> Reaction {
        let mut reaction = self.app.tick(backend);
        // Timer-driven work (background poll completing, a queued command
        // finishing) can also want to land the app on a different panel —
        // poll the same hook `handle()` does so tick-driven switches aren't
        // a second, forgotten code path.
        let viewport = backend.viewport();
        let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        if self.apply_requested_panel(backend, area) && reaction == Reaction::Continue {
            reaction = Reaction::Redraw;
        }
        if self.apply_requested_bottom_panel_tab() && reaction == Reaction::Continue {
            reaction = Reaction::Redraw;
        }
        if self.apply_requested_shell_ops() && reaction == Reaction::Continue {
            reaction = Reaction::Redraw;
        }
        reaction
    }
}

/// The tabbed bottom panel a [`ShellAdapter`] docks under the main column:
/// the [`BottomPanel`] descriptor and its state, each tab's content, and
/// the layout the last frame painted, which clicks resolve against.
pub(crate) struct DockedBottomPanel {
    /// The panel descriptor the strip paints from.
    pub(crate) panel: BottomPanel,
    state: BottomPanelState,
    /// Every configured tab, whose content paints when it is active.
    contents: Vec<BottomPanelTab>,
    /// Panel height as a fraction of the viewport, for viewport-resize
    /// recalculation.
    pub(crate) height_fraction: f32,
    last_layout: Option<BottomPanelPrimitiveLayout>,
}

impl DockedBottomPanel {
    pub(crate) fn new(config: BottomPanelConfig) -> Self {
        Self {
            panel: BottomPanel::from_config(&config),
            state: BottomPanelState::default(),
            height_fraction: config.height_fraction,
            contents: config.tabs,
            last_layout: None,
        }
    }

    /// Paint the strip through the widget contract into `bounds`, then the
    /// active tab's content into the area below it.
    fn render(&mut self, backend: &mut dyn Backend, bounds: Rect) {
        let painted = crate::DrawsPrimitives::draw_dyn(backend, bounds, &self.panel, &())
            .downcast_ref::<BottomPanelPrimitiveLayout>()
            .cloned();
        let Some(painted) = painted else {
            self.last_layout = None;
            return;
        };
        let content = painted.content_bounds;
        self.last_layout = Some(painted);
        if content.width > 0.0 && content.height > 0.0 {
            if let Some(tab) = self
                .contents
                .iter()
                .find(|t| t.id == self.panel.active_tab_id)
            {
                tab.content.render(backend, content);
            }
        }
    }

    /// Resolve a left click at `position` against the last painted strip
    /// and apply what it asks for.
    fn click(&mut self, position: Point) -> Handled<BottomPanelEvent> {
        let Some(layout) = self.last_layout.as_ref() else {
            return Handled::Ignored;
        };
        let outcome = self.panel.click(&mut self.state, layout, position);
        if let Handled::Event(event) = &outcome {
            self.panel.apply(event);
        }
        outcome
    }
}

/// Extract the screen position from a `MouseDown` / `MouseUp` event, or
/// `None` for any other event variant.
///
/// Used to consult the backend's [`crate::modal_stack::ModalStack`] before
/// letting shell chrome (`ShellView::handle_event`) hit-test the same position.
fn mouse_event_position(event: &UiEvent) -> Option<Point> {
    match event {
        UiEvent::MouseDown { position, .. } => Some(*position),
        UiEvent::MouseUp { position, .. } => Some(*position),
        _ => None,
    }
}

/// Recover the bottom-panel `height_fraction` after a drag-resize.
///
/// `new_height` arrives in the backend's native units (cells for TUI, pixels
/// for GTK) from `ShellEvent::BottomPanelResized`; `viewport_height` is
/// in the same native units (from `Backend::viewport()`). Dividing yields the
/// proportion of the viewport the panel now occupies, clamped to `[0, 1]`.
///
/// Centralised so the in-line `handle()` branch and the regression test
/// stay in lockstep: a missed update here is what made the panel snap back
/// to the initial 30 % on the next `WindowResized`.
fn resized_to_fraction(new_height: f32, viewport_height: f32) -> f32 {
    let h = viewport_height.max(1.0);
    (new_height / h).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::app_shell::{PanelDefinition, ShellLayout};

    struct NoopApp;

    impl ShellApp for NoopApp {
        fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}

        fn handle(
            &mut self,
            _event: UiEvent,
            _backend: &mut dyn Backend,
            _ctx: &ShellContext,
        ) -> Reaction {
            Reaction::Continue
        }
    }

    /// The boxed host hands back the wrapped app, and forwards the app's
    /// own Tab stops.
    #[test]
    fn shell_app_logic_exposes_the_wrapped_app_and_its_tab_stops() {
        struct StopApp(u32);
        impl ShellApp for StopApp {
            fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}
            fn handle(
                &mut self,
                _event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                Reaction::Continue
            }
            fn extra_tab_stops(&self) -> Vec<(WidgetId, Rect)> {
                vec![(WidgetId::new("stop"), Rect::new(0.0, 0.0, 1.0, 1.0))]
            }
        }
        let mut host = shell_app_logic(
            StopApp(7),
            ShellConfig::new("t", Vec::<PanelDefinition>::new()),
        );
        assert_eq!(
            host.app_any().downcast_ref::<StopApp>().map(|a| a.0),
            Some(7)
        );
        host.app_any_mut().downcast_mut::<StopApp>().unwrap().0 = 9;
        assert_eq!(
            host.app_any().downcast_ref::<StopApp>().map(|a| a.0),
            Some(9)
        );
        let stops = AppLogic::extra_tab_stops(&*host, ());
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].0, WidgetId::new("stop"));
    }

    /// Requests an app queues through `take_requested_shell_ops` land on the
    /// rendered shell at the next tick, in order, and ask for a redraw.
    #[test]
    fn requested_shell_ops_apply_to_the_shell_on_tick() {
        struct OpApp(Vec<ShellRequest>);
        impl ShellApp for OpApp {
            fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}
            fn handle(
                &mut self,
                _event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                Reaction::Continue
            }
            fn take_requested_shell_ops(&mut self) -> Vec<ShellRequest> {
                std::mem::take(&mut self.0)
            }
        }
        let config =
            ShellConfig::new("t", Vec::<PanelDefinition>::new()).with_sidebar_visible(true);
        let mut adapter = build_shell_adapter(
            OpApp(vec![
                ShellRequest::SetSidebarVisible(false),
                ShellRequest::SetSidebarVisible(true),
                ShellRequest::ToggleSidebar,
            ]),
            config,
        );
        let mut backend = crate::testing::RecordingBackend::new();
        assert!(adapter.shell.sidebar_visible());
        assert_eq!(adapter.tick(&mut backend), Reaction::Redraw);
        assert!(
            !adapter.shell.sidebar_visible(),
            "hide, show, toggle ends hidden"
        );
        assert_eq!(adapter.tick(&mut backend), Reaction::Continue, "drained");
    }

    /// A queued [`ShellRequest`] applied after `self.app.handle` must not
    /// overwrite a `Reaction::Exit` the app returned for the same dispatch
    /// — the shell op is still applied (the request drains either way),
    /// but the reaction the app chose for closing stands. Mirrors
    /// [`requested_shell_ops_apply_to_the_shell_on_tick`]'s coverage of the
    /// `tick()` path, for `handle()`.
    #[test]
    fn requested_shell_ops_do_not_turn_handle_s_exit_back_into_a_redraw() {
        struct ExitsOnWindowCloseWithAQueuedOp(Vec<ShellRequest>);
        impl ShellApp for ExitsOnWindowCloseWithAQueuedOp {
            fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}
            fn handle(
                &mut self,
                event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                match event {
                    UiEvent::WindowClose => Reaction::Exit,
                    _ => Reaction::Continue,
                }
            }
            fn take_requested_shell_ops(&mut self) -> Vec<ShellRequest> {
                std::mem::take(&mut self.0)
            }
        }
        let config = ShellConfig::new("t", Vec::<PanelDefinition>::new());
        let mut adapter = build_shell_adapter(
            ExitsOnWindowCloseWithAQueuedOp(vec![ShellRequest::SetSidebarVisible(false)]),
            config,
        );
        let mut backend = crate::testing::RecordingBackend::new();
        assert_eq!(
            adapter.handle(UiEvent::WindowClose, &mut backend),
            Reaction::Exit,
            "a queued shell op must not clobber the app's own Exit"
        );
        assert!(
            !adapter.shell.sidebar_visible(),
            "the queued op still applies even though Exit wins the reaction"
        );
    }

    /// A shell-hosted app's own routed widgets reach the runtime: the
    /// adapter's frame tree is the app's.
    #[test]
    fn the_adapter_routes_the_app_s_own_frame_tree() {
        struct RoutedApp;

        impl ShellApp for RoutedApp {
            fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}

            fn handle(
                &mut self,
                _event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                Reaction::Continue
            }

            fn frame_tree(&self) -> crate::frame_tree::FrameTree {
                let mut tree = crate::frame_tree::FrameTree::new();
                let strip = crate::compose::workspace::Workspace::new(WidgetId::new("docs"));
                tree.push(strip.id, Rect::new(2.0, 3.0, 40.0, 1.0), Box::new(strip));
                tree
            }
        }

        let adapter = build_shell_adapter(RoutedApp, ShellConfig::new("t", Vec::new()));
        let tree = AppLogic::frame_tree(&adapter, ());
        let node = tree
            .find(&WidgetId::new("docs"))
            .expect("the app's widget is routed");
        assert_eq!(node.rect, Rect::new(2.0, 3.0, 40.0, 1.0));
        assert!(AppLogic::frame_tree(
            &build_shell_adapter(NoopApp, ShellConfig::new("t", Vec::new())),
            ()
        )
        .is_empty());
    }

    /// `title_bar_height_lh` must survive a start-hidden title bar.
    ///
    /// When the title bar starts hidden, `set_title_bar_visible(true)` must
    /// respect the configured height rather than fall back to the default.
    #[test]
    fn title_bar_height_lh_survives_start_hidden_then_shown() {
        let mut config = ShellConfig::new("t", Vec::new());
        config.has_title_bar = false;
        config.title_bar_height_lh = 1.0;

        let mut adapter = build_shell_adapter(NoopApp, config);
        assert!(!adapter.shell.title_bar_visible());

        adapter.shell.set_title_bar_visible(true);
        let layout = adapter
            .shell
            .shell_layout(Rect::new(0.0, 0.0, 80.0, 24.0), 1.0);
        let tb = layout.title_bar_bounds.expect("row now reserved");
        assert_eq!(
            tb.height, 1.0,
            "configured height (1.0 lh) must be honoured, not the 1.5 lh ShellView default"
        );
    }

    /// Companion case: `has_title_bar: true` consumers are unaffected —
    /// same height, visible from the first frame, no behaviour change.
    #[test]
    fn title_bar_height_lh_honoured_when_started_visible() {
        let mut config = ShellConfig::new("t", Vec::new());
        config.has_title_bar = true;
        config.title_bar_height_lh = 1.0;

        let adapter = build_shell_adapter(NoopApp, config);
        assert!(adapter.shell.title_bar_visible());

        let layout = adapter
            .shell
            .shell_layout(Rect::new(0.0, 0.0, 80.0, 24.0), 1.0);
        let tb = layout
            .title_bar_bounds
            .expect("row reserved from construction");
        assert_eq!(tb.height, 1.0);
    }

    /// A `ShellConfig` seeded sidebar-hidden must reach the built
    /// `ShellView` before the first render — no visible→hidden flicker.
    #[test]
    fn sidebar_visible_seeds_hidden_on_first_render() {
        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: WidgetId::new("panel:p"),
                icon: "P".to_string(),
                tooltip: "Panel".to_string(),
                title: "PANEL".to_string(),
            }],
        )
        .with_sidebar_visible(false);

        let adapter = build_shell_adapter(NoopApp, config);
        assert!(!adapter.shell.sidebar_visible());

        let layout = adapter
            .shell
            .shell_layout(Rect::new(0.0, 0.0, 80.0, 24.0), 1.0);
        assert!(
            layout.sidebar_content_bounds.is_none(),
            "first render must honour the seeded hidden state, not briefly show the sidebar"
        );
    }

    /// Companion case: the default (field unset) still starts visible —
    /// no behaviour change for existing consumers.
    #[test]
    fn sidebar_visible_defaults_to_shown() {
        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: WidgetId::new("panel:p"),
                icon: "P".to_string(),
                tooltip: "Panel".to_string(),
                title: "PANEL".to_string(),
            }],
        );

        let adapter = build_shell_adapter(NoopApp, config);
        assert!(adapter.shell.sidebar_visible());

        let layout = adapter
            .shell
            .shell_layout(Rect::new(0.0, 0.0, 80.0, 24.0), 1.0);
        assert!(layout.sidebar_content_bounds.is_some());
    }

    /// [`ShellAdapter::divider_resize_cursor_active`] — the decision half
    /// of the "resize cursor over the sidebar divider" behaviour
    /// `handle()` wires on every `MouseMoved` — is `true` exactly while
    /// hovering the divider or mid-drag, `false` everywhere else. Backs
    /// the macOS `NSTrackingArea`/`cursorUpdate:` fix (which needs a live
    /// AppKit window to exercise end-to-end) with a cross-backend,
    /// headless check of the one piece `Backend::set_cursor` itself
    /// can't observe without a spy.
    #[cfg(feature = "tui")]
    #[test]
    fn divider_resize_cursor_active_covers_hover_drag_and_miss() {
        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: WidgetId::new("panel:p"),
                icon: "P".to_string(),
                tooltip: "Panel".to_string(),
                title: "PANEL".to_string(),
            }],
        );
        let adapter = build_shell_adapter(NoopApp, config);
        let backend = crate::tui::backend::TuiBackend::new();
        let area = Rect::new(0.0, 0.0, 80.0, 24.0);
        let divider = adapter
            .shell
            .layout_for(&backend, area)
            .divider_bounds
            .expect("sidebar visible with one panel lays out a divider");
        let on_divider = Point::new(divider.x + divider.width / 2.0, divider.y + 1.0);
        let off_divider = Point::new(divider.x + divider.width + 5.0, divider.y + 1.0);

        assert!(
            adapter.divider_resize_cursor_active(&backend, area, on_divider, false),
            "hovering the divider itself must show the resize cursor"
        );
        assert!(
            !adapter.divider_resize_cursor_active(&backend, area, off_divider, false),
            "away from the divider, not dragging, must show the default arrow"
        );
        assert!(
            adapter.divider_resize_cursor_active(&backend, area, off_divider, true),
            "an in-progress drag must keep the resize cursor even once the pointer outruns \
             the divider's own, narrower hit rect"
        );
    }

    /// Full-`handle()` wiring (not just the `divider_resize_cursor_active`
    /// predicate above): a `MouseMoved` over the sidebar divider must
    /// reach [`Backend::set_cursor`] with [`PointerShape::Resize`], and a
    /// `MouseMoved` away from it must not touch the cursor at all. Uses
    /// [`crate::testing::RecordingBackend`] as the spy `Backend::set_cursor`
    /// itself doesn't otherwise let a test observe.
    #[test]
    fn handle_sets_resize_cursor_over_divider_and_leaves_it_alone_elsewhere() {
        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: WidgetId::new("panel:p"),
                icon: "P".to_string(),
                tooltip: "Panel".to_string(),
                title: "PANEL".to_string(),
            }],
        );
        let mut adapter = build_shell_adapter(NoopApp, config);
        let mut backend = crate::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 80.0, 24.0);
        let divider = adapter
            .shell
            .layout_for(&backend, area)
            .divider_bounds
            .expect("sidebar visible with one panel lays out a divider");
        let on_divider = Point::new(divider.x + divider.width / 2.0, divider.y + 1.0);
        let off_divider = Point::new(divider.x + divider.width + 5.0, divider.y + 1.0);

        adapter.handle(
            UiEvent::MouseMoved {
                position: on_divider,
                buttons: crate::event::ButtonMask::default(),
            },
            &mut backend,
        );
        assert_eq!(
            backend.cursor_calls,
            vec![PointerShape::Resize(ResizeEdge::East)],
            "hovering the divider must set the OS resize cursor exactly once — twice would \
             mean the hover-only path is paying for both the pre- and post-`app.handle` \
             apply sites instead of just the one it needs"
        );

        backend.cursor_calls.clear();
        adapter.handle(
            UiEvent::MouseMoved {
                position: off_divider,
                buttons: crate::event::ButtonMask::default(),
            },
            &mut backend,
        );
        assert_eq!(
            backend.cursor_calls,
            vec![PointerShape::Default],
            "leaving the divider must hand the arrow back exactly once"
        );

        backend.cursor_calls.clear();
        adapter.handle(
            UiEvent::MouseMoved {
                position: off_divider,
                buttons: crate::event::ButtonMask::default(),
            },
            &mut backend,
        );
        assert!(
            backend.cursor_calls.is_empty(),
            "a move that never touched the divider must not call `set_cursor` — \
             the shell has no opinion there and must leave the app's own choice alone"
        );
    }

    /// Covers the other apply site: a `MouseMoved` that arrives mid-drag
    /// (`ShellEvent::SidebarResized`) returns early via
    /// `notify_shell_event`, never reaching `self.app.handle` — so the
    /// resize cursor must come from the pre-`app.handle` apply site, not
    /// the post-`app.handle` one, and must be applied exactly once.
    #[test]
    fn handle_sets_resize_cursor_exactly_once_while_dragging_the_divider() {
        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: WidgetId::new("panel:p"),
                icon: "P".to_string(),
                tooltip: "Panel".to_string(),
                title: "PANEL".to_string(),
            }],
        );
        let mut adapter = build_shell_adapter(NoopApp, config);
        let mut backend = crate::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 80.0, 24.0);
        let divider = adapter
            .shell
            .layout_for(&backend, area)
            .divider_bounds
            .expect("sidebar visible with one panel lays out a divider");
        let on_divider = Point::new(divider.x + divider.width / 2.0, divider.y + 1.0);

        // Arm the drag directly against `ShellView::handle_event` — not through
        // `ShellAdapter::handle` — because the divider drag is
        // `ShellView`'s own state machine, and `ShellView::handle_event` reaches
        // the same `drag_offset` arming `ShellAdapter::handle` would,
        // without the adapter's surrounding modal/drag plumbing.
        adapter.shell.handle_event(
            &mut adapter.shell_state,
            &crate::event::mouse_down(
                MouseButton::Left,
                on_divider.x,
                on_divider.y,
                crate::Modifiers::default(),
            ),
            &backend,
            area,
        );
        assert!(
            backend.cursor_calls.is_empty(),
            "arming the drag is a MouseDown, not a MouseMoved — no cursor logic runs yet"
        );

        // Drag the pointer away from the divider's own hit rect while the
        // button stays down — `ShellView` reports `SidebarResized` for
        // this regardless of exact position, since the drag is already
        // in progress.
        adapter.handle(
            UiEvent::MouseMoved {
                position: Point::new(on_divider.x + 20.0, on_divider.y),
                buttons: crate::event::ButtonMask {
                    left: true,
                    ..Default::default()
                },
            },
            &mut backend,
        );
        assert_eq!(
            backend.cursor_calls,
            vec![PointerShape::Resize(ResizeEdge::East)],
            "an in-progress divider drag must show the resize cursor exactly once, from the \
             pre-`app.handle` apply site — the post-`app.handle` site must not also fire, \
             since `SidebarResized` returns before `self.app.handle` ever runs"
        );
    }

    /// The shell's own divider chrome must win the cursor back from an
    /// app that sets its own `PointerShape` on every `MouseMoved` — the
    /// shape `examples/common/full_chrome_demo.rs` takes (a window-edge
    /// resize cursor, `PointerShape::Default` everywhere else). Without
    /// this, that pattern would silently erase the divider's resize
    /// cursor the instant `ShellApp::handle` ran after it.
    #[test]
    fn handle_shell_divider_cursor_wins_over_an_app_that_sets_its_own_cursor() {
        struct SetsDefaultCursorOnEveryMove;

        impl ShellApp for SetsDefaultCursorOnEveryMove {
            fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}

            fn handle(
                &mut self,
                event: UiEvent,
                backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                if matches!(event, UiEvent::MouseMoved { .. }) {
                    backend.set_cursor(PointerShape::Default);
                }
                Reaction::Continue
            }
        }

        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: WidgetId::new("panel:p"),
                icon: "P".to_string(),
                tooltip: "Panel".to_string(),
                title: "PANEL".to_string(),
            }],
        );
        let mut adapter = build_shell_adapter(SetsDefaultCursorOnEveryMove, config);
        let mut backend = crate::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 80.0, 24.0);
        let divider = adapter
            .shell
            .layout_for(&backend, area)
            .divider_bounds
            .expect("sidebar visible with one panel lays out a divider");
        let on_divider = Point::new(divider.x + divider.width / 2.0, divider.y + 1.0);
        let off_divider = Point::new(divider.x + divider.width + 5.0, divider.y + 1.0);

        adapter.handle(
            UiEvent::MouseMoved {
                position: on_divider,
                buttons: crate::event::ButtonMask::default(),
            },
            &mut backend,
        );
        assert_eq!(
            backend.cursor_calls.last(),
            Some(&PointerShape::Resize(ResizeEdge::East)),
            "the shell's divider chrome must have the last word over the app's own \
             blanket Default, since the app has no idea the divider is there"
        );

        backend.cursor_calls.clear();
        adapter.handle(
            UiEvent::MouseMoved {
                position: off_divider,
                buttons: crate::event::ButtonMask::default(),
            },
            &mut backend,
        );
        assert_eq!(
            backend.cursor_calls,
            vec![PointerShape::Default, PointerShape::Default],
            "leaving the divider resets the arrow once, then the app's own choice stands"
        );
    }

    /// `ShellApp::setup_shell` fires once, right after `ShellApp::setup`,
    /// with a `ShellContext` already reaching the real `ShellView` — so a
    /// mutation made through `ctx.shell_mut()` lands before the very first
    /// `render()`, with no event dispatch needed first. Unlike the
    /// `sidebar_visible` tests above (a static `ShellConfig` seed), this
    /// decision is made by the app at `setup_shell` time, the way a real
    /// consumer would hide the sidebar based on live startup state (e.g. a
    /// file argument) that the static config can't see.
    #[test]
    fn setup_shell_reaches_the_app_shell_before_the_first_render() {
        struct HidesSidebarOnSetup;

        impl ShellApp for HidesSidebarOnSetup {
            fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}

            fn handle(
                &mut self,
                _event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                Reaction::Continue
            }

            fn setup_shell(&mut self, ctx: &ShellContext) {
                ctx.shell_mut().hide_sidebar();
            }
        }

        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: WidgetId::new("panel:p"),
                icon: "P".to_string(),
                tooltip: "Panel".to_string(),
                title: "PANEL".to_string(),
            }],
        );

        let mut adapter = build_shell_adapter(HidesSidebarOnSetup, config);
        assert!(
            adapter.shell.sidebar_visible(),
            "starts visible: the config did not seed it hidden"
        );

        let mut backend = crate::testing::RecordingBackend::with_viewport(
            crate::Viewport {
                width: 80.0,
                height: 24.0,
                scale: 1.0,
            },
            1.0,
            1.0,
        );
        AppLogic::setup(&mut adapter, &mut backend);

        assert!(
            !adapter.shell.sidebar_visible(),
            "setup_shell's ctx.shell_mut() mutation must land before the first render"
        );
        let layout = adapter
            .shell
            .shell_layout(Rect::new(0.0, 0.0, 80.0, 24.0), 1.0);
        assert!(
            layout.sidebar_content_bounds.is_none(),
            "frame 0 must honour the setup_shell mutation, not render one frame late"
        );
    }

    /// `ShellConfig::with_title_bar_min_px` reaches the built
    /// `ShellView` so a floor set on the config actually floors the
    /// resolved title-bar height, not just stores a field nobody reads.
    #[test]
    fn title_bar_min_px_reaches_the_built_app_shell() {
        let config = ShellConfig::new("t", Vec::new())
            .with_title_bar(1.5)
            .with_title_bar_min_px(34.0);

        let adapter = build_shell_adapter(NoopApp, config);
        // `line_height = 6.0` resolves `1.5 * 6.0 = 9.0`, well under the
        // 34.0 floor — the floor must win.
        let layout = adapter
            .shell
            .shell_layout(Rect::new(0.0, 0.0, 80.0, 24.0), 6.0);
        let tb = layout.title_bar_bounds.expect("row reserved");
        assert_eq!(tb.height, 34.0);
    }

    /// `ShellConfig::with_status_bar_height_px` reaches the built
    /// `ShellView` so a pixel height set on the config actually sizes the
    /// resolved status bar, not just stores a field nobody reads.
    #[test]
    fn status_bar_height_px_reaches_the_built_app_shell() {
        let config = ShellConfig::new("t", Vec::new())
            .with_status_bar()
            .with_status_bar_height_px(30.0);

        let adapter = build_shell_adapter(NoopApp, config);
        // `line_height = 6.0` would resolve to `6.0` via the one-line-height
        // fallback — the 30.0 px override must win instead.
        let layout = adapter
            .shell
            .shell_layout(Rect::new(0.0, 0.0, 80.0, 24.0), 6.0);
        let sb = layout.status_bar_bounds.expect("row reserved");
        assert_eq!(sb.height, 30.0);
    }

    /// A host's `Backend::set_style` override must reach the app-visible
    /// `ShellContext::layout` `setup_shell`/`handle` hand to a `ShellApp`,
    /// not just `ShellView::render`'s own painted chrome — otherwise the
    /// app's content rects and the app's own hit routing desync from what
    /// got drawn. `AppLogic::setup` is the canonical `ShellApp` entry
    /// point that builds this `ShellContext`, via
    /// `ShellAdapter::setup`'s `notify_shell_event`/`layout_for` call.
    #[test]
    fn set_style_override_reaches_setup_shell_ctx_layout() {
        struct CapturesStatusBarHeight {
            seen_height: RefCell<Option<f32>>,
        }

        impl ShellApp for CapturesStatusBarHeight {
            fn render_content(&self, _backend: &mut dyn Backend, _layout: &ShellLayout) {}

            fn handle(
                &mut self,
                _event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                Reaction::Continue
            }

            fn setup_shell(&mut self, ctx: &ShellContext) {
                *self.seen_height.borrow_mut() = ctx.layout.status_bar_bounds.map(|r| r.height);
            }
        }

        let config = ShellConfig::new("t", Vec::new()).with_status_bar();
        let mut adapter = build_shell_adapter(
            CapturesStatusBarHeight {
                seen_height: RefCell::new(None),
            },
            config,
        );

        let mut backend = crate::testing::RecordingBackend::with_viewport(
            crate::Viewport {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            },
            20.0,
            8.0,
        );
        backend.set_style(crate::Style::default().with_status_bar_height(40.0));

        AppLogic::setup(&mut adapter, &mut backend);

        assert_eq!(
            *adapter.app.seen_height.borrow(),
            Some(40.0),
            "ctx.layout seen by setup_shell must reflect the backend's set_style \
             override, the same 40.0px ShellView::render would paint, not the \
             Style::default() 22.0px ShellView::shell_layout alone would resolve"
        );
    }

    /// A `ShellConfig` with no explicit px override at all — matching the
    /// `appshell_demo` example — resolves to VS Code's own chrome
    /// dimensions (48px activity bar, 35px tab/title bar, 22px status bar)
    /// on a GUI backend (`line_height > 1.0`), with no app configuration
    /// beyond enabling the three bands and zero app-side pixel tuning.
    ///
    /// Drives `ShellView::render` (the paint path, through
    /// [`crate::testing::RecordingBackend`]) rather than the hit-test-only
    /// `ShellView::shell_layout`, so this pins the dimensions a GUI backend
    /// actually paints, not just what a caller without a `Backend` in hand
    /// would compute.
    #[test]
    fn default_shell_config_measures_vs_code_chrome_px_on_a_gui_backend() {
        let config = ShellConfig::new("t", Vec::new())
            .with_title_bar(1.0)
            .with_status_bar();

        let adapter = build_shell_adapter(NoopApp, config);
        // A GUI-sized line height (20px) where a naive line-height-derived
        // title bar (`1.0 * 20.0 = 20.0`) would fall well short of the 35px
        // floor, proving the px default — not a lucky line-height
        // coincidence — is what produces 35.0.
        let mut backend = crate::testing::RecordingBackend::with_viewport(
            crate::Viewport {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            },
            20.0,
            8.0,
        );
        let layout = adapter.shell.render(
            &adapter.shell_state,
            &mut backend,
            Rect::new(0.0, 0.0, 800.0, 600.0),
        );

        assert_eq!(layout.activity_bar_bounds.width, 48.0);
        let tb = layout.title_bar_bounds.expect("title bar row reserved");
        assert_eq!(tb.height, 35.0);
        let sb = layout.status_bar_bounds.expect("status bar row reserved");
        assert_eq!(sb.height, 22.0);
    }

    /// `ShellConfig::with_panel_icon` overrides are applied to the underlying
    /// `ShellView` for both top panels and bottom items.
    #[test]
    fn build_shell_adapter_replays_panel_icon_overrides() {
        use crate::compose::app_shell::PanelDefinition;
        use crate::types::Icon;

        let panel_id = WidgetId::new("panel:explorer");
        let bottom_id = WidgetId::new("panel:settings");
        let config = ShellConfig::new(
            "t",
            vec![PanelDefinition {
                id: panel_id.clone(),
                icon: "X".to_string(),
                tooltip: "Explorer".to_string(),
                title: "EXPLORER".to_string(),
            }],
        )
        .with_bottom_items(vec![PanelDefinition {
            id: bottom_id.clone(),
            icon: "Y".to_string(),
            tooltip: "Settings".to_string(),
            title: "SETTINGS".to_string(),
        }])
        .with_panel_icon(panel_id, Icon::new("\u{f07c}", "\u{25c6}"))
        .with_panel_icon(bottom_id, Icon::new("\u{f013}", "\u{25a0}"));

        let adapter = build_shell_adapter(NoopApp, config);
        let bar = adapter.shell.build_activity_bar();
        assert_eq!(
            bar.top_items[0].icon,
            Icon::new("\u{f07c}", "\u{25c6}"),
            "top-panel override must reach the built ShellView, not just ShellConfig"
        );
        assert_eq!(
            bar.bottom_items[0].icon,
            Icon::new("\u{f013}", "\u{25a0}"),
            "bottom-item override must reach the built ShellView too (#683 parity)"
        );
    }

    /// `ShellConfig::bottom_bands` reaches the built `ShellView` —
    /// before this call was added to `build_shell_adapter`, a
    /// `ShellApp`-based consumer had no path to the new N-band layout at
    /// all (only a direct `ShellView::with_bottom_bands` chain, i.e.
    /// quadraui's own tests/examples).
    #[test]
    fn build_shell_adapter_replays_bottom_bands() {
        use crate::compose::app_shell::BottomBand;

        let band_id = WidgetId::new("band:qf");
        let config = ShellConfig::new("t", Vec::new())
            .with_bottom_bands(vec![BottomBand::new(band_id.clone(), 3.0)]);

        let adapter = build_shell_adapter(NoopApp, config);
        assert_eq!(adapter.shell.bottom_bands().len(), 1);
        assert_eq!(adapter.shell.bottom_bands()[0].id, band_id);
        assert_eq!(adapter.shell.bottom_bands()[0].height_lh, 3.0);
    }

    #[test]
    fn resized_to_fraction_recovers_proportion() {
        // Drag the panel to 18 cells in a 60-cell viewport → 30 %.
        assert!((resized_to_fraction(18.0, 60.0) - 0.30).abs() < 1e-5);
        // Drag to 36 cells in the same viewport → 60 %.
        assert!((resized_to_fraction(36.0, 60.0) - 0.60).abs() < 1e-5);
    }

    #[test]
    fn resized_to_fraction_clamps_negative_to_zero() {
        // Negative heights would otherwise propagate a bogus fraction
        // into the next viewport recalc.
        assert_eq!(resized_to_fraction(-5.0, 60.0), 0.0);
    }

    #[test]
    fn resized_to_fraction_clamps_over_full_viewport_to_one() {
        // If the drag math overshoots the viewport, cap at 100 %.
        assert_eq!(resized_to_fraction(120.0, 60.0), 1.0);
    }

    #[test]
    fn resized_to_fraction_handles_zero_viewport_safely() {
        // A zero-height viewport (pre-init / minimised) must not divide
        // by zero — the clamp keeps the output finite.
        let f = resized_to_fraction(10.0, 0.0);
        assert!(f.is_finite());
    }

    /// Regression for the bug: dragging the panel to a new height must
    /// update `height_fraction` so a subsequent `WindowResized` reuses
    /// the dragged proportion instead of snapping back to the initial
    /// 30 %. This exercises the same arithmetic the `handle()` branch
    /// uses for `ShellEvent::BottomPanelResized`.
    #[test]
    fn drag_then_window_resize_preserves_user_intent() {
        // Initial state: viewport 100 cells tall, fraction 0.30
        // → panel 30 cells.
        let mut height_fraction = 0.30_f32;
        let viewport_h_initial = 100.0_f32;
        let initial_panel = viewport_h_initial * height_fraction;
        assert!((initial_panel - 30.0).abs() < 1e-4);

        // User drags to 60 cells. The adapter updates the fraction.
        let dragged_native = 60.0_f32;
        height_fraction = resized_to_fraction(dragged_native, viewport_h_initial);
        assert!((height_fraction - 0.60).abs() < 1e-5);

        // Window then resizes to 50 cells tall. The adapter recalculates
        // panel height from the (now-updated) fraction: 50 * 0.6 = 30 cells.
        let viewport_h_resized = 50.0_f32;
        let recalculated_panel = viewport_h_resized * height_fraction;
        assert!(
            (recalculated_panel - 30.0).abs() < 1e-4,
            "post-resize panel height ({}) should reflect dragged proportion (0.60), \
             not initial 0.30 (which would give {})",
            recalculated_panel,
            viewport_h_resized * 0.30,
        );
    }

    /// On TUI (no native window, so no `RunConfig`-driven OS title),
    /// `ShellConfig::title` must appear in the title-bar band by default
    /// when the app's own `render_content` leaves that band unpainted —
    /// otherwise the configured title is silently inert on this backend.
    #[cfg(feature = "tui")]
    #[test]
    fn default_title_paints_into_the_title_bar_band_on_tui() {
        let config =
            ShellConfig::new("my-title", Vec::<PanelDefinition>::new()).with_title_bar(1.0);
        let mut driver = crate::tui::testing::driver_with_shell(NoopApp, config, 60, 8);
        driver.render();
        assert!(
            driver.screen_contains("my-title"),
            "has_title_bar with no titleBarView/render_content content must still show \
             the configured title on a backend with no native window"
        );
    }

    /// An app that paints its own content into the title bar band (a
    /// real `titleBarView`/`render_content` override) still wins over the
    /// default title text — the default never bleeds through once the app
    /// has opted to draw there itself.
    #[cfg(feature = "tui")]
    #[test]
    fn app_painted_title_bar_content_overrides_the_default_title_text() {
        struct CustomTitleBarApp;
        impl ShellApp for CustomTitleBarApp {
            fn render_content(&self, backend: &mut dyn Backend, layout: &ShellLayout) {
                let Some(tb) = layout.title_bar_bounds else {
                    return;
                };
                let bar = StatusBar {
                    id: WidgetId::new("custom-title-bar"),
                    left_segments: vec![StatusBarSegment {
                        text: "CUSTOM".into(),
                        fg: crate::types::Color::rgb(255, 255, 255),
                        bg: crate::types::Color::rgb(0, 0, 0),
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: Vec::new(),
                };
                crate::DrawsPrimitives::draw_dyn(backend, tb, &bar, &());
            }
            fn handle(
                &mut self,
                _event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                Reaction::Continue
            }
        }

        let config =
            ShellConfig::new("ignored-title", Vec::<PanelDefinition>::new()).with_title_bar(1.0);
        let mut driver = crate::tui::testing::driver_with_shell(CustomTitleBarApp, config, 60, 8);
        driver.render();
        assert!(driver.screen_contains("CUSTOM"));
        assert!(!driver.screen_contains("ignored-title"));
    }

    /// An app whose title-bar content only covers *part* of the band (a
    /// narrow left-aligned label, leaving the rest of the row blank) still
    /// suppresses the default title text once it reports
    /// `ShellApp::paints_title_bar() == true` — the default paint must not
    /// run at all, rather than relying on the app's own paint happening to
    /// cover every cell it occupies.
    #[cfg(feature = "tui")]
    #[test]
    fn narrow_title_bar_content_that_opts_out_suppresses_the_default_title() {
        struct NarrowTitleBarApp;
        impl ShellApp for NarrowTitleBarApp {
            fn render_content(&self, backend: &mut dyn Backend, layout: &ShellLayout) {
                let Some(tb) = layout.title_bar_bounds else {
                    return;
                };
                // Only wide enough for "ab" — far short of the full band,
                // unlike `CustomTitleBarApp`'s full-width `StatusBar` above.
                let narrow = Rect::new(tb.x, tb.y, 2.0, tb.height);
                let bar = StatusBar {
                    id: WidgetId::new("narrow-title-bar"),
                    left_segments: vec![StatusBarSegment {
                        text: "ab".into(),
                        fg: crate::types::Color::rgb(255, 255, 255),
                        bg: crate::types::Color::rgb(0, 0, 0),
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: Vec::new(),
                };
                crate::DrawsPrimitives::draw_dyn(backend, narrow, &bar, &());
            }
            fn paints_title_bar(&self) -> bool {
                true
            }
            fn handle(
                &mut self,
                _event: UiEvent,
                _backend: &mut dyn Backend,
                _ctx: &ShellContext,
            ) -> Reaction {
                Reaction::Continue
            }
        }

        let config =
            ShellConfig::new("ignored-title", Vec::<PanelDefinition>::new()).with_title_bar(1.0);
        let mut driver = crate::tui::testing::driver_with_shell(NarrowTitleBarApp, config, 60, 8);
        driver.render();
        assert!(driver.screen_contains("ab"));
        assert!(!driver.screen_contains("ignored-title"));
    }
}
