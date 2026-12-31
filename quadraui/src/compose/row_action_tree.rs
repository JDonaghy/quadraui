//! [`RowActionTree`] — a [`TreeView`] whose rows carry clickable
//! [`RowAction`] buttons at their right edge (a sidebar's pin/unpin, an
//! inline Git stage button), each click reported as
//! [`TreeEvent::RowAction`].
//!
//! The tree itself is unchanged: [`RowActionTree::tree`] is the same
//! descriptor an app would paint on its own, and the actions sit beside it
//! in [`RowActionTree::row_actions`], keyed by row path. Layout, paint,
//! focus, keyboard navigation, scrolling and every other pointer gesture
//! are the tree's own — this widget forwards them to [`TreeView`]'s
//! `Primitive`/`Interactive` impls and shares its
//! [`TreeViewState`](crate::primitives::tree::TreeViewState). What it adds is:
//!
//! - **Paint.** The tree's cell painter paints each row's actions in
//!   columns reserved left of the badge, truncating the label before them;
//!   an [`RowActionVisibility::OnHover`] action paints only while its row
//!   is hovered or selected.
//! - **Hit-testing.** [`RowActionTreeLayout::actions`] holds the cells each
//!   painted action occupies, resolved from the same column layout the
//!   painter uses. A left press inside one reports
//!   [`TreeEvent::RowAction`] and nothing else — the row is not clicked,
//!   selected, or expanded/collapsed — and a double-click there is
//!   swallowed rather than reported as a row double-click.
//!
//! Hover over a button is the row's own hover (the button sits inside the
//! row's hit region), which is what keeps an `OnHover` action visible
//! while the pointer moves onto it.
//!
//! # Backends
//!
//! The TUI cell painter paints and hit-tests the actions. On a pixel
//! surface the tree paints as a bare [`TreeView`] and
//! [`RowActionTreeLayout::actions`] is empty, so a click there is a row
//! click.
//!
//! [`RowActionVisibility::OnHover`]: crate::RowActionVisibility::OnHover

use serde::{Deserialize, Serialize};

use crate::a11y::{A11yChild, A11yInfo, A11yPrimitive};
use crate::compose::Handled;
use crate::event::{Point, Rect};
use crate::interactive::{EventCx, FocusIndicator, FocusSpec, Interactive, RoutedEvent, SubTarget};
use crate::primitive::{LayoutCtx, PaintEnv, Primitive};
use crate::primitives::tree::{
    RowAction, TreeEvent, TreeRowActions, TreeView, TreeViewPrimitiveLayout, TreeViewState,
};
use crate::types::{TreePath, WidgetId};

/// A [`TreeView`] plus the [`RowAction`] buttons its rows carry. See the
/// [module docs](self).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RowActionTree {
    /// The tree, exactly as it would paint on its own. Its `id` is this
    /// widget's id.
    pub tree: TreeView,
    /// Each row's buttons, by [`TreeRow::path`](crate::TreeRow::path). A row with no
    /// entry (or an empty one) has none; an entry naming no row is
    /// ignored.
    #[serde(default)]
    pub row_actions: Vec<TreeRowActions>,
}

impl RowActionTree {
    /// `tree` with no row actions yet.
    pub fn new(tree: TreeView) -> Self {
        Self {
            tree,
            row_actions: Vec::new(),
        }
    }

    /// Adds `actions` to the row at `path`, after any it already has.
    pub fn with_row_actions(mut self, path: TreePath, actions: Vec<RowAction>) -> Self {
        match self.row_actions.iter_mut().find(|entry| entry.path == path) {
            Some(entry) => entry.actions.extend(actions),
            None => self.row_actions.push(TreeRowActions { path, actions }),
        }
        self
    }

    /// The actions on the row at `path` — empty when it has none.
    pub fn actions_for(&self, path: &TreePath) -> &[RowAction] {
        crate::primitives::tree::row_actions_for(&self.row_actions, path)
    }
}

/// One painted [`RowAction`] button's cells, in absolute coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct RowActionHit {
    /// The cells the button's glyph occupies.
    pub rect: Rect,
    /// The row it sits on.
    pub path: TreePath,
    /// Its [`RowAction::id`].
    pub action_id: String,
}

/// [`Primitive::Layout`] for [`RowActionTree`]: the tree's own layout and
/// the cells its painted action buttons occupy.
#[derive(Debug, Clone, PartialEq)]
pub struct RowActionTreeLayout {
    /// [`RowActionTree::tree`]'s own layout.
    pub tree: TreeViewPrimitiveLayout,
    /// Every action button on a visible row, in paint order. Empty on a
    /// pixel surface (see the module docs' *Backends*).
    pub actions: Vec<RowActionHit>,
}

impl RowActionTreeLayout {
    /// The action button under absolute `(x, y)`, if any.
    pub fn action_at(&self, x: f32, y: f32) -> Option<&RowActionHit> {
        let point = Point::new(x, y);
        self.actions.iter().find(|hit| hit.rect.contains(point))
    }
}

impl A11yPrimitive for RowActionTree {
    fn a11y_info(&self) -> A11yInfo {
        A11yPrimitive::a11y_info(&self.tree)
    }

    fn a11y_children(&self) -> Vec<A11yChild> {
        A11yPrimitive::a11y_children(&self.tree)
    }

    fn a11y_focus_key(&self) -> Option<String> {
        A11yPrimitive::a11y_focus_key(&self.tree)
    }
}

impl Primitive for RowActionTree {
    type Layout = RowActionTreeLayout;
    type Event = TreeEvent;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.tree.id)
    }

    fn measure(&self, ctx: &LayoutCtx, avail: crate::primitive::Size) -> crate::NaturalSize {
        Primitive::measure(&self.tree, ctx, avail)
    }

    fn capture(&self) -> crate::frame::OwnedContent {
        Primitive::capture(&self.tree)
    }

    /// The tree's own layout, plus the cells each visible row's actions
    /// occupy on a cell grid — resolved against the rows that layout
    /// indexes (a windowed tree's band, or the tree resolved through its
    /// state).
    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> Self::Layout {
        let tree = Primitive::layout(&self.tree, ctx, rect);
        let actions = self.action_hits(ctx, &tree);
        RowActionTreeLayout { tree, actions }
    }

    fn paint(
        &self,
        layout: &Self::Layout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &PaintEnv,
    ) {
        Primitive::paint(&self.tree, &layout.tree, surface, env);
    }

    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &Self::Layout,
        cells: &mut dyn crate::CellSurface,
        env: &PaintEnv,
    ) {
        self.tree
            .paint_cells_with_actions(&layout.tree, cells, env, &self.row_actions);
    }
}

impl RowActionTree {
    #[cfg(feature = "tui")]
    fn action_hits(&self, ctx: &LayoutCtx, tree: &TreeViewPrimitiveLayout) -> Vec<RowActionHit> {
        if self.row_actions.is_empty() || ctx.units() != crate::primitive::Units::Cells {
            return Vec::new();
        }
        let live = self.tree.stored_live();
        let rows = match &tree.window {
            Some(window) => &window.live.rows,
            None => &live.as_ref().unwrap_or(&self.tree).rows,
        };
        crate::primitives::tree::paint_cells::tui_row_action_regions(
            rows,
            &tree.layout,
            &self.row_actions,
        )
        .into_iter()
        .map(|(rect, path, action_id)| RowActionHit {
            rect: Rect::new(
                rect.x + tree.area.x,
                rect.y + tree.area.y,
                rect.width,
                rect.height,
            ),
            path,
            action_id,
        })
        .collect()
    }

    #[cfg(not(feature = "tui"))]
    fn action_hits(&self, _ctx: &LayoutCtx, _tree: &TreeViewPrimitiveLayout) -> Vec<RowActionHit> {
        Vec::new()
    }
}

impl Interactive for RowActionTree {
    type State = TreeViewState;
    type Action = TreeEvent;

    const SCROLLS_OWN_ROWS: bool = true;

    fn focus(&self) -> FocusSpec {
        Interactive::focus(&self.tree)
    }

    fn focus_ring(&self, layout: &Self::Layout) -> FocusIndicator {
        Interactive::focus_ring(&self.tree, &layout.tree)
    }

    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, SubTarget)> {
        Interactive::sub_regions(&self.tree, &layout.tree)
    }

    /// A left press on an action button reports [`TreeEvent::RowAction`]
    /// and a double-click there is swallowed; every other event is the
    /// tree's own.
    fn handle(
        &self,
        state: &mut TreeViewState,
        event: &RoutedEvent,
        layout: &Self::Layout,
        cx: &mut EventCx,
    ) -> Handled<TreeEvent> {
        use crate::event::MouseButton;
        use crate::interactive::PointerKind;

        if let RoutedEvent::Pointer { kind, local, .. } = event {
            let at = (local.x + layout.tree.area.x, local.y + layout.tree.area.y);
            if let Some(hit) = layout.action_at(at.0, at.1) {
                match kind {
                    PointerKind::Down(MouseButton::Left) => {
                        cx.request_focus(None);
                        return Handled::Event(TreeEvent::RowAction {
                            path: hit.path.clone(),
                            action_id: hit.action_id.clone(),
                        });
                    }
                    PointerKind::DoubleClick(MouseButton::Left) => return Handled::Consumed,
                    _ => {}
                }
            }
        }
        Interactive::handle(&self.tree, state, event, &layout.tree, cx)
    }

    fn data_requested(
        &self,
        state: &mut TreeViewState,
        layout: &Self::Layout,
    ) -> Option<crate::UiEvent> {
        Interactive::data_requested(&self.tree, state, &layout.tree)
    }

    fn settle(&self, state: &mut TreeViewState, layout: &Self::Layout) -> bool {
        Interactive::settle(&self.tree, state, &layout.tree)
    }

    fn follow_event(&self, state: &mut TreeViewState, event: &crate::UiEvent) {
        Interactive::follow_event(&self.tree, state, event);
    }

    fn scrolled_to_row(&self, row: usize) -> Option<Self> {
        Interactive::scrolled_to_row(&self.tree, row).map(|tree| Self {
            tree,
            row_actions: self.row_actions.clone(),
        })
    }

    fn state_summary(&self, state: &TreeViewState) -> crate::interactive::StateSummary {
        Interactive::state_summary(&self.tree, state)
    }

    fn a11y_actions(&self, state: &TreeViewState) -> Vec<crate::a11y::A11yAction> {
        Interactive::a11y_actions(&self.tree, state)
    }
}
