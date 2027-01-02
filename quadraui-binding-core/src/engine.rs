//! The `event -> hit -> semantic` orchestration every binding's own
//! [`quadraui::AppLogic::handle`] would otherwise have to re-pour:
//! overlay and popup routing, container divider/scrollbar drag arming and
//! translation, click-to-focus, and routing every input to the widget it
//! lands on through [`DynWidget::handle`]. [`InteractionEngine`] owns every piece of state that
//! orchestration touches; a binding's own `AppLogic` impl holds one, feeds
//! it the frame's painted hits after each render, and forwards `handle` to
//! it with an [`EventSink`] that bridges back into its own user-code
//! callback — the one binding-specific step this engine cannot do itself.

use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use quadraui::backend::MessageDialogOptions;
use quadraui::compose::{
    ContextMenuController, ContextMenuOutcome, FormDialog, FormDialogState, Handled, MessageDialog,
};
use quadraui::primitive::DynWidget;
use quadraui::primitives::scrollbar::ThumbDrag;
use quadraui::DrawsPrimitives;
use quadraui::{
    Backend, CompletionItemMeasure, Completions, CompletionsLayout, ContextMenu, ContextMenuItem,
    ContextMenuPlacement, Dialog, EventCx, EventHost, Float, FloatLayout, FloatMeasure, FormEvent,
    Key, ListViewEvent, MessageDialogButton, Modifiers, MouseButton, NamedKey, Point, PointerKind,
    PointerShape, Rect, RichTextPopup, RichTextPopupLayout, RoutedEvent, ScrollAxis,
    ScrollViewEvent, TabBarEvent, Toast, ToastCorner, ToastHit, ToastOverlay, ToastStackLayout,
    Tooltip, TooltipLayout, TooltipMeasure, TreeEvent, UiEvent, WidgetId,
};

use crate::drag::{
    drag_row_index, drag_source_indices, drag_target_idx, enclosing_scroll_child,
    find_split_layout, find_split_tree_layout, gesture_target_at, pointer_left_window,
    scroll_scrollbar, scroll_view_at, ActiveDrag, DragGestureWireEvent, GestureDrag, ScrollDrag,
};
use crate::hit::{
    event_position, hit_test_painted, set_event_widget, widget_row_at, HitDetail, PaintedHit,
};
use crate::host::{apply_scroll_offset, apply_split_divider_drag};
use crate::layout::LayoutNode;
use crate::render::paint_layout;
use crate::wire::DragRole;

/// `backend.viewport()`, as a `(0, 0)`-origin [`Rect`] — the shape every
/// anchored-overlay layout call here (`Tooltip`/`Completions`/`Float`/
/// `RichTextPopup`/`ToastOverlay`) takes as its own viewport-clamp
/// argument.
fn viewport_rect(backend: &dyn Backend) -> Rect {
    let viewport = backend.viewport();
    Rect::new(0.0, 0.0, viewport.width, viewport.height)
}

/// An arbitrary [`LayoutNode`] subtree embedded in an overlay — a
/// popover's content ([`InteractionEngine::show_popover_layout`]) or a
/// modal dialog's ([`InteractionEngine::open_layout_dialog`]) — plus
/// everything the engine needs to paint it and route events into it, so
/// both overlay kinds share one implementation of "lay out, paint, focus,
/// dispatch" rather than each growing its own.
struct LayoutContent {
    /// The subtree itself, laid out and painted fresh every frame through
    /// [`crate::render::paint_layout`] — the same function a binding's own
    /// render-callback path uses for its main tree — instead of a bespoke
    /// per-overlay-kind renderer. A `RefCell` so a render path holding
    /// only `&self` can replace it.
    node: RefCell<LayoutNode>,
    /// This engine's own record of what that call most recently painted,
    /// mirroring [`InteractionEngine::hit_map`] but scoped to this one
    /// overlay, read back by [`Self::dispatch`]/[`Self::tab_stops`] to
    /// hit-test and focus-cycle the subtree exactly like the main tree's
    /// own hit map already does.
    hits: RefCell<Vec<PaintedHit>>,
}

impl LayoutContent {
    fn new(node: LayoutNode) -> Self {
        Self {
            node: RefCell::new(node),
            hits: RefCell::new(Vec::new()),
        }
    }

    /// Paints the subtree into `area`, recording the result into
    /// [`Self::hits`].
    ///
    /// `extra_stops` are focusable rects belonging to the overlay's own
    /// chrome rather than the subtree — a layout dialog's buttons — so
    /// keyboard focus can be seeded onto one of those when the subtree
    /// itself has no focusable leaf at all.
    ///
    /// `preferred_extra_stop`, when it names one of `extra_stops`, is the one
    /// seeded onto in that no-focusable-leaf case instead of `extra_stops`'
    /// first entry — a layout dialog's default button, so a dialog whose
    /// content has nothing focusable starts with Enter's target already
    /// focused, the same way a painted dialog's cancel button already answers
    /// Escape. Ignored once the subtree has a focusable leaf of its own, and
    /// by the popover caller, which has no buttons to prefer among.
    ///
    /// `surface_bg` is the colour the overlay's chrome already filled `area`
    /// with; it is pushed as `Theme::background` while the subtree paints, so
    /// a leaf filling from that token (`TextDisplay`, …) blends into the
    /// surface rather than the page. The page theme is restored afterwards.
    ///
    /// Returns the id, area and widget of a just-seeded
    /// [`quadraui::FocusSpec::Children`] leaf (a `Form`'s fields), for the
    /// caller to enter through [`InteractionEngine::enter_dyn_widget_first_child`]
    /// — this type has no [`InteractionEngine`] of its own to route a
    /// synthetic Tab through.
    fn render(
        &self,
        backend: &mut dyn Backend,
        area: Rect,
        extra_stops: &[(WidgetId, Rect)],
        preferred_extra_stop: Option<WidgetId>,
        surface_bg: quadraui::Color,
    ) -> Option<(WidgetId, Rect, Rc<dyn DynWidget>)> {
        let mut painted = Vec::new();
        let page_theme = backend.theme();
        let surface_theme = quadraui::Theme {
            background: surface_bg,
            ..page_theme
        };
        let theme_changed = surface_theme != page_theme;
        if theme_changed {
            backend.set_theme(surface_theme);
        }
        paint_layout(backend, area, &self.node.borrow(), &mut painted);
        if theme_changed {
            backend.set_theme(page_theme);
        }

        // Keep keyboard focus inside the overlay: a just-opened one has
        // nothing clicked in it yet, and `backend`'s own focus manager
        // still names whatever the main tree last focused (or nothing at
        // all). Checked every frame (not just the first) rather than tracked
        // with its own "already focused once" flag, since the only two
        // ways focus can legitimately change while the overlay is open —
        // `Self::dispatch`'s own click-to-focus and
        // `quadraui::runtime::preprocess_event`'s Tab-cycle, both driven
        // by the stops below — always land it on one of *this* frame's
        // own stops, so this is a no-op once that's already true.
        let stops = tab_stops_from_hits(&painted);
        let focused_inside = backend
            .focus_tree()
            .focused_id()
            .is_some_and(|focused| stops.iter().chain(extra_stops).any(|(id, _)| id == focused));
        let seeded = if focused_inside {
            None
        } else {
            // The subtree's own first stop always wins when it has one; only
            // once it has none does the overlay's own chrome get seeded, and
            // there `preferred_extra_stop` (the dialog's default button)
            // takes priority over `extra_stops`' declaration order so Enter
            // and Escape agree on "painted" the same way they already agree
            // on "never painted" (`dispatch_layout_dialog`'s own fallback).
            let target = stops.first().or_else(|| {
                preferred_extra_stop
                    .and_then(|id| extra_stops.iter().find(|(stop, _)| *stop == id))
                    .or_else(|| extra_stops.first())
            });
            target.and_then(|(id, _)| {
                backend.set_focus(Some(*id));
                let (area, widget) = dyn_widget_hit(&painted, *id)?;
                matches!(widget.focus(), quadraui::FocusSpec::Children(s) if !s.is_empty())
                    .then_some((*id, area, widget))
            })
        };

        *self.hits.borrow_mut() = painted;
        seeded
    }

    /// The subtree's own Tab stops, in paint order — the overlay-scoped
    /// counterpart of [`InteractionEngine::tab_stops`]'s main-tree
    /// derivation.
    fn tab_stops(&self) -> Vec<(WidgetId, Rect)> {
        tab_stops_from_hits(&self.hits.borrow())
    }

    /// Routes `event` into the subtree as the main tree's
    /// `event -> hit -> semantic` dispatch would: a positioned
    /// `MouseDown`/`DoubleClick` click-focuses the leaf it landed on
    /// (mirroring [`InteractionEngine::handle`]'s own click-to-focus
    /// convention) and then resolves through the leaf's own
    /// [`DynWidget::handle`] (via `engine`), while a click on container
    /// chrome reaches `sink` as the raw event with its [`HitDetail`]; a
    /// `KeyPressed`/`CharTyped`/`ClipboardPaste` routes to whichever leaf
    /// holds keyboard focus, through `engine`'s generic widget dispatch (a
    /// text input's caret, selection and undo state, a form's field focus,
    /// live in `engine`'s per-widget store like any main-tree leaf's).
    ///
    /// Escape a focused leaf has no use for is left unclaimed: the overlay
    /// itself owns Escape —
    /// dismissing a popover, resolving a dialog to its cancel button —
    /// and only a leaf that answers it (an open `ComboBox`, a form field)
    /// outranks that.
    ///
    /// `extra_stops` (a layout dialog's buttons) follow the subtree's stops
    /// in tab order, so Tab past a per-child leaf's last child reaches them.
    ///
    /// `None` means nothing in the subtree claimed `event`, leaving the
    /// caller's own fallback (Escape dismissal, modal swallowing) to run.
    fn dispatch(
        &self,
        event: &UiEvent,
        extra_stops: &[(WidgetId, Rect)],
        engine: &InteractionEngine,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> Option<quadraui::Reaction> {
        use quadraui::Reaction;

        match event {
            UiEvent::MouseDown { position, .. } | UiEvent::DoubleClick { position, .. } => {
                let position = *position;
                let double_click = matches!(event, UiEvent::DoubleClick { .. });
                let (modifiers, button) = match event {
                    UiEvent::MouseDown {
                        modifiers, button, ..
                    } => (*modifiers, *button),
                    UiEvent::DoubleClick { button, .. } => (Modifiers::default(), *button),
                    _ => (Modifiers::default(), MouseButton::default()),
                };
                let (id, detail, is_focusable) = {
                    let hits = self.hits.borrow();
                    let (id, detail) = hit_test_painted(&hits, position)?;
                    let is_focusable = tab_stops_from_hits(&hits).iter().any(|(t, _)| *t == id);
                    (id, detail, is_focusable)
                };

                let mut reaction = Reaction::Continue;
                if is_focusable && backend.set_focus(Some(id)) {
                    reaction = sink.dispatch(&UiEvent::FocusChanged(Some(id)), None);
                    if matches!(reaction, Reaction::Exit) {
                        return Some(reaction);
                    }
                }
                if matches!(detail, HitDetail::WidgetBody) {
                    let hit = dyn_widget_hit(&self.hits.borrow(), id);
                    if let Some((area, widget)) = hit {
                        let routed = RoutedEvent::Pointer {
                            kind: if double_click {
                                PointerKind::DoubleClick(button)
                            } else {
                                PointerKind::Down(button)
                            },
                            sub: None,
                            local: Point::new(position.x - area.x, position.y - area.y),
                            mods: modifiers,
                        };
                        let outcome =
                            engine.dyn_widget_dispatch(id, &widget, area, routed, backend, sink);
                        return Some(
                            reaction
                                .merge(Reaction::Redraw)
                                .merge(outcome.reaction)
                                .merge(match outcome.event {
                                    Some(resolved) => {
                                        sink.dispatch(&resolved, Some(&HitDetail::WidgetBody))
                                    }
                                    None => Reaction::Continue,
                                }),
                        );
                    }
                }
                Some(
                    reaction
                        .merge(Reaction::Redraw)
                        .merge(sink.dispatch(event, Some(&detail))),
                )
            }
            UiEvent::KeyPressed { .. } => {
                let focused = backend.focus_tree().focused_id().copied()?;
                let routed = quadraui::compose::routed_event(event, Rect::default(), &[])?;
                let (hits, child) = (self.hits.borrow(), engine.dyn_widget_focus(backend));
                let past = tab_past_child_stops(&hits, extra_stops, child, event, backend, sink);
                if let Some((_, reaction)) = past {
                    return Some(reaction);
                }
                drop(hits);
                self.dispatch_focused_widget(focused, routed, engine, backend, sink)?
            }
            UiEvent::CharTyped(_) | UiEvent::ClipboardPaste(_) => {
                let focused = backend.focus_tree().focused_id().copied()?;
                let routed = quadraui::compose::routed_event(event, Rect::default(), &[])?;
                self.dispatch_focused_widget(focused, routed, engine, backend, sink)?
            }
            _ => None,
        }
    }

    /// Routes a focused keystroke or text to `focused` when it is a
    /// generic [`crate::layout::LeafDescriptor::Widget`] leaf in this
    /// subtree, through its own [`DynWidget::handle`]. The outer `None`
    /// means `focused` is not such a leaf; `Some(None)` means it is but
    /// answered [`Handled::Ignored`], leaving the event unclaimed.
    fn dispatch_focused_widget(
        &self,
        focused: WidgetId,
        routed: RoutedEvent,
        engine: &InteractionEngine,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> Option<Option<quadraui::Reaction>> {
        let (area, widget) = dyn_widget_hit(&self.hits.borrow(), focused)?;
        let outcome = engine.dyn_widget_dispatch(focused, &widget, area, routed, backend, sink);
        Some(match outcome.event {
            Some(resolved) => Some(
                quadraui::Reaction::Redraw
                    .merge(outcome.reaction)
                    .merge(sink.dispatch(&resolved, Some(&HitDetail::WidgetBody))),
            ),
            None if outcome.consumed => Some(outcome.reaction),
            None => None,
        })
    }
}

/// [`InteractionEngine::tab_stops`]'s own derivation, factored out so it
/// can run against either [`InteractionEngine::hit_map`] (the main tree)
/// or a `Layout`-content popover's own
/// [`FloatContent::Layout`]-scoped hits — same filter, same order, just a
/// different `hits` slice. `Split`/`SplitTree` are chrome around other
/// content, not focusable leaves themselves, so they are skipped; a
/// `SidebarPanel`'s header is a [`PaintedHit::Widget`] whose
/// `FocusSpec::None` keeps it out too; every widget that takes focus
/// yields its id and bounding `Rect`.
fn tab_stops_from_hits(hits: &[PaintedHit]) -> Vec<(WidgetId, Rect)> {
    hits.iter()
        .filter_map(|hit| match hit {
            PaintedHit::Split { .. } | PaintedHit::SplitTree { .. } => None,
            // A `Scroll` is chrome around its own content, like `Split`
            // above -- its content's own leaves are the tab stops,
            // reached via their own `PaintedHit` arms once scrolled into
            // view -- unless `show_scrollbar: true` makes the pane itself
            // a stop, ahead of its content's.
            PaintedHit::Scroll {
                id,
                viewport,
                tab_stop,
                ..
            } => tab_stop.then_some((*id, *viewport)),
            // A clickable container is pointer-only, never a focus stop.
            PaintedHit::Container { .. } => None,
            // Through `DynWidget`'s own focus contract: a widget that
            // takes focus at all is one stop as a whole. One
            // with per-child stops (`FocusSpec::Children`, a form's
            // fields) walks those itself once focused — see
            // `stops_around_focused_children`.
            PaintedHit::Widget { id, area, widget } => match widget.focus() {
                quadraui::FocusSpec::Stop => Some((*id, *area)),
                quadraui::FocusSpec::Children(stops) if !stops.is_empty() => Some((*id, *area)),
                _ => None,
            },
        })
        .collect()
}

/// Whether `id` is a generic leaf in `hits` that keeps a plain Tab/
/// Shift-Tab for itself while it holds focus, rather than letting this
/// engine's own cycle claim the key first: either it has per-child focus
/// stops ([`quadraui::FocusSpec::Children`]) still open, or it is a
/// [`quadraui::CellGrid`] that is a focus stop (a non-empty sheet), whose
/// own `Interactive::handle` claims Tab/Shift-Tab for cell-to-cell
/// navigation — a deliberate keyboard trap, see `CellGrid::focus`.
fn keeps_tab_key_while_focused(hits: &[PaintedHit], id: WidgetId) -> bool {
    dyn_widget_hit(hits, id).is_some_and(|(_, widget)| match widget.focus() {
        quadraui::FocusSpec::Children(_) => true,
        quadraui::FocusSpec::Stop => widget.as_any().is::<quadraui::CellGrid>(),
        _ => false,
    })
}

/// [`tab_stops_from_hits`], less `focused` when
/// [`keeps_tab_key_while_focused`] names it: while such a leaf holds
/// focus, Tab goes to the leaf itself — to walk its own per-child stops,
/// or for a [`quadraui::CellGrid`]'s cell-to-cell navigation — rather
/// than to the host's cycle, which would step straight past it
/// (per-child stops) or never reach it at all (a grid). Tab past a
/// per-child leaf's last child (or Shift-Tab past its first) moves on
/// through [`tab_past_child_stops`]; a grid has no such escape — the key
/// stays its own input for as long as it holds focus.
fn stops_around_focused_children(
    hits: &[PaintedHit],
    focused: Option<WidgetId>,
) -> Vec<(WidgetId, Rect)> {
    let mut stops = tab_stops_from_hits(hits);
    if let Some(focused) = focused.filter(|id| keeps_tab_key_while_focused(hits, *id)) {
        stops.retain(|(id, _)| *id != focused);
    }
    stops
}

/// A plain Tab/Shift-Tab on a focused leaf whose focused child is its last
/// (or first) stop ([`quadraui::FocusSpec::child_at_edge`]): focus moves to
/// the next (or previous) stop in the tab order — `hits`' own stops followed
/// by `extra_stops` — instead of wrapping inside the leaf. Returns the new
/// stop and the reaction; `None` (the key goes to the leaf) otherwise.
fn tab_past_child_stops(
    hits: &[PaintedHit],
    extra_stops: &[(WidgetId, Rect)],
    focused: Option<quadraui::FocusAddress>,
    event: &UiEvent,
    backend: &mut dyn Backend,
    sink: &mut dyn EventSink,
) -> Option<(WidgetId, quadraui::Reaction)> {
    let UiEvent::KeyPressed {
        key: Key::Named(named @ (NamedKey::Tab | NamedKey::BackTab)),
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if modifiers.ctrl || modifiers.alt || modifiers.cmd {
        return None;
    }
    let forward = matches!(named, NamedKey::Tab) && !modifiers.shift;
    let (focused, sub) = focused?;
    let (_, widget) = dyn_widget_hit(hits, focused)?;
    if !widget.focus().child_at_edge(sub, forward) {
        return None;
    }
    let next = next_stop_after(hits, extra_stops, focused, forward)?;
    let mut reaction = quadraui::Reaction::Redraw;
    if backend.set_focus(Some(next)) {
        // A keyboard move, not a click: `Backend::set_focus` always hides
        // the ring (the click convention), so show it again the same way
        // `runtime::step_widget_child_focus` does for the in-crate
        // equivalent of this move.
        backend.set_focus_visible(true);
        reaction = reaction.merge(sink.dispatch(&UiEvent::FocusChanged(Some(next)), None));
    }
    Some((next, reaction))
}

/// The stop after (`forward`) or before `from` in the full tab order —
/// `hits`' own stops followed by `extra_stops` — wrapping: where focus
/// moves once Tab leaves a leaf with per-child stops past its last child.
/// `None` when `from` is not a stop or is the only one.
fn next_stop_after(
    hits: &[PaintedHit],
    extra_stops: &[(WidgetId, Rect)],
    from: WidgetId,
    forward: bool,
) -> Option<WidgetId> {
    let mut stops = tab_stops_from_hits(hits);
    stops.extend_from_slice(extra_stops);
    if stops.len() < 2 {
        return None;
    }
    let idx = stops.iter().position(|(id, _)| *id == from)?;
    let next = quadraui::focus::cycle_index(idx, if forward { 1 } else { -1 }, stops.len());
    Some(stops[next].0)
}

/// `Reaction::Continue`, unless a tooltip auto-dismissed earlier in the
/// same [`InteractionEngine::handle`] call, in which case the redraw that
/// takes it off screen still has to happen — the same reasoning
/// `InteractionEngine::handle`'s own `tooltip_dismissed` local documents,
/// applied to an early `return` that would otherwise skip past the final
/// `Reaction` merge entirely.
fn continue_or_tooltip_redraw(tooltip_dismissed: bool) -> quadraui::Reaction {
    if tooltip_dismissed {
        quadraui::Reaction::Redraw
    } else {
        quadraui::Reaction::Continue
    }
}

/// The minimal [`ScrollViewEvent::Scrolled`] that brings `[start, start +
/// len)` fully inside `view`'s own [`ScrollView::visible_range`] — scrolls
/// backward just enough when the child starts before it, forward just
/// enough when it ends after, through [`ScrollView::scroll_by`] rather
/// than computing a raw offset by hand (so the result is still clamped by
/// that primitive's own math). `None` when the child is already fully
/// visible. When `len` alone is larger than `view`'s own
/// [`ScrollView::visible_len`], the child can never be made fully visible
/// either way — `start < visible_start` still scrolls backward to align
/// its start, same as any other too-tall child. Called whenever keyboard
/// focus moves to a child of a `Scroll` — a click on one painted only
/// partly inside its enclosing viewport (straddling an edge), or a
/// directly-dispatched `UiEvent::FocusChanged` (e.g. a binding's own
/// Tab-cycling) landing on one scrolled fully out of view, since
/// [`PaintedHit::Scroll::children`] covers every child regardless of
/// whether it's currently painted.
fn scroll_child_into_view(
    view: &quadraui::ScrollView,
    start: f32,
    len: f32,
) -> Option<ScrollViewEvent> {
    let visible_start = view.scroll_offset;
    let visible_end = visible_start + view.visible_len();
    if start < visible_start {
        view.scroll_by(start - visible_start)
    } else if start + len > visible_end {
        view.scroll_by(start + len - visible_end)
    } else {
        None
    }
}

/// `widget`'s layout in `area` with the same ctx
/// `DrawsPrimitives::draw_dyn` lays it out with at paint time (editor line
/// height, the backend's text measurer, its style and the paint state the
/// widget painted with), so an input resolves against the geometry that
/// was actually painted. The caller activates the engine's state store
/// first: a widget's layout reads its own state.
fn dyn_widget_layout(
    id: WidgetId,
    widget: &dyn DynWidget,
    area: Rect,
    backend: &mut dyn Backend,
) -> (
    quadraui::primitive::Units,
    Box<dyn quadraui::primitive::PrimitiveLayout>,
) {
    let style = backend.style();
    let painted = quadraui::primitive::painted_state(&id);
    let backend_ref: &dyn Backend = backend;
    let measurer = |text: &str, role: quadraui::FontRole| backend_ref.measure_text(text, role).0;
    let ctx = quadraui::primitive::LayoutCtx::new(
        quadraui::primitive::LayoutCtx::resolve_row_height(
            backend_ref.chrome_line_height(),
            &style,
        ),
        backend_ref.char_width(),
        backend_ref.nerd_fonts_enabled(),
    )
    .with_editor_line_height(backend_ref.line_height());
    let ctx = ctx
        .with_measurer(&measurer)
        .with_style(&style)
        .with_paint_state(&painted);
    (ctx.units(), widget.layout(&ctx, area))
}

/// Refines a [`HitDetail::WidgetBody`] hit on the [`PaintedHit::Widget`]
/// `id` into [`HitDetail::Row`] when `point` lands on one of its rows
/// (see [`widget_row_at`]); any other `detail` is returned unchanged.
fn drag_row_detail(
    hit_map: &[PaintedHit],
    id: WidgetId,
    detail: HitDetail,
    point: Point,
    backend: &mut dyn Backend,
) -> HitDetail {
    let widget = hit_map.iter().rev().find_map(|hit| match hit {
        PaintedHit::Widget {
            id: i,
            area,
            widget,
        } if *i == id => Some((widget.clone(), *area)),
        _ => None,
    });
    match widget {
        Some((widget, area)) if detail == HitDetail::WidgetBody => {
            let (_, layout) = dyn_widget_layout(id, widget.as_ref(), area, backend);
            widget_row_at(widget.as_ref(), layout.as_ref(), area, point)
                .map_or(detail, |index| HitDetail::Row { index })
        }
        _ => detail,
    }
}

/// Refines a [`HitDetail::WidgetBody`] hover on widget leaf `id` to the
/// [`HitDetail::WidgetPart`] under `point` that the widget names
/// ([`DynWidget::sub_region_id_at`]); any other detail, or a point over no
/// named part, comes back unchanged.
fn hover_part_detail(
    hit_map: &[PaintedHit],
    (id, detail): (WidgetId, HitDetail),
    point: Point,
    backend: &mut dyn Backend,
) -> (WidgetId, HitDetail) {
    let part = (detail == HitDetail::WidgetBody)
        .then(|| dyn_widget_hit(hit_map, id))
        .flatten()
        .and_then(|(area, widget)| {
            let (_, layout) = dyn_widget_layout(id, widget.as_ref(), area, backend);
            let local = Point::new(point.x - area.x, point.y - area.y);
            widget.sub_region_id_at(layout.as_ref(), local)
        });
    (
        id,
        part.map_or(detail, |part| HitDetail::WidgetPart { part }),
    )
}

/// The tooltip for item `part` of the widget leaf hovered as `id`
/// ([`DynWidget::sub_region_tooltip_for`]), with the part's absolute rect
/// to anchor it against. `None` when the leaf did not paint this frame or
/// that part has no tooltip.
pub(crate) fn widget_part_tooltip(
    hit_map: &[PaintedHit],
    id: WidgetId,
    part: WidgetId,
    backend: &mut dyn Backend,
) -> Option<(String, Rect)> {
    let (area, widget) = dyn_widget_hit(hit_map, id)?;
    let (_, layout) = dyn_widget_layout(id, widget.as_ref(), area, backend);
    let (text, r) = widget.sub_region_tooltip_for(layout.as_ref(), &part)?;
    Some((
        text,
        Rect::new(r.x + area.x, r.y + area.y, r.width, r.height),
    ))
}

/// The key a generic leaf's persistent state is stored under: the
/// widget's own id, which is what [`quadraui::DrawsPrimitives::draw_dyn`]
/// reads the state back by at paint time, else the leaf's tree-address id
/// `leaf` for a widget that carries none.
pub(crate) fn dyn_state_key(leaf: WidgetId, widget: &dyn DynWidget) -> WidgetId {
    widget.id().copied().unwrap_or(leaf)
}

/// Whether `event` is a bare Escape press: the host's dismiss key for an
/// imperative overlay, which the overlay widgets themselves leave unclaimed.
fn is_escape(event: &UiEvent) -> bool {
    matches!(
        event,
        UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            ..
        }
    )
}

/// Extra routing info a [`quadraui::UiEvent::FilesDropped`] resolves to
/// when its drop position lands on a leaf whose `drag_roles` marks
/// [`crate::wire::DropTargetKind::Rows`] — [`InteractionEngine::handle`]
/// dispatches this through [`EventSink::dispatch_files_dropped_target`],
/// alongside (never instead of) the plain `FilesDropped`
/// [`EventSink::dispatch`] call for the same drop. `quadraui::UiEvent::FilesDropped`
/// carries no `target_id`/`target_idx` field of its own — adding one there
/// would break every existing downstream `match` over `quadraui::UiEvent`
/// (vimcode, coord-tui) — so this is reported as its own wire shape instead.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FilesDroppedTargetWireEvent {
    /// The leaf the drop landed on.
    pub target_id: WidgetId,
    /// The row under the drop position within [`Self::target_id`], or
    /// `None` when the drop landed on the leaf but not on a specific row
    /// (e.g. its empty tail past the last row).
    pub target_idx: Option<usize>,
}

/// The one binding-specific step [`InteractionEngine::handle`] cannot do
/// itself: handing a resolved [`UiEvent`] (and, for a pointer event that
/// landed on a specific sub-area, its [`HitDetail`]) to the binding's own
/// user-code callback, and reporting back the [`quadraui::Reaction`] that
/// callback produced. A binding implements this once, around its own
/// handler-invocation machinery (a Python callable, a JS function value,
/// ...) — everything upstream of this call is identical for every binding
/// and lives in [`InteractionEngine::handle`] instead.
pub trait EventSink {
    fn dispatch(&mut self, event: &UiEvent, hit_detail: Option<&HitDetail>) -> quadraui::Reaction;

    /// [`InteractionEngine::handle`]'s own drag-gesture arm/continue/clear
    /// (see [`crate::drag::GestureDrag`]'s own doc) reported `event`,
    /// carrying an already wire-shaped
    /// [`crate::drag::DragGestureWireEvent`] rather than a
    /// [`quadraui::UiEvent`]: `quadraui::UiEvent` has no variant for a
    /// generic draggable/drop-target gesture over an arbitrary leaf.
    ///
    /// Defaults to ignoring the event and reporting
    /// [`quadraui::Reaction::Continue`] — every existing [`EventSink`] impl
    /// keeps compiling unchanged against this new default method until it
    /// deliberately overrides it.
    fn dispatch_drag_gesture(&mut self, event: DragGestureWireEvent) -> quadraui::Reaction {
        let _ = event;
        quadraui::Reaction::Continue
    }

    /// [`InteractionEngine::handle`]'s own `FilesDropped` handling reported
    /// `event` — see [`FilesDroppedTargetWireEvent`]'s own doc for why this
    /// is a separate method rather than an enriched `UiEvent::FilesDropped`.
    ///
    /// Defaults to ignoring the event and reporting
    /// [`quadraui::Reaction::Continue`] — every existing [`EventSink`] impl
    /// keeps compiling unchanged against this new default method until it
    /// deliberately overrides it.
    fn dispatch_files_dropped_target(
        &mut self,
        event: FilesDroppedTargetWireEvent,
    ) -> quadraui::Reaction {
        let _ = event;
        quadraui::Reaction::Continue
    }

    /// An armed drag gesture's pointer left the window: `source` is the
    /// leaf the drag started on and `indices` the rows it carries (the
    /// same `indices` its `DragStarted` reported). Returns the file paths
    /// those rows stand for — the binding's own `on_drag_out` callback's
    /// answer — which [`InteractionEngine::handle`] hands to
    /// [`quadraui::PlatformServices::begin_drag_out`] to start an OS drag
    /// session. An empty answer leaves the gesture armed in-window, so the
    /// pointer can still come back and drop.
    ///
    /// Defaults to no paths — a sink that does not override this never
    /// starts a drag-out.
    fn drag_out_paths(&mut self, source: WidgetId, indices: &[usize]) -> Vec<std::path::PathBuf> {
        let _ = (source, indices);
        Vec::new()
    }
}

/// An [`EventSink`] with nowhere to bridge an event to, for the one caller
/// ([`InteractionEngine::enter_dyn_widget_first_child`]) that runs a
/// dispatch outside any real event's own routing and so has no binding
/// callback to report into. Every event it is handed is simply dropped.
struct NoopSink;

impl EventSink for NoopSink {
    fn dispatch(
        &mut self,
        _event: &UiEvent,
        _hit_detail: Option<&HitDetail>,
    ) -> quadraui::Reaction {
        quadraui::Reaction::Continue
    }
}

/// One entry in [`InteractionEngine::overlays`]/// One entry in [`InteractionEngine::overlays`] — every anchored popup/
/// dialog/toast/tooltip/float/completions/rich-text-popup surface a
/// binding's own `show_*`/`dismiss_*` methods can open, now backed by one
/// `Vec` instead of seven separate fields. [`Overlay::rank`] fixes each
/// kind's z-index, so [`InteractionEngine::push_overlay`] always inserts a
/// new entry at the same relative position regardless of call order —
/// the exact z-order `host::render_overlays`'s old hard-coded call
/// sequence used to encode by writing its seven `render_*` calls in a
/// fixed order: float lowest, then rich-text popup, completions, context
/// menu, dialog, tooltip, toast topmost. Open order matters only among the
/// dialog kinds, which stack (see [`Overlay::LayoutDialog`]).
enum Overlay {
    ContextMenu(ContextMenuController),
    /// The third slot is `Some` for a content-bearing float — a
    /// "popover" opened via [`InteractionEngine::show_popover_layout`] —
    /// whose [`FloatContent`]
    /// this engine lays out, paints, and routes events into itself, and
    /// `None` for a plain chrome-only float opened via
    /// [`InteractionEngine::show_float`], whose content (if any) is
    /// painted by the host's own render path instead — see that method's
    /// own doc.
    Float(Float, FloatMeasure, Option<FloatContent>),
    /// A contract widget shown imperatively — a message or form dialog, a
    /// completions list, a rich-text popup — painted through
    /// [`quadraui::DrawsPrimitives::draw_dyn`] and routed through its own
    /// [`DynWidget::handle`], with its state in
    /// [`InteractionEngine::widget_state`]. See [`WidgetOverlay`].
    Widget(WidgetOverlay),
    /// A modal [`Dialog`] hosting an arbitrary [`LayoutNode`] subtree in
    /// its body — opened via [`InteractionEngine::open_layout_dialog`].
    /// Shares [`Overlay::rank`] with the modal [`WidgetOverlay`] kinds, but
    /// the three stack rather than share a slot: a confirm opened over a
    /// form dialog sits on top, and resolving it leaves the form open.
    /// [`InteractionEngine::top_modal_dialog`] alone paints, traps Tab and
    /// claims input; the others stay inert until they resurface.
    LayoutDialog(Box<LayoutDialog>),
    Tooltip(Tooltip, Rect),
    /// Unlike every other variant, more than one of these can be in the
    /// stack at once — a toast stack is itself a group, not a singleton
    /// overlay; [`InteractionEngine::push_overlay`] only ever replaces an
    /// existing entry with the same [`quadraui::types::WidgetId`], same
    /// as [`InteractionEngine::show_toast`]'s own doc already promised.
    Toast(Toast),
}

impl Overlay {
    /// Fixed z-priority: lower sorts first (bottom of the stack, painted
    /// first). [`InteractionEngine::render_overlays`] walks
    /// [`InteractionEngine::overlays`] in this order; its overlay-input
    /// dispatch walks the same stack in reverse, so the highest-ranked
    /// open overlay always gets first claim on an event — "hit
    /// precedence agrees with paint order", the invariant every one of
    /// these kinds' own doc already promised before they shared one
    /// stack.
    fn rank(&self) -> u8 {
        match self {
            Overlay::Float(..) => 0,
            Overlay::Widget(entry) => entry.kind.rank(),
            Overlay::ContextMenu(_) => 3,
            Overlay::LayoutDialog(_) => 4,
            Overlay::Tooltip(..) => 5,
            Overlay::Toast(_) => 6,
        }
    }

    /// Whether `self` and `other` are the same kind of overlay (a toast's
    /// kind is narrowed to its id) — what [`InteractionEngine::push_overlay`]
    /// replaces, rather than everything sharing a [`Self::rank`].
    fn same_kind(&self, other: &Overlay) -> bool {
        match (self, other) {
            (Overlay::ContextMenu(_), Overlay::ContextMenu(_)) => true,
            (Overlay::Float(..), Overlay::Float(..)) => true,
            (Overlay::Widget(a), Overlay::Widget(b)) => a.kind == b.kind,
            (Overlay::LayoutDialog(_), Overlay::LayoutDialog(_)) => true,
            (Overlay::Tooltip(..), Overlay::Tooltip(..)) => true,
            (Overlay::Toast(a), Overlay::Toast(b)) => a.id == b.id,
            _ => false,
        }
    }
}

/// The modal-dialog kind [`InteractionEngine::top_modal_dialog`] found on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopModalDialog {
    Widget(WidgetOverlayKind),
    Layout,
}

/// Which imperative surface an [`Overlay::Widget`] entry is: fixes its
/// z-rank, where it is laid out and how it claims input. The widget
/// itself is routed generically either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WidgetOverlayKind {
    /// [`MessageDialog`], opened via [`InteractionEngine::open_message_dialog`].
    MessageDialog,
    /// [`FormDialog`], opened via [`InteractionEngine::open_form_dialog`].
    FormDialog,
    /// [`Completions`], shown via [`InteractionEngine::show_completions`].
    Completions,
    /// [`RichTextPopup`], shown via [`InteractionEngine::show_rich_text_popup`].
    RichTextPopup,
}

impl WidgetOverlayKind {
    fn rank(self) -> u8 {
        match self {
            WidgetOverlayKind::RichTextPopup => 1,
            WidgetOverlayKind::Completions => 2,
            WidgetOverlayKind::MessageDialog | WidgetOverlayKind::FormDialog => 4,
        }
    }

    /// A modal dialog: laid out over the whole viewport (it centres itself
    /// there), routed every input event, and swallowing every press. A
    /// non-modal popup is laid out at its anchor, routed only the presses
    /// and wheel notches that land on it — every one of which it swallows
    /// — and dismissed by Escape or a press outside it.
    fn is_modal(self) -> bool {
        matches!(
            self,
            WidgetOverlayKind::MessageDialog | WidgetOverlayKind::FormDialog
        )
    }
}

/// One [`Overlay::Widget`] entry: the widget, which surface it is, and
/// the point a popup is anchored to (unused by a modal dialog).
struct WidgetOverlay {
    kind: WidgetOverlayKind,
    widget: Box<dyn DynWidget>,
    anchor: Point,
}

impl WidgetOverlay {
    fn new(kind: WidgetOverlayKind, widget: impl DynWidget, anchor: Point) -> Self {
        Self {
            kind,
            widget: Box::new(widget),
            anchor,
        }
    }

    /// The widget's own id — every overlay widget carries one.
    fn id(&self) -> WidgetId {
        self.widget
            .id()
            .copied()
            .unwrap_or_else(|| WidgetId::new("overlay"))
    }

    fn widget_as<T: 'static>(&self) -> Option<&T> {
        self.widget.as_any().downcast_ref::<T>()
    }

    fn widget_as_mut<T: 'static>(&mut self) -> Option<&mut T> {
        let widget: &mut dyn std::any::Any = &mut *self.widget;
        widget.downcast_mut::<T>()
    }

    /// Writes an event the widget reported back into its own descriptor
    /// where the surface keeps that value on the descriptor rather than in
    /// its interaction state: a completions list's selected row, a
    /// rich-text popup's scroll offset, a form dialog's focused field.
    /// Returns whether anything changed.
    fn apply_event(&mut self, event: &UiEvent) -> bool {
        match (self.kind, event) {
            (
                WidgetOverlayKind::Completions,
                UiEvent::List(_, ListViewEvent::SelectionChanged { idx }),
            ) => self
                .widget_as_mut::<Completions>()
                .map(|completions| completions.selected_idx = *idx)
                .is_some(),
            (WidgetOverlayKind::RichTextPopup, UiEvent::ScrollOffsetChanged { new_offset, .. }) => {
                self.widget_as_mut::<RichTextPopup>()
                    .map(|popup| popup.scroll_top = *new_offset)
                    .is_some()
            }
            (WidgetOverlayKind::FormDialog, UiEvent::Form(_, FormEvent::FocusChanged { id })) => {
                self.widget_as_mut::<FormDialog>()
                    .and_then(|dialog| dialog.form.as_mut())
                    .map(|form| form.focused_field = Some(*id))
                    .is_some()
            }
            _ => false,
        }
    }
}

/// The event [`InteractionEngine::dyn_widget_dispatch_with_focus`] hands
/// a widget: one its caller already routed, or a raw one to route against
/// the widget's own layout.
enum DispatchInput<'e> {
    Routed(RoutedEvent),
    Raw(&'e UiEvent),
}

/// How [`InteractionEngine::dyn_widget_dispatch_with_focus`] treats a
/// widget's focus: whether it is part of the backend's focus tree, and so
/// whether its `request_focus` moves real focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DispatchFocus {
    /// A layout-tree leaf: focus is the backend's, and a focus request
    /// moves it.
    Tree,
    /// A popup floating over the focused editor: it never takes focus
    /// from it, so its focus request is dropped.
    Popup,
    /// A modal dialog: the dialog is the whole world while it is open, so
    /// every part of it holds focus.
    Modal,
}

/// What a content-bearing [`Overlay::Float`] embeds in the float's own
/// [`quadraui::FloatLayout::content_bounds`]: an arbitrary [`LayoutNode`]
/// subtree ([`InteractionEngine::show_popover_layout`]).
enum FloatContent {
    /// An arbitrary [`LayoutNode`] subtree, painted and routed through the
    /// shared [`LayoutContent`] — the same embedding
    /// [`Overlay::LayoutDialog`] uses for its own content. See
    /// [`InteractionEngine::show_popover_layout`]'s own doc.
    Layout(Box<LayoutContent>),
}

/// A modal [`Dialog`] whose body hosts an arbitrary [`LayoutNode`] subtree
/// — opened via [`InteractionEngine::open_layout_dialog`]. The dialog's
/// own title/button chrome paints through the widget contract exactly as
/// for any other dialog; the subtree is painted into the
/// [`quadraui::DialogInput::ContentSlot`] hole the dialog reserves for it
/// (see [`Self::content_bounds`]).
struct LayoutDialog {
    /// The chrome descriptor: title, body text lines above the content
    /// slot, buttons, severity.
    dialog: Dialog,
    /// The embedded subtree.
    content: LayoutContent,
    /// The content slot's requested size — see [`DialogContentSize`].
    size: DialogContentSize,
    /// The button rects the most recent [`InteractionEngine::render_overlays`]
    /// laid out, cached so [`InteractionEngine::tab_stops`] (which has no
    /// `Backend` of its own to re-measure with) can report the dialog's
    /// own buttons as Tab stops alongside the subtree's.
    button_stops: RefCell<Vec<(WidgetId, Rect)>>,
}

/// The size a [`InteractionEngine::open_layout_dialog`] dialog's own
/// content slot asks for, in the backend's own coordinate units (cells on
/// TUI, pixels elsewhere). `None` on either axis takes that axis's
/// default: half the viewport's width clamped to 30..64 characters (the
/// same band [`FormDialog`] sizes itself in) and a third of the
/// viewport's height. Both axes are additive — a caller that wants the
/// defaults passes [`Default::default`].
#[derive(Debug, Clone, Copy, Default)]
pub struct DialogContentSize {
    /// Full dialog-box width, chrome included.
    pub width: Option<f32>,
    /// Height of the content slot alone, excluding the dialog's own
    /// title/body-text/button chrome.
    pub height: Option<f32>,
}

/// What [`dispatch_layout_dialog`] resolved an event to.
enum LayoutDialogOutcome {
    /// The user activated the dialog button with this id (clicked it,
    /// pressed Enter/Space on it while focused, or pressed Escape with
    /// it as the cancel/default fallback). The caller closes the dialog
    /// and emits [`UiEvent::MessageDialogResolved`].
    Resolved(WidgetId),
    /// The dialog (or its content subtree) consumed the event.
    Claimed(quadraui::Reaction),
    /// Nothing about this event concerns the dialog — a window-lifecycle
    /// event, an async `User(..)` payload, a `MouseMoved` — so it must
    /// keep flowing to the app's own handler even while the modal is up.
    Ignored,
}

impl LayoutDialog {
    /// The chrome descriptor with the content subtree's slot filled in:
    /// a [`quadraui::DialogInput::ContentSlot`] carrying this dialog's
    /// requested width/height, so the widget contract reserves the hole
    /// the subtree paints into and sizes the box around it.
    fn paint_descriptor(&self) -> Dialog {
        Dialog {
            input: Some(quadraui::DialogInput::ContentSlot(
                quadraui::DialogContentSlot {
                    height: self.size.height,
                    width: self.size.width,
                },
            )),
            ..self.dialog.clone()
        }
    }

    /// The dialog's full layout for `backend`'s current viewport, with a
    /// body slot tall enough for the body text lines *plus* the content
    /// subtree. Resolved through the widget contract, the "one layout fn,
    /// two callers" pattern, so paint and hit-test can never disagree.
    fn layout(&self, backend: &dyn Backend) -> quadraui::DialogLayout {
        backend
            .layout_primitive(viewport_rect(backend), &self.paint_descriptor())
            .layout
    }

    /// The slot the content subtree paints into — the
    /// [`quadraui::DialogInput::ContentSlot`] hole
    /// [`Self::paint_descriptor`] reserves, which the dialog itself
    /// leaves blank.
    fn content_bounds(&self, layout: &quadraui::DialogLayout) -> Rect {
        layout.input_bounds.unwrap_or(layout.body_bounds)
    }

    /// Paints the dialog chrome and then the content subtree, caching
    /// this frame's button rects for [`InteractionEngine::tab_stops`].
    /// Returns [`LayoutContent::render`]'s own seeded-leaf result.
    ///
    /// Passes [`quadraui::Dialog::default_button_id`] as [`LayoutContent::render`]'s
    /// preferred extra stop, so a content subtree with nothing focusable of its own
    /// seeds keyboard focus onto the default button rather than `visible_buttons`'
    /// first entry — keeping a painted dialog's Enter answer the same as an
    /// unpainted one's (`dispatch_layout_dialog`'s own fallback).
    fn render(&self, backend: &mut dyn Backend) -> Option<(WidgetId, Rect, Rc<dyn DynWidget>)> {
        let layout = self.layout(backend);
        let surface_bg = backend.theme().surface_bg;
        backend.draw_dyn(viewport_rect(backend), &self.paint_descriptor(), &());
        let stops: Vec<(WidgetId, Rect)> = layout
            .visible_buttons
            .iter()
            .map(|b| (b.id, b.bounds))
            .collect();
        let content_area = self.content_bounds(&layout);
        let default_button = self.dialog.default_button_id().copied();
        let seeded = self
            .content
            .render(backend, content_area, &stops, default_button, surface_bg);
        *self.button_stops.borrow_mut() = stops;
        seeded
    }

    /// [`quadraui::Dialog::cancel_button_id`], falling back to
    /// [`quadraui::Dialog::default_button_id`] and then to the last
    /// button — Escape's "there's always something to resolve to"
    /// fallback, the same order [`FormDialog`] uses.
    fn cancel_or_default_button_id(&self) -> Option<WidgetId> {
        self.dialog
            .buttons
            .iter()
            .find(|b| b.is_cancel)
            .or_else(|| self.dialog.buttons.iter().find(|b| b.is_default))
            .or_else(|| self.dialog.buttons.last())
            .map(|b| b.id)
    }
}

/// Clears `backend`'s keyboard focus when it names one of `content`'s own
/// leaves — called as a content-bearing overlay closes, so the id of a
/// leaf that no longer paints anywhere can't outlive it as "the focused
/// widget" (leaving the main tree with a focused id none of its own tab
/// stops match, and so no focus ring and no focus-scoped key routing at
/// all). Leaves focus alone when it already points at something outside
/// the overlay.
fn release_content_focus(backend: &mut dyn Backend, content: &LayoutContent) {
    let focused = backend.focus_tree().focused_id().copied();
    let inside = focused.is_some_and(|id| content.tab_stops().iter().any(|(stop, _)| *stop == id));
    if inside {
        backend.set_focus(None);
    }
}

/// [`InteractionEngine::dispatch_overlays`]'s own routing for an open
/// [`Overlay::LayoutDialog`], as a free function so it can run while the
/// overlay stack is immutably borrowed (closing the dialog needs
/// `&mut self`, so the caller acts on [`LayoutDialogOutcome::Resolved`]
/// only after that borrow ends).
///
/// Precedence: a click on a dialog button resolves it; Enter/Space on a
/// keyboard-focused button does the same; every other input event routes
/// into the content subtree first ([`LayoutContent::dispatch`]); an Escape
/// the subtree had no use for resolves the dialog to its cancel/default
/// button, and an Enter the subtree had no use for — including when the
/// subtree has no focusable leaf at all — resolves it to its default
/// button. Any input event none of that claims is still swallowed — this
/// is a modal, so a click outside it or a key with no meaning must not
/// reach the tree painted underneath — while every non-input event
/// ([`LayoutDialogOutcome::Ignored`]) keeps flowing to the app's own
/// handler.
fn dispatch_layout_dialog(
    dialog: &LayoutDialog,
    event: &UiEvent,
    engine: &InteractionEngine,
    backend: &mut dyn Backend,
    sink: &mut dyn EventSink,
) -> LayoutDialogOutcome {
    use quadraui::Reaction;

    let buttons = dialog.button_stops.borrow().clone();
    let claimed = |reaction: Option<Reaction>| {
        LayoutDialogOutcome::Claimed(reaction.unwrap_or(Reaction::Continue))
    };
    match event {
        UiEvent::MouseDown { position, .. }
        | UiEvent::MouseUp { position, .. }
        | UiEvent::DoubleClick { position, .. }
        | UiEvent::Scroll { position, .. } => {
            let position = *position;
            if matches!(
                event,
                UiEvent::MouseDown { .. } | UiEvent::DoubleClick { .. }
            ) {
                let layout = dialog.layout(backend);
                if let quadraui::DialogHit::Button(id) = layout.hit_test(position.x, position.y) {
                    return LayoutDialogOutcome::Resolved(id);
                }
            }
            claimed(
                dialog
                    .content
                    .dispatch(event, &buttons, engine, backend, sink),
            )
        }
        UiEvent::KeyPressed { key, .. } => {
            let activates = matches!(key, Key::Named(NamedKey::Enter) | Key::Char(' '));
            if activates {
                let focused = backend.focus_tree().focused_id().copied();
                let on_button = focused.filter(|id| buttons.iter().any(|(button, _)| button == id));
                if let Some(id) = on_button {
                    return LayoutDialogOutcome::Resolved(id);
                }
            }
            if let Some(reaction) = dialog
                .content
                .dispatch(event, &buttons, engine, backend, sink)
            {
                return LayoutDialogOutcome::Claimed(reaction);
            }
            if matches!(key, Key::Named(NamedKey::Escape)) {
                if let Some(id) = dialog.cancel_or_default_button_id() {
                    return LayoutDialogOutcome::Resolved(id);
                }
            }
            // Enter with no button focused and nothing in the content subtree
            // claiming it (including a subtree with no focusable leaf at all)
            // still resolves the dialog, to its own default button — the same
            // fallback `Escape` gets above, but to `default_button_id` rather
            // than `cancel_or_default_button_id` since this is the accept path.
            if matches!(key, Key::Named(NamedKey::Enter)) {
                if let Some(id) = dialog.dialog.default_button_id().copied() {
                    return LayoutDialogOutcome::Resolved(id);
                }
            }
            LayoutDialogOutcome::Claimed(Reaction::Continue)
        }
        UiEvent::CharTyped(..) | UiEvent::ClipboardPaste(..) => claimed(
            dialog
                .content
                .dispatch(event, &buttons, engine, backend, sink),
        ),
        _ => LayoutDialogOutcome::Ignored,
    }
}

/// Owns every piece of state the `event -> hit -> semantic` orchestration
/// needs across frames: the current frame's painted hits, an armed
/// divider/scrollbar drag, per-widget text-input cursor cache, and the
/// context-menu controller. A binding's own `AppLogic` impl holds
/// exactly one of these and never needs its own copy of any of this state.
#[derive(Default)]
pub struct InteractionEngine {
    /// Every primitive the binding's most recent [`quadraui::AppLogic::render`]
    /// call painted, in paint order, as a [`PaintedHit`] carrying its id and
    /// the hit-testable layout its backend `draw_*` call returned. A binding
    /// rebuilds this from scratch via [`InteractionEngine::set_hits`] at the
    /// start of every `render` call; [`InteractionEngine::handle`] reads it
    /// to translate an incoming pointer event's screen coordinates into the
    /// `WidgetId` (and finer [`HitDetail`]) it landed on.
    hit_map: RefCell<Vec<PaintedHit>>,
    /// This frame's draggable/drop-target roles, keyed by the same
    /// [`WidgetId`] space [`Self::hit_map`]'s own entries carry —
    /// [`crate::hit::drag_roles_by_widget_id`]'s `WidgetId`-keyed
    /// reshaping of [`crate::wire::DecodeDiagnostics::drag_roles`]'s own
    /// decode-time, `String`-keyed side table. [`Self::set_drag_roles`]
    /// replaces this wholesale, mirroring [`Self::set_hits`]'s own
    /// per-frame lifecycle for [`Self::hit_map`] — unlike
    /// `DecodeDiagnostics::drag_roles`, which accumulates for its whole
    /// session and is never scoped to "painted this frame", this is
    /// cleared (via a `HashMap::new()` call) the moment a binding stops
    /// calling `set_drag_roles` for a given render. Empty until a binding
    /// starts calling [`Self::set_drag_roles`]; no gesture logic reads it
    /// yet — this is the seam a future drag/drop dispatch reads from.
    drag_roles: RefCell<HashMap<WidgetId, DragRole>>,
    /// Armed by a `MouseDown` landing on a split divider — a two-pane
    /// `Split`'s (per [`Self::hit_map`]'s [`PaintedHit::Split`]
    /// hit-testing) or one of an N-way `SplitTree`'s (per
    /// [`PaintedHit::SplitTree`]) — and cleared on the matching `MouseUp`.
    /// While armed, [`InteractionEngine::handle`] turns every `MouseMoved`
    /// into a synthesized `UiEvent::SplitDividerDragged` instead of
    /// forwarding the raw move, so the binding's own event handler never
    /// has to recompute split geometry itself to support divider dragging.
    active_drag: RefCell<Option<ActiveDrag>>,
    /// Armed by a `MouseDown` landing on `HitDetail::ScrollScrollbarThumb`
    /// (per [`Self::hit_map`]'s [`PaintedHit::Scroll`] hit-testing) and
    /// cleared on the matching `MouseUp`. While armed,
    /// [`InteractionEngine::handle`] turns every `MouseMoved` into a
    /// synthesized `UiEvent::ScrollOffsetChanged` instead of forwarding the
    /// raw move, along whichever axis the `Scroll` scrolls (see
    /// [`ScrollDrag::axis`]'s own doc).
    scroll_drag: RefCell<Option<ScrollDrag>>,
    /// Armed by a `MouseDown` landing on a leaf [`Self::drag_roles`] marks
    /// [`DragRole::draggable`], and cleared on the matching `MouseUp` —
    /// see [`crate::drag::GestureDrag`]'s own doc for how this differs
    /// from [`Self::active_drag`]/[`Self::scroll_drag`] above: those two
    /// rewrite the raw `MouseMoved`/`MouseUp` into a replacement
    /// `UiEvent`; this one leaves them untouched and instead dispatches
    /// [`crate::drag::DragGestureWireEvent::DragStarted`]/`DragOver`/
    /// `Dropped` alongside whatever else the same events already produce,
    /// through [`EventSink::dispatch_drag_gesture`].
    gesture_drag: RefCell<Option<GestureDrag>>,
    /// The widget `backend`'s focus manager named as of the last
    /// [`Self::render_overlays`]. [`Self::tab_stops`] leaves it out when
    /// it is a generic leaf with per-child focus stops
    /// ([`quadraui::FocusSpec::Children`]), so Tab reaches the leaf itself
    /// and walks its children before focus moves on — the list a
    /// binding's `AppLogic::extra_tab_stops` returns has no `Backend` to
    /// ask.
    painted_focus: RefCell<Option<WidgetId>>,
    /// The typed values the binding host resolves for containers, keyed by
    /// `WidgetId` and surviving across frames
    /// ([`quadraui::WidgetStateStore`]) — a `Scroll`'s offset, a split's
    /// ratio. [`Self::handle`] writes those values through
    /// [`crate::host`]'s `apply_*` helpers; a binding's own `render` reads
    /// them back (merged with whatever the descriptor pins) through
    /// [`crate::host::resolve_layout_node`]. [`Self::set_hits`] runs the
    /// store's frame sweep every frame.
    widget_state: RefCell<quadraui::WidgetStateStore>,
    /// This engine's claim on the thread's runtime
    /// [`quadraui::WidgetStateStore`], where it keeps every generic
    /// [`DynWidget`] leaf's `Interactive::State` — the store
    /// [`quadraui::DrawsPrimitives::draw_dyn`] hands each widget back at
    /// layout and paint, so a widget paints the state its events left. See
    /// [`WidgetStateOwner`]. [`Self::set_hits`] drops the state of every id
    /// not painted as a `PaintedHit::Widget` that frame and not kept
    /// alive through [`Self::keep_widget_states_alive`].
    widget_states: WidgetStateOwner,
    /// The generic widget states [`Self::keep_widget_states_alive`] asked
    /// the next [`Self::set_hits`] to keep although their widgets did not
    /// paint (an unselected tab's leaves, a scroll child outside the
    /// viewport). Drained by that call.
    kept_widget_states: RefCell<Vec<WidgetId>>,
    /// The one z-ordered overlay stack backing every `show_*`/`dismiss_*`
    /// surface below (context menu, dialog, toast, tooltip, completions,
    /// float, rich-text popup) — see [`Overlay`]'s own doc. Lowest
    /// [`Overlay::rank`] first; [`Self::push_overlay`]/[`Self::remove_overlay`]
    /// are the only places that mutate this directly, so every kind's
    /// own insertion/removal nuance (singleton-replace vs. toast's
    /// replace-by-id) lives in those two methods instead of being
    /// hand-rolled seven times.
    overlays: Vec<Overlay>,
    /// The whole-widget-level hover target — any painted primitive — the
    /// most recent `MouseMoved` landed on, paired
    /// with its [`HitDetail`]. [`InteractionEngine::handle`] compares this
    /// against each new `MouseMoved`'s own `hit_test_painted` result and,
    /// when it changes (by id or by detail alone — e.g. moving from one
    /// tree row to another within the same `Tree`), dispatches a
    /// `UiEvent::MouseLeft` for the old target and a `UiEvent::MouseEntered`
    /// for the new one through `sink`, each carrying its own `HitDetail`
    /// the same way a click would — the hit-tested hover signal a
    /// binding's own toolbar/tree/details-pane hover tooltip needs,
    /// without re-deriving hit-testing from the raw position itself.
    /// `None` once the pointer has left every hoverable primitive.
    hover: RefCell<Option<(WidgetId, HitDetail)>>,
    /// Which corner [`Self::overlays`]' [`Overlay::Toast`] entries stack
    /// in — set by the most recent [`Self::show_toast`] call. Not part of
    /// [`Overlay::Toast`] itself since it applies to the whole group, not
    /// a single toast — showing a second toast in a different corner
    /// moves the whole stack, same caveat [`quadraui::ToastOverlay`]'s
    /// own single-`corner` field already carried.
    toast_corner: ToastCorner,
    /// The id of the [`PaintedHit::Widget`] leaf currently holding a
    /// [`quadraui::interactive::EventHost::capture_pointer`] request, if
    /// any — the generic [`crate::widget_kinds::WIDGET_KINDS`] seam's own
    /// counterpart of [`Self::active_drag`]/[`Self::scrollbar_drag`]/
    /// [`Self::column_drag`]/[`Self::scroll_drag`]. Set by
    /// [`Self::dyn_widget_dispatch`] when a `DynWidget::handle` call
    /// requests capture (e.g. [`CellGrid`]'s own drag-to-extend-selection);
    /// cleared the same way on a release request, and unconditionally on
    /// every `MouseUp` — mirroring those four fields' own "`MouseUp`
    /// always ends it" reset.
    dyn_widget_capture: RefCell<Option<WidgetId>>,
    /// The [`crate::widget_kinds::WIDGET_KINDS`] leaf the pointer was last
    /// over, so a move that leaves it routes a `Leave` there and one that
    /// arrives on another routes an `Enter` (see
    /// [`Self::route_dyn_widget_hover`]).
    dyn_widget_hover: RefCell<Option<WidgetId>>,
    /// The sub-target a `DynWidget` leaf last asked focus for through
    /// [`quadraui::interactive::EventHost::request_focus`], with the leaf's
    /// id. `Backend::set_focus` addresses a whole widget, so the sub-part
    /// lives here; it answers [`EventHost::is_focused`] only while the
    /// backend's focus is still on that same leaf.
    dyn_widget_focus_sub: RefCell<Option<quadraui::FocusAddress>>,
    /// The id `backend`'s focus named at the end of the previous
    /// [`Self::handle`] call: the stop a `FocusChanged` moved away from.
    last_focus_seen: Cell<Option<WidgetId>>,
}

/// What [`InteractionEngine::dispatch_dyn_widget_click`] resolved —
/// mirrors the `Option<UiEvent>` / `attach_hit` pair its caller already
/// threads through every other `detail` arm, bundled with the `Reaction`s
/// produced along the way (an `EventCx::emit`ted event's own dispatch, or
/// the bare `Redraw` [`quadraui::Handled::Consumed`] asks for) so the
/// caller folds exactly one value into its own running `Reaction`, same
/// as [`InteractionEngine::scroll_focused_child_into_view`]'s return.
struct DynWidgetClickOutcome {
    /// Replacement semantic event, when [`DynWidget::handle`] resolved one
    /// ([`quadraui::Handled::Event`]) — the caller swaps it in for the raw
    /// `MouseDown`/`DoubleClick` and stops attaching the raw hit, mirroring
    /// every other semantic substitution in [`InteractionEngine::handle`].
    event: Option<UiEvent>,
    /// `true` for [`quadraui::Handled::Consumed`]: the click changed the
    /// widget's own state with no event to route, so the caller still
    /// swallows the raw click (same as `event.is_some()`) but has nothing
    /// to swap `event` for.
    consumed: bool,
    /// Every `Reaction` already dispatched/resolved by this call.
    reaction: quadraui::Reaction,
    /// The focus the widget asked for while handling the event, whatever
    /// [`DispatchFocus`] it was dispatched under.
    focus_request: Option<quadraui::FocusAddress>,
}

/// The pointer-click facts [`InteractionEngine::handle`] has already
/// resolved by the time a hit reaches
/// [`InteractionEngine::dispatch_dyn_widget_click`] — bundled into one
/// value so that method stays under `clippy::too_many_arguments` without
/// losing any of them.
struct PointerClick {
    position: Point,
    button: MouseButton,
    modifiers: Modifiers,
    double_click: bool,
}

impl Default for DynWidgetClickOutcome {
    fn default() -> Self {
        Self {
            event: None,
            consumed: false,
            reaction: quadraui::Reaction::Continue,
            focus_request: None,
        }
    }
}

/// What [`InteractionEngine::route_widget_popups`] did with an event.
enum PopupOutcome {
    /// An open popup claimed the event; nothing under it sees it.
    Claimed(quadraui::Reaction),
    /// No popup claimed it; routing carries on, with this side effect (a
    /// dismissal's or a hover's answer) folded into the result.
    Unclaimed(quadraui::Reaction),
}

impl PopupOutcome {
    fn reaction(&self) -> quadraui::Reaction {
        match self {
            Self::Claimed(r) | Self::Unclaimed(r) => *r,
        }
    }

    fn exits(&self) -> bool {
        matches!(self.reaction(), quadraui::Reaction::Exit)
    }
}

/// [`EventCx::emit`]/[`EventCx::request_focus`]/[`EventCx::request_redraw`]'s
/// outbox for one [`DynWidget::handle`] call — mirrors `quadraui::runtime`'s
/// own private `WidgetHostIntents`/`WidgetEventHost` pair (the reference
/// impl backing the same trait for the widget-contract routing engine):
/// recording what the widget asked for here, rather than reaching for
/// `backend`/`sink` directly from inside [`DynWidgetEventHost`]'s own
/// methods, sidesteps a second concurrent borrow of either while
/// [`DynWidget::handle`] itself still holds `&mut dyn Any` into the
/// thread's [`quadraui::WidgetStateStore`].
#[derive(Default)]
struct DynWidgetIntents {
    focus_request: Option<quadraui::FocusAddress>,
    redraw: bool,
    emitted: Vec<UiEvent>,
    /// Set by [`EventHost::capture_pointer`] — [`InteractionEngine::dyn_widget_dispatch`]
    /// applies this onto [`InteractionEngine::dyn_widget_capture`].
    capture_requested: bool,
    /// Set by [`EventHost::release_pointer`] — same application site as
    /// [`Self::capture_requested`].
    release_requested: bool,
}

/// [`EventHost`] impl backing one [`DynWidget::handle`] call, scoped to a
/// `LeafDescriptor::Widget` leaf's event dispatch. `set_cursor` is a
/// no-op — not wired yet rather than impossible: this engine has no
/// generic per-widget cursor-shape tracking outside its own bespoke drag
/// state machines (`Self::active_drag` and friends), and no
/// `WIDGET_KINDS` member calls it yet. `capture_pointer`/`release_pointer`
/// record an intent rather than touching [`InteractionEngine::dyn_widget_capture`]
/// directly, same reason `request_focus` records one instead of calling
/// `backend.set_focus` — this host has no `&mut InteractionEngine` to
/// reach either.
struct DynWidgetEventHost<'a> {
    units: quadraui::primitive::Units,
    /// The focused leaf and sub-part when this call began — see
    /// [`InteractionEngine::dyn_widget_focus`].
    focused: Option<quadraui::FocusAddress>,
    /// Every part of the widget holds focus — a modal dialog, which is
    /// the whole world while it is open (see [`DispatchFocus::Modal`]).
    whole_world: bool,
    intents: &'a mut DynWidgetIntents,
}

impl EventHost for DynWidgetEventHost<'_> {
    fn is_focused(&self, id: &WidgetId, sub: Option<quadraui::interactive::SubTarget>) -> bool {
        self.whole_world || self.focused == Some((*id, sub))
    }

    fn request_focus(&mut self, id: &WidgetId, sub: Option<quadraui::interactive::SubTarget>) {
        self.intents.focus_request = Some((*id, sub));
    }

    fn capture_pointer(&mut self, _id: &WidgetId) {
        self.intents.capture_requested = true;
    }

    fn release_pointer(&mut self) {
        self.intents.release_requested = true;
    }

    fn set_cursor(&mut self, _cursor: PointerShape) {}

    fn request_redraw(&mut self) {
        self.intents.redraw = true;
    }

    fn emit(&mut self, event: UiEvent) {
        self.intents.emitted.push(event);
    }

    fn units(&self) -> quadraui::primitive::Units {
        self.units
    }
}

/// The `(area, widget)` of the [`PaintedHit::Widget`] painted under `id`
/// this frame, or `None` if no such hit exists (including a stale `id`
/// from a previous frame's hit map). `widget` is an `Rc` clone, same
/// reason [`PaintedHit::Widget`]'s own field is one — see that field's
/// doc.
fn dyn_widget_hit(hit_map: &[PaintedHit], id: WidgetId) -> Option<(Rect, Rc<dyn DynWidget>)> {
    hit_map.iter().find_map(|hit| match hit {
        PaintedHit::Widget {
            id: hit_id,
            area,
            widget,
        } if *hit_id == id => Some((*area, Rc::clone(widget))),
        _ => None,
    })
}

/// The id of the first enabled, leaf (no `submenu`) item on any
/// [`quadraui::AppMenu`] painted this frame whose own
/// [`quadraui::primitives::context_menu::ContextMenuItem::key_equivalent`]
/// matches `key`/`modifiers` — walking every top-level menu's items and
/// nested submenus, in order, across every painted `menu_bar` leaf.
///
/// Ctrl and Cmd both count as the accelerator's one "primary" modifier,
/// folded together on every platform: an item written `"Ctrl+K"` fires on
/// a real Cmd+K press too, and one written `"Cmd+K"` fires on a real
/// Ctrl+K press — on macOS Cmd is the idiom a user actually presses, and
/// elsewhere it's Ctrl, so an app need not special-case either to get the
/// other for free. `shift`/`alt` still have to match exactly, and the
/// binding has to parse ([`quadraui::accelerator::parse_binding`]) to be
/// considered at all — an unparseable `key_equivalent` literal never
/// matches, the same as it never registers as a real accelerator either.
fn menu_key_equivalent_match(
    hit_map: &[PaintedHit],
    key: &Key,
    modifiers: &Modifiers,
) -> Option<WidgetId> {
    fn find_in(
        items: &[ContextMenuItem],
        key_name: &str,
        modifiers: &Modifiers,
    ) -> Option<WidgetId> {
        let pressed_primary = modifiers.ctrl || modifiers.cmd;
        for item in items {
            if let Some(sub) = &item.submenu {
                if let Some(found) = find_in(sub, key_name, modifiers) {
                    return Some(found);
                }
                continue;
            }
            let (Some(id), Some(accelerator)) = (item.id, &item.key_equivalent) else {
                continue;
            };
            if item.disabled {
                continue;
            }
            let Some(parsed) = quadraui::accelerator::parse_binding(&accelerator.binding) else {
                continue;
            };
            let parsed_primary = parsed.modifiers.ctrl || parsed.modifiers.cmd;
            if parsed_primary == pressed_primary
                && parsed.modifiers.shift == modifiers.shift
                && parsed.modifiers.alt == modifiers.alt
                && parsed.key == key_name
            {
                return Some(id);
            }
        }
        None
    }

    let key_name = quadraui::accelerator::key_to_binding_name(key);
    hit_map.iter().find_map(|hit| {
        let PaintedHit::Widget { widget, .. } = hit else {
            return None;
        };
        let menu = widget.as_any().downcast_ref::<quadraui::AppMenu>()?;
        menu.menus
            .iter()
            .find_map(|def| find_in(&def.items, &key_name, modifiers))
    })
}

thread_local! {
    /// The [`WidgetStateOwner`] whose states the thread's runtime
    /// [`quadraui::WidgetStateStore`] holds right now; `0` for none.
    static ACTIVE_STATE_OWNER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Every other owner's states, set aside while another owner's are in
    /// the thread's store.
    static STASHED_STATES: RefCell<HashMap<u64, quadraui::WidgetStateStore>> =
        RefCell::new(HashMap::new());
}

/// One engine's widget states in the thread's runtime
/// [`quadraui::WidgetStateStore`]. Paint reads that one store, so only one
/// engine's states live in it at a time: [`Self::activate`] sets the
/// current owner's aside and puts this one's back. An engine activates
/// whenever it paints, routes an event or records a frame, so a
/// host that builds a new app on a thread whose earlier app is still
/// alive (or not yet collected) paints and routes the new app from its
/// own states. Dropping the owner drops its states.
struct WidgetStateOwner {
    token: u64,
}

impl Default for WidgetStateOwner {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            token: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }
}

/// Puts owner `token`'s states in the thread's store (`0` names the
/// thread's own, unowned states), setting aside whichever owner's were
/// there, and returns that owner's token.
fn activate_state_owner(token: u64) -> u64 {
    let current = ACTIVE_STATE_OWNER.with(|active| active.replace(token));
    if current != token {
        STASHED_STATES.with(|stash| {
            let mut stash = stash.borrow_mut();
            let mine = stash.remove(&token).unwrap_or_default();
            let theirs = quadraui::with_widget_states(|store| std::mem::replace(store, mine));
            stash.insert(current, theirs);
        });
    }
    current
}

impl WidgetStateOwner {
    /// Puts this owner's states in the thread's store, setting aside
    /// whichever owner's were there.
    fn activate(&self) {
        activate_state_owner(self.token);
    }

    /// Runs `f` against this owner's states.
    fn with<R>(&self, f: impl FnOnce(&mut quadraui::WidgetStateStore) -> R) -> R {
        self.activate();
        quadraui::with_widget_states(f)
    }
}

impl Drop for WidgetStateOwner {
    fn drop(&mut self) {
        let active = ACTIVE_STATE_OWNER.with(|active| active.get() == self.token);
        if active {
            ACTIVE_STATE_OWNER.with(|active| active.set(0));
            quadraui::with_widget_states(|store| store.clear());
        } else {
            STASHED_STATES.with(|stash| stash.borrow_mut().remove(&self.token));
        }
    }
}

/// Gap (in the backend's own units) between an anchor's edge and a
/// tooltip's own edge, in [`InteractionEngine::tooltip_layout`].
///
/// On a cell grid the gap is `line_height` — a whole row, TUI's own
/// smallest unit, since a terminal has no sub-row gap to give a tooltip
/// instead. On a pixel backend the gap is [`TOOLTIP_PIXEL_MARGIN`]: a
/// `Toolbar` button's anchor is the painted pill itself (see
/// [`quadraui::interactive::Interactive::sub_region_anchor`]), so a
/// margin on the scale of a whole text line would push the tooltip well
/// past the bottom of a band taller than the button, covering whatever
/// sits directly under the band.
fn tooltip_anchor_margin(cell_grid: bool, line_height: f32) -> f32 {
    if cell_grid {
        line_height
    } else {
        TOOLTIP_PIXEL_MARGIN
    }
}

/// See [`tooltip_anchor_margin`]: a few pixels of breathing room below
/// the anchor on a pixel backend, not a full text line.
const TOOLTIP_PIXEL_MARGIN: f32 = 4.0;

impl InteractionEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// The current frame's painted hits, for a binding that needs direct
    /// read access (e.g. to resolve a tree's scrollbar state for its own
    /// tests or diagnostics) beyond what [`InteractionEngine::handle`] and
    /// [`InteractionEngine::tab_stops`] already expose.
    pub fn hit_map(&self) -> Ref<'_, Vec<PaintedHit>> {
        self.hit_map.borrow()
    }

    /// This frame's draggable/drop-target roles, keyed by [`WidgetId`] —
    /// the [`Self::drag_roles`] field's own read access, mirroring
    /// [`Self::hit_map`]'s. `None` entries mean "this id has no recorded
    /// role" rather than appearing with [`DragRole::default`] — a leaf
    /// never seen by [`Self::set_drag_roles`] (including every binding
    /// that never calls it at all) simply has no key here.
    pub fn drag_roles(&self) -> Ref<'_, HashMap<WidgetId, DragRole>> {
        self.drag_roles.borrow()
    }

    /// Replaces this frame's retained draggable/drop-target roles,
    /// keyed by [`WidgetId`] (see [`crate::hit::drag_roles_by_widget_id`]
    /// for building one from [`crate::wire::DecodeDiagnostics::drag_roles`]'s
    /// own decode-time, `String`-keyed table). Call once per render,
    /// alongside [`Self::set_hits`] — this is a sibling call, not folded
    /// into `set_hits` itself, so a binding that never decodes a drag
    /// role (the common case today) keeps calling `set_hits` exactly as
    /// before. No gesture logic reads [`Self::drag_roles`] yet.
    pub fn set_drag_roles(&self, drag_roles: HashMap<WidgetId, DragRole>) {
        *self.drag_roles.borrow_mut() = drag_roles;
    }

    /// This engine's own store of container state — a split's ratio, a
    /// `Scroll`'s offset — which [`Self::handle`] writes and
    /// [`crate::host::resolve_layout_node`] reads back right before a
    /// binding's `render` paints.
    pub fn widget_state(&self) -> &RefCell<quadraui::WidgetStateStore> {
        &self.widget_state
    }

    /// Runs `f` against this engine's generic widget states: every
    /// [`crate::layout::LeafDescriptor::Widget`] leaf's and open widget
    /// overlay's `Interactive::State`, keyed by the widget's own id (else
    /// its leaf id).
    pub fn with_widget_states<R>(&self, f: impl FnOnce(&mut quadraui::WidgetStateStore) -> R) -> R {
        self.widget_states.with(f)
    }

    /// Replaces this frame's painted hits. Call once per render, after the
    /// binding's own paint pass (`draw_bands`/`paint_layout`) has fully
    /// populated `hits`.
    ///
    /// Also runs [`Self::widget_state`]'s frame sweep
    /// ([`quadraui::WidgetStateStore::gc`]), which keeps every value the
    /// binding host resolved this frame, and drops the
    /// [`Self::widget_states`] of every generic widget neither painted this
    /// frame nor open as an overlay.
    pub fn set_hits(&self, hits: Vec<PaintedHit>) {
        self.widget_state.borrow_mut().gc();
        let live_dyn_widgets: Vec<WidgetId> = hits
            .iter()
            .filter_map(|hit| match hit {
                PaintedHit::Widget { id, widget, .. } => Some(dyn_state_key(*id, widget.as_ref())),
                _ => None,
            })
            .collect();
        let mut live_dyn_widgets = live_dyn_widgets;
        for overlay in &self.overlays {
            let content = match overlay {
                Overlay::Float(_, _, Some(FloatContent::Layout(content))) => content,
                Overlay::LayoutDialog(embedded) => &embedded.content,
                _ => continue,
            };
            live_dyn_widgets.extend(content.hits.borrow().iter().filter_map(|hit| match hit {
                PaintedHit::Widget { id, .. } => Some(*id),
                _ => None,
            }));
        }
        live_dyn_widgets.extend(self.overlay_widget_ids());
        live_dyn_widgets.append(&mut self.kept_widget_states.borrow_mut());
        self.widget_states
            .with(|states| states.retain(|id| live_dyn_widgets.contains(id)));
        *self.hit_map.borrow_mut() = hits;
    }

    /// Keeps the generic widget states keyed by `ids` through the next
    /// [`Self::set_hits`], although their widgets do not paint this frame:
    /// a subtree a container hides for now (an unselected tab entry, a
    /// scroll child outside the viewport) gets its selection, scroll and
    /// expansion back unchanged when it shows again.
    pub fn keep_widget_states_alive(&self, ids: impl IntoIterator<Item = WidgetId>) {
        self.kept_widget_states.borrow_mut().extend(ids);
    }

    /// The [`quadraui::interactive::StateSummary`] the generic widget
    /// painted this frame under `id` (its own id, or the id of the leaf it
    /// painted in) reports for its own state, or `None` when no painted
    /// widget answers to `id`.
    pub fn widget_state_summary(
        &self,
        id: WidgetId,
    ) -> Option<quadraui::interactive::StateSummary> {
        let (key, widget) = self.hit_map.borrow().iter().find_map(|hit| match hit {
            PaintedHit::Widget {
                id: leaf, widget, ..
            } => {
                let key = dyn_state_key(*leaf, widget.as_ref());
                (key == id || *leaf == id).then(|| (key, Rc::clone(widget)))
            }
            _ => None,
        })?;
        Some(
            self.widget_states
                .with(|states| widget.state_summary(states.get(&key))),
        )
    }

    /// Makes tab `index` the active tab of the tab bar painted this frame
    /// under id `id` (a `"tab_bar"` leaf or a tab group's strip), the way a
    /// click on that tab would — see [`Self::follow_widget_event`].
    pub fn activate_tab(&self, id: WidgetId, index: usize) {
        self.follow_widget_event(&UiEvent::TabBar(id, TabBarEvent::TabActivated { index }));
    }

    /// Hands `event` — one the app (or a test harness) delivered rather
    /// than a widget emitting it — to every widget painted this frame
    /// through [`DynWidget::follow_event`], so a widget it names updates
    /// its uncontrolled state as if it had produced the event itself.
    fn follow_widget_event(&self, event: &UiEvent) {
        let painted: Vec<(WidgetId, Rc<dyn DynWidget>)> = self
            .hit_map
            .borrow()
            .iter()
            .filter_map(|hit| match hit {
                PaintedHit::Widget { id, widget, .. } => {
                    Some((dyn_state_key(*id, widget.as_ref()), Rc::clone(widget)))
                }
                _ => None,
            })
            .collect();
        self.widget_states.with(|states| {
            for (key, widget) in &painted {
                widget.follow_event(states.state_for(*key, widget.as_ref()), event);
            }
        });
    }

    /// Runs `paint` — a binding's paint pass over its tree
    /// ([`crate::render::paint_layout`] and friends) — with this engine's
    /// per-widget state installed as the store
    /// [`quadraui::DrawsPrimitives::draw_dyn`] paints from, so every generic
    /// leaf paints from the state its own event handling walked: a text
    /// input's caret, a palette's query caret, a picker's highlight.
    /// Whatever the thread's store held before is put back afterwards,
    /// also when `paint` unwinds.
    pub fn paint_with_widget_state<R>(&self, paint: impl FnOnce() -> R) -> R {
        struct Restore(u64);
        impl Drop for Restore {
            fn drop(&mut self) {
                activate_state_owner(self.0);
            }
        }
        let _restore = Restore(activate_state_owner(self.widget_states.token));
        paint()
    }

    /// Inserts `overlay` into [`Self::overlays`] at the position
    /// [`Overlay::rank`] fixes for its kind, after removing any existing
    /// entry [`Overlay::same_kind`] with it: each `show_*` replaces only
    /// its own kind, so dialog kinds sharing a rank stack.
    fn push_overlay(&mut self, overlay: Overlay) {
        self.overlays.retain(|o| !overlay.same_kind(o));
        let rank = overlay.rank();
        let at = self
            .overlays
            .iter()
            .take_while(|o| o.rank() <= rank)
            .count();
        self.overlays.insert(at, overlay);
    }

    /// Removes the first entry matching `pred` (there is at most one,
    /// except for [`Overlay::Toast`], where a caller's own predicate
    /// narrows to a single id), returning it. Backs every `dismiss_*`/
    /// `close_*` method below — each supplies its own kind/id match, so
    /// the removal itself lives in one place instead of seven near-copies
    /// of `Option::take`/`Vec::retain`.
    fn remove_overlay(&mut self, pred: impl Fn(&Overlay) -> bool) -> Option<Overlay> {
        let idx = self.overlays.iter().position(pred)?;
        Some(self.overlays.remove(idx))
    }

    /// The modal dialog (message, form or layout) on top of
    /// [`Self::overlays`], if any — the only one that paints, takes input
    /// and reports Tab stops.
    fn top_modal_dialog(&self) -> Option<TopModalDialog> {
        self.overlays.iter().rev().find_map(|o| match o {
            Overlay::Widget(entry) if entry.kind.is_modal() => {
                Some(TopModalDialog::Widget(entry.kind))
            }
            Overlay::LayoutDialog(_) => Some(TopModalDialog::Layout),
            _ => None,
        })
    }

    /// Whether a `Custom`-style context-menu popup opened via
    /// [`Self::open_context_menu`] is currently open — `false` for a
    /// `Native`-style one (AppKit owns that popup's own state) and when
    /// nothing is open, mirroring [`ContextMenuController::is_open`].
    fn context_menu_open(&self) -> bool {
        self.overlays
            .iter()
            .any(|o| matches!(o, Overlay::ContextMenu(c) if c.is_open()))
    }

    /// Closes the open context-menu popup (if any), via its own
    /// [`ContextMenuController::close`].
    fn close_context_menu(&mut self, backend: &mut dyn Backend) {
        if let Some(Overlay::ContextMenu(controller)) = self
            .overlays
            .iter_mut()
            .find(|o| matches!(o, Overlay::ContextMenu(_)))
        {
            controller.close(backend);
        }
    }

    /// Closes the open context-menu popup without dispatching any event.
    /// Returns whether one was actually open to close.
    pub fn dismiss_context_menu(&mut self, backend: &mut dyn Backend) -> bool {
        let was_open = self.context_menu_open();
        if was_open {
            self.close_context_menu(backend);
        }
        was_open
    }

    /// Builds an anchored [`ContextMenu`] from `items` and opens it at `at`,
    /// seeding its keyboard selection on the first selectable item — the
    /// full "build the popup, open it" sequence behind a binding's own
    /// `show_context_menu` surface, so that surface only has to decode its
    /// own wire format into `items` before calling this. Reuses the
    /// [`Overlay::ContextMenu`] entry already in [`Self::overlays`] (if
    /// any) rather than always pushing a fresh one, so calling this twice
    /// in a row still goes through the SAME [`ContextMenuController::open`]
    /// call a persisted controller would have, including whatever
    /// close-the-old-one-first behaviour that method's own `Native` path
    /// performs internally.
    pub fn open_context_menu(
        &mut self,
        items: Vec<ContextMenuItem>,
        at: Point,
        backend: &mut dyn Backend,
    ) {
        let anchor = Rect::new(at.x, at.y, 0.0, 0.0);
        self.open_context_menu_at(items, anchor, ContextMenuPlacement::AnchorPoint, backend);
    }

    /// [`Self::open_context_menu`] anchored to a trigger rect (e.g. a toolbar
    /// button): `placement` `Below`/`Above` opens flush against that edge,
    /// flipping when there's no room ([`ContextMenuController::open_at`]).
    pub fn open_context_menu_at(
        &mut self,
        items: Vec<ContextMenuItem>,
        anchor: Rect,
        placement: ContextMenuPlacement,
        backend: &mut dyn Backend,
    ) {
        let mut menu = ContextMenu {
            id: WidgetId::new("qui-context-menu"),
            items,
            selected_idx: 0,
            bg: None,
            placement,
            glyphs: Default::default(),
        };
        menu.selected_idx = menu.first_selectable();
        if let Some(Overlay::ContextMenu(controller)) = self
            .overlays
            .iter_mut()
            .find(|o| matches!(o, Overlay::ContextMenu(_)))
        {
            controller.open_at(menu, anchor, backend);
            return;
        }
        let mut controller = ContextMenuController::new();
        controller.open_at(menu, anchor, backend);
        self.push_overlay(Overlay::ContextMenu(controller));
    }

    /// The context-menu popup's own event routing, forwarded to whatever
    /// [`Overlay::ContextMenu`] entry is in [`Self::overlays`] — `Ignored`
    /// immediately when none is, same contract
    /// [`ContextMenuController::handle`] already promises.
    fn dispatch_context_menu(
        &mut self,
        event: &UiEvent,
        backend: &mut dyn Backend,
    ) -> ContextMenuOutcome {
        match self.overlays.iter_mut().find_map(|o| match o {
            Overlay::ContextMenu(c) => Some(c),
            _ => None,
        }) {
            Some(controller) => controller.handle(event, backend),
            None => ContextMenuOutcome::Ignored,
        }
    }

    /// Whether a message dialog opened via [`Self::open_message_dialog`]
    /// is currently open.
    pub fn dialog_open(&self) -> bool {
        self.widget_overlay(WidgetOverlayKind::MessageDialog)
            .is_some()
    }

    /// Opens an in-canvas message/alert/confirm dialog built from `opts`,
    /// pushing its bounds onto the backend's [`quadraui::ModalStack`] (via
    /// [`quadraui::Backend::modal_stack_handle`]) so other modal-aware code
    /// gets the same hit-test precedence an open context menu already has.
    /// Replaces any message dialog already open; stacks above an open
    /// form or layout dialog ([`Overlay::LayoutDialog`]). Also closes an open
    /// `"menu_bar"` dropdown or context-menu popup, if either is open: the
    /// dialog paints on top of both (its [`Overlay::Widget`] entry's
    /// [`Overlay::rank`] is higher than [`Overlay::ContextMenu`]'s), and
    /// [`Self::handle`] now routes the dialog ahead of both, so a popup
    /// left open underneath would be unreachable input it still holds
    /// precedence over. Call from a binding's own `show_message_dialog`
    /// surface.
    pub fn open_message_dialog(&mut self, opts: MessageDialogOptions, backend: &mut dyn Backend) {
        self.close_message_dialog(backend);
        if self.context_menu_open() {
            self.close_context_menu(backend);
        }
        let dialog = MessageDialog::new(opts);
        let bounds = dialog.bounds(backend);
        backend
            .modal_stack_handle()
            .borrow_mut()
            .push(dialog.dialog.id, bounds);
        self.widget_states
            .with(|states| states.remove(&dialog.dialog.id));
        self.push_overlay(Overlay::Widget(WidgetOverlay::new(
            WidgetOverlayKind::MessageDialog,
            dialog,
            Point::default(),
        )));
    }

    /// Closes the open message dialog (if any), popping its
    /// [`quadraui::ModalStack`] entry. Returns whether a dialog was open to
    /// close. Exposed so a binding's own `show_message_dialog` surface can
    /// offer a programmatic dismiss alongside input-driven resolution
    /// (Enter/Escape/click) — without this, a dialog with no buttons at
    /// all, or one the app wants to tear down from outside input, could
    /// never be cleared. A no-op (returns `false`) if nothing is open.
    pub fn close_message_dialog(&mut self, backend: &mut dyn Backend) -> bool {
        self.close_modal_widget_overlay(WidgetOverlayKind::MessageDialog, backend)
    }

    /// Removes the open modal widget overlay of `kind`, popping its
    /// [`quadraui::ModalStack`] entry and dropping its state. Returns
    /// whether one was open.
    fn close_modal_widget_overlay(
        &mut self,
        kind: WidgetOverlayKind,
        backend: &mut dyn Backend,
    ) -> bool {
        match self.remove_overlay(|o| matches!(o, Overlay::Widget(entry) if entry.kind == kind)) {
            Some(Overlay::Widget(open)) => {
                let id = open.id();
                backend.modal_stack_handle().borrow_mut().pop(&id);
                self.widget_states.with(|states| states.remove(&id));
                true
            }
            _ => false,
        }
    }

    /// The open widget overlay of `kind`, if any.
    fn widget_overlay(&self, kind: WidgetOverlayKind) -> Option<&WidgetOverlay> {
        self.overlays.iter().find_map(|o| match o {
            Overlay::Widget(entry) if entry.kind == kind => Some(entry),
            _ => None,
        })
    }

    fn widget_overlay_mut(&mut self, kind: WidgetOverlayKind) -> Option<&mut WidgetOverlay> {
        self.overlays.iter_mut().find_map(|o| match o {
            Overlay::Widget(entry) if entry.kind == kind => Some(entry),
            _ => None,
        })
    }

    /// The ids of every open widget overlay, whose state
    /// [`Self::set_hits`]'s frame sweep keeps while they stay open.
    fn overlay_widget_ids(&self) -> Vec<WidgetId> {
        self.overlays
            .iter()
            .filter_map(|o| match o {
                Overlay::Widget(entry) => Some(entry.id()),
                _ => None,
            })
            .collect()
    }

    /// Whether a form-hosting dialog opened via [`Self::open_form_dialog`]
    /// is currently open.
    pub fn form_dialog_open(&self) -> bool {
        self.widget_overlay(WidgetOverlayKind::FormDialog).is_some()
    }

    /// Opens `dialog` — a [`FormDialog`] hosting a
    /// [`quadraui::Form`]'s fields inside a modal [`quadraui::Dialog`]'s own
    /// title/button chrome — pushing its bounds onto the backend's
    /// [`quadraui::ModalStack`], the same contract
    /// [`Self::open_message_dialog`] already follows. Replaces (and pops)
    /// any form dialog already open; stacks above an open message or
    /// layout dialog. A binding's own `show_form_dialog` surface calls this, then
    /// pushes the app's current field values onto `dialog` every frame
    /// via [`Self::form_dialog_mut`] before
    /// [`Self::render_overlays`] paints it — the app owns the data, the
    /// widget's state owns the edits.
    pub fn open_form_dialog(&mut self, dialog: FormDialog, backend: &mut dyn Backend) {
        self.close_form_dialog(backend);
        if self.context_menu_open() {
            self.close_context_menu(backend);
        }
        let bounds = dialog.bounds(&FormDialogState::default(), backend);
        backend
            .modal_stack_handle()
            .borrow_mut()
            .push(dialog.id, bounds);
        self.widget_states.with(|states| states.remove(&dialog.id));
        self.push_overlay(Overlay::Widget(WidgetOverlay::new(
            WidgetOverlayKind::FormDialog,
            dialog,
            Point::default(),
        )));
    }

    /// Closes the open form-dialog (if any), popping its
    /// [`quadraui::ModalStack`] entry. Returns whether one was open.
    /// Mirrors [`Self::close_message_dialog`]'s own doc.
    pub fn close_form_dialog(&mut self, backend: &mut dyn Backend) -> bool {
        self.close_modal_widget_overlay(WidgetOverlayKind::FormDialog, backend)
    }

    /// Mutable access to the open form-dialog widget, if any — a
    /// binding's render path uses this to set its [`FormDialog::form`] and
    /// [`FormDialog::body`] every frame before painting: push fresh
    /// state, then render.
    pub fn form_dialog_mut(&mut self) -> Option<&mut FormDialog> {
        self.widget_overlay_mut(WidgetOverlayKind::FormDialog)?
            .widget_as_mut::<FormDialog>()
    }

    // ── Toast ────────────────────────────────────────────────────────

    /// Shows `toast` in `corner`, stacking it among whatever toasts are
    /// already showing. Replaces (keeps the position of, but refreshes
    /// the content of) any existing toast with the same
    /// [`quadraui::types::WidgetId`]. `corner` applies to the whole
    /// stack, so showing a second toast in a different corner moves
    /// every toast — including ones already showing — to the new
    /// corner; apps that want toasts in two corners at once need two
    /// separate `WidgetId`-disjoint calls per frame, same caveat
    /// [`quadraui::ToastOverlay`]'s own single-`corner` field carries.
    pub fn show_toast(&mut self, toast: Toast, corner: ToastCorner) {
        self.toast_corner = corner;
        self.push_overlay(Overlay::Toast(toast));
    }

    /// Removes the toast with this id, if showing. Returns whether one
    /// was removed. Exposed so a binding's own `dismiss_toast` surface
    /// can close a toast programmatically (e.g. after its own auto-expire
    /// timer fires) in addition to the dismiss `×`
    /// [`Self::handle`] already routes.
    pub fn dismiss_toast(&mut self, id: WidgetId) -> bool {
        self.remove_overlay(|o| matches!(o, Overlay::Toast(t) if t.id == id))
            .is_some()
    }

    fn toast_overlay(&self) -> ToastOverlay {
        ToastOverlay {
            id: WidgetId::new("qui-toast-stack"),
            corner: self.toast_corner,
            toasts: self
                .overlays
                .iter()
                .filter_map(|o| match o {
                    Overlay::Toast(t) => Some(t.clone()),
                    _ => None,
                })
                .collect(),
            focus: None,
        }
    }

    /// Recomputes the same [`quadraui::ToastStackLayout`]
    /// [`Self::render_overlays`] just painted, for [`Self::handle`]'s click
    /// routing — the "one layout fn, two callers" pattern
    /// [`MessageDialog::dialog_layout`] already follows for `Dialog`.
    fn toast_layout(&self, backend: &dyn Backend) -> ToastStackLayout {
        backend
            .layout_primitive(viewport_rect(backend), &self.toast_overlay())
            .layout
    }

    // ── Tooltip ──────────────────────────────────────────────────────

    /// The current hit-tested hover target — the same `(id, detail)` pair
    /// [`Self::handle`] dispatches as `MouseEntered`/`MouseLeft`, read
    /// back by a caller that wants to know what's hovered right now
    /// without re-deriving it from the raw hit map (e.g. a hover-tooltip
    /// driver deciding whether a tooltip should be pending for this
    /// frame). `None` once the pointer has left every hoverable
    /// primitive — see [`Self::hover`]'s own doc.
    pub fn hovered(&self) -> Option<(WidgetId, HitDetail)> {
        self.hover.borrow().clone()
    }

    /// Shows `tooltip` anchored against `anchor` (the rect of whatever
    /// widget it describes, in the backend's ABSOLUTE frame). Replaces
    /// any tooltip already showing.
    pub fn show_tooltip(&mut self, tooltip: Tooltip, anchor: Rect) {
        self.push_overlay(Overlay::Tooltip(tooltip, anchor));
    }

    /// Hides the open tooltip (if any). Returns whether one was open.
    /// [`Self::handle`] already does this automatically on the next
    /// click/key — see that method's doc — so apps only need this for an
    /// explicit "hide now" (e.g. the hovered widget itself changed).
    pub fn hide_tooltip(&mut self) -> bool {
        self.remove_overlay(|o| matches!(o, Overlay::Tooltip(..)))
            .is_some()
    }

    /// Whether a tooltip is currently open — the `bool` half of
    /// [`Self::show_tooltip`]/[`Self::hide_tooltip`]'s own state, read
    /// back by a caller that needs to resync its own idea of "is a
    /// tooltip showing" (e.g. a hover-tooltip driver whose tracker
    /// thinks one is visible) against whatever [`Self::handle`]'s own
    /// click/key auto-dismiss just did to it.
    pub fn tooltip_open(&self) -> bool {
        self.overlays
            .iter()
            .any(|o| matches!(o, Overlay::Tooltip(..)))
    }

    /// Places `tooltip` against `anchor`, sized by the tooltip's own
    /// [`quadraui::primitive::Primitive::measure`]. See
    /// [`tooltip_anchor_margin`] for the gap between `anchor`'s edge and
    /// the tooltip.
    fn tooltip_layout(
        &self,
        backend: &dyn Backend,
        tooltip: &Tooltip,
        anchor: Rect,
    ) -> TooltipLayout {
        let line_height = backend.line_height();
        let ctx = quadraui::primitive::LayoutCtx::new(
            line_height,
            backend.char_width(),
            backend.nerd_fonts_enabled(),
        );
        let natural = quadraui::primitive::Primitive::measure(
            tooltip,
            &ctx,
            quadraui::primitive::Size::new(0.0, 0.0),
        );
        let measure =
            TooltipMeasure::new(natural.width.unwrap_or(0.0), natural.height.unwrap_or(0.0));
        let margin = tooltip_anchor_margin(backend.cell_grid(), line_height);
        tooltip.layout(anchor, viewport_rect(backend), measure, margin)
    }

    // ── Completions ──────────────────────────────────────────────────

    /// Shows `completions` anchored at `cursor` (the caret position in
    /// the backend's ABSOLUTE frame). Replaces any popup already open.
    pub fn show_completions(&mut self, completions: Completions, cursor: Point) {
        self.push_overlay(Overlay::Widget(WidgetOverlay::new(
            WidgetOverlayKind::Completions,
            completions,
            cursor,
        )));
    }

    /// Closes the open completions popup (if any) without reporting a
    /// selection. Returns whether one was open.
    pub fn dismiss_completions(&mut self) -> bool {
        self.remove_widget_overlay(WidgetOverlayKind::Completions)
    }

    /// The open completions popup (if any) and the cursor position it was
    /// anchored to.
    #[cfg(all(test, feature = "tui"))]
    fn find_completions(&self) -> Option<(Completions, Point)> {
        let entry = self.widget_overlay(WidgetOverlayKind::Completions)?;
        Some((entry.widget_as::<Completions>()?.clone(), entry.anchor))
    }

    /// Removes the open widget overlay of `kind` and drops its state.
    /// Returns whether one was open.
    fn remove_widget_overlay(&mut self, kind: WidgetOverlayKind) -> bool {
        match self.remove_overlay(|o| matches!(o, Overlay::Widget(entry) if entry.kind == kind)) {
            Some(Overlay::Widget(open)) => {
                self.widget_states.with(|states| states.remove(&open.id()));
                true
            }
            _ => false,
        }
    }

    fn completions_layout(
        &self,
        backend: &dyn Backend,
        completions: &Completions,
        cursor: Point,
    ) -> CompletionsLayout {
        let m = backend.measure();
        completions.layout(
            cursor.x,
            cursor.y,
            m.line_height,
            viewport_rect(backend),
            m.char_width * 30.0,
            m.line_height * 8.0,
            |_| CompletionItemMeasure::new(m.line_height),
        )
    }

    // ── Float ────────────────────────────────────────────────────────

    /// Opens `float` at `measure`'s size, pushing its resolved bounds
    /// onto the backend's [`quadraui::ModalStack`] via
    /// [`quadraui::ModalStack::push_float`] so other modal-aware code
    /// gets the same hit-test precedence a modal dialog already has.
    /// Replaces (and pops) any float already open. **Content is not
    /// this call's concern** — same as [`quadraui::Backend::draw_float`]
    /// itself, the host paints whatever belongs in
    /// [`quadraui::FloatLayout::content_bounds`] through its own normal
    /// render path after this call's [`Self::render_overlays`] runs.
    pub fn show_float(&mut self, float: Float, measure: FloatMeasure, backend: &mut dyn Backend) {
        self.close_float(backend);
        let layout = float.layout(viewport_rect(backend), measure);
        backend
            .modal_stack_handle()
            .borrow_mut()
            .push_float(&float, layout.bounds);
        self.push_overlay(Overlay::Float(float, measure, None));
    }

    /// Opens `float` as a content-bearing popover: anchored and chromed
    /// exactly like [`Self::show_float`], with an arbitrary
    /// `content: LayoutNode` subtree laid out and painted into
    /// [`quadraui::FloatLayout::content_bounds`] through
    /// [`crate::render::paint_layout`], the same function a binding's own
    /// render-callback path uses for its main tree, every frame this
    /// popover is open. `float.focusable` is forced to `true` regardless
    /// of what the caller set: a popover with no keyboard focus of its own
    /// would leave its content unreachable by keyboard.
    /// Replaces (and pops) any float already open.
    ///
    /// Every leaf in `content` (at any nesting depth — directly, or
    /// wrapped in `Row`/`Column`/`Split`/`Tabs`/`SidebarPanel`/
    /// `SplitTree`/`Scroll`/`Styled`) receives focus, click and keyboard
    /// routing exactly as the same leaf would in the main tree: a click
    /// on a `Button` emits the normal
    /// [`quadraui::UiEvent::ButtonActivated`]; a click or focused key
    /// on a `Tree`/`List`/`DataTable`/`TabBar`/`TextDisplay`/`Checkbox`/…
    /// leaf resolves through that widget's own `Interactive::handle`, the
    /// same as in the main tree; typing/toggling a
    /// `"form"` field emits the normal `UiEvent::Form(leaf_id, ..)`
    /// event. Tab/Shift-Tab cycle among the subtree's own stops and
    /// never leave the popover (see [`Self::tab_stops`]'s own doc for
    /// the other half of that cycle). A `MouseDown` landing outside
    /// `float`'s own bounds dismisses it; one landing inside is routed into `content` and never reaches the
    /// tree painted underneath.
    pub fn show_popover_layout(
        &mut self,
        mut float: Float,
        measure: FloatMeasure,
        content: LayoutNode,
        backend: &mut dyn Backend,
    ) {
        float.focusable = true;
        self.close_float(backend);
        let layout = float.layout(viewport_rect(backend), measure);
        backend
            .modal_stack_handle()
            .borrow_mut()
            .push_float(&float, layout.bounds);
        self.push_overlay(Overlay::Float(
            float,
            measure,
            Some(FloatContent::Layout(Box::new(LayoutContent::new(content)))),
        ));
    }

    /// Replaces an open `Layout`-content popover's subtree with `content`,
    /// keeping each leaf's stored interaction state (a form's cursor,
    /// selection and scroll) alive — the app owns the data, the widget's
    /// own state owns the edits. Returns whether one was open (`false`
    /// for a plain float or no float at all).
    pub fn set_popover_content(&self, content: LayoutNode) -> bool {
        let open = self.layout_popover();
        if let Some(embedded) = open {
            *embedded.node.borrow_mut() = content;
        }
        open.is_some()
    }

    /// The open `Layout`-content popover's content, if one is open.
    fn layout_popover(&self) -> Option<&LayoutContent> {
        self.overlays.iter().find_map(|o| match o {
            Overlay::Float(_, _, Some(FloatContent::Layout(c))) => Some(&**c),
            _ => None,
        })
    }

    /// Whether a dialog opened via [`Self::open_layout_dialog`] is
    /// currently open.
    pub fn layout_dialog_open(&self) -> bool {
        self.layout_dialog().is_some()
    }

    /// The dialog opened via [`Self::open_layout_dialog`], if one is open.
    fn layout_dialog(&self) -> Option<&LayoutDialog> {
        self.overlays.iter().find_map(|o| match o {
            Overlay::LayoutDialog(embedded) => Some(&**embedded),
            _ => None,
        })
    }

    /// Opens `dialog` as a modal whose body hosts an arbitrary
    /// `content: LayoutNode` subtree — the dialog's own title/body-text/
    /// button chrome painted by [`Backend::draw_dialog`] as usual, with
    /// `content` laid out and painted into the slot reserved beneath the
    /// body text through [`crate::render::paint_layout`], the same
    /// function a binding's own render-callback path uses for its main
    /// tree. `size` requests the content slot's own width/height; see
    /// [`DialogContentSize`] for each axis's default.
    ///
    /// Every leaf in `content` receives focus, click and keyboard routing
    /// exactly as it would in the main tree — see
    /// [`Self::show_popover_layout`]'s own doc, which describes the same
    /// embedding. Tab/Shift-Tab cycle among the subtree's own stops *and*
    /// the dialog's buttons, and never leave the modal; Enter or Space on
    /// a focused button, a click on one, and an Escape the subtree had no
    /// use for all close the dialog and emit
    /// [`UiEvent::MessageDialogResolved`] with that button's id (Escape
    /// resolving to [`quadraui::Dialog::cancel_button_id`], falling back
    /// to the default and then the last button). Every other input event
    /// is swallowed by the modal; window-lifecycle and `User(..)` events
    /// keep reaching the app's own handler. Replaces (and pops) any
    /// layout dialog already open; stacks above an open message or form dialog.
    pub fn open_layout_dialog(
        &mut self,
        dialog: Dialog,
        content: LayoutNode,
        size: DialogContentSize,
        backend: &mut dyn Backend,
    ) {
        self.close_layout_dialog(backend);
        if self.context_menu_open() {
            self.close_context_menu(backend);
        }
        let embedded = LayoutDialog {
            dialog,
            content: LayoutContent::new(content),
            size,
            button_stops: RefCell::new(Vec::new()),
        };
        let id = embedded.dialog.id;
        let bounds = embedded.layout(backend).bounds;
        backend.modal_stack_handle().borrow_mut().push(id, bounds);
        self.push_overlay(Overlay::LayoutDialog(Box::new(embedded)));
    }

    /// Closes the open layout dialog (if any), popping its
    /// [`quadraui::ModalStack`] entry. Returns whether one was open.
    pub fn close_layout_dialog(&mut self, backend: &mut dyn Backend) -> bool {
        match self.remove_overlay(|o| matches!(o, Overlay::LayoutDialog(_))) {
            Some(Overlay::LayoutDialog(embedded)) => {
                backend
                    .modal_stack_handle()
                    .borrow_mut()
                    .pop(&embedded.dialog.id);
                release_content_focus(backend, &embedded.content);
                true
            }
            _ => false,
        }
    }

    /// Replaces an open layout dialog's subtree with `content`, keeping
    /// each leaf's stored interaction state alive — the dialog counterpart of
    /// [`Self::set_popover_content`]. Returns whether one was open.
    /// Takes `&self` so a binding's render pass can push re-walked content.
    pub fn set_layout_dialog_content(&self, content: LayoutNode) -> bool {
        let open = self.layout_dialog();
        if let Some(embedded) = open {
            *embedded.content.node.borrow_mut() = content;
        }
        open.is_some()
    }

    /// Closes the open float (if any), popping its
    /// [`quadraui::ModalStack`] entry. Returns whether one was open.
    pub fn dismiss_float(&mut self, backend: &mut dyn Backend) -> bool {
        self.close_float(backend)
    }

    fn close_float(&mut self, backend: &mut dyn Backend) -> bool {
        match self.remove_overlay(|o| matches!(o, Overlay::Float(..))) {
            Some(Overlay::Float(float, _, content)) => {
                backend.modal_stack_handle().borrow_mut().pop(&float.id);
                if let Some(FloatContent::Layout(embedded)) = &content {
                    release_content_focus(backend, embedded);
                }
                true
            }
            _ => false,
        }
    }

    fn float_layout(
        &self,
        backend: &dyn Backend,
        float: &Float,
        measure: FloatMeasure,
    ) -> FloatLayout {
        float.layout(viewport_rect(backend), measure)
    }

    // ── RichTextPopup ────────────────────────────────────────────────

    /// Shows `popup` anchored at `anchor` (typically the top-left of the
    /// editor cell it describes, in the backend's ABSOLUTE frame).
    /// Replaces any popup already open.
    pub fn show_rich_text_popup(&mut self, popup: RichTextPopup, anchor: Point) {
        self.push_overlay(Overlay::Widget(WidgetOverlay::new(
            WidgetOverlayKind::RichTextPopup,
            popup,
            anchor,
        )));
    }

    /// Closes the open rich-text popup (if any) without reporting a link
    /// click. Returns whether one was open.
    pub fn dismiss_rich_text_popup(&mut self) -> bool {
        self.remove_widget_overlay(WidgetOverlayKind::RichTextPopup)
    }

    /// The open rich-text popup (if any) and the anchor it was shown
    /// against.
    #[cfg(all(test, feature = "tui"))]
    fn find_rich_text_popup(&self) -> Option<(RichTextPopup, Point)> {
        let entry = self.widget_overlay(WidgetOverlayKind::RichTextPopup)?;
        Some((entry.widget_as::<RichTextPopup>()?.clone(), entry.anchor))
    }

    /// Where `entry` is laid out this frame: the whole viewport for a
    /// modal dialog, which centres itself there, and the box its anchor
    /// resolves to for a popup.
    fn widget_overlay_bounds(&self, backend: &dyn Backend, entry: &WidgetOverlay) -> Rect {
        let anchored = match entry.kind {
            WidgetOverlayKind::MessageDialog | WidgetOverlayKind::FormDialog => None,
            WidgetOverlayKind::Completions => entry
                .widget_as::<Completions>()
                .map(|c| self.completions_layout(backend, c, entry.anchor).bounds),
            WidgetOverlayKind::RichTextPopup => entry
                .widget_as::<RichTextPopup>()
                .map(|p| self.rich_text_popup_layout(backend, p, entry.anchor).bounds),
        };
        anchored.unwrap_or_else(|| viewport_rect(backend))
    }

    /// Paints `entry` into `rect` with the state [`Self::widget_states`]
    /// holds for it, which is where a widget's paint reads its own state
    /// from ([`quadraui::PaintEnv::widget_state`]).
    fn paint_widget_overlay(&self, backend: &mut dyn Backend, rect: Rect, entry: &WidgetOverlay) {
        self.widget_states.activate();
        backend.draw_dyn(rect, entry.widget.as_ref(), &());
    }

    fn rich_text_popup_layout(
        &self,
        backend: &dyn Backend,
        popup: &RichTextPopup,
        anchor: Point,
    ) -> RichTextPopupLayout {
        let m = backend.measure();
        let measure = popup.measure_for(backend, m.char_width * 30.0);
        popup.layout(
            anchor.x,
            anchor.y,
            viewport_rect(backend),
            measure,
            |_, start, end| m.char_width * (end - start) as f32,
        )
    }

    /// The single render pass over [`Self::overlays`], in z-order
    /// (lowest [`Overlay::rank`] — bottommost — first, toast topmost of
    /// all): the one call that replaces the seven kind-specific
    /// `render_*` methods this engine used to expose
    /// (`render_ctx_menu`/`render_dialog`/`render_toast`/`render_tooltip`/
    /// `render_completions`/`render_float`/`render_rich_text_popup`), each
    /// painted at its own fixed spot in `host::render_overlays`'s old call
    /// sequence. Call once per render, after the binding's own paint pass.
    /// Also records the focused widget for [`Self::tab_stops`].
    pub fn render_overlays(&self, backend: &mut dyn Backend) {
        *self.painted_focus.borrow_mut() = backend.focus_tree().focused_id().copied();
        self.widget_states.activate();
        let top_modal = self.top_modal_dialog();
        for overlay in &self.overlays {
            match overlay {
                Overlay::ContextMenu(controller) => controller.render(backend),
                Overlay::Float(float, measure, content) => {
                    let layout = self.float_layout(backend, float, *measure);
                    let theme = backend.theme();
                    backend.draw_dyn(layout.bounds, float, &());
                    if let Some(FloatContent::Layout(content)) = content {
                        // A transparent float paints no fill of its own, so its
                        // content keeps the page's `Theme::background`.
                        let surface_bg = if float.transparent {
                            theme.background
                        } else {
                            float.bg.unwrap_or(theme.surface_bg)
                        };
                        if let Some(seeded) =
                            content.render(backend, layout.content_bounds, &[], None, surface_bg)
                        {
                            self.enter_dyn_widget_first_child(seeded, true, backend, &mut NoopSink);
                        }
                    }
                }
                Overlay::Widget(entry)
                    if !entry.kind.is_modal()
                        || top_modal == Some(TopModalDialog::Widget(entry.kind)) =>
                {
                    let rect = self.widget_overlay_bounds(backend, entry);
                    self.paint_widget_overlay(backend, rect, entry);
                }
                Overlay::LayoutDialog(embedded) if top_modal == Some(TopModalDialog::Layout) => {
                    if let Some(seeded) = embedded.render(backend) {
                        self.enter_dyn_widget_first_child(seeded, true, backend, &mut NoopSink);
                    }
                }
                Overlay::Tooltip(tooltip, anchor) => {
                    let layout = self.tooltip_layout(backend, tooltip, *anchor);
                    backend.draw_dyn(layout.bounds, tooltip, &());
                }
                // Toasts paint as one group after this loop; a modal dialog
                // stacked beneath the top one is not painted.
                Overlay::Toast(_) | Overlay::Widget(_) | Overlay::LayoutDialog(_) => {}
            }
        }
        if self.overlays.iter().any(|o| matches!(o, Overlay::Toast(_))) {
            let overlay = self.toast_overlay();
            backend.draw_dyn(viewport_rect(backend), &overlay, &());
        }
    }

    /// Derives this frame's tab stops directly from the hit map
    /// [`InteractionEngine::set_hits`] last recorded, in paint order.
    /// `Split`/`SplitTree` are chrome around other content, not focusable
    /// leaves themselves, so they are skipped, and a `SidebarPanel`'s
    /// pointer-only header contributes none; a `TextDisplay` is one only
    /// when it shows a scrollbar for the keyboard to drive; every other
    /// variant yields its id and bounding `Rect`.
    ///
    /// Returns empty while a form dialog is [`Self::top_modal_dialog`] —
    /// it traps Tab inside its own embedded form (see [`FormDialog`]'s
    /// "Focus model" doc section), so the main tree must report no stops
    /// or the global cycle would reach through the modal. A
    /// `Layout`-content overlay — a popover opened via
    /// [`Self::show_popover_layout`], or a topmost dialog opened via
    /// [`Self::open_layout_dialog`] — instead reports *its own* content's
    /// stops (plus the dialog's buttons): nothing else traps Tab for it.
    /// `quadraui::runtime::preprocess_event` claims Tab/Shift+Tab
    /// unconditionally — cycling focus among whichever stops this
    /// returns, via `backend`'s own focus manager — whenever this is
    /// non-empty, *before* the key ever reaches [`Self::handle`].
    ///
    /// Leaves out the focused leaf when it has per-child focus stops
    /// ([`quadraui::FocusSpec::Children`], a form's fields) or is a
    /// [`CellGrid`] with cells loaded — see
    /// [`stops_around_focused_children`]. Tab then reaches the leaf
    /// itself: a per-child leaf walks its own children, past either end
    /// of which [`Self::handle`] moves focus on to the next stop
    /// instead; a grid has no such end — the key stays its own input for as long as it holds focus.
    ///
    /// [`CellGrid`]: quadraui::CellGrid
    pub fn tab_stops(&self) -> Vec<(WidgetId, Rect)> {
        let focused = *self.painted_focus.borrow();
        match (self.top_modal_dialog(), self.layout_dialog()) {
            (Some(TopModalDialog::Widget(WidgetOverlayKind::FormDialog)), _) => return Vec::new(),
            (Some(TopModalDialog::Layout), Some(embedded)) => {
                let mut stops =
                    stops_around_focused_children(&embedded.content.hits.borrow(), focused);
                stops.extend(embedded.button_stops.borrow().iter().copied());
                return stops;
            }
            _ => {}
        }
        if let Some(content) = self.layout_popover() {
            return stops_around_focused_children(&content.hits.borrow(), focused);
        }
        stops_around_focused_children(&self.hit_map.borrow(), focused)
    }

    /// If `id` is a direct child of a `Scroll` (per
    /// [`PaintedHit::Scroll::children`]/[`enclosing_scroll_child`]) that
    /// isn't already fully inside that `Scroll`'s own visible range,
    /// scrolls it there and persists the new offset via
    /// [`apply_scroll_offset`], then dispatches the resulting
    /// `UiEvent::ScrollOffsetChanged` through `sink` — the shared "a
    /// focused child should be fully visible" side effect, called both
    /// from [`Self::handle`]'s own click-to-focus bookkeeping and for a
    /// directly-dispatched `UiEvent::FocusChanged` (e.g. a binding's own
    /// Tab-cycling, which calls `AppLogic::handle` straight through to
    /// [`Self::handle`] without going through this engine's click-to-focus
    /// code at all). Every other offset-changing path (wheel, page keys,
    /// thumb drag, track paging) dispatches this same event, in both
    /// controlled and uncontrolled mode — see [`quadraui::WidgetStateStore`]'s
    /// own doc — and this is no exception, even though `id` landing
    /// here is itself a side effect of a focus change rather than a direct
    /// scroll gesture. Returns `Reaction::Continue` when nothing scrolled,
    /// so a caller can fold the result into its own `Reaction` via `merge`
    /// either way.
    fn scroll_focused_child_into_view(
        &self,
        id: WidgetId,
        sink: &mut dyn EventSink,
    ) -> quadraui::Reaction {
        let Some((scroll_id, start, len)) = enclosing_scroll_child(&self.hit_map.borrow(), id)
        else {
            return quadraui::Reaction::Continue;
        };
        let Some(view) = scroll_view_at(&self.hit_map.borrow(), scroll_id) else {
            return quadraui::Reaction::Continue;
        };
        let Some(ScrollViewEvent::Scrolled { offset: new_offset }) =
            scroll_child_into_view(&view, start, len)
        else {
            return quadraui::Reaction::Continue;
        };
        apply_scroll_offset(&self.widget_state, scroll_id, new_offset);
        quadraui::Reaction::Redraw.merge(sink.dispatch(
            &UiEvent::ScrollOffsetChanged {
                widget: scroll_id,
                new_offset: new_offset.round() as usize,
            },
            None,
        ))
    }

    /// Routes `event` into the open widget overlay of `kind`, if any,
    /// through the widget's own [`DynWidget::handle`] — `None` when none is
    /// open or it does not claim `event`, so routing carries on.
    ///
    /// A modal dialog is routed every input event, laid out over the
    /// viewport, and claims every pointer, key and text input whether it
    /// handles it or not, so none reaches whatever is painted beside or
    /// beneath it; only events no widget handles (a resize, a window
    /// close, an app event) travel on. A popup is routed the presses,
    /// double-clicks and wheel notches that land on it and claims every
    /// one of them, so none reaches whatever is painted beneath it; Escape
    /// or a press outside it dismisses it.
    ///
    /// The event the widget reports reaches `sink`; a dialog's answer
    /// ([`UiEvent::MessageDialogResolved`]) closes it, as does a
    /// completions list's activation or keyboard hand-back, and
    /// [`WidgetOverlay::apply_event`] writes descriptor-held values back.
    fn dispatch_widget_overlay(
        &mut self,
        kind: WidgetOverlayKind,
        event: &UiEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> Option<quadraui::Reaction> {
        use quadraui::Reaction;

        let entry = self.widget_overlay(kind)?;
        let id = entry.id();
        let bounds = self.widget_overlay_bounds(backend, entry);
        let modal = kind.is_modal();
        if !modal {
            if is_escape(event) {
                self.remove_widget_overlay(kind);
                return Some(Reaction::Redraw);
            }
            let position = match event {
                UiEvent::MouseDown { position, .. }
                | UiEvent::DoubleClick { position, .. }
                | UiEvent::Scroll { position, .. } => *position,
                _ => return None,
            };
            if !bounds.contains(position) {
                if matches!(event, UiEvent::MouseDown { .. }) {
                    self.remove_widget_overlay(kind);
                    return Some(Reaction::Redraw);
                }
                return None;
            }
        }
        let focus = if modal {
            DispatchFocus::Modal
        } else {
            DispatchFocus::Popup
        };
        let mut outcome = self.dyn_widget_dispatch_with_focus(
            id,
            entry.widget.as_ref(),
            bounds,
            DispatchInput::Raw(event),
            backend,
            sink,
            focus,
        )?;
        // A Tab the overlay leaves unclaimed walks its own child stops
        // from the one it names, as the runtime's focus tree does.
        let next_stop = match (event, outcome.focus_request) {
            (UiEvent::KeyPressed { key, modifiers, .. }, Some((_, Some(sub))))
                if outcome.event.is_none() && !outcome.consumed =>
            {
                quadraui::focus::tab_step(key, modifiers).and_then(|delta| {
                    quadraui::focus::step_child_stop(&entry.widget.focus(), sub, delta)
                })
            }
            _ => None,
        };
        if let Some(next) = next_stop {
            let walked = self.dyn_widget_dispatch_with_focus(
                id,
                entry.widget.as_ref(),
                bounds,
                DispatchInput::Routed(RoutedEvent::FocusIn(Some(next))),
                backend,
                sink,
                focus,
            )?;
            outcome = DynWidgetClickOutcome {
                reaction: outcome.reaction.merge(walked.reaction),
                ..walked
            };
        }
        let mut reaction = outcome.reaction;
        match outcome.event {
            Some(resolved @ UiEvent::MessageDialogResolved(_)) => {
                self.close_modal_widget_overlay(kind, backend);
                reaction = reaction
                    .merge(Reaction::Redraw)
                    .merge(sink.dispatch(&resolved, None));
            }
            Some(activated @ UiEvent::CompletionItemActivated(..)) => {
                self.remove_widget_overlay(kind);
                reaction = reaction
                    .merge(Reaction::Redraw)
                    .merge(sink.dispatch(&activated, None));
            }
            Some(UiEvent::List(_, ListViewEvent::KeyPressed { .. }))
                if kind == WidgetOverlayKind::Completions =>
            {
                self.remove_widget_overlay(kind);
                reaction = reaction.merge(Reaction::Redraw);
            }
            Some(reported) => {
                let changed = self
                    .widget_overlay_mut(kind)
                    .is_some_and(|entry| entry.apply_event(&reported));
                if changed || modal {
                    reaction = reaction.merge(Reaction::Redraw);
                }
                reaction = reaction.merge(sink.dispatch(&reported, None));
            }
            None if outcome.consumed => {}
            None if modal && matches!(event, UiEvent::MouseDown { .. }) => {
                reaction = reaction.merge(Reaction::Redraw)
            }
            None => {}
        }
        Some(reaction)
    }

    /// The single hit-test/dispatch pass over [`Self::overlays`],
    /// walking the stack top-to-bottom (descending [`Overlay::rank`], the
    /// reverse of [`Self::render_overlays`]'s paint order; a `"menu_bar"`
    /// dropdown routes separately via [`Self::route_widget_popups`]). Toast
    /// claims a `MouseDown` on its own regions, the
    /// [`Self::top_modal_dialog`] any event, a context menu what
    /// `ContextMenuController::handle` does, completions/rich-text-popup
    /// Escape and a `MouseDown`, a focusable float Escape. The first claim
    /// wins; `None` lets [`Self::handle`]'s own routing continue.
    fn dispatch_overlays(
        &mut self,
        event: &UiEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> Option<quadraui::Reaction> {
        use quadraui::Reaction;

        if self.overlays.iter().any(|o| matches!(o, Overlay::Toast(_))) {
            if let UiEvent::MouseDown { position, .. } = event {
                let toast_event = match self.toast_layout(backend).hit_test(position.x, position.y)
                {
                    ToastHit::Dismiss(id) => {
                        self.dismiss_toast(id);
                        Some(UiEvent::ToastDismissed(id))
                    }
                    ToastHit::Action(action_id) => Some(UiEvent::ToastActionClicked(action_id)),
                    ToastHit::Body(_) => return Some(Reaction::Continue),
                    ToastHit::Empty => None,
                };
                if let Some(e) = toast_event {
                    return Some(Reaction::Redraw.merge(sink.dispatch(&e, None)));
                }
            }
        }

        // Only `Self::top_modal_dialog` is live; stacked dialogs are inert.
        match self.top_modal_dialog() {
            Some(TopModalDialog::Widget(kind)) => {
                if let Some(reaction) = self.dispatch_widget_overlay(kind, event, backend, sink) {
                    return Some(reaction);
                }
            }
            // A layout dialog claims every input event (see
            // `dispatch_layout_dialog`); `LayoutDialogOutcome::Ignored` — any
            // non-input event — falls through to `Self::handle`'s final
            // `sink.dispatch`, so the app still sees resize/close.
            Some(TopModalDialog::Layout) => {
                let layout_dialog_outcome = self
                    .layout_dialog()
                    .map(|embedded| dispatch_layout_dialog(embedded, event, self, backend, sink));
                match layout_dialog_outcome {
                    Some(LayoutDialogOutcome::Resolved(id)) => {
                        // Close and force the repaint whatever `sink` returns.
                        self.close_layout_dialog(backend);
                        return Some(
                            Reaction::Redraw
                                .merge(sink.dispatch(&UiEvent::MessageDialogResolved(id), None)),
                        );
                    }
                    Some(LayoutDialogOutcome::Claimed(reaction)) => return Some(reaction),
                    Some(LayoutDialogOutcome::Ignored) | None => {}
                }
            }
            None => {}
        }

        // A context menu outranks completions, rich-text popup and float.
        match self.dispatch_context_menu(event, backend) {
            ContextMenuOutcome::Event(ev) => {
                // Activation/dismissal already closed the popup in
                // `ctx_menu`'s own state, so force the repaint regardless
                // of what `sink` returns.
                return Some(Reaction::Redraw.merge(sink.dispatch(&ev, None)));
            }
            ContextMenuOutcome::Consumed => return Some(Reaction::Redraw),
            ContextMenuOutcome::Ignored => {}
        }

        for kind in [
            WidgetOverlayKind::Completions,
            WidgetOverlayKind::RichTextPopup,
        ] {
            if let Some(reaction) = self.dispatch_widget_overlay(kind, event, backend, sink) {
                return Some(reaction);
            }
        }

        // A content-bearing float ("popover", opened via
        // `Self::show_popover_layout`) claims a positioned mouse event
        // landing inside its own bounds, and a position-less
        // keyboard/clipboard event (typing, toggling a field,
        // Tab/Shift-Tab, pasting, or Escape) — these route into its
        // content subtree. Escape is deliberately routed in here (rather
        // than short-circuited before this block) so a focused leaf that
        // answers it — an open `ComboBox` field closing its list — gets
        // first claim on it instead of the whole popover being dismissed
        // out from under it. A `MouseDown` landing outside the popover's
        // own bounds dismisses it unconditionally, before any of that
        // routing. Every other position-less `UiEvent` (`WindowResized`,
        // `WindowClose`, `User(..)`, ...) has nothing to do with the
        // popover's content, so it must fall through here (`{}`, not an
        // early `return`) all the way to the final `sink.dispatch` in
        // `Self::handle` — an app with a popover open still needs to see
        // its window get resized or closed. A plain chrome-only float
        // (content `None`) still does NOT claim mouse clicks here — its
        // content is painted by the host, not this engine (see
        // `Self::show_float`'s own doc) — so a click anywhere near one of
        // those keeps flowing through the normal hit-map routing below.
        if let Some((float, measure)) = self.overlays.iter().find_map(|o| match o {
            Overlay::Float(f, m, Some(_)) => Some((f.clone(), *m)),
            _ => None,
        }) {
            let layout = self.float_layout(backend, &float, measure);
            let position = event_position(event);
            let inside = position.map(|p| layout.bounds.contains(p));
            if matches!(event, UiEvent::MouseDown { .. }) && inside == Some(false) {
                self.dismiss_float(backend);
                return Some(
                    Reaction::Redraw
                        .merge(sink.dispatch(&UiEvent::PopoverDismissed(float.id), None)),
                );
            }
            let traps_without_position = position.is_none()
                && matches!(
                    event,
                    UiEvent::KeyPressed { .. }
                        | UiEvent::CharTyped(..)
                        | UiEvent::ClipboardPaste(..)
                );
            if inside == Some(true) || traps_without_position {
                let layout_content = self.overlays.iter().find_map(|o| match o {
                    Overlay::Float(f, _, Some(FloatContent::Layout(content)))
                        if f.id == float.id =>
                    {
                        Some(content)
                    }
                    _ => None,
                });
                if let Some(content) = layout_content {
                    // `None`: nothing in the popover claimed it. A
                    // positioned event inside the popover is claimed
                    // anyway, so the tree underneath never sees it.
                    match content.dispatch(event, &[], self, backend, sink) {
                        Some(result) => return Some(result),
                        None if inside == Some(true) => return Some(Reaction::Continue),
                        None => {}
                    }
                }
            }
        }

        // A host-painted float claims no clicks (they reach its content
        // through the hit map below), and only a focusable one claims
        // Escape ([`quadraui::ModalStack::top_focusable`]). `has_content`
        // tells whether that float is a "popover" (content routed above
        // already had first claim on this same Escape and passed) rather
        // than a plain chrome-only float, so [`UiEvent::PopoverDismissed`]
        // fires only for the former.
        let escape_claiming_float = matches!(
            event,
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape),
                ..
            }
        )
        .then(|| {
            self.overlays.iter().find_map(|o| match o {
                Overlay::Float(f, _, content) if f.focusable => Some((f.id, content.is_some())),
                _ => None,
            })
        })
        .flatten();
        if let Some((id, has_content)) = escape_claiming_float {
            self.dismiss_float(backend);
            let reaction = Reaction::Redraw;
            return Some(if has_content {
                reaction.merge(sink.dispatch(&UiEvent::PopoverDismissed(id), None))
            } else {
                reaction
            });
        }

        None
    }

    /// Persists the one event [`Self::widget_state`] tracks
    /// uncontrolled-by-default, regardless of what `sink` goes on to do
    /// with it: a divider drag's resolved ratio
    /// ([`crate::host::resolve_split_ratio`]'s own counterpart). Never
    /// changes `event` itself — a controlled app's own handling of the
    /// same event is unaffected. Returns [`Reaction::Redraw`] for it, and
    /// for a tab activation, close or drag-to-reorder and a tree row's
    /// expand toggle, whose widget just changed its own state: a binding
    /// with no render callback of its own (so
    /// `host::callback_reaction_for_render`'s render-triggered redraw
    /// never kicks in) still needs the frame that paints the change, even
    /// when the sink leaves the event itself unhandled.
    fn persist_widget_state(&self, event: &UiEvent) -> quadraui::Reaction {
        use quadraui::Reaction;
        match event {
            UiEvent::SplitDividerDragged {
                tree,
                split_index,
                new_ratio,
            } => {
                apply_split_divider_drag(&self.widget_state, *tree, *split_index, *new_ratio);
                Reaction::Redraw
            }
            UiEvent::TabBar(
                _,
                TabBarEvent::TabActivated { .. }
                | TabBarEvent::TabClosed { .. }
                | TabBarEvent::TabReordered { .. },
            )
            | UiEvent::Tree(_, TreeEvent::RowToggleExpand { .. }) => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }

    /// Routes a non-double-click-aware `MouseDown`/`DoubleClick` landing
    /// on `HitDetail::WidgetBody` through the matched
    /// [`crate::layout::LeafDescriptor::Widget`]'s own
    /// [`DynWidget::handle`]. Resolves `widget`'s layout fresh against
    /// `area` rather than reusing anything from paint time — see
    /// [`PaintedHit::Widget`]'s own doc for why nothing is stashed to
    /// reuse. An empty [`DynWidgetClickOutcome`] (no-op) when `id` doesn't
    /// name a `PaintedHit::Widget` this frame.
    fn dispatch_dyn_widget_click(
        &self,
        id: WidgetId,
        click: PointerClick,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> DynWidgetClickOutcome {
        let PointerClick {
            position,
            button,
            modifiers,
            double_click,
        } = click;
        let Some((area, widget)) = dyn_widget_hit(&self.hit_map.borrow(), id) else {
            return DynWidgetClickOutcome::default();
        };
        let local = Point::new(position.x - area.x, position.y - area.y);
        let routed = RoutedEvent::Pointer {
            kind: if double_click {
                PointerKind::DoubleClick(button)
            } else {
                PointerKind::Down(button)
            },
            sub: None,
            local,
            mods: modifiers,
        };
        self.dyn_widget_dispatch(id, &widget, area, routed, backend, sink)
    }

    /// Routes a wheel notch at `position` to the topmost
    /// `PaintedHit::Widget` whose area contains it, through that leaf's
    /// own [`DynWidget::handle`] as a [`RoutedEvent::Wheel`]. An empty
    /// [`DynWidgetClickOutcome`] (no-op) when no painted widget is under
    /// the pointer.
    fn dispatch_dyn_widget_wheel(
        &self,
        position: Point,
        delta: quadraui::ScrollDelta,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> DynWidgetClickOutcome {
        let hit = self
            .hit_map
            .borrow()
            .iter()
            .rev()
            .find_map(|hit| match hit {
                PaintedHit::Widget { id, area, widget } if area.contains(position) => {
                    Some((*id, *area, Rc::clone(widget)))
                }
                _ => None,
            });
        let Some((id, area, widget)) = hit else {
            return DynWidgetClickOutcome::default();
        };
        let routed = RoutedEvent::Wheel {
            dx: delta.x,
            dy: delta.y,
            local: Point::new(position.x - area.x, position.y - area.y),
            mods: Modifiers::default(),
        };
        self.dyn_widget_dispatch(id, &widget, area, routed, backend, sink)
    }

    /// Routes a `KeyPressed`/`CharTyped`/`ClipboardPaste` to whichever
    /// [`crate::layout::LeafDescriptor::Widget`] leaf currently holds
    /// engine focus, through that leaf's own [`DynWidget::handle`] — the
    /// generic seam's counterpart of the hand-written focused-key block
    /// [`Self::handle`] has for a generic leaf.
    /// `CharTyped`/`ClipboardPaste` both map to [`RoutedEvent::Text`], the
    /// same shape a committed IME string arrives as — a widget whose
    /// `Interactive::handle` treats "text with no active edit" as the
    /// start of one (e.g. [`CellGrid`]) treats a paste the same way; see
    /// [`CellGridEvent`]'s own doc for why that means a paste never
    /// spreads across more than the cursor cell here, unlike the deleted
    /// [`CellGridController`]-based `PasteRequested` wire event. An empty
    /// [`DynWidgetClickOutcome`] (no-op) when nothing is focused, or the
    /// focused id doesn't name a `PaintedHit::Widget` this frame.
    fn dispatch_dyn_widget_key(
        &self,
        event: &UiEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> DynWidgetClickOutcome {
        let Some(focused) = backend.focus_tree().focused_id().copied() else {
            return DynWidgetClickOutcome::default();
        };
        let Some((area, widget)) = dyn_widget_hit(&self.hit_map.borrow(), focused) else {
            return DynWidgetClickOutcome::default();
        };
        let Some(routed) = quadraui::compose::routed_event(event, area, &[])
            .filter(|r| matches!(r, RoutedEvent::Key(_) | RoutedEvent::Text(_)))
        else {
            return DynWidgetClickOutcome::default();
        };
        self.dyn_widget_dispatch(focused, &widget, area, routed, backend, sink)
    }

    /// Routes a `MouseMoved`/`MouseUp` to whichever [`PaintedHit::Widget`]
    /// leaf currently holds [`Self::dyn_widget_capture`] — the generic
    /// seam's counterpart of [`Self::active_drag`]/[`Self::scrollbar_drag`]/
    /// [`Self::column_drag`]/[`Self::scroll_drag`]'s own drag-continuation
    /// routing, needed because [`EventHost::capture_pointer`]'s own
    /// contract ("route every subsequent pointer event to `id` ...
    /// regardless of where the pointer moves") has no generic
    /// implementation yet outside those four bespoke state machines. An
    /// empty [`DynWidgetClickOutcome`] (no-op) when nothing is captured,
    /// or the captured id doesn't name a `PaintedHit::Widget` this frame
    /// (it stopped painting mid-drag).
    fn dispatch_dyn_widget_captured_move(
        &self,
        position: Point,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> DynWidgetClickOutcome {
        let Some(id) = *self.dyn_widget_capture.borrow() else {
            return DynWidgetClickOutcome::default();
        };
        let Some((area, widget)) = dyn_widget_hit(&self.hit_map.borrow(), id) else {
            return DynWidgetClickOutcome::default();
        };
        let routed = RoutedEvent::Pointer {
            kind: PointerKind::Move,
            sub: None,
            local: Point::new(position.x - area.x, position.y - area.y),
            mods: Modifiers::default(),
        };
        self.dyn_widget_dispatch(id, &widget, area, routed, backend, sink)
    }

    /// Routes an uncaptured pointer move's hover change to the generic
    /// leaves involved, through their own [`DynWidget::handle`]: a `Leave`
    /// to the leaf the pointer has just left, and an `Enter` to the leaf
    /// it arrives on, and a `Move` to the leaf it stays on when that leaf
    /// sets [`quadraui::interactive::Interactive::RECEIVES_HOVER_MOVES`] —
    /// the same hover tracking the native runtime does, so both report the
    /// same events. Each event a
    /// leaf reports (a `Canvas` region's `RegionHovered`, say) reaches
    /// `sink` alongside the generic `MouseEntered`/`MouseLeft` pair.
    fn route_dyn_widget_hover(
        &self,
        now: Option<WidgetId>,
        position: Point,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> quadraui::Reaction {
        let prev = self.dyn_widget_hover.replace(now);
        let mut reaction = quadraui::Reaction::Continue;
        if prev == now {
            let Some(id) = now else {
                return reaction;
            };
            let receives_moves = dyn_widget_hit(&self.hit_map.borrow(), id)
                .is_some_and(|(_, widget)| widget.receives_hover_moves());
            if receives_moves {
                reaction = self.dispatch_dyn_widget_pointer(
                    id,
                    PointerKind::Move,
                    position,
                    backend,
                    sink,
                );
            }
            return reaction;
        }
        if let Some(id) = prev {
            reaction = reaction.merge(self.dispatch_dyn_widget_pointer(
                id,
                PointerKind::Leave,
                position,
                backend,
                sink,
            ));
        }
        if let Some(id) = now {
            reaction = reaction.merge(self.dispatch_dyn_widget_pointer(
                id,
                PointerKind::Enter,
                position,
                backend,
                sink,
            ));
        }
        reaction
    }

    /// Routes one pointer `kind` at `position` to the painted generic
    /// leaf `id` and dispatches whatever event it reports. A no-op when
    /// `id` did not paint this frame.
    fn dispatch_dyn_widget_pointer(
        &self,
        id: WidgetId,
        kind: PointerKind,
        position: Point,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> quadraui::Reaction {
        let Some((area, widget)) = dyn_widget_hit(&self.hit_map.borrow(), id) else {
            return quadraui::Reaction::Continue;
        };
        let routed = RoutedEvent::Pointer {
            kind,
            sub: None,
            local: Point::new(position.x - area.x, position.y - area.y),
            mods: Modifiers::default(),
        };
        let outcome = self.dyn_widget_dispatch(id, &widget, area, routed, backend, sink);
        match outcome.event {
            Some(event) => outcome.reaction.merge(sink.dispatch(&event, None)),
            None => outcome.reaction,
        }
    }

    /// The focused leaf and its focused sub-part, for
    /// [`EventHost::is_focused`]: the backend's focus, with the sub-part
    /// from [`Self::dyn_widget_focus_sub`] when the backend names none and
    /// the recorded request is for the same leaf. A recorded sub-part for
    /// a leaf that has since lost focus is dropped.
    fn dyn_widget_focus(&self, backend: &dyn Backend) -> Option<quadraui::FocusAddress> {
        let (id, sub) = *backend.focus_tree().focused()?;
        let mut recorded = self.dyn_widget_focus_sub.borrow_mut();
        if recorded.is_some_and(|(rid, _)| rid != id) {
            *recorded = None;
        }
        let sub = sub.or_else(|| recorded.and_then(|(_, s)| s));
        Some((id, sub))
    }

    /// Runs `widget.handle` for one already-constructed [`RoutedEvent`]
    /// against `area`, applying whatever [`EventCx`] intents it recorded
    /// (focus/redraw/emit/pointer-capture) the same way regardless of
    /// which caller (click, focused-key, or captured-drag routing)
    /// resolved the event — and, whenever the call produced a real
    /// outcome (not a bare [`Handled::Ignored`]), also checks
    /// [`Self::dyn_widget_cells_requested`] and dispatches its own event
    /// too, mirroring the deleted [`CellGridController`]-based
    /// `dispatch_cell_grid_outcome`'s identical "whenever outcome wasn't
    /// Ignored" doc.
    fn dyn_widget_dispatch(
        &self,
        id: WidgetId,
        widget: &Rc<dyn DynWidget>,
        area: Rect,
        routed: RoutedEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> DynWidgetClickOutcome {
        self.dyn_widget_dispatch_with_focus(
            id,
            widget.as_ref(),
            area,
            DispatchInput::Routed(routed),
            backend,
            sink,
            DispatchFocus::Tree,
        )
        .unwrap_or_default()
    }

    /// [`Self::dyn_widget_dispatch`]'s body, for any widget: `input` is
    /// either an already-routed event or a raw one, which is routed here
    /// against the widget's own layout and sub-regions
    /// ([`quadraui::compose::routed_event`]) — `None` when a raw event is
    /// one no widget handles. `focus` says how the widget relates to the
    /// backend's focus (see [`DispatchFocus`]).
    #[allow(clippy::too_many_arguments)]
    fn dyn_widget_dispatch_with_focus(
        &self,
        id: WidgetId,
        widget: &dyn DynWidget,
        area: Rect,
        input: DispatchInput<'_>,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
        focus: DispatchFocus,
    ) -> Option<DynWidgetClickOutcome> {
        // A widget's layout reads its own state from the runtime store, so
        // this engine's store is the one active while it lays out.
        self.widget_states.activate();
        let (units, layout) = dyn_widget_layout(id, widget, area, backend);
        let routed = match input {
            DispatchInput::Routed(routed) => routed,
            DispatchInput::Raw(event) => {
                quadraui::compose::routed_event(event, area, &widget.sub_regions(layout.as_ref()))?
            }
        };

        let mut intents = DynWidgetIntents::default();
        let focused = self.dyn_widget_focus(backend);
        let handled = self.widget_states.with(|states| {
            let state = states.state_for(dyn_state_key(id, widget), widget);
            let mut host = DynWidgetEventHost {
                units,
                focused,
                whole_world: focus == DispatchFocus::Modal,
                intents: &mut intents,
            };
            let mut cx = EventCx::new(id, &mut host);
            widget.handle(state, &routed, layout.as_ref(), &mut cx)
        });

        let mut outcome = DynWidgetClickOutcome {
            focus_request: intents.focus_request,
            ..DynWidgetClickOutcome::default()
        };
        if let Some((focus_id, sub)) = intents
            .focus_request
            .filter(|_| focus == DispatchFocus::Tree)
        {
            *self.dyn_widget_focus_sub.borrow_mut() = Some((focus_id, sub));
            if backend.set_focus(Some(focus_id)) {
                let focus_reaction = sink.dispatch(&UiEvent::FocusChanged(Some(focus_id)), None);
                outcome.reaction = outcome.reaction.merge(focus_reaction);
            }
        }
        if intents.capture_requested {
            *self.dyn_widget_capture.borrow_mut() = Some(id);
        }
        if intents.release_requested {
            *self.dyn_widget_capture.borrow_mut() = None;
        }
        if intents.redraw {
            outcome.reaction = outcome.reaction.merge(quadraui::Reaction::Redraw);
        }
        let reported = !intents.emitted.is_empty();
        for emitted in intents.emitted {
            let reaction = sink.dispatch(&emitted, Some(&HitDetail::WidgetBody));
            outcome.reaction = outcome.reaction.merge(reaction);
        }
        match handled {
            Handled::Event(replacement) => outcome.event = Some(replacement),
            Handled::Consumed => {
                outcome.consumed = true;
                outcome.reaction = outcome.reaction.merge(quadraui::Reaction::Redraw);
            }
            // A focused leaf that answers a key `Ignored` after emitting
            // its own report of it (a tab bar's, list's or tree's scoped
            // `KeyPressed`) has delivered that key once already, so the
            // raw `KeyPressed` does not reach the handler as well.
            Handled::Ignored
                if reported
                    && focus == DispatchFocus::Tree
                    && matches!(routed, RoutedEvent::Key(_)) =>
            {
                outcome.consumed = true;
            }
            Handled::Ignored => {}
        }

        if outcome.event.is_some() || outcome.consumed {
            // The content the input just brought into view, asked of the
            // widget against a layout of the state `handle` wrote.
            let (_, after) = dyn_widget_layout(id, widget, area, backend);
            let requested = self.widget_states.with(|states| {
                let state = states.state_for(dyn_state_key(id, widget), widget);
                widget.data_requested(state, after.as_ref())
            });
            if let Some(requested) = requested {
                let reaction = sink.dispatch(&requested, Some(&HitDetail::WidgetBody));
                outcome.reaction = outcome.reaction.merge(reaction);
            }
        }
        Some(outcome)
    }

    /// Enters a just-whole-widget-focused [`quadraui::FocusSpec::Children`]
    /// leaf's first (`forward`) or last child — [`Self::render_overlays`]'s
    /// own seeding and [`Self::handle`]'s layout-dialog re-entry both call
    /// through here rather than replaying via [`Self::route`].
    fn enter_dyn_widget_first_child(
        &self,
        (id, area, widget): (WidgetId, Rect, Rc<dyn DynWidget>),
        forward: bool,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> quadraui::Reaction {
        let key = if forward {
            NamedKey::Tab
        } else {
            NamedKey::BackTab
        };
        let routed = RoutedEvent::Key(quadraui::interactive::KeyEvent {
            key: Key::Named(key),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        let widget = Self::edge_focus_view(&widget);
        let outcome = self.dyn_widget_dispatch(id, &widget, area, routed, backend, sink);
        outcome
            .reaction
            .merge(outcome.event.map_or(quadraui::Reaction::Continue, |e| {
                sink.dispatch(&e, Some(&HitDetail::WidgetBody))
            }))
    }

    /// `widget`'s `Form.focused_field` cleared, if set, so the key above
    /// lands on its edge field rather than a stale/host-pinned one.
    fn edge_focus_view(widget: &Rc<dyn DynWidget>) -> Rc<dyn DynWidget> {
        match widget.as_any().downcast_ref::<quadraui::Form>() {
            Some(form) if form.focused_field.is_some() => Rc::new(quadraui::Form {
                focused_field: None,
                ..form.clone()
            }),
            _ => Rc::clone(widget),
        }
    }

    /// [`tab_past_child_stops`] against the main tree's hits, scrolling
    /// the newly focused stop into view.
    fn tab_past_child_stops(
        &self,
        event: &UiEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> Option<quadraui::Reaction> {
        let focused = self.dyn_widget_focus(backend);
        let (next, reaction) =
            tab_past_child_stops(&self.hit_map.borrow(), &[], focused, event, backend, sink)?;
        if matches!(reaction, quadraui::Reaction::Exit) {
            return Some(reaction);
        }
        Some(reaction.merge(self.scroll_focused_child_into_view(next, sink)))
    }

    /// Routes `event` against the popups the painted generic leaves have
    /// open, through [`quadraui::popup::route_popup_event`] — the same
    /// rules the widget-contract runtime applies — delivering each owner's
    /// routed event through its own [`DynWidget::handle`] and dispatching
    /// whatever it reports. Nothing routes while a modal is open: popups
    /// do not paint then.
    fn route_widget_popups(
        &self,
        event: &UiEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> PopupOutcome {
        if !backend.modal_stack_handle().borrow().is_empty() {
            return PopupOutcome::Unclaimed(quadraui::Reaction::Continue);
        }
        let owners: Vec<(WidgetId, Rect, Rc<dyn DynWidget>)> = self
            .hit_map
            .borrow()
            .iter()
            .filter_map(|hit| match hit {
                PaintedHit::Widget { id, area, widget } if widget.opens_popups() => {
                    Some((*id, *area, Rc::clone(widget)))
                }
                _ => None,
            })
            .collect();
        if owners.is_empty() {
            return PopupOutcome::Unclaimed(quadraui::Reaction::Continue);
        }
        let popups = quadraui::popup::resolve_open_popups(
            &*backend,
            owners.iter().map(|(id, area, w)| (*id, *area, w.as_ref())),
        );
        if popups.is_empty() {
            return PopupOutcome::Unclaimed(quadraui::Reaction::Continue);
        }
        let routing = quadraui::popup::route_popup_event(
            event,
            &*backend,
            &popups,
            self.dyn_widget_capture.borrow().is_some(),
            |owner, position| {
                owners
                    .iter()
                    .any(|(id, area, _)| id == owner && area.contains(position))
            },
        );
        let mut reaction = quadraui::Reaction::Continue;
        for (owner, routed) in routing.deliveries {
            let Some((_, area, widget)) = owners.iter().find(|(id, _, _)| *id == owner) else {
                continue;
            };
            let outcome = self
                .dyn_widget_dispatch_with_focus(
                    owner,
                    widget.as_ref(),
                    *area,
                    DispatchInput::Routed(routed),
                    backend,
                    sink,
                    DispatchFocus::Popup,
                )
                .unwrap_or_default();
            reaction = reaction.merge(outcome.reaction);
            if let Some(resolved) = outcome.event {
                reaction = reaction
                    .merge(quadraui::Reaction::Redraw)
                    .merge(sink.dispatch(&resolved, Some(&HitDetail::WidgetBody)));
            } else if outcome.consumed {
                reaction = reaction.merge(quadraui::Reaction::Redraw);
            }
        }
        if routing.claimed {
            PopupOutcome::Claimed(reaction)
        } else {
            PopupOutcome::Unclaimed(reaction)
        }
    }

    /// Routes one input event and returns how the host should react.
    ///
    /// Every event first feeds this thread's ambient pointer state
    /// ([`quadraui::interaction::track_pointer`]), which the widgets read
    /// at paint time for hover and press; a change there asks for a
    /// redraw whatever the routing below returns. Feeding an event the
    /// host's runner already tracked is a no-op, so a host may route
    /// through both.
    pub fn handle(
        &mut self,
        event: UiEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> quadraui::Reaction {
        self.widget_states.activate();
        let pointer = if quadraui::interaction::track_pointer(&event) {
            quadraui::Reaction::Redraw
        } else {
            quadraui::Reaction::Continue
        };
        // A per-child-stops widget (a form) that a host pushes focus onto, or
        // that a layout dialog's cycle re-enters, forgets its last child and
        // enters its edge child as Tab (or Shift-Tab, stepping back) would.
        let (previous, dialog) = (self.last_focus_seen.get(), self.layout_dialog());
        let entering = match &event {
            UiEvent::FocusChanged(Some(id))
                if backend.focus_tree().focused_id() != Some(id)
                    || (dialog.is_some() && previous.is_some_and(|from| from != *id)) =>
            {
                let hits =
                    dialog.map_or_else(|| self.hit_map.borrow(), |d| d.content.hits.borrow());
                dyn_widget_hit(&hits, *id)
                    .filter(|(_, w)| matches!(w.focus(), quadraui::FocusSpec::Children(s) if !s.is_empty()))
                    .map(|_| *id)
            }
            _ => None,
        };
        let mut key = NamedKey::Tab;
        if let (Some(id), true) = (entering, dialog.is_some()) {
            self.widget_states.with(|states| states.remove(&id));
            self.dyn_widget_focus_sub.take();
            let stops = self.tab_stops();
            let pos = |x: WidgetId| stops.iter().position(|(s, _)| *s == x);
            if let (Some(f), Some(t), n) = (previous.and_then(pos), pos(id), stops.len()) {
                if f == (t + 1) % n && t != (f + 1) % n {
                    key = NamedKey::BackTab;
                }
            }
        }
        let mut reaction = pointer.merge(self.route(event, backend, sink));
        if let Some(id) = entering {
            let hit = self
                .layout_dialog()
                .and_then(|d| dyn_widget_hit(&d.content.hits.borrow(), id));
            let tab = UiEvent::KeyPressed {
                key: Key::Named(key),
                modifiers: Modifiers::default(),
                repeat: false,
            };
            reaction = reaction.merge(match hit {
                None => self.route(tab, backend, sink),
                Some((area, widget)) => self.enter_dyn_widget_first_child(
                    (id, area, widget),
                    matches!(key, NamedKey::Tab),
                    backend,
                    sink,
                ),
            });
        }
        self.last_focus_seen
            .set(backend.focus_tree().focused_id().copied());
        reaction
    }

    /// The drag-out step of an armed [`Self::gesture_drag`] for a pointer
    /// at `position`: the first move outside `window` per excursion asks
    /// `sink` for the dragged rows' files ([`EventSink::drag_out_paths`])
    /// and hands them to `services`'
    /// [`quadraui::PlatformServices::begin_drag_out`]. Once the OS owns the
    /// drag the in-window gesture is over — the backend never sees this
    /// press's `MouseUp` — so it is cleared and reported as
    /// [`DragGestureWireEvent::DragCancelled`]. No paths, or a backend with
    /// no drag-out session (`Unsupported`), leaves the gesture armed so
    /// the pointer can still come back and drop. A no-op returning
    /// `Continue` when no gesture is armed.
    fn continue_gesture_drag_out(
        &self,
        window: Rect,
        position: Point,
        services: &dyn quadraui::PlatformServices,
        sink: &mut dyn EventSink,
    ) -> quadraui::Reaction {
        let request = self.gesture_drag.borrow_mut().as_mut().and_then(|active| {
            let outside = pointer_left_window(window, position);
            let ask = outside && !active.drag_out_attempted;
            active.drag_out_attempted = outside;
            ask.then(|| (active.source, active.indices.clone()))
        });
        let Some((source, indices)) = request else {
            return quadraui::Reaction::Continue;
        };
        let paths = sink.drag_out_paths(source, &indices);
        if paths.is_empty() {
            return quadraui::Reaction::Continue;
        }
        let payload = quadraui::DragOutPayload::new().with_files(paths);
        if services.begin_drag_out(payload).is_err() {
            return quadraui::Reaction::Continue;
        }
        *self.gesture_drag.borrow_mut() = None;
        sink.dispatch_drag_gesture(DragGestureWireEvent::DragCancelled { id: source })
    }

    fn route(
        &mut self,
        mut event: UiEvent,
        backend: &mut dyn Backend,
        sink: &mut dyn EventSink,
    ) -> quadraui::Reaction {
        use quadraui::Reaction;

        // Backdrop dismiss can't tell this popup from a palette; it reports
        // `ContextMenuDismissed` itself, so its stray `Palette` close is dropped.
        if matches!(&event, UiEvent::Palette(id, quadraui::PaletteEvent::Closed) if id.as_str() == "qui-context-menu")
        {
            return Reaction::Continue;
        }

        // A tooltip auto-dismissed below: every return path redraws
        // (`continue_or_tooltip_redraw`) so it leaves the screen.
        let mut tooltip_dismissed = false;

        // The repaint a focused generic widget asked for on a key it still
        // let travel on (`Handled::Ignored`), merged into the final result.
        let mut widget_key_reaction = Reaction::Continue;

        // An armed `Self::gesture_drag` dropping, starting and moving over
        // a target, merged into the final result.
        let mut gesture_reaction = Reaction::Continue;
        let mut drag_started_reaction = Reaction::Continue;
        let mut drag_over_reaction = Reaction::Continue;

        // The event (if any) a captured `DynWidget`'s own `MouseUp`
        // resolved to below (e.g. a `TabBar`'s drag-to-reorder release
        // becoming `TabBarEvent::TabReordered`) and whatever that widget
        // asked for while handling it, merged into the final result —
        // mirrors every other widget-dispatch call site's own reaction
        // handling (e.g. `Self::dispatch_dyn_widget_key`'s).
        let mut captured_release_reaction = Reaction::Continue;

        // A `MouseUp` always ends an armed divider/scrollbar drag here, ahead
        // of the menu-bar/context-menu routing below, which can return
        // `Consumed` (an item click, an outside-click dismissal) early.
        if matches!(event, UiEvent::MouseUp { .. }) {
            *self.active_drag.borrow_mut() = None;
            *self.scroll_drag.borrow_mut() = None;
            // Ends an armed `GestureDrag` the same way, dispatching
            // `Dropped` when it ended over a valid drop target (its own
            // `target` is `Some`) or `DragCancelled` otherwise — the
            // gesture is cleared either way.
            if let Some(gesture) = self.gesture_drag.borrow_mut().take() {
                gesture_reaction = match gesture.target {
                    Some((target_id, target_detail)) => {
                        sink.dispatch_drag_gesture(DragGestureWireEvent::Dropped {
                            source_id: gesture.source,
                            indices: gesture.indices,
                            target_id,
                            target_idx: drag_target_idx(
                                &self.drag_roles.borrow(),
                                target_id,
                                &target_detail,
                            ),
                            modifiers: gesture.modifiers,
                        })
                    }
                    None => sink.dispatch_drag_gesture(DragGestureWireEvent::DragCancelled {
                        id: gesture.source,
                    }),
                };
            }
            // Ends a [`Self::dyn_widget_capture`] drag the same way — a
            // captured `DynWidget` (e.g. `CellGrid`'s own
            // drag-to-extend-selection) gets this `MouseUp` routed to it
            // first, so its own `RoutedEvent::Pointer { kind:
            // PointerKind::Up, .. }` arm can clear whatever drag state it
            // holds (`CellGridState::drag_anchor`), then the capture is
            // cleared unconditionally regardless of what `handle`
            // reported — mirrors every reset above: a release outside the
            // widget's own rect still ends it.
            let captured = self.dyn_widget_capture.borrow_mut().take();
            if let Some(id) = captured {
                let hit = dyn_widget_hit(&self.hit_map.borrow(), id);
                if let Some((area, widget)) = hit {
                    if let UiEvent::MouseUp {
                        position, button, ..
                    } = &event
                    {
                        let routed = RoutedEvent::Pointer {
                            kind: PointerKind::Up(*button),
                            sub: None,
                            local: Point::new(position.x - area.x, position.y - area.y),
                            mods: Modifiers::default(),
                        };
                        let outcome =
                            self.dyn_widget_dispatch(id, &widget, area, routed, backend, sink);
                        captured_release_reaction =
                            captured_release_reaction.merge(outcome.reaction);
                        if let Some(further) = outcome.event {
                            let persisted = self.persist_widget_state(&further);
                            let reaction = sink.dispatch(&further, Some(&HitDetail::WidgetBody));
                            captured_release_reaction =
                                captured_release_reaction.merge(persisted).merge(reaction);
                        }
                    }
                }
            }
        }

        // Any press or key hides a tooltip, before anything can consume the
        // event, without claiming it: a tooltip is non-interactive chrome.
        if matches!(
            event,
            UiEvent::MouseDown { .. } | UiEvent::KeyPressed { .. }
        ) && self.hide_tooltip()
        {
            // Not returned directly — `tooltip_dismissed` is merged into
            // the final `Reaction` below, so a click that both dismisses
            // the tooltip and goes on to do something else (e.g. focus a
            // button) still redraws for the dismissal even when nothing
            // else would have.
            tooltip_dismissed = true;
        }

        // A directly-dispatched `UiEvent::FocusChanged` (Tab-cycling, a test
        // harness's `focus(id)`) moves keyboard focus to the widget it names,
        // so the keys that follow reach it, and scrolls a child only partly
        // inside its `Scroll` into view, as a click-driven focus change does.
        let mut scroll_into_view_reaction = Reaction::Continue;
        if let UiEvent::FocusChanged(Some(id)) = &event {
            if backend.focus_tree().focused_id() != Some(id) {
                backend.set_focus(Some(*id));
            }
            scroll_into_view_reaction = self.scroll_focused_child_into_view(*id, sink);
            if matches!(scroll_into_view_reaction, Reaction::Exit) {
                return scroll_into_view_reaction;
            }
        }

        // A widget's open popups (an open `ComboBox` list, an `AppMenu`
        // dropdown) paint above every leaf, so they see the event first:
        // an event landing on one reaches its owner, and nothing under it
        // sees the event; a press elsewhere or Escape dismisses them.
        let popup_routing = self.route_widget_popups(&event, backend, sink);
        if matches!(popup_routing, PopupOutcome::Claimed(_)) || popup_routing.exits() {
            return popup_routing
                .reaction()
                .merge(continue_or_tooltip_redraw(tooltip_dismissed));
        }
        let popup_reaction = popup_routing.reaction();

        // `Self::overlays`, topmost first: a toast claims presses on its own
        // regions, the active modal dialog everything, a context menu its
        // own events, completions/rich-text popups Escape and presses, a
        // focusable float Escape. `None`: none claimed it.
        if let Some(reaction) = self.dispatch_overlays(&event, backend, sink) {
            return reaction.merge(continue_or_tooltip_redraw(tooltip_dismissed));
        }

        // A `KeyPressed`/`CharTyped`/`ClipboardPaste` landing on a
        // focused [`crate::widget_kinds::WIDGET_KINDS`] leaf (e.g. a
        // `"cell_grid"`) routes through its own [`DynWidget::handle`] —
        // `DynWidget::handle` reports [`Handled::Ignored`] for anything
        // it doesn't recognize, so trying this unconditionally is safe
        // even when nothing focused names a `PaintedHit::Widget` this
        // frame. `CharTyped`/`ClipboardPaste` reach this block because a
        // widget like [`CellGrid`] treats both as
        // the [`RoutedEvent::Text`] a committed IME string would produce
        // — see [`Self::dispatch_dyn_widget_key`]'s own doc for why that
        // means a paste never spreads past the cursor cell.
        if matches!(
            event,
            UiEvent::KeyPressed { .. } | UiEvent::CharTyped(_) | UiEvent::ClipboardPaste(_)
        ) {
            if let Some(reaction) = self.tab_past_child_stops(&event, backend, sink) {
                return reaction.merge(continue_or_tooltip_redraw(tooltip_dismissed));
            }
            let outcome = self.dispatch_dyn_widget_key(&event, backend, sink);
            if matches!(outcome.reaction, Reaction::Exit) {
                return outcome.reaction;
            }
            if let Some(replacement) = outcome.event {
                let persisted = self.persist_widget_state(&replacement);
                let reaction = sink.dispatch(&replacement, Some(&HitDetail::WidgetBody));
                return outcome
                    .reaction
                    .merge(persisted)
                    .merge(reaction)
                    .merge(continue_or_tooltip_redraw(tooltip_dismissed));
            } else if outcome.consumed {
                return outcome
                    .reaction
                    .merge(continue_or_tooltip_redraw(tooltip_dismissed));
            }
            widget_key_reaction = outcome.reaction;
        }

        // A `KeyPressed` nothing above claimed: if it matches a painted
        // `menu_bar`'s own item `key_equivalent` (Ctrl and Cmd folded
        // into one primary modifier — see [`menu_key_equivalent_match`]'s
        // own doc), it activates that item exactly as a click would, the
        // same [`UiEvent::MenuActivated`] a native install or the painted
        // dropdown's own click already reports — so a binding that
        // registers `on_activate` for a menu item never has to also
        // hand-write a key-to-item lookup table of its own. Tried only
        // after every focused widget above has had first claim on the
        // key (a focused text field's own Ctrl+C never reaches here,
        // since [`Self::dispatch_dyn_widget_key`] above already consumed
        // or replaced it).
        if let UiEvent::KeyPressed { key, modifiers, .. } = &event {
            if let Some(item) = menu_key_equivalent_match(&self.hit_map.borrow(), key, modifiers) {
                let replacement = UiEvent::MenuActivated(item);
                let persisted = self.persist_widget_state(&replacement);
                let reaction = sink.dispatch(&replacement, None);
                return persisted
                    .merge(reaction)
                    .merge(continue_or_tooltip_redraw(tooltip_dismissed));
            }
        }

        // A wheel `Scroll` over a [`crate::widget_kinds::WIDGET_KINDS`]
        // leaf goes to the topmost painted widget under the pointer as a
        // [`RoutedEvent::Wheel`], the same hit-under-cursor rule the Rust
        // runtime's widget wheel routing follows. A widget that ignores
        // the wheel falls through to the scroll handling below.
        if let UiEvent::Scroll {
            position, delta, ..
        } = &event
        {
            let outcome = self.dispatch_dyn_widget_wheel(*position, *delta, backend, sink);
            if matches!(outcome.reaction, Reaction::Exit) {
                return outcome.reaction;
            }
            if let Some(replacement) = outcome.event {
                let reaction = sink.dispatch(&replacement, Some(&HitDetail::WidgetBody));
                return outcome
                    .reaction
                    .merge(reaction)
                    .merge(continue_or_tooltip_redraw(tooltip_dismissed));
            } else if outcome.consumed {
                return outcome
                    .reaction
                    .merge(continue_or_tooltip_redraw(tooltip_dismissed));
            }
        }

        // A `MouseDown`/click-to-focus on a `"cell_grid"` leaf decodes
        // as a `crate::layout::LeafDescriptor::Widget`, so it hits
        // `HitDetail::WidgetBody` through the generic hit-test pipeline
        // below, the same as every other `WIDGET_KINDS` member —
        // [`Self::dispatch_dyn_widget_click`] (and, through it,
        // [`Self::dyn_widget_dispatch`]'s own focus-request handling)
        // covers click-to-focus generically, and its wheel scrolling
        // arrives through the generic widget wheel dispatch above.
        //
        // A move with the left button held continues whichever
        // [`crate::widget_kinds::WIDGET_KINDS`] leaf's own in-progress
        // drag (if any) a prior `MouseDown` armed via
        // [`EventHost::capture_pointer`] — the generic counterpart of the
        // scrollbar-drag-continuation block above, routed through [`Self::dispatch_dyn_widget_captured_move`]
        // rather than a bare `Consumed` check since a widget like
        // [`CellGrid`] can report a real `Navigated` (selection-extending)
        // event as the dragged range grows.
        if let UiEvent::MouseMoved { position, .. } = &event {
            let outcome = self.dispatch_dyn_widget_captured_move(*position, backend, sink);
            if matches!(outcome.reaction, Reaction::Exit) {
                return outcome.reaction;
            }
            if let Some(replacement) = outcome.event {
                let reaction = sink.dispatch(&replacement, Some(&HitDetail::WidgetBody));
                return outcome.reaction.merge(reaction);
            } else if outcome.consumed {
                return outcome.reaction;
            }
        }

        // Whole-widget hover bookkeeping — see `Self::hover`'s own doc.
        // Synthesizes `UiEvent::MouseEntered`/`UiEvent::MouseLeft` through
        // `sink` so a binding's own handler gets a real hit-tested hover
        // signal instead of re-deriving hit-testing itself from the raw
        // `MouseMoved` position, at `hit_test_painted`'s granularity refined
        // by `hover_part_detail` to the item sub-part a widget names (a
        // toolbar button's id). Each synthesized event carries that
        // `HitDetail`, so a button-to-button move within the same toolbar
        // (same `WidgetId`, different `WidgetPart`) still reaches the
        // binding as a hover change. Skipped while a divider/scrollbar/column drag is
        // armed — the `MouseMoved` below is about to become that drag's
        // own semantic substitute (`SplitDividerDragged`/
        // `ScrollOffsetChanged`/`ColumnResized`), not a real pointer move
        // over whatever the drag happens to pass over, so synthesizing a
        // hover change here would be event-handler noise rather than
        // signal.
        let mut hover_reaction = Reaction::Continue;
        let drag_armed = self.active_drag.borrow().is_some()
            || self.scroll_drag.borrow().is_some()
            || self.gesture_drag.borrow().is_some();
        if let UiEvent::MouseMoved { position, .. } = &event {
            if !drag_armed {
                let hits = self.hit_map.borrow();
                let hit_now = hit_test_painted(&hits, *position)
                    .map(|hit| hover_part_detail(&hits, hit, *position, backend));
                drop(hits);
                let changed = *self.hover.borrow() != hit_now;
                if changed {
                    if let Some((old_id, old_detail)) = self.hover.borrow_mut().take() {
                        hover_reaction =
                            hover_reaction.merge(sink.dispatch(
                                &UiEvent::MouseLeft { widget: old_id },
                                Some(&old_detail),
                            ));
                    }
                    if matches!(hover_reaction, Reaction::Exit) {
                        return hover_reaction;
                    }
                    if let Some((new_id, new_detail)) = &hit_now {
                        hover_reaction = hover_reaction.merge(sink.dispatch(
                            &UiEvent::MouseEntered { widget: *new_id },
                            Some(new_detail),
                        ));
                    }
                    *self.hover.borrow_mut() = hit_now;
                    if matches!(hover_reaction, Reaction::Exit) {
                        return hover_reaction;
                    }
                }
                let widget_now = self.hover.borrow().as_ref().and_then(|(id, detail)| {
                    matches!(detail, HitDetail::WidgetBody | HitDetail::WidgetPart { .. })
                        .then_some(*id)
                });
                hover_reaction = hover_reaction
                    .merge(self.route_dyn_widget_hover(widget_now, *position, backend, sink));
                if matches!(hover_reaction, Reaction::Exit) {
                    return hover_reaction;
                }
            }
        }

        // A move past the window's edge while a `Self::gesture_drag` is
        // armed may hand the drag to the OS — see
        // `Self::continue_gesture_drag_out`.
        if let UiEvent::MouseMoved { position, .. } = &event {
            let window = viewport_rect(backend);
            drag_over_reaction = drag_over_reaction.merge(self.continue_gesture_drag_out(
                window,
                *position,
                backend.services(),
                sink,
            ));
        }

        // A move while a `Self::gesture_drag` is armed updates its own
        // `target` by re-hit-testing `position` against this frame's
        // `Self::drag_roles` (via `gesture_target_at`), dispatching
        // `DragGestureWireEvent::DragOver` through
        // `sink.dispatch_drag_gesture` whenever that target changes —
        // mirrors the hover-change bookkeeping just above, but scoped to
        // drop-target leaves only and reported through the gesture's own
        // dedicated `EventSink` method rather than `MouseEntered`/
        // `MouseLeft`. Unlike the divider/scrollbar/column drags below,
        // this never rewrites `event` itself — see `GestureDrag`'s own
        // doc for why.
        if let UiEvent::MouseMoved { position, .. } = &event {
            let dispatch_over = {
                let mut gesture = self.gesture_drag.borrow_mut();
                gesture.as_mut().and_then(|active| {
                    let new_target = gesture_target_at(
                        &self.hit_map.borrow(),
                        &self.drag_roles.borrow(),
                        *position,
                    )
                    .map(|(t, d)| {
                        (
                            t,
                            drag_row_detail(&self.hit_map.borrow(), t, d, *position, backend),
                        )
                    });
                    if new_target == active.target {
                        return None;
                    }
                    active.target = new_target.clone();
                    let modifiers = active.modifiers;
                    new_target.map(|(target, target_detail)| (target, target_detail, modifiers))
                })
            };
            if let Some((target, target_detail, modifiers)) = dispatch_over {
                drag_over_reaction = drag_over_reaction.merge(sink.dispatch_drag_gesture(
                    DragGestureWireEvent::DragOver {
                        id: target,
                        target_idx: drag_target_idx(
                            &self.drag_roles.borrow(),
                            target,
                            &target_detail,
                        ),
                        modifiers,
                    },
                ));
            }
        }

        // A move while a divider drag is armed becomes the drag itself —
        // checked before the hit-test below, since `MouseMoved` has no
        // `widget` field for `event_position`/`set_event_widget` to touch.
        // A move while a `Scroll` scrollbar thumb drag is armed instead
        // becomes a `ScrollOffsetChanged` (also persisted via
        // `apply_scroll_offset`, so an uncontrolled `Scroll` actually
        // moves); the two drags are mutually exclusive, so only one of
        // these branches ever fires for a given move.
        if let UiEvent::MouseMoved { position, .. } = &event {
            if let Some(drag) = self.active_drag.borrow().as_ref() {
                if let Some(new_ratio) = drag.ratio_at(*position) {
                    event = UiEvent::SplitDividerDragged {
                        tree: drag.tree(),
                        split_index: drag.split_index(),
                        new_ratio,
                    };
                }
            } else if let Some(drag) = self.scroll_drag.borrow().as_ref() {
                let pos = match drag.axis {
                    ScrollAxis::Vertical => position.y,
                    ScrollAxis::Horizontal => position.x,
                };
                if let Some(new_offset) = drag.drag.offset_at(pos) {
                    apply_scroll_offset(&self.widget_state, drag.widget, new_offset);
                    event = UiEvent::ScrollOffsetChanged {
                        widget: drag.widget,
                        new_offset: new_offset.round() as usize,
                    };
                }
            }
        }

        // A PageUp/PageDown/Home/End the focused widget let travel on
        // (every widget had its say above) scrolls the `Scroll` the
        // focused leaf is a direct child of, through that `Scroll`'s own
        // `ScrollView::handle_key` — the keyboard counterpart of the wheel
        // handling below — and returns straight away with a
        // `ScrollOffsetChanged`. A focused `Scroll` pane itself (a
        // `show_scrollbar: true` tab stop) takes the arrow keys along its
        // axis too. With no such `Scroll`, or one whose content already
        // fits or is already at that bound, the key falls through
        // unchanged.
        if let UiEvent::KeyPressed { key, modifiers, .. } = &event {
            let paging = matches!(
                key,
                Key::Named(NamedKey::PageUp)
                    | Key::Named(NamedKey::PageDown)
                    | Key::Named(NamedKey::Home)
                    | Key::Named(NamedKey::End)
            );
            let focused = backend.focus_tree().focused_id().copied();
            let focused_scroll = focused.filter(|id| {
                let pane = |h: &_| matches!(h, PaintedHit::Scroll { id: s, tab_stop: true, .. } if s == id);
                self.hit_map.borrow().iter().any(pane)
            });
            if let Some(focused) = focused.filter(|_| paging || focused_scroll.is_some()) {
                let scroll_id = focused_scroll.or_else(|| {
                    enclosing_scroll_child(&self.hit_map.borrow(), focused)
                        .map(|(scroll_id, ..)| scroll_id)
                });
                let scrolled = scroll_id.and_then(|scroll_id| {
                    let mut view = scroll_view_at(&self.hit_map.borrow(), scroll_id)?;
                    view.focused = true;
                    let step = match view.axis {
                        ScrollAxis::Vertical => backend.line_height(),
                        ScrollAxis::Horizontal => backend.char_width(),
                    };
                    let ScrollViewEvent::Scrolled { offset: new_offset } =
                        view.handle_key(key, modifiers, step)?;
                    Some((scroll_id, new_offset))
                });
                if let Some((scroll_id, new_offset)) = scrolled {
                    apply_scroll_offset(&self.widget_state, scroll_id, new_offset);
                    event = UiEvent::ScrollOffsetChanged {
                        widget: scroll_id,
                        new_offset: new_offset.round() as usize,
                    };
                    return Reaction::Redraw.merge(sink.dispatch(&event, None));
                }
            }
        }

        let hit = event_position(&event)
            .and_then(|position| hit_test_painted(&self.hit_map.borrow(), position));
        if let Some((id, _)) = hit {
            set_event_widget(&mut event, id);
        }

        // A `FilesDropped` whose drop position lands on a leaf
        // `Self::drag_roles` marks `DropTargetKind::Rows` resolves
        // `target_id`/`target_idx` through `Self::dispatch_files_dropped_target`,
        // dispatched alongside (never instead of) the plain `FilesDropped`
        // further below — `quadraui::UiEvent::FilesDropped` has no
        // `target_id`/`target_idx` field of its own to enrich (adding one
        // would break every existing downstream `match` over
        // `quadraui::UiEvent`), so this is reported as its own, separately
        // dispatched wire shape instead.
        let mut files_dropped_reaction = Reaction::Continue;
        if let UiEvent::FilesDropped { position, .. } = &event {
            let position = *position;
            if let Some((target_id, detail)) = hit_test_painted(&self.hit_map.borrow(), position) {
                let is_rows_target = matches!(
                    self.drag_roles
                        .borrow()
                        .get(&target_id)
                        .map(|role| role.drop_target_kind),
                    Some(crate::wire::DropTargetKind::Rows)
                );
                if is_rows_target {
                    let detail = drag_row_detail(
                        &self.hit_map.borrow(),
                        target_id,
                        detail,
                        position,
                        backend,
                    );
                    files_dropped_reaction =
                        sink.dispatch_files_dropped_target(FilesDroppedTargetWireEvent {
                            target_id,
                            target_idx: drag_row_index(&detail),
                        });
                }
            }
        }

        // A `MouseDown` landing on a leaf `Self::drag_roles` marks
        // `DragRole::draggable` arms `Self::gesture_drag` and dispatches
        // `DragGestureWireEvent::DragStarted` — tracked as a side effect of
        // the press, independently of whatever semantic click event the
        // same `MouseDown` also produces further below (e.g. a draggable
        // `List` row still gets its own `ListViewEvent::SelectionChanged`;
        // "pick it up" and "select it" are not mutually exclusive effects
        // of one press). Mirrors `Self::active_drag`'s own arm timing,
        // right after `hit`/`set_event_widget` resolve the id this
        // `MouseDown` landed on.
        if let (
            UiEvent::MouseDown {
                position,
                modifiers,
                ..
            },
            Some((id, detail)),
        ) = (&event, &hit)
        {
            if self
                .drag_roles
                .borrow()
                .get(id)
                .is_some_and(|role| role.draggable)
            {
                let hit_map = self.hit_map.borrow();
                let detail = drag_row_detail(&hit_map, *id, detail.clone(), *position, backend);
                drop(hit_map);
                let indices = self
                    .widget_states
                    .with(|states| drag_source_indices(states, *id, drag_row_index(&detail)));
                *self.gesture_drag.borrow_mut() = Some(GestureDrag {
                    source: *id,
                    source_detail: detail,
                    indices: indices.clone(),
                    modifiers: *modifiers,
                    target: None,
                    drag_out_attempted: false,
                });
                drag_started_reaction = sink
                    .dispatch_drag_gesture(DragGestureWireEvent::DragStarted { id: *id, indices });
            }
        }

        // A wheel `Scroll` no widget claimed (every widget under the
        // pointer had its say above) landing on a `LayoutNode::Scroll` —
        // its empty body, its own scrollbar, or a direct child with no
        // wheel behaviour of its own (a plain `Button`, say) — scrolls
        // through `quadraui::ScrollView::handle_wheel`, persisting the
        // result via `apply_scroll_offset` the same way the drag/key
        // handling does, so an uncontrolled `Scroll` actually moves on the
        // next render. The raw event is replaced outright with the
        // `ScrollOffsetChanged` it resolves to, and `scroll_translated`
        // suppresses the `"hit"` attachment below.
        let mut scroll_translated = false;
        if let UiEvent::Scroll { delta, .. } = &event {
            if let Some((id, detail)) = &hit {
                let scroll_target = if matches!(
                    detail,
                    HitDetail::ScrollBody
                        | HitDetail::ScrollScrollbarThumb
                        | HitDetail::ScrollScrollbarTrackBefore
                        | HitDetail::ScrollScrollbarTrackAfter
                ) {
                    Some(*id)
                } else {
                    enclosing_scroll_child(&self.hit_map.borrow(), *id)
                        .map(|(scroll_id, ..)| scroll_id)
                };
                if let Some(scroll_id) = scroll_target {
                    if let Some(view) = scroll_view_at(&self.hit_map.borrow(), scroll_id) {
                        let step = match view.axis {
                            ScrollAxis::Vertical => backend.line_height(),
                            ScrollAxis::Horizontal => backend.char_width(),
                        };
                        if let Some(ScrollViewEvent::Scrolled { offset: new_offset }) =
                            view.handle_wheel(*delta, step)
                        {
                            apply_scroll_offset(&self.widget_state, scroll_id, new_offset);
                            event = UiEvent::ScrollOffsetChanged {
                                widget: scroll_id,
                                new_offset: new_offset.round() as usize,
                            };
                            scroll_translated = true;
                        }
                    }
                }
            }
        }

        // A `MouseDown` (or a bare `DoubleClick` pushed without the
        // `MouseDown`/`MouseUp` pair that precedes one on a real backend —
        // a host synthesizing clicks, e.g. a test, does this) landing on a
        // focusable painted leaf moves keyboard focus there first — matching
        // every native backend's click-to-focus convention — and, if that
        // actually changed the focused widget, dispatches a `FocusChanged`
        // event through `sink` ahead of the click event itself. Its
        // `Reaction` is combined with the main dispatch's below (via
        // `Reaction::merge`) rather than returned on its own, so a
        // non-`Continue` result from the `FocusChanged` dispatch (e.g. a
        // `Redraw`) never suppresses the click event that follows it.
        let mut focus_reaction = Reaction::Continue;
        if let Some((id, _)) = &hit {
            if matches!(
                event,
                UiEvent::MouseDown { .. } | UiEvent::DoubleClick { .. }
            ) {
                let is_focusable = self.tab_stops().iter().any(|(tid, _)| tid == id);
                if is_focusable && backend.set_focus(Some(*id)) {
                    focus_reaction = sink.dispatch(&UiEvent::FocusChanged(Some(*id)), None);
                    if matches!(focus_reaction, Reaction::Exit) {
                        return focus_reaction;
                    }
                    // The newly-focused child may be a direct child of a
                    // `Scroll`, painted only partly inside its viewport
                    // (straddling an edge) — scroll it fully into view.
                    focus_reaction =
                        focus_reaction.merge(self.scroll_focused_child_into_view(*id, sink));
                    if matches!(focus_reaction, Reaction::Exit) {
                        return focus_reaction;
                    }
                }
            }
        }

        // A `MouseDown`/`DoubleClick` either reaches the widget under it
        // (which may replace it outright with the event it stands for, in
        // which case the raw `MouseDown`/`DoubleClick` and its `"hit"` dict
        // never reach `sink` at all) or arms a container's divider/thumb
        // drag or pages its track.
        let mut attach_hit = hit.is_some() && !scroll_translated;
        // Set by the `HitDetail::WidgetBody` arm below.
        let mut widget_click_reaction = Reaction::Continue;
        // Whether `event` is now an event a widget emitted rather than the
        // one this call was handed — see `Self::follow_widget_event`.
        let mut from_widget = false;
        if let Some((id, detail)) = &hit {
            let modifiers_and_double_click = match &event {
                UiEvent::MouseDown {
                    modifiers, button, ..
                } => Some((*modifiers, false, *button)),
                UiEvent::DoubleClick { button, .. } => Some((Modifiers::default(), true, *button)),
                _ => None,
            };
            if let Some((modifiers, double_click, button)) = modifiers_and_double_click {
                if matches!(detail, HitDetail::WidgetBody) {
                    if let Some(position) = event_position(&event) {
                        let outcome = self.dispatch_dyn_widget_click(
                            *id,
                            PointerClick {
                                position,
                                button,
                                modifiers,
                                double_click,
                            },
                            backend,
                            sink,
                        );
                        if matches!(outcome.reaction, Reaction::Exit) {
                            return outcome.reaction;
                        }
                        widget_click_reaction = widget_click_reaction.merge(outcome.reaction);
                        if let Some(replacement) = outcome.event {
                            event = replacement;
                            attach_hit = false;
                            from_widget = true;
                        } else if outcome.consumed {
                            attach_hit = false;
                        }
                    }
                } else if !double_click && matches!(detail, HitDetail::SplitDivider) {
                    if let UiEvent::MouseDown { position, .. } = &event {
                        if let Some(layout) =
                            find_split_layout(&self.hit_map.borrow(), *position, *id)
                        {
                            *self.active_drag.borrow_mut() =
                                Some(ActiveDrag::Split { tree: *id, layout });
                        }
                    }
                } else if !double_click && matches!(detail, HitDetail::SplitTreeDivider { .. }) {
                    // Mirrors the `SplitDivider` arm above: arms a drag
                    // (consumed by the `MouseMoved` branch above on later
                    // moves) for the N-way `SplitTree` case instead of the
                    // two-pane `Split` one, keyed by the dragged divider's
                    // own `split_index` rather than always `0`.
                    if let HitDetail::SplitTreeDivider { split_index } = detail {
                        if let Some(layout) = find_split_tree_layout(&self.hit_map.borrow(), *id) {
                            *self.active_drag.borrow_mut() = Some(ActiveDrag::SplitTree {
                                tree: *id,
                                split_index: *split_index,
                                layout,
                            });
                        }
                    }
                } else if !double_click && matches!(detail, HitDetail::ScrollScrollbarThumb) {
                    // A press on the thumb itself arms a drag (consumed by
                    // the `MouseMoved` branch above on later moves) rather
                    // than scrolling immediately.
                    if let UiEvent::MouseDown { position, .. } = &event {
                        if let Some(scrollbar) = scroll_scrollbar(&self.hit_map.borrow(), *id) {
                            if let Some(view) = scroll_view_at(&self.hit_map.borrow(), *id) {
                                let max_offset = view.max_offset();
                                if max_offset > 0.0 {
                                    let pos = match scrollbar.axis {
                                        ScrollAxis::Vertical => position.y,
                                        ScrollAxis::Horizontal => position.x,
                                    };
                                    *self.scroll_drag.borrow_mut() = Some(ScrollDrag {
                                        widget: *id,
                                        axis: scrollbar.axis,
                                        drag: ThumbDrag::begin(
                                            pos,
                                            view.scroll_offset,
                                            scrollbar.travel(),
                                            max_offset,
                                        ),
                                    });
                                }
                            }
                        }
                    }
                    attach_hit = false;
                } else if !double_click
                    && matches!(
                        detail,
                        HitDetail::ScrollScrollbarTrackBefore
                            | HitDetail::ScrollScrollbarTrackAfter
                    )
                {
                    // A press on the bare track pages by one viewport,
                    // through `ScrollView::scroll_by` rather than
                    // re-deriving the page delta.
                    if let Some(view) = scroll_view_at(&self.hit_map.borrow(), *id) {
                        let page = if matches!(detail, HitDetail::ScrollScrollbarTrackBefore) {
                            -view.visible_len()
                        } else {
                            view.visible_len()
                        };
                        if let Some(ScrollViewEvent::Scrolled { offset: new_offset }) =
                            view.scroll_by(page)
                        {
                            apply_scroll_offset(&self.widget_state, *id, new_offset);
                            event = UiEvent::ScrollOffsetChanged {
                                widget: *id,
                                new_offset: new_offset.round() as usize,
                            };
                        }
                    }
                    attach_hit = false;
                } else if matches!(detail, HitDetail::ContainerBody) {
                    // A press on a clickable container's own area; fires
                    // on both presses of a double click, like `WidgetBody`.
                    // The title-bar drag zone also moves/maximizes the window.
                    if *id == WidgetId::new(quadraui::backend::TITLE_BAR_DRAG_ZONE_ID) {
                        if double_click {
                            backend.toggle_window_maximize();
                        } else if button == MouseButton::Left {
                            backend.begin_window_drag();
                        }
                    }
                    event = UiEvent::ContainerClicked {
                        container: *id,
                        button,
                        double_click,
                    };
                    attach_hit = false;
                }
            }
        }

        let raw_input = matches!(
            event,
            UiEvent::MouseMoved { .. }
                | UiEvent::MouseDown { .. }
                | UiEvent::MouseUp { .. }
                | UiEvent::DoubleClick { .. }
                | UiEvent::Scroll { .. }
                | UiEvent::KeyPressed { .. }
                | UiEvent::CharTyped(_)
                | UiEvent::ClipboardPaste(_)
        );
        if !from_widget && !raw_input {
            self.follow_widget_event(&event);
        }
        let persisted_state = self.persist_widget_state(&event);

        let hit_detail = if attach_hit {
            hit.as_ref().map(|(_, detail)| detail)
        } else {
            None
        };
        let event_reaction = sink.dispatch(&event, hit_detail);
        let tooltip_reaction = if tooltip_dismissed {
            Reaction::Redraw
        } else {
            Reaction::Continue
        };
        tooltip_reaction
            .merge(scroll_into_view_reaction)
            .merge(hover_reaction)
            .merge(focus_reaction)
            .merge(widget_click_reaction)
            .merge(event_reaction)
            .merge(persisted_state)
            .merge(widget_key_reaction)
            .merge(files_dropped_reaction)
            .merge(gesture_reaction)
            .merge(popup_reaction)
            .merge(drag_started_reaction)
            .merge(drag_over_reaction)
            .merge(captured_release_reaction)
    }
}

/// Builds a [`MessageDialogOptions`] from a binding's own decoded
/// `title`/`body`/`buttons`/`severity` arguments, validating `buttons` the
/// way every binding's own `show_message_dialog`-style surface needs to:
/// non-empty (a dialog with no buttons can never be resolved by Enter or
/// Escape) and no button setting `tint` (accepted for shape compatibility
/// with the in-canvas `Dialog` primitive's own `buttons` field, but not yet
/// honored by [`MessageDialog`]). `spec`, unlike `tint`, carries
/// straight through to the built [`MessageDialogButton`] — honored by
/// [`MessageDialog`] on TUI, silently ignored by the native
/// GTK/macOS/Win32 alert facilities, the same fence
/// [`quadraui::ButtonSpec`]'s own doc draws elsewhere. `Err` carries the
/// message a binding's own "invalid input" error wraps.
pub fn message_dialog_options_from_buttons(
    title: String,
    body: String,
    buttons: Vec<quadraui::DialogButton>,
    severity: Option<quadraui::DialogSeverity>,
) -> Result<MessageDialogOptions, String> {
    if buttons.is_empty() {
        return Err(
            "buttons must not be empty — a dialog with no buttons can never be resolved by \
             Enter or Escape"
                .to_string(),
        );
    }
    if let Some(tinted) = buttons.iter().find(|b| b.tint.is_some()) {
        return Err(format!(
            "button {:?} sets tint, which this surface does not honor yet — omit tint or \
             leave it unset",
            tinted.id.as_str()
        ));
    }
    Ok(MessageDialogOptions {
        title,
        body,
        buttons: buttons
            .into_iter()
            .map(|b| MessageDialogButton {
                id: b.id,
                label: b.label,
                is_default: b.is_default,
                is_cancel: b.is_cancel,
                spec: b.spec,
            })
            .collect(),
        severity,
    })
}

// ─── Render context for script widgets ──────────────────────────
//
// `measure_text`/`line_height`/`char_width` reach the live `&dyn Backend`
// directly at whichever call site already holds one (a binding's own
// `RenderCtx` wrapper, constructed fresh each `AppLogic::render` call —
// see `quadraui-py`'s/`quadraui-node`'s own type of that name). The two
// functions below are the shared half every binding's "theme/style token
// by name" accessor delegates to instead of hand-rolling its own
// field-by-field match over `Theme`'s/`Style`'s dozens of fields: both
// types already derive `Serialize`, so a generic `serde_json::to_value`
// lookup is exhaustive by construction — a future field on either becomes
// queryable here for free, with no match arm to add or keep in sync.

/// Looks up colour role `name` on `theme` — one of its own field names
/// (`"background"`, `"accent_fg"`, `"selected_bg"`, …) — returning its
/// `{"r":.., "g":.., "b":.., "a":..}` JSON shape, or `None` if `name` isn't
/// a field [`quadraui::Theme`] declares.
pub fn theme_token(theme: &quadraui::Theme, name: &str) -> Option<serde_json::Value> {
    let value = serde_json::to_value(theme).ok()?;
    value.as_object()?.get(name).cloned()
}

/// Looks up geometry token `name` on `style` — one of its own field names
/// (`"focus_ring_width"`, `"padding"`, `"corner_radius"`, …) — returning
/// its plain JSON number (or boolean, for a non-numeric future token), or
/// `None` if `name` isn't a field [`quadraui::Style`] declares.
pub fn style_token(style: &quadraui::Style, name: &str) -> Option<serde_json::Value> {
    let value = serde_json::to_value(style).ok()?;
    value.as_object()?.get(name).cloned()
}

#[cfg(feature = "tui")]
#[cfg(test)]
mod tests {
    // Tests exercise the deprecated row-family `Backend::draw_*`/`*_layout`
    // methods directly, alongside their `DrawsPrimitives::draw_primitive`
    // replacements — this deprecation targets callers, not
    // this file's own coverage of the methods it deprecates.
    #![allow(deprecated)]
    use std::cell::RefCell;
    use std::collections::HashMap;

    use std::rc::Rc;

    use quadraui::primitive::DynWidget;
    use quadraui::tui::testing::TuiDriver;
    use quadraui::{
        AppLogic, Backend, Button, Cell, CellGrid, CellGridEvent, DataTable, Key, Modifiers,
        MouseButton, NamedKey, Point, Reaction, Rect, ScrollAxis, ScrollDelta, Split, StyledSpan,
        StyledText, TabBar, TabBarEvent, TextDisplay, TextDisplayLine, TextInput, ToolbarEvent,
        UiEvent, WidgetId,
    };

    use super::{
        style_token, theme_token, tooltip_anchor_margin, viewport_rect, EventSink,
        FilesDroppedTargetWireEvent, InteractionEngine,
    };
    use crate::drag::find_split_tree_layout;
    use crate::drag::DragGestureWireEvent;
    use crate::hit::{HitDetail, PaintedHit};
    use crate::host::{
        render_overlays, resolve_layout_node, resolve_layout_tabs_active, resolve_split_ratio,
    };
    use crate::layout::{
        LayoutContainer, LayoutLeaf, LayoutNode, LayoutScroll, LayoutSplit, LayoutSplitTree,
        LayoutTabEntry, LayoutTabs, LeafDescriptor,
    };
    use crate::render::{draw_bands, paint_layout};
    use quadraui::Spacing;

    /// Records every event [`InteractionEngine::handle`] dispatches, in
    /// order, so a test can assert on the orchestration's decisions (e.g.
    /// click-to-focus sending a `FocusChanged` ahead of the click itself)
    /// without any host-language callback in scope.
    #[derive(Default)]
    struct RecordingSink {
        dispatched: Vec<(UiEvent, Option<HitDetail>)>,
        /// Every [`EventSink::dispatch_drag_gesture`] call, in order —
        /// mirrors [`Self::dispatched`] for an `EventSink` method whose
        /// payload isn't a [`UiEvent`].
        drag_gesture_dispatched: Vec<DragGestureWireEvent>,
        /// Every [`EventSink::dispatch_files_dropped_target`] call, in
        /// order — mirrors [`Self::dispatched`] for an `EventSink` method
        /// whose payload isn't a [`UiEvent`].
        files_dropped_target_dispatched: Vec<FilesDroppedTargetWireEvent>,
        /// Every [`EventSink::drag_out_paths`] call's `(source, indices)`,
        /// in order.
        drag_out_requests: Vec<(WidgetId, Vec<usize>)>,
        /// What [`EventSink::drag_out_paths`] answers — empty (no
        /// drag-out) unless a test sets it.
        drag_out_answer: Vec<std::path::PathBuf>,
    }

    impl EventSink for RecordingSink {
        fn dispatch(&mut self, event: &UiEvent, hit_detail: Option<&HitDetail>) -> Reaction {
            self.dispatched.push((event.clone(), hit_detail.cloned()));
            Reaction::Continue
        }

        fn dispatch_drag_gesture(&mut self, event: DragGestureWireEvent) -> Reaction {
            self.drag_gesture_dispatched.push(event);
            Reaction::Continue
        }

        fn dispatch_files_dropped_target(
            &mut self,
            event: FilesDroppedTargetWireEvent,
        ) -> Reaction {
            self.files_dropped_target_dispatched.push(event);
            Reaction::Continue
        }

        fn drag_out_paths(
            &mut self,
            source: WidgetId,
            indices: &[usize],
        ) -> Vec<std::path::PathBuf> {
            self.drag_out_requests.push((source, indices.to_vec()));
            self.drag_out_answer.clone()
        }
    }

    /// A minimal [`AppLogic`] whose `render`/`handle` go through
    /// [`InteractionEngine`] exactly the way a real binding's own thin
    /// `AppLogic` leaf would, with no host-language FFI type anywhere in
    /// this file.
    struct MinimalLogic {
        button: Button,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for MinimalLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert("button".to_string(), Rc::new(self.button.clone()));
            draw_bands(backend, &widgets, &mut hits);
            self.engine.render_overlays(backend);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Mirrors [`MinimalLogic`], but paints one `"form"` generic leaf
    /// instead of a plain `Button`, so a test can drive form routing
    /// (scroll, drag, click) without any host-language FFI type in scope.
    struct FormLogic {
        form: quadraui::Form,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for FormLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert("form".to_string(), Rc::new(self.form.clone()));
            draw_bands(backend, &widgets, &mut hits);
            crate::host::render_overlays(&self.engine, backend, hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Mirrors [`FormLogic`], but also paints a sibling `Button` in the
    /// same main tree — needed for the "Tab leaves the form once a cycle
    /// at either end has nowhere left to go inside it" tests, which have
    /// to observe engine focus landing on something *other than* the
    /// form once Tab/Shift-Tab runs out of fields to move between.
    struct FormAndButtonLogic {
        form: quadraui::Form,
        button: Button,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for FormAndButtonLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert("form".to_string(), Rc::new(self.form.clone()));
            widgets.insert("button".to_string(), Rc::new(self.button.clone()));
            draw_bands(backend, &widgets, &mut hits);
            crate::host::render_overlays(&self.engine, backend, hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A main-tree `"form"` extra sandwiched between two sibling `Button`
    /// stops — `before` and `after` — rather than `FormAndButtonLogic`'s
    /// single sibling. With only one sibling, "the generic app-level Tab
    /// cycle lands focus on `stops[0]`" and "Tab past the form's last
    /// field moved focus to the next stop after the form" are
    /// indistinguishable from the outside, since both land on the same
    /// single button. Two distinct siblings tell them apart: the generic
    /// cycle run after an incorrect `sync_tab_order` always lands on
    /// `before` (`stops[0]`) regardless of which direction Tab came from,
    /// while the correct hand-off past the form's last field leaves for
    /// whichever sibling actually sits next to the form in paint order.
    struct FormBetweenTwoButtonsLogic {
        form: quadraui::Form,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for FormBetweenTwoButtonsLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let content = LayoutNode::Column(LayoutContainer::new(
                vec![
                    LayoutNode::Leaf(LayoutLeaf {
                        id: "before".to_string(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(WidgetId::new("before"), "Before")),
                        },
                    }),
                    LayoutNode::Leaf(LayoutLeaf {
                        id: "settings".to_string(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "form",
                            widget: Rc::new(self.form.clone()),
                        },
                    }),
                    LayoutNode::Leaf(LayoutLeaf {
                        id: "after".to_string(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(WidgetId::new("after"), "After")),
                        },
                    }),
                ],
                Spacing::default(),
            ));
            let mut hits = Vec::new();
            paint_layout(backend, area, &content, &mut hits);
            crate::host::render_overlays(&self.engine, backend, hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A single `"tree_table_controller"` leaf filling the whole viewport,
    /// decoded through the generic widget leaf. The host keeps the node
    /// tree as content and answers `ChildrenRequested` by putting the
    /// children into it, the way a binding's app does.
    struct TreeTableModelLogic {
        model: RefCell<quadraui::TreeTableModel>,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl TreeTableModelLogic {
        fn new() -> Self {
            Self::with_model(serde_json::json!({
                "id": "tt",
                "columns": [{"title": "Name", "width": {"Flex": 1.0}}],
                "nodes": [{"id": "dir", "cells": [{"spans": [{"text": "dir"}]}],
                           "has_children": true}],
                "selected_id": "dir",
            }))
        }

        fn with_model(value: serde_json::Value) -> Self {
            let model = serde_json::from_value(value).expect("the model decodes");
            Self {
                model: RefCell::new(model),
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            }
        }

        fn model_events(&self) -> Vec<quadraui::TreeTableModelEvent> {
            self.sink
                .borrow()
                .dispatched
                .iter()
                .filter_map(|(ev, _)| match ev {
                    UiEvent::TreeTableModel(id, ev) if *id == WidgetId::new("tt") => {
                        Some(ev.clone())
                    }
                    _ => None,
                })
                .collect()
        }
    }

    impl AppLogic for TreeTableModelLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let area = viewport_rect(backend);
            let content = LayoutNode::Leaf(LayoutLeaf {
                id: "tt".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "tree_table_controller",
                    widget: Rc::new(self.model.borrow().clone()),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &content, &mut hits);
            render_overlays(&self.engine, backend, hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Expand a lazy branch → exactly one `ChildrenRequested` → the host
    /// sends the children as content → a header click sorts them under
    /// their parent → the selection survives the sort by node id.
    #[test]
    fn tree_table_model_expand_fetch_sort_and_selection_round_trip() {
        let mut driver = TuiDriver::new(TreeTableModelLogic::new(), 20, 10);
        // The row click and the later header click land close enough in
        // time and position that double-click folding would merge them.
        driver.set_double_click_folding(false);
        driver.render();

        driver.click(10.0, 1.5);
        driver.render();
        assert_eq!(
            driver.backend().focus_tree().focused_id(),
            Some(&WidgetId::new("tt")),
            "clicking the row click-focuses the tree table"
        );

        driver.type_char(' ');
        driver.render();
        let requests = driver
            .app()
            .model_events()
            .into_iter()
            .filter(|ev| {
                matches!(ev, quadraui::TreeTableModelEvent::ChildrenRequested { id } if id == "dir")
            })
            .count();
        assert_eq!(requests, 1, "{:?}", driver.app().model_events());
        assert!(driver.screen_contains("…"), "{}", driver.screen());

        // The host answers with the children, deliberately unsorted.
        driver.app().model.borrow_mut().nodes = serde_json::from_value(serde_json::json!([
            {"id": "dir", "cells": [{"spans": [{"text": "dir"}]}], "has_children": true,
             "children": [
                {"id": "zebra", "cells": [{"spans": [{"text": "zebra"}]}]},
                {"id": "apple", "cells": [{"spans": [{"text": "apple"}]}]},
             ]},
        ]))
        .expect("nodes decode");
        driver.render();
        assert!(driver.screen_contains("zebra"), "{}", driver.screen());

        driver.press_named(NamedKey::Down);
        driver.render();
        assert!(
            driver.app().model_events().iter().any(|ev| matches!(
                ev,
                quadraui::TreeTableModelEvent::RowSelected { id } if id == "zebra"
            )),
            "{:?}",
            driver.app().model_events()
        );

        driver.click(10.0, 0.5);
        driver.render();
        assert!(
            driver
                .app()
                .model_events()
                .contains(&quadraui::TreeTableModelEvent::SortChanged {
                    col: 0,
                    ascending: true
                }),
            "{:?}",
            driver.app().model_events()
        );
        let row = |label: &str| driver.find(label).map(|(_, y)| y);
        assert!(
            row("dir") < row("apple") && row("apple") < row("zebra"),
            "{}",
            driver.screen()
        );

        driver.app().sink.borrow_mut().dispatched.clear();
        driver.press_named(NamedKey::Enter);
        driver.render();
        assert_eq!(
            driver.app().model_events(),
            vec![quadraui::TreeTableModelEvent::RowActivated {
                id: "zebra".to_string()
            }],
            "the selection survives the sort by node id"
        );
    }

    /// Two engines on one thread keep their widget states apart: a second
    /// app painting a widget under the same id starts it from its default
    /// state, and the first app's state is back when it next routes an
    /// event.
    #[test]
    fn engines_on_one_thread_keep_their_widget_states_apart() {
        let mut first = TuiDriver::new(TreeTableModelLogic::new(), 20, 10);
        first.render();
        first.click(10.0, 1.5);
        first.type_char(' ');
        first.render();
        assert!(first.screen_contains("…"), "{}", first.screen());

        let mut second = TuiDriver::new(TreeTableModelLogic::new(), 20, 10);
        second.render();
        assert!(!second.screen_contains("…"), "{}", second.screen());
        second.click(10.0, 1.5);
        second.type_char(' ');
        assert!(
            second.app().model_events().contains(
                &quadraui::TreeTableModelEvent::ChildrenRequested {
                    id: "dir".to_string()
                }
            ),
            "the second app's branch was collapsed and never asked about: {:?}",
            second.app().model_events()
        );
        drop(second);

        first.app().sink.borrow_mut().dispatched.clear();
        first.press_named(NamedKey::Left);
        assert_eq!(
            first.app().model_events(),
            vec![quadraui::TreeTableModelEvent::ToggleExpand {
                id: "dir".to_string(),
                expand: false
            }],
            "the first app's branch is still expanded"
        );
    }

    /// A file-manager-shaped `tree_table_controller` -- three columns
    /// whose proportions are exactly what a too-generous divider grab
    /// zone would eat into (the kind every `quadraui.app.TreeTable()`
    /// node decodes into, not `TreeTable` itself). Clicking the first,
    /// centre and last painted cell of every header label must all name
    /// that label's own column, never the divider before it or the
    /// column before that.
    #[test]
    fn multi_column_header_click_resolves_to_its_own_column() {
        let mut driver = TuiDriver::new(
            TreeTableModelLogic::with_model(serde_json::json!({
                "id": "tt",
                "columns": [
                    {"title": "Name", "width": {"Flex": 1.0}},
                    {"title": "Size", "width": {"Flex": 1.0}},
                    {"title": "Modified", "width": {"Flex": 1.0}}
                ],
                "nodes": [
                    {"id": "a", "cells": [
                        {"spans": [{"text": "file.txt"}]},
                        {"spans": [{"text": "12K"}]},
                        {"spans": [{"text": "2024-01-01"}]}
                    ]}
                ],
                "bordered": true
            })),
            37,
            10,
        );
        driver.render();

        for (col, title) in [(0, "Name"), (1, "Size"), (2, "Modified")] {
            let (x, y) = driver.find(title).unwrap_or_else(|| {
                panic!(
                    "{title} should be painted in the header\n{}",
                    driver.screen()
                )
            });
            let len = title.chars().count() as f32;
            for cell in [0.0, (len / 2.0).floor(), len - 1.0] {
                driver.app().sink.borrow_mut().dispatched.clear();
                driver.click(x + cell, y);
                driver.render();
                let sorted_col = driver
                    .app()
                    .model_events()
                    .into_iter()
                    .find_map(|ev| match ev {
                        quadraui::TreeTableModelEvent::SortChanged { col, .. } => Some(col),
                        _ => None,
                    });
                assert_eq!(
                    sorted_col,
                    Some(col),
                    "clicking {title}'s cell at x={} (offset {cell} into its label) \
                     should sort column {col}\n{}",
                    x + cell,
                    driver.screen()
                );
            }
        }
    }

    /// A letter key is the app's shortcut while the tree table has focus:
    /// the widget claims only its navigation keys.
    #[test]
    fn tree_table_model_leaves_letter_keys_to_the_app() {
        let mut driver = TuiDriver::new(TreeTableModelLogic::new(), 20, 10);
        driver.render();
        driver.click(10.0, 1.5);
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.type_char('d');
        driver.render();
        let sink = driver.app().sink.borrow();
        assert!(
            sink.dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::KeyPressed {
                    key: Key::Char('d'),
                    ..
                }
            )),
            "{:?}",
            sink.dispatched
        );
        assert!(driver.app().model_events().is_empty());
    }

    /// A folded `UiEvent::DoubleClick` on a row reaches the widget the way
    /// a plain press does, focusing it and activating the row.
    #[test]
    fn tree_table_model_double_click_activates_row() {
        let mut driver = TuiDriver::new(TreeTableModelLogic::new(), 20, 10);
        driver.render();

        driver.double_click(10.0, 1.5);
        driver.render();

        assert_eq!(
            driver.backend().focus_tree().focused_id(),
            Some(&WidgetId::new("tt"))
        );
        assert!(
            driver.app().model_events().iter().any(|ev| matches!(
                ev,
                quadraui::TreeTableModelEvent::RowActivated { id } if id == "dir"
            )),
            "{:?}",
            driver.app().model_events()
        );
    }

    /// Ctrl-clicking two rows of a [`quadraui::SelectionMode::Multi`]
    /// `"tree_table_controller"` builds a multi-selection in its own
    /// [`quadraui::TreeTableModelState`] (wrapping a
    /// [`quadraui::TreeTableController`]); pressing (plain, no Ctrl) one
    /// of those already-selected rows to arm a drag reports the WHOLE
    /// selection as `DragStarted`'s `indices`, not just the pressed row —
    /// the `"tree_table_controller"` counterpart of
    /// `drag_started_on_a_row_already_in_a_multi_selection_carries_the_whole_selection`
    /// below, exercising [`crate::drag::drag_source_indices`]'s
    /// [`quadraui::TreeTableModelState`] branch.
    #[test]
    fn drag_started_on_a_tree_table_row_already_in_a_multi_selection_carries_the_whole_selection() {
        use crate::wire::DragRole;

        let mut driver = TuiDriver::new(
            TreeTableModelLogic::with_model(serde_json::json!({
                "id": "tt",
                "columns": [{"title": "Name", "width": {"Flex": 1.0}}],
                "nodes": [
                    {"id": "a", "cells": [{"spans": [{"text": "a"}]}]},
                    {"id": "b", "cells": [{"spans": [{"text": "b"}]}]},
                    {"id": "c", "cells": [{"spans": [{"text": "c"}]}]},
                    {"id": "d", "cells": [{"spans": [{"text": "d"}]}]},
                ],
                "selection_mode": "Multi",
            })),
            20,
            10,
        );
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("tt"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        )]));

        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let (xb, yb) = driver.find("b").expect("row b is painted");
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(xb, yb),
            modifiers: ctrl,
        });
        driver.mouse_up(xb, yb);
        let (xd, yd) = driver.find("d").expect("row d is painted");
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(xd, yd),
            modifiers: ctrl,
        });
        driver.mouse_up(xd, yd);

        // Rows b and d are now both selected (a Ctrl-click toggles
        // membership rather than replacing it) -- clear any `DragStarted`
        // the two presses above already recorded before the press this
        // test actually asserts on.
        driver
            .app()
            .sink
            .borrow_mut()
            .drag_gesture_dispatched
            .clear();

        driver.mouse_down(xb, yb);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert_eq!(
            dispatched.first(),
            Some(&DragGestureWireEvent::DragStarted {
                id: WidgetId::new("tt"),
                indices: vec![1, 3],
            }),
            "expected the whole multi-selection, not just the pressed row: {dispatched:?}"
        );
    }

    /// Mirrors [`TreeTableModelLogic`], for the generic
    /// [`crate::widget_kinds::WIDGET_KINDS`] seam's `"cell_grid"` member
    /// instead: `self.grid` is the single
    /// source of truth a real host would keep, and [`Self::apply`]
    /// round-trips every dispatched [`CellGridEvent`] back onto it after
    /// each `handle` call, the same "host owns the state, the widget only
    /// ever reports what changed" contract [`CellGridEvent::Navigated`]'s
    /// own doc describes.
    struct CellGridLogic {
        grid: RefCell<CellGrid>,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl CellGridLogic {
        /// Applies one dispatched [`CellGridEvent`] onto [`Self::grid`] —
        /// idempotent and order-preserving, so replaying the same event
        /// twice (or the whole history every `handle` call, rather than
        /// only the newest slice) converges to the same state either way.
        fn apply(&self, event: &CellGridEvent) {
            let mut grid = self.grid.borrow_mut();
            match event {
                CellGridEvent::Navigated {
                    cursor,
                    selection_anchor,
                    row_scroll,
                    col_scroll,
                } => {
                    grid.cursor = *cursor;
                    grid.selection_anchor = *selection_anchor;
                    grid.row_scroll = *row_scroll;
                    grid.col_scroll = *col_scroll;
                }
                CellGridEvent::CellEditStarted { edit, .. }
                | CellGridEvent::CellEditChanged { edit, .. } => {
                    grid.editing = Some(edit.clone());
                }
                CellGridEvent::CellEditCommitted { .. }
                | CellGridEvent::CellEditCancelled { .. } => {
                    grid.editing = None;
                }
                // `CellEditRequested` names no new state of its own to
                // apply (a host picks its own seed text for the editor,
                // the module doc's "no cell content to seed itself with"
                // gap), and `CellsRequested` is answered by swapping in a
                // new `cells`/`loaded_row_start`/`loaded_col_start`
                // block, which a test applies directly rather than
                // through this generic round-trip.
                _ => {}
            }
        }
    }

    impl AppLogic for CellGridLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let area = viewport_rect(backend);
            let grid = self.grid.borrow().clone();
            let id = grid.id.as_str().to_string();
            let content = LayoutNode::Leaf(LayoutLeaf {
                id,
                descriptor: LeafDescriptor::Widget {
                    kind: "cell_grid",
                    widget: Rc::new(grid),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &content, &mut hits);
            render_overlays(&self.engine, backend, hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            let reaction = self
                .engine
                .handle(event, backend, &mut *self.sink.borrow_mut());
            let id = self.grid.borrow().id;
            let events: Vec<CellGridEvent> = self
                .sink
                .borrow()
                .dispatched
                .iter()
                .filter_map(|(ev, _)| match ev {
                    UiEvent::CellGrid(ev_id, cg_ev) if *ev_id == id => Some(cg_ev.clone()),
                    _ => None,
                })
                .collect();
            for ev in &events {
                self.apply(ev);
            }
            reaction
        }
    }

    /// A 20x5 sheet with only 2 loaded rows — deliberately fewer than a
    /// 10-cell-tall viewport needs, so the very first routed event
    /// exercises the engine's generic `DynWidget::data_requested` call without
    /// any scroll having happened yet. `cells[r][c]` is `"r{r}c{c}"`, a
    /// value every test can assert against unambiguously by position.
    fn small_window_cell_grid() -> CellGrid {
        let cells = (0..2)
            .map(|r| (0..5).map(|c| Cell::plain(format!("r{r}c{c}"))).collect())
            .collect();
        let mut grid = CellGrid::new(WidgetId::new("cg"));
        grid.row_count = 20;
        grid.col_count = 5;
        grid.default_col_width = 8.0;
        grid.cells = cells;
        grid.has_focus = true;
        grid
    }

    /// A click inside the `"cell_grid"` leaf both click-focuses it (so the
    /// next keystroke reaches it) and reports a `Navigated` event through
    /// the generic [`EventSink::dispatch`] — the same "claim -> focus ->
    /// dispatch" shape [`tree_table_model_double_click_activates_row`]
    /// exercises.
    #[test]
    fn cell_grid_click_moves_cursor_and_focuses() {
        let logic = CellGridLogic {
            grid: RefCell::new(small_window_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();

        // Row headers + col headers each take one leading row/column at
        // `default_row_height`/`default_col_width` scale -- (1, 1) in
        // cell units lands inside the body's first data cell, (0, 0).
        driver.click(9.0, 1.5);
        driver.render();

        assert_eq!(
            driver.backend().focus_tree().focused_id(),
            Some(&WidgetId::new("cg")),
            "clicking a cell should click-focus the cell_grid leaf"
        );
        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(
                    id,
                    CellGridEvent::Navigated {
                        cursor: (0, 0),
                        ..
                    }
                ) if *id == WidgetId::new("cg")
            )),
            "clicking the first body cell should move the cursor to (0, 0): {:?}",
            dispatched
        );
    }

    /// A left-button drag across more than one cell reports a `Navigated`
    /// event with the extended selection anchor — the generic captured-
    /// drag routing ([`InteractionEngine::dispatch_dyn_widget_captured_move`])
    /// routes through the full [`InteractionEngine::dyn_widget_dispatch`]
    /// rather than a bare `Consumed` check specifically so this reaches
    /// `sink` (see that method's own doc).
    #[test]
    fn cell_grid_drag_extends_selection() {
        let logic = CellGridLogic {
            grid: RefCell::new(small_window_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();

        driver.drag(9.0, 1.5, 17.0, 2.5);
        driver.render();

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(
                    id,
                    CellGridEvent::Navigated {
                        cursor: (1, 1),
                        selection_anchor: Some((0, 0)),
                        ..
                    }
                ) if *id == WidgetId::new("cg")
            )),
            "dragging from (0, 0) to (1, 1) should report that selection: {:?}",
            dispatched
        );
    }

    /// A plain Tab on a focused `cell_grid` moves the cursor to the next
    /// cell instead of cycling keyboard focus off the grid — regression
    /// coverage for the engine's `extra_tab_stops` (`Self::tab_stops`)
    /// excluding a focused [`quadraui::CellGrid`] the same way it already
    /// excludes a focused leaf with open per-child focus stops, so
    /// `quadraui::runtime::preprocess_event`'s Tab/Shift+Tab cycling step
    /// never claims the key before `Self::handle`'s own
    /// `dispatch_dyn_widget_key` routes it to the grid. Driven through
    /// [`TuiDriver::press_named`] (not `self.engine.handle` directly) so
    /// this exercises the exact pipeline a real running app's keystroke
    /// takes, `preprocess_event` included.
    #[test]
    fn cell_grid_tab_moves_cursor_instead_of_cycling_focus() {
        let logic = CellGridLogic {
            grid: RefCell::new(small_window_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();

        driver.click(9.0, 1.5);
        driver.render();
        assert_eq!(
            driver.backend().focus_tree().focused_id(),
            Some(&WidgetId::new("cg")),
            "the click should have focused the cell_grid leaf"
        );
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.press_named(NamedKey::Tab);
        driver.render();

        assert_eq!(
            driver.backend().focus_tree().focused_id(),
            Some(&WidgetId::new("cg")),
            "Tab on a focused cell_grid must not cycle focus off it"
        );
        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(
                    id,
                    CellGridEvent::Navigated {
                        cursor: (0, 1),
                        ..
                    }
                ) if *id == WidgetId::new("cg")
            )),
            "Tab should reach the grid's own handle and move the cursor to (0, 1): {:?}",
            dispatched
        );
        assert!(
            !dispatched
                .iter()
                .any(|(ev, _)| matches!(ev, UiEvent::FocusChanged(_))),
            "Tab must not be claimed by the generic focus-cycling step: {:?}",
            dispatched
        );
    }

    /// The loaded `cells` window (2 rows) doesn't cover what a 10-cell-tall
    /// viewport needs — the engine's generic `DynWidget::data_requested` call
    /// catches this on the very first routed event, with no scroll
    /// required to trigger it.
    #[test]
    fn cell_grid_requests_cells_when_window_too_small() {
        let logic = CellGridLogic {
            grid: RefCell::new(small_window_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();

        driver.click(9.0, 1.5);
        driver.render();

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(
                    id,
                    CellGridEvent::CellsRequested {
                        row_start: 0,
                        col_start: 0,
                        ..
                    }
                ) if *id == WidgetId::new("cg")
            )),
            "a 2-row loaded window under a taller viewport should request more rows: {:?}",
            dispatched
        );
    }

    /// Mirrors [`small_window_cell_grid`] but with `frozen_rows: 1` and
    /// `cells`/`loaded_row_start` already covering the entire sheet —
    /// regression coverage for [`quadraui::CellGrid::cells_requested`]
    /// needing its own `row_count`/`col_count` set: with those left at
    /// `0`, [`CellGrid::cells_window`]'s `frozen_rows =
    /// self.frozen_rows.min(self.row_count)` collapsed to `0` and
    /// `row_start = self.loaded_row_start.clamp(frozen_rows, self.row_count)`
    /// collapsed to always-`0`, so a grid with any frozen rows reported
    /// `CellsRequested` forever even when fully loaded.
    fn frozen_rows_cell_grid() -> CellGrid {
        let cells = (0..20)
            .map(|r| (0..5).map(|c| Cell::plain(format!("r{r}c{c}"))).collect())
            .collect();
        let mut grid = CellGrid::new(WidgetId::new("cg"));
        grid.row_count = 20;
        grid.col_count = 5;
        grid.frozen_rows = 1;
        grid.default_col_width = 8.0;
        grid.cells = cells;
        grid.loaded_row_start = 1;
        grid.has_focus = true;
        grid
    }

    #[test]
    fn cell_grid_frozen_rows_fully_loaded_does_not_request_cells() {
        let logic = CellGridLogic {
            grid: RefCell::new(frozen_rows_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();

        driver.click(9.0, 1.5);
        driver.render();

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            !dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(id, CellGridEvent::CellsRequested { .. })
                    if *id == WidgetId::new("cg")
            )),
            "a `frozen_rows > 0` grid whose `cells`/`loaded_row_start` already cover the \
             whole sheet must not request more cells: {:?}",
            dispatched
        );
    }

    /// After a host answers an initial `CellsRequested` by loading exactly
    /// the named block, a later event that moves the cursor back onto the
    /// already-loaded window (same screen position, now mapped to the
    /// scrolled block) must not see the request repeat — the regression
    /// this covers is [`CellGrid::cells_window`]'s `row_start`/`col_start`
    /// landing on `0` regardless of the `loaded_row_start`/`loaded_col_start`
    /// the host just answered with, which kept re-requesting the same
    /// block forever.
    #[test]
    fn cell_grid_cells_requested_does_not_repeat_after_host_loads_window() {
        let logic = CellGridLogic {
            grid: RefCell::new(small_window_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        // This test clicks the same screen position twice, with no real
        // wall-clock delay between them — without this, `TuiBackend`'s
        // own `DoubleClickDetector` would fold the second click into a
        // `DoubleClick` instead of delivering the plain `MouseDown` this
        // test means to send.
        driver.set_double_click_folding(false);
        driver.render();
        driver.click(9.0, 1.5);
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        // Scroll past the 2 loaded rows so the visible window's absolute
        // start moves away from 0.
        driver.press_named(NamedKey::PageDown);
        driver.render();

        let (row_start, col_start, rows, cols) = {
            let dispatched = driver.app().sink.borrow().dispatched.clone();
            dispatched
                .iter()
                .find_map(|(ev, _)| match ev {
                    UiEvent::CellGrid(
                        id,
                        CellGridEvent::CellsRequested {
                            row_start,
                            col_start,
                            rows,
                            cols,
                        },
                    ) if *id == WidgetId::new("cg") => Some((*row_start, *col_start, *rows, *cols)),
                    _ => None,
                })
                .expect("paging down past the 2-row loaded window should request a new block")
        };
        assert!(
            row_start > 0,
            "paging down past a 2-row loaded window should request a block starting \
             after row 0, got row_start={row_start}"
        );

        // The host answers with exactly the named block.
        let cells = (0..rows)
            .map(|r| {
                (0..cols)
                    .map(|c| Cell::plain(format!("r{}c{}", row_start + r, col_start + c)))
                    .collect()
            })
            .collect();
        {
            let mut grid = driver.app().grid.borrow_mut();
            grid.cells = cells;
            grid.loaded_row_start = row_start;
            grid.loaded_col_start = col_start;
        }
        driver.app().sink.borrow_mut().dispatched.clear();
        driver.render();

        // Clicking the same screen position again lands on the (now
        // scrolled) already-loaded cell -- a cursor move with no further
        // scroll change.
        driver.click(9.0, 1.5);
        driver.render();

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            !dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(id, CellGridEvent::CellsRequested { .. })
                    if *id == WidgetId::new("cg")
            )),
            "once the host has loaded exactly the requested block, a follow-up event \
             should not repeat the request: {:?}",
            dispatched
        );
    }

    /// A terminal bracketed paste with no active edit routes through
    /// [`RoutedEvent::Text`], the same shape committed IME text arrives
    /// as — [`CellGrid::handle`][quadraui::interactive::Interactive::handle]
    /// treats it as the start of a fresh edit seeded with the whole
    /// pasted string, same as typing a bare character with no active
    /// edit does. Unlike the deleted [`CellGridController`]-based
    /// `PasteRequested` wire event, this never spreads a multi-line/TSV
    /// paste across more than the cursor cell — see
    /// [`InteractionEngine::dispatch_dyn_widget_key`]'s own doc.
    #[test]
    fn cell_grid_paste_with_no_active_edit_starts_a_single_cell_edit() {
        let logic = CellGridLogic {
            grid: RefCell::new(small_window_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();
        driver.click(9.0, 1.5);
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.dispatch(UiEvent::ClipboardPaste("pasted\ttext".to_string()));
        driver.render();

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(
                    id,
                    CellGridEvent::CellEditStarted {
                        row: 0,
                        col: 0,
                        edit,
                    }
                ) if *id == WidgetId::new("cg") && edit.text == "pasted\ttext"
            )),
            "a bracketed paste with no active edit should start a single-cell edit \
             seeded with the whole pasted text: {:?}",
            dispatched
        );
    }

    /// Typing a character with no active edit starts one; Enter commits
    /// it and reports `CellEditCommitted` with the typed text — `CharTyped`
    /// reaches the focused-key block for exactly this reason (see that
    /// block's own doc).
    #[test]
    fn cell_grid_typed_edit_commits_on_enter() {
        let logic = CellGridLogic {
            grid: RefCell::new(small_window_cell_grid()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();
        driver.click(9.0, 1.5);
        driver.render();

        driver.type_char('x');
        driver.render();
        driver.press_named(NamedKey::Enter);
        driver.render();

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::CellGrid(
                    id,
                    CellGridEvent::CellEditCommitted {
                        row: 0,
                        col: 0,
                        text,
                    }
                ) if *id == WidgetId::new("cg") && text == "x"
            )),
            "typing \"x\" then Enter should commit a CellEditCommitted with that text: {:?}",
            dispatched
        );
    }

    fn text_input_field(id: &str) -> quadraui::FormField {
        quadraui::FormField {
            id: WidgetId::new(id),
            label: quadraui::StyledText::plain(id),
            kind: quadraui::FieldKind::TextInput {
                value: String::new(),
                placeholder: String::new(),
                cursor: Some(0),
                selection_anchor: None,
            },
            hint: quadraui::StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        }
    }

    fn toggle_field(id: &str) -> quadraui::FormField {
        quadraui::FormField {
            id: WidgetId::new(id),
            label: quadraui::StyledText::plain(id),
            kind: quadraui::FieldKind::Toggle { value: false },
            hint: quadraui::StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        }
    }

    fn uncontrolled_text_form(id: &str, field_ids: &[&str]) -> quadraui::Form {
        quadraui::Form {
            id: WidgetId::new(id),
            fields: field_ids.iter().map(|f| text_input_field(f)).collect(),
            focused_field: None,
            scroll_offset: 0,
            has_focus: false,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        }
    }

    /// A form's `Slider` field answers the arrow keys while focused: Right
    /// steps it up by `step` and reports the new value.
    #[test]
    fn a_focused_form_slider_steps_on_an_arrow_key() {
        let mut slider = toggle_field("volume");
        slider.kind = quadraui::FieldKind::Slider {
            value: 5.0,
            min: 0.0,
            max: 10.0,
            step: 1.0,
        };
        let mut form = uncontrolled_text_form("settings", &[]);
        form.fields.push(slider);
        form.focused_field = Some(WidgetId::new("volume"));
        let logic = FormLogic {
            form,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Right),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let app = driver.app();
        assert!(
            app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, quadraui::FormEvent::SliderChanged { id, value })
                    if *id == WidgetId::new("volume") && *value == 6.0
            )),
            "Right on the focused slider should step it to 6: {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// Acceptance coverage for the "engine-owned by default" contract: an
    /// app that never sets `focused_field` at all (always `None`) still
    /// gets Tab-driven field focus, and typing afterward lands on the
    /// right field — the headless-driver counterpart of
    /// `quadraui-py`/`quadraui-node`'s own acceptance tests.
    #[test]
    fn uncontrolled_main_tree_form_tab_enters_the_first_field_and_typing_works() {
        use quadraui::FormEvent;

        let logic = FormLogic {
            form: uncontrolled_text_form("settings", &["a", "b", "c"]),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();

        // First Tab: nothing is focused yet anywhere, so the generic
        // app-level cycle (the form is its only stop) lands engine focus
        // on the form as a whole.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        driver.render();

        // Second Tab: `Self::tab_stops` now excludes the form (it holds
        // engine focus), so this one reaches the form itself instead of
        // the generic cycle -- moving onto the first field.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("a")
                )),
                "the second Tab should focus field \"a\": {:?}",
                dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();
        driver.render();

        // Typing now lands on "a" even though the app never echoed
        // `focused_field` back at all -- `None` is no longer a dead form.
        driver.dispatch(UiEvent::CharTyped('x'));
        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::TextInputChanged { id, value })
                    if *id == WidgetId::new("a") && value == "x"
            )),
            "typing after Tab should land in field \"a\": {:?}",
            dispatched
        );
    }

    /// Tab/Shift-Tab moves between fields, then leaves the form once a
    /// cycle at either end has nowhere left to go inside it -- the last
    /// field's own next Tab must move engine focus onto the sibling
    /// button, not wrap back to the first field.
    #[test]
    fn tab_at_the_last_field_leaves_the_main_tree_form_for_the_next_app_level_stop() {
        let logic = FormAndButtonLogic {
            form: uncontrolled_text_form("settings", &["a", "b"]),
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();

        // Two Tabs walk into the last field, "b"; the third leaves.
        for _ in 0..3 {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            driver.render();
        }

        let (backend, app) = driver.parts_mut();
        assert_eq!(
            backend.focus_tree().focused_id().copied(),
            Some(WidgetId::new("go")),
            "Tab at the last field must leave the form for the next app-level stop"
        );
        assert!(
            app.sink
                .borrow()
                .dispatched
                .iter()
                .any(|(ev, _)| matches!(ev, UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("go"))),
            "leaving the form must dispatch FocusChanged(\"go\"): {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// `tab_past_child_stops`'s `backend.set_focus_visible(true)` call:
    /// Tab out of a `FocusSpec::Children` leaf's last field moves focus
    /// with [`quadraui::Backend::set_focus`], which always hides the ring
    /// (the click convention) — unless the caller shows it again right
    /// after, the way this test's sibling
    /// (`tab_at_the_last_field_leaves_the_main_tree_form_for_the_next_app_level_stop`)
    /// doesn't check. `runtime::focused_stop_rect` resolves a rect only
    /// while `FocusTree::is_focus_visible` is `true`, so this is the ring
    /// the Node/Python hosts actually paint.
    #[test]
    fn tab_out_of_the_last_field_leaves_the_ring_visible_on_the_next_stop() {
        let logic = FormAndButtonLogic {
            form: uncontrolled_text_form("settings", &["a", "b"]),
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();

        // Two Tabs walk into the last field, "b"; the third leaves onto
        // the "go" button.
        for _ in 0..3 {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            driver.render();
        }

        let (backend, _app) = driver.parts_mut();
        assert_eq!(
            backend.focus_tree().focused_id().copied(),
            Some(WidgetId::new("go")),
        );
        assert!(
            backend.focus_tree().is_focus_visible(),
            "Tab out of the form's last field is a keyboard move, so the \
             ring must still show on \"go\", the stop it landed on"
        );
    }

    /// Regression coverage for `quadraui::runtime::preprocess_event`'s own
    /// Tab/Shift-Tab step: it must not run its generic cross-widget cycle
    /// (and clear engine focus doing so) while a main-tree `"form"` extra
    /// holds focus, even when the form sits between *two* other app-level
    /// stops rather than next to just one. Before this is fixed,
    /// `preprocess_event` sees `app.extra_tab_stops()` return the non-empty
    /// `[before, after]` (the form's own stop excluded while it holds
    /// focus), calls `FocusTree::sync_tab_order` on it, which clears
    /// focus because `"settings"` isn't in that list, and then
    /// `focus_next()` from `None` always lands on `stops[0]` (`"before"`)
    /// regardless of which end of the form Tab was pressed from or which
    /// sibling actually sits next to it in paint order — so this test
    /// fails against that implementation on every assertion below.
    #[test]
    fn uncontrolled_main_tree_form_tab_cycles_fields_then_leaves_for_the_correct_sibling() {
        use quadraui::FormEvent;

        let logic = FormBetweenTwoButtonsLogic {
            form: uncontrolled_text_form("settings", &["a", "b"]),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();

        // (a) Tab with nothing focused inside the form yet enters the
        // first field, "a" -- not the generic cycle's "before" sibling.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let (backend, app) = driver.parts_mut();
            assert_eq!(
                backend.focus_tree().focused_id().copied(),
                Some(WidgetId::new("settings")),
                "the first Tab must stay inside the form, not leave it for a sibling"
            );
            assert!(
                app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("a")
                )),
                "the first Tab should focus field \"a\": {:?}",
                app.sink.borrow().dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();
        driver.render();

        // Tab again cycles within the form, a -> b.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let (backend, app) = driver.parts_mut();
            assert_eq!(
                backend.focus_tree().focused_id().copied(),
                Some(WidgetId::new("settings")),
                "Tab from field \"a\" must still stay inside the form"
            );
            assert!(
                app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("b")
                )),
                "the second Tab should move from \"a\" to \"b\": {:?}",
                app.sink.borrow().dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();
        driver.render();

        // (b) Tab at the last field, "b", leaves the form for "after" --
        // the sibling actually next to the form, not "before" (`stops[0]`).
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        let (backend, app) = driver.parts_mut();
        assert_eq!(
            backend.focus_tree().focused_id().copied(),
            Some(WidgetId::new("after")),
            "Tab at the last field must leave the form for the \"after\" sibling"
        );
        assert!(
            app.sink
                .borrow()
                .dispatched
                .iter()
                .any(|(ev, _)| matches!(ev, UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("after"))),
            "leaving the form must dispatch FocusChanged(\"after\"): {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// Shift-Tab is the mirror of the previous test: leaving the form at
    /// its *first* field moves engine focus to the "before" sibling, not
    /// "after". Also exercises the form's own boundary rule for Shift-Tab
    /// with no field focused: entering with no field focused at all lands
    /// on the *last* field, "b", the same way plain Tab lands on the
    /// first, so neither end is a boundary then.
    #[test]
    fn shift_tab_cycles_fields_backward_then_leaves_for_the_correct_sibling() {
        use quadraui::FormEvent;

        let logic = FormBetweenTwoButtonsLogic {
            form: uncontrolled_text_form("settings", &["a", "b"]),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();

        let shift_tab = UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            repeat: false,
        };

        // Shift-Tab with nothing focused enters the *last* field, "b".
        driver.dispatch(shift_tab.clone());
        {
            let (backend, app) = driver.parts_mut();
            assert_eq!(
                backend.focus_tree().focused_id().copied(),
                Some(WidgetId::new("settings")),
                "the first Shift-Tab must stay inside the form, not leave it for a sibling"
            );
            assert!(
                app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("b")
                )),
                "the first Shift-Tab should focus field \"b\": {:?}",
                app.sink.borrow().dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();
        driver.render();

        // Shift-Tab at the first field, "b" -> "a", stays inside.
        driver.dispatch(shift_tab.clone());
        {
            let (_backend, app) = driver.parts_mut();
            assert!(
                app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("a")
                )),
                "the second Shift-Tab should move from \"b\" to \"a\": {:?}",
                app.sink.borrow().dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();
        driver.render();

        // Shift-Tab at the first field, "a", leaves the form for "before".
        driver.dispatch(shift_tab);
        let (backend, app) = driver.parts_mut();
        assert_eq!(
            backend.focus_tree().focused_id().copied(),
            Some(WidgetId::new("before")),
            "Shift-Tab at the first field must leave the form for the \"before\" sibling"
        );
        assert!(
            app.sink
                .borrow()
                .dispatched
                .iter()
                .any(|(ev, _)| matches!(ev, UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("before"))),
            "leaving the form must dispatch FocusChanged(\"before\"): {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// Down on a focused field that has no use for it — a `Toggle`, one of
    /// several field kinds with no text value at all
    /// (`Button`/`Slider`/`ColorPicker` share the same shape) — moves
    /// field focus to the next field.
    #[test]
    fn down_on_a_focused_non_text_field_moves_to_the_next_field_without_panicking() {
        use quadraui::FormEvent;

        let mut form = uncontrolled_text_form("settings", &["a"]);
        form.fields.insert(0, toggle_field("toggle"));
        form.focused_field = Some(WidgetId::new("toggle"));
        let logic = FormLogic {
            form,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Down),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let app = driver.app();
        assert!(
            app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("a")
            )),
            "Down on the focused Toggle should move to field \"a\": {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// Down on a focused, uncontrolled form with nothing focused yet
    /// focuses the first field, same as Tab does.
    #[test]
    fn down_on_a_focused_form_with_no_field_focused_yet_does_not_panic() {
        use quadraui::FormEvent;

        let logic = FormLogic {
            form: uncontrolled_text_form("settings", &["a", "b"]),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Down),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let app = driver.app();
        assert!(
            app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("a")
            )),
            "Down with nothing focused should focus the first field, \"a\": {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// A form holding engine focus shows it through its own focused-row
    /// highlight, never the runner's generic single-box ring: that ring
    /// over the whole multi-row form rect would overwrite its first and
    /// last visible field rows with border glyphs, hiding the first field
    /// ("name") under the top border line.
    #[test]
    fn form_gaining_engine_focus_does_not_paint_a_whole_form_focus_ring_over_its_first_field() {
        let form = uncontrolled_text_form("settings", &["name", "b", "c", "d", "e", "f"]);
        let logic = FormLogic {
            form,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 6);
        driver.render();
        assert!(
            driver.screen_contains("name"),
            "the \"name\" field must be visible before the form has focus:\n{}",
            driver.screen()
        );

        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("settings")));
        }
        driver.render();
        assert!(
            driver.screen_contains("name"),
            "the \"name\" field must still be visible the very first frame \
             after the form gains engine focus -- the generic focus ring \
             must not overwrite it:\n{}",
            driver.screen()
        );
        assert!(
            !driver.screen().contains('╭'),
            "a \"form\" extra with engine focus must never paint the \
             generic single-box focus ring over its own multi-row content; \
             its own focused-row highlight owns that job:\n{}",
            driver.screen()
        );
    }

    /// An app that sets `focused_field` explicitly stays controlled: a
    /// click that would otherwise move engine-owned focus elsewhere must
    /// not change what the next render paints as focused, since the
    /// descriptor keeps pinning the same field every frame.
    #[test]
    fn controlled_main_tree_form_keeps_app_set_focus_despite_a_click() {
        let mut form = uncontrolled_text_form("settings", &["a", "b"]);
        form.focused_field = Some(WidgetId::new("a"));
        let logic = FormLogic {
            form,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();

        // Clicking field "b" still reports FocusChanged -- the app just
        // chooses not to act on it, same as any other controlled field.
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(1.0, 1.0),
            modifiers: Modifiers::default(),
        });
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        // Typing then still edits "a": the descriptor pins it every frame.
        driver.dispatch(UiEvent::CharTyped('x'));
        let app = driver.app();
        assert!(
            app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, quadraui::FormEvent::TextInputChanged { id, .. }) if *id == WidgetId::new("a")
            )),
            "a controlled Form.focused_field must keep winning every frame, \
             regardless of a click the app's own descriptor never reacted to: {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// A wheel `Scroll` landing inside a `"form"` leaf scrolls it: the
    /// offset lives in the form's own stored state, so the next frame
    /// paints from it with no event for the app to echo.
    #[test]
    fn wheel_scroll_over_a_form_advances_its_scroll_offset() {
        use quadraui::{FieldKind, FormField, ScrollDelta, StyledText};

        let fields = (0..10)
            .map(|i| FormField {
                id: WidgetId::new(format!("f{i}")),
                label: StyledText::plain(format!("Field{i}")),
                kind: FieldKind::Label,
                hint: StyledText::plain(""),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            })
            .collect();
        let form = quadraui::Form {
            id: WidgetId::new("settings"),
            fields,
            focused_field: None,
            scroll_offset: 0,
            has_focus: false,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        };

        let logic = FormLogic {
            form,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);

        driver.render();
        assert!(driver.screen_contains("Field0"), "{}", driver.screen());
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: ScrollDelta { x: 0.0, y: -1.0 },
            position: Point::new(1.0, 1.0),
        });
        driver.render();

        assert!(
            !driver.screen_contains("Field0") && driver.screen_contains("Field1"),
            "wheel scroll should move the form down one row:\n{}",
            driver.screen()
        );
    }

    /// A `MouseDown` on the button must round-trip through
    /// [`InteractionEngine::handle`] as click-to-focus (a `FocusChanged`
    /// dispatch) followed by the generic `"button"`-kind
    /// [`HitDetail::WidgetBody`] seam's own
    /// [`quadraui::UiEvent::ButtonActivated`] — [`crate::engine::
    /// InteractionEngine::dispatch_dyn_widget_click`]'s replacement for
    /// the raw `MouseDown`, the same shape a `"switch"`/`"radio_group"`
    /// leaf click already produces. Proves the orchestration itself (not
    /// just paint/hit-test) is usable with no host-language binding in
    /// scope.
    #[test]
    fn click_on_a_button_focuses_it_then_dispatches_button_activated() {
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 5);

        let button_bounds = {
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    crate::hit::PaintedHit::Widget { id, area, widget }
                        if *id == WidgetId::new("go") && widget.as_any().is::<Button>() =>
                    {
                        Some(*area)
                    }
                    _ => None,
                })
                .expect("button should have painted a hit")
        };
        let click_point = Point::new(
            button_bounds.x + button_bounds.width / 2.0,
            button_bounds.y + button_bounds.height / 2.0,
        );

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: click_point,
            modifiers: Modifiers::default(),
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("go")
            )),
            "clicking the button must click-focus it: {:?}",
            dispatched
        );
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::ButtonActivated { widget } if *widget == WidgetId::new("go")
            )),
            "expected a ButtonActivated event for the clicked button: {:?}",
            dispatched
        );
    }

    /// Mirrors [`MinimalLogic`], but wraps its one `"button"` leaf in a
    /// [`LayoutNode::TitleBarContent`] and resolves/paints it through
    /// [`crate::host::resolve_layout_node`] + [`paint_layout`] over the
    /// full viewport, the shape a render callback's `{"id": "go",
    /// "button": {...}, "title_bar": true}` leaf decodes to.
    struct TitleBarLeafLogic {
        button: Button,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for TitleBarLeafLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let mut node = LayoutNode::TitleBarContent(Box::new(LayoutNode::Leaf(LayoutLeaf {
                id: "go".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "button",
                    widget: Rc::new(self.button.clone()),
                },
            })));
            resolve_layout_node(&self.engine, backend, area, &mut node);
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// On TUI — every backend's own `titlebar_control_inset` default,
    /// since only macOS overrides it — a `TitleBarContent`-wrapped leaf
    /// is painted and routed exactly like a bare one: its painted hit
    /// fills the whole area its container gave it (the carve subtracted
    /// nothing), and a click on it still round-trips through
    /// [`InteractionEngine::handle`] to `ButtonActivated`, the same as
    /// [`click_on_a_button_focuses_it_then_dispatches_button_activated`].
    /// The carve math itself, against a non-default inset, is
    /// unit-tested directly in `crate::layout`'s own
    /// `carve_titlebar_leading_edge_carves_the_inset_leading_extent` —
    /// [`quadraui::Backend`] is sealed to `quadraui`'s own backends, so
    /// this crate cannot stand up a mock reporting a non-default inset to
    /// drive that case through the full engine.
    #[test]
    fn a_title_bar_wrapped_leaf_paints_full_area_and_still_dispatches_its_click() {
        let logic = TitleBarLeafLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 5);
        driver.render();

        let (button_bounds, viewport) = {
            let hits = driver.app().engine.hit_map();
            let area = hits
                .iter()
                .find_map(|hit| match hit {
                    crate::hit::PaintedHit::Widget { id, area, widget }
                        if *id == WidgetId::new("go") && widget.as_any().is::<Button>() =>
                    {
                        Some(*area)
                    }
                    _ => None,
                })
                .expect("button should have painted a hit");
            (area, viewport_rect(driver.backend()))
        };
        assert_eq!(
            button_bounds, viewport,
            "the default (empty) titlebar_control_inset carves nothing"
        );

        let click_point = Point::new(
            button_bounds.x + button_bounds.width / 2.0,
            button_bounds.y + button_bounds.height / 2.0,
        );
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: click_point,
            modifiers: Modifiers::default(),
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::ButtonActivated { widget } if *widget == WidgetId::new("go")
            )),
            "expected a ButtonActivated event for the clicked title-bar leaf: {:?}",
            dispatched
        );
    }

    /// Resolves and paints one wire-decoded layout tree over the full
    /// viewport, the path a binding's render callback takes.
    struct DecodedLayoutLogic {
        value: serde_json::Value,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for DecodedLayoutLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let mut node =
                crate::wire::decode_layout_node("layout", &self.value).expect("valid layout tree");
            resolve_layout_node(&self.engine, backend, area, &mut node);
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A `"size": "Content"` `title_bar` leaf inside a row paints at its
    /// wrapped widget's own natural width — the same width the identical
    /// leaf gets without the `title_bar` key — rather than collapsing to
    /// zero, under a stretched and a centred cross axis alike.
    #[test]
    fn a_content_sized_title_bar_leaf_in_a_row_paints_at_its_natural_width() {
        fn painted_width(title_bar: bool, align: &str) -> f32 {
            let value = serde_json::json!({
                "row": [
                    {
                        "id": "cc",
                        "command_center": {"id": "cc", "back_enabled": false, "forward_enabled": false},
                        "title_bar": title_bar,
                        "size": "Content",
                    },
                    {"id": "rest", "button": {"id": "rest", "label": "Rest"}},
                ],
                "align": align.to_lowercase(),
            });
            let logic = DecodedLayoutLogic {
                value,
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            };
            let mut driver = TuiDriver::new(logic, 60, 3);
            driver.render();
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    PaintedHit::Widget { id, area, .. } if *id == WidgetId::new("cc") => {
                        Some(area.width)
                    }
                    _ => None,
                })
                .expect("the command center should have painted a hit")
        }

        for align in ["Stretch", "Center"] {
            let bare = painted_width(false, align);
            let wrapped = painted_width(true, align);
            assert!(wrapped > 0.0, "title_bar leaf collapsed under {align}");
            assert!(wrapped < 60.0, "title_bar leaf was not content-sized");
            assert_eq!(wrapped, bare, "title_bar changed the leaf's width");
        }
    }

    /// A `"row"` carrying an `"id"` is clickable: a press on its own
    /// padding/gap — the part of its area no child's own narrower hit
    /// covers — reports [`UiEvent::ContainerClicked`] naming the row, but
    /// a press squarely on one of its leaf children still reaches that
    /// leaf's own click handling instead (the "container pushed first,
    /// descendant wins" convention [`crate::hit::PaintedHit::Container`]
    /// shares with [`crate::hit::PaintedHit::Scroll`]).
    #[test]
    fn a_clickable_row_reports_container_clicked_for_a_press_on_its_own_gap() {
        let value = serde_json::json!({
            "row": [
                {"id": "a", "button": {"id": "a", "label": "A"}},
                {"id": "b", "button": {"id": "b", "label": "B"}},
            ],
            "gap": 4,
            "id": "tile",
        });
        let logic = DecodedLayoutLogic {
            value,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 3);
        driver.render();

        let (a_area, b_area, container_area) = {
            let hits = driver.app().engine.hit_map();
            let widget_area = |target: WidgetId| {
                hits.iter()
                    .find_map(|hit| match hit {
                        PaintedHit::Widget { id, area, .. } if *id == target => Some(*area),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{target:?} should have painted a hit"))
            };
            let container_area = hits
                .iter()
                .find_map(|hit| match hit {
                    PaintedHit::Container { id, area } if *id == WidgetId::new("tile") => {
                        Some(*area)
                    }
                    _ => None,
                })
                .expect("the row should have painted its own container hit");
            (
                widget_area(WidgetId::new("a")),
                widget_area(WidgetId::new("b")),
                container_area,
            )
        };
        assert!(
            b_area.x > a_area.x + a_area.width,
            "expected a gap between the two children: a={a_area:?} b={b_area:?}"
        );
        let gap_point = Point::new((a_area.x + a_area.width + b_area.x) / 2.0, container_area.y);

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: gap_point,
            modifiers: Modifiers::default(),
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(event, _)| matches!(
                    event,
                    UiEvent::ContainerClicked { container, button, double_click }
                        if *container == WidgetId::new("tile")
                            && *button == MouseButton::Left
                            && !double_click
                )),
                "expected a ContainerClicked event for the row's own gap: {dispatched:?}"
            );
            assert!(
                !dispatched
                    .iter()
                    .any(|(event, _)| matches!(event, UiEvent::ButtonActivated { .. })),
                "a click on the gap must not also activate a button: {dispatched:?}"
            );
        }

        let already_dispatched = driver.app().sink.borrow().dispatched.len();
        let button_point = Point::new(a_area.x + a_area.width / 2.0, a_area.y);
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: button_point,
            modifiers: Modifiers::default(),
        });
        let dispatched = &driver.app().sink.borrow().dispatched;
        let from_this_click = &dispatched[already_dispatched..];
        assert!(
            from_this_click.iter().any(|(event, _)| matches!(
                event,
                UiEvent::ButtonActivated { widget } if *widget == WidgetId::new("a")
            )),
            "a click squarely on a child leaf must still reach it: {from_this_click:?}"
        );
        assert!(
            !from_this_click
                .iter()
                .any(|(event, _)| matches!(event, UiEvent::ContainerClicked { .. })),
            "a click on a child leaf must not also report ContainerClicked: {from_this_click:?}"
        );
    }

    /// Mirrors [`MinimalLogic`], painting one `"command_center"` widget
    /// leaf instead of a `Button`.
    struct CommandCenterLogic {
        cc: quadraui::CommandCenter,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for CommandCenterLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert("command_center".to_string(), Rc::new(self.cc.clone()));
            draw_bands(backend, &widgets, &mut hits);
            self.engine.render_overlays(backend);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Paints one `"palette"` widget leaf over the whole viewport through
    /// the layout tree, the shape a binding app's `{"row": [{"palette":
    /// ...}]}` render produces.
    struct PaletteLeafLogic {
        palette: quadraui::Palette,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl PaletteLeafLogic {
        fn new() -> Self {
            let row = |text: &str| quadraui::PaletteItem {
                text: StyledText::plain(text),
                detail: None,
                icon: None,
                match_positions: Vec::new(),
                depth: 0,
                expandable: false,
                expanded: false,
            };
            Self {
                palette: quadraui::Palette {
                    id: WidgetId::new("pal"),
                    title: "Commands".to_string(),
                    items: vec![row("alpha"), row("beta"), row("gamma")],
                    total_count: 3,
                    has_focus: true,
                    ..quadraui::Palette::default()
                },
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            }
        }

        fn palette_events(&self) -> Vec<UiEvent> {
            self.sink
                .borrow()
                .dispatched
                .iter()
                .filter(|(event, _)| matches!(event, UiEvent::Palette(..)))
                .map(|(event, _)| event.clone())
                .collect()
        }
    }

    impl AppLogic for PaletteLeafLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let node = LayoutNode::Leaf(LayoutLeaf {
                id: "pal".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "palette",
                    widget: Rc::new(self.palette.clone()),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// The binding-host leg of `Palette`'s click parity: a `MouseDown` on
    /// the third row of a `"palette"` leaf resolves through
    /// [`InteractionEngine::handle`] to the same
    /// `Palette(pal, SelectionChanged { idx: 2 })` the `TuiDriver` leg
    /// (`quadraui/tests/palette_form_event_parity.rs`) produces.
    #[test]
    fn click_on_a_palette_row_dispatches_the_selection_parity_event() {
        let mut driver = TuiDriver::new(PaletteLeafLogic::new(), 40, 14);
        driver.render();
        let (x, y) = quadraui::primitive::painted_sub_center(
            &WidgetId::new("pal"),
            quadraui::interactive::SubTarget(2),
        )
        .expect("the palette records each row it painted");
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
            modifiers: Modifiers::default(),
        });
        assert_eq!(
            driver.app().palette_events(),
            vec![UiEvent::Palette(
                WidgetId::new("pal"),
                quadraui::PaletteEvent::SelectionChanged { idx: 2 }
            )]
        );
    }

    /// The binding-host leg of `Palette`'s confirm parity: Enter on a
    /// focused `"palette"` leaf dispatches the same
    /// `Palette(pal, ItemConfirmed { idx: 0 })` the `TuiDriver` leg and
    /// the `a11y::route_widget_action` leg produce.
    #[test]
    fn enter_on_a_focused_palette_dispatches_the_confirm_parity_event() {
        let mut driver = TuiDriver::new(PaletteLeafLogic::new(), 40, 14);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("pal")));
        }
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        assert_eq!(
            driver.app().palette_events(),
            vec![UiEvent::Palette(
                WidgetId::new("pal"),
                quadraui::PaletteEvent::ItemConfirmed { idx: 0 }
            )]
        );
    }

    /// The binding-host leg of `Form`'s toggle parity: a `MouseDown` on a
    /// `"form"` leaf's focused toggle row dispatches the same
    /// `Form(settings, ToggleChanged { notify, true })` the `TuiDriver`
    /// leg (`quadraui/tests/palette_form_event_parity.rs`) and the
    /// `a11y::route_widget_action` leg produce.
    #[test]
    fn click_on_a_form_toggle_row_dispatches_the_toggle_parity_event() {
        use quadraui::{FieldKind, FormEvent};

        let mut form = uncontrolled_text_form("settings", &[]);
        form.fields = vec![quadraui::FormField {
            kind: FieldKind::Toggle { value: false },
            label: StyledText::plain("Notify"),
            ..text_input_field("notify")
        }];
        form.focused_field = Some(WidgetId::new("notify"));
        form.has_focus = true;
        let logic = FormLogic {
            form,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 14);
        driver.render();
        let (x, y) = driver.find("Notify").expect("the toggle row is painted");
        driver.click(x, y);
        let toggles: Vec<UiEvent> = driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .filter(|(event, _)| matches!(event, UiEvent::Form(_, FormEvent::ToggleChanged { .. })))
            .map(|(event, _)| event.clone())
            .collect();
        assert_eq!(
            toggles,
            vec![UiEvent::Form(
                WidgetId::new("settings"),
                FormEvent::ToggleChanged {
                    id: WidgetId::new("notify"),
                    value: true
                }
            )]
        );
    }

    /// Paints one widget leaf of `kind` over the whole viewport through the
    /// layout tree, the shape a binding app's `{"row": [{"<kind>": ...}]}`
    /// render produces.
    struct LayoutWidgetLeafLogic {
        id: &'static str,
        kind: &'static str,
        widget: Rc<dyn DynWidget>,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl LayoutWidgetLeafLogic {
        fn new(id: &'static str, kind: &'static str, widget: Rc<dyn DynWidget>) -> Self {
            Self {
                id,
                kind,
                widget,
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            }
        }

        fn events(&self, keep: impl Fn(&UiEvent) -> bool) -> Vec<UiEvent> {
            self.sink
                .borrow()
                .dispatched
                .iter()
                .filter(|(event, _)| keep(event))
                .map(|(event, _)| event.clone())
                .collect()
        }
    }

    impl AppLogic for LayoutWidgetLeafLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let node = LayoutNode::Leaf(LayoutLeaf {
                id: self.id.to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: self.kind,
                    widget: self.widget.clone(),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// The binding-host leg of `Editor`'s pointer parity: a press at text
    /// column 3 on view row 1 of a 20x6 `"editor"` leaf dispatches the same
    /// `Editor(ed, Pointer { BufferPos { 11, 3 }, 3, Down(Left) })` the
    /// `TuiDriver` leg (`quadraui/tests/editor_minimap_event_parity.rs`)
    /// produces.
    #[test]
    fn press_on_editor_text_dispatches_the_pointer_parity_event() {
        let line = |idx: usize, text: &str| quadraui::EditorLine {
            raw_text: text.to_string(),
            gutter_text: format!("{:>3} ", idx + 1),
            spans: vec![],
            line_idx: idx,
            is_current_line: false,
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
        };
        let editor = quadraui::Editor::new(WidgetId::new("ed"), Rect::new(0.0, 0.0, 20.0, 6.0))
            .with_lines(vec![
                line(10, "fn main() {"),
                line(11, "    hello();"),
                line(12, "}"),
            ])
            .with_scroll_top(10)
            .with_total_lines(60)
            .with_gutter_char_width(4)
            .with_is_active(true);
        let logic = LayoutWidgetLeafLogic::new("ed", "editor", Rc::new(editor));
        let mut driver = TuiDriver::new(logic, 20, 6);
        driver.render();
        driver.click(4.0 + 3.0, 1.0);
        assert_eq!(
            driver.app().events(|e| matches!(e, UiEvent::Editor(..))),
            vec![UiEvent::Editor(
                WidgetId::new("ed"),
                quadraui::EditorEvent::Pointer {
                    hit: quadraui::EditorHit::BufferPos { line: 11, col: 3 },
                    col: 3,
                    kind: quadraui::interactive::PointerKind::Down(MouseButton::Left),
                    mods: Modifiers::default(),
                }
            )]
        );
    }

    /// The binding-host leg of `Minimap`'s seek parity: a press at the
    /// vertical middle of a 4x8 `"minimap"` leaf dispatches the same
    /// `Minimap(mm, Seek { fraction: 0.5 })` the `TuiDriver` leg
    /// (`quadraui/tests/editor_minimap_event_parity.rs`) produces.
    #[test]
    fn press_at_the_minimap_middle_dispatches_the_seek_parity_event() {
        let minimap = quadraui::Minimap {
            id: WidgetId::new("mm"),
            lines: (0..32)
                .map(|i| quadraui::MinimapLine {
                    text: "fn main() {}".to_string(),
                    line_idx: i,
                })
                .collect(),
            syntax_spans: vec![],
            visible_row_start: 0,
            visible_row_count: 8,
            total_buffer_lines: 32,
            scale: Default::default(),
            sizing: None,
        };
        let logic = LayoutWidgetLeafLogic::new("mm", "minimap", Rc::new(minimap));
        let mut driver = TuiDriver::new(logic, 4, 8);
        driver.render();
        driver.click(1.0, 4.0);
        assert_eq!(
            driver.app().events(|e| matches!(e, UiEvent::Minimap(..))),
            vec![UiEvent::Minimap(
                WidgetId::new("mm"),
                quadraui::MinimapEvent::Seek { fraction: 0.5 }
            )]
        );
    }

    /// The binding-host legs of the group-F event parity: each widget is a
    /// layout leaf filling the viewport, driven with the same gesture and
    /// expected to report the same events as the `TuiDriver` leg
    /// (`quadraui/tests/group_f_event_parity.rs`).
    mod group_f_event_parity {
        use super::*;
        use quadraui::CanvasEvent;

        fn leaf(
            id: &'static str,
            kind: &'static str,
            widget: Rc<dyn DynWidget>,
            cols: u16,
            rows: u16,
        ) -> TuiDriver<LayoutWidgetLeafLogic> {
            let mut driver =
                TuiDriver::new(LayoutWidgetLeafLogic::new(id, kind, widget), cols, rows);
            driver.render();
            driver
        }

        fn is_form(e: &UiEvent) -> bool {
            matches!(e, UiEvent::Form(..))
        }

        #[test]
        fn a_click_on_a_checkbox_leaf_matches_the_parity_event() {
            let id = WidgetId::new("cb");
            let mut driver = leaf("cb", "checkbox", Rc::new(quadraui::Checkbox::new(id)), 6, 1);
            driver.click(1.0, 0.0);
            assert_eq!(
                driver.app().events(is_form),
                vec![UiEvent::Form(
                    id,
                    quadraui::FormEvent::ToggleChanged { id, value: true }
                )]
            );
        }

        #[test]
        fn a_click_on_a_select_leaf_matches_the_parity_event() {
            let id = WidgetId::new("sel");
            let select =
                quadraui::Select::new(id, vec!["One".into(), "Two".into(), "Three".into()]);
            let mut driver = leaf("sel", "select", Rc::new(select), 16, 1);
            driver.click(2.0, 0.0);
            assert_eq!(
                driver.app().events(is_form),
                vec![UiEvent::Form(
                    id,
                    quadraui::FormEvent::DropdownChanged {
                        id,
                        selected_idx: 1
                    }
                )]
            );
        }

        #[test]
        fn a_click_at_the_slider_leaf_track_end_matches_the_parity_event() {
            let id = WidgetId::new("sl");
            let slider = quadraui::Slider::new(id, 0.0, 0.0, 10.0);
            let mut driver = leaf("sl", "slider", Rc::new(slider), 24, 1);
            driver.click(23.0, 0.0);
            assert_eq!(
                driver.app().events(is_form),
                vec![UiEvent::Form(
                    id,
                    quadraui::FormEvent::SliderChanged { id, value: 10.0 }
                )]
            );
        }

        #[test]
        fn hover_and_a_click_on_a_canvas_leaf_region_match_the_parity_events() {
            let id = WidgetId::new("canvas");
            let canvas = quadraui::Canvas {
                id,
                ops: vec![],
                regions: vec![quadraui::CanvasRegion {
                    id: WidgetId::new("region:a"),
                    rect: Rect::new(0.0, 0.0, 10.0, 1.0),
                    cursor: None,
                }],
                focusable: false,
            };
            let mut driver = leaf("canvas", "canvas", Rc::new(canvas), 20, 4);
            driver.mouse_move(1.0, 0.0);
            driver.mouse_move(15.0, 3.0);
            driver.mouse_move(30.0, 10.0);
            driver.click(1.0, 0.0);
            assert_eq!(
                driver.app().events(|e| matches!(e, UiEvent::Canvas(..))),
                vec![
                    UiEvent::Canvas(
                        id,
                        CanvasEvent::RegionHovered {
                            region: Some("region:a".into())
                        }
                    ),
                    UiEvent::Canvas(id, CanvasEvent::RegionHovered { region: None }),
                    UiEvent::Canvas(
                        id,
                        CanvasEvent::RegionClicked {
                            region: WidgetId::new("region:a"),
                            button: MouseButton::Left,
                            modifiers: Modifiers::default(),
                            x: 1.0,
                            y: 0.0,
                        }
                    ),
                ]
            );
        }

        #[test]
        fn hovering_a_chart_leaf_point_matches_the_parity_event() {
            let chart = quadraui::Chart {
                id: WidgetId::new("chart"),
                kind: quadraui::ChartKind::Bar,
                series: vec![quadraui::Series {
                    label: "load".into(),
                    data: vec![1.0, 3.0, 2.0, 4.0],
                    color: None,
                    fill: false,
                }],
                x_label: None,
                y_label: None,
                y_range: Some((0.0, 4.0)),
                x_range: None,
                show_legend: true,
                y_ticks: Some(0),
                x_ticks: None,
                show_grid: false,
                hovered_point: None,
                crosshair_x: None,
            };
            let layout = chart.layout_in(Rect::new(0.0, 0.0, 24.0, 8.0), 1.0, 1.0);
            let &(_, _, x, y) = layout
                .data_point_positions
                .iter()
                .find(|&&(si, di, _, _)| si == 0 && di == 3)
                .expect("point laid out");
            let mut driver = leaf("chart", "chart", Rc::new(chart), 24, 8);
            driver.mouse_move(x, y);
            let points: Vec<Option<(usize, usize)>> = driver
                .app()
                .events(|e| matches!(e, UiEvent::Chart(..)))
                .into_iter()
                .filter_map(|e| match e {
                    UiEvent::Chart(_, quadraui::ChartEvent::DataPointHovered { point, .. }) => {
                        Some(point)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(points, vec![Some((0, 3))]);
        }

        #[test]
        fn moving_across_a_chart_leaf_reports_each_point_it_reaches() {
            let chart = quadraui::Chart {
                id: WidgetId::new("chart"),
                kind: quadraui::ChartKind::Bar,
                series: vec![quadraui::Series {
                    label: "load".into(),
                    data: vec![1.0, 3.0, 2.0, 4.0],
                    color: None,
                    fill: false,
                }],
                x_label: None,
                y_label: None,
                y_range: Some((0.0, 4.0)),
                x_range: None,
                show_legend: true,
                y_ticks: Some(0),
                x_ticks: None,
                show_grid: false,
                hovered_point: None,
                crosshair_x: None,
            };
            let layout = chart.layout_in(Rect::new(0.0, 0.0, 24.0, 8.0), 1.0, 1.0);
            let point = |di: usize| {
                let &(_, _, x, y) = layout
                    .data_point_positions
                    .iter()
                    .find(|&&(si, d, _, _)| si == 0 && d == di)
                    .expect("point laid out");
                (x, y)
            };
            let mut driver = leaf("chart", "chart", Rc::new(chart), 24, 8);
            // The descriptor's `hovered_point` stays `None`, so the chart
            // reports the point under the pointer on every move it gets.
            for di in [3, 1, 2] {
                let (x, y) = point(di);
                driver.mouse_move(x, y);
            }
            let points: Vec<Option<(usize, usize)>> = driver
                .app()
                .events(|e| matches!(e, UiEvent::Chart(..)))
                .into_iter()
                .filter_map(|e| match e {
                    UiEvent::Chart(_, quadraui::ChartEvent::DataPointHovered { point, .. }) => {
                        Some(point)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(points, vec![Some((0, 3)), Some((0, 1)), Some((0, 2))]);
        }

        #[test]
        fn moving_between_canvas_leaf_regions_reports_each_change_once() {
            let id = WidgetId::new("canvas");
            let region = |name: &str, x: f32| quadraui::CanvasRegion {
                id: WidgetId::new(name),
                rect: Rect::new(x, 0.0, 4.0, 1.0),
                cursor: None,
            };
            let canvas = quadraui::Canvas {
                id,
                ops: vec![],
                regions: vec![region("region:a", 0.0), region("region:b", 4.0)],
                focusable: false,
            };
            let mut driver = leaf("canvas", "canvas", Rc::new(canvas), 20, 4);
            driver.mouse_move(1.0, 0.0);
            driver.mouse_move(5.0, 0.0);
            driver.mouse_move(12.0, 2.0);
            driver.mouse_move(14.0, 3.0);
            driver.mouse_move(2.0, 0.0);
            let hovered = |name: Option<&str>| {
                UiEvent::Canvas(
                    id,
                    CanvasEvent::RegionHovered {
                        region: name.map(str::to_string),
                    },
                )
            };
            assert_eq!(
                driver.app().events(|e| matches!(e, UiEvent::Canvas(..))),
                vec![
                    hovered(Some("region:a")),
                    hovered(Some("region:b")),
                    hovered(None),
                    hovered(Some("region:a")),
                ]
            );
        }

        fn card(id: &str, title: &str) -> quadraui::BoardCard {
            quadraui::BoardCard {
                id: WidgetId::new(id),
                title: title.to_string(),
                labels: vec![],
                badges: vec![quadraui::CardBadge {
                    label: "T".into(),
                    status: quadraui::BadgeStatus::Passed,
                }],
                hint: None,
            }
        }

        #[test]
        fn a_click_on_a_board_leaf_card_matches_the_parity_event() {
            let board = quadraui::BoardModel {
                id: WidgetId::new("board"),
                columns: vec![
                    quadraui::BoardColumn {
                        id: WidgetId::new("col:todo"),
                        title: "Todo".to_string(),
                        cards: vec![card("card:1", "First card"), card("card:2", "Second card")],
                        scroll_offset: 0,
                    },
                    quadraui::BoardColumn {
                        id: WidgetId::new("col:done"),
                        title: "Done".to_string(),
                        cards: vec![card("card:3", "Third card")],
                        scroll_offset: 0,
                    },
                ],
                selected_card_id: None,
                col_scroll_offset: 0,
                has_focus: true,
            };
            let mut driver = leaf("board", "board", Rc::new(board), 50, 13);
            let (x, y) = driver.find("Third card").expect("card painted");
            driver.click(x, y);
            assert_eq!(
                driver.app().events(|e| matches!(e, UiEvent::Board(..))),
                vec![UiEvent::Board(
                    WidgetId::new("board"),
                    quadraui::BoardAction::SelectCard(WidgetId::new("card:3"))
                )]
            );
        }

        #[test]
        fn a_click_on_a_pipeline_leaf_stage_matches_the_parity_event() {
            let stage = |label: &str, status, action: Option<&str>| quadraui::PipelineStage {
                label: label.to_string(),
                status,
                action: action.map(str::to_string),
            };
            let view = quadraui::PipelineView {
                id: WidgetId::new("pipe"),
                stages: vec![
                    stage("Build", quadraui::StageStatus::Done, None),
                    stage("Test", quadraui::StageStatus::Active, Some("Retry")),
                    stage("Ship", quadraui::StageStatus::Pending, None),
                ],
                focused_stage: Some(0),
            };
            let mut driver = leaf("pipe", "pipeline_view", Rc::new(view), 60, 7);
            let (x, y) = driver.find("Ship").expect("stage painted");
            driver.click(x, y);
            assert_eq!(
                driver
                    .app()
                    .events(|e| matches!(e, UiEvent::PipelineView(..))),
                vec![UiEvent::PipelineView(
                    WidgetId::new("pipe"),
                    quadraui::PipelineEvent::StageSelected { index: 2 }
                )]
            );
        }
    }

    /// An `"image"` leaf decodes through the generic widget registry and
    /// paints its fallback text on a terminal with no graphics channel.
    #[test]
    fn an_image_leaf_paints_its_fallback_text() {
        let image = quadraui::Image {
            id: WidgetId::new("img"),
            source: quadraui::ImageSource::Bytes(Vec::new()),
            intrinsic_size: Some((16, 16)),
            fit: quadraui::ImageFit::Contain,
            fallback_text: "[LOGO]".to_string(),
        };
        let logic = LayoutWidgetLeafLogic::new("img", "image", Rc::new(image));
        let mut driver = TuiDriver::new(logic, 20, 3);
        driver.render();
        assert!(
            driver.find("[LOGO]").is_some(),
            "the fallback text paints:\n{}",
            driver.screen()
        );
    }

    /// Mirrors [`MinimalLogic`], painting one `"terminal"` widget leaf.
    struct TerminalLogic {
        term: quadraui::Terminal,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl TerminalLogic {
        fn new(rows: usize, cols: usize) -> Self {
            let cell = quadraui::TerminalCell {
                text: "x".into(),
                fg: quadraui::Color::rgb(200, 200, 200),
                bg: quadraui::Color::rgb(20, 20, 20),
                bold: false,
                italic: false,
                underline: false,
                dim: false,
                selected: false,
                is_cursor: false,
                is_find_match: false,
                is_find_active: false,
                cursor_shape: quadraui::TerminalCursorShape::Block,
                cursor_blinking: false,
            };
            Self {
                term: quadraui::Terminal {
                    id: WidgetId::new("term"),
                    cells: vec![vec![cell; cols]; rows],
                    scrollbar: None,
                },
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            }
        }

        fn terminal_area(&self) -> Rect {
            self.engine
                .hit_map()
                .iter()
                .find_map(|hit| match hit {
                    PaintedHit::Widget { id, area, .. } if *id == self.term.id => Some(*area),
                    _ => None,
                })
                .expect("the terminal records a widget hit for its painted area")
        }
    }

    impl AppLogic for TerminalLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert("terminal".to_string(), Rc::new(self.term.clone()));
            draw_bands(backend, &widgets, &mut hits);
            self.engine.render_overlays(backend);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// The binding-host leg of `Terminal`'s event parity: one upward
    /// wheel notch over a `"terminal"` leaf resolves through
    /// [`InteractionEngine::handle`] to the same `Scroll { delta: -1 }`
    /// the `TuiDriver` leg (`quadraui/tests/tui_widgets_b/widget_contract_terminal.rs`)
    /// and the `a11y::route_widget_action` leg produce.
    #[test]
    fn wheel_over_a_terminal_dispatches_terminal_scroll() {
        let mut driver = TuiDriver::new(TerminalLogic::new(5, 10), 40, 20);
        let area = driver.app().terminal_area();

        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: ScrollDelta::new(0.0, 1.0),
            position: Point::new(area.x + 1.0, area.y + 1.0),
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| *event
                == UiEvent::Terminal(
                    WidgetId::new("term"),
                    quadraui::TerminalEvent::Scroll { delta: -1 }
                )),
            "expected Terminal Scroll {{ delta: -1 }}: {dispatched:?}"
        );
    }

    /// On a pixel backend whose editor line height differs from the
    /// chrome row height, a click on a terminal row resolves against the
    /// row geometry the terminal was painted with: the click path lays
    /// the widget out with the same editor line height, measurer and
    /// style `draw_dyn` uses.
    #[test]
    fn a_terminal_click_on_a_pixel_backend_hits_the_painted_row() {
        let mut backend = quadraui::testing::RecordingBackend {
            viewport: quadraui::Viewport {
                width: 400.0,
                height: 400.0,
                scale: 1.0,
            },
            line_height: 16.0,
            char_width: 8.0,
            chrome_line_height: Some(16.0),
            ..Default::default()
        };
        backend.current_style.row_height = 22.0;
        let mut logic = TerminalLogic::new(10, 20);
        logic.render(&mut backend, ());
        let area = logic.terminal_area();

        // The band is three chrome lines tall: painted rows are 16px, so
        // y = 40 is the middle of painted row 2 (a 22px row would put it
        // in row 1).
        let row = 2.0;
        logic.handle(
            UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(area.x + 8.0 * 3.0 + 4.0, area.y + 16.0 * row + 8.0),
                modifiers: Modifiers::default(),
            },
            &mut backend,
        );

        let dispatched = &logic.sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| *event
                == UiEvent::Terminal(
                    WidgetId::new("term"),
                    quadraui::TerminalEvent::SelectStart { row: 2, col: 3 }
                )),
            "expected SelectStart at the painted row 2: {dispatched:?}"
        );
    }

    /// The binding-host leg of `CommandCenter`'s event parity: a
    /// `MouseDown` on each part of a `"command_center"` leaf resolves
    /// through [`InteractionEngine::handle`] to the same
    /// `UiEvent::CommandCenterActivated` the `TuiDriver` leg
    /// (`quadraui/tests/tui_widgets_a/widget_contract_command_center.rs`) and the
    /// `a11y::route_widget_action` leg produce.
    #[test]
    fn click_on_a_command_center_part_dispatches_command_center_activated() {
        use quadraui::CommandCenterTarget;

        let id = WidgetId::new("titlebar:cc");
        let logic = CommandCenterLogic {
            cc: quadraui::CommandCenter {
                id,
                back_enabled: true,
                forward_enabled: true,
                search_label: "my-project".into(),
            },
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 5);

        for target in [
            CommandCenterTarget::Back,
            CommandCenterTarget::Forward,
            CommandCenterTarget::Search,
        ] {
            let (x, y) = quadraui::primitive::painted_sub_center(&id, target.sub_target())
                .expect("the command center records each part it painted");
            driver.dispatch(UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(x, y),
                modifiers: Modifiers::default(),
            });
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched
                    .iter()
                    .any(|(event, _)| *event
                        == UiEvent::CommandCenterActivated { widget: id, target }),
                "expected CommandCenterActivated {target:?}: {dispatched:?}"
            );
        }
    }

    /// Mirrors [`CommandCenterLogic`], painting one generic-widget leaf
    /// of any [`crate::widget_kinds::WIDGET_KINDS`] kind.
    struct WidgetLeafLogic {
        kind: &'static str,
        widget: Rc<dyn DynWidget>,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl WidgetLeafLogic {
        fn new(kind: &'static str, widget: Rc<dyn DynWidget>) -> Self {
            Self {
                kind,
                widget,
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            }
        }
    }

    impl AppLogic for WidgetLeafLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert(self.kind.to_string(), self.widget.clone());
            draw_bands(backend, &widgets, &mut hits);
            self.engine.render_overlays(backend);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A left press and release at `(x, y)`, the gesture every desktop
    /// click is.
    fn click_through_the_engine(driver: &mut TuiDriver<WidgetLeafLogic>, x: f32, y: f32) {
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
            modifiers: Modifiers::default(),
        });
        driver.dispatch(UiEvent::MouseUp {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
        });
    }

    /// The binding-host leg of `StatusBar`'s event parity: a click on a
    /// clickable segment of a `"status_bar"` leaf resolves through
    /// [`InteractionEngine::handle`] to the same
    /// `UiEvent::StatusBar(bar, SegmentClicked { .. })` the `TuiDriver`
    /// leg (`quadraui/tests/tui_widgets_b/widget_contract_status_bar.rs`) produces.
    /// `StatusBar` declares no a11y actions, so there is no
    /// `a11y::route_widget_action` leg.
    #[test]
    fn click_on_a_status_bar_segment_dispatches_segment_clicked() {
        let bar_id = WidgetId::new("status");
        let segment_id = WidgetId::new("status:branch");
        let segment = |text: &str, action_id: Option<WidgetId>| quadraui::StatusBarSegment {
            text: text.into(),
            fg: quadraui::Color::rgb(230, 230, 230),
            bg: quadraui::Color::rgb(40, 80, 120),
            bold: false,
            action_id,
        };
        let bar = quadraui::StatusBar {
            id: bar_id,
            left_segments: vec![segment("NORMAL", None), segment(" main ", Some(segment_id))],
            right_segments: vec![],
        };
        let mut driver = TuiDriver::new(WidgetLeafLogic::new("status_bar", Rc::new(bar)), 40, 5);

        let (x, y) =
            quadraui::primitive::painted_sub_center(&bar_id, quadraui::interactive::SubTarget(1))
                .expect("the status bar records each segment it painted");
        click_through_the_engine(&mut driver, x, y);

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| *event
                == UiEvent::StatusBar(
                    bar_id,
                    quadraui::StatusBarEvent::SegmentClicked { id: segment_id }
                )),
            "expected SegmentClicked for the clicked segment: {dispatched:?}"
        );
    }

    /// The binding-host leg of `ActivityBar`'s event parity: a click on
    /// the first row of an `"activity_bar"` leaf resolves through
    /// [`InteractionEngine::handle`] to the same
    /// `UiEvent::ActivityBar(bar, ItemClicked { .. })` the `TuiDriver` leg
    /// (`quadraui/tests/tui_widgets_a/widget_contract_activity_bar.rs`) and the
    /// `a11y::route_widget_action` leg (`ActivityBar`'s own
    /// `widget_contract_tests`) produce.
    #[test]
    fn click_on_an_activity_bar_row_dispatches_item_clicked() {
        let bar_id = WidgetId::new("activity");
        let item = |id: &str, icon: &str| quadraui::ActivityItem {
            id: WidgetId::new(id),
            icon: icon.into(),
            tooltip: id.into(),
            is_active: false,
            is_keyboard_selected: false,
        };
        let bar = quadraui::ActivityBar {
            id: bar_id,
            top_items: vec![item("activity:explorer", "E"), item("activity:search", "S")],
            bottom_items: vec![],
            active_accent: None,
            selection_bg: None,
            is_keyboard_focused: false,
            style: Default::default(),
        };
        let mut driver = TuiDriver::new(WidgetLeafLogic::new("activity_bar", Rc::new(bar)), 40, 5);

        let (x, y) =
            quadraui::primitive::painted_sub_center(&bar_id, quadraui::interactive::SubTarget(0))
                .expect("the activity bar records each row it painted");
        click_through_the_engine(&mut driver, x, y);

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| *event
                == UiEvent::ActivityBar(
                    bar_id,
                    quadraui::ActivityBarEvent::ItemClicked {
                        id: WidgetId::new("activity:explorer")
                    }
                )),
            "expected ItemClicked for the first row: {dispatched:?}"
        );
    }

    /// Enter on a focused layout-tree `Button` round-trips through
    /// [`InteractionEngine::handle`] as the same `UiEvent::ButtonActivated`
    /// a pointer click produces — the keyboard-activation half of this
    /// engine's `Button` coverage, exercised via
    /// [`InteractionEngine::dispatch_dyn_widget_key`] rather than
    /// [`InteractionEngine::handle`]'s `MouseDown`/`DoubleClick` routing.
    /// Unlike the pointer click, this fully replaces the raw `KeyPressed`
    /// — the same generic `"button"`-kind [`HitDetail::WidgetBody`]
    /// replacement [`InteractionEngine::dispatch_dyn_widget_key`] produces
    /// for any focused [`crate::primitive::DynWidget`] leaf.
    #[test]
    fn enter_on_a_focused_button_dispatches_button_activated() {
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 5);
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("go")));
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert_eq!(
            dispatched,
            &[(
                UiEvent::ButtonActivated {
                    widget: WidgetId::new("go")
                },
                Some(HitDetail::WidgetBody)
            )],
            "Enter on a focused Button must dispatch exactly the generic \
             ButtonActivated, replacing the raw KeyPressed: {:?}",
            dispatched
        );
    }

    /// Space does the same as Enter (see
    /// [`enter_on_a_focused_button_dispatches_button_activated`]).
    #[test]
    fn space_on_a_focused_button_dispatches_button_activated() {
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 5);
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("go")));
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Char(' '),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert_eq!(
            dispatched,
            &[(
                UiEvent::ButtonActivated {
                    widget: WidgetId::new("go")
                },
                Some(HitDetail::WidgetBody)
            )],
            "Space on a focused Button must dispatch exactly the generic \
             ButtonActivated, replacing the raw KeyPressed: {:?}",
            dispatched
        );
    }

    /// A `MouseMoved` landing on a painted button, then one moving off it,
    /// round-trips through [`InteractionEngine::handle`] as a hit-tested
    /// `UiEvent::MouseEntered` followed later by a `UiEvent::MouseLeft`,
    /// each carrying the button's own generic `HitDetail::WidgetBody` —
    /// the real hover signal a binding's own toolbar/tree/details-pane
    /// hover tooltip needs, synthesized the same way for every binding
    /// since it lives in this shared engine rather than each binding
    /// re-deriving hit-testing from the raw position itself.
    #[test]
    fn mouse_moved_onto_then_off_a_button_synthesizes_entered_then_left() {
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 5);

        let button_bounds = {
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    crate::hit::PaintedHit::Widget { id, area, widget }
                        if *id == WidgetId::new("go") && widget.as_any().is::<Button>() =>
                    {
                        Some(*area)
                    }
                    _ => None,
                })
                .expect("button should have painted a hit")
        };
        let inside = Point::new(
            button_bounds.x + button_bounds.width / 2.0,
            button_bounds.y + button_bounds.height / 2.0,
        );
        let outside = Point::new(button_bounds.x + button_bounds.width + 5.0, 0.0);

        // A move that lands nowhere painted synthesizes no hover event:
        // nothing was hovered before, nothing is hovered now — only the
        // raw `MouseMoved` itself reaches `sink`, same as every other
        // event this engine passes through unconditionally.
        driver.dispatch(UiEvent::MouseMoved {
            position: outside,
            buttons: quadraui::ButtonMask::default(),
        });
        assert_eq!(
            driver.app().sink.borrow().dispatched.len(),
            1,
            "a move with nothing under the cursor, before or after, synthesizes no hover event"
        );
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.dispatch(UiEvent::MouseMoved {
            position: inside,
            buttons: quadraui::ButtonMask::default(),
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert_eq!(
                dispatched.len(),
                2,
                "expected the synthesized MouseEntered followed by the raw MouseMoved: {dispatched:?}"
            );
            assert_eq!(
                dispatched[0],
                (
                    UiEvent::MouseEntered {
                        widget: WidgetId::new("go")
                    },
                    Some(HitDetail::WidgetBody)
                ),
                "entering the button must dispatch MouseEntered with its hit attached"
            );
            assert!(
                matches!(dispatched[1].0, UiEvent::MouseMoved { .. }),
                "the raw move must still follow: {:?}",
                dispatched[1]
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.dispatch(UiEvent::MouseMoved {
            position: outside,
            buttons: quadraui::ButtonMask::default(),
        });
        let dispatched = &driver.app().sink.borrow().dispatched;
        assert_eq!(
            dispatched.len(),
            2,
            "expected the synthesized MouseLeft followed by the raw MouseMoved: {dispatched:?}"
        );
        assert_eq!(
            dispatched[0],
            (
                UiEvent::MouseLeft {
                    widget: WidgetId::new("go")
                },
                Some(HitDetail::WidgetBody)
            ),
            "leaving the button must dispatch MouseLeft with its old hit attached"
        );
        assert!(
            matches!(dispatched[1].0, UiEvent::MouseMoved { .. }),
            "the raw move must still follow: {:?}",
            dispatched[1]
        );
    }

    /// A message dialog opened via [`InteractionEngine::open_message_dialog`]
    /// intercepts an Enter keypress before any of the rest of
    /// [`InteractionEngine::handle`]'s own routing runs (the painted
    /// `Button` behind it never sees the key), dispatches
    /// `UiEvent::MessageDialogResolved` with the default button's id, and
    /// pops its [`quadraui::ModalStack`] entry on resolution — the same
    /// "owns every event while open, closes cleanly on resolve" contract
    /// this module's own context-menu coverage already proves for
    /// `ctx_menu`. The click path (hit-testing the dialog's own button
    /// layout) is covered black-box, through the real binding boundary, by
    /// `quadraui-py`'s `show_message_dialog_then_clicking_a_button_emits_message_dialog_resolved`.
    #[test]
    fn open_message_dialog_then_pressing_enter_resolves_the_default_button_and_pops_the_modal_stack(
    ) {
        use quadraui::backend::{MessageDialogButton, MessageDialogOptions};
        use quadraui::{Key, NamedKey};

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);

        let opts = MessageDialogOptions {
            title: "Unsaved changes".to_string(),
            body: "Save before closing?".to_string(),
            buttons: vec![
                MessageDialogButton {
                    id: WidgetId::new("save"),
                    label: "Save".to_string(),
                    is_default: true,
                    is_cancel: false,
                    spec: None,
                },
                MessageDialogButton {
                    id: WidgetId::new("cancel"),
                    label: "Cancel".to_string(),
                    is_default: false,
                    is_cancel: true,
                    spec: None,
                },
            ],
            severity: None,
        };
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_message_dialog(opts, backend);
            assert!(
                backend.modal_stack_handle().borrow().top().is_some(),
                "opening the dialog must push a ModalStack entry"
            );
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert_eq!(
                dispatched.len(),
                1,
                "resolving the dialog dispatches exactly one event: {:?}",
                dispatched
            );
            assert!(
                matches!(
                    dispatched[0].0,
                    UiEvent::MessageDialogResolved(id) if id == WidgetId::new("save")
                ),
                "expected MessageDialogResolved(save): {:?}",
                dispatched[0]
            );
        }

        let (backend, app) = driver.parts_mut();
        assert!(
            !app.engine.dialog_open(),
            "the dialog must close once resolved"
        );
        assert!(
            backend.modal_stack_handle().borrow().top().is_none(),
            "resolving the dialog must pop its ModalStack entry"
        );
    }

    /// Acceptance coverage for a content-bearing modal dialog: a
    /// [`FormDialog`] hosting a `text_input` field emits the
    /// normal `UiEvent::Form` event for typing, and Tab never escapes
    /// the modal to the main tree's own button underneath it —
    /// exercised through the real `TuiDriver::dispatch` path (not a
    /// direct `engine.handle` call), so `quadraui::runtime::preprocess_event`'s
    /// own global Tab-cycle is actually in the loop, the same way a real
    /// binding's runner would drive it. See [`InteractionEngine::tab_stops`]'s
    /// own doc for why trapping Tab needs this method's cooperation, not
    /// just [`FormDialog`]'s internal handling. A `switch`
    /// (`FieldKind::Toggle`) field's own normal-event path is covered by
    /// the layout-popover test below instead.
    #[test]
    fn open_form_dialog_with_text_input_and_toggle_traps_tab_and_emits_normal_form_events() {
        use quadraui::compose::FormDialog;
        use quadraui::{DialogButton, FieldKind, Form, FormEvent, FormField, StyledText};

        fn field(id: &str, kind: FieldKind) -> FormField {
            FormField {
                id: WidgetId::new(id),
                label: StyledText::plain(id),
                kind,
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            }
        }

        let form = Form {
            id: WidgetId::new("form:prefs"),
            fields: vec![
                field(
                    "name",
                    FieldKind::TextInput {
                        value: String::new(),
                        placeholder: String::new(),
                        cursor: Some(0),
                        selection_anchor: None,
                    },
                ),
                field("flag", FieldKind::Toggle { value: false }),
            ],
            focused_field: Some(WidgetId::new("name")),
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        };

        let mut dialog = FormDialog::new(WidgetId::new("prefs"), "Preferences").with_buttons(vec![
            DialogButton {
                id: WidgetId::new("cancel"),
                label: "Cancel".into(),
                is_default: false,
                is_cancel: true,
                tint: None,
                spec: None,
            },
            DialogButton {
                id: WidgetId::new("ok"),
                label: "OK".into(),
                is_default: true,
                is_cancel: false,
                tint: None,
                spec: None,
            },
        ]);
        dialog.form = Some(form);

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_form_dialog(dialog, backend);
        }
        driver.render();

        assert!(
            driver.app().engine.tab_stops().is_empty(),
            "tab_stops must report no main-tree stops while a form-dialog \
             is open, or `preprocess_event`'s global Tab-cycle would reach \
             straight past the modal to whatever is painted underneath it"
        );

        // Typing lands in the already-focused "name" field as a normal
        // `UiEvent::Form(.., TextInputChanged)`.
        driver.dispatch(UiEvent::CharTyped('x'));
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::TextInputChanged { id, value })
                        if *id == WidgetId::new("name") && value == "x"
                )),
                "typing should emit a normal Form(TextInputChanged) event: {:?}",
                dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        // Tab moves focus from "name" to "flag" -- it must never reach
        // past the dialog's own fields/buttons to the main tree's "go"
        // button, which is what a failure of the `tab_stops` trap above
        // would look like end-to-end.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                !dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("go")
                )),
                "Tab must stay inside the modal, never focus the main \
                 tree's own button: {:?}",
                dispatched
            );
        }
        // Positive half of the Tab assertion above: not only did focus
        // fail to reach "go", it actually advanced inside the dialog's
        // own form, from "name" to "flag" -- a Tab that did nothing at
        // all (or was swallowed outright) would pass the negative check
        // above identically, so this is the part that actually proves
        // the trap works end-to-end rather than merely not leaking.
        assert_eq!(
            driver
                .app_mut()
                .engine
                .form_dialog_mut()
                .and_then(|d| d.form.as_ref())
                .and_then(|f| f.focused_field),
            Some(WidgetId::new("flag")),
            "Tab should advance focus from \"name\" to \"flag\" inside the \
             dialog's own form"
        );

        assert!(
            driver.app().engine.form_dialog_open(),
            "the dialog must still be open -- nothing above should have closed it"
        );
    }

    /// Acceptance coverage for [`InteractionEngine::show_popover_layout`]:
    /// an arbitrary `LayoutNode` subtree — a `Column` holding a `"form"`
    /// leaf *and* a `Button` leaf — painted into a popover via [`crate::render::paint_layout`], whose
    /// nested leaves both receive focus/click/keyboard routing the same
    /// shape the main tree's own `"form"`/`Button` leaves would produce.
    #[test]
    fn show_popover_layout_with_a_nested_form_and_button_emits_normal_events_and_is_dismissed_by_an_outside_click(
    ) {
        use quadraui::{
            Anchor, FieldKind, Float, FloatMeasure, Form, FormEvent, FormField, Key, NamedKey, Side,
        };

        fn field(id: &str, kind: FieldKind) -> FormField {
            FormField {
                id: WidgetId::new(id),
                label: quadraui::StyledText::plain(id),
                kind,
                hint: quadraui::StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            }
        }

        let form = Form {
            id: WidgetId::new("form:popover-layout"),
            fields: vec![field(
                "note",
                FieldKind::TextInput {
                    value: String::new(),
                    placeholder: String::new(),
                    cursor: Some(0),
                    selection_anchor: None,
                },
            )],
            focused_field: Some(WidgetId::new("note")),
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        };

        let content = LayoutNode::Column(LayoutContainer::new(
            vec![
                LayoutNode::Leaf(LayoutLeaf {
                    id: "note-form".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "form",
                        widget: Rc::new(form),
                    },
                }),
                LayoutNode::Leaf(LayoutLeaf {
                    id: "submit".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "button",
                        widget: Rc::new(Button::new(WidgetId::new("submit"), "Submit")),
                    },
                }),
            ],
            Spacing::default(),
        ));

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        let button_rect = {
            let hit_map = driver.app().engine.hit_map();
            hit_map
                .iter()
                .find_map(|hit| match hit {
                    PaintedHit::Widget { id, area, .. } if *id == WidgetId::new("go") => {
                        Some(*area)
                    }
                    _ => None,
                })
                .expect("the background button should have painted a hit")
        };

        let float = Float::new(
            WidgetId::new("popover:layout"),
            Anchor::new(button_rect, Side::Bottom),
        );
        let measure = FloatMeasure::new(24.0, 6.0);
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .show_popover_layout(float.clone(), measure, content, backend);
        }
        driver.render();

        // The popover's own two leaves -- the "note-form" extra and the
        // "submit" button -- are the only tab stops while it's open (the
        // leaf's own id, same as a main-tree `"form"` leaf's tab stop is
        // keyed by its own leaf id rather than any one field inside it);
        // the main tree's own "go" button must not appear.
        let stops = driver.app().engine.tab_stops();
        assert!(
            stops
                .iter()
                .any(|(id, _)| *id == WidgetId::new("note-form")),
            "the popover's own form leaf should be a tab stop: {:?}",
            stops
        );
        let submit_rect = stops
            .iter()
            .find_map(|(id, rect)| (*id == WidgetId::new("submit")).then_some(*rect))
            .expect("the popover's own button should be a tab stop");
        assert!(
            !stops.iter().any(|(id, _)| *id == WidgetId::new("go")),
            "the main tree's own button must not be a tab stop while the \
             popover is open: {:?}",
            stops
        );

        // Typing lands in the already-focused "note" field, as a normal
        // `UiEvent::Form` event -- the same shape a main-tree "form" leaf
        // already emits.
        driver.dispatch(UiEvent::CharTyped('x'));
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::TextInputChanged { id, value })
                        if *id == WidgetId::new("note") && value == "x"
                )),
                "typing should emit a normal Form(TextInputChanged) event: {:?}",
                dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        // Clicking the "submit" button click-focuses it (a `FocusChanged`
        // ahead of the click, same convention `Self::handle` uses for the
        // main tree) and emits the generic `UiEvent::ButtonActivated` shape.
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(
                submit_rect.x + submit_rect.width * 0.5,
                submit_rect.y + submit_rect.height * 0.5,
            ),
            modifiers: Modifiers::default(),
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("submit")
                )),
                "clicking the button should click-focus it first: {:?}",
                dispatched
            );
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::ButtonActivated { widget } if *widget == WidgetId::new("submit")
                )),
                "clicking the button should emit the generic ButtonActivated event: {:?}",
                dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        // The click above left "submit" focused; Enter on it must activate
        // it too, the same as a main-tree button already does through
        // `InteractionEngine::dispatch_dyn_widget_key`.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::ButtonActivated { widget } if *widget == WidgetId::new("submit")
                )),
                "Enter on the focused popover button should emit the generic \
                 ButtonActivated event: {:?}",
                dispatched
            );
        }

        driver.app().sink.borrow_mut().dispatched.clear();

        // The second press of a quick pair reaches the button as the
        // `DoubleClick` it folded into, which a button with no double-click
        // meaning takes as one more press: exactly one more activation.
        driver.dispatch(UiEvent::DoubleClick {
            widget: None,
            button: quadraui::MouseButton::Left,
            position: Point::new(
                submit_rect.x + submit_rect.width * 0.5,
                submit_rect.y + submit_rect.height * 0.5,
            ),
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            let activations = dispatched
                .iter()
                .filter(|(ev, _)| matches!(ev, UiEvent::ButtonActivated { .. }))
                .count();
            assert_eq!(
                activations, 1,
                "a double-click on the popover button is one more press: {dispatched:?}"
            );
        }

        // Well outside the popover's own box (and the background button).
        let outside = {
            let (backend, _) = driver.parts_mut();
            let viewport = viewport_rect(backend);
            Point::new(viewport.width - 1.0, viewport.height - 1.0)
        };
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: outside,
            modifiers: Modifiers::default(),
        });

        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::PopoverDismissed(id) if *id == WidgetId::new("popover:layout")
                )),
                "an outside click dismissing a popover should report \
                 PopoverDismissed: {:?}",
                dispatched
            );
        }

        let (backend, app) = driver.parts_mut();
        assert!(
            backend.modal_stack_handle().borrow().top().is_none(),
            "an outside click must dismiss the popover, popping its \
             ModalStack entry"
        );
        assert!(
            !app.engine.tab_stops().is_empty(),
            "once the popover is gone, `tab_stops` should report the main \
             tree's own stops again"
        );
    }

    /// An Escape that nothing in a popover's own content subtree claims
    /// falls through to [`InteractionEngine::dispatch_overlays`]'s
    /// focusable-float trap, which dismisses it and reports
    /// [`UiEvent::PopoverDismissed`] — the one path a binding's app layer
    /// can hear a popover close on its own, since dismissal itself never
    /// routes through the content subtree's own events.
    #[test]
    fn escape_unclaimed_by_a_popovers_content_dismisses_it_and_reports_popover_dismissed() {
        use quadraui::{Anchor, Float, FloatMeasure, Key, NamedKey, Side};

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "label".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "button",
                widget: Rc::new(Button::new(WidgetId::new("label"), "Hi")),
            },
        });

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();

        let float = Float::new(
            WidgetId::new("popover:escape"),
            Anchor::new(Rect::new(2.0, 2.0, 1.0, 1.0), Side::Bottom),
        );
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .show_popover_layout(float, FloatMeasure::new(20.0, 4.0), content, backend);
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::PopoverDismissed(id) if *id == WidgetId::new("popover:escape")
                )),
                "Escape dismissing a popover should report PopoverDismissed: {:?}",
                dispatched
            );
        }
        let (backend, _) = driver.parts_mut();
        assert!(
            backend.modal_stack_handle().borrow().top().is_none(),
            "Escape must have popped the popover's own ModalStack entry"
        );
    }

    /// The same Escape trap, but for a plain chrome-only float (no
    /// content subtree — [`InteractionEngine::show_float`]): it still
    /// dismisses, but must not report [`UiEvent::PopoverDismissed`], since
    /// its content is host-painted, not this engine's, and the host
    /// already learns of the dismissal through its own normal event flow.
    #[test]
    fn escape_on_a_plain_chrome_only_float_dismisses_without_reporting_popover_dismissed() {
        use quadraui::{Anchor, Float, FloatMeasure, Key, NamedKey, Side};

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();

        let float = Float::new(
            WidgetId::new("float:chrome-only"),
            Anchor::new(Rect::new(2.0, 2.0, 1.0, 1.0), Side::Bottom),
        );
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .show_float(float, FloatMeasure::new(20.0, 4.0), backend);
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let (backend, app) = driver.parts_mut();
        assert!(
            backend.modal_stack_handle().borrow().top().is_none(),
            "Escape must still dismiss a plain float, popping its ModalStack entry"
        );
        assert!(
            !app.sink
                .borrow()
                .dispatched
                .iter()
                .any(|(ev, _)| matches!(ev, UiEvent::PopoverDismissed(_))),
            "a plain chrome-only float's Escape dismissal must not report \
             PopoverDismissed: {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// Acceptance coverage for [`InteractionEngine::open_layout_dialog`]:
    /// a modal dialog whose body hosts a `LayoutNode` subtree (a `"form"`
    /// leaf with a text input and a toggle, plus a `Button` leaf). Typing
    /// and toggling inside it emit the normal semantic events, Tab stays
    /// inside the modal (reaching the dialog's own buttons but never the
    /// main tree's), Escape resolves the dialog to its cancel button, and
    /// a window-lifecycle event still reaches the app while the modal is
    /// up.
    #[test]
    fn open_layout_dialog_with_nested_form_content_traps_tab_and_emits_normal_events() {
        use quadraui::{
            DialogButton, FieldKind, Form, FormEvent, FormField, Key, NamedKey, StyledText,
        };

        use super::DialogContentSize;

        fn field(id: &str, kind: FieldKind) -> FormField {
            FormField {
                id: WidgetId::new(id),
                label: StyledText::plain(id),
                kind,
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            }
        }

        let form = Form {
            id: WidgetId::new("form:dialog-layout"),
            fields: vec![
                field(
                    "name",
                    FieldKind::TextInput {
                        value: String::new(),
                        placeholder: String::new(),
                        cursor: Some(0),
                        selection_anchor: None,
                    },
                ),
                field("flag", FieldKind::Toggle { value: false }),
            ],
            focused_field: Some(WidgetId::new("name")),
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        };

        let content = LayoutNode::Column(LayoutContainer::new(
            vec![
                LayoutNode::Leaf(LayoutLeaf {
                    id: "prefs-form".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "form",
                        widget: Rc::new(form.clone()),
                    },
                }),
                LayoutNode::Leaf(LayoutLeaf {
                    id: "reset".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "button",
                        widget: Rc::new(Button::new(WidgetId::new("reset"), "Reset")),
                    },
                }),
            ],
            Spacing::default(),
        ));

        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:prefs"),
            title: StyledText::plain("Preferences"),
            body: Vec::new(),
            buttons: vec![
                DialogButton {
                    id: WidgetId::new("save"),
                    label: "Save".to_string(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new("cancel"),
                    label: "Cancel".to_string(),
                    is_default: false,
                    is_cancel: true,
                    tint: None,
                    spec: None,
                },
            ],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
            assert!(
                app.engine.layout_dialog_open(),
                "the dialog should report itself open"
            );
        }
        driver.render();

        // Tab stops: the subtree's own leaves plus the dialog's buttons,
        // and nothing from the main tree -- Tab can never leave the modal.
        let stops = driver.app().engine.tab_stops();
        for expected in ["prefs-form", "reset", "save", "cancel"] {
            assert!(
                stops.iter().any(|(id, _)| *id == WidgetId::new(expected)),
                "{expected} should be a tab stop while the dialog is open: {stops:?}"
            );
        }
        assert!(
            !stops.iter().any(|(id, _)| *id == WidgetId::new("go")),
            "the main tree's own button must not be a tab stop while the \
             dialog is open: {stops:?}"
        );

        // Typing lands in the already-focused "name" field.
        driver.dispatch(UiEvent::CharTyped('a'));
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::TextInputChanged { id, value })
                        if *id == WidgetId::new("name") && value == "a"
                )),
                "typing inside the dialog should emit a normal \
                 Form(TextInputChanged) event: {:?}",
                dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        // Toggling the "flag" switch, at the row the form's own layout
        // resolves it to inside the form leaf's own rect.
        let form_rect = stops
            .iter()
            .find_map(|(id, rect)| (*id == WidgetId::new("prefs-form")).then_some(*rect))
            .expect("the form leaf should be a tab stop");
        let flag_rect = {
            let (backend, _) = driver.parts_mut();
            let layout = quadraui::DrawsPrimitives::layout_primitive(backend, form_rect, &form);
            let row = layout
                .visible_field(&WidgetId::new("flag"))
                .expect("the toggle field should have a resolved row")
                .bounds;
            Rect::new(
                form_rect.x + row.x,
                form_rect.y + row.y,
                row.width,
                row.height,
            )
        };
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(
                flag_rect.x + flag_rect.width * 0.5,
                flag_rect.y + flag_rect.height * 0.5,
            ),
            modifiers: Modifiers::default(),
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::ToggleChanged { id, value: true })
                        if *id == WidgetId::new("flag")
                )),
                "toggling inside the dialog should emit a normal \
                 Form(ToggleChanged) event: {:?}",
                dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        // A window-lifecycle event still reaches the app while the modal
        // is up -- a modal traps *input*, not the window's own events.
        driver.dispatch(UiEvent::WindowResized {
            viewport: quadraui::Viewport::new(50.0, 20.0, 1.0),
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched
                    .iter()
                    .any(|(ev, _)| matches!(ev, UiEvent::WindowResized { .. })),
                "a WindowResized must still reach the app with a modal open: {:?}",
                dispatched
            );
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        // Escape resolves the dialog to its cancel button and closes it.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::MessageDialogResolved(id) if *id == WidgetId::new("cancel")
                )),
                "Escape should resolve the dialog to its cancel button: {:?}",
                dispatched
            );
        }
        let (backend, app) = driver.parts_mut();
        assert!(
            !app.engine.layout_dialog_open(),
            "resolving the dialog must close it"
        );
        assert!(
            backend.modal_stack_handle().borrow().top().is_none(),
            "closing the dialog must pop its ModalStack entry"
        );
    }

    /// A `TextDisplay` leaf in a `layout_dialog`'s content fills its own
    /// background from `Theme::surface_bg` — the same colour
    /// [`quadraui::primitives::dialog::Dialog`] already painted behind it
    /// — rather than `Theme::background`, the *page's* colour. Sampled
    /// through the cell the text itself painted into, so this catches a
    /// regression that only shows up behind a glyph (a plain rect-fill
    /// check over empty cells would pass even if the text's own fill
    /// disagreed with its background).
    #[test]
    fn text_display_in_a_layout_dialog_paints_the_dialog_surface_not_the_page_background() {
        use quadraui::{DialogButton, StyledText};

        use super::DialogContentSize;

        let theme = quadraui::Theme::default();
        assert_ne!(
            theme.surface_bg, theme.background,
            "the default theme's surface_bg and background must differ for \
             this test to tell them apart"
        );

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "detail".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "text_display",
                widget: Rc::new(TextDisplay {
                    id: WidgetId::new("detail"),
                    lines: vec![TextDisplayLine {
                        spans: vec![StyledSpan::plain("Detail line")],
                        decoration: Default::default(),
                        timestamp: None,
                    }],
                    scroll_offset: 0,
                    items_window: None,
                    auto_scroll: false,
                    max_lines: 0,
                    has_focus: false,
                    title: None,
                    show_scrollbar: false,
                }),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:info"),
            title: StyledText::plain("Info"),
            body: Vec::new(),
            buttons: vec![DialogButton {
                id: WidgetId::new("ok"),
                label: "OK".to_string(),
                is_default: true,
                is_cancel: true,
                tint: None,
                spec: None,
            }],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }
        driver.render();

        let (x, y) = driver
            .find("Detail line")
            .expect("the text_display leaf should paint inside the dialog");
        let bg = driver
            .style_at(x as u16, y as u16)
            .expect("style at the text's own cell")
            .bg;

        let surface_bg = quadraui::tui::ratatui_color(theme.surface_bg);
        let page_bg = quadraui::tui::ratatui_color(theme.background);
        assert_eq!(
            bg, surface_bg,
            "a TextDisplay inside layout_dialog content should fill its own \
             background from the dialog's surface colour, not the page's"
        );
        assert_ne!(
            bg, page_bg,
            "sanity check: the sampled cell must not merely coincide with \
             the page background"
        );
    }

    /// Enter dispatched right after [`InteractionEngine::open_layout_dialog`],
    /// with no render in between (`step_driver`'s own "events already
    /// queued" branch never renders before dispatching — see its doc),
    /// still resolves the dialog to its default button even though the
    /// content has nothing focusable (a `TextDisplay` with no scrollbar)
    /// and the dialog's own button row has never been painted, so
    /// `button_stops` is still empty and no keyboard focus has been seeded
    /// onto anything. [`LayoutContent::dispatch`]'s `KeyPressed` arm
    /// answers `None` (nothing focused at all), and the fallback below that
    /// (mirroring Escape's own cancel/default fallback) must still catch it
    /// rather than swallowing the key.
    #[test]
    fn enter_on_a_layout_dialog_with_no_focusable_content_resolves_the_default_button() {
        use quadraui::{DialogButton, Key, NamedKey, StyledText};

        use super::DialogContentSize;

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "message".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "text_display",
                widget: Rc::new(TextDisplay {
                    id: WidgetId::new("message"),
                    lines: vec![TextDisplayLine {
                        spans: vec![StyledSpan::plain("hi")],
                        decoration: Default::default(),
                        timestamp: None,
                    }],
                    scroll_offset: 0,
                    items_window: None,
                    auto_scroll: false,
                    max_lines: 0,
                    has_focus: false,
                    title: None,
                    show_scrollbar: false,
                }),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:confirm"),
            title: StyledText::plain("Close this window?"),
            body: Vec::new(),
            buttons: vec![
                DialogButton {
                    id: WidgetId::new("cancel"),
                    label: "Cancel".to_string(),
                    is_default: false,
                    is_cancel: true,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new("ok"),
                    label: "OK".to_string(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
            ],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }

        // No render between opening the dialog and this Enter: the
        // dialog's chrome has never been painted, so `button_stops` is
        // still empty and nothing has been focused yet.
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::MessageDialogResolved(id) if *id == WidgetId::new("ok")
                )),
                "Enter should resolve the dialog to its default button \
                 when the content has nothing focusable: {:?}",
                dispatched
            );
        }
        let (backend, app) = driver.parts_mut();
        assert!(
            !app.engine.layout_dialog_open(),
            "resolving the dialog on Enter must close it"
        );
        assert!(
            backend.modal_stack_handle().borrow().top().is_none(),
            "closing the dialog must pop its ModalStack entry"
        );
    }

    /// Enter dispatched after the dialog has been painted at least once —
    /// the case a real user always hits, since the dialog is on screen
    /// before anyone can press a key — still resolves to the default
    /// button even though the content has nothing focusable. Once painted,
    /// [`LayoutContent::render`] has already seeded keyboard focus onto one
    /// of the dialog's own buttons (`button_stops` is no longer empty), so
    /// this exercises [`LayoutContent::render`]'s `preferred_extra_stop`
    /// rather than [`dispatch_layout_dialog`]'s own unseeded-focus fallback
    /// the unpainted-dialog test above covers: the seed must land on "ok"
    /// (the default button), not "cancel" (`visible_buttons`' first entry),
    /// or the existing `on_button` check above the fallback would resolve
    /// Enter to cancel instead.
    #[test]
    fn enter_on_a_painted_layout_dialog_with_no_focusable_content_resolves_the_default_button() {
        use quadraui::{DialogButton, Key, NamedKey, StyledText};

        use super::DialogContentSize;

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "message".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "text_display",
                widget: Rc::new(TextDisplay {
                    id: WidgetId::new("message"),
                    lines: vec![TextDisplayLine {
                        spans: vec![StyledSpan::plain("hi")],
                        decoration: Default::default(),
                        timestamp: None,
                    }],
                    scroll_offset: 0,
                    items_window: None,
                    auto_scroll: false,
                    max_lines: 0,
                    has_focus: false,
                    title: None,
                    show_scrollbar: false,
                }),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:confirm"),
            title: StyledText::plain("Close this window?"),
            body: Vec::new(),
            buttons: vec![
                DialogButton {
                    id: WidgetId::new("cancel"),
                    label: "Cancel".to_string(),
                    is_default: false,
                    is_cancel: true,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new("ok"),
                    label: "OK".to_string(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
            ],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }

        // Render once with the dialog open, the way every real frame does
        // before a user's keystroke can reach it: this is what seeds
        // keyboard focus onto one of the dialog's own buttons.
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::MessageDialogResolved(id) if *id == WidgetId::new("ok")
                )),
                "Enter should resolve a painted dialog to its default \
                 button when the content has nothing focusable, not to \
                 whichever button the seeded focus happened to land on \
                 first: {:?}",
                dispatched
            );
        }
        let (backend, app) = driver.parts_mut();
        assert!(
            !app.engine.layout_dialog_open(),
            "resolving the dialog on Enter must close it"
        );
        assert!(
            backend.modal_stack_handle().borrow().top().is_none(),
            "closing the dialog must pop its ModalStack entry"
        );
    }

    /// When the content does have a focusable leaf that itself claims
    /// Enter — a single-line `TextField`, which commits on Enter rather
    /// than leaving it unclaimed — that leaf keeps getting it, exactly as
    /// before [`dispatch_layout_dialog`] grew an Enter fallback: the
    /// fallback only runs once [`LayoutContent::dispatch`] answers `None`,
    /// and a `TextField`'s own `Handled::Event(TextFieldAction::Committed)`
    /// never does. The dialog must not resolve and must stay open.
    #[test]
    fn enter_on_a_focused_text_field_in_layout_dialog_content_still_commits_the_field() {
        use quadraui::{DialogButton, FormEvent, Key, NamedKey, StyledText, TextField};

        use super::DialogContentSize;

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "note".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "text_field",
                widget: Rc::new(TextField::new(WidgetId::new("note"))),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:confirm"),
            title: StyledText::plain("Close this window?"),
            body: Vec::new(),
            buttons: vec![
                DialogButton {
                    id: WidgetId::new("cancel"),
                    label: "Cancel".to_string(),
                    is_default: false,
                    is_cancel: true,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new("ok"),
                    label: "OK".to_string(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
            ],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }

        // Paints the dialog, seeding focus onto the field — its own
        // focusable leaf always outranks the chrome's buttons.
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(ev, _)| matches!(
                    ev,
                    UiEvent::Form(_, FormEvent::TextInputCommitted { id, .. })
                        if *id == WidgetId::new("note")
                )),
                "Enter on a focused text field must still commit the field \
                 rather than resolve the dialog: {:?}",
                dispatched
            );
            assert!(
                !dispatched
                    .iter()
                    .any(|(ev, _)| matches!(ev, UiEvent::MessageDialogResolved(_))),
                "the dialog must not resolve while its content still \
                 claims Enter: {:?}",
                dispatched
            );
        }
        let (_backend, app) = driver.parts_mut();
        assert!(
            app.engine.layout_dialog_open(),
            "the dialog must stay open when its content claims Enter"
        );
    }

    /// Opening a layout dialog whose content is a `Form` with no
    /// `focused_field` of its own (a "New Connection"-style dialog) lands
    /// keyboard focus on the form's first field immediately — typing
    /// right after the dialog opens, with no click and no Tab in
    /// between, reaches that field directly.
    #[test]
    fn open_layout_dialog_focuses_its_forms_first_field_with_no_tab_or_click() {
        use quadraui::{DialogButton, FormEvent, StyledText};

        use super::DialogContentSize;

        let form = uncontrolled_text_form("prefs-form", &["name", "host"]);
        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "prefs-form".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "form",
                widget: Rc::new(form),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:new-connection"),
            title: StyledText::plain("New Connection"),
            body: Vec::new(),
            buttons: vec![DialogButton {
                id: WidgetId::new("save"),
                label: "Save".to_string(),
                is_default: true,
                is_cancel: false,
                tint: None,
                spec: None,
            }],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }
        driver.render();

        driver.dispatch(UiEvent::CharTyped('a'));
        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::TextInputChanged { id, value })
                    if *id == WidgetId::new("name") && value == "a"
            )),
            "typing right after the dialog opens, with no click or Tab, \
             should land in the form's first field: {:?}",
            dispatched
        );
    }

    /// Shift-Tab right after a layout dialog opens, with no click or real
    /// Tab in between: the seeded field focus
    /// ([`InteractionEngine::enter_dyn_widget_first_child`]) must have
    /// recorded the form's first field as its sub-target, so Shift-Tab
    /// recognises the field as the form's edge stop and leaves the form for
    /// the dialog's own buttons — not wrap inside the form onto its own
    /// last field, as it would if the sub-target were unknown.
    #[test]
    fn shift_tab_right_after_layout_dialog_opens_leaves_the_forms_first_field_for_the_dialogs_buttons(
    ) {
        use quadraui::{DialogButton, StyledText};

        use super::DialogContentSize;

        let form = uncontrolled_text_form("form", &["fa", "fb"]);
        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "form".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "form",
                widget: Rc::new(form),
            },
        });
        let button = |id: &str, is_default: bool, is_cancel: bool| DialogButton {
            id: WidgetId::new(id),
            label: id.to_string(),
            is_default,
            is_cancel,
            tint: None,
            spec: None,
        };
        let dialog = quadraui::Dialog {
            id: WidgetId::new("d"),
            title: StyledText::plain("Dialog"),
            body: Vec::new(),
            buttons: vec![button("cancel", false, true), button("ok", true, false)],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 80, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_layout_dialog(
                dialog,
                content,
                DialogContentSize {
                    width: Some(40.0),
                    height: Some(6.0),
                },
                backend,
            );
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            repeat: false,
        });
        driver.render();

        let focused = driver.backend().focus_tree().focused_id().copied();
        assert_eq!(
            focused,
            Some(WidgetId::new("ok")),
            "Shift-Tab right after the dialog opens must leave the form's \
             already-seeded first field for the dialog's last button, not \
             wrap inside the form: {focused:?}"
        );
    }

    /// Tab right after a layout dialog opens whose content is a `Form`
    /// with a single field (a Rename-style dialog): the seeded field
    /// focus must have recorded the field as the sub-target, so Tab
    /// recognises it as both the form's first and last stop and leaves
    /// the form for the dialog's button — not wrap back onto the same
    /// field, which is what an unrecorded sub-target does (the form's own
    /// focus-cycling wraps a single-field form back to index 0).
    #[test]
    fn tab_right_after_layout_dialog_opens_with_one_field_form_leaves_the_field_for_the_dialogs_button(
    ) {
        use quadraui::{DialogButton, StyledText};

        use super::DialogContentSize;

        let form = uncontrolled_text_form("form", &["only"]);
        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "form".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "form",
                widget: Rc::new(form),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("d"),
            title: StyledText::plain("Rename"),
            body: Vec::new(),
            buttons: vec![DialogButton {
                id: WidgetId::new("save"),
                label: "Save".to_string(),
                is_default: true,
                is_cancel: false,
                tint: None,
                spec: None,
            }],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 80, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        driver.render();

        let focused = driver.backend().focus_tree().focused_id().copied();
        assert_eq!(
            focused,
            Some(WidgetId::new("save")),
            "Tab right after the dialog opens must leave the one-field \
             form's already-seeded field for the dialog's button, not \
             wrap back onto the same field: {focused:?}"
        );
    }

    /// Tab inside a layout dialog's `Form` walks its fields, then leaves
    /// the form for the dialog's own buttons past the last field (and
    /// Shift-Tab past the first field), exactly as a main-tree form
    /// leaves for its next sibling — the modal scope's buttons count as
    /// stops after the form, so Tab never cycles inside it forever.
    #[test]
    fn tab_past_a_layout_dialog_forms_last_field_reaches_the_dialog_buttons() {
        use quadraui::{DialogButton, StyledText};

        use super::DialogContentSize;

        let mut form = uncontrolled_text_form("form", &["fa"]);
        form.fields.push(toggle_field("fb"));
        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "form".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "form",
                widget: Rc::new(form),
            },
        });
        let button = |id: &str, is_default: bool, is_cancel: bool| DialogButton {
            id: WidgetId::new(id),
            label: id.to_string(),
            is_default,
            is_cancel,
            tint: None,
            spec: None,
        };
        let dialog = quadraui::Dialog {
            id: WidgetId::new("d"),
            title: StyledText::plain("Dialog"),
            body: Vec::new(),
            buttons: vec![button("cancel", false, true), button("ok", true, false)],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 80, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_layout_dialog(
                dialog,
                content,
                DialogContentSize {
                    width: Some(40.0),
                    height: Some(6.0),
                },
                backend,
            );
        }
        driver.render();

        let press = |driver: &mut TuiDriver<MinimalLogic>, shift: bool| {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers {
                    shift,
                    ..Modifiers::default()
                },
                repeat: false,
            });
            driver.render();
            driver.backend().focus_tree().focused_id().copied()
        };

        let order: Vec<Option<WidgetId>> = (0..12).map(|_| press(&mut driver, false)).collect();
        let into_form = order
            .iter()
            .position(|id| *id == Some(WidgetId::new("form")))
            .unwrap_or_else(|| panic!("Tab never reached the form: {order:?}"));
        assert!(
            order[into_form..].contains(&Some(WidgetId::new("cancel"))),
            "Tab past the form's last field must reach the dialog's buttons: {order:?}"
        );
        assert!(
            !order.contains(&Some(WidgetId::new("go"))),
            "Tab must stay inside the modal: {order:?}"
        );

        // Shift-Tab from a button walks back into the form and out of it
        // past its first field, onto the buttons again.
        let back: Vec<Option<WidgetId>> = (0..12).map(|_| press(&mut driver, true)).collect();
        let into_form = back
            .iter()
            .position(|id| *id == Some(WidgetId::new("form")))
            .unwrap_or_else(|| panic!("Shift-Tab never reached the form: {back:?}"));
        assert!(
            back[into_form..]
                .iter()
                .any(|id| *id == Some(WidgetId::new("ok")) || *id == Some(WidgetId::new("cancel"))),
            "Shift-Tab past the form's first field must reach the dialog's buttons: {back:?}"
        );
    }

    /// Every Tab-driven cycle through a `layout_dialog` Form's two fields
    /// (`fa`, `fb`) visits both before reaching the dialog's buttons, not
    /// just the first: re-entry forgets the child the form last held (and
    /// `InteractionEngine::dyn_widget_focus_sub`'s record of it), so it
    /// never lands on the last field and escapes again immediately.
    #[test]
    fn every_tab_cycle_through_a_layout_dialog_forms_fields_visits_both() {
        use quadraui::{DialogButton, FormEvent, StyledText};

        use super::DialogContentSize;

        let mut form = uncontrolled_text_form("form", &["fa"]);
        form.fields.push(toggle_field("fb"));
        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "form".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "form",
                widget: Rc::new(form),
            },
        });
        let button = |id: &str, is_default: bool, is_cancel: bool| DialogButton {
            id: WidgetId::new(id),
            label: id.to_string(),
            is_default,
            is_cancel,
            tint: None,
            spec: None,
        };
        let dialog = quadraui::Dialog {
            id: WidgetId::new("d"),
            title: StyledText::plain("Dialog"),
            body: Vec::new(),
            buttons: vec![button("cancel", false, true), button("ok", true, false)],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 80, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_layout_dialog(
                dialog,
                content,
                DialogContentSize {
                    width: Some(40.0),
                    height: Some(6.0),
                },
                backend,
            );
        }
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        // Each complete cycle, starting right after the dialog's own
        // "cancel"/"ok" buttons, must dispatch a `Form(FocusChanged)` for
        // both "fa" and "fb" before the next Tab leaves the form again.
        // 16 Tabs cover several full cycles of the 4-stop order (form,
        // cancel, ok, plus the form's own internal fa->fb step) — enough
        // to catch a bug that only shows up from the *second* cycle on.
        let mut fields_per_cycle: Vec<Vec<WidgetId>> = vec![Vec::new()];
        for _ in 0..16 {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            driver.render();
            let app = driver.app();
            for (ev, _) in &app.sink.borrow().dispatched {
                if let UiEvent::Form(_, FormEvent::FocusChanged { id }) = ev {
                    fields_per_cycle.last_mut().unwrap().push(*id);
                }
                if matches!(ev, UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("cancel")) {
                    fields_per_cycle.push(Vec::new());
                }
            }
            app.sink.borrow_mut().dispatched.clear();
        }

        // Drop the leading (partial, pre-first-"cancel") and trailing
        // (partial, cut off by the loop's own end) cycles; only whole
        // ones in between are checked.
        let whole_cycles = &fields_per_cycle[1..fields_per_cycle.len() - 1];
        assert!(
            whole_cycles.len() >= 2,
            "the loop above should have completed at least two full cycles: {fields_per_cycle:?}"
        );
        for (i, fields) in whole_cycles.iter().enumerate() {
            assert_eq!(
                fields,
                &[WidgetId::new("fa"), WidgetId::new("fb")],
                "cycle {i} must visit both fields in order, same as the \
                 first cycle: {fields_per_cycle:?}"
            );
        }
    }

    /// The Shift-Tab mirror of the previous test: re-entering the form
    /// backward (from its "cancel" button) must land on its *last* field,
    /// "fb", the same way the very first Shift-Tab into an untouched form
    /// already does, not continue from wherever a forward Tab left it
    /// sitting the cycle before.
    #[test]
    fn shift_tab_re_entry_into_a_layout_dialog_forms_fields_lands_on_the_last_field() {
        use quadraui::{DialogButton, FormEvent, StyledText};

        use super::DialogContentSize;

        let mut form = uncontrolled_text_form("form", &["fa"]);
        form.fields.push(toggle_field("fb"));
        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "form".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "form",
                widget: Rc::new(form),
            },
        });
        let button = |id: &str, is_default: bool, is_cancel: bool| DialogButton {
            id: WidgetId::new(id),
            label: id.to_string(),
            is_default,
            is_cancel,
            tint: None,
            spec: None,
        };
        let dialog = quadraui::Dialog {
            id: WidgetId::new("d"),
            title: StyledText::plain("Dialog"),
            body: Vec::new(),
            buttons: vec![button("cancel", false, true), button("ok", true, false)],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 80, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_layout_dialog(
                dialog,
                content,
                DialogContentSize {
                    width: Some(40.0),
                    height: Some(6.0),
                },
                backend,
            );
        }
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        let press = |driver: &mut TuiDriver<MinimalLogic>, shift: bool| {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers {
                    shift,
                    ..Modifiers::default()
                },
                repeat: false,
            });
            driver.render();
        };

        // One priming Tab past the open-time seed (the very first Tab
        // after a layout dialog opens leaves its content for "cancel"
        // outright — a separate, pre-existing quirk this test isn't
        // about), then six more: cancel -> ok -> form (entering
        // forward, "fa") -> fb -> cancel (escaping "fb") -> ok -> form
        // (entering forward again, "fa"). The form's own last-held field
        // is now "fa" again — the *opposite* end from the one a correct
        // backward re-entry must land on below — so a stale continuity
        // bug (landing on whatever the form last held, rather than
        // resolving the new approach direction's own edge) would show up
        // here as "fa" instead of "fb".
        for _ in 0..7 {
            press(&mut driver, false);
        }
        driver.app().sink.borrow_mut().dispatched.clear();

        // Shift-Tab off "fa" (its own first-field boundary) and twice
        // more back through the buttons, re-entering the form from
        // "cancel" on the third: this must land on "fb", the *last*
        // field, by the form's own backward-entry boundary rule, not
        // "fa" (where the forward pass above left it).
        for _ in 0..3 {
            press(&mut driver, true);
        }
        let app = driver.app();
        assert!(
            app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("fb")
            )),
            "Shift-Tab back into the form from \"cancel\" must land on \
             its last field, \"fb\", not wherever the earlier forward \
             pass left it: {:?}",
            app.sink.borrow().dispatched
        );
        assert!(
            !app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("fa")
            )),
            "Shift-Tab back into the form must not report \"fa\" — the \
             field a stale continuity bug would land on instead: {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// A `layout_dialog` whose content is a two-field `Form` ("fa", a
    /// text field, then "fb", a toggle) and two buttons ("cancel",
    /// "ok") — the fixture the re-entry tests above and the controlled-
    /// `focused_field` variants below all share, already open and with
    /// the dialog's own open-time seed cleared from the sink.
    fn layout_dialog_two_field_form_driver(
        focused_field: Option<WidgetId>,
    ) -> TuiDriver<MinimalLogic> {
        use quadraui::{DialogButton, StyledText};

        use super::DialogContentSize;

        let mut form = uncontrolled_text_form("form", &["fa"]);
        form.fields.push(toggle_field("fb"));
        form.focused_field = focused_field;
        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "form".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "form",
                widget: Rc::new(form),
            },
        });
        let button = |id: &str, is_default: bool, is_cancel: bool| DialogButton {
            id: WidgetId::new(id),
            label: id.to_string(),
            is_default,
            is_cancel,
            tint: None,
            spec: None,
        };
        let dialog = quadraui::Dialog {
            id: WidgetId::new("d"),
            title: StyledText::plain("Dialog"),
            body: Vec::new(),
            buttons: vec![button("cancel", false, true), button("ok", true, false)],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 80, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_layout_dialog(
                dialog,
                content,
                DialogContentSize {
                    width: Some(40.0),
                    height: Some(6.0),
                },
                backend,
            );
        }
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();
        driver
    }

    /// The controlled-`focused_field` variant of
    /// `every_tab_cycle_through_a_layout_dialog_forms_fields_visits_both`:
    /// a host that pins `Form.focused_field` to "fa" and never echoes a
    /// new value back (the issue's "host pins `focusedField` and keeps
    /// sending it" case) must still see every forward re-entry visit
    /// "fa" before "fb" — `move_focus` stepping from the pinned field
    /// every time would otherwise skip "fa" on every later cycle.
    #[test]
    fn every_tab_cycle_through_a_pinned_focused_field_layout_dialog_form_still_visits_both() {
        use quadraui::FormEvent;

        let mut driver = layout_dialog_two_field_form_driver(Some(WidgetId::new("fa")));

        let mut fields_per_cycle: Vec<Vec<WidgetId>> = vec![Vec::new()];
        for _ in 0..16 {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            driver.render();
            let app = driver.app();
            for (ev, _) in &app.sink.borrow().dispatched {
                if let UiEvent::Form(_, FormEvent::FocusChanged { id }) = ev {
                    fields_per_cycle.last_mut().unwrap().push(*id);
                }
                if matches!(ev, UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("cancel")) {
                    fields_per_cycle.push(Vec::new());
                }
            }
            app.sink.borrow_mut().dispatched.clear();
        }

        let whole_cycles = &fields_per_cycle[1..fields_per_cycle.len() - 1];
        assert!(
            whole_cycles.len() >= 2,
            "the loop above should have completed at least two full cycles: {fields_per_cycle:?}"
        );
        for (i, fields) in whole_cycles.iter().enumerate() {
            assert_eq!(
                fields,
                &[WidgetId::new("fa"), WidgetId::new("fb")],
                "cycle {i} must visit both fields even with `focused_field` \
                 pinned to \"fa\" the whole time: {fields_per_cycle:?}"
            );
        }
    }

    /// The controlled-`focused_field`, mixed-direction variant the issue
    /// itself calls out: a host that echoes `Form::FocusChanged` into
    /// `focused_field` (so it still reads "fa", the field the dialog
    /// opened pinned to, since nothing inside the form has changed it
    /// yet) sees Shift-Tab escape the form backward for the dialog's
    /// "ok" button, then Tab forward back in. That re-entry must land on
    /// "fa" again, not step past it to "fb" as `move_focus` would
    /// against the still-pinned field.
    #[test]
    fn tab_re_entry_after_an_echoed_shift_tab_exit_still_lands_on_the_first_field() {
        use quadraui::FormEvent;

        let mut driver = layout_dialog_two_field_form_driver(Some(WidgetId::new("fa")));

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            repeat: false,
        });
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        driver.render();
        let app = driver.app();
        assert!(
            app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("fa")
            )),
            "Tab back into the form from \"ok\" must land on \"fa\" again, \
             not skip it because `focused_field` is still echoed back as \
             \"fa\": {:?}",
            app.sink.borrow().dispatched
        );
        assert!(
            !app.sink.borrow().dispatched.iter().any(|(ev, _)| matches!(
                ev,
                UiEvent::Form(_, FormEvent::FocusChanged { id }) if *id == WidgetId::new("fb")
            )),
            "Tab back into the form must not report \"fb\" directly: {:?}",
            app.sink.borrow().dispatched
        );
    }

    /// Opening a message dialog while a layout dialog is already open
    /// stacks it on top instead of replacing it: the two share
    /// [`Overlay::rank`] but [`InteractionEngine::push_overlay`]'s
    /// [`Overlay::same_kind`] check only ever replaces an entry of the
    /// exact same kind, so the layout dialog stays in the overlay stack
    /// (and its [`quadraui::ModalStack`] entry stays registered) —
    /// [`InteractionEngine::top_modal_dialog`] alone decides which of the
    /// two is active, and it's now the message dialog.
    #[test]
    fn opening_a_message_dialog_over_a_layout_dialog_stacks_above_it() {
        use quadraui::backend::{MessageDialogButton, MessageDialogOptions};
        use quadraui::{DialogButton, StyledText};

        use super::DialogContentSize;

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "apply".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "button",
                widget: Rc::new(Button::new(WidgetId::new("apply"), "Apply")),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:prefs"),
            title: StyledText::plain("Preferences"),
            body: Vec::new(),
            buttons: vec![DialogButton {
                id: WidgetId::new("close"),
                label: "Close".to_string(),
                is_default: true,
                is_cancel: true,
                tint: None,
                spec: None,
            }],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }
        driver.render();
        {
            let (backend, _) = driver.parts_mut();
            assert_eq!(
                backend.focus_tree().focused_id().copied(),
                Some(WidgetId::new("apply")),
                "opening the layout dialog should seed focus onto its own content"
            );
        }

        let opts = MessageDialogOptions {
            title: "Heads up".to_string(),
            body: "Something happened.".to_string(),
            buttons: vec![MessageDialogButton {
                id: WidgetId::new("ok"),
                label: "OK".to_string(),
                is_default: true,
                is_cancel: false,
                spec: None,
            }],
            severity: None,
        };
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_message_dialog(opts, backend);
        }

        let (backend, app) = driver.parts_mut();
        assert!(
            app.engine.layout_dialog_open(),
            "the layout dialog must stay open, stacked beneath the message dialog"
        );
        assert!(app.engine.dialog_open(), "the message dialog is now open");
        assert_eq!(
            backend.modal_stack_handle().borrow().top().map(|e| e.id),
            Some(WidgetId::new("message_dialog")),
            "the message dialog's own ModalStack entry is now topmost"
        );
        assert_eq!(
            backend.modal_stack_handle().borrow().len(),
            2,
            "the layout dialog's own ModalStack entry stays registered \
             beneath the message dialog's"
        );
    }

    /// The other half of the round trip
    /// [`opening_a_message_dialog_over_a_layout_dialog_stacks_above_it`]
    /// sets up: resolving the stacked message dialog pops only its own
    /// entry, leaving the layout dialog as [`InteractionEngine::top_modal_dialog`]
    /// again — it resumes painting, trapping Tab and re-seeding focus
    /// onto its own content exactly as it did before the message dialog
    /// opened over it.
    #[test]
    fn resolving_a_stacked_message_dialog_restores_the_layout_dialog_beneath_it() {
        use quadraui::backend::{MessageDialogButton, MessageDialogOptions};
        use quadraui::{DialogButton, Key, NamedKey, StyledText};

        use super::DialogContentSize;

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "apply".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "button",
                widget: Rc::new(Button::new(WidgetId::new("apply"), "Apply")),
            },
        });
        let dialog = quadraui::Dialog {
            id: WidgetId::new("dialog:prefs"),
            title: StyledText::plain("Preferences"),
            body: Vec::new(),
            buttons: vec![DialogButton {
                id: WidgetId::new("close"),
                label: "Close".to_string(),
                is_default: true,
                is_cancel: true,
                tint: None,
                spec: None,
            }],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: None,
        };

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 24);
        driver.render();
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .open_layout_dialog(dialog, content, DialogContentSize::default(), backend);
        }
        driver.render();

        let opts = MessageDialogOptions {
            title: "Heads up".to_string(),
            body: "Something happened.".to_string(),
            buttons: vec![MessageDialogButton {
                id: WidgetId::new("ok"),
                label: "OK".to_string(),
                is_default: true,
                is_cancel: false,
                spec: None,
            }],
            severity: None,
        };
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_message_dialog(opts, backend);
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        {
            let (backend, app) = driver.parts_mut();
            assert!(
                !app.engine.dialog_open(),
                "resolving the message dialog must close it"
            );
            assert!(
                app.engine.layout_dialog_open(),
                "the layout dialog underneath must still be open"
            );
            assert_eq!(
                backend.modal_stack_handle().borrow().top().map(|e| e.id),
                Some(WidgetId::new("dialog:prefs")),
                "the layout dialog's own ModalStack entry is topmost again"
            );
        }

        driver.render();
        let (backend, _) = driver.parts_mut();
        assert_eq!(
            backend.focus_tree().focused_id().copied(),
            Some(WidgetId::new("apply")),
            "the layout dialog must re-seed focus onto its own content now \
             that it's active again"
        );
    }

    /// Opening a message dialog while a context-menu popup is already
    /// open closes the popup: paint order puts the dialog on top
    /// (a dialog's [`Overlay::rank`] is higher than
    /// [`Overlay::ContextMenu`]'s), and [`InteractionEngine::handle`]
    /// checks the dialog first, so a popup left open underneath would be
    /// unreachable input it still held precedence over.
    #[test]
    fn open_message_dialog_closes_an_open_context_menu_popup() {
        use quadraui::backend::{MessageDialogButton, MessageDialogOptions};
        use quadraui::{ContextMenuItem, Key, NamedKey};

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);

        {
            let (backend, app) = driver.parts_mut();
            let items = vec![ContextMenuItem {
                id: Some(WidgetId::new("copy")),
                label: quadraui::types::StyledText::plain("Copy"),
                ..Default::default()
            }];
            app.engine
                .open_context_menu(items, Point::new(1.0, 1.0), backend);
            assert!(
                app.engine.context_menu_open(),
                "the popup must be open before the dialog opens"
            );
        }

        let opts = MessageDialogOptions {
            title: "Heads up".to_string(),
            body: "Something happened.".to_string(),
            buttons: vec![MessageDialogButton {
                id: WidgetId::new("ok"),
                label: "OK".to_string(),
                is_default: true,
                is_cancel: false,
                spec: None,
            }],
            severity: None,
        };
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_message_dialog(opts, backend);
            assert!(
                !app.engine.context_menu_open(),
                "opening the dialog must close the popup painted underneath it"
            );
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert_eq!(
            dispatched.len(),
            1,
            "Enter must resolve the dialog, not reach the already-closed popup: {:?}",
            dispatched
        );
        assert!(
            matches!(
                dispatched[0].0,
                UiEvent::MessageDialogResolved(id) if id == WidgetId::new("ok")
            ),
            "expected MessageDialogResolved(ok), not a context-menu event: {:?}",
            dispatched[0]
        );
    }

    /// A `ContextMenuItem::submenu` opened via [`InteractionEngine::open_context_menu`]
    /// — the entry point every binding's own `show_context_menu` routes
    /// through — opens by Right arrow and reports the activated nested
    /// leaf's own `WidgetId` regardless of nesting depth, exercised
    /// end-to-end through [`TuiDriver`] exactly as a Python/Node caller's
    /// `KeyPressed` events would arrive.
    #[test]
    fn open_context_menu_right_arrow_opens_submenu_and_enter_activates_nested_item() {
        use quadraui::ContextMenuItem;

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);

        {
            let (backend, app) = driver.parts_mut();
            let items = vec![ContextMenuItem {
                id: Some(WidgetId::new("view")),
                label: quadraui::types::StyledText::plain("View"),
                submenu: Some(vec![ContextMenuItem {
                    id: Some(WidgetId::new("toggle_sidebar")),
                    label: quadraui::types::StyledText::plain("Toggle Sidebar"),
                    ..Default::default()
                }]),
                ..Default::default()
            }];
            app.engine
                .open_context_menu(items, Point::new(1.0, 1.0), backend);
            assert!(app.engine.context_menu_open());
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Right),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        assert!(
            driver.app().engine.context_menu_open(),
            "opening the submenu must not close the popup"
        );
        assert!(
            driver.app().sink.borrow().dispatched.is_empty(),
            "pure navigation dispatches nothing to the app's own handler"
        );

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        assert!(!driver.app().engine.context_menu_open());
        let dispatched = &driver.app().sink.borrow().dispatched;
        assert_eq!(
            dispatched.len(),
            1,
            "expected one activation: {:?}",
            dispatched
        );
        assert_eq!(
            dispatched[0].0,
            UiEvent::ContextMenuItemActivated(WidgetId::new("toggle_sidebar")),
            "activation must report the nested leaf's own id: {:?}",
            dispatched[0]
        );
    }

    /// The overlay stack orders by [`Overlay::rank`], not by push order:
    /// completions outranks a rich-text popup, so opening completions
    /// FIRST and the popup SECOND must still leave completions on top —
    /// it, not the popup opened more recently, claims the next Escape.
    #[test]
    fn overlay_stack_orders_by_fixed_rank_not_push_order() {
        use quadraui::{Completions, RichTextPopup};

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);

        let (_backend, app) = driver.parts_mut();
        app.engine.show_completions(
            Completions {
                id: WidgetId::new("completions"),
                ..Default::default()
            },
            Point::new(2.0, 2.0),
        );
        app.engine.show_rich_text_popup(
            RichTextPopup {
                id: WidgetId::new("popup"),
                lines: vec![],
                line_text: vec![],
                line_scales: vec![],
                scroll_top: 0,
                max_visible_rows: 10,
                has_focus: false,
                selection: None,
                links: vec![],
                focused_link: None,
                placement: Default::default(),
                padding: 1.0,
                fg: None,
                bg: None,
                font_role: Default::default(),
            },
            Point::new(2.0, 2.0),
        );

        driver.render();
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let (_backend, app) = driver.parts_mut();
        assert!(
            !app.engine.dismiss_completions(),
            "Escape must already have closed completions — the higher-\
             ranked overlay, even though it was opened before the popup"
        );
        assert!(
            app.engine.dismiss_rich_text_popup(),
            "the lower-ranked rich-text popup must still be open — Escape \
             only ever closes the topmost overlay"
        );
    }

    /// A confirm opened over a form dialog takes every key while the form
    /// stays open beneath it, and answering the confirm hands input back.
    #[test]
    fn a_confirm_over_a_form_dialog_blocks_it_until_answered() {
        use quadraui::backend::{MessageDialogButton, MessageDialogOptions};
        use quadraui::{DialogButton, FormDialog};

        let form = FormDialog::new(WidgetId::new("prefs"), "Preferences").with_buttons(vec![
            DialogButton {
                id: WidgetId::new("form-close"),
                label: "Close".into(),
                is_default: true,
                is_cancel: true,
                tint: None,
                spec: None,
            },
        ]);
        let mut driver = overlay_driver();
        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_form_dialog(form, backend);
            app.engine.open_message_dialog(
                MessageDialogOptions {
                    title: "Discard?".to_string(),
                    body: "Unsaved edits.".to_string(),
                    buttons: vec![MessageDialogButton {
                        id: WidgetId::new("yes"),
                        label: "Yes".to_string(),
                        is_default: true,
                        is_cancel: true,
                        spec: None,
                    }],
                    severity: None,
                },
                backend,
            );
        }
        driver.render();
        assert!(driver.screen_contains("Discard?"));
        assert!(!driver.screen_contains("Preferences"));

        let resolved = |driver: &TuiDriver<MinimalLogic>| -> Vec<WidgetId> {
            let sink = driver.app().sink.borrow();
            sink.dispatched
                .iter()
                .filter_map(|(ev, _)| match ev {
                    UiEvent::MessageDialogResolved(id) => Some(*id),
                    _ => None,
                })
                .collect()
        };
        let escape = UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        };
        driver.dispatch(escape.clone());
        driver.render();
        assert_eq!(resolved(&driver), vec![WidgetId::new("yes")]);
        assert!(driver.app().engine.form_dialog_open());
        assert!(driver.screen_contains("Preferences"));

        driver.dispatch(escape);
        assert_eq!(
            resolved(&driver),
            vec![WidgetId::new("yes"), WidgetId::new("form-close")]
        );
        assert!(!driver.app().engine.form_dialog_open());
    }

    /// A context menu outranks a content-bearing popover ([`Overlay::rank`]
    /// puts [`Overlay::ContextMenu`] above [`Overlay::Float`]): opening one
    /// over an already-open popover must still let the next Escape close
    /// the menu first, leaving the popover open underneath — paint order
    /// and hit-test precedence agree, and neither depends on which of the
    /// two opened first.
    #[test]
    fn context_menu_outranks_an_open_popover_regardless_of_open_order() {
        use quadraui::{Anchor, ContextMenuItem, Float, FloatMeasure, Side};

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        driver.render();

        let content = LayoutNode::Leaf(LayoutLeaf {
            id: "row".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "button",
                widget: Rc::new(Button::new(WidgetId::new("row"), "Row")),
            },
        });
        let float = Float::new(
            WidgetId::new("popover:list"),
            Anchor::new(
                Rect {
                    x: 2.0,
                    y: 2.0,
                    width: 10.0,
                    height: 1.0,
                },
                Side::Bottom,
            ),
        );
        {
            let (backend, app) = driver.parts_mut();
            app.engine
                .show_popover_layout(float, FloatMeasure::new(20.0, 5.0), content, backend);
        }
        driver.render();

        {
            let (backend, app) = driver.parts_mut();
            let items = vec![ContextMenuItem {
                id: Some(WidgetId::new("copy")),
                label: quadraui::types::StyledText::plain("Copy"),
                ..Default::default()
            }];
            app.engine
                .open_context_menu(items, Point::new(1.0, 1.0), backend);
            assert!(
                app.engine.context_menu_open(),
                "the menu must be open before the next Escape"
            );
        }
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let (_backend, app) = driver.parts_mut();
        assert!(
            !app.engine.context_menu_open(),
            "Escape must close the higher-ranked context menu, opened \
             after the popover, before the popover ever sees it"
        );
        assert!(
            app.engine.layout_popover().is_some(),
            "the popover beneath must survive the menu's Escape"
        );
    }

    fn overlay_driver() -> TuiDriver<MinimalLogic> {
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        TuiDriver::new(logic, 40, 20)
    }

    fn overlay_events(driver: &TuiDriver<MinimalLogic>) -> Vec<UiEvent> {
        driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .map(|(event, _)| event.clone())
            .collect()
    }

    fn two_completions() -> quadraui::Completions {
        serde_json::from_value(serde_json::json!({
            "id": "completions",
            "selected_idx": 0,
            "items": [
                {"label": {"spans": [{"text": "map", "fg": null, "bg": null}]}},
                {"label": {"spans": [{"text": "filter", "fg": null, "bg": null}]}},
            ],
        }))
        .expect("completions decode")
    }

    /// A press on a completion row goes through `Completions`' own
    /// `Interactive::handle`: it moves the highlight (written back onto
    /// the overlay the host owns) without taking focus from whatever the
    /// popup floats over, and only a double-click accepts.
    #[test]
    fn a_completions_overlay_routes_presses_through_its_own_handle() {
        let mut driver = overlay_driver();
        let (_backend, app) = driver.parts_mut();
        app.engine
            .show_completions(two_completions(), Point::new(2.0, 2.0));
        driver.render();

        let (x, y) = driver.find("filter").expect("the second item paints");
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
            modifiers: Modifiers::default(),
        });
        let id = WidgetId::new("completions");
        assert_eq!(
            overlay_events(&driver),
            vec![UiEvent::List(
                id,
                quadraui::ListViewEvent::SelectionChanged { idx: 1 }
            )]
        );
        assert_eq!(
            driver
                .app()
                .engine
                .find_completions()
                .map(|(c, _)| c.selected_idx),
            Some(1)
        );

        driver.dispatch(UiEvent::DoubleClick {
            widget: None,
            button: quadraui::MouseButton::Left,
            position: Point::new(x, y),
        });
        assert_eq!(
            overlay_events(&driver).last(),
            Some(&UiEvent::CompletionItemActivated(id, 1))
        );
        assert!(driver.app().engine.find_completions().is_none());
    }

    /// A wheel notch over an overflowing rich-text popup scrolls the popup
    /// through its own `Interactive::handle` (reported as
    /// `ScrollOffsetChanged` and written back onto the overlay) instead of
    /// falling through to whatever is painted behind it.
    #[test]
    fn a_wheel_over_a_rich_text_popup_scrolls_the_popup() {
        let lines: Vec<quadraui::StyledText> = (0..12)
            .map(|i| {
                serde_json::from_value(serde_json::json!({
                    "spans": [{"text": format!("line {i}"), "fg": null, "bg": null}]
                }))
                .expect("line decodes")
            })
            .collect();
        let popup = quadraui::RichTextPopup {
            id: WidgetId::new("popup"),
            line_text: (0..12).map(|i| format!("line {i}")).collect(),
            lines,
            line_scales: vec![],
            scroll_top: 0,
            max_visible_rows: 3,
            has_focus: false,
            selection: None,
            links: vec![],
            focused_link: None,
            placement: Default::default(),
            padding: 1.0,
            fg: None,
            bg: None,
            font_role: Default::default(),
        };
        let mut driver = overlay_driver();
        let (_backend, app) = driver.parts_mut();
        app.engine.show_rich_text_popup(popup, Point::new(2.0, 2.0));
        driver.render();

        let (x, y) = driver.find("line 1").expect("the popup body paints");
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: quadraui::ScrollDelta { x: 0.0, y: -1.0 },
            position: Point::new(x, y),
        });
        let scrolled: Vec<UiEvent> = overlay_events(&driver)
            .into_iter()
            .filter(|e| matches!(e, UiEvent::ScrollOffsetChanged { .. }))
            .collect();
        assert_eq!(scrolled.len(), 1, "{:?}", overlay_events(&driver));
        let UiEvent::ScrollOffsetChanged { widget, new_offset } = scrolled[0] else {
            unreachable!()
        };
        assert_eq!(widget, WidgetId::new("popup"));
        assert!(new_offset > 0);
        assert_eq!(
            driver
                .app()
                .engine
                .find_rich_text_popup()
                .map(|(p, _)| p.scroll_top),
            Some(new_offset)
        );
    }

    fn short_rich_text_popup() -> quadraui::RichTextPopup {
        quadraui::RichTextPopup {
            id: WidgetId::new("popup"),
            line_text: vec!["short note".to_string()],
            lines: vec![serde_json::from_value(serde_json::json!({
                "spans": [{"text": "short note", "fg": null, "bg": null}]
            }))
            .expect("line decodes")],
            line_scales: vec![],
            scroll_top: 0,
            max_visible_rows: 3,
            has_focus: false,
            selection: None,
            links: vec![],
            focused_link: None,
            placement: Default::default(),
            padding: 1.0,
            fg: None,
            bg: None,
            font_role: Default::default(),
        }
    }

    /// A double-click or a wheel notch on a rich-text popup's body — which
    /// the popup itself ignores — is still swallowed by the popup, never
    /// reaching the app or whatever is painted beneath it.
    #[test]
    fn input_the_rich_text_popup_ignores_still_never_clicks_through_it() {
        let mut driver = overlay_driver();
        let (_backend, app) = driver.parts_mut();
        app.engine
            .show_rich_text_popup(short_rich_text_popup(), Point::new(2.0, 2.0));
        driver.render();
        let (x, y) = driver.find("short note").expect("the popup body paints");

        driver.dispatch(UiEvent::DoubleClick {
            widget: None,
            button: quadraui::MouseButton::Left,
            position: Point::new(x, y),
        });
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: quadraui::ScrollDelta { x: 0.0, y: -1.0 },
            position: Point::new(x, y),
        });

        assert_eq!(overlay_events(&driver), Vec::<UiEvent>::new());
        assert!(
            driver.app().engine.find_rich_text_popup().is_some(),
            "a press on the popup itself keeps it open"
        );
    }

    /// The same for a completions list: a wheel notch over a list too
    /// short to scroll is swallowed rather than scrolling the content
    /// behind it.
    #[test]
    fn a_wheel_notch_on_a_completions_list_never_scrolls_what_is_beneath_it() {
        let mut driver = overlay_driver();
        let (_backend, app) = driver.parts_mut();
        app.engine
            .show_completions(two_completions(), Point::new(2.0, 2.0));
        driver.render();
        let (x, y) = driver.find("filter").expect("the second item paints");

        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: quadraui::ScrollDelta { x: 0.0, y: -1.0 },
            position: Point::new(x, y),
        });

        assert!(
            !overlay_events(&driver)
                .iter()
                .any(|e| matches!(e, UiEvent::Scroll { .. })),
            "{:?}",
            overlay_events(&driver)
        );
        assert!(driver.app().engine.find_completions().is_some());
    }

    /// A generic widget leaf's interaction state lives in the engine's own
    /// widget-state store, which a third binding reads through
    /// [`InteractionEngine::with_widget_states`]; the host-resolved
    /// container values stay in [`InteractionEngine::widget_state`].
    #[test]
    fn generic_widget_state_lives_in_the_engines_widget_state_store() {
        let mut driver = overlay_driver();
        driver.render();
        let (x, y) = driver.find("Go").expect("the button paints");
        driver.click(x, y);
        let engine = &driver.app().engine;
        let id = WidgetId::new("go");
        assert!(
            engine.with_widget_states(|states| states.contains(&id)),
            "the clicked button's own state is in the engine's store"
        );
        assert!(!engine.widget_state().borrow().contains(&id));
    }

    /// Dismissing one overlay by id, through the shared stack, leaves
    /// every other entry untouched — another toast with a different id,
    /// and a different overlay kind (`Dialog`) entirely.
    #[test]
    fn dismiss_overlay_by_id_removes_only_the_matching_entry() {
        use quadraui::backend::MessageDialogOptions;

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);

        let new_toast = |id: &str, title: &str| quadraui::Toast {
            id: WidgetId::new(id),
            title: title.to_string(),
            body: String::new(),
            severity: quadraui::ToastSeverity::Info,
            actions: Vec::new(),
            accent: None,
        };

        {
            let (backend, app) = driver.parts_mut();
            app.engine.open_message_dialog(
                MessageDialogOptions {
                    title: "Heads up".to_string(),
                    body: "Something happened.".to_string(),
                    buttons: Vec::new(),
                    severity: None,
                },
                backend,
            );
            app.engine
                .show_toast(new_toast("a", "A"), quadraui::ToastCorner::BottomRight);
            app.engine
                .show_toast(new_toast("b", "B"), quadraui::ToastCorner::BottomRight);
        }

        let (_backend, app) = driver.parts_mut();
        assert!(
            app.engine.dismiss_toast(WidgetId::new("a")),
            "toast \"a\" was showing"
        );
        assert!(
            !app.engine.dismiss_toast(WidgetId::new("a")),
            "toast \"a\" is already gone"
        );
        assert!(
            app.engine.dialog_open(),
            "the dialog, a different overlay kind sharing the same stack, \
             must be untouched by removing toast \"a\""
        );
        assert!(
            app.engine.dismiss_toast(WidgetId::new("b")),
            "toast \"b\", pushed after \"a\" onto the same shared stack, \
             must be untouched by removing \"a\" by id"
        );
    }

    /// Escape closes only the topmost overlay, one at a time — pressing
    /// it a second time then closes the one underneath, never both at
    /// once.
    #[test]
    fn escape_closes_only_the_top_overlay() {
        use quadraui::RichTextPopup;

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);

        let (_backend, app) = driver.parts_mut();
        // Rich-text popup opened first (lower `Overlay::rank`), completions
        // opened second (higher rank) — completions ends up on top in
        // push order too, so this also covers the common case alongside
        // `overlay_stack_orders_by_fixed_rank_not_push_order`'s reversed one.
        app.engine.show_rich_text_popup(
            RichTextPopup {
                id: WidgetId::new("popup"),
                lines: vec![],
                line_text: vec![],
                line_scales: vec![],
                scroll_top: 0,
                max_visible_rows: 10,
                has_focus: false,
                selection: None,
                links: vec![],
                focused_link: None,
                placement: Default::default(),
                padding: 1.0,
                fg: None,
                bg: None,
                font_role: Default::default(),
            },
            Point::new(2.0, 2.0),
        );
        app.engine.show_completions(
            quadraui::Completions {
                id: WidgetId::new("completions"),
                ..Default::default()
            },
            Point::new(2.0, 2.0),
        );

        driver.render();

        let escape = || UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        };

        driver.dispatch(escape());
        let (_backend, app) = driver.parts_mut();
        assert!(
            !app.engine.dismiss_completions(),
            "the first Escape must close only the topmost overlay \
             (completions)"
        );
        assert!(
            app.engine.dismiss_rich_text_popup(),
            "the rich-text popup underneath must still be open after just \
             one Escape"
        );

        // Re-open the popup to repeat with a fresh stack and confirm the
        // SECOND Escape (nothing left above it) now closes it too.
        app.engine.show_rich_text_popup(
            RichTextPopup {
                id: WidgetId::new("popup"),
                lines: vec![],
                line_text: vec![],
                line_scales: vec![],
                scroll_top: 0,
                max_visible_rows: 10,
                has_focus: false,
                selection: None,
                links: vec![],
                focused_link: None,
                placement: Default::default(),
                padding: 1.0,
                fg: None,
                bg: None,
                font_role: Default::default(),
            },
            Point::new(2.0, 2.0),
        );
        driver.render();
        driver.dispatch(escape());
        let (_backend, app) = driver.parts_mut();
        assert!(
            !app.engine.dismiss_rich_text_popup(),
            "with nothing left above it, Escape must close the popup too"
        );
    }

    /// A minimal [`AppLogic`] painting a single `DataTable`, for the
    /// header-click/divider-drag/keyboard-nav coverage below — mirrors
    /// [`MinimalLogic`], swapping the button band for a data-table one.
    struct DataTableLogic {
        data_table: DataTable,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for DataTableLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            draw_bands(
                backend,
                &{
                    let mut w: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
                    w.insert(
                        "data_table".to_string(),
                        Rc::new(self.data_table.clone()) as Rc<dyn DynWidget>,
                    );
                    w
                },
                &mut hits,
            );
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Same table as [`data_table_driver`], with `bordered` threaded through —
    /// used by the drag tests that must confirm a resize tracks the pointer
    /// identically whether or not the focus-ring inset is reserved.
    fn bordered_data_table_driver(
        selected_idx: Option<usize>,
        bordered: bool,
    ) -> TuiDriver<DataTableLogic> {
        use quadraui::{Column, ColumnWidth, DataRow, StyledText};

        let data_table = DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("table"),
            columns: vec![
                Column {
                    detail: None,
                    title: "Name".to_string(),
                    width: ColumnWidth::FixedCells(8.0),
                    align: Default::default(),
                },
                Column {
                    detail: None,
                    title: "Age".to_string(),
                    width: ColumnWidth::FixedCells(8.0),
                    align: Default::default(),
                },
            ],
            rows: vec![
                DataRow {
                    cells: vec![StyledText::plain("Alice"), StyledText::plain("30")],
                    decoration: Default::default(),
                },
                DataRow {
                    cells: vec![StyledText::plain("Bob"), StyledText::plain("40")],
                    decoration: Default::default(),
                },
                DataRow {
                    cells: vec![StyledText::plain("Cleo"), StyledText::plain("50")],
                    decoration: Default::default(),
                },
            ],
            selected_idx,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: vec![],
            footer: None,
            bordered,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        };
        let logic = DataTableLogic {
            data_table,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        TuiDriver::new(logic, 24, 8)
    }

    /// Down-arrow navigation on a focused `DataTable` must move the row
    /// selection by one (`DataTableEvent::RowSelected`), not fall through
    /// as a widget-less raw `UiEvent::KeyPressed` the handler has no way to
    /// route back to the table that actually has focus.
    #[test]
    fn down_arrow_on_a_focused_data_table_selects_the_next_row() {
        use quadraui::{DataTableEvent, Key, NamedKey};

        let mut driver = data_table_driver(Some(0));
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            assert!(
                backend.set_focus(Some(WidgetId::new("table"))),
                "the data table is a tab stop and must accept focus"
            );
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Down),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::DataTable(id, DataTableEvent::RowSelected { idx: 1 })
                    if *id == WidgetId::new("table")
            )),
            "expected RowSelected {{ idx: 1 }}: {:?}",
            dispatched
        );
    }

    /// Enter on a focused `DataTable` with a selected row must activate
    /// that row (`DataTableEvent::RowActivated`) — the keyboard equivalent
    /// of a pointer double-click, so an app wired to `RowActivated` for
    /// "open" also works from the keyboard, not just a mouse.
    #[test]
    fn enter_on_a_focused_data_table_activates_the_selected_row() {
        use quadraui::{DataTableEvent, Key, NamedKey};

        let mut driver = data_table_driver(Some(0));
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            assert!(
                backend.set_focus(Some(WidgetId::new("table"))),
                "the data table is a tab stop and must accept focus"
            );
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::DataTable(id, DataTableEvent::RowActivated { idx: 0 })
                    if *id == WidgetId::new("table")
            )),
            "expected RowActivated {{ idx: 0 }}: {:?}",
            dispatched
        );
    }

    /// Enter on a focused `DataTable` with nothing selected must be a
    /// no-op — there is no row to activate, so it must not fall through
    /// to a raw `UiEvent::KeyPressed` the handler has no table to route
    /// it back to, and must not activate row 0 by default the way
    /// Up/Down's `RowSelected` navigation does.
    #[test]
    fn enter_on_a_focused_data_table_with_no_selection_is_a_no_op() {
        use quadraui::{DataTableEvent, Key, NamedKey};

        let mut driver = data_table_driver(None);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            assert!(
                backend.set_focus(Some(WidgetId::new("table"))),
                "the data table is a tab stop and must accept focus"
            );
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            !dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::DataTable(_, DataTableEvent::RowActivated { .. })
            )),
            "no selection means no row to activate: {:?}",
            dispatched
        );
    }

    /// The `UiEvent::DataTable` a binding's sink receives for the inline
    /// cell-edit lifecycle serializes to the same `{"DataTable": [id,
    /// {<variant>: {...}}]}` wire shape
    /// [`icon_grid_events_reach_the_sink_in_their_wire_shape`] pins for
    /// `IconGrid` — the shape the Python and Node event sinks decode F2 ->
    /// type -> Enter through, with no reinterpretation by either
    /// binding's own glue. Mirrors [`cell_grid_typed_edit_commits_on_enter`]'s
    /// own F2/type/Enter sequence for `DataTable`'s request/seed split
    /// (see [`DataTableEvent::CellEditRequested`]'s own doc): the host
    /// answers `CellEditRequested` by seeding [`DataTableLogic::data_table`]'s
    /// `editing` directly, the way a real host does.
    #[test]
    fn data_table_edit_events_reach_the_sink_in_their_wire_shape() {
        use quadraui::primitives::cell_grid::CellEditState;
        use quadraui::{DataTableEvent, NamedKey};

        let mut driver = data_table_driver(None);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            assert!(
                backend.set_focus(Some(WidgetId::new("table"))),
                "the data table is a tab stop and must accept focus"
            );
        }
        // Row 0, column 0 — selects the row and moves the keyboard column
        // cursor there, the precondition F2 needs to resolve a `(row, col)`.
        driver.click(2.0, 1.0);

        driver.press_named(NamedKey::F(2));
        {
            let sink = driver.app().sink.borrow();
            let event = sink
                .dispatched
                .iter()
                .map(|(event, _)| event)
                .find(|event| {
                    matches!(
                        event,
                        UiEvent::DataTable(_, DataTableEvent::CellEditRequested { .. })
                    )
                })
                .expect("F2 at the keyboard cursor reports CellEditRequested");
            assert_eq!(
                serde_json::to_value(event).expect("UiEvent serializes"),
                serde_json::json!({"DataTable": ["table", {"CellEditRequested": {"row": 0, "col": 0}}]})
            );
        }

        driver.app_mut().data_table.editing = Some(Box::new(CellEditState {
            text: "Alice".to_string(),
            cursor: 0,
            selection_anchor: None,
            placeholder: None,
        }));
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.type_char('X');
        {
            let sink = driver.app().sink.borrow();
            let event = sink
                .dispatched
                .iter()
                .map(|(event, _)| event)
                .find(|event| {
                    matches!(
                        event,
                        UiEvent::DataTable(_, DataTableEvent::CellEditChanged { .. })
                    )
                })
                .expect("typing while editing reports CellEditChanged");
            assert_eq!(
                serde_json::to_value(event).expect("UiEvent serializes"),
                serde_json::json!({"DataTable": ["table", {"CellEditChanged": {
                    "row": 0,
                    "col": 0,
                    "edit": {"text": "XAlice", "cursor": 1, "selection_anchor": null, "placeholder": null},
                }}]})
            );
        }

        driver.app_mut().data_table.editing = Some(Box::new(CellEditState {
            text: "XAlice".to_string(),
            cursor: 1,
            selection_anchor: None,
            placeholder: None,
        }));
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.press_named(NamedKey::Enter);
        {
            let sink = driver.app().sink.borrow();
            let event = sink
                .dispatched
                .iter()
                .map(|(event, _)| event)
                .find(|event| {
                    matches!(
                        event,
                        UiEvent::DataTable(_, DataTableEvent::CellEditCommitted { .. })
                    )
                })
                .expect("Enter while editing reports CellEditCommitted");
            assert_eq!(
                serde_json::to_value(event).expect("UiEvent serializes"),
                serde_json::json!({"DataTable": ["table", {"CellEditCommitted": {
                    "row": 0,
                    "col": 0,
                    "text": "XAlice",
                }}]})
            );
        }
    }

    /// A minimal [`AppLogic`] painting a single `IconGrid` as an
    /// `"icon_grid"` widget leaf, for the selection/activation/context-menu
    /// coverage below — mirrors [`DataTableLogic`], swapping the data-table
    /// band for a generic widget leaf.
    struct IconGridLogic {
        selected_idx: usize,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl IconGridLogic {
        fn grid(&self) -> quadraui::IconGrid {
            quadraui::IconGrid {
                id: WidgetId::new("grid"),
                items: ["alpha", "beta", "gamma", "delta", "eps", "zeta"]
                    .iter()
                    .enumerate()
                    .map(|(i, name)| quadraui::IconGridItem {
                        id: WidgetId::new(format!("grid:item-{i}")),
                        icon: quadraui::Icon::new("\u{f15b}", "F"),
                        image: None,
                        label: StyledText::plain(*name),
                        detail: None,
                        decoration: Default::default(),
                    })
                    .collect(),
                selected_idx: self.selected_idx,
                has_focus: true,
                scroll_offset: 0,
                tile_size: None,
            }
        }
    }

    impl AppLogic for IconGridLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let area = viewport_rect(backend);
            let content = LayoutNode::Leaf(LayoutLeaf {
                id: "grid".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "icon_grid",
                    widget: Rc::new(self.grid()),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &content, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Drives a six-tile [`IconGridLogic`] with `selected_idx` selected,
    /// rendered once and focused, so a key reaches the grid's own
    /// `Interactive::handle`.
    fn icon_grid_driver(selected_idx: usize) -> TuiDriver<IconGridLogic> {
        let logic = IconGridLogic {
            selected_idx,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 16);
        driver.render();
        let (backend, _app) = driver.parts_mut();
        assert!(
            backend.set_focus(Some(WidgetId::new("grid"))),
            "the icon grid is a tab stop and must accept focus"
        );
        driver
    }

    fn icon_grid_events(driver: &TuiDriver<IconGridLogic>) -> Vec<quadraui::IconGridEvent> {
        driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .filter_map(|(event, _)| match event {
                UiEvent::IconGrid(id, ev) if *id == WidgetId::new("grid") => Some(ev.clone()),
                _ => None,
            })
            .collect()
    }

    /// Right-arrow on a focused `IconGrid` moves the selection to the next
    /// tile (`IconGridEvent::SelectionChanged`), the grid counterpart of a
    /// `DataTable`'s `RowSelected`, and never falls through as a raw
    /// widget-less `UiEvent::KeyPressed`.
    #[test]
    fn right_arrow_on_a_focused_icon_grid_selects_the_next_tile() {
        use quadraui::IconGridEvent;

        let mut driver = icon_grid_driver(0);
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Right),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let events = icon_grid_events(&driver);
        assert!(
            events.contains(&IconGridEvent::SelectionChanged { idx: 1 }),
            "expected SelectionChanged {{ idx: 1 }}: {:?}",
            driver.app().sink.borrow().dispatched
        );
        assert!(
            !driver
                .app()
                .sink
                .borrow()
                .dispatched
                .iter()
                .any(|(event, _)| matches!(event, UiEvent::KeyPressed { .. })),
            "the grid's own event replaces the raw key"
        );
    }

    /// Down-arrow on a focused `IconGrid` moves the selection a whole row
    /// down — by the grid's column count, not by one tile.
    #[test]
    fn down_arrow_on_a_focused_icon_grid_moves_the_selection_a_row_down() {
        use quadraui::IconGridEvent;

        let mut driver = icon_grid_driver(0);
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Down),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let events = icon_grid_events(&driver);
        let moved_to = events.iter().find_map(|ev| match ev {
            IconGridEvent::SelectionChanged { idx } => Some(*idx),
            _ => None,
        });
        let idx = moved_to.unwrap_or_else(|| panic!("expected SelectionChanged: {events:?}"));
        assert!(idx > 1, "Down moves a whole row, not one tile: {idx}");
    }

    /// Enter on a focused `IconGrid` activates the selected tile
    /// (`IconGridEvent::ItemActivated`) — the grid counterpart of a
    /// `DataTable`'s `RowActivated`.
    #[test]
    fn enter_on_a_focused_icon_grid_activates_the_selected_tile() {
        use quadraui::IconGridEvent;

        let mut driver = icon_grid_driver(2);
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let events = icon_grid_events(&driver);
        assert!(
            events.contains(&IconGridEvent::ItemActivated { idx: 2 }),
            "expected ItemActivated {{ idx: 2 }}: {events:?}"
        );
    }

    /// A right-click on a tile asks for that tile's context menu
    /// (`IconGridEvent::ContextMenuRequested`), carrying the pointer
    /// position the menu opens at.
    #[test]
    fn right_click_on_an_icon_grid_tile_requests_its_context_menu() {
        use quadraui::IconGridEvent;

        let mut driver = icon_grid_driver(0);
        let (x, y) = driver.find("beta").expect("tile 1 paints its label");
        let position = Point::new(x, y);
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Right,
            position,
            modifiers: Modifiers::default(),
        });

        let events = icon_grid_events(&driver);
        assert!(
            events.contains(&IconGridEvent::ContextMenuRequested { idx: 1, position }),
            "expected ContextMenuRequested {{ idx: 1 }} at {position:?}: {events:?}"
        );
    }

    /// The `UiEvent::IconGrid` a binding's sink receives serializes to the
    /// `{"IconGrid": [id, {<variant>: {...}}]}` wire shape the Python and
    /// Node event sinks decode.
    #[test]
    fn icon_grid_events_reach_the_sink_in_their_wire_shape() {
        let mut driver = icon_grid_driver(2);
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let sink = driver.app().sink.borrow();
        let event = sink
            .dispatched
            .iter()
            .map(|(event, _)| event)
            .find(|event| matches!(event, UiEvent::IconGrid(..)))
            .expect("an IconGrid event reaches the sink");
        assert_eq!(
            serde_json::to_value(event).expect("UiEvent serializes"),
            serde_json::json!({"IconGrid": ["grid", {"ItemActivated": {"idx": 2}}]})
        );
    }

    /// A minimal [`AppLogic`] painting a single `ListView`, for the
    /// Enter-activates-the-selection coverage below — mirrors
    /// [`DataTableLogic`], swapping the data-table band for a list one.
    struct ListLogic {
        list: quadraui::ListView,
        /// Rows left blank above the list; non-zero paints the list as a
        /// layout leaf below that header band instead of in its flat band.
        top: f32,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for ListLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            if self.top > 0.0 {
                let viewport = backend.viewport();
                let area = Rect::new(0.0, self.top, viewport.width, viewport.height - self.top);
                let node = LayoutNode::Leaf(LayoutLeaf {
                    id: "list".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "list",
                        widget: Rc::new(self.list.clone()),
                    },
                });
                paint_layout(backend, area, &node, &mut hits);
                self.engine.set_hits(hits);
                return;
            }
            draw_bands(
                backend,
                &{
                    let mut w: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
                    w.insert(
                        "list".to_string(),
                        Rc::new(self.list.clone()) as Rc<dyn DynWidget>,
                    );
                    w
                },
                &mut hits,
            );
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Builds a three-row `ListView` (empty `items` when `item_count` is
    /// `0`, for the no-selection no-op case) and drives it through a
    /// [`TuiDriver`] — mirrors [`data_table_driver`].
    fn list_driver(item_count: usize, selected_idx: usize) -> TuiDriver<ListLogic> {
        use quadraui::{ListItem, StyledText};

        let list = quadraui::ListView {
            id: WidgetId::new("list"),
            title: None,
            items: (0..item_count)
                .map(|i| ListItem {
                    text: StyledText::plain(format!("item {i}")),
                    icon: None,
                    detail: None,
                    decoration: Default::default(),
                })
                .collect(),
            selected_idx,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            has_focus: false,
            bordered: false,
            h_scroll: 0,
            max_content_width: None,
            show_v_scrollbar: false,
            striped: false,
        };
        let logic = ListLogic {
            list,
            top: 0.0,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        TuiDriver::new(logic, 24, 8)
    }

    /// Enter on a focused `List` with at least one row must activate the
    /// current selection (`ListViewEvent::ItemActivated`) — the keyboard
    /// equivalent of a pointer double-click, so an app wired to
    /// `ItemActivated` for "open" also works from the keyboard, not just a
    /// mouse.
    #[test]
    fn enter_on_a_focused_list_activates_the_selected_row() {
        use quadraui::{Key, ListViewEvent, NamedKey};

        let mut driver = list_driver(3, 1);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            assert!(
                backend.set_focus(Some(WidgetId::new("list"))),
                "the list is a tab stop and must accept focus"
            );
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::List(id, ListViewEvent::ItemActivated { idx: 1 })
                    if *id == WidgetId::new("list")
            )),
            "expected ItemActivated {{ idx: 1 }}: {:?}",
            dispatched
        );
    }

    /// Enter on a focused `List` with no items must be a no-op — there is
    /// no row to activate, so it must not fall through to a raw
    /// `UiEvent::KeyPressed` the handler has no list to route it back to.
    #[test]
    fn enter_on_a_focused_list_with_no_items_is_a_no_op() {
        use quadraui::{Key, ListViewEvent, NamedKey};

        let mut driver = list_driver(0, 0);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            assert!(
                backend.set_focus(Some(WidgetId::new("list"))),
                "the list is a tab stop and must accept focus"
            );
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            !dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::List(_, ListViewEvent::ItemActivated { .. })
            )),
            "no items means no row to activate: {:?}",
            dispatched
        );
    }

    /// A `MouseDown` landing on a `List` row [`InteractionEngine::set_drag_roles`]
    /// marks [`DragRole::draggable`] arms the gesture and dispatches
    /// `DragStarted` with that row's own index as its sole `indices` entry
    /// — the list has no pre-existing selection, so the pressed row alone
    /// is reported rather than a wider set.
    #[test]
    fn drag_started_on_a_draggable_list_row_carries_its_own_row_index() {
        use crate::wire::DragRole;

        let mut driver = list_driver(3, 0);
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        )]));

        let (x, y) = driver.find("item 1").expect("item 1 is painted");
        driver.mouse_down(x, y);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert_eq!(
            dispatched.as_slice(),
            [DragGestureWireEvent::DragStarted {
                id: WidgetId::new("list"),
                indices: vec![1],
            }]
        );
    }

    /// A `MouseMoved` continuing an armed gesture onto a different row of
    /// the SAME `List` (both `draggable` and `drop_target: "rows"`, the
    /// reordering shape) reports `DragOver` with that new row's own index
    /// as `target_idx`.
    #[test]
    fn drag_over_a_different_row_of_the_same_list_carries_its_own_row_index() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(3, 0);
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));

        let (x0, y0) = driver.find("item 0").expect("item 0 is painted");
        driver.mouse_down(x0, y0);
        let (x2, y2) = driver.find("item 2").expect("item 2 is painted");
        driver.mouse_move(x2, y2);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            dispatched.contains(&DragGestureWireEvent::DragOver {
                id: WidgetId::new("list"),
                target_idx: Some(2),
                modifiers: Modifiers::default(),
            }),
            "expected a DragOver onto row 2: {:?}",
            dispatched
        );
    }

    /// A `List` painted below a header band (its `area.y` is non-zero)
    /// still reports the row actually under the pointer: the drag's row
    /// index resolves the absolute press position against the list's
    /// widget-local row rects, not the frame origin.
    #[test]
    fn drag_on_a_list_painted_below_a_header_carries_the_pressed_rows_index() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(3, 0);
        driver.app_mut().top = 3.0;
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));

        let (x1, y1) = driver.find("item 1").expect("item 1 is painted");
        assert!(y1 >= 3.0, "item 1 is painted below the header band");
        driver.mouse_down(x1, y1);
        let (x2, y2) = driver.find("item 2").expect("item 2 is painted");
        driver.mouse_move(x2, y2);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert_eq!(
            dispatched.first(),
            Some(&DragGestureWireEvent::DragStarted {
                id: WidgetId::new("list"),
                indices: vec![1],
            }),
            "{dispatched:?}"
        );
        assert!(
            dispatched.contains(&DragGestureWireEvent::DragOver {
                id: WidgetId::new("list"),
                target_idx: Some(2),
                modifiers: Modifiers::default(),
            }),
            "expected a DragOver onto row 2: {dispatched:?}"
        );
    }

    /// Pressing row 1, moving, and releasing on row 4 reports `Dropped`
    /// with `indices: [1]` (no pre-existing selection to widen it) and
    /// `target_idx: Some(4)` — the shape a reordering drop handler reads.
    #[test]
    fn drag_dropped_on_a_different_row_reports_its_indices_and_target_idx() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(5, 0);
        driver.app_mut().top = 1.0;
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));

        let (x1, y1) = driver.find("item 1").expect("item 1 is painted");
        driver.mouse_down(x1, y1);
        let (x4, y4) = driver.find("item 4").expect("item 4 is painted");
        driver.mouse_move(x4, y4);
        driver.mouse_up(x4, y4);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            dispatched.contains(&DragGestureWireEvent::Dropped {
                source_id: WidgetId::new("list"),
                indices: vec![1],
                target_id: WidgetId::new("list"),
                target_idx: Some(4),
                modifiers: Modifiers::default(),
            }),
            "expected a Dropped onto row 4: {dispatched:?}"
        );
    }

    /// A `FilesDropped` whose drop position lands on a `List` row
    /// `set_drag_roles` marks `drop_target: "rows"` dispatches
    /// `EventSink::dispatch_files_dropped_target` with that row's own
    /// index as `target_idx`, alongside the plain `FilesDropped` the
    /// `dispatch` recording also sees unchanged.
    #[test]
    fn files_dropped_on_a_rows_drop_target_row_reports_its_target_id_and_idx() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(5, 0);
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: false,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));

        let (x, y) = driver.find("item 2").expect("item 2 is painted");
        driver.dispatch(UiEvent::FilesDropped {
            paths: vec![std::path::PathBuf::from("/tmp/a.txt")],
            position: Point::new(x, y),
        });

        let target_dispatched = &driver.app().sink.borrow().files_dropped_target_dispatched;
        assert_eq!(
            target_dispatched.as_slice(),
            [FilesDroppedTargetWireEvent {
                target_id: WidgetId::new("list"),
                target_idx: Some(2),
            }],
            "{target_dispatched:?}"
        );
        let plain_dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            plain_dispatched
                .iter()
                .any(|(event, _)| matches!(event, UiEvent::FilesDropped { .. })),
            "the plain FilesDropped still reaches EventSink::dispatch unchanged: {plain_dispatched:?}"
        );
    }

    /// A `FilesDropped` landing on a `List` row marked `drop_target: "widget"`
    /// (no row concept) never dispatches
    /// `EventSink::dispatch_files_dropped_target` at all — mirrors
    /// `drag_target_idx`'s own `Widget`-kind gate.
    #[test]
    fn files_dropped_on_a_widget_scoped_target_dispatches_no_target_event() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(5, 0);
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: false,
                drop_target: true,
                drop_target_kind: DropTargetKind::Widget,
                ..DragRole::default()
            },
        )]));

        let (x, y) = driver.find("item 2").expect("item 2 is painted");
        driver.dispatch(UiEvent::FilesDropped {
            paths: vec![std::path::PathBuf::from("/tmp/a.txt")],
            position: Point::new(x, y),
        });

        let target_dispatched = &driver.app().sink.borrow().files_dropped_target_dispatched;
        assert!(
            target_dispatched.is_empty(),
            "a widget-scoped drop target has no row to report: {target_dispatched:?}"
        );
    }

    /// A `FilesDropped` landing on a leaf absent from `drag_roles`
    /// altogether — the common case, a binding that never calls
    /// `set_drag_roles` — never dispatches
    /// `EventSink::dispatch_files_dropped_target`.
    #[test]
    fn files_dropped_with_no_drag_roles_set_dispatches_no_target_event() {
        let mut driver = list_driver(5, 0);
        driver.render();

        let (x, y) = driver.find("item 2").expect("item 2 is painted");
        driver.dispatch(UiEvent::FilesDropped {
            paths: vec![std::path::PathBuf::from("/tmp/a.txt")],
            position: Point::new(x, y),
        });

        let target_dispatched = &driver.app().sink.borrow().files_dropped_target_dispatched;
        assert!(
            target_dispatched.is_empty(),
            "no drag_roles means no drop target: {target_dispatched:?}"
        );
    }

    /// A `List` marked `drop_target: "widget"` (explicit `DropTargetKind::Widget`,
    /// same as the bare legacy `true`) still resolves its rows structurally
    /// (`drag_row_detail`/`widget_row_at` sees the same `HitDetail::Row` it
    /// would for a `"rows"`-scoped target) but reports `target_idx: None`
    /// on both `DragOver` and `Dropped` regardless — a widget-scoped drop
    /// target drops onto the whole leaf, never a specific row.
    #[test]
    fn drag_over_and_dropped_on_a_widget_scoped_target_report_no_row_index() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(5, 0);
        driver.app_mut().top = 1.0;
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Widget,
                ..DragRole::default()
            },
        )]));

        let (x1, y1) = driver.find("item 1").expect("item 1 is painted");
        driver.mouse_down(x1, y1);
        let (x4, y4) = driver.find("item 4").expect("item 4 is painted");
        driver.mouse_move(x4, y4);

        {
            let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
            assert!(
                dispatched.contains(&DragGestureWireEvent::DragOver {
                    id: WidgetId::new("list"),
                    target_idx: None,
                    modifiers: Modifiers::default(),
                }),
                "expected a DragOver with no row index: {dispatched:?}"
            );
        }

        driver.mouse_up(x4, y4);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            dispatched.contains(&DragGestureWireEvent::Dropped {
                source_id: WidgetId::new("list"),
                indices: vec![1],
                target_id: WidgetId::new("list"),
                target_idx: None,
                modifiers: Modifiers::default(),
            }),
            "expected a Dropped with no row index: {dispatched:?}"
        );
    }

    /// Holding Alt for the arming `MouseDown` carries `modifiers.alt` onto
    /// every wire event the rest of that same gesture dispatches —
    /// `DragOver` and `Dropped` alike — since a backend only ever reports
    /// modifier state on the press itself (see [`GestureDrag::modifiers`]'s
    /// own doc).
    #[test]
    fn holding_alt_on_the_arming_press_sets_modifiers_alt_throughout_the_gesture() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(5, 0);
        driver.app_mut().top = 1.0;
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));

        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let (x1, y1) = driver.find("item 1").expect("item 1 is painted");
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: quadraui::MouseButton::Left,
            position: Point::new(x1, y1),
            modifiers: alt,
        });
        let (x4, y4) = driver.find("item 4").expect("item 4 is painted");
        driver.mouse_move(x4, y4);
        driver.mouse_up(x4, y4);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            dispatched.contains(&DragGestureWireEvent::Dropped {
                source_id: WidgetId::new("list"),
                indices: vec![1],
                target_id: WidgetId::new("list"),
                target_idx: Some(4),
                modifiers: alt,
            }),
            "expected the Dropped event to carry modifiers.alt: {dispatched:?}"
        );
    }

    /// A `MouseUp` with no drop target under the pointer ends the gesture
    /// as `DragCancelled` rather than silently.
    #[test]
    fn drag_released_over_nothing_droppable_reports_drag_cancelled() {
        use crate::wire::DragRole;

        let mut driver = list_driver(3, 0);
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        )]));

        let (x, y) = driver.find("item 1").expect("item 1 is painted");
        driver.mouse_down(x, y);
        driver.mouse_up(x, y);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            dispatched.contains(&DragGestureWireEvent::DragCancelled {
                id: WidgetId::new("list"),
            }),
            "expected a DragCancelled: {dispatched:?}"
        );
    }

    /// A [`quadraui::PlatformServices`] whose `begin_drag_out` succeeds and
    /// records every payload it was handed — the shape a GUI backend with
    /// a real OS drag session (macOS) reports, which no headless backend
    /// does.
    #[derive(Default)]
    struct DragOutServices {
        started: RefCell<Vec<quadraui::DragOutPayload>>,
        clipboard: quadraui::testing::NullClipboard,
    }

    impl quadraui::PlatformServices for DragOutServices {
        fn clipboard(&self) -> &dyn quadraui::Clipboard {
            &self.clipboard
        }
        fn show_file_open_dialog(
            &self,
            _opts: quadraui::FileDialogOptions,
        ) -> Option<std::path::PathBuf> {
            None
        }
        fn show_file_save_dialog(
            &self,
            _opts: quadraui::FileDialogOptions,
        ) -> Option<std::path::PathBuf> {
            None
        }
        fn show_folder_open_dialog(
            &self,
            _opts: quadraui::FileDialogOptions,
        ) -> Option<std::path::PathBuf> {
            None
        }
        fn show_message_dialog(
            &self,
            _opts: quadraui::MessageDialogOptions,
        ) -> Option<quadraui::MessageDialogChoice> {
            None
        }
        fn send_notification(&self, _n: quadraui::Notification) -> quadraui::ServiceResult<()> {
            Ok(())
        }
        fn open_url(&self, _url: &str) {}
        fn platform_name(&self) -> &'static str {
            "drag-out-test"
        }
        fn begin_drag_out(&self, items: quadraui::DragOutPayload) -> quadraui::ServiceResult<()> {
            self.started.borrow_mut().push(items);
            Ok(())
        }
    }

    /// A 5-row draggable/drop-target `"list"` with a press already armed
    /// on `item 1` — the starting point every drag-out test shares.
    fn list_driver_dragging_item_1() -> TuiDriver<ListLogic> {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = list_driver(5, 0);
        driver.render();
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("list"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));
        let (x, y) = driver.find("item 1").expect("item 1 is painted");
        driver.mouse_down(x, y);
        driver
    }

    fn move_to(driver: &mut TuiDriver<ListLogic>, position: Point) {
        driver.dispatch(UiEvent::MouseMoved {
            position,
            buttons: quadraui::ButtonMask::default(),
        });
    }

    /// A row drag whose pointer leaves the window asks the sink for the
    /// dragged rows' files once per excursion — not on every move outside
    /// — and asks again after the pointer comes back and leaves again.
    #[test]
    fn row_drag_leaving_the_window_asks_for_drag_out_paths_once_per_exit() {
        let mut driver = list_driver_dragging_item_1();
        let window = viewport_rect(driver.backend());
        let outside = Point::new(window.x + window.width + 3.0, 2.0);

        move_to(&mut driver, outside);
        move_to(&mut driver, Point::new(outside.x + 1.0, 2.0));
        assert_eq!(
            driver.app().sink.borrow().drag_out_requests,
            vec![(WidgetId::new("list"), vec![1])],
            "one request for one excursion"
        );

        let (x3, y3) = driver.find("item 3").expect("item 3 is painted");
        driver.mouse_move(x3, y3);
        move_to(&mut driver, Point::new(-1.0, y3));
        assert_eq!(
            driver.app().sink.borrow().drag_out_requests.len(),
            2,
            "a second excursion asks again"
        );
    }

    /// On a backend with no OS drag-out session (TUI reports
    /// `Unsupported`) the gesture survives the excursion: coming back and
    /// releasing over a row still drops there.
    #[test]
    fn unsupported_drag_out_keeps_the_gesture_armed_for_an_in_window_drop() {
        let mut driver = list_driver_dragging_item_1();
        driver.app().sink.borrow_mut().drag_out_answer = vec!["/tmp/item-1.txt".into()];
        move_to(&mut driver, Point::new(-4.0, -4.0));

        let (x3, y3) = driver.find("item 3").expect("item 3 is painted");
        driver.mouse_move(x3, y3);
        driver.mouse_up(x3, y3);

        let sink = driver.app().sink.borrow();
        assert_eq!(sink.drag_out_requests.len(), 1);
        assert!(
            sink.drag_gesture_dispatched
                .contains(&DragGestureWireEvent::Dropped {
                    source_id: WidgetId::new("list"),
                    indices: vec![1],
                    target_id: WidgetId::new("list"),
                    target_idx: Some(3),
                    modifiers: Modifiers::default(),
                }),
            "expected the in-window drop to still land: {:?}",
            sink.drag_gesture_dispatched
        );
    }

    /// With a backend that starts the OS session, the paths the sink
    /// answered reach `begin_drag_out`, and the in-window gesture ends as
    /// `DragCancelled` — a later release never reports a `Dropped`.
    #[test]
    fn drag_out_hands_the_paths_to_begin_drag_out_and_ends_the_gesture() {
        let mut driver = list_driver_dragging_item_1();
        let window = viewport_rect(driver.backend());
        let services = DragOutServices::default();
        {
            let app = driver.app();
            let mut sink = app.sink.borrow_mut();
            sink.drag_out_answer = vec!["/tmp/item-1.txt".into()];
            let reaction = app.engine.continue_gesture_drag_out(
                window,
                Point::new(window.width + 2.0, 1.0),
                &services,
                &mut *sink,
            );
            assert_eq!(reaction, Reaction::Continue);
        }
        assert_eq!(
            services.started.borrow().as_slice(),
            &[quadraui::DragOutPayload::new()
                .with_files([std::path::PathBuf::from("/tmp/item-1.txt")])]
        );

        let (x3, y3) = driver.find("item 3").expect("item 3 is painted");
        driver.mouse_move(x3, y3);
        driver.mouse_up(x3, y3);
        let sink = driver.app().sink.borrow();
        assert!(
            sink.drag_gesture_dispatched
                .contains(&DragGestureWireEvent::DragCancelled {
                    id: WidgetId::new("list"),
                }),
            "the drag-out must end the gesture as DragCancelled: {:?}",
            sink.drag_gesture_dispatched
        );
        assert!(
            !sink
                .drag_gesture_dispatched
                .iter()
                .any(|e| matches!(e, DragGestureWireEvent::Dropped { .. })),
            "a gesture the OS took over never drops in-window: {:?}",
            sink.drag_gesture_dispatched
        );
    }

    /// An app with no `on_drag_out` (the sink answers no paths) never
    /// starts an OS session.
    #[test]
    fn no_drag_out_paths_starts_no_os_session() {
        let driver = list_driver_dragging_item_1();
        let window = viewport_rect(driver.backend());
        let services = DragOutServices::default();
        let app = driver.app();
        app.engine.continue_gesture_drag_out(
            window,
            Point::new(-1.0, 1.0),
            &services,
            &mut *app.sink.borrow_mut(),
        );
        assert!(services.started.borrow().is_empty());
        assert_eq!(app.sink.borrow().drag_out_requests.len(), 1);
    }

    /// A minimal [`AppLogic`] painting a single `quadraui::TreeView` as a
    /// `"tree"` widget leaf — mirrors [`IconGridLogic`], swapping the
    /// icon-grid band for a flat (no branches) tree, for the drag-gesture
    /// row-resolution coverage below.
    struct TreeLogic {
        tree: quadraui::TreeView,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for TreeLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let area = viewport_rect(backend);
            let content = LayoutNode::Leaf(LayoutLeaf {
                id: "tree".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "tree",
                    widget: Rc::new(self.tree.clone()),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &content, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A `row_count`-row flat [`TreeLogic`], rendered once — mirrors
    /// [`icon_grid_driver`]. `selection_mode` is [`quadraui::SelectionMode::Multi`]
    /// so the multi-selection-widening coverage below can build one up
    /// through real Ctrl-click gestures.
    fn tree_driver(row_count: usize) -> TuiDriver<TreeLogic> {
        let tree = quadraui::TreeView {
            id: WidgetId::new("tree"),
            rows: (0..row_count)
                .map(|i| quadraui::TreeRow {
                    path: vec![i as u16],
                    indent: 0,
                    icon: None,
                    text: StyledText::plain(format!("row {i}")),
                    badge: None,
                    is_expanded: None,
                    decoration: Default::default(),
                    edit: None,
                })
                .collect(),
            selection_mode: quadraui::SelectionMode::Multi,
            selected_path: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            style: quadraui::TreeStyle::default(),
            has_focus: true,
        };
        let logic = TreeLogic {
            tree,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 60, 16);
        driver.render();
        driver
    }

    /// A `MouseDown` landing on a draggable `TreeView` row resolves to
    /// [`HitDetail::Row`] through [`crate::hit::widget_row_at`]'s
    /// [`quadraui::TreeView`] branch, so `DragStarted` carries that row's
    /// own index rather than an empty `indices`.
    #[test]
    fn drag_started_on_a_draggable_tree_row_carries_its_own_row_index() {
        use crate::wire::DragRole;

        let mut driver = tree_driver(3);
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("tree"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        )]));

        let (x, y) = driver.find("row 1").expect("row 1 is painted");
        driver.mouse_down(x, y);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert_eq!(
            dispatched.as_slice(),
            [DragGestureWireEvent::DragStarted {
                id: WidgetId::new("tree"),
                indices: vec![1],
            }]
        );
    }

    /// A `MouseMoved` continuing an armed gesture onto a different row of a
    /// `TreeView` marked `drop_target: "rows"` reports `DragOver` with that
    /// row's own index as `target_idx`, via the same [`quadraui::TreeView`]
    /// branch of [`crate::hit::widget_row_at`].
    #[test]
    fn drag_over_a_different_row_of_a_tree_carries_its_own_row_index() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = tree_driver(3);
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("tree"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));

        let (x0, y0) = driver.find("row 0").expect("row 0 is painted");
        driver.mouse_down(x0, y0);
        let (x2, y2) = driver.find("row 2").expect("row 2 is painted");
        driver.mouse_move(x2, y2);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            dispatched.contains(&DragGestureWireEvent::DragOver {
                id: WidgetId::new("tree"),
                target_idx: Some(2),
                modifiers: Modifiers::default(),
            }),
            "expected a DragOver onto row 2: {:?}",
            dispatched
        );
    }

    /// Ctrl-clicking two rows of a [`quadraui::SelectionMode::Multi`] tree
    /// builds a multi-selection in its own [`quadraui::primitives::tree::TreeViewState`];
    /// pressing (plain, no Ctrl) one of those already-selected rows to arm
    /// a drag reports the WHOLE selection as `DragStarted`'s `indices`, not
    /// just the pressed row — [`crate::drag::drag_source_indices`] widens
    /// to the selection it reads from state *before* this same press's own
    /// click handling collapses it back down to one row.
    #[test]
    fn drag_started_on_a_row_already_in_a_multi_selection_carries_the_whole_selection() {
        use crate::wire::DragRole;

        let mut driver = tree_driver(4);
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("tree"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        )]));

        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let (x1, y1) = driver.find("row 1").expect("row 1 is painted");
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x1, y1),
            modifiers: ctrl,
        });
        driver.mouse_up(x1, y1);
        let (x3, y3) = driver.find("row 3").expect("row 3 is painted");
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x3, y3),
            modifiers: ctrl,
        });
        driver.mouse_up(x3, y3);

        // Rows 1 and 3 are now both selected (a Ctrl-click toggles
        // membership rather than replacing it) -- clear any `DragStarted`
        // the two presses above already recorded before the press this
        // test actually asserts on.
        driver
            .app()
            .sink
            .borrow_mut()
            .drag_gesture_dispatched
            .clear();

        driver.mouse_down(x1, y1);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert_eq!(
            dispatched.first(),
            Some(&DragGestureWireEvent::DragStarted {
                id: WidgetId::new("tree"),
                indices: vec![1, 3],
            }),
            "expected the whole multi-selection, not just the pressed row: {dispatched:?}"
        );
    }

    /// A `MouseDown` landing on a draggable `IconGrid` tile resolves to
    /// [`HitDetail::Row`] through [`crate::hit::widget_row_at`]'s
    /// [`quadraui::IconGrid`] branch, mirroring the `TreeView` coverage
    /// above.
    #[test]
    fn drag_started_on_a_draggable_icon_grid_tile_carries_its_own_item_index() {
        use crate::wire::DragRole;

        let mut driver = icon_grid_driver(0);
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("grid"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        )]));

        let (x, y) = driver.find("beta").expect("the beta tile is painted");
        driver.mouse_down(x, y);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert_eq!(
            dispatched.as_slice(),
            [DragGestureWireEvent::DragStarted {
                id: WidgetId::new("grid"),
                indices: vec![1],
            }]
        );
    }

    /// A `MouseMoved` continuing an armed gesture onto a different tile of
    /// an `IconGrid` marked `drop_target: "rows"` reports `DragOver` with
    /// that tile's own item index as `target_idx`.
    #[test]
    fn drag_over_a_different_tile_of_an_icon_grid_carries_its_own_item_index() {
        use crate::wire::{DragRole, DropTargetKind};

        let mut driver = icon_grid_driver(0);
        driver.app().engine.set_drag_roles(HashMap::from([(
            WidgetId::new("grid"),
            DragRole {
                draggable: true,
                drop_target: true,
                drop_target_kind: DropTargetKind::Rows,
                ..DragRole::default()
            },
        )]));

        let (x0, y0) = driver.find("alpha").expect("the alpha tile is painted");
        driver.mouse_down(x0, y0);
        let (x2, y2) = driver.find("gamma").expect("the gamma tile is painted");
        driver.mouse_move(x2, y2);

        let dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            dispatched.contains(&DragGestureWireEvent::DragOver {
                id: WidgetId::new("grid"),
                target_idx: Some(2),
                modifiers: Modifiers::default(),
            }),
            "expected a DragOver onto the gamma tile (index 2): {:?}",
            dispatched
        );
    }

    /// A minimal [`AppLogic`] painting a single `quadraui::SplitTree` node
    /// (via [`paint_layout`], not [`draw_bands`] — `SplitTree` is a
    /// `LayoutNode` shape, not a widget kind), for the
    /// divider-drag coverage below.
    struct SplitTreeLogic {
        tree: quadraui::SplitTree,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for SplitTreeLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let node = LayoutNode::SplitTree(LayoutSplitTree {
                id: "tree".to_string(),
                tree: self.tree.clone(),
                leaves: vec![
                    LayoutNode::Leaf(LayoutLeaf {
                        id: "left".to_string(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(WidgetId::new("left-btn"), "L")),
                        },
                    }),
                    LayoutNode::Leaf(LayoutLeaf {
                        id: "right".to_string(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(WidgetId::new("right-btn"), "R")),
                        },
                    }),
                ],
            });
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    impl AppLogic for SplitLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let resolved = resolve_split_ratio(self.engine.widget_state(), &self.split);
            let mut hits = Vec::new();
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let node = LayoutNode::Split(LayoutSplit {
                split: resolved,
                first: Box::new(LayoutNode::Leaf(LayoutLeaf {
                    id: "left".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "button",
                        widget: Rc::new(Button::new(WidgetId::new("left-btn"), "L")),
                    },
                })),
                second: Box::new(LayoutNode::Leaf(LayoutLeaf {
                    id: "right".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "button",
                        widget: Rc::new(Button::new(WidgetId::new("right-btn"), "R")),
                    },
                })),
                spacing: Spacing::default(),
            });
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Dragging a two-pane `Split`'s divider persists the resolved ratio
    /// into the widget-state store, so a later render with the app's own
    /// `Split::ratio` left at its original, never-updated `0.5` (the
    /// "uncontrolled, no app state" shape this module's own doc describes)
    /// still paints the dragged ratio — this crate's acceptance contract
    /// for the split-ratio half of the widget-state store, exercised
    /// end-to-end through [`InteractionEngine::handle`] rather than only
    /// at the [`resolve_split_ratio`]/[`crate::host::apply_split_divider_drag`]
    /// unit level `crate::host::tests` already covers.
    #[test]
    fn dragging_a_split_divider_persists_the_ratio_into_the_widget_state_store() {
        let split = Split {
            id: WidgetId::new("split"),
            direction: quadraui::SplitDirection::Horizontal,
            ratio: 0.5,
            first_min: 0.0,
            second_min: 0.0,
            divider: Default::default(),
        };
        let logic = SplitLogic {
            split,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();

        let divider_bounds = {
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    crate::hit::PaintedHit::Split { layout } => Some(layout.divider_bounds),
                    _ => None,
                })
                .expect("the split should have painted a divider")
        };
        // `divider_bounds.x` itself, not its midpoint: at an exact `0.5`
        // ratio on an even-width viewport the midpoint lands on the exact
        // boundary with the second pane's hit region, which wins the tie
        // (`SplitLayout::hit_test` checks regions in order) and the click
        // lands on a button instead of the divider.
        let divider_point = Point::new(
            divider_bounds.x,
            divider_bounds.y + divider_bounds.height / 2.0,
        );

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: divider_point,
            modifiers: Modifiers::default(),
        });
        driver.dispatch(UiEvent::MouseMoved {
            position: Point::new(divider_point.x + 15.0, divider_point.y),
            buttons: quadraui::ButtonMask {
                left: true,
                right: false,
                middle: false,
            },
        });

        let dragged_ratio = {
            let dispatched = &driver.app().sink.borrow().dispatched;
            dispatched
                .iter()
                .find_map(|(event, _)| match event {
                    UiEvent::SplitDividerDragged {
                        tree, new_ratio, ..
                    } if *tree == WidgetId::new("split") => Some(*new_ratio),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("expected a SplitDividerDragged event: {:?}", dispatched))
        };
        assert_ne!(
            dragged_ratio, 0.5,
            "the drag must have actually moved the ratio away from its starting 0.5"
        );

        // The app's own `Split` descriptor is never touched by the drag —
        // this render still hands `paint_layout` the exact same `ratio:
        // 0.5` it always has, the "uncontrolled, no app state" shape this
        // test is about.
        driver.render();
        let resolved_ratio = {
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    crate::hit::PaintedHit::Split { layout } => Some(layout.resolved_ratio),
                    _ => None,
                })
                .expect("the split should still have painted a divider")
        };
        assert!(
            (resolved_ratio - dragged_ratio).abs() < 0.001,
            "the dragged ratio must survive a render whose descriptor still says 0.5: got {resolved_ratio}, expected {dragged_ratio}"
        );
    }

    /// A minimal [`AppLogic`] painting a single `LayoutTabs` tab group (via
    /// [`paint_layout`]'s `LayoutNode::Tabs` arm), resolving it through
    /// [`resolve_layout_tabs_active`] before every render — the `LayoutTabs`
    /// counterpart of [`SplitLogic`]. Rebuilds a fresh [`LayoutTabs`] from
    /// `tab_count` on every render (never mutated by a click), mirroring
    /// [`SplitLogic::split`]'s "raw descriptor an app would hand a binding"
    /// shape; `LayoutNode` isn't `Clone` (see [`crate::host::resolve_layout_tabs_active`]'s
    /// own doc), so there's no stored `LayoutTabs` field to clone from
    /// instead.
    struct TabsLogic {
        tab_count: usize,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
        right_segments: Vec<quadraui::TabBarSegment>,
    }

    impl TabsLogic {
        fn build_tabs(&self) -> LayoutTabs {
            let tab_bar = TabBar {
                id: WidgetId::new("tabs"),
                tabs: (0..self.tab_count)
                    .map(|i| quadraui::TabItem {
                        label: format!("Tab {i}"),
                        ..Default::default()
                    })
                    .collect(),
                scroll_offset: 0,
                right_segments: self.right_segments.clone(),
                active_accent: None,
                show_tab_close: false,
                compact: false,
                ..Default::default()
            };
            let entries = (0..self.tab_count)
                .map(|i| LayoutTabEntry {
                    id: format!("content-{i}"),
                    content: Box::new(LayoutNode::Leaf(LayoutLeaf {
                        id: format!("content-{i}-btn"),
                        descriptor: LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(
                                WidgetId::new(format!("content-{i}-btn")),
                                format!("Tab {i} body"),
                            )),
                        },
                    })),
                })
                .collect();
            LayoutTabs {
                tab_bar,
                entries,
                selected: 0,
                spacing: Spacing::default(),
                focused_index: None,
            }
        }
    }

    impl AppLogic for TabsLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut tabs = self.build_tabs();
            resolve_layout_tabs_active(&self.engine, &mut tabs);
            let mut hits = Vec::new();
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let node = LayoutNode::Tabs(tabs);
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A `LayoutTabs` strip keeps its keyboard focus in the tab bar's own
    /// widget state: each Right press moves on from the tab the last one
    /// reached, with nothing echoed back by the app, and Enter activates
    /// that tab and switches the content pane to it.
    #[test]
    fn a_layout_tabs_strip_walks_its_keyboard_focus_and_activates_with_enter() {
        let logic = TabsLogic {
            tab_count: 3,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
            right_segments: Vec::new(),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();
        let (x, y) = driver.find("Tab 0").expect("tab 0 paints its label");
        driver.click(x, y);
        driver.render();
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.press_named(NamedKey::Right);
        driver.press_named(NamedKey::Right);
        let moved: Vec<usize> = driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .filter_map(|(event, _)| match event {
                UiEvent::TabBar(_, TabBarEvent::FocusMoved { index }) => Some(*index),
                _ => None,
            })
            .collect();
        assert_eq!(moved, vec![1, 2]);

        driver.press_named(NamedKey::Enter);
        driver.render();
        let hits = driver.app().engine.hit_map();
        assert!(
            hits.iter().any(|hit| matches!(
                hit,
                crate::hit::PaintedHit::Widget { id, .. } if *id == WidgetId::new("content-2-btn")
            )),
            "Enter activates the focused tab and its content paints"
        );
    }

    /// Dragging a tab past another one within a `LayoutTabs` strip's own
    /// `TabBar` reaches `sink` as a typed
    /// `UiEvent::TabBar(id, TabBarEvent::TabReordered { from_index, to_index })`
    /// — the same wire shape `TabActivated`/`TabClosed` already use —
    /// and forces a repaint even though [`RecordingSink::dispatch`] always
    /// answers [`Reaction::Continue`], the way a binding with no render
    /// callback of its own relies on.
    #[test]
    fn dragging_a_tab_in_a_layout_tabs_strip_dispatches_a_tab_reordered_event() {
        let logic = TabsLogic {
            tab_count: 4,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
            right_segments: Vec::new(),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();
        let bar = WidgetId::new("tabs");
        let (x0, y0) = driver
            .tab_center(&bar, 0)
            .expect("tab 0 should have painted geometry");
        let (x2, y2) = driver
            .tab_center(&bar, 2)
            .expect("tab 2 should have painted geometry");

        let reaction = driver.drag(x0, y0, x2, y2);

        assert!(
            matches!(reaction, Reaction::Redraw),
            "a completed reorder must repaint even when sink answers Continue: got {reaction:?}"
        );
        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::TabBar(
                    id,
                    TabBarEvent::TabReordered {
                        from_index: 0,
                        to_index: 2,
                    }
                ) if *id == bar
            )),
            "expected a TabReordered {{ from_index: 0, to_index: 2 }} wire event, got {dispatched:?}"
        );
    }

    /// Clicking a `right_segments` entry of a `LayoutTabs` strip's own
    /// `TabBar` reaches `sink` as `UiEvent::TabBar(id, TabBarEvent::ButtonClicked {
    /// id: segment_id })` — the segment's own id, not the bar's — and never
    /// activates or closes any tab, unlike a click on the tab area itself.
    #[test]
    fn clicking_a_right_segment_dispatches_button_clicked_and_leaves_tabs_alone() {
        let segment_id = WidgetId::new("tabs:add");
        let logic = TabsLogic {
            tab_count: 3,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
            right_segments: vec![quadraui::TabBarSegment {
                text: "+".into(),
                width_cells: 1,
                id: Some(segment_id),
                is_active: false,
            }],
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();
        let (x, y) = driver
            .find("+")
            .expect("the right segment paints its glyph");
        driver.click(x, y);

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::TabBar(id, TabBarEvent::ButtonClicked { id: clicked })
                    if *id == WidgetId::new("tabs") && *clicked == segment_id
            )),
            "expected a ButtonClicked {{ id: tabs:add }} wire event, got {dispatched:?}"
        );
        assert!(
            !dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::TabBar(_, TabBarEvent::TabActivated { .. })
            )),
            "a right-segment click must not also activate a tab: {dispatched:?}"
        );
        assert!(
            !dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::TabBar(_, TabBarEvent::TabClosed { .. })
            )),
            "a right-segment click must not also close a tab: {dispatched:?}"
        );
    }

    /// A `tab_bar` leaf also marked [`DragRole::draggable`]/`drop_target`
    /// (a binding opting the same strip into the generic
    /// [`DragGestureWireEvent`] gesture alongside its own built-in
    /// reorder) still reports `TabReordered` exactly as the undecorated
    /// strip above does — the two mechanisms run in parallel rather than
    /// one replacing the other, since [`InteractionEngine::dyn_widget_capture`]
    /// claims every `MouseMoved`/`MouseUp` for the strip before the
    /// generic gesture's own continuation/drop block ever runs, so the
    /// generic side of the same press always ends in `DragCancelled`
    /// (no drop target ever resolves) rather than a conflicting `Dropped`.
    #[test]
    fn a_draggable_drop_target_tab_bar_still_reorders_and_reports_drag_cancelled() {
        use crate::wire::DragRole;

        let logic = TabsLogic {
            tab_count: 4,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
            right_segments: Vec::new(),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();
        let bar = WidgetId::new("tabs");
        driver.app().engine.set_drag_roles(HashMap::from([(
            bar,
            DragRole {
                draggable: true,
                drop_target: true,
                ..DragRole::default()
            },
        )]));
        let (x0, y0) = driver
            .tab_center(&bar, 0)
            .expect("tab 0 should have painted geometry");
        let (x2, y2) = driver
            .tab_center(&bar, 2)
            .expect("tab 2 should have painted geometry");

        driver.drag(x0, y0, x2, y2);

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::TabBar(
                    id,
                    TabBarEvent::TabReordered {
                        from_index: 0,
                        to_index: 2,
                    }
                ) if *id == bar
            )),
            "the strip's own reorder must still fire: got {dispatched:?}"
        );
        let drag_dispatched = &driver.app().sink.borrow().drag_gesture_dispatched;
        assert!(
            drag_dispatched.iter().any(
                |event| matches!(event, DragGestureWireEvent::DragStarted { id, .. } if *id == bar)
            ),
            "expected the generic gesture to also arm on the same press: got {drag_dispatched:?}"
        );
        assert!(
            drag_dispatched
                .iter()
                .any(|event| matches!(event, DragGestureWireEvent::DragCancelled { id } if *id == bar)),
            "the generic gesture never finds a drop target under the strip's own capture, so it must report DragCancelled rather than a conflicting Dropped: got {drag_dispatched:?}"
        );
        assert!(
            !drag_dispatched
                .iter()
                .any(|event| matches!(event, DragGestureWireEvent::Dropped { .. })),
            "got an unexpected Dropped alongside the strip's own reorder: {drag_dispatched:?}"
        );
    }

    /// A minimal [`AppLogic`] painting a single `quadraui::SidebarPanel`
    /// node with a toolbar, for the toolbar-button-click coverage below.
    struct SidebarPanelLogic {
        sidebar_panel: quadraui::SidebarPanel,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for SidebarPanelLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let node = crate::layout::LayoutNode::SidebarPanel(crate::layout::LayoutSidebarPanel {
                sidebar_panel: self.sidebar_panel.clone(),
                content: Box::new(LayoutNode::Leaf(LayoutLeaf {
                    id: "body".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "button",
                        widget: Rc::new(Button::new(WidgetId::new("body-btn"), "Body")),
                    },
                })),
            });
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Clicking a `SidebarPanel`'s toolbar button must deliver a typed
    /// `UiEvent::Toolbar(bar_id, ToolbarEvent::ButtonClicked { id, is_active })`
    /// — exercising `crate::render::paint_layout`'s `LayoutNode::SidebarPanel`
    /// arm, which records the panel's header as a
    /// [`crate::hit::PaintedHit::Widget`] so the click routes through
    /// `SidebarPanel`'s own `Interactive` impl instead of staying a raw
    /// `MouseDown`. This is the binding-host leg of the three-way event
    /// parity whose `TuiDriver` and `a11y::route_widget_action` legs live
    /// in `quadraui`'s `tests/tui_widgets_b/widget_contract_sidebar_panel.rs` and
    /// `primitives/sidebar_panel.rs`: all three resolve to the same event.
    #[test]
    fn clicking_a_sidebar_panel_toolbar_button_dispatches_a_toolbar_button_clicked_event() {
        use quadraui::{SidebarPanel, Toolbar, ToolbarButton};

        let sidebar_panel = SidebarPanel {
            id: WidgetId::new("sb"),
            toolbar: Some(Toolbar::new(WidgetId::new("sb:toolbar")).with_buttons(vec![
                ToolbarButton::Action {
                    spec: None,
                    id: WidgetId::new("refine"),
                    label: "Refine".to_string(),
                    icon: None,
                    key_hint: None,
                    enabled: true,
                    is_active: false,
                    tooltip: String::new(),
                },
            ])),
            toolbar_height: None,
        };
        let logic = SidebarPanelLogic {
            sidebar_panel,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();

        // The lone button starts at the toolbar's own x=0, row 0.
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(1.0, 0.0),
            modifiers: Modifiers::default(),
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::Toolbar(
                    bar,
                    ToolbarEvent::ButtonClicked { id, is_active: true },
                ) if *bar == WidgetId::new("sb:toolbar") && *id == WidgetId::new("refine")
            )),
            "expected a Toolbar(sb:toolbar, ButtonClicked{{id: refine, is_active: true}}): {:?}",
            dispatched
        );
    }

    /// Mirrors [`FormLogic`], but paints one standalone `"toolbar"` widget
    /// slot, distinct from the `SidebarPanel`-embedded shape the test above
    /// covers — so a test can drive its click and Enter/Space keyboard
    /// activation with no host-language FFI type in scope.
    struct ToolbarLogic {
        toolbar: quadraui::Toolbar,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for ToolbarLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, std::rc::Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert(
                "toolbar".to_string(),
                std::rc::Rc::new(self.toolbar.clone()) as std::rc::Rc<dyn DynWidget>,
            );
            draw_bands(backend, &widgets, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    fn two_action_toolbar() -> quadraui::Toolbar {
        use quadraui::{Toolbar, ToolbarButton};

        Toolbar::new(WidgetId::new("toolbar:main")).with_buttons(vec![
            ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("filter"),
                label: "Filter".to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            },
            ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("reset"),
                label: "Reset".to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            },
        ])
    }

    /// A click on a standalone toolbar's `Action` button must dispatch a
    /// typed `UiEvent::Toolbar(bar_id, ToolbarEvent::ButtonClicked)` —
    /// `is_active` toggling `true` proves the "new state" half of the
    /// contract, not just the id.
    #[test]
    fn clicking_a_standalone_toolbar_button_dispatches_button_clicked_with_the_flipped_state() {
        let logic = ToolbarLogic {
            toolbar: two_action_toolbar(),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 5);
        driver.render();

        // "Filter" is the first button, starting at the toolbar's own x=0.
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(1.0, 0.0),
            modifiers: Modifiers::default(),
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        // The click parks the bar's keyboard cursor on the button, so the
        // bar takes focus first.
        assert_eq!(
            dispatched.len(),
            2,
            "expected FocusChanged then the Toolbar click: {:?}",
            dispatched
        );
        assert!(
            matches!(&dispatched[0].0, UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("toolbar:main")),
            "{dispatched:?}"
        );
        assert!(
            matches!(
                &dispatched[1].0,
                UiEvent::Toolbar(
                    bar,
                    ToolbarEvent::ButtonClicked { id, is_active: true },
                ) if *bar == WidgetId::new("toolbar:main") && *id == WidgetId::new("filter")
            ),
            "expected Toolbar(toolbar:main, ButtonClicked{{id: filter, is_active: true}}): {:?}",
            dispatched
        );
    }

    /// The binding-host leg of the menu widgets' three-way event parity:
    /// a click on the first enabled button of a standalone `"toolbar"`
    /// leaf dispatches exactly the toolbar event the widget contract's own
    /// TuiDriver leg (`quadraui/tests/tui_widgets_a/widget_contract_menus_event_parity.rs`)
    /// and its `a11y::route_widget_action` leg resolve the same bar to.
    #[test]
    fn toolbar_click_matches_the_widget_contract_parity_event() {
        use quadraui::{Toolbar, ToolbarButton};

        let action = |id: &str, label: &str, enabled: bool| ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            key_hint: None,
            enabled,
            is_active: false,
            tooltip: String::new(),
        };
        let logic = ToolbarLogic {
            toolbar: Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
                action("tb:a", "A", true),
                ToolbarButton::Separator,
                action("tb:b", "B", false),
            ]),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 5);
        driver.render();
        let (x, y) = driver.find("A").expect("the first button paints");
        driver.click(x, y);

        let dispatched: Vec<UiEvent> = driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .map(|(event, _)| event.clone())
            .filter(|event| matches!(event, UiEvent::Toolbar(..)))
            .collect();
        assert_eq!(
            dispatched,
            vec![UiEvent::Toolbar(
                WidgetId::new("tb"),
                ToolbarEvent::ButtonClicked {
                    id: WidgetId::new("tb:a"),
                    is_active: true,
                },
            )]
        );
    }

    /// One `"menu_bar"` leaf decoded from its wire dict. With `echo`, the
    /// app applies every `AppMenuEvent::Changed` view back onto the
    /// descriptor (a controlled menu); without, it never touches the view
    /// (an uncontrolled one).
    struct AppMenuLogic {
        menu: RefCell<quadraui::AppMenu>,
        echo: bool,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppMenuLogic {
        fn new() -> Self {
            Self::with_echo(true)
        }

        fn with_echo(echo: bool) -> Self {
            let widget = quadraui::decode_widget(
                "menu_bar",
                serde_json::json!({
                    "id": "menubar:main",
                    "items": [
                        {"id": "menu:file", "label": "&File", "submenu": [
                            {"id": "menu:file:save", "label": {"spans": [{"text": "Save", "fg": null, "bg": null}]}},
                        ]},
                        {"id": "menu:edit", "label": "&Edit", "submenu": [
                            {"id": "menu:edit:undo", "label": {"spans": [{"text": "Undo", "fg": null, "bg": null}]}},
                        ]},
                    ],
                }),
            )
            .expect("menu_bar decodes");
            let menu = widget
                .as_any()
                .downcast_ref::<quadraui::AppMenu>()
                .expect("menu_bar decodes to the application menu")
                .clone();
            Self {
                menu: RefCell::new(menu),
                echo,
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            }
        }
    }

    impl AppLogic for AppMenuLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let mut hits = Vec::new();
            let mut widgets: HashMap<String, Rc<dyn DynWidget>> = HashMap::new();
            widgets.insert("menu_bar".to_string(), Rc::new(self.menu.borrow().clone()));
            draw_bands(backend, &widgets, &mut hits);
            crate::host::render_overlays(&self.engine, backend, hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            let seen = self.sink.borrow().dispatched.len();
            let reaction = self
                .engine
                .handle(event, backend, &mut *self.sink.borrow_mut());
            for (event, _) in self.sink.borrow().dispatched[seen..].iter() {
                match event {
                    UiEvent::AppMenu(_, change) if self.echo => {
                        self.menu.borrow_mut().apply(change)
                    }
                    _ => {}
                }
            }
            reaction.merge(Reaction::Redraw)
        }
    }

    /// The binding-host leg of the application menu's event parity: a
    /// click on "File" opens its dropdown, as the `AppMenu` view change
    /// the app echoes, and a click on "Save" in the dropdown — a popup
    /// the binding host routes to its owner — activates it and closes the
    /// menu. The TuiDriver leg
    /// (`quadraui/tests/tui_widgets_a/widget_contract_menus_event_parity.rs`) drives the
    /// same menu through the widget-contract runtime and asserts the same
    /// events.
    #[test]
    fn menu_bar_click_open_then_activate_matches_the_widget_contract_parity_events() {
        use quadraui::{AppMenuEvent, AppMenuView};

        let mut driver = TuiDriver::new(AppMenuLogic::new(), 40, 12);
        driver.render();
        let (x, y) = driver.find("File").expect("the bar paints its items");
        driver.click(x, y);
        driver.render();
        let (x, y) = driver
            .find("Save")
            .unwrap_or_else(|| panic!("the open dropdown paints its rows:\n{}", driver.screen()));
        driver.click(x, y);

        let dispatched: Vec<UiEvent> = driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .map(|(event, _)| event.clone())
            .filter(|event| matches!(event, UiEvent::AppMenu(..) | UiEvent::MenuActivated(_)))
            .collect();
        let bar = WidgetId::new("menubar:main");
        assert_eq!(
            dispatched,
            vec![
                UiEvent::AppMenu(
                    bar,
                    AppMenuEvent::Changed(AppMenuView {
                        open_item: Some(0),
                        focused_item: Some(0),
                        ..Default::default()
                    }),
                ),
                UiEvent::AppMenu(bar, AppMenuEvent::Changed(AppMenuView::default())),
                UiEvent::MenuActivated(WidgetId::new("menu:file:save")),
            ]
        );
    }

    /// An app that never echoes the menu's view still gets a working menu:
    /// a click opens the dropdown, a click on a row activates it and the
    /// menu closes, all from the view the menu keeps itself.
    #[test]
    fn an_uncontrolled_menu_bar_opens_activates_and_closes_without_an_echo() {
        let mut driver = TuiDriver::new(AppMenuLogic::with_echo(false), 40, 12);
        driver.render();
        let (x, y) = driver.find("File").expect("the bar paints its items");
        driver.click(x, y);
        driver.render();
        let (x, y) = driver
            .find("Save")
            .unwrap_or_else(|| panic!("the dropdown opens with no echo:\n{}", driver.screen()));
        driver.click(x, y);
        driver.render();
        assert!(
            driver.find("Save").is_none(),
            "the activation closes the dropdown:\n{}",
            driver.screen()
        );
        assert!(driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .any(|(event, _)| *event == UiEvent::MenuActivated(WidgetId::new("menu:file:save"))));
        assert!(
            !driver.app().menu.borrow().is_open(),
            "the app's own view is untouched"
        );
    }

    /// With the dropdown open, Escape is the popup's to answer: it closes
    /// the menu instead of reaching the focused widget, and a press outside
    /// both the bar and the dropdown closes it too.
    #[test]
    fn an_open_menu_bar_dropdown_closes_on_escape_and_on_an_outside_press() {
        let mut driver = TuiDriver::new(AppMenuLogic::new(), 40, 12);
        driver.render();
        let (x, y) = driver.find("File").expect("the bar paints its items");
        let edit = driver.find("Edit").expect("the bar paints its items");
        driver.click(x, y);
        driver.render();
        assert!(driver.app().menu.borrow().is_open());

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        driver.render();
        assert!(!driver.app().menu.borrow().is_open(), "Escape closes it");

        driver.click(edit.0, edit.1);
        driver.render();
        assert!(driver.app().menu.borrow().is_open());
        driver.click(30.0, 10.0);
        driver.render();
        assert!(
            !driver.app().menu.borrow().is_open(),
            "a press outside the bar and the dropdown closes it"
        );
    }

    /// A reusable one-frame [`AppLogic`] pairing a `menu_bar` leaf (whose
    /// one item carries a `key_equivalent`) with a `text_input` leaf, for
    /// [`ctrl_or_cmd_plus_a_menu_items_key_equivalent_activates_it_while_closed`]
    /// and
    /// [`a_focused_text_inputs_own_shortcut_still_wins_over_a_menu_key_equivalent`]
    /// below. The text input paints first, so one leading `Tab` focuses it
    /// ahead of the bar.
    struct MenuAccelLogic {
        menu: quadraui::AppMenu,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl MenuAccelLogic {
        fn new() -> Self {
            use quadraui::accelerator::{Accelerator, AcceleratorId, AcceleratorScope, KeyBinding};
            use quadraui::{AppMenu, ContextMenuItem, MenuDef};

            let copy_row = ContextMenuItem {
                id: Some(WidgetId::new("menu:edit:copy-row")),
                label: StyledText::plain("Copy Row"),
                key_equivalent: Some(Accelerator {
                    id: AcceleratorId::new("menu:edit:copy-row:key_equivalent"),
                    binding: KeyBinding::Literal("Ctrl+C".into()),
                    scope: AcceleratorScope::Global,
                    label: None,
                }),
                ..Default::default()
            };
            let save = ContextMenuItem {
                id: Some(WidgetId::new("menu:file:save")),
                label: StyledText::plain("Save"),
                key_equivalent: Some(Accelerator {
                    id: AcceleratorId::new("menu:file:save:key_equivalent"),
                    binding: KeyBinding::Literal("Ctrl+S".into()),
                    scope: AcceleratorScope::Global,
                    label: None,
                }),
                ..Default::default()
            };
            let menu = AppMenu::new(
                WidgetId::new("menubar:main"),
                vec![
                    MenuDef {
                        id: WidgetId::new("menu:file"),
                        label: "&File".into(),
                        disabled: false,
                        items: vec![save],
                    },
                    MenuDef {
                        id: WidgetId::new("menu:edit"),
                        label: "&Edit".into(),
                        disabled: false,
                        items: vec![copy_row],
                    },
                ],
            );
            Self {
                menu,
                engine: InteractionEngine::new(),
                sink: RefCell::new(RecordingSink::default()),
            }
        }
    }

    impl AppLogic for MenuAccelLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let text_input = TextInput::new(WidgetId::new("ti:1")).with_lines(vec!["hi".into()]);
            let tree = LayoutNode::Row(LayoutContainer::new(
                vec![
                    LayoutNode::Leaf(LayoutLeaf {
                        id: "ti:1".into(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "text_input",
                            widget: Rc::new(text_input),
                        },
                    }),
                    LayoutNode::Leaf(LayoutLeaf {
                        id: "menubar:main".into(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "menu_bar",
                            widget: Rc::new(self.menu.clone()),
                        },
                    }),
                ],
                Spacing::default(),
            ));
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let mut hits = Vec::new();
            paint_layout(backend, area, &tree, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    fn ctrl(key: char) -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Char(key),
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            repeat: false,
        }
    }

    fn cmd(key: char) -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Char(key),
            modifiers: Modifiers {
                cmd: true,
                ..Modifiers::default()
            },
            repeat: false,
        }
    }

    /// A raw `Ctrl+<letter>` (or, folded the same way, `Cmd+<letter>`)
    /// that matches a painted `menu_bar` item's own `key_equivalent`
    /// activates it — the same [`UiEvent::MenuActivated`] a click on that
    /// row reports — with no dropdown ever having to open, and regardless
    /// of which of the two modifiers a real keyboard sent.
    #[test]
    fn ctrl_or_cmd_plus_a_menu_items_key_equivalent_activates_it_while_closed() {
        let mut driver = TuiDriver::new(MenuAccelLogic::new(), 40, 5);
        driver.render();
        assert!(!driver.app().menu.is_open());

        driver.dispatch(ctrl('s'));
        assert!(
            driver
                .app()
                .sink
                .borrow()
                .dispatched
                .iter()
                .any(|(event, _)| *event
                    == UiEvent::MenuActivated(WidgetId::new("menu:file:save"))),
            "Ctrl+S should activate the item whose key_equivalent is \"Ctrl+S\""
        );
        assert!(!driver.app().menu.is_open(), "the dropdown never opened");

        driver.app().sink.borrow_mut().dispatched.clear();
        driver.dispatch(cmd('s'));
        assert!(
            driver
                .app()
                .sink
                .borrow()
                .dispatched
                .iter()
                .any(|(event, _)| *event
                    == UiEvent::MenuActivated(WidgetId::new("menu:file:save"))),
            "Cmd+S folds onto the same \"Ctrl+S\" key_equivalent"
        );
    }

    /// A focused `text_input` leaf's own Ctrl+C (copy) consumes the key
    /// itself ([`crate::engine`]'s generic `DynWidget` key routing gives
    /// the focused widget first claim) — it is never stolen by a menu
    /// item whose own `key_equivalent` happens to be the same chord.
    #[test]
    fn a_focused_text_inputs_own_shortcut_still_wins_over_a_menu_key_equivalent() {
        let mut driver = TuiDriver::new(MenuAccelLogic::new(), 40, 5);
        driver.press_named(NamedKey::Tab); // the text input is the first tab stop
        driver.app().sink.borrow_mut().dispatched.clear();

        driver.dispatch(ctrl('c'));

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            !dispatched
                .iter()
                .any(|(event, _)| matches!(event, UiEvent::MenuActivated(_))),
            "the focused text input's own Ctrl+C must win over the menu's \
             \"Copy Row\" key_equivalent: {dispatched:?}"
        );
    }

    /// The tooltip overlay is sized by `Tooltip`'s own measure: on a cell
    /// grid, the widest row plus border and padding columns, and the rows
    /// plus a top and bottom border.
    #[test]
    fn a_tooltip_overlay_is_sized_by_the_tooltips_own_measure() {
        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        let (backend, app) = driver.parts_mut();
        let tooltip = quadraui::Tooltip::new(WidgetId::new("tip"), "abc");
        let layout = app
            .engine
            .tooltip_layout(backend, &tooltip, Rect::new(5.0, 5.0, 1.0, 1.0));
        assert_eq!((layout.bounds.width, layout.bounds.height), (6.0, 3.0));
    }

    /// [`InteractionEngine::tooltip_layout`]'s anchor margin: a whole
    /// row on a cell grid (TUI's own smallest unit — see the test above
    /// for the real `tooltip_layout` call that resolves to it), but a
    /// few pixels — not a whole text line — on a pixel backend, so a
    /// `Toolbar` button's painted-pill anchor doesn't push the tooltip
    /// past the bottom of a band taller than the button and over
    /// whatever sits directly under it.
    #[test]
    fn tooltip_anchor_margin_is_a_row_on_cells_but_a_few_pixels_on_pixel_backends() {
        assert_eq!(tooltip_anchor_margin(true, 1.0), 1.0);
        let pixel_margin = tooltip_anchor_margin(false, 20.0);
        assert_eq!(pixel_margin, 4.0);
        assert!(
            pixel_margin < 20.0,
            "the pixel-backend margin must be smaller than a whole text line, got {pixel_margin}"
        );
    }

    /// The binding-host leg of the context menu's event parity: a click
    /// on a popup row opened through [`InteractionEngine::open_context_menu`]
    /// dispatches the `UiEvent::ContextMenuItemActivated` the widget
    /// contract's TuiDriver and `a11y::route_widget_action` legs resolve
    /// the same row to.
    #[test]
    fn context_menu_click_matches_the_widget_contract_parity_event() {
        use quadraui::ContextMenuItem;

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        {
            let (backend, app) = driver.parts_mut();
            let item = |id: &str, label: &str| ContextMenuItem {
                id: Some(WidgetId::new(id)),
                label: quadraui::types::StyledText::plain(label),
                ..Default::default()
            };
            app.engine.open_context_menu(
                vec![item("copy", "Copy"), item("paste", "Paste")],
                Point::new(1.0, 1.0),
                backend,
            );
        }
        driver.render();
        let (x, y) = driver.find("Copy").expect("the popup paints its rows");
        driver.click(x, y);

        let dispatched: Vec<UiEvent> = driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .map(|(event, _)| event.clone())
            .collect();
        assert_eq!(
            dispatched,
            vec![UiEvent::ContextMenuItemActivated(WidgetId::new("copy"))]
        );
    }

    /// An outside click (through the full `TuiDriver` pipeline) dismisses a
    /// context menu with only `ContextMenuDismissed`, as Escape does.
    #[test]
    fn context_menu_outside_click_dismisses_without_a_stray_palette_event() {
        use quadraui::ContextMenuItem;

        let logic = MinimalLogic {
            button: Button::new(WidgetId::new("go"), "Go"),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 20);
        {
            let (backend, app) = driver.parts_mut();
            let item = |id: &str, label: &str| ContextMenuItem {
                id: Some(WidgetId::new(id)),
                label: quadraui::types::StyledText::plain(label),
                ..Default::default()
            };
            app.engine.open_context_menu(
                vec![item("copy", "Copy"), item("paste", "Paste")],
                Point::new(1.0, 1.0),
                backend,
            );
        }
        driver.render();
        // Well outside the popup's own small bounds.
        driver.click(35.0, 18.0);

        let sink = driver.app().sink.borrow();
        let dispatched: Vec<&UiEvent> = sink.dispatched.iter().map(|(e, _)| e).collect();
        assert_eq!(dispatched, vec![&UiEvent::ContextMenuDismissed]);
    }

    /// Tab must land focus on a standalone toolbar (a focus stop whenever
    /// it has at least one enabled `Action`), the arrow keys move the
    /// bar's own keyboard cursor, and Enter activates the button under it
    /// — the same `UiEvent::Toolbar(ButtonClicked)` shape a mouse click
    /// produces.
    #[test]
    fn tab_focuses_a_toolbar_and_enter_activates_its_focused_button() {
        let logic = ToolbarLogic {
            toolbar: two_action_toolbar(),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 5);
        driver.render();

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        {
            let dispatched = &driver.app().sink.borrow().dispatched;
            assert!(
                dispatched.iter().any(|(event, _)| matches!(
                    event,
                    UiEvent::FocusChanged(Some(id)) if *id == WidgetId::new("toolbar:main")
                )),
                "Tab must focus the toolbar (its only tab stop): {:?}",
                dispatched
            );
        }

        // The first arrow press parks the cursor on the first button, the
        // second moves it to "Reset".
        for key in [NamedKey::Right, NamedKey::Right, NamedKey::Enter] {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(key),
                modifiers: Modifiers::default(),
                repeat: false,
            });
        }

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::Toolbar(
                    bar,
                    ToolbarEvent::ButtonClicked { id, is_active: true },
                ) if *bar == WidgetId::new("toolbar:main") && *id == WidgetId::new("reset")
            )),
            "Enter on the focused toolbar must activate button 1 (reset): {:?}",
            dispatched
        );
    }

    /// `message_dialog_options_from_buttons` carries each button's
    /// `DialogButton::spec` through to the built `MessageDialogButton`
    /// unchanged — it must not silently drop it the way it used to.
    #[test]
    fn message_dialog_options_from_buttons_carries_spec_through() {
        use quadraui::{ButtonSpec, ButtonVariant, DialogButton};

        let mut spec = ButtonSpec::new("Delete");
        spec.variant = ButtonVariant::Danger;
        let buttons = vec![DialogButton {
            id: WidgetId::new("delete"),
            label: "Delete".to_string(),
            is_default: true,
            is_cancel: false,
            tint: None,
            spec: Some(spec.clone()),
        }];
        let opts = super::message_dialog_options_from_buttons(
            "T".to_string(),
            "B".to_string(),
            buttons,
            None,
        )
        .expect("no tint set — must be accepted");
        assert_eq!(opts.buttons[0].spec, Some(spec));
    }

    /// A button with no `spec` override still builds cleanly, with
    /// `MessageDialogButton::spec` left `None`.
    #[test]
    fn message_dialog_options_from_buttons_leaves_spec_none_by_default() {
        use quadraui::DialogButton;

        let buttons = vec![DialogButton {
            id: WidgetId::new("ok"),
            label: "OK".to_string(),
            is_default: true,
            is_cancel: false,
            tint: None,
            spec: None,
        }];
        let opts = super::message_dialog_options_from_buttons(
            "T".to_string(),
            "B".to_string(),
            buttons,
            None,
        )
        .expect("no tint set — must be accepted");
        assert_eq!(opts.buttons[0].spec, None);
    }

    /// A column of `count` buttons, labelled `"0"`..`"{count - 1}"` by
    /// index — mirrors `crate::render::tests::button_column` /
    /// `crate::host::tests::ScrollLeafLogic`'s own content builder, the
    /// shared content every vertical-axis `LayoutNode::Scroll` input test
    /// below stacks.
    fn button_column(count: usize) -> LayoutNode {
        LayoutNode::Column(LayoutContainer::new(
            (0..count)
                .map(|i| {
                    let label = i.to_string();
                    LayoutNode::Leaf(LayoutLeaf {
                        id: label.clone(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(WidgetId::new(label.clone()), label)),
                        },
                    })
                })
                .collect(),
            Spacing::default(),
        ))
    }

    /// [`button_column`]'s horizontal-axis counterpart: a `Row` of `count`
    /// buttons, same labelling — the content a horizontal-axis
    /// `LayoutNode::Scroll` input test stacks.
    fn button_row(count: usize) -> LayoutNode {
        LayoutNode::Row(LayoutContainer::new(
            (0..count)
                .map(|i| {
                    let label = i.to_string();
                    LayoutNode::Leaf(LayoutLeaf {
                        id: label.clone(),
                        descriptor: LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(WidgetId::new(label.clone()), label)),
                        },
                    })
                })
                .collect(),
            Spacing::default(),
        ))
    }

    /// An [`AppLogic`] whose `render`/`handle` go through
    /// [`InteractionEngine`] exactly the way [`MinimalLogic`] does, hosting
    /// a `LayoutNode::Scroll` around [`button_column`] (vertical `axis`)
    /// or [`button_row`] (horizontal) instead of a bare `Button` — the
    /// issue's own acceptance scenario (40 buttons, a 10-row viewport)
    /// driven through the full `event -> hit -> semantic` pipeline, not
    /// just [`crate::render::paint_layout`]/
    /// [`crate::host::resolve_layout_node`] called directly the way
    /// `crate::render::tests::ScrollButtonsLogic`/
    /// `crate::host::tests::ScrollLeafLogic` already cover.
    struct ScrollLogic {
        button_count: usize,
        offset: Option<f32>,
        axis: ScrollAxis,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for ScrollLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let content = match self.axis {
                ScrollAxis::Vertical => button_column(self.button_count),
                ScrollAxis::Horizontal => button_row(self.button_count),
            };
            let mut node = LayoutNode::Scroll(LayoutScroll {
                id: "scroll".to_string(),
                axis: self.axis,
                offset: self.offset,
                content: Box::new(content),
                spacing: Spacing::default(),
                show_scrollbar: None,
            });
            resolve_layout_node(&self.engine, backend, area, &mut node);
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// [`scroll_driver`]'s horizontal-axis counterpart — same
    /// `button_count`/`offset` contract, [`button_row`] content, through
    /// the same 20-column viewport (each button is 5 columns wide per
    /// [`crate::render::natural_size`]'s `Button` arm at `char_width() <=
    /// 1.0`, so the viewport shows 4 at a time).
    fn horizontal_scroll_driver(
        button_count: usize,
        offset: Option<f32>,
    ) -> TuiDriver<ScrollLogic> {
        let logic = ScrollLogic {
            button_count,
            offset,
            axis: ScrollAxis::Horizontal,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        TuiDriver::new(logic, 20, 10)
    }

    /// A vertical-axis `Scroll` content tree a page-key scoping test
    /// needs: a focused leaf other than a plain `Button` mixed in among
    /// enough of them that the enclosing `Scroll` has room to scroll
    /// (`max_offset > 0`) — proving a page key reaches that leaf's own
    /// handling rather than paging the container just because a `Scroll`
    /// COULD page. `leaf` is placed first (row 0, so it starts visible at
    /// a zero offset) and `tail_buttons` fills out the rest.
    fn leaf_then_buttons_column(leaf: LayoutNode, tail_buttons: usize) -> LayoutNode {
        let mut children = vec![leaf];
        children.extend((0..tail_buttons).map(|i| {
            let label = i.to_string();
            LayoutNode::Leaf(LayoutLeaf {
                id: label.clone(),
                descriptor: LeafDescriptor::Widget {
                    kind: "button",
                    widget: Rc::new(Button::new(WidgetId::new(label.clone()), label)),
                },
            })
        }));
        LayoutNode::Column(LayoutContainer::new(children, Spacing::default()))
    }

    /// [`leaf_then_buttons_column`]'s content: a focused `TextInput`
    /// (id `"input"`, one line `"hello"`, cursor at column 0) followed by
    /// 14 buttons — 15 rows total in a 10-row viewport, so the enclosing
    /// `Scroll` has 5 rows of room to page.
    fn text_input_then_buttons_column() -> LayoutNode {
        let text_input = TextInput::new(WidgetId::new("input"))
            .with_lines(vec!["hello".to_string()])
            .with_cursor_col(0);
        leaf_then_buttons_column(
            LayoutNode::Leaf(LayoutLeaf {
                id: "input".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "text_input",
                    widget: Rc::new(text_input),
                },
            }),
            14,
        )
    }

    /// A focusable one-line `"text_display"` leaf `log` above 14 buttons.
    fn text_display_then_buttons_column() -> LayoutNode {
        let text_display = TextDisplay {
            id: WidgetId::new("log"),
            lines: vec![TextDisplayLine {
                spans: vec![StyledSpan::plain("line 0")],
                decoration: Default::default(),
                timestamp: None,
            }],
            scroll_offset: 0,
            items_window: None,
            auto_scroll: false,
            max_lines: 0,
            has_focus: false,
            title: None,
            show_scrollbar: false,
        };
        leaf_then_buttons_column(
            LayoutNode::Leaf(LayoutLeaf {
                id: "log".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "text_display",
                    widget: Rc::new(text_display),
                },
            }),
            14,
        )
    }

    /// An [`AppLogic`] hosting a vertical `LayoutNode::Scroll` around
    /// whatever `content_builder` returns — [`ScrollLogic`]'s own
    /// button-only content can't host a `TextInput`/`TextDisplay` leaf,
    /// which the page-key scoping tests need mixed in among buttons.
    struct ScrollWithLeafLogic {
        content_builder: fn() -> LayoutNode,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for ScrollWithLeafLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let mut node = LayoutNode::Scroll(LayoutScroll {
                id: "scroll".to_string(),
                axis: ScrollAxis::Vertical,
                offset: None,
                content: Box::new((self.content_builder)()),
                spacing: Spacing::default(),
                show_scrollbar: None,
            });
            resolve_layout_node(&self.engine, backend, area, &mut node);
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// Builds a [`ScrollWithLeafLogic`] and drives it through a 10-row
    /// [`TuiDriver`], mirroring [`scroll_driver`].
    fn scroll_with_leaf_driver(
        content_builder: fn() -> LayoutNode,
    ) -> TuiDriver<ScrollWithLeafLogic> {
        let logic = ScrollWithLeafLogic {
            content_builder,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        TuiDriver::new(logic, 20, 10)
    }

    fn painted_button_ids(hits: &[PaintedHit]) -> Vec<String> {
        hits.iter()
            .filter_map(|hit| match hit {
                PaintedHit::Widget { id, widget, .. } if widget.as_any().is::<Button>() => {
                    Some(id.as_str().to_string())
                }
                _ => None,
            })
            .collect()
    }

    /// A wheel `Scroll` over an uncontrolled `Scroll` container moves its
    /// own stored offset — 40 buttons, a 10-row viewport, 5 notches down
    /// (`ScrollDelta::new(0.0, 5.0)`, one row per notch at TUI's
    /// `line_height() == 1.0`) must bring button `"5"` to the top of the
    /// viewport.
    #[test]
    fn wheel_scroll_over_an_uncontrolled_scroll_container_moves_its_own_offset() {
        let mut driver = scroll_driver(40, None);
        driver.render();
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: ScrollDelta::new(0.0, 5.0),
            position: Point { x: 0.0, y: 0.0 },
        });
        driver.render();
        let hits = driver.app().engine.hit_map();
        let want: Vec<String> = (5..15).map(|i| i.to_string()).collect();
        assert_eq!(painted_button_ids(&hits), want);
    }

    /// PageDown with focus on a button inside an uncontrolled `Scroll`
    /// scrolls the container by one viewport (10 rows), landing button
    /// `"10"` at the top — then a `MouseDown` at the viewport's own
    /// top-left row resolves to that same button, matching the issue's
    /// own "click the button now at the top, and see the right id"
    /// acceptance step.
    #[test]
    fn page_down_scrolls_the_container_and_the_button_now_on_top_is_clickable() {
        let mut driver = scroll_driver(40, None);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            assert!(
                backend.set_focus(Some(WidgetId::new("0"))),
                "button \"0\" is a tab stop and must accept focus"
            );
        }
        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::PageDown),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        driver.render();
        {
            let hits = driver.app().engine.hit_map();
            let want: Vec<String> = (10..20).map(|i| i.to_string()).collect();
            assert_eq!(painted_button_ids(&hits), want);
        }

        driver.app().sink.borrow_mut().dispatched.clear();
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            position: Point { x: 0.0, y: 0.0 },
        });
        let clicked = driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .find_map(|(event, _detail)| match event {
                UiEvent::ButtonActivated { widget } => Some(widget.as_str().to_string()),
                _ => None,
            });
        assert_eq!(
            clicked,
            Some("10".to_string()),
            "the button now painted at the viewport's top must be the one that gets clicked"
        );
    }

    /// Dragging an uncontrolled `Scroll`'s scrollbar thumb all the way to
    /// the bottom of its track brings the LAST button into view, matching
    /// the issue's own "drag the thumb to the bottom and get the last
    /// button visible" acceptance step.
    #[test]
    fn dragging_the_scroll_thumb_to_the_bottom_reveals_the_last_button() {
        let mut driver = scroll_driver(40, None);
        driver.render();
        let track = {
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    PaintedHit::Scroll {
                        id,
                        scrollbar: Some(scrollbar),
                        ..
                    } if *id == WidgetId::new("scroll") => Some(scrollbar.track),
                    _ => None,
                })
                .expect("40 buttons in a 10-row viewport must paint a scrollbar")
        };

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            position: Point {
                x: track.x,
                y: track.y,
            },
        });
        driver.dispatch(UiEvent::MouseMoved {
            position: Point {
                x: track.x,
                y: track.y + track.height,
            },
            buttons: quadraui::ButtonMask {
                left: true,
                ..Default::default()
            },
        });
        driver.dispatch(UiEvent::MouseUp {
            widget: None,
            button: MouseButton::Left,
            position: Point {
                x: track.x,
                y: track.y + track.height,
            },
        });
        driver.render();

        let hits = driver.app().engine.hit_map();
        let painted = painted_button_ids(&hits);
        assert_eq!(
            painted.last(),
            Some(&"39".to_string()),
            "dragging the thumb to the bottom of the track must reveal the last button: {painted:?}"
        );
    }

    /// A controlled `Scroll` (descriptor pins `offset`) never actually
    /// moves from a wheel `Scroll` — the pinned value wins again the
    /// moment the next frame re-resolves it — but the engine still emits
    /// `ScrollOffsetChanged` for the app to see, matching the issue's own
    /// "a controlled offset does not move without the app's say-so but
    /// still emits `ScrollOffsetChanged`" acceptance step.
    #[test]
    fn controlled_scroll_offset_is_pinned_but_still_emits_scroll_offset_changed() {
        let mut driver = scroll_driver(40, Some(20.0));
        driver.render();
        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: ScrollDelta::new(0.0, 5.0),
            position: Point { x: 0.0, y: 0.0 },
        });

        let emitted =
            driver
                .app()
                .sink
                .borrow()
                .dispatched
                .iter()
                .find_map(|(event, _)| match event {
                    UiEvent::ScrollOffsetChanged { widget, new_offset }
                        if *widget == WidgetId::new("scroll") =>
                    {
                        Some(*new_offset)
                    }
                    _ => None,
                });
        assert_eq!(
            emitted,
            Some(25),
            "a wheel scroll over a controlled Scroll must still emit ScrollOffsetChanged: {:?}",
            emitted
        );

        driver.render();
        let hits = driver.app().engine.hit_map();
        let want: Vec<String> = (20..30).map(|i| i.to_string()).collect();
        assert_eq!(
            painted_button_ids(&hits),
            want,
            "a controlled offset must stay pinned at the descriptor's own value"
        );
    }

    /// A directly-dispatched `UiEvent::FocusChanged` — the shape a
    /// binding's own Tab-cycling sends straight into `AppLogic::handle`,
    /// never going through this engine's click-to-focus bookkeeping —
    /// still scrolls an uncontrolled `Scroll` so the newly-focused child
    /// (button `"25"`, scrolled fully out of the initial `[0, 10)`
    /// viewport) ends up fully visible.
    #[test]
    fn a_direct_focus_changed_event_scrolls_the_newly_focused_child_into_view() {
        let mut driver = scroll_driver(40, None);
        driver.render();
        {
            let hits = driver.app().engine.hit_map();
            let want: Vec<String> = (0..10).map(|i| i.to_string()).collect();
            assert_eq!(painted_button_ids(&hits), want);
        }

        driver.dispatch(UiEvent::FocusChanged(Some(WidgetId::new("25"))));
        driver.render();

        let hits = driver.app().engine.hit_map();
        let painted = painted_button_ids(&hits);
        assert!(
            painted.contains(&"25".to_string()),
            "button \"25\" must now be painted (hence visible) after receiving focus: {painted:?}"
        );
    }

    /// A horizontal-axis `Scroll` routes a wheel's `delta.x` and a thumb
    /// drag's `position.x` the same way the vertical tests above exercise
    /// `delta.y`/`position.y` — covering `ScrollDrag::axis`, the
    /// `position.x` continuation in the drag-move branch, `char_width()`
    /// as the horizontal wheel step, and `scrollbar.axis` in the
    /// thumb-arming path, none of which any other test here reaches.
    #[test]
    fn horizontal_scroll_routes_wheel_and_thumb_drag_through_delta_x_and_position_x() {
        let mut driver = horizontal_scroll_driver(8, None);
        driver.render();
        let initial = painted_button_ids(&driver.app().engine.hit_map());
        assert_eq!(
            initial.first(),
            Some(&"0".to_string()),
            "must start scrolled to the first button: {initial:?}"
        );

        driver.dispatch(UiEvent::Scroll {
            widget: None,
            delta: ScrollDelta::new(5.0, 0.0),
            position: Point { x: 0.0, y: 0.0 },
        });
        driver.render();
        let after_wheel = painted_button_ids(&driver.app().engine.hit_map());
        assert_ne!(
            after_wheel.first(),
            Some(&"0".to_string()),
            "a horizontal wheel delta.x must move the container's own offset: {after_wheel:?}"
        );

        let scrollbar = {
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    PaintedHit::Scroll {
                        id,
                        scrollbar: Some(scrollbar),
                        ..
                    } if *id == WidgetId::new("scroll") => Some(scrollbar.clone()),
                    _ => None,
                })
                .expect("8 buttons wider than a 20-column viewport must paint a scrollbar")
        };
        assert_eq!(scrollbar.axis, ScrollAxis::Horizontal);

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            position: Point {
                x: scrollbar.track.x + scrollbar.thumb_start,
                y: scrollbar.track.y,
            },
        });
        driver.dispatch(UiEvent::MouseMoved {
            position: Point {
                x: scrollbar.track.x + scrollbar.track.width,
                y: scrollbar.track.y,
            },
            buttons: quadraui::ButtonMask {
                left: true,
                ..Default::default()
            },
        });
        driver.dispatch(UiEvent::MouseUp {
            widget: None,
            button: MouseButton::Left,
            position: Point {
                x: scrollbar.track.x + scrollbar.track.width,
                y: scrollbar.track.y,
            },
        });
        driver.render();

        let hits = driver.app().engine.hit_map();
        let painted = painted_button_ids(&hits);
        assert_eq!(
            painted.last(),
            Some(&"7".to_string()),
            "dragging the thumb to the end of a horizontal track must reveal the last button: {painted:?}"
        );
    }

    /// A press on a `Scroll`'s own scrollbar track (not the thumb) pages
    /// by one viewport — the `HitDetail::ScrollScrollbarTrackBefore`/
    /// `TrackAfter` arm, otherwise exercised by no test here. Pressing
    /// below the thumb (`PressZone::After`, with the thumb starting at
    /// the track's top since the container starts unscrolled) must page
    /// the container down by one viewport, bringing button `"10"` to the
    /// top — mirroring [`dragging_the_scroll_thumb_to_the_bottom_reveals_the_last_button`]'s
    /// own track lookup, but clicking (not dragging) a point past the
    /// thumb's end instead of on it.
    #[test]
    fn pressing_the_scroll_track_after_the_thumb_pages_down_by_one_viewport() {
        let mut driver = scroll_driver(40, None);
        driver.render();
        let track = {
            let hits = driver.app().engine.hit_map();
            hits.iter()
                .find_map(|hit| match hit {
                    PaintedHit::Scroll {
                        id,
                        scrollbar: Some(scrollbar),
                        ..
                    } if *id == WidgetId::new("scroll") => Some(scrollbar.track),
                    _ => None,
                })
                .expect("40 buttons in a 10-row viewport must paint a scrollbar")
        };

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            position: Point {
                x: track.x,
                y: track.y + track.height - 0.5,
            },
        });
        driver.render();

        let hits = driver.app().engine.hit_map();
        let want: Vec<String> = (10..20).map(|i| i.to_string()).collect();
        assert_eq!(
            painted_button_ids(&hits),
            want,
            "pressing the track after the thumb must page the container down by one viewport"
        );
    }

    /// `End` on a focused `TextInput` that is a direct child of a `Scroll`
    /// with room to page (`max_offset > 0`) must move the caret, never
    /// page the enclosing container: the widget's own `Interactive::handle`
    /// claims the key before the container's page-key routing runs. The
    /// `TextInput` starts with its cursor at column 0 of a non-empty line,
    /// so `End` is a real cursor move, and a character typed next lands
    /// after the last one.
    #[test]
    fn end_on_a_focused_text_input_inside_a_scroll_moves_the_caret_not_the_scroll() {
        let mut driver = scroll_with_leaf_driver(text_input_then_buttons_column);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("input")));
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::End),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let sink = driver.app().sink.borrow();
        assert!(
            !sink
                .dispatched
                .iter()
                .any(|(event, _)| matches!(event, UiEvent::ScrollOffsetChanged { .. })),
            "End on a focused TextInput inside a Scroll must never page the container: {:?}",
            sink.dispatched
        );
        drop(sink);
        driver.dispatch(UiEvent::CharTyped('!'));
        let sink = driver.app().sink.borrow();
        assert!(
            sink.dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::Form(_, quadraui::FormEvent::TextInputChanged { value, .. })
                    if value == "hello!"
            )),
            "End must have moved the caret to the end of the line: {:?}",
            sink.dispatched
        );
    }

    /// A standalone `"text_input"` leaf whose `render` rebuilds the
    /// descriptor from `value` every frame but — unlike every other
    /// `AppLogic` in this module's own test suite, and unlike a
    /// well-behaved real binding — deliberately never echoes
    /// `TextInput::has_focus` back as `true` once the engine focuses it.
    /// Regression fixture for the "engine focus is authoritative,
    /// `has_focus` is cosmetic" contract: key routing for a focused
    /// `"text_input"`/`"password"`/`"textarea"` leaf is keyed entirely by
    /// `backend.focus_tree().focused_id()`
    /// ([`InteractionEngine::dispatch_dyn_widget_key`]), never by the
    /// descriptor's own `has_focus` field, so a host that never echoes it
    /// still keeps every keystroke reaching the widget's own state and
    /// being applied to `value` via `FormEvent::TextInputChanged`.
    struct NeverEchoesFocusTextInputLogic {
        value: RefCell<String>,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for NeverEchoesFocusTextInputLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let text_input = TextInput::new(WidgetId::new("input"))
                .with_lines(vec![self.value.borrow().clone()])
                .with_cursor_col(self.value.borrow().chars().count());
            let node = LayoutNode::Leaf(LayoutLeaf {
                id: "input".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "text_input",
                    widget: std::rc::Rc::new(text_input),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            let r = self
                .engine
                .handle(event, backend, &mut *self.sink.borrow_mut());
            let dispatched = self.sink.borrow().dispatched.clone();
            for (ev, _) in dispatched {
                if let UiEvent::Form(_, quadraui::FormEvent::TextInputChanged { value, .. }) = ev {
                    *self.value.borrow_mut() = value;
                }
            }
            r
        }
    }

    /// Three keystrokes into a `"text_input"` leaf the engine already
    /// focuses (via a direct `backend.set_focus`, mirroring a host's own
    /// click-to-focus or Tab-cycling outcome) must all land, in order,
    /// even though [`NeverEchoesFocusTextInputLogic::render`] never once
    /// echoes `has_focus: true` back onto the descriptor across the three
    /// re-renders between them. A regression on the "has_focus gates
    /// routing" shape this guards against would drop every keystroke
    /// after the first — see this test's own fixture doc.
    #[test]
    fn typing_into_a_focused_text_input_never_drops_a_key_when_has_focus_is_never_echoed() {
        let logic = NeverEchoesFocusTextInputLogic {
            value: RefCell::new(String::new()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 5);
        driver.render();

        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("input")));
        }
        driver.render();

        for ch in ['a', 'b', 'c'] {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Char(ch),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            driver.render();
        }

        assert_eq!(
            *driver.app().value.borrow(),
            "abc",
            "every keystroke must land even though has_focus is never echoed back: {:?}",
            driver.app().sink.borrow().dispatched
        );
    }

    /// Same contract as
    /// [`typing_into_a_focused_text_input_never_drops_a_key_when_has_focus_is_never_echoed`],
    /// but focusing the input through a real `MouseDown` click-to-focus
    /// (exercising `InteractionEngine::handle`'s own focus-setting path)
    /// rather than a direct `backend.set_focus` — the two keystrokes right
    /// after the click must still both land.
    #[test]
    fn click_to_focus_a_text_input_then_typing_never_drops_a_key_when_has_focus_is_never_echoed() {
        let logic = NeverEchoesFocusTextInputLogic {
            value: RefCell::new(String::new()),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 5);
        driver.render();

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(1.0, 0.0),
            modifiers: Modifiers::default(),
        });
        driver.render();

        for ch in ['x', 'y'] {
            driver.dispatch(UiEvent::KeyPressed {
                key: Key::Char(ch),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            driver.render();
        }

        assert_eq!(
            *driver.app().value.borrow(),
            "xy",
            "every keystroke after click-to-focus must land even though has_focus is \
             never echoed back: {:?}",
            driver.app().sink.borrow().dispatched
        );
    }

    // ─── Scripted widgets on the generic widget routing ───
    //
    // A `ScriptWidget` built directly in Rust test code (mirroring
    // `crate::scripted`'s own `Swatch` test widget — no real binding
    // callback object anywhere in scope), placed in a generic widget leaf
    // and driven through a real `InteractionEngine::handle`, proving a
    // region click and a focused key press both reach the script's own
    // `on_event` through `DynWidget::handle`, with no `W`-specific code in
    // `hit.rs`/`semantic.rs`/`engine.rs`.

    /// Records every call [`ScriptWidget::on_event`] receives into `log`,
    /// so a test can assert exactly what reached it. One region (its own
    /// right half, same shape `crate::scripted`'s own `Swatch` test
    /// widget uses) — everything else is the minimum `ScriptWidget` needs
    /// to paint/measure at all.
    struct RecordingScriptWidget {
        log: Rc<RefCell<Vec<&'static str>>>,
    }

    impl crate::scripted::ScriptWidget for RecordingScriptWidget {
        fn measure(
            &self,
            _ctx: &quadraui::primitive::LayoutCtx,
            constraints: crate::scripted::ScriptedConstraints,
        ) -> crate::scripted::ScriptedSize {
            crate::scripted::ScriptedSize {
                width: constraints.max_width.unwrap_or(10.0),
                height: constraints.max_height.unwrap_or(4.0),
            }
        }

        fn paint(
            &self,
            _ctx: &quadraui::primitive::LayoutCtx,
            _props: &crate::scripted::ScriptedProps,
            rect: Rect,
        ) -> crate::scripted::ScriptedPaint {
            crate::scripted::ScriptedPaint {
                ops: Vec::new(),
                regions: vec![quadraui::CanvasRegion {
                    id: WidgetId::new("widget:region"),
                    rect: Rect::new(rect.width / 2.0, 0.0, rect.width / 2.0, rect.height),
                    cursor: None,
                }],
            }
        }

        fn on_event(
            &self,
            event: &crate::scripted::ScriptedInputEvent,
            _props: &crate::scripted::ScriptedProps,
            _state: &crate::scripted::ScriptedState,
        ) -> bool {
            match event {
                crate::scripted::ScriptedInputEvent::Canvas(
                    quadraui::CanvasEvent::RegionClicked { .. },
                ) => {
                    self.log.borrow_mut().push("clicked");
                    true
                }
                crate::scripted::ScriptedInputEvent::Key(_) => {
                    self.log.borrow_mut().push("key");
                    true
                }
                _ => false,
            }
        }
    }

    /// An [`AppLogic`] hosting exactly one `"widget"` leaf wrapping a
    /// [`crate::scripted::ScriptedPrimitive<RecordingScriptWidget>`] —
    /// built directly rather than decoded, the same way a binding's own
    /// render pass splices one in.
    struct ScriptedWidgetLogic {
        primitive: crate::scripted::ScriptedPrimitive<RecordingScriptWidget>,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for ScriptedWidgetLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let viewport = backend.viewport();
            let area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
            let node = LayoutNode::Leaf(LayoutLeaf {
                id: "widget".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: crate::scripted::SCRIPTED_WIDGET_KIND,
                    widget: Rc::new(self.primitive.clone()),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A `MouseDown` landing on the scripted widget's declared region
    /// reaches the script's own `on_event` through the generic widget
    /// routing, and the app receives the same `UiEvent::Canvas` region
    /// click a `Canvas` leaf reports. A focused `KeyPressed` afterward
    /// reaches the script too, and — since the script lets keys travel on —
    /// the app still receives the key press, with a repaint requested.
    #[test]
    fn scripted_widget_region_click_and_focused_key_both_forward_to_its_own_on_event() {
        let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
        let primitive = crate::scripted::ScriptedPrimitive::new(
            WidgetId::new("widget"),
            RecordingScriptWidget { log: log.clone() },
            true,
        );
        let logic = ScriptedWidgetLogic {
            primitive,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 10, 4);
        driver.render();

        // `RecordingScriptWidget::paint`'s region covers the right half
        // of a 10x4 TUI viewport: x in [5, 10), y in [0, 4).
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            position: Point::new(8.0, 2.0),
        });
        assert_eq!(
            log.borrow().as_slice(),
            ["clicked"],
            "a region click must reach the script's own on_event exactly once"
        );
        assert!(
            driver
                .app()
                .sink
                .borrow()
                .dispatched
                .iter()
                .any(|(event, _)| *event
                    == UiEvent::Canvas(
                        WidgetId::new("widget"),
                        quadraui::CanvasEvent::RegionClicked {
                            region: WidgetId::new("widget:region"),
                            button: MouseButton::Left,
                            modifiers: Modifiers::default(),
                            x: 8.0,
                            y: 2.0,
                        },
                    )),
            "{:?}",
            driver.app().sink.borrow().dispatched
        );

        // The `MouseDown` above already click-to-focused the widget (its
        // `FocusSpec::Stop`, since it was built `focusable: true`) — so
        // this `KeyPressed` reaches it with no further focus bookkeeping
        // needed.
        {
            let (backend, _app) = driver.parts_mut();
            assert_eq!(
                backend.focus_tree().focused_id().copied(),
                Some(WidgetId::new("widget")),
                "the click above must have already focused the widget"
            );
        }
        let key = UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        };
        let reaction = driver.dispatch(key.clone());
        assert_eq!(
            log.borrow().as_slice(),
            ["clicked", "key"],
            "a key press while focused must also reach the script's own on_event"
        );
        assert_eq!(
            driver
                .app()
                .sink
                .borrow()
                .dispatched
                .last()
                .map(|(event, _)| event),
            Some(&key)
        );
        assert_eq!(reaction, Reaction::Redraw);
    }

    /// A `MouseDown` landing OUTSIDE the scripted widget's declared
    /// region (but still inside its own body) never reaches the script's
    /// `on_event`, mirroring a real `Canvas` leaf's own "outside every
    /// declared region" posture.
    #[test]
    fn a_click_outside_every_declared_region_never_reaches_on_event() {
        let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
        let primitive = crate::scripted::ScriptedPrimitive::new(
            WidgetId::new("widget"),
            RecordingScriptWidget { log: log.clone() },
            true,
        );
        let logic = ScriptedWidgetLogic {
            primitive,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 10, 4);
        driver.render();

        // The left half (x in [0, 5)) is inside the widget's own body but
        // outside its one declared region.
        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            position: Point::new(1.0, 2.0),
        });
        assert!(
            log.borrow().is_empty(),
            "a click outside every declared region must never reach on_event: {:?}",
            log.borrow()
        );
    }

    #[test]
    fn theme_token_looks_up_a_colour_field_by_name() {
        let theme = quadraui::Theme::default();
        let looked_up = theme_token(&theme, "accent_fg").expect("accent_fg is a real field");
        let expected = serde_json::to_value(theme.accent_fg).unwrap();
        assert_eq!(looked_up, expected);
    }

    #[test]
    fn theme_token_switches_value_when_the_theme_switches() {
        let dark = quadraui::Theme::default();
        let light = quadraui::Theme::light_default();
        assert_ne!(
            theme_token(&dark, "background"),
            theme_token(&light, "background"),
            "the dark and light default palettes disagree on `background`, so the looked-up \
             token must disagree too"
        );
    }

    #[test]
    fn theme_token_returns_none_for_an_unknown_name() {
        let theme = quadraui::Theme::default();
        assert_eq!(theme_token(&theme, "not_a_real_field"), None);
    }

    #[test]
    fn style_token_looks_up_a_geometry_field_by_name() {
        let style = quadraui::Style::default();
        let looked_up =
            style_token(&style, "focus_ring_width").expect("focus_ring_width is a real field");
        assert_eq!(looked_up, serde_json::json!(style.focus_ring_width));
    }

    #[test]
    fn style_token_returns_none_for_an_unknown_name() {
        let style = quadraui::Style::default();
        assert_eq!(style_token(&style, "not_a_real_field"), None);
    }

    /// [`InteractionEngine::set_drag_roles`]/[`InteractionEngine::drag_roles`]'s
    /// whole contract: a fresh engine has none, `set_drag_roles` makes
    /// them readable back verbatim, and a later call replaces the table
    /// wholesale (an id dropped from the new call disappears, mirroring
    /// [`InteractionEngine::set_hits`]'s own "replaced every frame, not
    /// merged" lifecycle for [`InteractionEngine::hit_map`]).
    #[test]
    fn set_drag_roles_replaces_the_retained_table_wholesale_each_call() {
        use crate::wire::DragRole;

        let engine = InteractionEngine::new();
        assert!(
            engine.drag_roles().is_empty(),
            "a fresh engine has no drag roles until set_drag_roles is called"
        );

        let mut first = HashMap::new();
        first.insert(
            WidgetId::new("drag1"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        );
        first.insert(
            WidgetId::new("drop1"),
            DragRole {
                draggable: false,
                drop_target: true,
                ..DragRole::default()
            },
        );
        engine.set_drag_roles(first);
        assert_eq!(
            engine.drag_roles().get(&WidgetId::new("drag1")),
            Some(&DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            })
        );
        assert_eq!(engine.drag_roles().len(), 2);

        // A later call with only one entry replaces the table wholesale
        // -- "drop1" (and its own role) is gone, not merged alongside the
        // new entry.
        let mut second = HashMap::new();
        second.insert(
            WidgetId::new("drag2"),
            DragRole {
                draggable: true,
                drop_target: true,
                ..DragRole::default()
            },
        );
        engine.set_drag_roles(second);
        assert_eq!(engine.drag_roles().len(), 1);
        assert_eq!(engine.drag_roles().get(&WidgetId::new("drop1")), None);
        assert_eq!(
            engine.drag_roles().get(&WidgetId::new("drag2")),
            Some(&DragRole {
                draggable: true,
                drop_target: true,
                ..DragRole::default()
            })
        );
    }

    /// [`InteractionEngine::set_hits`] never touches
    /// [`InteractionEngine::drag_roles`] -- the two are sibling calls a
    /// binding makes independently, exactly like
    /// [`InteractionEngine::hit_map`] and `drag_roles` are sibling
    /// fields, not one derived from the other.
    #[test]
    fn set_hits_does_not_clear_drag_roles() {
        use crate::wire::DragRole;

        let engine = InteractionEngine::new();
        let mut roles = HashMap::new();
        roles.insert(
            WidgetId::new("drag1"),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        );
        engine.set_drag_roles(roles);

        engine.set_hits(vec![PaintedHit::Widget {
            id: WidgetId::new("btn"),
            area: Rect::new(0.0, 0.0, 10.0, 1.0),
            widget: Rc::new(Button::new(WidgetId::new("btn"), "Button")),
        }]);

        assert_eq!(
            engine.drag_roles().get(&WidgetId::new("drag1")),
            Some(&DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            }),
            "set_hits must not clear drag_roles -- a binding sets each independently"
        );
    }

    /// A `DynWidget` leaf with two focusable sub-parts. Every press asks
    /// [`EventHost::is_focused`] about sub-part 1 and about the leaf as a
    /// whole, logs both answers, then requests focus for sub-part 1.
    struct SubFocusProbe {
        id: WidgetId,
        log: Rc<RefCell<Vec<(bool, bool)>>>,
    }

    impl quadraui::A11yPrimitive for SubFocusProbe {
        fn a11y_info(&self) -> quadraui::A11yInfo {
            quadraui::A11yInfo::default()
        }
    }

    impl quadraui::Primitive for SubFocusProbe {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &quadraui::LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn quadraui::paint_surface::PaintSurface,
            _env: &quadraui::PaintEnv,
        ) {
        }

        fn paint_cells(
            &self,
            _layout: &Rect,
            _cells: &mut dyn quadraui::cell_surface::CellSurface,
            _env: &quadraui::PaintEnv,
        ) {
        }
    }

    impl quadraui::Interactive for SubFocusProbe {
        type State = ();
        type Action = quadraui::Never;

        fn focus(&self) -> quadraui::FocusSpec {
            quadraui::FocusSpec::Children(vec![
                quadraui::FocusStop {
                    sub: quadraui::interactive::SubTarget(0),
                },
                quadraui::FocusStop {
                    sub: quadraui::interactive::SubTarget(1),
                },
            ])
        }

        fn handle(
            &self,
            _state: &mut (),
            event: &quadraui::RoutedEvent,
            _layout: &Rect,
            cx: &mut quadraui::EventCx,
        ) -> quadraui::Handled<quadraui::Never> {
            if !matches!(
                event,
                quadraui::RoutedEvent::Pointer {
                    kind: quadraui::PointerKind::Down(_) | quadraui::PointerKind::DoubleClick(_),
                    ..
                }
            ) {
                return quadraui::Handled::Ignored;
            }
            let sub = quadraui::interactive::SubTarget(1);
            self.log
                .borrow_mut()
                .push((cx.is_focused(Some(sub)), cx.is_focused(None)));
            cx.request_focus(Some(sub));
            quadraui::Handled::Consumed
        }
    }

    struct SubFocusLogic {
        log: Rc<RefCell<Vec<(bool, bool)>>>,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for SubFocusLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let area = viewport_rect(backend);
            let content = LayoutNode::Leaf(LayoutLeaf {
                id: "probe".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "sub_focus_probe",
                    widget: Rc::new(SubFocusProbe {
                        id: WidgetId::new("probe"),
                        log: self.log.clone(),
                    }),
                },
            });
            let mut hits = Vec::new();
            paint_layout(backend, area, &content, &mut hits);
            render_overlays(&self.engine, backend, hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A column holding an open `ComboBox` with a button laid out right
    /// under its field, where the open list drops.
    struct ComboOverButtonLogic {
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    impl AppLogic for ComboOverButtonLogic {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            let area = viewport_rect(backend);
            let mut combo = quadraui::ComboBox::new(
                WidgetId::new("combo"),
                ["alpha", "beta", "gamma", "delta"]
                    .map(String::from)
                    .to_vec(),
            );
            combo.open = true;
            let leaf = |id: &str, descriptor| {
                LayoutNode::Leaf(LayoutLeaf {
                    id: id.to_string(),
                    descriptor,
                })
            };
            let mut node = LayoutNode::Column(LayoutContainer::new(
                vec![
                    leaf(
                        "combo",
                        LeafDescriptor::Widget {
                            kind: "combo_box",
                            widget: Rc::new(combo),
                        },
                    ),
                    leaf(
                        "under",
                        LeafDescriptor::Widget {
                            kind: "button",
                            widget: Rc::new(Button::new(WidgetId::new("under"), "under")),
                        },
                    ),
                ],
                Spacing::default(),
            ));
            resolve_layout_node(&self.engine, backend, area, &mut node);
            let mut hits = Vec::new();
            paint_layout(backend, area, &node, &mut hits);
            self.engine.set_hits(hits);
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.engine.tab_stops()
        }

        fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
            self.engine
                .handle(event, backend, &mut *self.sink.borrow_mut())
        }
    }

    /// A press on an open `ComboBox` list never reaches the leaf the list
    /// covers.
    #[test]
    fn a_press_on_a_widget_popup_does_not_reach_the_leaf_beneath_it() {
        let logic = ComboOverButtonLogic {
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 30, 12);
        driver.render();
        let popup = quadraui::popup::painted_popups()
            .into_iter()
            .find(|p| p.owner == WidgetId::new("combo"))
            .expect("the open list is painted");
        let (x, y) = (popup.rect.x + 2.0, popup.rect.y + 1.0);
        assert!(driver.screen_contains("beta"), "{}", driver.screen());

        driver.click(x, y);

        let dispatched = &driver.app().sink.borrow().dispatched;
        assert!(
            !dispatched.iter().any(|(event, _)| matches!(
                event,
                UiEvent::ButtonActivated { .. } | UiEvent::FocusChanged(Some(_))
            )),
            "{dispatched:?}"
        );
    }

    /// A leaf that requested focus for one of its own sub-parts sees that
    /// sub-part, and not the leaf as a whole, reported focused on its
    /// next event; before that, its first press focused it as a whole,
    /// as a press on any focusable leaf does. The second press lands inside the double-click window,
    /// so it arrives as a `DoubleClick`.
    #[test]
    fn dyn_widget_host_reports_sub_target_focus() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let logic = SubFocusLogic {
            log: log.clone(),
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 20, 10);
        driver.render();

        driver.click(5.0, 5.0);
        driver.render();
        driver.click(5.0, 5.0);
        driver.render();

        assert_eq!(
            *log.borrow(),
            vec![(false, true), (true, false)],
            "the first press focuses the leaf as a whole (click-to-focus); \
             after requesting sub-part 1 that sub-part, not the leaf as a \
             whole, is focused"
        );
    }

    /// Dragging a `SplitTree` divider must turn the following `MouseMoved`
    /// into `UiEvent::SplitDividerDragged` with the resolved ratio — the
    /// N-way generalisation of [`dragging_a_header_divider_emits_column_resized`]'s
    /// coverage, exercising [`crate::drag::ActiveDrag::SplitTree`] instead
    /// of the two-pane [`crate::drag::ActiveDrag::Split`] case.
    #[test]
    fn dragging_a_split_tree_divider_changes_the_ratio() {
        use quadraui::SplitDirection;

        // Ratio 0.6 over the 39 cells a 40-wide viewport shares out puts
        // the unrounded divider at 23.4, which the cell layout places on
        // the whole cell 23.
        let tree = quadraui::SplitTree::split(
            SplitDirection::Horizontal,
            0.6,
            quadraui::SplitTree::leaf(WidgetId::new("left-btn")),
            quadraui::SplitTree::leaf(WidgetId::new("right-btn")),
        );
        let logic = SplitTreeLogic {
            tree,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();

        // Read the divider's own painted geometry back off the hit map
        // (the `data_table_geometry` pattern) instead of hand-deriving the
        // click column, so the test can't drift from what was actually
        // painted.
        let layout = {
            let hits = driver.app().engine.hit_map();
            find_split_tree_layout(&hits, WidgetId::new("tree"))
                .expect("split tree should have painted a hit")
        };
        let divider = &layout.dividers[0];
        assert_eq!(
            divider.position, 23.0,
            "the cell layout places the divider on the cell it paints at"
        );
        // Both leaves end at the divider cell, so a press on the cell the
        // divider paints at — a realistic integer mouse column — lands on
        // the divider, not on a leaf.
        let divider_cell = divider.position;

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(divider_cell, 0.0),
            modifiers: Modifiers::default(),
        });
        driver.dispatch(UiEvent::MouseMoved {
            position: Point::new(divider_cell + 10.0, 0.0),
            buttons: quadraui::ButtonMask {
                left: true,
                right: false,
                middle: false,
            },
        });

        let dispatched = &driver.app().sink.borrow().dispatched;
        let dragged = dispatched.iter().find_map(|(event, _)| match event {
            UiEvent::SplitDividerDragged {
                tree,
                split_index,
                new_ratio,
            } if *tree == WidgetId::new("tree") => Some((*split_index, *new_ratio)),
            _ => None,
        });
        let (split_index, new_ratio) = dragged
            .unwrap_or_else(|| panic!("expected a SplitDividerDragged event: {:?}", dispatched));
        assert_eq!(split_index, 0);
        // The exact inverse of the layout: the cursor's offset over the
        // span the divider shares out, (23 + 10 - 0) / (40 - 1).
        let expected_ratio =
            (divider_cell + 10.0 - divider.axis_start) / (divider.axis_size - divider.thickness);
        assert!(
            (new_ratio - expected_ratio).abs() < 0.001,
            "expected a ratio around {expected_ratio}, got {new_ratio}"
        );
    }

    /// A minimal [`AppLogic`] painting a single two-pane `quadraui::Split`
    /// node (via [`paint_layout`]'s `LayoutNode::Split` arm), resolving the
    /// ratio through [`resolve_split_ratio`] before every render — the
    /// `Split` counterpart of [`SplitTreeLogic`]. `split` is the raw
    /// descriptor an app would hand a binding (never mutated by a drag),
    /// mirroring [`TreeLogic::tree`].
    struct SplitLogic {
        split: Split,
        engine: InteractionEngine,
        sink: RefCell<RecordingSink>,
    }

    /// Builds a `button_count`-button vertical-axis `Scroll` (`offset` as
    /// given — `None` for uncontrolled) and drives it through a 10-row
    /// [`TuiDriver`], mirroring [`tree_driver`]/`data_table_driver`.
    fn scroll_driver(button_count: usize, offset: Option<f32>) -> TuiDriver<ScrollLogic> {
        let logic = ScrollLogic {
            button_count,
            offset,
            axis: ScrollAxis::Vertical,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        TuiDriver::new(logic, 20, 10)
    }

    /// Builds a two-fixed-column, three-row `DataTable` and drives it
    /// through a [`TuiDriver`], for the header-click/divider-drag/
    /// keyboard-nav tests below to aim a click or drag at exact geometry
    /// (read back via [`data_table_geometry`]) rather than hardcoding
    /// coordinates.
    fn data_table_driver(selected_idx: Option<usize>) -> TuiDriver<DataTableLogic> {
        bordered_data_table_driver(selected_idx, false)
    }

    /// A `"data_table"` leaf decoded straight from its wire dict, with a
    /// `"detail"` key on one column — confirms `Column::detail` round-trips
    /// through `quadraui::decode_widget` (the same seam both quadraui-node
    /// and quadraui-py decode every widget through, with no binding-side
    /// copy of `Column`'s field list) and paints alongside its title.
    #[test]
    fn data_table_column_detail_decodes_from_wire_and_paints() {
        let widget = quadraui::decode_widget(
            "data_table",
            serde_json::json!({
                "id": "table:wire-detail",
                "columns": [
                    {"title": "id", "detail": "INTEGER", "width": {"Flex": 1.0}},
                    {"title": "name", "width": {"Flex": 1.0}},
                ],
                "rows": [
                    {"cells": [{"spans": [{"text": "1"}]}, {"spans": [{"text": "Alice"}]}]},
                ],
            }),
        )
        .expect("data_table decodes with a column 'detail' key");
        let data_table = widget
            .as_any()
            .downcast_ref::<DataTable>()
            .expect("data_table decodes to quadraui::DataTable")
            .clone();
        assert_eq!(
            data_table.columns[0].detail.as_deref(),
            Some("INTEGER"),
            "the wire 'detail' key must decode onto Column::detail"
        );

        let logic = DataTableLogic {
            data_table,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let driver = TuiDriver::new(logic, 40, 6);
        assert!(
            driver.screen_contains("id INTEGER"),
            "the decoded detail should paint after the title:\n{}",
            driver.screen()
        );
    }

    /// Clicking a tab body inside a `LayoutTabs` tab group — with no app
    /// state at all, the descriptor keeps rebuilding the exact same
    /// `selected: 0` every render — moves BOTH the strip's own active
    /// highlight AND the content pane `paint_layout`'s `LayoutNode::Tabs`
    /// arm paints underneath it. A binding that resolved only the strip
    /// (`quadraui::TabBar::resolved_active`) would highlight tab 1 while
    /// this render kept painting tab 0's own body underneath it.
    #[test]
    fn clicking_a_tab_in_a_layout_tabs_group_moves_both_the_strip_and_the_content_pane() {
        let logic = TabsLogic {
            tab_count: 3,
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
            right_segments: Vec::new(),
        };
        let mut driver = TuiDriver::new(logic, 40, 10);
        driver.render();

        // Starts on tab 0's own content, never tab 1's.
        {
            let hits = driver.app().engine.hit_map();
            assert!(hits.iter().any(|hit| matches!(
                hit,
                crate::hit::PaintedHit::Widget { id, .. } if *id == WidgetId::new("content-0-btn")
            )));
        }

        let (x, y) = driver.find("Tab 1").expect("tab 1 paints its label");
        let click_point = Point::new(x, y);

        driver.dispatch(UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: click_point,
            modifiers: Modifiers::default(),
        });
        driver.dispatch(UiEvent::MouseUp {
            widget: None,
            button: MouseButton::Left,
            position: click_point,
        });

        // The app's own `LayoutTabs` is never touched by the click — every
        // render still rebuilds the exact same `selected: 0` it always
        // has, the "uncontrolled, no app state" shape this test is about.
        driver.render();
        let hits = driver.app().engine.hit_map();
        assert!(
            hits.iter().any(|hit| matches!(
                hit,
                crate::hit::PaintedHit::Widget { id, .. } if *id == WidgetId::new("content-1-btn")
            )),
            "the content pane must follow the clicked tab, not stay on the descriptor's own tab 0"
        );
        assert!(
            !hits.iter().any(|hit| matches!(
                hit,
                crate::hit::PaintedHit::Widget { id, .. } if *id == WidgetId::new("content-0-btn")
            )),
            "tab 0's own content must stop painting once tab 1 is active"
        );
    }

    /// `PageDown` on a focused `TextDisplay` that is a direct child of a
    /// `Scroll` with room to page is the text display's own key — it
    /// claims its paging keys through its own `Interactive::handle` — and
    /// never pages the enclosing container.
    #[test]
    fn page_down_on_a_focused_text_display_inside_a_scroll_routes_to_the_text_display_not_the_scroll(
    ) {
        let mut driver = scroll_with_leaf_driver(text_display_then_buttons_column);
        driver.render();
        {
            let (backend, _app) = driver.parts_mut();
            backend.set_focus(Some(WidgetId::new("log")));
        }

        driver.dispatch(UiEvent::KeyPressed {
            key: Key::Named(NamedKey::PageDown),
            modifiers: Modifiers::default(),
            repeat: false,
        });

        let sink = driver.app().sink.borrow();
        assert!(
            !sink
                .dispatched
                .iter()
                .any(|(event, _)| matches!(event, UiEvent::ScrollOffsetChanged { .. })),
            "PageDown on a focused TextDisplay inside a Scroll must never page the container: {:?}",
            sink.dispatched
        );
    }

    /// A generic `"list"` leaf whose descriptor carries an `items_window`
    /// asks for rows through the engine's generic `data_requested` call:
    /// End moves its cursor past the loaded slice, and the engine delivers
    /// exactly one `RowsRequested` for the tail, never repeated for the
    /// same range.
    #[test]
    fn a_generic_windowed_list_leaf_requests_rows_once_per_range() {
        struct ListLogic {
            engine: InteractionEngine,
            sink: RefCell<RecordingSink>,
        }

        fn windowed_list() -> quadraui::ListView {
            quadraui::ListView {
                id: WidgetId::new("rows"),
                title: None,
                items: (0..30)
                    .map(|i| quadraui::ListItem {
                        text: quadraui::StyledText::plain(format!("row-{i}")),
                        icon: None,
                        detail: None,
                        decoration: Default::default(),
                    })
                    .collect(),
                selected_idx: 0,
                scroll_offset: 0,
                items_window: Some(quadraui::ItemsWindow::new(0, 100_000)),
                scroll_px: None,
                has_focus: true,
                bordered: false,
                h_scroll: 0,
                max_content_width: None,
                show_v_scrollbar: true,
                striped: false,
            }
        }

        impl AppLogic for ListLogic {
            type AreaId = ();

            fn render(&self, backend: &mut dyn Backend, _area: ()) {
                let area = viewport_rect(backend);
                let content = LayoutNode::Leaf(LayoutLeaf {
                    id: "rows".to_string(),
                    descriptor: LeafDescriptor::Widget {
                        kind: "list",
                        widget: Rc::new(windowed_list()),
                    },
                });
                let mut hits = Vec::new();
                paint_layout(backend, area, &content, &mut hits);
                render_overlays(&self.engine, backend, hits);
            }

            fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
                self.engine.tab_stops()
            }

            fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
                self.engine
                    .handle(event, backend, &mut *self.sink.borrow_mut())
            }
        }

        let logic = ListLogic {
            engine: InteractionEngine::new(),
            sink: RefCell::new(RecordingSink::default()),
        };
        let mut driver = TuiDriver::new(logic, 30, 10);
        driver.render();
        let (x, y) = driver.find("row-2").expect("a loaded row paints");
        driver.click(x, y);
        driver.press_named(NamedKey::End);
        driver.press_named(NamedKey::End);
        let requests: Vec<(usize, usize)> = driver
            .app()
            .sink
            .borrow()
            .dispatched
            .iter()
            .filter_map(|(ev, _)| match ev {
                UiEvent::RowsRequested { id, start, count } if *id == WidgetId::new("rows") => {
                    Some((*start, *count))
                }
                _ => None,
            })
            .collect();
        assert_eq!(requests.len(), 1, "one request for the tail: {requests:?}");
        let (start, count) = requests[0];
        assert_eq!(start + count, 100_000, "the request reaches the last row");
        assert!(count < 100, "bounded by the viewport, never the total");
    }
}
