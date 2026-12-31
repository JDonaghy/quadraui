//! `Container` primitive: a generic box of other widgets, stacked in a
//! `Row`/`Column` or placed on a `Grid`.
//!
//! A [`Container`] holds its [`Child`]ren as type-erased
//! [`crate::DynWidget`]s, so a child can be any built-in widget, any
//! external one, or another `Container` — nesting to any depth. Layout
//! reuses the crate's own stack solver ([`crate::layout::stack::stack_rects`])
//! for [`Flow::Row`]/[`Flow::Column`] and the grid track resolver
//! ([`crate::layout::resolve_grid_tracks`]) for [`Flow::Grid`]; neither is
//! modified for `Container`. [`Primitive::layout`] resolves every
//! child's own layout exactly once, storing it in [`ContainerLayout`]
//! alongside the rect it was given, so [`Primitive::paint`]/
//! [`Primitive::paint_cells`]/[`Primitive::children`] all read that same
//! resolution rather than re-deriving geometry.
//!
//! [`Primitive::children`] hands back each child's widget, rect and
//! resolved layout — a caller recurses through
//! [`crate::DynWidget::children`] on a child that is itself a `Container`
//! to walk an arbitrarily deep tree, with no second layout pass.
//!
//! Not yet wired up: a `Container` has no chrome, no `adapt`, and no
//! event routing of its own — [`crate::interactive::Interactive`] is
//! implemented via [`crate::non_interactive!`]. A later slice of the
//! container epic adds those.

use crate::a11y::{A11yChild, A11yInfo, A11yPrimitive, A11yRole};
use crate::event::Rect;
use crate::interactive::Never;
use crate::layout::stack::{
    quantise_spacing_horizontal, quantise_spacing_vertical, stack_rects, Spacing, StackChild,
    StackStyle,
};
use crate::layout::{resolve_grid_tracks, GridTrack, NaturalSize};
use crate::paint_surface::PaintSurface;
use crate::primitive::{DynWidget, LayoutCtx, PaintEnv, PaintTarget, PlacedChild, Primitive, Size};
use crate::types::WidgetId;
#[cfg(feature = "tui")]
use crate::CellSurface;

/// Which axis (or grid) a [`Container`] lays its [`Child`]ren out along.
///
/// `#[non_exhaustive]`: a later slice of the container epic may add a
/// variant (e.g. a `Flow::Stack` of overlapping children) without
/// breaking a downstream match.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum Flow {
    /// Children stack left to right — [`crate::layout::stack::stack_rects`]'s
    /// `horizontal = true`.
    Row,
    /// Children stack top to bottom — [`crate::layout::stack::stack_rects`]'s
    /// `horizontal = false`.
    Column,
    /// Children are placed on a 2D grid, resolved with
    /// [`crate::layout::resolve_grid_tracks`]. A child with no
    /// [`Child::grid`] placement of its own takes the next free cell in
    /// row-major reading order, in declaration order; a child that does
    /// name a [`GridPlacement`] is placed exactly there, span included.
    Grid {
        columns: Vec<GridTrack>,
        rows: Vec<GridTrack>,
    },
}

/// Where a [`Child`] sits on a [`Flow::Grid`]: its starting cell plus how
/// many rows/columns it spans from there.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPlacement {
    pub row: usize,
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
}

impl GridPlacement {
    /// A one-cell placement at `(row, column)`.
    pub fn new(row: usize, column: usize) -> Self {
        Self {
            row,
            column,
            row_span: 1,
            column_span: 1,
        }
    }

    /// This placement spanning `row_span` rows and `column_span`
    /// columns from its own `row`/`column` (each clamped to at least
    /// `1`).
    pub fn with_span(mut self, row_span: usize, column_span: usize) -> Self {
        self.row_span = row_span.max(1);
        self.column_span = column_span.max(1);
        self
    }
}

/// One of a [`Container`]'s children: the widget itself, its
/// [`StackChild`] sizing for [`Flow::Row`]/[`Flow::Column`], and an
/// optional [`GridPlacement`] for [`Flow::Grid`] (ignored on the other
/// two flows).
///
/// `#[non_exhaustive]`: construct with [`Child::new`] and the `with_*`
/// builders, so a later field lands without breaking a struct literal
/// outside this crate.
#[non_exhaustive]
pub struct Child {
    pub widget: Box<dyn DynWidget>,
    pub size: StackChild,
    pub grid: Option<GridPlacement>,
}

impl Child {
    /// `widget`, with an equal-share [`StackChild`] (matching
    /// [`crate::primitives::multi_section_view::SectionSize`]'s own
    /// default) and no grid placement.
    pub fn new(widget: impl DynWidget) -> Self {
        Self {
            widget: Box::new(widget),
            size: StackChild::default(),
            grid: None,
        }
    }

    /// This child with its [`Flow::Row`]/[`Flow::Column`] sizing
    /// replaced.
    pub fn with_size(mut self, size: StackChild) -> Self {
        self.size = size;
        self
    }

    /// This child with a [`Flow::Grid`] placement.
    pub fn with_grid(mut self, placement: GridPlacement) -> Self {
        self.grid = Some(placement);
        self
    }
}

impl std::fmt::Debug for Child {
    /// The widget field prints as its own id (if any) rather than its
    /// content — `Box<dyn DynWidget>` has no `Debug` impl of its own,
    /// the same reason [`Container`]'s own manual impl exists.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Child")
            .field("widget", &self.widget.id())
            .field("size", &self.size)
            .field("grid", &self.grid)
            .finish()
    }
}

/// Declarative description of a generic container: a [`Flow`] plus its
/// [`Child`]ren, [`StackStyle`] and [`Spacing`]. See the module doc.
///
/// # Examples
///
/// ```
/// use quadraui::primitive::{LayoutCtx, Primitive};
/// use quadraui::primitives::container::{Child, Container, Flow};
/// use quadraui::{Rect, TextDisplay, WidgetId};
///
/// let container = Container::new(WidgetId::new("row"), Flow::Row).with_children([
///     Child::new(TextDisplay::new(WidgetId::new("a"))),
///     Child::new(TextDisplay::new(WidgetId::new("b"))),
/// ]);
///
/// let layout = container.layout(
///     &LayoutCtx::new(1.0, 1.0, false),
///     Rect::new(0.0, 0.0, 10.0, 1.0),
/// );
/// assert_eq!(layout.children.len(), 2);
/// assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 5.0, 1.0));
/// assert_eq!(layout.children[1].rect, Rect::new(5.0, 0.0, 5.0, 1.0));
/// ```
#[non_exhaustive]
pub struct Container {
    pub id: WidgetId,
    pub flow: Flow,
    pub children: Vec<Child>,
    pub style: StackStyle,
    pub spacing: Spacing,
}

impl Container {
    /// An empty container over `flow`, default style and no spacing.
    pub fn new(id: WidgetId, flow: Flow) -> Self {
        Self {
            id,
            flow,
            children: Vec::new(),
            style: StackStyle::default(),
            spacing: Spacing::default(),
        }
    }

    /// This container with `children` replacing whatever it held.
    pub fn with_children(mut self, children: impl IntoIterator<Item = Child>) -> Self {
        self.children = children.into_iter().collect();
        self
    }

    /// This container with [`Self::style`] replaced.
    pub fn with_style(mut self, style: StackStyle) -> Self {
        self.style = style;
        self
    }

    /// This container with [`Self::spacing`] replaced.
    pub fn with_spacing(mut self, spacing: Spacing) -> Self {
        self.spacing = spacing;
        self
    }

    /// Whether [`Self::flow`] stacks left-to-right — `false` for
    /// [`Flow::Column`] and meaningless (never read) for [`Flow::Grid`].
    fn horizontal(&self) -> bool {
        matches!(self.flow, Flow::Row)
    }

    /// Each child's rect inside `rect`, in declaration order — the
    /// shared geometry [`Primitive::layout`]/[`Primitive::measure`]
    /// build on.
    fn child_rects(&self, ctx: &LayoutCtx, rect: Rect) -> Vec<Rect> {
        let area = self.spacing.inset(rect, ctx.char_width, ctx.line_height);
        match &self.flow {
            Flow::Row | Flow::Column => {
                let horizontal = self.horizontal();
                let sizing: Vec<StackChild> = self.children.iter().map(|c| c.size).collect();
                stack_rects(
                    area,
                    &sizing,
                    self.style,
                    horizontal,
                    ctx.char_width,
                    ctx.line_height,
                    &mut |i| {
                        self.children[i]
                            .widget
                            .measure(ctx, Size::new(area.width, area.height))
                    },
                )
            }
            Flow::Grid { columns, rows } => {
                let grid = resolve_grid_tracks(columns, rows, area);
                let total_cols = grid.first().map(Vec::len).unwrap_or(0);
                let mut auto_idx = 0usize;
                self.children
                    .iter()
                    .map(|child| {
                        let (r0, c0, r1, c1) = match child.grid {
                            Some(p) => (
                                p.row,
                                p.column,
                                p.row + p.row_span.max(1) - 1,
                                p.column + p.column_span.max(1) - 1,
                            ),
                            None => {
                                let idx = auto_idx;
                                auto_idx += 1;
                                let (r, c) = match idx.checked_div(total_cols) {
                                    Some(r) => (r, idx % total_cols),
                                    None => (0, 0),
                                };
                                (r, c, r, c)
                            }
                        };
                        grid_span_rect(&grid, r0, c0, r1, c1)
                    })
                    .collect()
            }
        }
    }
}

/// The bounding [`Rect`] of `grid`'s cells from `(r0, c0)` to `(r1, c1)`
/// inclusive — [`resolve_grid_tracks`]'s own `[row][col]` indexing. An
/// index past `grid`'s own extent is simply not there to union over; a
/// placement entirely out of range answers a zero-size rect at the
/// origin rather than panicking.
fn grid_span_rect(grid: &[Vec<Rect>], r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
    let top_left = grid.get(r0).and_then(|row| row.get(c0)).copied();
    let bottom_right = grid.get(r1).and_then(|row| row.get(c1)).copied();
    match (top_left, bottom_right) {
        (Some(tl), Some(br)) => Rect::new(
            tl.x,
            tl.y,
            (br.x + br.width - tl.x).max(0.0),
            (br.y + br.height - tl.y).max(0.0),
        ),
        (Some(tl), None) => tl,
        _ => Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

/// [`Primitive::Layout`] for [`Container`]: the area it was laid out
/// into, plus each child's own rect and resolved layout, index-aligned
/// with [`Container::children`].
pub struct ContainerLayout {
    pub area: Rect,
    pub children: Vec<PlacedChildLayout>,
}

/// One child's resolved placement, as [`Container::layout`] stored it.
pub struct PlacedChildLayout {
    pub rect: Rect,
    pub layout: Box<dyn crate::primitive::PrimitiveLayout>,
}

impl Primitive for Container {
    type Layout = ContainerLayout;
    type Event = Never;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// For [`Flow::Row`]/[`Flow::Column`]: every child's own natural
    /// size end to end along the main axis (plus the gaps between them)
    /// and the largest across it, outset by [`Self::spacing`] — the same
    /// computation [`crate::app::node`]'s view-tree `Node::natural` runs
    /// for its own `column`/`row` containers. [`Flow::Grid`] has no
    /// single end-to-end axis to measure this way, so it reports
    /// [`NaturalSize::NONE`] until a later slice gives it one.
    fn measure(&self, ctx: &LayoutCtx, avail: Size) -> NaturalSize {
        match &self.flow {
            Flow::Row | Flow::Column => {
                let horizontal = self.horizontal();
                let gap = if horizontal {
                    quantise_spacing_horizontal(self.style.gap, ctx.char_width)
                } else {
                    quantise_spacing_vertical(self.style.gap, ctx.line_height)
                };
                let content = NaturalSize::stacked(
                    self.children.iter().map(|c| c.widget.measure(ctx, avail)),
                    horizontal,
                    gap,
                );
                self.spacing
                    .outset(content, ctx.char_width, ctx.line_height)
            }
            Flow::Grid { .. } => NaturalSize::NONE,
        }
    }

    /// Resolves every child's own rect via [`Self::child_rects`], then
    /// each child's own [`Primitive::layout`] (through
    /// [`crate::DynWidget::layout`]) inside it — once, stored in
    /// [`ContainerLayout`] for [`Primitive::paint`]/
    /// [`Primitive::children`] to read back rather than re-derive.
    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> ContainerLayout {
        let rects = self.child_rects(ctx, rect);
        let children = self
            .children
            .iter()
            .zip(rects)
            .map(|(child, rect)| PlacedChildLayout {
                rect,
                layout: child.widget.layout(ctx, rect),
            })
            .collect();
        ContainerLayout {
            area: rect,
            children,
        }
    }

    /// Each child through its own pixel painter
    /// ([`crate::DynWidget::paint`]), with ambient hover/press
    /// re-addressed from this container's id to the child's own (when it
    /// has one) via [`PaintEnv::child_interaction`], and the child's own
    /// persistent [`crate::interactive::Interactive::State`] read out of
    /// the runtime's per-thread store the same way
    /// [`crate::backend::DrawsPrimitives::draw_dyn`] reads it for a
    /// top-level widget.
    fn paint(&self, layout: &ContainerLayout, surface: &mut dyn PaintSurface, env: &PaintEnv) {
        for (child, placed) in self.children.iter().zip(&layout.children) {
            let interaction = child
                .widget
                .id()
                .map(|cid| env.child_interaction(&self.id, cid));
            let env = match &interaction {
                Some(ia) => env.with_interaction(ia),
                None => *env,
            };
            crate::widget_state::with_widget_state_ref(child.widget.id(), |state| {
                let env = env.with_widget_state(state);
                child.widget.paint(
                    placed.layout.as_ref(),
                    PaintTarget::Surface(&mut *surface),
                    &env,
                );
            });
        }
    }

    /// Each child through its own cell painter — see [`Self::paint`].
    #[cfg(feature = "tui")]
    fn paint_cells(&self, layout: &ContainerLayout, cells: &mut dyn CellSurface, env: &PaintEnv) {
        for (child, placed) in self.children.iter().zip(&layout.children) {
            let interaction = child
                .widget
                .id()
                .map(|cid| env.child_interaction(&self.id, cid));
            let env = match &interaction {
                Some(ia) => env.with_interaction(ia),
                None => *env,
            };
            crate::widget_state::with_widget_state_ref(child.widget.id(), |state| {
                let env = env.with_widget_state(state);
                child.widget.paint(
                    placed.layout.as_ref(),
                    PaintTarget::Cells(&mut *cells),
                    &env,
                );
            });
        }
    }

    /// Each child paired with the rect and layout [`Self::layout`]
    /// already resolved for it — see [`PlacedChild`] and the module doc.
    fn children<'s>(&'s self, layout: &'s ContainerLayout) -> Vec<PlacedChild<'s>> {
        self.children
            .iter()
            .zip(&layout.children)
            .map(|(child, placed)| PlacedChild {
                rect: placed.rect,
                widget: child.widget.as_ref(),
                layout: placed.layout.as_ref(),
            })
            .collect()
    }
}

impl A11yPrimitive for Container {
    fn a11y_info(&self) -> A11yInfo {
        A11yInfo::new().with_role(A11yRole::Group)
    }

    /// Each child's own [`A11yPrimitive::a11y_info`]/`a11y_children`,
    /// keyed by its position among [`Self::children`].
    fn a11y_children(&self) -> Vec<A11yChild> {
        self.children
            .iter()
            .enumerate()
            .map(|(i, child)| {
                A11yChild::new(i.to_string(), child.widget.a11y_info())
                    .with_children(child.widget.a11y_children())
            })
            .collect()
    }
}

crate::non_interactive!(Container);

impl std::fmt::Debug for Container {
    /// Prints [`Self::children`] through [`Child`]'s own manual `Debug`
    /// impl — `Box<dyn DynWidget>` has no `Debug` of its own.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Container")
            .field("id", &self.id)
            .field("flow", &self.flow)
            .field("children", &self.children)
            .field("style", &self.style)
            .field("spacing", &self.spacing)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::text_display::TextDisplay;

    fn ctx() -> LayoutCtx<'static> {
        LayoutCtx::new(1.0, 1.0, false)
    }

    fn leaf(id: &str) -> TextDisplay {
        TextDisplay::new(WidgetId::new(id))
    }

    #[test]
    fn row_splits_evenly_by_default() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_children([Child::new(leaf("a")), Child::new(leaf("b"))]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 10.0, 2.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 5.0, 2.0));
        assert_eq!(layout.children[1].rect, Rect::new(5.0, 0.0, 5.0, 2.0));
    }

    #[test]
    fn column_stacks_top_to_bottom() {
        let container = Container::new(WidgetId::new("col"), Flow::Column)
            .with_children([Child::new(leaf("a")), Child::new(leaf("b"))]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 4.0, 10.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 4.0, 5.0));
        assert_eq!(layout.children[1].rect, Rect::new(0.0, 5.0, 4.0, 5.0));
    }

    /// Row > Column > Row > leaf, three levels deep: every descendant's
    /// rect is still reachable (and still correct) purely by walking
    /// [`Primitive::children`]/[`crate::DynWidget::children`], with no
    /// second layout pass.
    #[test]
    fn nested_containers_place_every_descendant() {
        let inner_row = Container::new(WidgetId::new("inner_row"), Flow::Row)
            .with_children([Child::new(leaf("leaf"))]);
        let column = Container::new(WidgetId::new("column"), Flow::Column)
            .with_children([Child::new(inner_row)]);
        let outer_row = Container::new(WidgetId::new("outer_row"), Flow::Row)
            .with_children([Child::new(column)]);

        let area = Rect::new(2.0, 3.0, 8.0, 6.0);
        let layout = Primitive::layout(&outer_row, &ctx(), area);
        assert_eq!(layout.children.len(), 1);
        let column_placed = &layout.children[0];
        assert_eq!(column_placed.rect, area);

        let column_children = Primitive::children(&outer_row, &layout);
        assert_eq!(column_children.len(), 1);
        let column_child = &column_children[0];
        assert_eq!(column_child.rect, area);

        let inner_row_children = column_child.widget.children(column_child.layout);
        assert_eq!(inner_row_children.len(), 1);
        let inner_row_child = &inner_row_children[0];
        assert_eq!(inner_row_child.rect, area);

        let leaf_children = inner_row_child.widget.children(inner_row_child.layout);
        assert_eq!(leaf_children.len(), 1);
        assert_eq!(leaf_children[0].rect, area);
        assert_eq!(leaf_children[0].widget.id(), Some(&WidgetId::new("leaf")));
    }

    #[test]
    fn grid_places_children_in_explicit_cells() {
        let container = Container::new(
            WidgetId::new("grid"),
            Flow::Grid {
                columns: vec![GridTrack::Fixed(4.0), GridTrack::Fixed(4.0)],
                rows: vec![GridTrack::Fixed(2.0), GridTrack::Fixed(2.0)],
            },
        )
        .with_children([
            Child::new(leaf("tl")).with_grid(GridPlacement::new(0, 0)),
            Child::new(leaf("br")).with_grid(GridPlacement::new(1, 1)),
        ]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 8.0, 4.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 4.0, 2.0));
        assert_eq!(layout.children[1].rect, Rect::new(4.0, 2.0, 4.0, 2.0));
    }

    #[test]
    fn grid_auto_places_children_with_no_placement_row_major() {
        let container = Container::new(
            WidgetId::new("grid"),
            Flow::Grid {
                columns: vec![GridTrack::Fixed(4.0), GridTrack::Fixed(4.0)],
                rows: vec![GridTrack::Fixed(2.0), GridTrack::Fixed(2.0)],
            },
        )
        .with_children([
            Child::new(leaf("a")),
            Child::new(leaf("b")),
            Child::new(leaf("c")),
        ]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 8.0, 4.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 4.0, 2.0));
        assert_eq!(layout.children[1].rect, Rect::new(4.0, 0.0, 4.0, 2.0));
        assert_eq!(layout.children[2].rect, Rect::new(0.0, 2.0, 4.0, 2.0));
    }

    #[test]
    fn grid_placement_spans_multiple_cells() {
        let container = Container::new(
            WidgetId::new("grid"),
            Flow::Grid {
                columns: vec![GridTrack::Fixed(4.0), GridTrack::Fixed(4.0)],
                rows: vec![GridTrack::Fixed(2.0), GridTrack::Fixed(2.0)],
            },
        )
        .with_children([
            Child::new(leaf("wide")).with_grid(GridPlacement::new(0, 0).with_span(1, 2))
        ]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 8.0, 4.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 8.0, 2.0));
    }

    #[test]
    fn measure_is_children_end_to_end_plus_gap() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_children([Child::new(leaf("a")), Child::new(leaf("b"))])
            .with_style(StackStyle {
                gap: 1.0,
                ..StackStyle::default()
            });
        let c = ctx();
        let natural = Primitive::measure(&container, &c, Size::new(100.0, 100.0));
        // Each empty `TextDisplay` leaf measures a `0.0`-wide natural
        // size, so the row's own combined width is just the one gap
        // between them, quantised the same way `stack_rects` quantises
        // it.
        let gap = quantise_spacing_horizontal(1.0, c.char_width);
        assert_eq!(natural.width, Some(gap));
    }
}
