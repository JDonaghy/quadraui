//! `Ribbon` — a [`TabBar`] stacked over a per-tab [`Toolbar`], the
//! Office-style "tab strip above a command strip" chrome shape, composed
//! entirely from the two existing primitives.
//!
//! # Shape
//!
//! [`Ribbon::toolbars`] is index-aligned with [`TabBar::tabs`]: whichever
//! tab the tab strip resolves as active picks the only toolbar painted
//! and routed this frame. The resolution is the tab strip's own —
//! [`TabBar::resolved_active`], the tab bar's last activation
//! ([`RibbonState::tab_bar`], a [`crate::behaviour::row_window::HostLatch`])
//! against the descriptor's `is_active`, the descriptor's otherwise — so
//! a host that never echoes [`crate::primitives::tab_bar::TabBarEvent::TabActivated`]
//! back into [`crate::primitives::tab_bar::TabItem::is_active`] still sees
//! the tab strip and toolbar switch. An out-of-range or missing entry
//! still reserves the toolbar's row — nothing paints there, but the tab
//! strip doesn't shift height as the active tab changes.
//!
//! # Widget contract
//!
//! [`Primitive::layout`] resolves the active tab against this ribbon's
//! own [`RibbonState`] (read from the runtime's per-thread store, keyed
//! by [`Ribbon::id`]) before stacking the two rows with
//! [`crate::layout::stack::stack_rects`] (one native-unit row each: one
//! cell on TUI, [`crate::primitive::LayoutCtx::line_height`] on a pixel
//! surface), then resolves each child's own [`Primitive::layout`] inside
//! its row — the tab strip laid out as [`TabBar::live`] already marks it.
//! [`Primitive::paint`]/[`Primitive::paint_cells`] paint each child
//! through its own painter, handing each its own sub-state out of this
//! ribbon's [`RibbonState`] (the same sub-state swap
//! [`crate::compose::sidebar::Sidebar`]'s own view does) and re-addressing
//! ambient hover/press from the ribbon's id to the child's with
//! [`crate::PaintEnv::child_interaction`] — no backend code of the
//! ribbon's own.
//!
//! [`Interactive::handle`] routes a pointer gesture to whichever row it
//! landed in (translating a toolbar gesture's `local` up by the tab
//! strip's height first), sending the other row a synthetic `Leave` when
//! the pointer moves out of it so a stale hover highlight never lingers
//! on one row while the pointer sits on the other. Keyboard focus is the
//! tab strip's alone ([`Interactive::focus`] delegates to it); the active
//! toolbar is pointer-only, the same host-driven
//! [`crate::primitives::toolbar::Toolbar::focused_index`] story
//! [`crate::primitives::sidebar_panel::SidebarPanel`]'s header toolbar
//! already has.
//!
//! Both children stay apps' own data: a click reports
//! [`RibbonAction::TabBar`]/[`RibbonAction::Toolbar`], tagged with the
//! reporting child's own id, which [`WidgetAction::into_ui_event`] turns
//! into the plain [`crate::UiEvent::TabBar`]/[`crate::UiEvent::Toolbar`]
//! a host already knows how to apply — switching the active tab or
//! dispatching a toolbar action is the app's job, same as a standalone
//! `TabBar`/`Toolbar` would ask for.

use crate::a11y::{A11yChild, A11yInfo, A11yPrimitive};
use crate::event::{Point, Rect};
use crate::interactive::{
    EventCx, FocusSpec, Interactive, PointerKind, RoutedEvent, SubTarget, WidgetAction,
};
use crate::layout::stack::{stack_rects, StackChild, StackStyle};
use crate::paint_surface::PaintSurface;
use crate::primitive::{LayoutCtx, PaintEnv, Primitive, Units};
use crate::primitives::multi_section_view::SectionSize;
use crate::primitives::tab_bar::{TabBar, TabBarEvent, TabBarPrimitiveLayout, TabBarState};
use crate::primitives::toolbar::{Toolbar, ToolbarEvent, ToolbarPrimitiveLayout, ToolbarState};
use crate::types::WidgetId;
#[cfg(feature = "tui")]
use crate::CellSurface;
use crate::{Handled, NaturalSize};

// ── Data model ───────────────────────────────────────────────────────────────

/// A [`TabBar`] stacked over a per-tab [`Toolbar`] — see the module doc.
///
/// # Examples
///
/// ```
/// use quadraui::primitive::{LayoutCtx, Primitive};
/// use quadraui::{Rect, Ribbon, TabBar, TabItem, Toolbar, WidgetId};
///
/// let tab_bar = TabBar {
///     id: WidgetId::new("ribbon:tabs"),
///     tabs: vec![TabItem {
///         label: "Home".into(),
///         is_active: true,
///         ..Default::default()
///     }],
///     ..Default::default()
/// };
/// let ribbon = Ribbon::new(
///     WidgetId::new("ribbon"),
///     tab_bar,
///     vec![Toolbar::new(WidgetId::new("ribbon:home:toolbar"))],
/// );
///
/// let layout = ribbon.layout(&LayoutCtx::new(1.0, 1.0, false), Rect::new(0.0, 0.0, 40.0, 10.0));
/// assert_eq!(layout.tab_bar_bounds.height, 1.0);
/// assert_eq!(layout.toolbar_bounds.height, 1.0);
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Ribbon {
    pub id: WidgetId,
    /// The tab strip. Whichever tab is `is_active` picks
    /// [`Self::active_toolbar`].
    pub tab_bar: TabBar,
    /// Per-tab toolbar, index-aligned with [`TabBar::tabs`]. A tab with
    /// no entry (vector shorter than `tabs`) shows an empty toolbar row.
    #[serde(default)]
    pub toolbars: Vec<Toolbar>,
}

impl Ribbon {
    /// A ribbon over `tab_bar`, with `toolbars` index-aligned to its tabs.
    pub fn new(id: WidgetId, tab_bar: TabBar, toolbars: Vec<Toolbar>) -> Self {
        Self {
            id,
            tab_bar,
            toolbars,
        }
    }

    /// Index of the active tab the descriptor marks — the first
    /// [`crate::primitives::tab_bar::TabItem::is_active`]. This is the
    /// tab a host that always echoes
    /// [`crate::primitives::tab_bar::TabBarEvent::TabActivated`] back
    /// into the descriptor sees; see [`Self::resolved_active_tab_index`]
    /// for the index this ribbon actually paints and routes against,
    /// which still tracks an activation the host hasn't echoed yet.
    pub fn active_tab_index(&self) -> Option<usize> {
        self.tab_bar.tabs.iter().position(|t| t.is_active)
    }

    /// The toolbar for [`Self::active_tab_index`], if the tab has one.
    pub fn active_toolbar(&self) -> Option<&Toolbar> {
        self.active_tab_index().and_then(|i| self.toolbars.get(i))
    }

    /// The active tab index this ribbon paints and routes against this
    /// frame: the tab strip's own last activation (`state.tab_bar`, a
    /// [`crate::behaviour::row_window::HostLatch`]) against the
    /// descriptor's [`Self::active_tab_index`], the descriptor's
    /// otherwise — see [`TabBar::resolved_active`]. `state` is `None`
    /// for a ribbon that has never received an event.
    fn resolved_active_tab_index(&self, state: Option<&RibbonState>) -> Option<usize> {
        self.tab_bar.resolved_active(state.map(|s| &s.tab_bar))
    }

    /// The toolbar at `index`, if there is one — the toolbar
    /// [`Self::resolved_active_tab_index`] picks.
    fn toolbar_at(&self, index: Option<usize>) -> Option<&Toolbar> {
        index.and_then(|i| self.toolbars.get(i))
    }

    /// `env` with the tab strip's own [`TabBarState`] (out of this
    /// ribbon's own [`RibbonState`]) in place of the ribbon's — the same
    /// sub-state swap [`crate::compose::sidebar::Sidebar`]'s own view
    /// does for its descriptor.
    fn tab_bar_env<'a>(&self, env: &PaintEnv<'a>) -> PaintEnv<'a> {
        let state = env
            .widget_state_as::<RibbonState>()
            .map(|s| &s.tab_bar as &dyn std::any::Any);
        env.with_widget_state(state)
    }

    /// `env` with the active toolbar's own [`ToolbarState`] in place of
    /// the ribbon's — see [`Self::tab_bar_env`].
    fn toolbar_env<'a>(&self, env: &PaintEnv<'a>) -> PaintEnv<'a> {
        let state = env
            .widget_state_as::<RibbonState>()
            .map(|s| &s.toolbar as &dyn std::any::Any);
        env.with_widget_state(state)
    }

    /// One native-unit row: a cell on TUI, [`LayoutCtx::line_height`] on
    /// a pixel surface — the height both the tab strip and the toolbar
    /// row reserve.
    fn row_height(ctx: &LayoutCtx) -> f32 {
        match ctx.units() {
            Units::Cells => 1.0,
            Units::Pixels => ctx.line_height,
        }
    }
}

// ── Layout ───────────────────────────────────────────────────────────────────

/// [`Primitive::Layout`] for [`Ribbon`]: the two rows' bounds (absolute,
/// in the frame [`Primitive::layout`] was called with) plus each child's
/// own resolved layout.
#[derive(Debug, Clone, PartialEq)]
pub struct RibbonLayout {
    /// Absolute area [`Primitive::layout`] was called with.
    pub area: Rect,
    /// Bounds of the tab strip row.
    pub tab_bar_bounds: Rect,
    /// Bounds of the toolbar row — reserved even when
    /// [`Self::active_tab_index`] has no toolbar.
    pub toolbar_bounds: Rect,
    /// The tab strip's own resolved layout, laid out as
    /// [`TabBar::live`] already marks [`Self::active_tab_index`] active.
    pub tab_bar: TabBarPrimitiveLayout,
    /// The active toolbar's own resolved layout, when there is one.
    pub toolbar: Option<ToolbarPrimitiveLayout>,
    /// The active tab index this frame resolved to — see
    /// [`Ribbon::resolved_active_tab_index`]. [`Self::toolbar`] is
    /// [`Ribbon::toolbars`] at this index, when in range.
    pub active_tab_index: Option<usize>,
}

impl Primitive for Ribbon {
    type Layout = RibbonLayout;
    type Event = RibbonAction;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// Resolves the active tab against this ribbon's own [`RibbonState`]
    /// (read from the runtime's per-thread store, keyed by [`Ribbon::id`]
    /// — see [`Self::resolved_active_tab_index`]), stacks the tab strip
    /// over the toolbar row with [`stack_rects`], then resolves each
    /// child's own [`Primitive::layout`] inside its row — the tab strip
    /// laid out as [`TabBar::live`] already marks active.
    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> Self::Layout {
        let row = Self::row_height(ctx);
        let children = [
            StackChild {
                size: SectionSize::Content,
                min: None,
                max: None,
            },
            StackChild {
                size: SectionSize::Content,
                min: None,
                max: None,
            },
        ];
        let rects = stack_rects(
            rect,
            &children,
            StackStyle::default(),
            false,
            ctx.char_width,
            ctx.line_height,
            &mut |_| NaturalSize::new(None, Some(row)),
        );
        let tab_bar_bounds = rects[0];
        let toolbar_bounds = rects[1];

        let (active_tab_index, tab_bar_live) =
            crate::widget_state::with_widget_state_ref(Some(&self.id), |state| {
                let state = state.and_then(|s| s.downcast_ref::<RibbonState>());
                (
                    self.resolved_active_tab_index(state),
                    self.tab_bar.live(state.map(|s| &s.tab_bar)).into_owned(),
                )
            });

        let tab_bar = Primitive::layout(&tab_bar_live, ctx, tab_bar_bounds);
        let toolbar = self
            .toolbar_at(active_tab_index)
            .map(|bar| Primitive::layout(bar, ctx, toolbar_bounds));
        RibbonLayout {
            area: rect,
            tab_bar_bounds,
            toolbar_bounds,
            tab_bar,
            toolbar,
            active_tab_index,
        }
    }

    /// Each child through its own pixel painter, handed its own
    /// sub-state out of this ribbon's [`RibbonState`] (see
    /// [`Self::tab_bar_env`]/[`Self::toolbar_env`]) with ambient
    /// hover/press re-addressed from this ribbon's id to the child's own.
    fn paint(&self, layout: &Self::Layout, surface: &mut dyn PaintSurface, env: &PaintEnv) {
        let tab_bar_interaction = env.child_interaction(&self.id, &self.tab_bar.id);
        Primitive::paint(
            &self.tab_bar,
            &layout.tab_bar,
            surface,
            &self.tab_bar_env(env).with_interaction(&tab_bar_interaction),
        );
        if let (Some(toolbar), Some(toolbar_layout)) =
            (self.toolbar_at(layout.active_tab_index), &layout.toolbar)
        {
            let toolbar_interaction = env.child_interaction(&self.id, &toolbar.id);
            Primitive::paint(
                toolbar,
                toolbar_layout,
                surface,
                &self.toolbar_env(env).with_interaction(&toolbar_interaction),
            );
        }
    }

    /// Each child through its own cell painter — see [`Self::paint`].
    #[cfg(feature = "tui")]
    fn paint_cells(&self, layout: &Self::Layout, cells: &mut dyn CellSurface, env: &PaintEnv) {
        let tab_bar_interaction = env.child_interaction(&self.id, &self.tab_bar.id);
        Primitive::paint_cells(
            &self.tab_bar,
            &layout.tab_bar,
            cells,
            &self.tab_bar_env(env).with_interaction(&tab_bar_interaction),
        );
        if let (Some(toolbar), Some(toolbar_layout)) =
            (self.toolbar_at(layout.active_tab_index), &layout.toolbar)
        {
            let toolbar_interaction = env.child_interaction(&self.id, &toolbar.id);
            Primitive::paint_cells(
                toolbar,
                toolbar_layout,
                cells,
                &self.toolbar_env(env).with_interaction(&toolbar_interaction),
            );
        }
    }
}

impl A11yPrimitive for Ribbon {
    fn a11y_info(&self) -> A11yInfo {
        self.tab_bar.a11y_info()
    }

    /// The tab strip's own children, plus one node for the active
    /// toolbar (when there is one) wrapping its own children.
    fn a11y_children(&self) -> Vec<A11yChild> {
        let mut children = self.tab_bar.a11y_children();
        if let Some(toolbar) = self.active_toolbar() {
            children.push(
                A11yChild::new("toolbar", toolbar.a11y_info())
                    .with_children(toolbar.a11y_children()),
            );
        }
        children
    }
}

// ── Interactive ──────────────────────────────────────────────────────────────

/// [`Interactive::State`] for [`Ribbon`]: the tab strip's own state plus
/// the currently-visible toolbar's.
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RibbonState {
    /// The tab strip's interaction state.
    pub tab_bar: TabBarState,
    /// The active toolbar's interaction state.
    pub toolbar: ToolbarState,
}

/// [`Interactive::Action`] for [`Ribbon`]: an event one of the two
/// children produced, tagged with that child's own id.
// No `Eq`: `TabBarEvent` no longer derives it (its `ContextMenuRequested`
// carries an `f32` position).
#[derive(Debug, Clone, PartialEq)]
pub enum RibbonAction {
    /// The tab strip reported `event`.
    TabBar { id: WidgetId, event: TabBarEvent },
    /// The active toolbar reported `event`.
    Toolbar { id: WidgetId, event: ToolbarEvent },
}

/// Rides [`crate::UiEvent::TabBar`]/[`crate::UiEvent::Toolbar`] under the
/// reporting child's own id — the same channel a host routing a
/// standalone [`TabBar`]/[`Toolbar`] already handles.
impl WidgetAction for RibbonAction {
    fn into_ui_event(self, _id: WidgetId) -> crate::UiEvent {
        match self {
            RibbonAction::TabBar { id, event } => crate::UiEvent::TabBar(id, event),
            RibbonAction::Toolbar { id, event } => crate::UiEvent::Toolbar(id, event),
        }
    }
}

/// Which row ribbon-local `local` falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    TabBar,
    Toolbar,
    Neither,
}

fn row_at(layout: &RibbonLayout, local: Point) -> Row {
    if local.x < 0.0 || local.y < 0.0 {
        return Row::Neither;
    }
    let tab_bar_h = layout.tab_bar_bounds.height;
    if local.y < tab_bar_h {
        Row::TabBar
    } else if local.y < tab_bar_h + layout.toolbar_bounds.height {
        Row::Toolbar
    } else {
        Row::Neither
    }
}

/// `event` with its `local`/`Wheel` position's `y` shifted by `dy` —
/// translating a pointer gesture from ribbon-local into the active
/// toolbar's own local space (its row starts `dy` below the ribbon's
/// origin). Every other event kind carries no position, so it is
/// returned unchanged.
fn shift_local(event: &RoutedEvent, dy: f32) -> RoutedEvent {
    match event {
        RoutedEvent::Pointer {
            kind,
            sub,
            local,
            mods,
        } => RoutedEvent::Pointer {
            kind: *kind,
            sub: *sub,
            local: Point::new(local.x, local.y - dy),
            mods: *mods,
        },
        RoutedEvent::Wheel {
            dx,
            dy: wheel_dy,
            local,
            mods,
        } => RoutedEvent::Wheel {
            dx: *dx,
            dy: *wheel_dy,
            local: Point::new(local.x, local.y - dy),
            mods: *mods,
        },
        other => other.clone(),
    }
}

/// A synthetic [`PointerKind::Leave`] at `event`'s own position/modifiers
/// — sent to whichever row the pointer is no longer over, so a stale
/// hover highlight never lingers there. `None` for an event with no
/// position of its own (nothing to leave from).
fn leave_at(event: &RoutedEvent) -> Option<RoutedEvent> {
    match event {
        RoutedEvent::Pointer {
            sub, local, mods, ..
        } => Some(RoutedEvent::Pointer {
            kind: PointerKind::Leave,
            sub: *sub,
            local: *local,
            mods: *mods,
        }),
        _ => None,
    }
}

impl Interactive for Ribbon {
    type State = RibbonState;
    type Action = RibbonAction;

    /// The tab strip's own focus — the active toolbar is pointer-only,
    /// the same host-driven `focused_index` story a `SidebarPanel`
    /// header toolbar already has.
    fn focus(&self) -> FocusSpec {
        Interactive::focus(&self.tab_bar)
    }

    /// The tab strip's own sub-parts (already ribbon-local, since it
    /// shares the ribbon's origin), plus the active toolbar's, shifted
    /// down by the tab strip's height.
    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, SubTarget)> {
        let mut regions = Interactive::sub_regions(&self.tab_bar, &layout.tab_bar);
        if let (Some(toolbar), Some(toolbar_layout)) =
            (self.toolbar_at(layout.active_tab_index), &layout.toolbar)
        {
            let dy = layout.tab_bar_bounds.height;
            regions.extend(
                Interactive::sub_regions(toolbar, toolbar_layout)
                    .into_iter()
                    .map(|(mut r, sub)| {
                        r.y += dy;
                        (r, sub)
                    }),
            );
        }
        regions
    }

    /// Routes a pointer gesture to whichever row it landed in (the
    /// toolbar's own gesture translated into its local space first),
    /// sending the other row a synthetic [`PointerKind::Leave`] first so
    /// its hover clears. A key goes to the tab strip alone — see
    /// [`Self::focus`].
    fn handle(
        &self,
        state: &mut RibbonState,
        event: &RoutedEvent,
        layout: &Self::Layout,
        cx: &mut EventCx,
    ) -> Handled<RibbonAction> {
        let local = match event {
            RoutedEvent::Pointer { local, .. } | RoutedEvent::Wheel { local, .. } => Some(*local),
            _ => None,
        };
        let Some(local) = local else {
            return match event {
                RoutedEvent::Key(_) => Interactive::handle(
                    &self.tab_bar,
                    &mut state.tab_bar,
                    event,
                    &layout.tab_bar,
                    cx,
                )
                .map(|event| RibbonAction::TabBar {
                    id: self.tab_bar.id,
                    event,
                }),
                _ => Handled::Ignored,
            };
        };

        let row = row_at(layout, local);
        if row != Row::TabBar {
            if let Some(leave) = leave_at(event) {
                let _ = Interactive::handle(
                    &self.tab_bar,
                    &mut state.tab_bar,
                    &leave,
                    &layout.tab_bar,
                    cx,
                );
            }
        }
        if row != Row::Toolbar {
            if let (Some(toolbar), Some(toolbar_layout)) =
                (self.toolbar_at(layout.active_tab_index), &layout.toolbar)
            {
                if let Some(leave) = leave_at(event) {
                    let _ = Interactive::handle(
                        toolbar,
                        &mut state.toolbar,
                        &leave,
                        toolbar_layout,
                        cx,
                    );
                }
            }
        }

        match row {
            Row::TabBar => Interactive::handle(
                &self.tab_bar,
                &mut state.tab_bar,
                event,
                &layout.tab_bar,
                cx,
            )
            .map(|event| RibbonAction::TabBar {
                id: self.tab_bar.id,
                event,
            }),
            Row::Toolbar => {
                let (Some(toolbar), Some(toolbar_layout)) =
                    (self.toolbar_at(layout.active_tab_index), &layout.toolbar)
                else {
                    return Handled::Ignored;
                };
                let translated = shift_local(event, layout.tab_bar_bounds.height);
                Interactive::handle(toolbar, &mut state.toolbar, &translated, toolbar_layout, cx)
                    .map(|event| RibbonAction::Toolbar {
                        id: toolbar.id,
                        event,
                    })
            }
            Row::Neither => Handled::Ignored,
        }
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::MouseButton;
    use crate::interactive::EventHost;
    use crate::primitives::tab_bar::TabItem;
    use crate::primitives::toolbar::ToolbarButton;
    use crate::{Modifiers, PointerShape};

    fn tab(label: &str, active: bool) -> TabItem {
        TabItem {
            label: label.into(),
            is_active: active,
            ..Default::default()
        }
    }

    fn action(id: &str, label: &str) -> ToolbarButton {
        ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: label.into(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        }
    }

    fn ribbon() -> Ribbon {
        Ribbon::new(
            WidgetId::new("ribbon"),
            TabBar {
                id: WidgetId::new("ribbon:tabs"),
                tabs: vec![tab("Home", true), tab("Insert", false)],
                ..Default::default()
            },
            vec![
                Toolbar::new(WidgetId::new("ribbon:home"))
                    .with_buttons(vec![action("ribbon:home:new", "New")]),
                Toolbar::new(WidgetId::new("ribbon:insert"))
                    .with_buttons(vec![action("ribbon:insert:image", "Image")]),
            ],
        )
    }

    fn cells() -> LayoutCtx<'static> {
        LayoutCtx::new(1.0, 1.0, false)
    }

    #[test]
    fn active_toolbar_follows_the_active_tab() {
        let r = ribbon();
        assert_eq!(r.active_tab_index(), Some(0));
        assert_eq!(r.active_toolbar().unwrap().id, WidgetId::new("ribbon:home"));
    }

    #[test]
    fn missing_toolbar_entry_still_reserves_the_row() {
        let mut r = ribbon();
        r.toolbars.clear();
        let layout = r.layout(&cells(), Rect::new(0.0, 0.0, 30.0, 10.0));
        assert!(layout.toolbar.is_none());
        assert_eq!(layout.toolbar_bounds.height, 1.0);
    }

    #[test]
    fn two_rows_stack_to_one_cell_each_on_a_cell_grid() {
        let layout = ribbon().layout(&cells(), Rect::new(0.0, 0.0, 30.0, 10.0));
        assert_eq!(layout.tab_bar_bounds, Rect::new(0.0, 0.0, 30.0, 1.0));
        assert_eq!(layout.toolbar_bounds, Rect::new(0.0, 1.0, 30.0, 1.0));
        assert_eq!(
            layout.toolbar.as_ref().map(|t| t.area),
            Some(layout.toolbar_bounds)
        );
    }

    #[test]
    fn serde_roundtrip() {
        let r = ribbon();
        let json = serde_json::to_string(&r).unwrap();
        let back: Ribbon = serde_json::from_str(&json).unwrap();
        assert_eq!(r, back);
    }

    // ── Interactive ─────────────────────────────────────────────────

    #[derive(Debug, Default)]
    struct MockHost {
        focus_requests: usize,
    }

    impl EventHost for MockHost {
        fn is_focused(&self, _id: &WidgetId, _sub: Option<SubTarget>) -> bool {
            false
        }
        fn request_focus(&mut self, _id: &WidgetId, _sub: Option<SubTarget>) {
            self.focus_requests += 1;
        }
        fn capture_pointer(&mut self, _id: &WidgetId) {}
        fn release_pointer(&mut self) {}
        fn set_cursor(&mut self, _cursor: PointerShape) {}
        fn request_redraw(&mut self) {}
        fn emit(&mut self, _event: crate::UiEvent) {}
        fn units(&self) -> Units {
            Units::Cells
        }
    }

    fn pointer(kind: PointerKind, x: f32, y: f32) -> RoutedEvent {
        RoutedEvent::Pointer {
            kind,
            sub: None,
            local: Point { x, y },
            mods: Modifiers::default(),
        }
    }

    fn handle(
        r: &Ribbon,
        state: &mut RibbonState,
        layout: &RibbonLayout,
        host: &mut MockHost,
        event: RoutedEvent,
    ) -> Handled<RibbonAction> {
        let mut cx = EventCx::new(r.id, host);
        Interactive::handle(r, state, &event, layout, &mut cx)
    }

    /// Every layout grid the ribbon resolves on in this build: a pixel
    /// grid always, plus the cell grid when the `tui` feature compiles
    /// `TabBar`'s cell measurer in (without it a `TabBar` lays out in
    /// pixel metrics, which leave no room for a tab in a 30-unit strip).
    fn grids() -> Vec<(LayoutCtx<'static>, Rect)> {
        let mut grids = vec![(
            LayoutCtx::new(8.0, 20.0, false),
            Rect::new(0.0, 0.0, 600.0, 200.0),
        )];
        if cfg!(feature = "tui") {
            grids.push((cells(), Rect::new(0.0, 0.0, 30.0, 10.0)));
        }
        grids
    }

    #[test]
    fn a_click_on_the_tab_strip_reports_tab_activated() {
        let r = ribbon();
        for (ctx, area) in grids() {
            let layout = r.layout(&ctx, area);
            let insert = layout
                .tab_bar
                .layout
                .visible_tabs
                .iter()
                .find(|t| t.tab_idx == 1)
                .expect("the Insert tab fits in the strip")
                .bounds;
            let mut state = RibbonState::default();
            let mut host = MockHost::default();
            let out = handle(
                &r,
                &mut state,
                &layout,
                &mut host,
                pointer(
                    PointerKind::Down(MouseButton::Left),
                    insert.x + insert.width / 2.0,
                    insert.y,
                ),
            );
            assert_eq!(
                out,
                Handled::Event(RibbonAction::TabBar {
                    id: WidgetId::new("ribbon:tabs"),
                    event: TabBarEvent::TabActivated { index: 1 },
                })
            );
        }
    }

    /// A host that never echoes [`TabBarEvent::TabActivated`] back into
    /// [`TabItem::is_active`] — the case
    /// [`crate::primitives::tab_bar::TabBarState::active`]'s
    /// [`crate::behaviour::row_window::HostLatch`] exists for — still
    /// sees the next frame's layout resolve the clicked tab active and
    /// swap in its toolbar, because [`Ribbon::layout`]/[`Ribbon::paint`]
    /// read the tab strip's own latched activation back out of this
    /// ribbon's [`RibbonState`] instead of trusting only the unchanged
    /// descriptor.
    #[test]
    fn layout_resolves_the_clicked_tab_even_when_the_host_never_echoes_it() {
        let r = ribbon();
        for (ctx, area) in grids() {
            let layout = r.layout(&ctx, area);
            let insert = layout
                .tab_bar
                .layout
                .visible_tabs
                .iter()
                .find(|t| t.tab_idx == 1)
                .expect("the Insert tab fits in the strip")
                .bounds;

            let mut state = RibbonState::default();
            let mut host = MockHost::default();
            let out = handle(
                &r,
                &mut state,
                &layout,
                &mut host,
                pointer(
                    PointerKind::Down(MouseButton::Left),
                    insert.x + insert.width / 2.0,
                    insert.y,
                ),
            );
            assert_eq!(
                out,
                Handled::Event(RibbonAction::TabBar {
                    id: WidgetId::new("ribbon:tabs"),
                    event: TabBarEvent::TabActivated { index: 1 },
                })
            );

            // The host drops the reported event on the floor: `r`'s own
            // descriptor still marks "Home" active.
            assert_eq!(r.active_tab_index(), Some(0));

            // Lending `state` to the runtime's per-thread store stands in
            // for the routing engine persisting it across frames — the same
            // store `Ribbon::layout` reads through `with_widget_state_ref`
            // and `Ribbon::paint`/`paint_cells` read through
            // `PaintEnv::widget_state`.
            let (_, next_layout) =
                crate::widget_state::lend_widget_state(r.id, state, || r.layout(&ctx, area));

            assert_eq!(next_layout.active_tab_index, Some(1));
            assert_eq!(
                r.toolbar_at(next_layout.active_tab_index).map(|t| t.id),
                Some(WidgetId::new("ribbon:insert"))
            );
            assert_eq!(
                next_layout.toolbar.as_ref().map(|t| t.area),
                Some(next_layout.toolbar_bounds)
            );
        }
    }

    #[test]
    fn a_click_on_the_active_toolbar_reports_button_clicked() {
        let r = ribbon();
        let layout = r.layout(&cells(), Rect::new(0.0, 0.0, 30.0, 10.0));
        let mut state = RibbonState::default();
        let mut host = MockHost::default();
        let out = handle(
            &r,
            &mut state,
            &layout,
            &mut host,
            pointer(PointerKind::Down(MouseButton::Left), 1.0, 1.0),
        );
        assert_eq!(
            out,
            Handled::Event(RibbonAction::Toolbar {
                id: WidgetId::new("ribbon:home"),
                event: ToolbarEvent::ButtonClicked {
                    id: WidgetId::new("ribbon:home:new"),
                    is_active: true,
                },
            })
        );
    }

    #[test]
    fn the_tab_bar_action_rides_ui_event_tab_bar_under_the_tab_bars_own_id() {
        let action = RibbonAction::TabBar {
            id: WidgetId::new("ribbon:tabs"),
            event: TabBarEvent::TabActivated { index: 1 },
        };
        assert_eq!(
            action.into_ui_event(WidgetId::new("ribbon")),
            crate::UiEvent::TabBar(
                WidgetId::new("ribbon:tabs"),
                TabBarEvent::TabActivated { index: 1 },
            ),
        );
    }

    #[test]
    fn hover_moving_from_the_toolbar_into_the_tab_strip_clears_the_toolbars_hover() {
        let r = ribbon();
        let layout = r.layout(&cells(), Rect::new(0.0, 0.0, 30.0, 10.0));
        let mut state = RibbonState::default();
        let mut host = MockHost::default();

        assert!(handle(
            &r,
            &mut state,
            &layout,
            &mut host,
            pointer(PointerKind::Enter, 1.0, 1.0)
        )
        .is_consumed());
        assert_eq!(
            state.toolbar.hovered_id,
            Some(WidgetId::new("ribbon:home:new"))
        );

        // Moving up into the tab strip row sends the toolbar a synthetic
        // `Leave` first, clearing its hover even though the tab strip
        // itself tracks no hover state of its own.
        let _ = handle(
            &r,
            &mut state,
            &layout,
            &mut host,
            pointer(PointerKind::Move, 1.0, 0.0),
        );
        assert_eq!(state.toolbar.hovered_id, None);
    }

    #[test]
    fn keys_go_to_the_tab_strip_and_it_is_the_only_focus_stop() {
        let r = ribbon();
        let layout = r.layout(&cells(), Rect::new(0.0, 0.0, 30.0, 10.0));
        assert_eq!(Interactive::focus(&r), FocusSpec::Stop);

        let mut state = RibbonState::default();
        let mut host = MockHost::default();
        assert!(handle(
            &r,
            &mut state,
            &layout,
            &mut host,
            RoutedEvent::Key(crate::interactive::KeyEvent {
                key: crate::Key::Named(crate::NamedKey::Right),
                modifiers: Modifiers::default(),
                repeat: false,
            }),
        )
        .is_event());
    }

    #[test]
    fn sub_regions_combine_both_rows_without_overlap() {
        let r = ribbon();
        for (ctx, area) in grids() {
            let layout = r.layout(&ctx, area);
            let split = layout.toolbar_bounds.y;
            let regions = Interactive::sub_regions(&r, &layout);
            assert!(regions
                .iter()
                .any(|(rect, _)| rect.y + rect.height <= split));
            assert!(regions.iter().any(|(rect, _)| rect.y >= split));
        }
    }
}
