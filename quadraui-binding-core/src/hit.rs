//! Hit testing against a frame's painted primitives: [`PaintedHit`] records
//! what was painted where, [`hit_test_painted`] turns a pointer position
//! into the id and fine-grained [`HitDetail`] it landed on, and
//! [`event_position`]/[`set_event_widget`] read and write the one `widget`
//! field a [`quadraui::UiEvent`] this module enriches carries.

use std::collections::HashMap;
use std::rc::Rc;

use quadraui::{
    Point, PressZone, Rect, ScrollAxis, Scrollbar, SplitHit, SplitLayout, SplitTreeLayout, UiEvent,
    WidgetId,
};

use quadraui::primitive::DynWidget;

use crate::wire::DragRole;

/// One primitive this app painted during the current frame: its id and the
/// hit-testable layout its paint resolved for `area`. Recorded into the binding's own hit-map cache by `draw_bands` /
/// `paint_layout` / `paint_leaf`, in paint order, and consulted by
/// [`hit_test_painted`] to translate an incoming pointer event's screen
/// position into the primitive (and sub-region) under it.
pub enum PaintedHit {
    /// `Split`'s layout is already in the ABSOLUTE frame, and its own
    /// `WidgetId` only matters once a hit is found — carried by
    /// `SplitHit`'s own variants, not stored here.
    Split { layout: SplitLayout },
    /// A [`quadraui::SplitTree`] node's layout, in the ABSOLUTE frame
    /// (matching [`Self::Split`]). `id` is the tree's own host-supplied id
    /// — unlike `SplitHit`, [`SplitTreeLayout::hit_test_divider`] only
    /// resolves to a `split_index`, not an id, so it's carried alongside
    /// the layout here instead. Divider-only: a hit anywhere else in the
    /// tree's bounds (a leaf's content, or the gap between leaves) is left
    /// to whatever [`crate::layout::LayoutNode::SplitTree`]'s own
    /// per-leaf content paints underneath, which `crate::render::paint_layout`
    /// pushes AFTER this entry so it wins the reverse-paint-order check
    /// first.
    SplitTree {
        id: WidgetId,
        layout: SplitTreeLayout,
    },
    /// One [`crate::layout::LeafDescriptor::Widget`], painted by
    /// [`crate::render::paint_leaf`]'s `Widget` arm. `area` is the
    /// ABSOLUTE rect it was painted into, hit-tested as a whole
    /// ([`HitDetail::WidgetBody`] on any `area.contains(point)`): the
    /// widget resolves its own sub-regions in [`DynWidget::handle`].
    /// `widget` is an [`Rc`] clone of the leaf's own descriptor, kept alive
    /// past this frame's render so a later event can resolve
    /// `DynWidget::handle` against it; its layout is recomputed against
    /// `area` at event time, which reproduces exactly what
    /// [`quadraui::DrawsPrimitives::draw_dyn`] painted this frame.
    Widget {
        id: WidgetId,
        area: Rect,
        widget: Rc<dyn DynWidget>,
    },
    /// A [`crate::layout::LayoutNode::Scroll`]'s viewport in the ABSOLUTE
    /// frame, excluding the scrollbar gutter. Pushed before its (culled,
    /// offset) content, so a descendant hit wins; it exists so a click or
    /// wheel on empty space inside the viewport still resolves to the
    /// `Scroll` ([`HitDetail::ScrollBody`]). `axis`/`content_len`/`offset`
    /// are what [`crate::render::paint_scroll`] fed its
    /// [`quadraui::ScrollView`] this frame, read back by wheel/page/drag
    /// handling. `scrollbar` is `None` when the content fits; its absolute
    /// `track` sits outside `viewport` and is narrowed by
    /// [`clip_hits_to_viewport`], so a nested `Scroll`'s track is clipped to
    /// the outer viewport too. `children` has one
    /// [`ScrollChildHit`] per direct `Leaf` child of matching-axis
    /// `Column`/`Row` content, for scrolling a newly focused child into
    /// view; it is empty for `Atomic` content or non-`Leaf` children.
    /// `tab_stop`: the pane itself is a focus stop (`show_scrollbar: true`).
    Scroll {
        id: WidgetId,
        viewport: Rect,
        axis: ScrollAxis,
        content_len: f32,
        offset: f32,
        scrollbar: Option<Scrollbar>,
        children: Vec<ScrollChildHit>,
        tab_stop: bool,
    },
    /// A clickable Row/Column's inset `area` (see
    /// [`crate::layout::LayoutContainer::id`]) in the ABSOLUTE frame.
    /// Pushed before its children, like [`Self::Scroll`], so a child's own
    /// hit wins and this only matches the container's padding/gap or
    /// passive content.
    Container { id: WidgetId, area: Rect },
}

/// One [`PaintedHit::Scroll::children`] entry: `id` is the direct
/// [`crate::layout::LayoutNode::Leaf`] child's own id; `start`/`len` are
/// its main-axis span within the scroll's content, content-relative — NOT
/// yet offset by [`PaintedHit::Scroll::offset`], and not clamped to
/// `viewport` the way the child's own painted rect may be, since the
/// engine's scroll-into-view math needs the un-clamped span. Mirrors
/// [`crate::render::ScrollChildSlot`]'s own `start`/`len` fields, which
/// this struct is built from.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollChildHit {
    pub id: WidgetId,
    pub start: f32,
    pub len: f32,
}

/// Intersects `hits[start..]` — one [`crate::render::paint_scroll`] call's
/// descendant content, painted inside `viewport`'s clip — with `viewport`,
/// dropping an entry that does not overlap it. A descendant's bounds can
/// otherwise reach past the viewport (negative-origin rects on pixel
/// backends, `Atomic` content sized to the full `content_len`), and since
/// [`hit_test_painted`] checks in reverse paint order, such a hit would
/// mask a sibling painted earlier at that spot.
///
/// Narrowed via [`primary_bounds_mut`]: [`PaintedHit::Widget`]'s `area`,
/// a nested [`PaintedHit::Scroll`]'s `viewport`, and that scroll's absolute
/// `scrollbar.track` (narrowed in place, never dropping the entry).
/// `Split`/`SplitTree` carry several sub-rects with no single outer bound
/// and are left as-is.
pub(crate) fn clip_hits_to_viewport(hits: &mut Vec<PaintedHit>, start: usize, viewport: Rect) {
    let mut i = start;
    while i < hits.len() {
        let Some(bounds) = primary_bounds_mut(&mut hits[i]).map(|r| *r) else {
            i += 1;
            continue;
        };
        let Some(clipped) = intersect_rect(bounds, viewport) else {
            hits.remove(i);
            continue;
        };
        *primary_bounds_mut(&mut hits[i]).expect("checked above") = clipped;
        if let PaintedHit::Scroll {
            scrollbar: Some(scrollbar),
            ..
        } = &mut hits[i]
        {
            scrollbar.track = clip_or_empty(scrollbar.track, viewport);
        }
        i += 1;
    }
}

/// The hit kind's own containment-test rect — [`PaintedHit::Widget`]'s
/// `area` and a nested
/// [`PaintedHit::Scroll`]'s own `viewport` — or `None` for a chrome-layout
/// kind with no single outer bounds. The one place [`clip_hits_to_viewport`]
/// reaches into a [`PaintedHit`] by mutable reference, so narrowing one
/// kind's field and narrowing a different kind's field can't drift apart
/// into two independently-maintained match arms.
fn primary_bounds_mut(hit: &mut PaintedHit) -> Option<&mut Rect> {
    match hit {
        PaintedHit::Widget { area, .. } => Some(area),
        PaintedHit::Scroll { viewport, .. } => Some(viewport),
        PaintedHit::Container { area, .. } => Some(area),
        PaintedHit::Split { .. } | PaintedHit::SplitTree { .. } => None,
    }
}

/// `rect` intersected with `viewport`, or a zero-area rect at `rect`'s own
/// origin when they don't overlap at all — for a hit's own secondary
/// sub-rect (a scrollbar's `track`) where "no
/// longer inside the viewport" should make just that sub-rect
/// unreachable, never drop the [`PaintedHit`] entry it's attached to (its
/// own primary bounds, narrowed separately by [`clip_hits_to_viewport`],
/// already decides that).
fn clip_or_empty(rect: Rect, viewport: Rect) -> Rect {
    intersect_rect(rect, viewport).unwrap_or(Rect::new(rect.x, rect.y, 0.0, 0.0))
}

/// The overlapping region of `a` and `b`, or `None` when they don't
/// overlap at all (zero-width/height counts as no overlap, matching
/// [`Rect::contains`]'s own half-open convention).
fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    if x1 > x0 && y1 > y0 {
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    } else {
        None
    }
}

/// The sub-region of a primitive an incoming pointer event landed on,
/// attached to the enriched event's `"hit"` key (alongside `widget`, the
/// primitive's own id) so the binding's own event handler can react to
/// "row 3" or "the divider" without re-deriving hit geometry itself.
///
/// `PartialEq`/`Eq` let [`InteractionEngine::handle`][crate::engine::InteractionEngine::handle]
/// compare a `MouseMoved`'s new hit against its previous one to decide
/// whether to synthesize `MouseEntered`/`MouseLeft` — two hits with the
/// same `WidgetId` but a different detail (e.g. a split's pane vs. its
/// divider) still count as a hover change.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HitDetail {
    SplitFirstPane,
    SplitSecondPane,
    SplitDivider,
    /// Landed on a [`quadraui::SplitTree`] divider — `split_index` is the
    /// pre-order index of the `SplitTree::Split` node being resized (see
    /// [`quadraui::SplitTreeDivider::split_index`]). Arms a drag in the
    /// binding's own event handler, mirroring `SplitDivider`'s
    /// [`crate::drag::ActiveDrag`] handling.
    SplitTreeDivider {
        split_index: usize,
    },
    /// Landed on a [`crate::layout::LeafDescriptor::Widget`]'s whole
    /// painted area. Carries no sub-region detail: the widget resolves its
    /// own sub-regions in [`DynWidget::handle`], which
    /// [`crate::engine::InteractionEngine::handle`] routes the event to.
    WidgetBody,
    /// The pointer is over the item sub-part `part` of a
    /// [`crate::layout::LeafDescriptor::Widget`] — a toolbar button's own
    /// id, say, as the widget's
    /// [`quadraui::interactive::Interactive::sub_region_id`] names it.
    /// Reported only on the synthesized `MouseEntered`/`MouseLeft` hover
    /// pair, so moving from one item to the next within the same widget
    /// is a hover change; clicks still carry [`Self::WidgetBody`]. A point
    /// on the widget that is over no named item stays [`Self::WidgetBody`].
    WidgetPart {
        part: WidgetId,
    },
    /// Landed inside a [`crate::layout::LayoutNode::Scroll`]'s viewport but
    /// on no more specific descendant hit — e.g. empty space between
    /// stacked content items. Carries no sub-region detail, mirroring
    /// [`Self::WidgetBody`]; the binding's own wheel routing uses this to
    /// resolve which `Scroll` a wheel event targets.
    ScrollBody,
    /// Landed before a `Scroll`'s own scrollbar thumb (page-up/left zone).
    ScrollScrollbarTrackBefore,
    /// Landed on a `Scroll`'s own scrollbar thumb; arms a drag.
    ScrollScrollbarThumb,
    /// Landed after a `Scroll`'s own scrollbar thumb (page-down/right zone).
    ScrollScrollbarTrackAfter,
    /// Landed on row `index` of a
    /// `List`/`DataTable`/`TreeTable`/`TreeTableModel`/`TreeView`/`IconGrid`.
    /// Built only for drag gestures (via [`widget_row_at`]);
    /// [`hit_test_painted`] still reports [`Self::WidgetBody`] for clicks
    /// and hover.
    Row {
        index: usize,
    },
    /// Landed on a clickable Row/Column's own area
    /// ([`PaintedHit::Container`]) with no narrower descendant hit; resolves
    /// to [`quadraui::UiEvent::ContainerClicked`].
    ContainerBody,
}

/// The row the absolute `point` lands on in a
/// `ListView`/`DataTable`/`TreeTable`/`TreeTableModel`/`TreeView`/`IconGrid`
/// painted at `area`, read from the widget's own `sub_regions` (which are
/// widget-local, so `point` is shifted by `area`'s origin first); `None`
/// for other widgets or non-row sub-parts (e.g. a `TreeView`'s scrollbar,
/// or an `IconGrid` point that misses every tile).
///
/// Always `None` without `cfg(quadraui_backend)` (see `build.rs`): `quadraui`
/// has no row sub-parts to decode when no backend feature is on.
pub fn widget_row_at(
    widget: &dyn DynWidget,
    layout: &dyn quadraui::primitive::PrimitiveLayout,
    area: Rect,
    point: Point,
) -> Option<usize> {
    let local = Point::new(point.x - area.x, point.y - area.y);
    let (_, sub) = widget
        .sub_regions(layout)
        .into_iter()
        .rev()
        .find(|(rect, _)| rect.contains(local))?;
    #[cfg(not(quadraui_backend))]
    let row = {
        let _ = sub;
        None
    };
    #[cfg(quadraui_backend)]
    let row = if widget.downcast_ref::<quadraui::ListView>().is_some() {
        quadraui::ListViewSubPart::from_sub_target(sub).and_then(quadraui::ListViewSubPart::item)
    } else if widget.downcast_ref::<quadraui::DataTable>().is_some() {
        quadraui::primitives::data_table::DataTableSubPart::from_sub_target(sub)
            .and_then(quadraui::primitives::data_table::DataTableSubPart::row)
    } else if widget.downcast_ref::<quadraui::TreeTable>().is_some()
        || widget.downcast_ref::<quadraui::TreeTableModel>().is_some()
    {
        // `TreeTableModel::sub_regions` forwards straight to its
        // flattened `TreeTable`'s own (`Interactive::sub_regions` in
        // `compose::tree_table_controller`), so `sub` is encoded the
        // identical way for either kind.
        quadraui::primitives::tree_table::TreeTableSubPart::from_sub_target(sub)
            .and_then(quadraui::primitives::tree_table::TreeTableSubPart::row)
    } else if widget.downcast_ref::<quadraui::TreeView>().is_some()
        || widget.downcast_ref::<quadraui::RowActionTree>().is_some()
    {
        // `RowActionTree::sub_regions` forwards straight to its tree's
        // own, so `sub` is encoded the identical way for either kind.
        quadraui::primitives::tree::TreeViewSubPart::from_sub_target(sub)
            .and_then(quadraui::primitives::tree::TreeViewSubPart::row)
    } else if widget.downcast_ref::<quadraui::IconGrid>().is_some() {
        quadraui::primitives::icon_grid::IconGridSubPart::from_sub_target(sub)
            .and_then(quadraui::primitives::icon_grid::IconGridSubPart::item)
    } else {
        None
    };
    row
}

/// Hit-tests `point` (in the backend's native absolute coordinate space,
/// same as `UiEvent::MouseDown`'s `position`) against every primitive
/// painted this frame, returning the id and fine-grained detail of
/// whichever one claims it.
///
/// Checked in reverse paint order — later-painted primitives sit on top of
/// earlier ones — and a miss against one candidate (e.g. outside its own
/// paint `area`) falls through to the
/// next rather than stopping, so a click that misses the topmost primitive
/// can still land on one painted earlier.
pub fn hit_test_painted(hit_map: &[PaintedHit], point: Point) -> Option<(WidgetId, HitDetail)> {
    for hit in hit_map.iter().rev() {
        match hit {
            PaintedHit::Split { layout } => match layout.hit_test(point.x, point.y) {
                SplitHit::FirstPane(id) => return Some((id, HitDetail::SplitFirstPane)),
                SplitHit::SecondPane(id) => return Some((id, HitDetail::SplitSecondPane)),
                SplitHit::Divider(id) => return Some((id, HitDetail::SplitDivider)),
                SplitHit::Outside => {}
            },
            PaintedHit::SplitTree { id, layout } => {
                // A TUI mouse event's `point` is already quantized to whole
                // cells (`x = column as f32`), but `SplitTreeDivider::position`
                // is the unquantized float the layout resolved — e.g. ratio
                // 0.5 on a 40-column pane gives `position = 19.5`, which the
                // TUI rasteriser paints at column 19 (`cell_position`
                // truncates). A zero-tolerance band test on the raw float
                // position misses that painted cell for every fractional
                // position, i.e. half of all width/ratio combinations. `1.0`
                // is the minimum tolerance that provably covers the
                // truncation (`position - floor(position) < 1.0` always), and
                // matches the tolerance other backends' own divider hit-tests
                // use (`win::split_tree`, `gtk::split_tree`); `examples/common/split_tree_app.rs`
                // and `macos::split_tree` go further and use `2.0` for a
                // thicker visual grab target.
                if let Some(split_index) = layout.hit_test_divider(point, 1.0) {
                    return Some((*id, HitDetail::SplitTreeDivider { split_index }));
                }
            }
            PaintedHit::Widget { id, area, .. } => {
                if area.contains(point) {
                    return Some((*id, HitDetail::WidgetBody));
                }
            }
            PaintedHit::Scroll {
                id,
                viewport,
                scrollbar,
                ..
            } => {
                if let Some(scrollbar) = scrollbar {
                    if scrollbar.track.contains(point) {
                        let pos = match scrollbar.axis {
                            ScrollAxis::Vertical => point.y,
                            ScrollAxis::Horizontal => point.x,
                        };
                        return Some((
                            *id,
                            match scrollbar.press_zone(pos) {
                                PressZone::Before => HitDetail::ScrollScrollbarTrackBefore,
                                PressZone::Thumb => HitDetail::ScrollScrollbarThumb,
                                PressZone::After => HitDetail::ScrollScrollbarTrackAfter,
                            },
                        ));
                    }
                }
                if viewport.contains(point) {
                    return Some((*id, HitDetail::ScrollBody));
                }
            }
            PaintedHit::Container { id, area } => {
                if area.contains(point) {
                    return Some((*id, HitDetail::ContainerBody));
                }
            }
        }
    }
    None
}

/// Converts [`crate::wire::DecodeDiagnostics::drag_roles`]'s own
/// decode-time, `String`-keyed side table (one entry per wire leaf whose
/// dict set `"draggable"`/`"drop_target"`) into the [`WidgetId`]-keyed
/// shape [`crate::engine::InteractionEngine::set_drag_roles`] retains —
/// the same `String` → `WidgetId::new` wrapping a [`crate::layout::LayoutLeaf::id`]
/// gets at paint time (see `crate::render::paint_leaf`), so a leaf id the
/// decode recorded a [`DragRole`] against resolves to the identical
/// [`WidgetId`] a later [`hit_test_painted`] call returns for that same
/// leaf's [`PaintedHit`]. Pure: reads `roles`, builds a fresh map, touches
/// neither `roles` nor any [`PaintedHit`].
pub fn drag_roles_by_widget_id(roles: &HashMap<String, DragRole>) -> HashMap<WidgetId, DragRole> {
    roles
        .iter()
        .map(|(id, role)| (WidgetId::new(id.clone()), role.clone()))
        .collect()
}

/// The screen position to hit-test against [`PaintedHit`]s, for the one
/// `event` variants whose own `widget` field this module enriches. `None`
/// for every other variant (e.g. `MouseMoved`, `MouseEntered`, key events),
/// which the binding's own event handler forwards to user code exactly as
/// received.
pub fn event_position(event: &UiEvent) -> Option<Point> {
    match event {
        UiEvent::MouseDown { position, .. }
        | UiEvent::MouseUp { position, .. }
        | UiEvent::DoubleClick { position, .. }
        | UiEvent::Scroll { position, .. } => Some(*position),
        _ => None,
    }
}

/// Sets `event`'s own `widget` field to `id`, for whichever of the four
/// variants [`event_position`] matched. A no-op for every other variant.
pub fn set_event_widget(event: &mut UiEvent, id: WidgetId) {
    match event {
        UiEvent::MouseDown { widget, .. }
        | UiEvent::MouseUp { widget, .. }
        | UiEvent::DoubleClick { widget, .. }
        | UiEvent::Scroll { widget, .. } => *widget = Some(id),
        _ => {}
    }
}

#[cfg(feature = "tui")]
#[cfg(test)]
mod tests {
    use super::*;
    use quadraui::primitive::{LayoutCtx, Primitive, PrimitiveLayout};
    use quadraui::{
        Button, Column, ColumnAlign, ColumnWidth, DataRow, DataTable, Decoration, ListItem,
        ListView, ListViewSubPart, StyledText, TreeTable, TreeTableNode,
    };

    /// A widget hit whose `area` reaches well past `viewport` on every
    /// side, standing in for a scroll's oversized atomic content.
    fn oversized_widget_hit(viewport: Rect) -> PaintedHit {
        let id = WidgetId::new("log");
        PaintedHit::Widget {
            id,
            area: Rect::new(
                viewport.x,
                viewport.y - 5.0,
                viewport.width,
                viewport.height + 10.0,
            ),
            widget: Rc::new(Button::new(id, "Log")),
        }
    }

    /// [`clip_hits_to_viewport`]'s whole acceptance scenario: a button
    /// painted above a scroll, whose own descendant content's `area`
    /// leaked up past the scroll's `viewport` and over the button's own
    /// row. A click on the button's row still resolves to the button —
    /// not the leaked content — and a point well above either never
    /// resolves to anything.
    #[test]
    fn clip_hits_to_viewport_keeps_a_sibling_painted_before_the_scroll() {
        let viewport = Rect::new(0.0, 1.0, 20.0, 9.0);
        let button_id = WidgetId::new("above");
        let button = PaintedHit::Widget {
            id: button_id,
            area: Rect::new(0.0, 0.0, 20.0, 1.0),
            widget: Rc::new(Button::new(button_id, "Above")),
        };
        let scroll = PaintedHit::Scroll {
            id: WidgetId::new("scroll"),
            viewport,
            axis: ScrollAxis::Vertical,
            content_len: 0.0,
            offset: 0.0,
            scrollbar: None,
            children: Vec::new(),
            tab_stop: false,
        };
        let mut hits = vec![button, scroll];
        let hits_before = hits.len();
        hits.push(oversized_widget_hit(viewport));
        clip_hits_to_viewport(&mut hits, hits_before, viewport);

        // The button's own row (y=0) sits outside the scroll's
        // `viewport` (which starts at y=1) and inside the leaked hit's
        // own pre-clip bounds, so an unclipped hit map would resolve this
        // click to the scroll's content instead of the button.
        assert_eq!(
            hit_test_painted(&hits, Point { x: 0.0, y: 0.0 }),
            Some((WidgetId::new("above"), HitDetail::WidgetBody))
        );

        // Still resolves to the content for a point genuinely inside the
        // viewport -- narrowing a hit's bounds doesn't drop it outright.
        assert_eq!(
            hit_test_painted(&hits, Point { x: 0.0, y: 5.0 }),
            Some((WidgetId::new("log"), HitDetail::WidgetBody))
        );
    }

    /// A hit whose bounds don't overlap `viewport` at all is dropped
    /// outright, not just narrowed to an empty rect that would never
    /// match any point anyway — so a caller iterating `hits` directly
    /// (rather than through [`hit_test_painted`]) never sees a
    /// zero-sized leftover.
    #[test]
    fn clip_hits_to_viewport_drops_a_hit_with_no_overlap() {
        let viewport = Rect::new(0.0, 10.0, 20.0, 5.0);
        let button_id = WidgetId::new("far-above");
        let mut hits = vec![PaintedHit::Widget {
            id: button_id,
            area: Rect::new(0.0, 0.0, 20.0, 1.0),
            widget: Rc::new(Button::new(button_id, "Above")),
        }];
        clip_hits_to_viewport(&mut hits, 0, viewport);
        assert!(hits.is_empty());
    }

    /// [`PaintedHit::Scroll`]'s own `scrollbar.track` is narrowed — a nested
    /// `Scroll` painted inside an outer one, straddling the OUTER
    /// viewport's own edge, must not keep a clickable track reaching past
    /// it.
    #[test]
    fn clip_hits_to_viewport_narrows_a_scrolls_scrollbar_track() {
        let viewport = Rect::new(0.0, 0.0, 20.0, 10.0);
        let track = Rect::new(19.0, 0.0, 1.0, 24.0);
        let scrollbar = Some(Scrollbar::vertical("track", track, 0.0, 100.0, 24.0, 1.0));
        let mut hits = vec![PaintedHit::Scroll {
            id: WidgetId::new("hit-test:scroll"),
            viewport: Rect::new(0.0, 0.0, 20.0, 24.0),
            axis: ScrollAxis::Vertical,
            content_len: 100.0,
            offset: 0.0,
            scrollbar,
            children: Vec::new(),
            tab_stop: false,
        }];
        clip_hits_to_viewport(&mut hits, 0, viewport);

        let PaintedHit::Scroll {
            scrollbar: Some(scrollbar),
            ..
        } = &hits[0]
        else {
            panic!("still a Scroll hit with a scrollbar");
        };
        // The track's own pre-clip span
        // (`y` in `[0, 24)`) reached past `viewport`'s bottom edge (`y` in
        // `[0, 10)`) -- narrowed, a point past the viewport's own edge
        // doesn't resolve to it.
        assert!(!scrollbar.track.contains(Point { x: 19.0, y: 20.0 }));
        assert!(scrollbar.track.contains(Point { x: 19.0, y: 5.0 }));
    }

    /// [`drag_roles_by_widget_id`]'s whole contract: every `String` key
    /// becomes the identical [`WidgetId`] a [`PaintedHit`] for that same
    /// leaf id would carry, each mapped to its own unchanged [`DragRole`],
    /// with none dropped and none merged into another entry.
    #[test]
    fn drag_roles_by_widget_id_rekeys_every_entry_to_the_matching_widget_id() {
        let mut roles = HashMap::new();
        roles.insert(
            "drag1".to_string(),
            DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            },
        );
        roles.insert(
            "drop1".to_string(),
            DragRole {
                draggable: false,
                drop_target: true,
                ..DragRole::default()
            },
        );

        let by_widget_id = drag_roles_by_widget_id(&roles);

        assert_eq!(by_widget_id.len(), 2);
        assert_eq!(
            by_widget_id.get(&WidgetId::new("drag1")),
            Some(&DragRole {
                draggable: true,
                drop_target: false,
                ..DragRole::default()
            })
        );
        assert_eq!(
            by_widget_id.get(&WidgetId::new("drop1")),
            Some(&DragRole {
                draggable: false,
                drop_target: true,
                ..DragRole::default()
            })
        );
    }

    /// An empty decode-time table rekeys to an empty `WidgetId`-keyed one
    /// — no entry is invented out of nowhere.
    #[test]
    fn drag_roles_by_widget_id_of_an_empty_table_is_empty() {
        assert!(drag_roles_by_widget_id(&HashMap::new()).is_empty());
    }

    fn two_item_list() -> ListView {
        ListView {
            id: WidgetId::new("list:drag"),
            title: None,
            items: vec![
                ListItem {
                    text: StyledText::plain("alpha"),
                    icon: None,
                    detail: None,
                    decoration: Decoration::Normal,
                },
                ListItem {
                    text: StyledText::plain("beta"),
                    icon: None,
                    detail: None,
                    decoration: Decoration::Normal,
                },
            ],
            selected_idx: 0,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            has_focus: true,
            bordered: false,
            h_scroll: 0,
            max_content_width: None,
            show_v_scrollbar: false,
            striped: false,
        }
    }

    fn two_row_table(id: &str) -> DataTable {
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new(id),
            columns: vec![Column {
                detail: None,
                title: "Name".into(),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            }],
            rows: vec![
                DataRow {
                    cells: vec![StyledText::plain("alpha")],
                    decoration: Decoration::Normal,
                },
                DataRow {
                    cells: vec![StyledText::plain("beta")],
                    decoration: Decoration::Normal,
                },
            ],
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: true,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: vec![],
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    fn two_row_tree_table() -> TreeTable {
        TreeTable::new(
            two_row_table("tree_table:drag"),
            vec![
                TreeTableNode::new(vec![0], 0),
                TreeTableNode::new(vec![1], 0),
            ],
        )
    }

    fn two_row_tree_table_model() -> quadraui::TreeTableModel {
        quadraui::TreeTableModel {
            id: WidgetId::new("tree_table_model:drag"),
            columns: vec![Column {
                detail: None,
                title: "Name".into(),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            }],
            nodes: vec![
                quadraui::TreeTableNodeData::leaf("alpha", vec![StyledText::plain("alpha")]),
                quadraui::TreeTableNodeData::leaf("beta", vec![StyledText::plain("beta")]),
            ],
            selected_id: None,
            selection_mode: Default::default(),
            selected_ids: Vec::new(),
            expanded: Vec::new(),
            has_focus: true,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            bordered: false,
            striped: false,
            cell_padding_x: None,
            folders_first: false,
            vim_keys: true,
            sort: None,
            sort_override: false,
            items_window: None,
            scroll_offset: None,
        }
    }

    fn two_row_tree() -> quadraui::TreeView {
        quadraui::TreeView {
            id: WidgetId::new("tree:drag"),
            rows: vec![
                quadraui::TreeRow {
                    path: vec![0],
                    indent: 0,
                    icon: None,
                    text: StyledText::plain("alpha"),
                    badge: None,
                    is_expanded: None,
                    decoration: Decoration::Normal,
                    edit: None,
                },
                quadraui::TreeRow {
                    path: vec![1],
                    indent: 0,
                    icon: None,
                    text: StyledText::plain("beta"),
                    badge: None,
                    is_expanded: None,
                    decoration: Decoration::Normal,
                    edit: None,
                },
            ],
            selection_mode: quadraui::SelectionMode::Single,
            selected_path: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            style: quadraui::TreeStyle::default(),
            has_focus: true,
        }
    }

    fn two_item_icon_grid() -> quadraui::IconGrid {
        quadraui::IconGrid {
            id: WidgetId::new("grid:drag"),
            items: vec![
                quadraui::IconGridItem {
                    id: WidgetId::new("grid:drag:item-0"),
                    icon: quadraui::Icon::new("\u{f15b}", "F"),
                    image: None,
                    label: StyledText::plain("alpha"),
                    detail: None,
                    decoration: Decoration::Normal,
                },
                quadraui::IconGridItem {
                    id: WidgetId::new("grid:drag:item-1"),
                    icon: quadraui::Icon::new("\u{f15b}", "F"),
                    image: None,
                    label: StyledText::plain("beta"),
                    detail: None,
                    decoration: Decoration::Normal,
                },
            ],
            selected_idx: 0,
            has_focus: true,
            scroll_offset: 0,
            tile_size: None,
        }
    }

    /// The absolute center point of `widget`'s own row `index` sub-region,
    /// read back from [`DynWidget::sub_regions`] itself — never a
    /// hardcoded coordinate — so a layout change to any of these widgets'
    /// row geometry can't make this test pass for the wrong reason.
    fn row_center(
        widget: &dyn DynWidget,
        layout: &dyn PrimitiveLayout,
        area: Rect,
        sub: quadraui::interactive::SubTarget,
    ) -> Point {
        let (rect, _) = widget
            .sub_regions(layout)
            .into_iter()
            .find(|(_, s)| *s == sub)
            .expect("row sub-region is present");
        Point::new(
            area.x + rect.x + rect.width / 2.0,
            area.y + rect.y + rect.height / 2.0,
        )
    }

    /// [`widget_row_at`]'s whole contract for a [`ListView`] painted away
    /// from the origin: an absolute point inside row 1's painted rect
    /// resolves to that row's index.
    #[test]
    fn widget_row_at_resolves_a_list_items_own_row() {
        let list = two_item_list();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(3.0, 5.0, 20.0, 10.0);
        let layout = Primitive::layout(&list, &ctx, area);
        let widget: &dyn DynWidget = &list;
        let point = row_center(widget, &layout, area, ListViewSubPart::Item(1).sub_target());
        assert_eq!(widget_row_at(widget, &layout, area, point), Some(1));
    }

    /// A list painted below a header band (non-zero `area.y`) resolves an
    /// absolute point against its widget-local sub-regions: row 0's
    /// painted rect names row 0, and the point that would be row 0 if the
    /// widget sat at the origin (now above the list) names no row.
    #[test]
    fn widget_row_at_converts_an_absolute_point_into_widget_local_space() {
        let list = two_item_list();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(0.0, 5.0, 20.0, 10.0);
        let layout = Primitive::layout(&list, &ctx, area);
        let widget: &dyn DynWidget = &list;
        let sub = ListViewSubPart::Item(0).sub_target();
        let painted = row_center(widget, &layout, area, sub);
        assert_eq!(widget_row_at(widget, &layout, area, painted), Some(0));
        let unshifted = row_center(widget, &layout, Rect::new(0.0, 0.0, 20.0, 10.0), sub);
        assert_eq!(widget_row_at(widget, &layout, area, unshifted), None);
    }

    /// Same contract for a [`DataTable`]: lands on `DataTableSubPart::Row`,
    /// decoded through that type's own `row()` rather than `ListViewSubPart`'s.
    #[test]
    fn widget_row_at_resolves_a_data_tables_own_row() {
        let table = two_row_table("table:drag");
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(4.0, 6.0, 20.0, 10.0);
        let layout = Primitive::layout(&table, &ctx, area);
        let widget: &dyn DynWidget = &table;
        let point = row_center(
            widget,
            &layout,
            area,
            quadraui::primitives::data_table::DataTableSubPart::Row(1).sub_target(),
        );
        assert_eq!(widget_row_at(widget, &layout, area, point), Some(1));
    }

    /// Same contract for a [`TreeTable`]: lands on the wrapped table's own
    /// row, decoded through `TreeTableSubPart::row()`.
    #[test]
    fn widget_row_at_resolves_a_tree_tables_own_row() {
        let tree_table = two_row_tree_table();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(2.0, 7.0, 30.0, 10.0);
        let layout = Primitive::layout(&tree_table, &ctx, area);
        let widget: &dyn DynWidget = &tree_table;
        let point = row_center(
            widget,
            &layout,
            area,
            quadraui::primitives::tree_table::TreeTableSubPart::Table(
                quadraui::primitives::data_table::DataTableSubPart::Row(1),
            )
            .sub_target(),
        );
        assert_eq!(widget_row_at(widget, &layout, area, point), Some(1));
    }

    /// Same contract for a [`quadraui::TreeTableModel`] (the
    /// `"tree_table_controller"` wire kind): its `sub_regions` forwards
    /// straight to the `TreeTable` it flattens to, so the same
    /// `TreeTableSubPart` decoding resolves a row on it too — this is the
    /// kind every `quadraui.app.TreeTable()` node actually decodes into,
    /// not [`TreeTable`] itself.
    #[test]
    fn widget_row_at_resolves_a_tree_table_models_own_row() {
        let model = two_row_tree_table_model();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(2.0, 7.0, 30.0, 10.0);
        let layout = Primitive::layout(&model, &ctx, area);
        let widget: &dyn DynWidget = &model;
        let point = row_center(
            widget,
            &layout,
            area,
            quadraui::primitives::tree_table::TreeTableSubPart::Table(
                quadraui::primitives::data_table::DataTableSubPart::Row(1),
            )
            .sub_target(),
        );
        assert_eq!(widget_row_at(widget, &layout, area, point), Some(1));
    }

    /// Same contract for a [`quadraui::TreeView`]: lands on
    /// `TreeViewSubPart::Row`, decoded through that type's own `row()`.
    #[test]
    fn widget_row_at_resolves_a_tree_views_own_row() {
        let tree = two_row_tree();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(1.0, 2.0, 20.0, 10.0);
        let layout = Primitive::layout(&tree, &ctx, area);
        let widget: &dyn DynWidget = &tree;
        let point = row_center(
            widget,
            &layout,
            area,
            quadraui::primitives::tree::TreeViewSubPart::Row(1).sub_target(),
        );
        assert_eq!(widget_row_at(widget, &layout, area, point), Some(1));
    }

    /// Same contract for a [`quadraui::IconGrid`]: lands on
    /// `IconGridSubPart::Item`, decoded through that type's own `item()`.
    #[test]
    fn widget_row_at_resolves_an_icon_grids_own_item() {
        let grid = two_item_icon_grid();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(2.0, 3.0, 40.0, 10.0);
        let layout = Primitive::layout(&grid, &ctx, area);
        let widget: &dyn DynWidget = &grid;
        let point = row_center(
            widget,
            &layout,
            area,
            quadraui::primitives::icon_grid::IconGridSubPart::Item(1).sub_target(),
        );
        assert_eq!(widget_row_at(widget, &layout, area, point), Some(1));
    }

    /// A point that misses every sub-region entirely (far outside the
    /// widget's own painted area) resolves to no row, not a panic or a
    /// stale index.
    #[test]
    fn widget_row_at_misses_a_point_outside_every_sub_region() {
        let list = two_item_list();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(0.0, 0.0, 20.0, 10.0);
        let layout = Primitive::layout(&list, &ctx, area);
        let widget: &dyn DynWidget = &list;
        assert_eq!(
            widget_row_at(widget, &layout, area, Point::new(1000.0, 1000.0)),
            None
        );
    }

    /// A widget kind this function doesn't special-case (a plain
    /// [`Button`]) never resolves to a row, whatever `point` is — the
    /// downcast chain simply finds nothing to decode.
    #[test]
    fn widget_row_at_is_none_for_a_widget_kind_with_no_row_concept() {
        let button = Button::new(WidgetId::new("btn:drag"), "Go");
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let area = Rect::new(0.0, 0.0, 10.0, 1.0);
        let layout = Primitive::layout(&button, &ctx, area);
        let widget: &dyn DynWidget = &button;
        assert_eq!(
            widget_row_at(widget, &layout, area, Point::new(1.0, 0.0)),
            None
        );
    }
}
