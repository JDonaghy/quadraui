//! Container drag state, plus the small hit-map lookups
//! ([`find_split_layout`], [`find_split_tree_layout`], [`scroll_view_at`],
//! [`scroll_scrollbar`], [`enclosing_scroll_child`]) that arm and drive
//! them. A binding arms [`ActiveDrag`]/[`ScrollDrag`] on the matching
//! `MouseDown` and clears it on the matching `MouseUp`; while armed, every
//! `MouseMoved` becomes a synthesized `UiEvent::SplitDividerDragged`/
//! `ScrollOffsetChanged` instead of the raw move. A widget's own drags (a
//! table's column divider, a list's or tree's scrollbar thumb) are the
//! widget's: it captures the pointer through its `Interactive::handle`.
//! [`GestureDrag`] is a different shape entirely: a generic draggable/
//! drop-target gesture over ANY leaf `InteractionEngine::drag_roles`
//! marks, rather than a fixed-geometry divider/thumb — see its own doc,
//! and [`DragGestureWireEvent`] for what it reports. A [`GestureDrag`]
//! whose pointer leaves the window ([`pointer_left_window`]) asks the
//! binding for the files its rows stand for and hands them to the OS as a
//! drag-out session — see `InteractionEngine::handle`'s `MouseMoved` arm.

use std::collections::HashMap;

use quadraui::primitives::scrollbar::ThumbDrag;
use quadraui::{
    Point, ScrollAxis, ScrollView, Scrollbar, SplitHit, SplitLayout, SplitTreeLayout, WidgetId,
};

use crate::hit::{hit_test_painted, HitDetail, PaintedHit};
use crate::wire::DragRole;

/// A divider drag in progress: armed by the binding's own event handler on a
/// `MouseDown` landing on `HitDetail::SplitDivider` (a two-pane
/// [`quadraui::Split`]) or `HitDetail::SplitTreeDivider` (one divider of a
/// [`quadraui::SplitTree`]), and cleared on the matching `MouseUp`. Either
/// variant snapshots the layout as painted the frame the drag started,
/// rather than re-reading it each move, so a drag stays anchored to the
/// geometry the user actually grabbed even if a handler-driven re-render
/// shifts the divider under the cursor mid-drag.
pub enum ActiveDrag {
    Split {
        tree: WidgetId,
        layout: SplitLayout,
    },
    SplitTree {
        tree: WidgetId,
        split_index: usize,
        layout: SplitTreeLayout,
    },
}

impl ActiveDrag {
    /// The tree/split this drag is resizing — the `widget`
    /// `UiEvent::SplitDividerDragged::tree` should carry.
    pub fn tree(&self) -> WidgetId {
        match self {
            ActiveDrag::Split { tree, .. } | ActiveDrag::SplitTree { tree, .. } => *tree,
        }
    }

    /// The `UiEvent::SplitDividerDragged::split_index` this drag should
    /// carry — always `0` for a two-pane `Split` (it has exactly one
    /// divider, with no pre-order addressing of its own), or the dragged
    /// divider's own `SplitTreeDivider::split_index` for a `SplitTree`.
    pub fn split_index(&self) -> usize {
        match self {
            ActiveDrag::Split { .. } => 0,
            ActiveDrag::SplitTree { split_index, .. } => *split_index,
        }
    }

    /// The ratio that puts the dragged divider's leading edge at `point`
    /// (same absolute frame as the snapshotted layout), clamped to
    /// `[0.0, 1.0]` — [`SplitLayout::ratio_at`] /
    /// [`quadraui::SplitTreeDivider::ratio_at`], the exact inverse of the
    /// layout the divider was painted from. A two-pane split with no room
    /// to drag in keeps its resolved ratio; a tree divider with none (or
    /// one the snapshot no longer has) answers `None`, and the caller
    /// leaves that move a no-op.
    pub fn ratio_at(&self, point: Point) -> Option<f32> {
        match self {
            ActiveDrag::Split { layout, .. } => Some(layout.ratio_at(point)),
            ActiveDrag::SplitTree {
                layout,
                split_index,
                ..
            } => layout
                .dividers
                .iter()
                .find(|d| d.split_index == *split_index)?
                .ratio_at(point),
        }
    }
}

/// Re-finds the [`SplitLayout`] whose divider `id` claims at `point`, so a
/// `MouseDown` landing on `HitDetail::SplitDivider` can snapshot it into an
/// [`ActiveDrag`]. Re-runs the hit-test (rather than trusting
/// [`crate::hit::hit_test_painted`]'s already-discarded match) because
/// `PaintedHit::Split` never stores its own id — only `SplitHit`'s variants
/// carry one — so the id has to be recovered the same way
/// [`crate::hit::hit_test_painted`] found it the first time.
pub fn find_split_layout(
    hit_map: &[PaintedHit],
    point: Point,
    id: WidgetId,
) -> Option<SplitLayout> {
    hit_map.iter().rev().find_map(|hit| match hit {
        PaintedHit::Split { layout } => {
            matches!(layout.hit_test(point.x, point.y), SplitHit::Divider(hit_id) if hit_id == id)
                .then(|| layout.clone())
        }
        _ => None,
    })
}

/// Re-finds the [`SplitTreeLayout`] painted under id `id`, so a `MouseDown`
/// landing on `HitDetail::SplitTreeDivider` can snapshot it into an
/// [`ActiveDrag::SplitTree`] — mirrors [`find_split_layout`], minus the
/// re-run hit-test: unlike [`PaintedHit::Split`], [`PaintedHit::SplitTree`]
/// already stores its own id directly.
pub fn find_split_tree_layout(hit_map: &[PaintedHit], id: WidgetId) -> Option<SplitTreeLayout> {
    hit_map.iter().rev().find_map(|hit| match hit {
        PaintedHit::SplitTree { id: hit_id, layout } if *hit_id == id => Some(layout.clone()),
        _ => None,
    })
}

/// A `Scroll` scrollbar thumb drag in progress: armed by the binding's own
/// event handler on a `MouseDown` landing on `HitDetail::ScrollScrollbarThumb`,
/// and cleared on the matching `MouseUp`. `axis` is the dragged
/// scrollbar's own [`ScrollAxis`] — [`Self`]'s own `MouseMoved`
/// continuation reads `position.y` for [`ScrollAxis::Vertical`],
/// `position.x` for [`ScrollAxis::Horizontal`].
pub struct ScrollDrag {
    pub widget: WidgetId,
    pub axis: ScrollAxis,
    pub drag: ThumbDrag,
}

/// Rebuilds the [`quadraui::ScrollView`] [`crate::render::paint_scroll`]
/// painted this frame for the `Scroll` hit under id `id`, so the engine's
/// own wheel/keyboard/scrollbar handling can resolve a new offset through
/// `ScrollView::handle_wheel`/`handle_key`/`scroll_by` — this crate never
/// re-derives that math itself. `None` if `id` isn't a `Scroll` in the
/// current hit map. The construction itself is
/// [`crate::render::scroll_view_at`]'s own — shared rather than
/// re-implemented, so the two never drift apart on how a `ScrollView` is
/// rebuilt from a `Scroll`'s painted fields.
pub fn scroll_view_at(hit_map: &[PaintedHit], id: WidgetId) -> Option<ScrollView> {
    hit_map.iter().find_map(|hit| match hit {
        PaintedHit::Scroll {
            id: hit_id,
            viewport,
            axis,
            content_len,
            offset,
            ..
        } if *hit_id == id => Some(crate::render::scroll_view_at(
            id,
            *axis,
            *viewport,
            *content_len,
            *offset,
        )),
        _ => None,
    })
}

/// The [`Scrollbar`] [`crate::render::paint_scroll`] painted this frame for
/// the `Scroll` hit under id `id`, or `None` when that scroll isn't in the
/// current hit map or has nothing to scroll (no scrollbar painted) — used
/// both to arm a thumb drag
/// ([`Scrollbar::travel`], feeding [`ThumbDrag::begin`]'s own `travel`) and
/// to page the track ([`Scrollbar::press_zone`]).
pub fn scroll_scrollbar(hit_map: &[PaintedHit], id: WidgetId) -> Option<Scrollbar> {
    hit_map.iter().find_map(|hit| match hit {
        PaintedHit::Scroll {
            id: hit_id,
            scrollbar: Some(scrollbar),
            ..
        } if *hit_id == id => Some(scrollbar.clone()),
        _ => None,
    })
}

/// The enclosing `Scroll`'s own id and `child`'s own `(start, len)` within
/// it, for whichever `Scroll` hit (if any) lists `child` among its own
/// [`PaintedHit::Scroll::children`] — used to scroll a child that just
/// received keyboard focus fully into view, and to decide whether
/// PageUp/PageDown/Home/End should scroll the enclosing `Scroll` rather
/// than route to the focused child itself. There is no reverse index from
/// child to parent, so this scans every `Scroll` hit painted this frame;
/// `children` is only ever populated for a direct `Leaf` child (see that
/// field's own doc), so a child nested two `Scroll`s deep, or under a
/// `Row`/`Column`/`Split`/… inside one, never matches either — out of
/// scope for now, same as `children` itself.
pub fn enclosing_scroll_child(
    hit_map: &[PaintedHit],
    child: WidgetId,
) -> Option<(WidgetId, f32, f32)> {
    hit_map.iter().find_map(|hit| match hit {
        PaintedHit::Scroll { id, children, .. } => children
            .iter()
            .find(|c| c.id == child)
            .map(|c| (*id, c.start, c.len)),
        _ => None,
    })
}

/// A draggable-leaf gesture in progress: armed by
/// [`crate::engine::InteractionEngine::handle`] on a `MouseDown` landing on
/// a leaf whose [`DragRole::draggable`] is set (per
/// [`crate::engine::InteractionEngine::drag_roles`]), continued on every
/// `MouseMoved` via [`gesture_target_at`], and cleared on the matching
/// `MouseUp` — mirrors [`ActiveDrag`]'s own arm/continue/clear lifecycle,
/// but tracks an opaque drag source/target pair (any leaf, keyed by
/// whatever [`crate::wire::DecodeDiagnostics::drag_roles`] recorded for it)
/// rather than a fixed divider/thumb geometry. Unlike every other drag in
/// this module, arming one never rewrites the raw `MouseMoved`/`MouseUp`
/// into a replacement `UiEvent`: a draggable leaf's own click/selection
/// semantics (e.g. a `List` row's `ListViewEvent::SelectionChanged`) keep
/// firing exactly as without a gesture armed, and
/// `InteractionEngine::handle` dispatches the
/// [`DragGestureWireEvent::DragStarted`]/`DragOver`/
/// `Dropped` wire events alongside them, through
/// [`crate::engine::EventSink::dispatch_drag_gesture`].
pub struct GestureDrag {
    /// The leaf the gesture started on.
    pub source: WidgetId,
    /// The [`HitDetail`] the originating `MouseDown` landed on within
    /// [`Self::source`] — [`HitDetail::WidgetBody`] for a widget leaf,
    /// which resolves its own sub-regions.
    pub source_detail: HitDetail,
    /// [`DragGestureWireEvent::DragStarted`]'s own `indices`, resolved once
    /// at arm time and carried unchanged through to
    /// [`DragGestureWireEvent::Dropped`] — see
    /// [`drag_source_indices`] for how it is derived.
    pub indices: Vec<usize>,
    /// The [`quadraui::Modifiers`] the arming `MouseDown` carried — the
    /// only point in this gesture's lifetime a backend reports them (see
    /// [`DragGestureWireEvent`]'s own doc), so every `DragOver`/`Dropped`
    /// this gesture dispatches reports this same frozen snapshot.
    pub modifiers: quadraui::Modifiers,
    /// The leaf (and its own [`HitDetail`]) currently under the pointer,
    /// when that leaf's own [`DragRole::drop_target`] is set — `None`
    /// while the pointer hovers nothing accepting a drop, including right
    /// after arming (before the first `MouseMoved`). Updated by every
    /// `MouseMoved` while this gesture is armed, via [`gesture_target_at`];
    /// read back on the terminating `MouseUp` to resolve `Dropped`'s own
    /// target — a `MouseUp` with this still `None` ends the gesture as
    /// [`DragGestureWireEvent::DragCancelled`] instead.
    pub target: Option<(WidgetId, HitDetail)>,
    /// Whether the pointer is outside the window and this gesture has
    /// already asked [`crate::engine::EventSink::drag_out_paths`] for this
    /// excursion — set on the first `MouseMoved` outside the window, cleared
    /// on the first one back inside, so a drag that leaves, returns and
    /// leaves again asks once per exit rather than once per move. See
    /// [`pointer_left_window`].
    pub drag_out_attempted: bool,
}

/// Whether `point` lies outside `window` — the `(0, 0)`-origin rect of
/// the backend's current viewport. A GUI backend keeps reporting
/// `MouseMoved` to the view that received the press while the button is
/// held, including positions past the window's own edges (negative, or
/// beyond its width/height); an armed [`GestureDrag`] reading such a
/// position is the backend-neutral signal that a row drag left the
/// window. A terminal never reports a cell outside its own grid, so on TUI
/// this is never `true`.
pub fn pointer_left_window(window: quadraui::Rect, point: Point) -> bool {
    !window.contains(point)
}

/// The drop-target `(id, HitDetail)` the pointer at `point` currently
/// resolves to, if any — `None` when `point` lands on nothing painted this
/// frame, or on a leaf whose `drag_roles` entry has
/// [`DragRole::drop_target`] `false` (including a leaf absent from
/// `drag_roles` altogether, the common case for a binding that never calls
/// [`crate::engine::InteractionEngine::set_drag_roles`]). The `MouseMoved`
/// continuation of an armed [`GestureDrag`] calls this on every move to
/// decide whether its own [`GestureDrag::target`] changed — a target hit
/// on the gesture's own [`GestureDrag::source`] counts the same as any
/// other leaf: nothing here special-cases "dropping back onto where the
/// drag started" as a no-op, since that's just as meaningful a drop as any
/// other for a leaf marked both `draggable` and `drop_target` (e.g.
/// reordering a `List` by dragging one row onto another row of the same
/// list).
pub fn gesture_target_at(
    hit_map: &[PaintedHit],
    drag_roles: &HashMap<WidgetId, DragRole>,
    point: Point,
) -> Option<(WidgetId, HitDetail)> {
    let (id, detail) = hit_test_painted(hit_map, point)?;
    if drag_roles.get(&id).is_some_and(|role| role.drop_target) {
        Some((id, detail))
    } else {
        None
    }
}

/// The row index [`HitDetail::Row`] carries, or `None` for every other
/// [`HitDetail`] variant — a leaf with no row concept of its own (a plain
/// draggable `Button`) always resolves to `None` this way. Used both for
/// [`DragGestureWireEvent::DragStarted`]'s own `indices` (via
/// [`drag_source_indices`], which cares only about the *source* leaf's row
/// shape) and, gated through [`drag_target_idx`], for a drop *target*'s
/// `target_idx`.
pub(crate) fn drag_row_index(detail: &HitDetail) -> Option<usize> {
    match detail {
        HitDetail::Row { index } => Some(*index),
        _ => None,
    }
}

/// The `target_idx` a drop onto `detail` on drop-target leaf `id` resolves
/// to: [`drag_row_index`]'s own answer when `id`'s
/// [`DragRole::drop_target_kind`](crate::wire::DropTargetKind) is
/// [`crate::wire::DropTargetKind::Rows`], or `None` unconditionally when it
/// is [`crate::wire::DropTargetKind::Widget`] — a leaf marked
/// `"drop_target": "widget"` (or the bare legacy `true`, which
/// [`crate::wire::value::drag_role_from_leaf_value`] maps onto the same
/// variant) drops onto the whole widget, never a specific row, regardless
/// of whether the hit under the pointer happens to be a
/// [`HitDetail::Row`]. `id` absent from `drag_roles` (defensive only: both
/// call sites only reach here for a leaf [`gesture_target_at`] already
/// matched against that same map) falls back to the same `Widget` default
/// [`DragRole`] itself uses.
pub(crate) fn drag_target_idx(
    drag_roles: &HashMap<WidgetId, DragRole>,
    id: WidgetId,
    detail: &HitDetail,
) -> Option<usize> {
    match drag_roles.get(&id).map(|role| role.drop_target_kind) {
        Some(crate::wire::DropTargetKind::Rows) => drag_row_index(detail),
        _ => None,
    }
}

/// [`DragGestureWireEvent::DragStarted`]/`Dropped`'s own `indices`: the
/// dragged widget's full current multi-selection when `row` is already
/// part of it, else `row` alone — `vec![]` when `row` is `None` (the press
/// landed on no row at all). Reads `id`'s [`quadraui::Interactive::State`]
/// back out of `states` through [`quadraui::WidgetStateStore::get`] —
/// read-only, so calling this never seeds a default state for a widget
/// that has never handled an event — and only [`ListViewState`],
/// [`DataTableState`], [`TreeViewState`], [`TreeTableState`] (via its own
/// wrapped [`DataTableState`]) and [`TreeTableModelState`] (via its own
/// wrapped [`TreeTableState`]) carry a multi-selection; every other
/// widget's own state (an `IconGrid`'s single tile, a `TabBar`'s single
/// active tab) has none, so `row` alone is always the answer there.
///
/// [`ListViewState`]: quadraui::primitives::list::ListViewState
/// [`DataTableState`]: quadraui::primitives::data_table::DataTableState
/// [`TreeViewState`]: quadraui::primitives::tree::TreeViewState
/// [`TreeTableState`]: quadraui::primitives::tree_table::TreeTableState
/// [`TreeTableModelState`]: quadraui::TreeTableModelState
pub fn drag_source_indices(
    states: &quadraui::WidgetStateStore,
    id: WidgetId,
    row: Option<usize>,
) -> Vec<usize> {
    let Some(row) = row else {
        return Vec::new();
    };
    let selection = states.get(&id).and_then(selected_rows_in_state);
    match selection {
        Some(selected) if selected.contains(&row) => selected.to_vec(),
        _ => vec![row],
    }
}

/// The multi-selection [`crate::types::SelectionCore::selected`] slice
/// inside whichever row-oriented widget's own [`Interactive::State`]
/// `state` downcasts to — see [`drag_source_indices`] for the full list.
/// `None` for every other widget's own state shape.
///
/// `DataTableState`/`TreeViewState`/`TreeTableState`/`TreeTableModelState`
/// only exist in `quadraui` behind its own backend features
/// (`gtk`/`tui`/`win`/`macos`) — with none on, only `ListViewState`
/// (unconditional) is left to check.
///
/// [`crate::types::SelectionCore::selected`]: quadraui::types::SelectionCore
/// [`Interactive::State`]: quadraui::Interactive
fn selected_rows_in_state(state: &dyn std::any::Any) -> Option<&[usize]> {
    use quadraui::primitives::list::ListViewState;

    if let Some(s) = state.downcast_ref::<ListViewState>() {
        return Some(&s.selection.selected);
    }

    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    {
        use quadraui::primitives::data_table::DataTableState;
        use quadraui::primitives::tree::TreeViewState;
        use quadraui::primitives::tree_table::TreeTableState;
        use quadraui::TreeTableModelState;

        if let Some(s) = state.downcast_ref::<DataTableState>() {
            return Some(&s.selection.selected);
        }
        if let Some(s) = state.downcast_ref::<TreeViewState>() {
            return Some(&s.selection.selected);
        }
        if let Some(s) = state.downcast_ref::<TreeTableState>() {
            return Some(&s.table.selection.selected);
        }
        if let Some(s) = state.downcast_ref::<TreeTableModelState>() {
            return Some(s.selected_rows());
        }
    }

    None
}

/// Wire-shaped drag-gesture event [`crate::engine::InteractionEngine::handle`]
/// dispatches through [`crate::engine::EventSink::dispatch_drag_gesture`],
/// a default method on that trait: it defaults to ignoring the event and
/// reporting [`quadraui::Reaction::Continue`], so every existing
/// [`crate::engine::EventSink`] impl keeps compiling unchanged until a
/// binding deliberately overrides it to thread this to its own callback.
/// `modifiers` is always [`GestureDrag::modifiers`]'s own frozen snapshot
/// — the arming `MouseDown` is the only point in a gesture's lifetime a
/// backend reports modifier state, so a continuation or ending event
/// carries whatever was held down at the start, never a later change; on
/// TUI that is only ever what SGR mouse reporting carries (Shift/Alt/Ctrl,
/// never `cmd`). Derives `Serialize` only, not `Deserialize`: this crate
/// has no reverse (host -> engine) decode path for it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DragGestureWireEvent {
    /// A `MouseDown` landed on a leaf
    /// [`crate::engine::InteractionEngine::drag_roles`] marks
    /// [`crate::wire::DragRole::draggable`] — the gesture's own arming
    /// moment. Dispatched before the leaf's own ordinary click/selection
    /// semantics (if any) also fire through [`crate::engine::EventSink::dispatch`]
    /// for the same `MouseDown` — the two are independent effects of one
    /// press, not alternatives. `indices` is `id`'s full current
    /// multi-selection when the pressed row is already part of it, else
    /// just the pressed row — see [`drag_source_indices`].
    DragStarted { id: WidgetId, indices: Vec<usize> },
    /// The pointer moved onto a NEW leaf `drag_roles` marks
    /// [`crate::wire::DragRole::drop_target`] while the gesture above is
    /// still armed — dispatched once per target change (including back to
    /// the same leaf under a different row), never on every `MouseMoved`
    /// pixel that lands on the unchanged target. `target_idx` is the row
    /// under the pointer within `id`, or `None` when the hit has no row
    /// address (a [`crate::wire::DropTargetKind::Widget`] target, or any
    /// other non-row sub-part).
    DragOver {
        id: WidgetId,
        target_idx: Option<usize>,
        modifiers: quadraui::Modifiers,
    },
    /// The gesture ended (`MouseUp`) while hovering a valid drop target —
    /// the host applies whatever mutation `indices` (out of `source_id`)
    /// dropped onto `target_id`/`target_idx` stands for (e.g. reordering a
    /// `List`'s own backing collection). A `MouseUp` with no drop target
    /// under the pointer reports [`Self::DragCancelled`] instead.
    Dropped {
        source_id: WidgetId,
        indices: Vec<usize>,
        target_id: WidgetId,
        target_idx: Option<usize>,
        modifiers: quadraui::Modifiers,
    },
    /// The gesture ended (`MouseUp`) with no valid drop target under the
    /// pointer — the counterpart of [`Self::Dropped`] for a drag released
    /// over nothing, so a host can clear whatever "dragging" affordance it
    /// painted for `id` without having to infer "no `Dropped` arrived"
    /// itself.
    DragCancelled { id: WidgetId },
}
