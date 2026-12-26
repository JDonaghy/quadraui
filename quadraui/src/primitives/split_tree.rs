//! `SplitTree` primitive: an N-way recursive tree of `Split`-style
//! dividers. Generalises [`crate::Split`] (a single two-pane divider)
//! to arbitrary nesting — vimcode's editor-group splits and in-group
//! vim window splits (`GroupLayout` / `WindowLayout` in
//! `vimcode/src/core/window.rs`) are both instances of this shape
//!
//! # Relationship to `Split`
//!
//! [`crate::Split`] stays the primitive for a single two-pane boundary
//! — most consumers (sidebar/editor, diff view) only ever need one.
//! `SplitTree` is for hosts that need arbitrary nesting with per-node
//! ratio state addressed by a stable pre-order index. Leaf identity,
//! ratio mutation by index, and parent lookup have no analogue in `Split`.
//!
//! # `SplitDirection` note for vimcode adopters
//!
//! `SplitTree` reuses [`crate::primitives::split::SplitDirection`] for
//! internal consistency with `Split` (same crate, same mental model).
//! vimcode's own `core::window::SplitDirection` has the **opposite**
//! meaning (`Horizontal` = split top/bottom there, vs. side-by-side
//! here) — mapping that on adoption is vimcode's job, not a bug here.
//!
//! # Backend contract
//!
//! **Descriptor + layout only — no default rasteriser opinion beyond
//! divider chrome.** Like `Split`, `SplitTree` describes leaf rects and
//! divider geometry; hosts paint leaf content into the returned leaf
//! rects. Backends draw only the divider lines, using the same visual
//! convention as `Split`.
//!
//! # One source of truth
//!
//! [`SplitTree::layout`] computes both leaf rects and divider geometry
//! in a single recursive pass so they structurally cannot diverge.
//! [`SplitTreeDivider::cell_position`] is the single conversion both a
//! TUI rasteriser's paint call and [`SplitTreeLayout::hit_test_divider_cell`]
//! must use — see their doc comments.

use crate::cell_surface::BorderSet;
use crate::event::{Point, Rect};
use crate::types::WidgetId;
use serde::{Deserialize, Serialize};

pub use crate::primitives::split::SplitDirection;

/// Ratio range enforced by [`SplitTree::set_ratio_at_index`],
/// [`SplitTree::adjust_ratio_at_index`], and
/// [`SplitTree::set_all_ratios`] — mirrors vimcode's `GroupLayout` /
/// `WindowLayout` convention of never letting a pane collapse to
/// zero-width. Hosts that need pixel-precise minimums (like
/// [`crate::Split::first_min`] / [`crate::Split::second_min`]) should
/// clamp further downstream using the resolved leaf rects from
/// [`SplitTree::layout`].
pub const MIN_RATIO: f32 = 0.1;
/// See [`MIN_RATIO`].
pub const MAX_RATIO: f32 = 0.9;

/// Declarative description of an N-way recursive split tree. A `Leaf`
/// carries the [`WidgetId`] of whatever the host is arranging (an
/// editor group, a vim window, a panel — anything). A `Split` node
/// divides its bounds into `first` / `second` sub-trees along
/// `direction` at `ratio` (fraction of the container's cross-axis
/// length given to `first`, `0.0..=1.0`), same convention as
/// [`crate::Split::ratio`].
///
/// # Examples
///
/// ```
/// use quadraui::{Point, Rect, SplitDirection, SplitTree, SplitTreeMeasure, WidgetId};
///
/// let tree = SplitTree::split(
///     SplitDirection::Horizontal,
///     0.5,
///     SplitTree::leaf(WidgetId::new("group:left")),
///     SplitTree::leaf(WidgetId::new("group:right")),
/// );
///
/// let bounds = Rect::new(0.0, 0.0, 80.0, 24.0);
/// let layout = tree.layout(bounds, SplitTreeMeasure::new(1.0));
///
/// assert_eq!(layout.leaves.len(), 2);
/// assert_eq!(
///     layout.hit_test_leaf(Point::new(1.0, 1.0)),
///     Some(&WidgetId::new("group:left"))
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SplitTree {
    /// A single leaf — no further nesting at this position.
    Leaf(WidgetId),
    /// A split containing two sub-trees.
    ///
    /// `#[non_exhaustive]`: construct via [`SplitTree::split`] (then
    /// [`SplitTree::with_min_sizes`] if needed), not a struct literal —
    /// this lets the variant gain fields later (as `first_min`/
    /// `second_min` did) without that being a breaking change for any
    /// downstream crate matching or building one by hand. A same-crate
    /// `match` may still destructure every named field directly; only
    /// external construction and exhaustive matching are restricted.
    #[non_exhaustive]
    Split {
        direction: SplitDirection,
        /// Ratio of space given to `first` (`0.0..=1.0`).
        ratio: f32,
        first: Box<SplitTree>,
        second: Box<SplitTree>,
        /// Minimum size of `first` in the backend's native unit, applied
        /// by [`SplitTree::layout`]. `0.0` = no minimum. Set via
        /// [`SplitTree::with_min_sizes`] — not exposed as a `split()`
        /// argument, so existing call sites keep compiling.
        #[serde(default)]
        first_min: f32,
        /// Minimum size of `second`. See `first_min`.
        #[serde(default)]
        second_min: f32,
        /// Line family the cell painter draws this node's divider with
        /// (see [`BorderSet`]'s divider mapping). Pixel backends paint
        /// their thin sash regardless. Set via
        /// [`SplitTree::with_divider`].
        #[serde(default)]
        divider: BorderSet,
    },
}

impl SplitTree {
    /// Create a new leaf tree with a single widget.
    pub fn leaf(id: WidgetId) -> Self {
        SplitTree::Leaf(id)
    }

    /// Create a new split tree from two sub-trees.
    pub fn split(
        direction: SplitDirection,
        ratio: f32,
        first: SplitTree,
        second: SplitTree,
    ) -> Self {
        SplitTree::Split {
            direction,
            ratio,
            first: Box::new(first),
            second: Box::new(second),
            first_min: 0.0,
            second_min: 0.0,
            divider: BorderSet::Square,
        }
    }

    /// Attach minimum pane sizes (backend native units) to this node,
    /// enforced by [`SplitTree::layout`] the same way
    /// [`crate::Split::first_min`] / [`crate::Split::second_min`] are.
    /// No-op on a `Leaf` — there's nothing to constrain.
    ///
    /// ```
    /// use quadraui::{SplitDirection, SplitTree, WidgetId};
    ///
    /// let tree = SplitTree::split(
    ///     SplitDirection::Horizontal,
    ///     0.5,
    ///     SplitTree::leaf(WidgetId::new("a")),
    ///     SplitTree::leaf(WidgetId::new("b")),
    /// )
    /// .with_min_sizes(10.0, 10.0);
    /// ```
    pub fn with_min_sizes(mut self, first_min: f32, second_min: f32) -> Self {
        if let SplitTree::Split {
            first_min: fm,
            second_min: sm,
            ..
        } = &mut self
        {
            *fm = first_min;
            *sm = second_min;
        }
        self
    }

    /// Set the line family this node's divider paints with on a cell
    /// grid — `BorderSet::Double` for `║`/`═`, `BorderSet::Heavy` for
    /// `┃`/`━`. No-op on a `Leaf`, which has no divider.
    ///
    /// ```
    /// use quadraui::{BorderSet, SplitDirection, SplitTree, WidgetId};
    ///
    /// let tree = SplitTree::split(
    ///     SplitDirection::Horizontal,
    ///     0.5,
    ///     SplitTree::leaf(WidgetId::new("a")),
    ///     SplitTree::leaf(WidgetId::new("b")),
    /// )
    /// .with_divider(BorderSet::Double);
    /// assert_eq!(tree.divider_lines(), vec![BorderSet::Double]);
    /// ```
    pub fn with_divider(mut self, divider: BorderSet) -> Self {
        if let SplitTree::Split { divider: d, .. } = &mut self {
            *d = divider;
        }
        self
    }

    /// Every split node's divider line family, in pre-order — index `i`
    /// is the divider whose [`SplitTreeDivider::split_index`] is `i`.
    pub fn divider_lines(&self) -> Vec<BorderSet> {
        let mut out = Vec::new();
        self.collect_divider_lines(&mut out);
        out
    }

    fn collect_divider_lines(&self, out: &mut Vec<BorderSet>) {
        if let SplitTree::Split {
            first,
            second,
            divider,
            ..
        } = self
        {
            out.push(*divider);
            first.collect_divider_lines(out);
            second.collect_divider_lines(out);
        }
    }

    /// True if this node is a leaf (no nesting).
    pub fn is_leaf(&self) -> bool {
        matches!(self, SplitTree::Leaf(_))
    }

    /// Leaf ids in pre-order (left-to-right / top-to-bottom).
    pub fn leaf_ids(&self) -> Vec<WidgetId> {
        let mut out = Vec::new();
        self.collect_leaf_ids(&mut out);
        out
    }

    fn collect_leaf_ids(&self, out: &mut Vec<WidgetId>) {
        match self {
            SplitTree::Leaf(id) => out.push(*id),
            SplitTree::Split { first, second, .. } => {
                first.collect_leaf_ids(out);
                second.collect_leaf_ids(out);
            }
        }
    }

    /// Count the number of leaves in the tree.
    pub fn leaf_count(&self) -> usize {
        match self {
            SplitTree::Leaf(_) => 1,
            SplitTree::Split { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }

    /// Count the number of internal `Split` nodes in the tree (i.e. the
    /// number of dividers `layout` will produce).
    pub fn split_count(&self) -> usize {
        match self {
            SplitTree::Leaf(_) => 0,
            SplitTree::Split { first, second, .. } => {
                1 + first.split_count() + second.split_count()
            }
        }
    }

    /// Compute leaf rects + divider geometry in one pre-order pass —
    /// the single source of truth both rasterisers and hosts' hit-test
    /// calls consume, so paint and click can never read a leaf rect or
    /// divider position derived from two different formulas (see
    /// module docs).
    pub fn layout(&self, bounds: Rect, measure: SplitTreeMeasure) -> SplitTreeLayout {
        self.layout_snapped(bounds, measure, false)
    }

    /// [`Self::layout`] on a cell grid: one-cell dividers, each placed at
    /// the whole cell its unrounded position truncates to (the cell
    /// [`SplitTreeDivider::cell_position`] names), with both neighbouring
    /// sub-trees laid out against that cell. A leaf rect therefore ends
    /// exactly at the divider cell painted beside it and the next one
    /// starts right after it, so leaf content never paints over a divider
    /// and a click on the divider cell resolves to the divider, not a
    /// leaf.
    pub fn cell_layout(&self, bounds: Rect) -> SplitTreeLayout {
        self.layout_snapped(bounds, SplitTreeMeasure::new(CELL_DIVIDER_THICKNESS), true)
    }

    fn layout_snapped(
        &self,
        bounds: Rect,
        measure: SplitTreeMeasure,
        snap: bool,
    ) -> SplitTreeLayout {
        let mut leaves = Vec::new();
        let mut dividers = Vec::new();
        let mut counter = 0usize;
        self.layout_into(
            bounds,
            measure,
            snap,
            &mut counter,
            &mut leaves,
            &mut dividers,
        );
        SplitTreeLayout {
            bounds,
            leaves,
            dividers,
        }
    }

    fn layout_into(
        &self,
        bounds: Rect,
        measure: SplitTreeMeasure,
        snap: bool,
        counter: &mut usize,
        leaves: &mut Vec<(WidgetId, Rect)>,
        dividers: &mut Vec<SplitTreeDivider>,
    ) {
        match self {
            SplitTree::Leaf(id) => leaves.push((*id, bounds)),
            SplitTree::Split {
                direction,
                ratio,
                first,
                second,
                first_min,
                second_min,
                ..
            } => {
                let idx = *counter;
                *counter += 1;
                let clamped = ratio.clamp(0.0, 1.0);
                let thickness = measure.divider_thickness;
                let (axis_start, axis_size) = match direction {
                    SplitDirection::Horizontal => (bounds.x, bounds.width),
                    SplitDirection::Vertical => (bounds.y, bounds.height),
                };
                let available = (axis_size - thickness).max(0.0);
                let raw =
                    axis_start + resolve_pane_size(available, clamped, *first_min, *second_min);
                // A ratio read back from a cell (`SplitTreeDivider::ratio_at`) can
                // land a hair under the whole cell it names after the f32
                // round trip; the tolerance keeps it on that cell.
                let position = if snap {
                    (raw + CELL_SNAP_TOLERANCE).max(0.0).trunc()
                } else {
                    raw
                };
                let first_len = (position - axis_start).max(0.0);
                let second_len = (axis_size - first_len - thickness).max(0.0);

                let (first_bounds, second_bounds, cross_start, cross_size) = match direction {
                    // Side-by-side: first = left, second = right.
                    SplitDirection::Horizontal => (
                        Rect::new(bounds.x, bounds.y, first_len, bounds.height),
                        Rect::new(position + thickness, bounds.y, second_len, bounds.height),
                        bounds.y,
                        bounds.height,
                    ),
                    // Stacked: first = top, second = bottom.
                    SplitDirection::Vertical => (
                        Rect::new(bounds.x, bounds.y, bounds.width, first_len),
                        Rect::new(bounds.x, position + thickness, bounds.width, second_len),
                        bounds.x,
                        bounds.width,
                    ),
                };

                dividers.push(SplitTreeDivider {
                    split_index: idx,
                    direction: *direction,
                    position,
                    axis_start,
                    axis_size,
                    cross_start,
                    cross_size,
                    thickness,
                });
                first.layout_into(first_bounds, measure, snap, counter, leaves, dividers);
                second.layout_into(second_bounds, measure, snap, counter, leaves, dividers);
            }
        }
    }

    /// Find the Nth split node in pre-order and set its ratio (clamped
    /// to [`MIN_RATIO`]..=[`MAX_RATIO`]). Returns `true` if found.
    pub fn set_ratio_at_index(&mut self, split_index: usize, ratio: f32) -> bool {
        self.set_ratio_at_index_impl(split_index, ratio, &mut 0)
    }

    fn set_ratio_at_index_impl(&mut self, target: usize, ratio: f32, counter: &mut usize) -> bool {
        match self {
            SplitTree::Leaf(_) => false,
            SplitTree::Split {
                ratio: r,
                first,
                second,
                ..
            } => {
                let idx = *counter;
                *counter += 1;
                if idx == target {
                    *r = ratio.clamp(MIN_RATIO, MAX_RATIO);
                    return true;
                }
                first.set_ratio_at_index_impl(target, ratio, counter)
                    || second.set_ratio_at_index_impl(target, ratio, counter)
            }
        }
    }

    /// Find the Nth split node in pre-order and adjust its ratio by
    /// `delta` (clamped to [`MIN_RATIO`]..=[`MAX_RATIO`]). Returns
    /// `true` if found.
    pub fn adjust_ratio_at_index(&mut self, split_index: usize, delta: f32) -> bool {
        self.adjust_ratio_at_index_impl(split_index, delta, &mut 0)
    }

    fn adjust_ratio_at_index_impl(
        &mut self,
        target: usize,
        delta: f32,
        counter: &mut usize,
    ) -> bool {
        match self {
            SplitTree::Leaf(_) => false,
            SplitTree::Split {
                ratio,
                first,
                second,
                ..
            } => {
                let idx = *counter;
                *counter += 1;
                if idx == target {
                    *ratio = (*ratio + delta).clamp(MIN_RATIO, MAX_RATIO);
                    return true;
                }
                first.adjust_ratio_at_index_impl(target, delta, counter)
                    || second.adjust_ratio_at_index_impl(target, delta, counter)
            }
        }
    }

    /// Set every split ratio in the tree to the given value (clamped),
    /// e.g. for an "equalize splits" command.
    pub fn set_all_ratios(&mut self, ratio: f32) {
        match self {
            SplitTree::Leaf(_) => {}
            SplitTree::Split {
                ratio: r,
                first,
                second,
                ..
            } => {
                *r = ratio.clamp(MIN_RATIO, MAX_RATIO);
                first.set_all_ratios(ratio);
                second.set_all_ratios(ratio);
            }
        }
    }

    /// Replace leaf `target` with an even split along `direction` between
    /// it and a new leaf `new_leaf` — `new_leaf` takes the first (left /
    /// top) side when `new_first`, the second otherwise. Returns `false`,
    /// leaving the tree unchanged, when no leaf is `target`.
    ///
    /// ```
    /// use quadraui::{SplitDirection, SplitTree, WidgetId};
    ///
    /// let (a, b) = (WidgetId::new("a"), WidgetId::new("b"));
    /// let mut tree = SplitTree::leaf(a);
    /// assert!(tree.split_leaf(&a, b, SplitDirection::Horizontal, false));
    /// assert_eq!(tree.leaf_ids(), vec![a, b]);
    /// ```
    pub fn split_leaf(
        &mut self,
        target: &WidgetId,
        new_leaf: WidgetId,
        direction: SplitDirection,
        new_first: bool,
    ) -> bool {
        match self {
            SplitTree::Leaf(id) if id == target => {
                let (first, second) = if new_first {
                    (new_leaf, *id)
                } else {
                    (*id, new_leaf)
                };
                *self = SplitTree::split(
                    direction,
                    0.5,
                    SplitTree::leaf(first),
                    SplitTree::leaf(second),
                );
                true
            }
            SplitTree::Leaf(_) => false,
            SplitTree::Split { first, second, .. } => {
                first.split_leaf(target, new_leaf, direction, new_first)
                    || second.split_leaf(target, new_leaf, direction, new_first)
            }
        }
    }

    /// Remove leaf `target`, giving its space to its sibling: the parent
    /// split is replaced by the sibling sub-tree. Returns `false`,
    /// leaving the tree unchanged, when no leaf is `target` or the tree
    /// is that one leaf (a tree never becomes empty).
    ///
    /// ```
    /// use quadraui::{SplitDirection, SplitTree, WidgetId};
    ///
    /// let (a, b) = (WidgetId::new("a"), WidgetId::new("b"));
    /// let mut tree = SplitTree::split(
    ///     SplitDirection::Horizontal,
    ///     0.5,
    ///     SplitTree::leaf(a),
    ///     SplitTree::leaf(b),
    /// );
    /// assert!(tree.remove_leaf(&a));
    /// assert_eq!(tree, SplitTree::leaf(b));
    /// assert!(!tree.remove_leaf(&b));
    /// ```
    pub fn remove_leaf(&mut self, target: &WidgetId) -> bool {
        let SplitTree::Split { first, second, .. } = self else {
            return false;
        };
        let sibling = match (first.as_ref(), second.as_ref()) {
            (SplitTree::Leaf(id), _) if id == target => {
                Some(std::mem::replace(second.as_mut(), SplitTree::Leaf(*target)))
            }
            (_, SplitTree::Leaf(id)) if id == target => {
                Some(std::mem::replace(first.as_mut(), SplitTree::Leaf(*target)))
            }
            _ => None,
        };
        match sibling {
            Some(sibling) => {
                *self = sibling;
                true
            }
            None => first.remove_leaf(target) || second.remove_leaf(target),
        }
    }

    /// Find the parent split of a leaf. Returns
    /// `(split_index, direction, is_first_child)`.
    pub fn parent_split_of(&self, target: &WidgetId) -> Option<(usize, SplitDirection, bool)> {
        self.parent_split_of_impl(target, &mut 0)
    }

    /// Find the Nth split node in pre-order and return its current
    /// ratio. Mainly useful for tests/introspection — hosts driving a
    /// UI normally consume ratios via [`SplitTree::layout`] instead.
    pub fn ratio_at_index(&self, split_index: usize) -> Option<f32> {
        self.ratio_at_index_impl(split_index, &mut 0)
    }

    fn ratio_at_index_impl(&self, target: usize, counter: &mut usize) -> Option<f32> {
        match self {
            SplitTree::Leaf(_) => None,
            SplitTree::Split {
                ratio,
                first,
                second,
                ..
            } => {
                let idx = *counter;
                *counter += 1;
                if idx == target {
                    return Some(*ratio);
                }
                first
                    .ratio_at_index_impl(target, counter)
                    .or_else(|| second.ratio_at_index_impl(target, counter))
            }
        }
    }

    fn parent_split_of_impl(
        &self,
        target: &WidgetId,
        counter: &mut usize,
    ) -> Option<(usize, SplitDirection, bool)> {
        match self {
            SplitTree::Leaf(_) => None,
            SplitTree::Split {
                direction,
                first,
                second,
                ..
            } => {
                let idx = *counter;
                *counter += 1;
                if let SplitTree::Leaf(id) = first.as_ref() {
                    if id == target {
                        return Some((idx, *direction, true));
                    }
                }
                if let SplitTree::Leaf(id) = second.as_ref() {
                    if id == target {
                        return Some((idx, *direction, false));
                    }
                }
                first
                    .parent_split_of_impl(target, counter)
                    .or_else(|| second.parent_split_of_impl(target, counter))
            }
        }
    }
}

/// Resolve `first`'s size out of `available` cross-axis space, honouring
/// `first_min`/`second_min`: clamp `ratio * available` into
/// `[first_min, available - second_min]` when both minimums fit, or —
/// when the container is too small for both — split `available`
/// proportionally between the two minimums instead. The only pane-size
/// relax formula in the crate: [`SplitTree::layout`] calls this
/// directly, and [`crate::Split::layout`] shares it transitively by
/// building a two-leaf [`SplitTree::Split`] and calling
/// [`SplitTree::layout`] on it, so the two primitives can never drift
/// onto two different relax formulas.
fn resolve_pane_size(available: f32, ratio: f32, first_min: f32, second_min: f32) -> f32 {
    let first_raw = available * ratio;
    if first_min + second_min <= available {
        first_raw.max(first_min).min(available - second_min)
    } else if available > 0.0 {
        // Minimums don't fit — split proportionally to the mins.
        let total_min = first_min + second_min;
        available * (first_min / total_min)
    } else {
        0.0
    }
}

/// Divider thickness on a cell grid: one cell.
pub(crate) const CELL_DIVIDER_THICKNESS: f32 = 1.0;

/// How far under a whole cell [`SplitTree::cell_layout`] still places a
/// divider on that cell.
const CELL_SNAP_TOLERANCE: f32 = 1e-3;

/// Divider dimensions — mirrors [`crate::primitives::split::SplitMeasure`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitTreeMeasure {
    /// Thickness of each divider along its split axis (e.g. 1 cell in
    /// TUI, 4–6 px in GTK/macOS).
    pub divider_thickness: f32,
}

impl SplitTreeMeasure {
    pub fn new(divider_thickness: f32) -> Self {
        Self { divider_thickness }
    }
}

/// Geometry of one internal `Split` node's divider, resolved against a
/// concrete bounds rect. Pre-order `split_index` matches
/// [`SplitTree::set_ratio_at_index`] / [`SplitTree::adjust_ratio_at_index`]
/// / [`SplitTree::parent_split_of`] addressing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitTreeDivider {
    /// Pre-order index of the `Split` node in the tree.
    pub split_index: usize,
    /// Direction of this split.
    pub direction: SplitDirection,
    /// Divider position along the split axis (x for `Horizontal`, y for
    /// `Vertical`) — the resolved, unrounded position. Backends snap it
    /// to their native units when painting; see [`Self::cell_position`]
    /// for the TUI convention.
    pub position: f32,
    /// Start of the *parent* rect along the split axis. Combine with
    /// `axis_size` and `thickness` to convert a drag cursor position back
    /// to a ratio. This is
    /// what [`Self::ratio_at`] reads, so a drag can be resumed from a
    /// snapshotted divider without re-running `layout()` on every
    /// mouse-move.
    pub axis_start: f32,
    /// Size of the *parent* rect along the split axis. See `axis_start`.
    pub axis_size: f32,
    /// Start of the divider line along the cross axis.
    pub cross_start: f32,
    /// Length of the divider line along the cross axis.
    pub cross_size: f32,
    /// Divider thickness along the split axis (native units). The
    /// paintable/hit-testable band is `[position, position + thickness)`.
    pub thickness: f32,
}

impl SplitTreeDivider {
    /// TUI-native cell coordinate this divider paints at. Truncates
    /// toward zero — the same conversion ratatui-backed rasterisers use
    /// for cell coordinates (`as u16`). Call this from BOTH paint and
    /// hit-test so they can never diverge: this is the conversion
    /// both a paint and hit-test path must use.
    pub fn cell_position(&self) -> u16 {
        self.position.max(0.0) as u16
    }

    /// True if `axis_point` (native units, same axis as `position`)
    /// falls within a symmetric `tolerance` band around this divider's
    /// paintable band `[position, position + thickness)` — the
    /// GTK/macOS pixel-backend convention (a few px of forgiveness
    /// either side of the exact divider line; exact-hit-only is
    /// unusable at pixel precision).
    pub fn hit_tolerant(&self, axis_point: f32, tolerance: f32) -> bool {
        axis_point >= self.position - tolerance
            && axis_point < self.position + self.thickness + tolerance
    }

    /// The ratio that places this divider's leading edge at `point`
    /// (same frame as the layout), clamped to `0.0..=1.0` — the exact
    /// inverse of [`SplitTree::layout`]'s placement, which spends `ratio`
    /// of the parent's span *minus the divider's own thickness*. A drag
    /// that writes this back lands the divider under the pointer, on
    /// every backend and at every divider thickness. `None` when the
    /// parent leaves no room to move the divider in.
    pub fn ratio_at(&self, point: Point) -> Option<f32> {
        let axis_point = match self.direction {
            SplitDirection::Horizontal => point.x,
            SplitDirection::Vertical => point.y,
        };
        let available = self.axis_size - self.thickness;
        (available > 0.0).then(|| ((axis_point - self.axis_start) / available).clamp(0.0, 1.0))
    }

    /// The divider's full hit-testable band, `[position, position +
    /// thickness)` along its axis by its whole cross-axis extent.
    pub fn band(&self) -> Rect {
        match self.direction {
            SplitDirection::Horizontal => Rect::new(
                self.position,
                self.cross_start,
                self.thickness,
                self.cross_size,
            ),
            SplitDirection::Vertical => Rect::new(
                self.cross_start,
                self.position,
                self.cross_size,
                self.thickness,
            ),
        }
    }

    /// True if `cross_point` falls within this divider's cross-axis
    /// extent (`cross_start..cross_start + cross_size`).
    pub fn cross_contains(&self, cross_point: f32) -> bool {
        cross_point >= self.cross_start && cross_point < self.cross_start + self.cross_size
    }
}

/// Fully-resolved split-tree layout: every leaf's rect plus every
/// internal split's divider geometry, computed by [`SplitTree::layout`].
#[derive(Debug, Clone, PartialEq)]
pub struct SplitTreeLayout {
    pub bounds: Rect,
    /// Leaf rects, pre-order (left-to-right / top-to-bottom).
    pub leaves: Vec<(WidgetId, Rect)>,
    /// Divider geometry, pre-order. `split_index` is the stable
    /// address for ratio mutation — don't rely on this `Vec`'s
    /// positional index instead, since it's only stable for a given
    /// tree shape.
    pub dividers: Vec<SplitTreeDivider>,
}

impl SplitTreeLayout {
    /// Resolve a point against the divider list using a symmetric
    /// pixel tolerance — the GTK/macOS convention. Returns the
    /// `split_index` of the first divider (pre-order — outermost
    /// splits win ties) whose band contains `point`, checking
    /// cross-axis extent too.
    pub fn hit_test_divider(&self, point: Point, tolerance: f32) -> Option<usize> {
        self.dividers.iter().find_map(|d| {
            let (axis, cross) = match d.direction {
                SplitDirection::Horizontal => (point.x, point.y),
                SplitDirection::Vertical => (point.y, point.x),
            };
            (d.hit_tolerant(axis, tolerance) && d.cross_contains(cross)).then_some(d.split_index)
        })
    }

    /// Resolve a discrete TUI cell coordinate against the divider list
    /// using the cell-quantized convention — exact match against
    /// [`SplitTreeDivider::cell_position`], not a tolerance band. Use
    /// this (not [`Self::hit_test_divider`]) for TUI mouse events so
    /// hit-test agrees exactly with what `cell_position()`-driven
    /// painting drew.
    pub fn hit_test_divider_cell(&self, axis_cell: u16, cross_cell: u16) -> Option<usize> {
        self.dividers.iter().find_map(|d| {
            let cross_ok = d.cross_contains(cross_cell as f32);
            (d.cell_position() == axis_cell && cross_ok).then_some(d.split_index)
        })
    }

    /// Resolve a point against leaf rects. Returns the leaf `WidgetId`
    /// whose rect contains `point`, or `None` if it falls in a divider
    /// gap or outside `bounds` entirely.
    pub fn hit_test_leaf(&self, point: Point) -> Option<&WidgetId> {
        self.leaves.iter().find_map(|(id, rect)| {
            (point.x >= rect.x
                && point.x < rect.x + rect.width
                && point.y >= rect.y
                && point.y < rect.y + rect.height)
                .then_some(id)
        })
    }
}

// ── PaintSurface shared implementation ────────────────────────────────────
//
// Backend paint implementations (GTK, macOS, Windows) now share a single
// `paint` function written against [`crate::paint_surface::PaintSurface`]
// instead of each backend's native drawing API. Geometry (leaf rects +
// divider placement) was already shared via [`SplitTree::layout`]; this
// unifies the paint half (walking `layout.dividers` and filling each
// divider's rect). The `paint` function takes an already-resolved
// [`SplitTreeLayout`], matching the pattern used by callers that compute
// the layout once and reuse it for both paint and hit-test.
//
// `#[allow(dead_code)]`: only called when a pixel backend is compiled in,
// exercised through `SplitTree`'s own `Primitive::paint`.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[allow(dead_code)]
pub(crate) mod native_surface_paint {
    use super::SplitTreeLayout;
    use crate::paint_surface::PaintSurface;
    use crate::primitives::split::sash_paint_rect;
    use crate::theme::Theme;

    /// Paint a [`SplitTreeLayout`]'s dividers onto `surface` as filled
    /// rectangles in `theme.separator`. `layout` must be the same
    /// [`SplitTreeLayout`] the caller hit-tests against, so paint and
    /// hit-test can never disagree. Leaf content is NOT painted — the
    /// leaf rects (`layout.leaves`) are the host's. Each painted rect is
    /// the thin sash [`sash_paint_rect`] centres within the divider's
    /// full hit-testable band.
    pub(crate) fn paint(layout: &SplitTreeLayout, surface: &mut dyn PaintSurface, theme: &Theme) {
        for div in &layout.dividers {
            surface.surface_fill_rect(sash_paint_rect(div.band(), div.direction), theme.separator);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::backend::ImagePaintResult;
        use crate::event::{Rect as QRect, Viewport};
        use crate::primitives::split::{SplitDirection, SASH_PAINT_WIDTH};
        use crate::primitives::split_tree::{SplitTree, SplitTreeMeasure};
        use crate::types::{Color, WidgetId};
        use crate::{Image, Rect};

        /// Records every `surface_fill_rect` call — mirrors
        /// `primitives::scrollbar`'s `RecordingSurface` test double,
        /// scoped to just the verb this primitive uses, so this test
        /// runs on any host without Cairo/Core Graphics/Direct2D.
        #[derive(Default)]
        struct RecordingSurface {
            fills: Vec<(Rect, Color)>,
        }

        impl PaintSurface for RecordingSurface {
            fn surface_begin_frame(&mut self, _viewport: Viewport) {}
            fn surface_end_frame(&mut self) {}
            fn surface_viewport(&self) -> Viewport {
                Viewport::new(200.0, 100.0, 1.0)
            }
            fn surface_line_height(&self) -> f32 {
                16.0
            }
            fn surface_char_width(&self) -> f32 {
                8.0
            }
            fn surface_measure_text(&self, _text: &str) -> (f32, f32) {
                (0.0, 0.0)
            }
            fn surface_fill_rect(&mut self, rect: Rect, color: Color) {
                self.fills.push((rect, color));
            }
            /// Test-only recorder — `paint` never calls this verb
            /// (see this module's own doc for why no primitive here has been
            /// migrated onto it yet); this exists only so `RecordingSurface`
            /// satisfies the trait. Records into the same `fills` list as
            /// `surface_fill_rect` (radius dropped) — no test asserts on it
            /// today.
            fn surface_fill_rounded_rect(&mut self, rect: Rect, _radius: f32, color: Color) {
                self.fills.push((rect, color));
            }
            fn surface_stroke_rect(&mut self, _rect: Rect, _color: Color, _stroke_width: f32) {}
            fn surface_stroke_rounded_rect(
                &mut self,
                _rect: Rect,
                _radius: f32,
                _color: Color,
                _stroke_width: f32,
            ) {
            }
            fn surface_draw_text_run(&mut self, _rect: Rect, _text: &str, _color: Color) {}
            fn surface_draw_line(
                &mut self,
                _from: crate::Point,
                _to: crate::Point,
                _color: Color,
                _stroke_width: f32,
            ) {
            }
            fn surface_push_clip(&mut self, _rect: Rect) {}
            fn surface_pop_clip(&mut self) {}
            fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
                ImagePaintResult::Unsupported
            }
        }

        fn wid(s: &str) -> WidgetId {
            WidgetId::new(s)
        }

        fn two_pane() -> SplitTree {
            SplitTree::split(
                SplitDirection::Horizontal,
                0.5,
                SplitTree::leaf(wid("a")),
                SplitTree::leaf(wid("b")),
            )
        }

        fn nested() -> SplitTree {
            SplitTree::split(
                SplitDirection::Horizontal,
                0.5,
                SplitTree::split(
                    SplitDirection::Vertical,
                    0.5,
                    SplitTree::leaf(wid("a")),
                    SplitTree::leaf(wid("c")),
                ),
                SplitTree::leaf(wid("b")),
            )
        }

        #[test]
        fn one_fill_per_divider_in_theme_separator() {
            let layout = nested().layout(
                QRect::new(0.0, 0.0, 400.0, 300.0),
                SplitTreeMeasure::new(4.0),
            );
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            paint(&layout, &mut surface, &theme);
            assert_eq!(surface.fills.len(), 2, "one fill per divider node");
            for (_, color) in &surface.fills {
                assert_eq!(
                    *color, theme.separator,
                    "dividers paint the opaque theme separator colour"
                );
            }
        }

        #[test]
        fn pixel_path_sash_is_one_px_wide_inside_the_wider_hit_band() {
            // 4px divider thickness is the pixel-backend convention
            // (`layout_metrics::pixel::DIVIDER`); the painted sash must
            // still be 1px, centred inside that band, while the band
            // itself (what `hit_test_divider`/`hit_test_divider_cell`
            // use) stays the full 4px.
            let layout = two_pane().layout(
                QRect::new(0.0, 0.0, 200.0, 100.0),
                SplitTreeMeasure::new(4.0),
            );
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            paint(&layout, &mut surface, &theme);
            let d = &layout.dividers[0];
            assert_eq!(
                d.thickness, 4.0,
                "hit band keeps the full divider thickness"
            );

            let painted = surface.fills[0].0;
            assert_eq!(painted.width, SASH_PAINT_WIDTH, "sash paints 1px wide");
            assert_eq!(painted.height, d.cross_size);
            assert!(painted.x >= d.position);
            assert!(painted.x + painted.width <= d.position + d.thickness);
        }

        #[test]
        fn horizontal_divider_rect_matches_geometry() {
            let layout =
                two_pane().layout(QRect::new(0.0, 0.0, 41.0, 10.0), SplitTreeMeasure::new(1.0));
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            paint(&layout, &mut surface, &theme);
            let d = &layout.dividers[0];
            assert_eq!(
                surface.fills[0].0,
                Rect::new(d.position, d.cross_start, d.thickness, d.cross_size)
            );
        }

        #[test]
        fn vertical_divider_rect_swaps_axes() {
            let tree = SplitTree::split(
                SplitDirection::Vertical,
                0.5,
                SplitTree::leaf(wid("a")),
                SplitTree::leaf(wid("b")),
            );
            let layout = tree.layout(QRect::new(0.0, 0.0, 10.0, 21.0), SplitTreeMeasure::new(1.0));
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            paint(&layout, &mut surface, &theme);
            let d = &layout.dividers[0];
            assert_eq!(
                surface.fills[0].0,
                Rect::new(d.cross_start, d.position, d.cross_size, d.thickness)
            );
        }

        #[test]
        fn leaf_only_tree_paints_nothing() {
            let layout = SplitTree::leaf(wid("a"))
                .layout(QRect::new(0.0, 0.0, 10.0, 10.0), SplitTreeMeasure::new(1.0));
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            paint(&layout, &mut surface, &theme);
            assert!(surface.fills.is_empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wid(s: &str) -> WidgetId {
        WidgetId::new(s)
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    fn measure(t: f32) -> SplitTreeMeasure {
        SplitTreeMeasure::new(t)
    }

    #[test]
    fn single_leaf() {
        let tree = SplitTree::leaf(wid("a"));
        assert!(tree.is_leaf());
        assert_eq!(tree.leaf_ids(), vec![wid("a")]);
        assert_eq!(tree.leaf_count(), 1);
        assert_eq!(tree.split_count(), 0);
    }

    #[test]
    fn single_split() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        assert!(!tree.is_leaf());
        assert_eq!(tree.leaf_ids(), vec![wid("a"), wid("b")]);
        assert_eq!(tree.leaf_count(), 2);
        assert_eq!(tree.split_count(), 1);
    }

    #[test]
    fn nested_split_pre_order() {
        // Split(H, Split(V, a, c), b)
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::split(
                SplitDirection::Vertical,
                0.5,
                SplitTree::leaf(wid("a")),
                SplitTree::leaf(wid("c")),
            ),
            SplitTree::leaf(wid("b")),
        );
        assert_eq!(tree.leaf_ids(), vec![wid("a"), wid("c"), wid("b")]);
        assert_eq!(tree.leaf_count(), 3);
        assert_eq!(tree.split_count(), 2);
    }

    #[test]
    fn layout_leaf_gets_full_bounds() {
        let tree = SplitTree::leaf(wid("a"));
        let layout = tree.layout(rect(0.0, 0.0, 100.0, 50.0), measure(1.0));
        assert_eq!(layout.leaves, vec![(wid("a"), rect(0.0, 0.0, 100.0, 50.0))]);
        assert!(layout.dividers.is_empty());
    }

    #[test]
    fn layout_horizontal_split_side_by_side() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        // 41 wide, 1-thick divider -> available 40, 0.5*40=20.
        let layout = tree.layout(rect(0.0, 0.0, 41.0, 10.0), measure(1.0));
        assert_eq!(layout.leaves.len(), 2);
        assert_eq!(layout.leaves[0], (wid("a"), rect(0.0, 0.0, 20.0, 10.0)));
        assert_eq!(layout.leaves[1], (wid("b"), rect(21.0, 0.0, 20.0, 10.0)));
        assert_eq!(layout.dividers.len(), 1);
        let d = &layout.dividers[0];
        assert_eq!(d.split_index, 0);
        assert_eq!(d.direction, SplitDirection::Horizontal);
        assert!((d.position - 20.0).abs() < 0.001);
        assert!((d.axis_start - 0.0).abs() < 0.001);
        assert!((d.axis_size - 41.0).abs() < 0.001);
        assert!((d.cross_start - 0.0).abs() < 0.001);
        assert!((d.cross_size - 10.0).abs() < 0.001);
    }

    #[test]
    fn layout_vertical_split_stacked() {
        let tree = SplitTree::split(
            SplitDirection::Vertical,
            0.25,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        // 21 tall, 1-thick divider -> available 20, 0.25*20=5.
        let layout = tree.layout(rect(0.0, 0.0, 10.0, 21.0), measure(1.0));
        assert_eq!(layout.leaves[0], (wid("a"), rect(0.0, 0.0, 10.0, 5.0)));
        assert_eq!(layout.leaves[1], (wid("b"), rect(0.0, 6.0, 10.0, 15.0)));
        let d = &layout.dividers[0];
        assert_eq!(d.direction, SplitDirection::Vertical);
        assert!((d.position - 5.0).abs() < 0.001);
    }

    #[test]
    fn dividers_pre_order_nested() {
        // Split(H@root idx0, Split(V idx1, a, c), b)
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::split(
                SplitDirection::Vertical,
                0.5,
                SplitTree::leaf(wid("a")),
                SplitTree::leaf(wid("c")),
            ),
            SplitTree::leaf(wid("b")),
        );
        let layout = tree.layout(rect(0.0, 0.0, 800.0, 600.0), measure(0.0));
        assert_eq!(layout.dividers.len(), 2);
        assert_eq!(layout.dividers[0].split_index, 0);
        assert_eq!(layout.dividers[0].direction, SplitDirection::Horizontal);
        assert!((layout.dividers[0].position - 400.0).abs() < 0.001);
        assert_eq!(layout.dividers[1].split_index, 1);
        assert_eq!(layout.dividers[1].direction, SplitDirection::Vertical);
        assert!((layout.dividers[1].position - 300.0).abs() < 0.001); // 600*0.5
    }

    #[test]
    fn set_ratio_at_index_updates_layout_and_clamps() {
        let mut tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        assert!(tree.set_ratio_at_index(0, 0.7));
        let layout = tree.layout(rect(0.0, 0.0, 1000.0, 600.0), measure(0.0));
        assert!((layout.leaves[0].1.width - 700.0).abs() < 0.001);
        assert!((layout.leaves[1].1.width - 300.0).abs() < 0.001);

        // Clamped to MAX_RATIO.
        assert!(tree.set_ratio_at_index(0, 0.99));
        let layout = tree.layout(rect(0.0, 0.0, 1000.0, 600.0), measure(0.0));
        assert!((layout.leaves[0].1.width - 900.0).abs() < 0.001);

        // Clamped to MIN_RATIO.
        assert!(tree.set_ratio_at_index(0, 0.01));
        let layout = tree.layout(rect(0.0, 0.0, 1000.0, 600.0), measure(0.0));
        assert!((layout.leaves[0].1.width - 100.0).abs() < 0.001);

        // Not found.
        assert!(!tree.set_ratio_at_index(5, 0.5));
    }

    #[test]
    fn ratio_at_index_reads_back_current_value() {
        let mut tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::split(
                SplitDirection::Vertical,
                0.25,
                SplitTree::leaf(wid("a")),
                SplitTree::leaf(wid("c")),
            ),
            SplitTree::leaf(wid("b")),
        );
        assert_eq!(tree.ratio_at_index(0), Some(0.5));
        assert_eq!(tree.ratio_at_index(1), Some(0.25));
        assert_eq!(tree.ratio_at_index(2), None); // not a split index
        tree.set_ratio_at_index(1, 0.6);
        assert_eq!(tree.ratio_at_index(1), Some(0.6));
    }

    #[test]
    fn adjust_ratio_at_index_deltas_and_clamps() {
        let mut tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        assert!(tree.adjust_ratio_at_index(0, 0.2));
        match &tree {
            SplitTree::Split { ratio, .. } => assert!((ratio - 0.7).abs() < 0.001),
            _ => panic!(),
        }
        // Push past MAX_RATIO — clamps.
        assert!(tree.adjust_ratio_at_index(0, 0.5));
        match &tree {
            SplitTree::Split { ratio, .. } => assert!((ratio - MAX_RATIO).abs() < 0.001),
            _ => panic!(),
        }
    }

    #[test]
    fn set_all_ratios_applies_to_every_split() {
        let mut tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::split(
                SplitDirection::Vertical,
                0.5,
                SplitTree::leaf(wid("a")),
                SplitTree::leaf(wid("c")),
            ),
            SplitTree::leaf(wid("b")),
        );
        tree.set_all_ratios(0.3);
        let layout = tree.layout(rect(0.0, 0.0, 800.0, 600.0), measure(0.0));
        assert!((layout.dividers[0].position - 240.0).abs() < 0.001); // 800*0.3
        assert!((layout.dividers[1].position - 180.0).abs() < 0.001); // 600*0.3
    }

    #[test]
    fn parent_split_of_finds_direct_children() {
        // Split(H idx0, Split(V idx1, a, c), b)
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::split(
                SplitDirection::Vertical,
                0.5,
                SplitTree::leaf(wid("a")),
                SplitTree::leaf(wid("c")),
            ),
            SplitTree::leaf(wid("b")),
        );
        let pa = tree.parent_split_of(&wid("a")).unwrap();
        assert_eq!(pa.0, 1);
        assert_eq!(pa.1, SplitDirection::Vertical);
        assert!(pa.2);

        let pc = tree.parent_split_of(&wid("c")).unwrap();
        assert_eq!(pc.0, 1);
        assert!(!pc.2);

        let pb = tree.parent_split_of(&wid("b")).unwrap();
        assert_eq!(pb.0, 0);
        assert_eq!(pb.1, SplitDirection::Horizontal);
        assert!(!pb.2);

        assert!(tree.parent_split_of(&wid("nope")).is_none());
    }

    #[test]
    fn cell_position_truncates_toward_zero() {
        let d = SplitTreeDivider {
            split_index: 0,
            direction: SplitDirection::Horizontal,
            position: 20.9,
            axis_start: 0.0,
            axis_size: 41.0,
            cross_start: 0.0,
            cross_size: 10.0,
            thickness: 1.0,
        };
        // `as u16` truncates, doesn't round — 20.9 -> 20, NOT 21.
        assert_eq!(d.cell_position(), 20);
    }

    #[test]
    fn hit_test_divider_tolerant_matches_gtk_convention() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        let layout = tree.layout(rect(0.0, 0.0, 100.0, 100.0), measure(4.0));
        let d = &layout.dividers[0];
        // Exactly inside the band.
        assert_eq!(
            layout.hit_test_divider(
                Point {
                    x: d.position + 1.0,
                    y: 50.0
                },
                3.0
            ),
            Some(0)
        );
        // Just outside the band but within tolerance.
        assert_eq!(
            layout.hit_test_divider(
                Point {
                    x: d.position - 2.0,
                    y: 50.0
                },
                3.0
            ),
            Some(0)
        );
        // Well outside tolerance.
        assert_eq!(
            layout.hit_test_divider(
                Point {
                    x: d.position - 20.0,
                    y: 50.0
                },
                3.0
            ),
            None
        );
        // Outside cross-axis extent.
        assert_eq!(
            layout.hit_test_divider(
                Point {
                    x: d.position,
                    y: 500.0
                },
                3.0
            ),
            None
        );
    }

    #[test]
    fn hit_test_divider_cell_requires_exact_cell_match() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        let layout = tree.layout(rect(0.0, 0.0, 41.0, 10.0), measure(1.0));
        let d = &layout.dividers[0];
        let cell = d.cell_position();
        assert_eq!(layout.hit_test_divider_cell(cell, 5), Some(0));
        // One cell off — no match (unlike the tolerant variant).
        assert_eq!(layout.hit_test_divider_cell(cell + 1, 5), None);
        assert_eq!(
            layout.hit_test_divider_cell(cell.saturating_sub(1), 5),
            None
        );
        // Outside cross-axis cell range.
        assert_eq!(layout.hit_test_divider_cell(cell, 50), None);
    }

    #[test]
    fn hit_test_leaf_resolves_pane_and_ignores_divider_gap() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        let layout = tree.layout(rect(0.0, 0.0, 41.0, 10.0), measure(1.0));
        assert_eq!(
            layout.hit_test_leaf(Point { x: 5.0, y: 5.0 }),
            Some(&wid("a"))
        );
        assert_eq!(
            layout.hit_test_leaf(Point { x: 30.0, y: 5.0 }),
            Some(&wid("b"))
        );
        // Inside the 1-wide divider gap at x=20 — no leaf.
        assert_eq!(layout.hit_test_leaf(Point { x: 20.0, y: 5.0 }), None);
        // Outside bounds entirely.
        assert_eq!(layout.hit_test_leaf(Point { x: 500.0, y: 5.0 }), None);
    }

    #[test]
    fn deep_nesting_leaf_and_divider_counts() {
        // 7-leaf balanced-ish tree.
        let mut tree = SplitTree::leaf(wid("0"));
        for i in 1..7 {
            tree = SplitTree::split(
                SplitDirection::Horizontal,
                0.5,
                tree,
                SplitTree::leaf(wid(&i.to_string())),
            );
        }
        assert_eq!(tree.leaf_count(), 7);
        assert_eq!(tree.split_count(), 6);
        let layout = tree.layout(rect(0.0, 0.0, 1400.0, 100.0), measure(0.0));
        assert_eq!(layout.leaves.len(), 7);
        assert_eq!(layout.dividers.len(), 6);
        // Every leaf still has positive width.
        for (_, r) in &layout.leaves {
            assert!(r.width > 0.0);
        }
    }

    // ── with_min_sizes ────────────────────────────────────────────────

    #[test]
    fn with_min_sizes_clamps_first_pane_up_to_its_minimum() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.1, // would collapse first pane
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        )
        .with_min_sizes(30.0, 20.0);
        let layout = tree.layout(rect(0.0, 0.0, 100.0, 101.0), measure(1.0));
        // available = 99. Raw first = 9.9; clamped to first_min = 30.
        assert_eq!(layout.leaves[0].1.width, 30.0);
        assert_eq!(layout.leaves[1].1.width, 69.0);
    }

    #[test]
    fn with_min_sizes_relaxes_proportionally_when_both_mins_dont_fit() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        )
        .with_min_sizes(60.0, 60.0); // sum (120) > available (99)
        let layout = tree.layout(rect(0.0, 0.0, 100.0, 10.0), measure(1.0));
        // available = 99, split proportionally 60/120 to first.
        assert!((layout.leaves[0].1.width - 49.5).abs() < 0.001);
        assert!((layout.leaves[1].1.width - 49.5).abs() < 0.001);
    }

    #[test]
    fn with_min_sizes_is_a_no_op_on_a_leaf() {
        let tree = SplitTree::leaf(wid("a")).with_min_sizes(10.0, 10.0);
        assert_eq!(tree, SplitTree::leaf(wid("a")));
    }

    #[test]
    fn default_min_sizes_are_zero() {
        let tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.5,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        match tree {
            SplitTree::Split {
                first_min,
                second_min,
                ..
            } => {
                assert_eq!(first_min, 0.0);
                assert_eq!(second_min, 0.0);
            }
            SplitTree::Leaf(_) => panic!("expected Split"),
        }
    }

    #[test]
    fn split_leaf_wraps_a_nested_leaf_on_the_requested_side() {
        let mut tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.3,
            SplitTree::leaf(wid("a")),
            SplitTree::leaf(wid("b")),
        );
        assert!(tree.split_leaf(&wid("b"), wid("c"), SplitDirection::Vertical, true));
        assert_eq!(tree.leaf_ids(), vec![wid("a"), wid("c"), wid("b")]);
        assert_eq!(tree.ratio_at_index(0), Some(0.3));
        assert_eq!(tree.ratio_at_index(1), Some(0.5));
        assert_eq!(
            tree.parent_split_of(&wid("c")),
            Some((1, SplitDirection::Vertical, true))
        );
        assert!(!tree.split_leaf(&wid("zz"), wid("d"), SplitDirection::Vertical, false));
        assert_eq!(tree.leaf_count(), 3);
    }

    #[test]
    fn remove_leaf_promotes_the_sibling_subtree() {
        let mut tree = SplitTree::split(
            SplitDirection::Horizontal,
            0.3,
            SplitTree::leaf(wid("a")),
            SplitTree::split(
                SplitDirection::Vertical,
                0.6,
                SplitTree::leaf(wid("b")),
                SplitTree::leaf(wid("c")),
            ),
        );
        assert!(tree.remove_leaf(&wid("a")));
        assert_eq!(tree.leaf_ids(), vec![wid("b"), wid("c")]);
        assert_eq!(tree.ratio_at_index(0), Some(0.6));
        assert!(tree.remove_leaf(&wid("c")));
        assert_eq!(tree, SplitTree::leaf(wid("b")));
        assert!(!tree.remove_leaf(&wid("b")));
        assert!(!tree.remove_leaf(&wid("zz")));
    }
}
