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
//! [`crate::primitives::tree::TreeViewState`]. What it adds is:
//!
//! - **Paint.** The tree's own painter (TUI's cell grid, or the shared
//!   pixel painter on GTK/macOS/Win) paints each row's actions in columns
//!   reserved at its right edge, left of the badge, truncating the label
//!   before them; an [`RowActionVisibility::OnHover`] action paints only
//!   while its row is hovered or selected.
//! - **Hit-testing.** [`RowActionTreeLayout::actions`] holds the cells each
//!   painted action occupies, resolved from the same column layout the
//!   painter uses. A left press inside one reports
//!   [`TreeEvent::RowAction`] and nothing else — the row is not clicked,
//!   selected, or expanded/collapsed — and a double-click there is
//!   swallowed rather than reported as a row double-click.
//! - **Tooltip.** [`RowAction::tooltip`] shows on hover, through
//!   [`Interactive::sub_region_tooltip`], on whichever backend paints a
//!   hover tooltip (TUI has none to show it in).
//!
//! Hover over a button is the row's own hover (the button sits inside the
//! row's hit region), which is what keeps an `OnHover` action visible
//! while the pointer moves onto it.
//!
//! # Backends
//!
//! Every backend paints and hit-tests the actions: TUI through its cell
//! grid, GTK/macOS/Win through the shared pixel painter in
//! [`crate::primitives::tree::native_surface_paint`].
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
    /// Every action button on a visible row, in paint order.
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
    /// occupy — on a cell grid or a pixel surface alike — resolved against
    /// the rows that layout indexes (a windowed tree's band, or the tree
    /// resolved through its state).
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
        #[cfg(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        self.tree
            .paint_with_actions(&layout.tree, surface, env, &self.row_actions);
        #[cfg(not(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        )))]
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
    /// Every painted action button's cell, across whichever backend
    /// resolved `tree` — TUI's cell grid (`ctx.units() ==
    /// `[`Units::Cells`](crate::primitive::Units::Cells)) or a pixel
    /// surface otherwise.
    fn action_hits(&self, ctx: &LayoutCtx, tree: &TreeViewPrimitiveLayout) -> Vec<RowActionHit> {
        if self.row_actions.is_empty() {
            return Vec::new();
        }
        #[cfg(feature = "tui")]
        if ctx.units() == crate::primitive::Units::Cells {
            return self.tui_action_hits(tree);
        }
        #[cfg(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        return self.pixel_action_hits(ctx, tree);
        #[cfg(not(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        )))]
        {
            let _ = (ctx, tree);
            Vec::new()
        }
    }

    #[cfg(feature = "tui")]
    fn tui_action_hits(&self, tree: &TreeViewPrimitiveLayout) -> Vec<RowActionHit> {
        // The rows `tree.layout` indexes — a windowed tree's band, or the
        // tree resolved through its own state — same resolution
        // `Self::pixel_action_hits` uses below.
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

    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    fn pixel_action_hits(
        &self,
        ctx: &LayoutCtx,
        tree: &TreeViewPrimitiveLayout,
    ) -> Vec<RowActionHit> {
        let live = self.tree.stored_live();
        let rows = match &tree.window {
            Some(window) => &window.live.rows,
            None => &live.as_ref().unwrap_or(&self.tree).rows,
        };
        let measure = crate::primitives::layout_metrics::LayoutCtxMeasure {
            ctx,
            role: crate::FontRole::Chrome,
        };
        crate::primitives::tree::pixel_row_action_regions(
            rows,
            &tree.layout,
            &self.row_actions,
            tree.nerd_fonts_enabled,
            &measure,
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

    /// [`crate::interactive::Interactive::sub_regions`]' extra entries,
    /// one per `actions` — see
    /// [`TreeViewSubPart::Action`](crate::primitives::tree::TreeViewSubPart::Action)
    /// for the `(row, action_index)` it packs into each button's
    /// [`SubTarget`](crate::interactive::SubTarget).
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    fn action_sub_regions(
        &self,
        tree: &TreeViewPrimitiveLayout,
        actions: &[RowActionHit],
    ) -> Vec<(Rect, SubTarget)> {
        use crate::primitives::tree::TreeViewSubPart;

        if actions.is_empty() {
            return Vec::new();
        }
        let live = self.tree.stored_live();
        let rows = match &tree.window {
            Some(window) => &window.live.rows,
            None => &live.as_ref().unwrap_or(&self.tree).rows,
        };
        actions
            .iter()
            .enumerate()
            .filter_map(|(action_index, hit)| {
                let row = rows.iter().position(|r| r.path == hit.path)?;
                Some((
                    hit.rect,
                    TreeViewSubPart::Action { row, action_index }.sub_target(),
                ))
            })
            .collect()
    }

    /// The [`RowActionHit`] `sub` names — `None` for a target this
    /// widget never produces (the tree's own, or another widget's).
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    fn action_hit_for_sub<'a>(
        &self,
        layout: &'a RowActionTreeLayout,
        sub: SubTarget,
    ) -> Option<&'a RowActionHit> {
        use crate::primitives::tree::TreeViewSubPart;

        match TreeViewSubPart::from_sub_target(sub)? {
            TreeViewSubPart::Action { action_index, .. } => layout.actions.get(action_index),
            _ => None,
        }
    }

    #[cfg(not(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    )))]
    fn action_hit_for_sub<'a>(
        &self,
        _layout: &'a RowActionTreeLayout,
        _sub: SubTarget,
    ) -> Option<&'a RowActionHit> {
        None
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

    /// The tree's own sub-parts, plus one per laid-out action button
    /// ([`crate::primitives::tree::TreeViewSubPart::Action`]) — so a host
    /// can show [`RowAction::tooltip`] on hover of a button, anchored to
    /// the same rect [`RowActionTreeLayout::actions`] hit-tests against.
    /// Each button's target still decodes to its own row through
    /// [`crate::primitives::tree::TreeViewSubPart::row`], the same as a
    /// plain row hover — see that variant's own doc for why.
    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, SubTarget)> {
        let mut out = Interactive::sub_regions(&self.tree, &layout.tree);
        #[cfg(any(
            feature = "gtk",
            feature = "tui",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        out.extend(self.action_sub_regions(&layout.tree, &layout.actions));
        out
    }

    /// A synthetic id (`"<tree id>:<action id>"`) for an action button —
    /// [`RowAction`] carries no [`WidgetId`] of its own, but
    /// [`Interactive::sub_region_tooltip`]'s contract is only ever asked
    /// for a sub-part this method names `Some` for.
    fn sub_region_id(&self, layout: &Self::Layout, sub: SubTarget) -> Option<WidgetId> {
        if let Some(hit) = self.action_hit_for_sub(layout, sub) {
            return Some(WidgetId::new(format!(
                "{}:{}",
                self.tree.id.as_str(),
                hit.action_id
            )));
        }
        Interactive::sub_region_id(&self.tree, &layout.tree, sub)
    }

    /// [`RowAction::tooltip`] of the button `sub` names, `None` when it
    /// set none.
    fn sub_region_tooltip(&self, layout: &Self::Layout, sub: SubTarget) -> Option<String> {
        if let Some(hit) = self.action_hit_for_sub(layout, sub) {
            return self
                .actions_for(&hit.path)
                .iter()
                .find(|action| action.id == hit.action_id)
                .and_then(|action| action.tooltip.clone());
        }
        Interactive::sub_region_tooltip(&self.tree, &layout.tree, sub)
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
