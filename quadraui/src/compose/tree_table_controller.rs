//! `TreeTableController` — a composed controller for a single
//! keyboard-navigable [`TreeTable`] driven from a hierarchical model
//! instead of an app-maintained flattened row list.
//!
//! An app building directly on [`TreeTable`] owns the flattened
//! `tree`/`table.rows` pair itself: expanding a node means re-walking its
//! own tree, re-flattening, and re-sorting siblings by hand.
//! `TreeTableController` does that work once: it owns
//! [`TreeTableNodeData`] nodes keyed by a stable [`NodeId`], the expanded
//! set, and the current sort column, and flattens them into a
//! [`TreeTable`] on demand via [`Self::flatten`] (also what [`Self::render`]
//! paints).
//!
//! Behaviour is not reimplemented here: [`Self::handle`] flattens the
//! model into a [`TreeTable`] descriptor and drives that widget's own
//! `Interactive` impl, then applies the [`crate::TreeTableEvent`] it
//! reports to the model. This controller's own job is the model and the
//! translation between [`NodeId`] (stable across a sort, which reorders a
//! flattened row's [`crate::TreePath`]) and the positional path or row
//! index the widget reports.
//!
//! # Lazy loading
//!
//! A node built via [`TreeTableNodeData::lazy_branch`] has `has_children:
//! true` but no loaded children yet. Expanding it (chevron click, Right,
//! or Space) emits [`TreeTableControllerEvent::ChildrenRequested`] exactly
//! once — further toggles of the same node before [`Self::set_children`]
//! answers it are no-ops on that front — and [`Self::flatten`] shows a
//! single dim `…` placeholder row (via [`crate::Decoration::Muted`] and
//! [`crate::TreeTableNode::placeholder`]) as that node's lone visible
//! child in the meantime.
//!
//! # Sibling-scoped sort
//!
//! [`Self::header_clicked`] (an app's own header-click
//! resolution) sorts every loaded level's children by that column's cell
//! text — recursively, so a grandchild's siblings sort the same as a
//! root's — rather than flattening the whole tree into one column-sorted
//! list, which would scramble the hierarchy. It emits
//! [`TreeTableControllerEvent::SortChanged`] so a host that wants a
//! different comparator (e.g. numeric for a Size column) can follow up
//! with its own [`Self::set_nodes`]/[`Self::set_children`] call, overriding
//! the default lexicographic-on-cell-text order this method already
//! applied.
//!
//! # Row windowing
//!
//! [`Self::set_items_window`] says `roots` (top-level nodes only) is the
//! loaded slice `[start, start + roots.len())` of `total` real top-level
//! nodes, mirroring [`crate::primitives::data_table::DataTable::items_window`].
//! [`Self::rows_requested`] (what [`TreeTableModel::data_requested`]
//! answers a [`crate::UiEvent::RowsRequested`] with) asks for the window
//! around the current scroll position once the loaded slice no longer
//! covers it — see [`crate::behaviour::row_window`]. Rows outside the
//! loaded slice are not navigable, the same way a
//! [`TreeTableNodeData::lazy_branch`]'s not-yet-loaded children aren't:
//! there is nothing loaded to select or activate there yet.
//!
//! A single branch's own children can carry the same kind of window —
//! [`TreeTableNodeData::children_window`] says `children` is the loaded
//! slice `[start, start + children.len())` of `window.total` real
//! children, so a branch with thousands of children (a grouped layout's
//! one expanded section, say) costs no more to flatten than the slice
//! actually loaded, rather than every descendant crossing into a
//! [`FlatRow`] (and, for a binding, the wire) on every frame.
//!
//! Flattening pads the loaded slice with at most [`WINDOW_PAD_ROWS`]
//! empty, non-selectable placeholder rows on each side, standing in for
//! the unloaded children just before and just after it. The flattened
//! table therefore always extends past the loaded edge, so wheel,
//! keyboard paging and the scrollbar keep scrolling into the unloaded
//! stretch instead of stopping at the last loaded child, while the cost
//! stays bounded by the loaded slice plus twice the pad, never by
//! `window.total`. The scrollbar measures that padded extent, not the
//! branch's whole real total.
//!
//! [`Self::children_window_requested`] is this per-branch window's own
//! [`Self::rows_requested`] — what [`TreeTableModel::data_requested`]
//! answers with a [`TreeTableModelEvent::ChildrenWindowRequested`] once
//! the visible rows of an expanded, windowed branch reach children its
//! loaded slice does not hold. Answer it by re-[`Self::set_children`]ing
//! that branch with the new slice and updating its
//! [`Self::set_children_window`] (or, through [`TreeTableModel`], by
//! re-rendering with both). Moving the slice moves where every child
//! sits in the flattened rows, so the scroll offset is re-anchored to the
//! same child (or the same node, for a row outside the branch) it showed
//! at the top before: the view stays put while the rows under it load.
//!
//! A header-click sort ([`Self::header_clicked`]) orders a windowed
//! branch's loaded slice only among itself; a host wanting the whole
//! branch sorted answers [`TreeTableControllerEvent::SortChanged`] with
//! freshly sorted slices.

use std::cmp::Ordering;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::a11y::{A11yChild, A11yInfo, A11yPrimitive};
use crate::behaviour::nav::{
    Edge, HorizontalDir, HorizontalNav, NavKey, NavOutcome, NavRow, TreeNavCore,
};
use crate::behaviour::row_window::{ItemsWindow, RowsRequestLatch};
use crate::compose::widget_host::{self, ChildHost};
use crate::interactive::{
    EventCx, FocusSpec, Interactive, PointerKind, RoutedEvent, SubTarget, WidgetAction,
};
use crate::primitive::{LayoutCtx, PaintEnv, Primitive};
use crate::primitives::data_table::{Column, DataRow, DataTable, SortDirection};
use crate::primitives::tree_table::{
    TreeTable, TreeTableEvent, TreeTableModelEvent, TreeTableNode, TreeTablePrimitiveLayout,
    TreeTableState,
};
use crate::types::{Decoration, Icon, SelectionGesture, SelectionMode, StyledText, TreePath};
use crate::{Backend, DrawsPrimitives, Handled, Rect, UiEvent, WidgetId};

/// A node's stable identity in [`TreeTableController`]'s hierarchical
/// model — an app-chosen key (file path, database id, …) that never
/// changes for a given node across an expand, collapse or sort. Unlike
/// [`crate::TreePath`] (a node's *position*, reassigned on every
/// [`TreeTableController::flatten`] call), this is what selection and the
/// expanded/requested sets are keyed by.
pub type NodeId = String;

/// One node in [`TreeTableController`]'s hierarchical model: an app-level
/// row, not yet flattened into a [`TreeTableNode`]/[`DataRow`] pair.
///
/// `children: None` means "not loaded yet" — distinct from `Some(vec![])`
/// ("loaded, and has none"). [`Self::has_children`] is the branch/leaf
/// flag [`crate::TreeTableNode::is_expanded`] needs even while `children`
/// is still `None`, so a lazy branch's chevron paints before its children
/// ever arrive.
///
/// On the wire a node is `{"id", "cells", "icon", "has_children",
/// "children"}`: a leaf by default, a lazy branch with `has_children` and
/// no `children`, and a loaded branch with both. `children` on a node
/// without `has_children` is never shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TreeTableControllerNode"))]
pub struct TreeTableNodeData {
    id: NodeId,
    #[serde(default)]
    cells: Vec<StyledText>,
    #[serde(default)]
    icon: Option<Icon>,
    #[serde(default)]
    has_children: bool,
    #[serde(default)]
    children: Option<Vec<TreeTableNodeData>>,
    /// `children` is only the loaded slice `[start, start + children.len())`
    /// of `total` real children — see the module doc's *Row windowing*
    /// section. `None` means `children` (when loaded at all) already is
    /// the whole set.
    #[serde(default)]
    children_window: Option<ItemsWindow>,
}

impl TreeTableNodeData {
    /// A leaf node: no chevron, never expandable.
    #[must_use]
    pub fn leaf(id: impl Into<NodeId>, cells: Vec<StyledText>) -> Self {
        Self {
            id: id.into(),
            cells,
            icon: None,
            has_children: false,
            children: None,
            children_window: None,
        }
    }

    /// A branch node whose children are already known (eagerly loaded —
    /// expanding it never emits [`TreeTableControllerEvent::ChildrenRequested`]).
    #[must_use]
    pub fn branch(id: impl Into<NodeId>, cells: Vec<StyledText>, children: Vec<Self>) -> Self {
        Self {
            id: id.into(),
            cells,
            icon: None,
            has_children: true,
            children: Some(children),
            children_window: None,
        }
    }

    /// A branch node whose children are not loaded yet — expanding it
    /// emits [`TreeTableControllerEvent::ChildrenRequested`] once, and
    /// [`TreeTableController::flatten`] shows a loading placeholder row
    /// until [`TreeTableController::set_children`] answers it.
    #[must_use]
    pub fn lazy_branch(id: impl Into<NodeId>, cells: Vec<StyledText>) -> Self {
        Self {
            id: id.into(),
            cells,
            icon: None,
            has_children: true,
            children: None,
            children_window: None,
        }
    }

    /// A branch node whose `children` is only the window
    /// `[window.start, window.start + children.len())` of `window.total`
    /// real children — see the module doc's *Row windowing* section.
    #[must_use]
    pub fn windowed_branch(
        id: impl Into<NodeId>,
        cells: Vec<StyledText>,
        window: ItemsWindow,
        children: Vec<Self>,
    ) -> Self {
        Self {
            id: id.into(),
            cells,
            icon: None,
            has_children: true,
            children: Some(children),
            children_window: Some(window),
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn id(&self) -> &NodeId {
        &self.id
    }

    pub fn has_children(&self) -> bool {
        self.has_children
    }

    /// `None` when this is a [`Self::lazy_branch`] whose children haven't
    /// arrived yet (or a leaf, for which the question doesn't apply).
    pub fn children(&self) -> Option<&[Self]> {
        self.children.as_deref()
    }

    /// See [`Self::children_window`]'s own field doc.
    pub fn children_window(&self) -> Option<ItemsWindow> {
        self.children_window
    }

    fn find_mut<'a>(nodes: &'a mut [Self], id: &NodeId) -> Option<&'a mut Self> {
        for node in nodes.iter_mut() {
            if &node.id == id {
                return Some(node);
            }
            if let Some(children) = node.children.as_mut() {
                if let Some(found) = Self::find_mut(children, id) {
                    return Some(found);
                }
            }
        }
        None
    }

    fn find<'a>(nodes: &'a [Self], id: &NodeId) -> Option<&'a Self> {
        for node in nodes {
            if &node.id == id {
                return Some(node);
            }
            if let Some(children) = &node.children {
                if let Some(found) = Self::find(children, id) {
                    return Some(found);
                }
            }
        }
        None
    }
}

/// What happened after [`TreeTableController::handle`] processed an event,
/// or after calling one of its navigation/mutation methods directly.
#[derive(Debug, Clone, PartialEq)]
pub enum TreeTableControllerEvent {
    /// Row selected — click or keyboard navigation.
    RowSelected { id: NodeId },
    /// Enter pressed, or a row/chevron double-clicked.
    RowActivated { id: NodeId },
    /// A branch node's expand state flipped. The children were already
    /// loaded (or this collapses), so no [`Self::ChildrenRequested`]
    /// follows.
    ToggleExpand { id: NodeId, expand: bool },
    /// A lazy branch ([`TreeTableNodeData::lazy_branch`]) was expanded for
    /// the first time with no loaded children — the host should fetch
    /// them and call [`TreeTableController::set_children`]. Fires exactly
    /// once per node per "not yet answered" stretch: a second expand
    /// attempt before `set_children` answers this one is a no-op, not a
    /// second `ChildrenRequested`.
    ChildrenRequested { id: NodeId },
    /// A header click (re-)sorted every loaded level's children by
    /// `col`'s cell text — see [`TreeTableController::header_clicked`]'s
    /// own doc for how to override the default comparator.
    SortChanged { col: usize, ascending: bool },
    /// The user asked for `id`'s context menu (right-click); `position` is
    /// where, in the coordinates [`TreeTableController::render`] laid the
    /// table out in. See [`crate::DataTableEvent::ContextMenuRequested`]
    /// for `col`.
    ContextMenuRequested {
        id: NodeId,
        col: Option<usize>,
        position: crate::event::Point,
    },
    /// The user right-clicked the header strip itself rather than a row —
    /// see [`crate::TreeTableEvent::HeaderContextMenuRequested`]. Distinct
    /// from [`Self::ContextMenuRequested`] (a row's context menu).
    HeaderContextMenuRequested {
        col: usize,
        position: crate::event::Point,
    },
    /// User dragged a column divider to resize — see
    /// [`crate::DataTableEvent::ColumnResized`] for `overrides`' shape.
    ColumnResized {
        col: usize,
        overrides: Vec<Option<f32>>,
    },
    /// The full multi-selection changed ([`TreeTableController::selection_mode`]
    /// `Multi`): a Ctrl/Cmd or Shift click, a Shift-extended keyboard move,
    /// Ctrl/Cmd+A or Ctrl+Space/Insert grew or shrank the set. `ids` are
    /// the complete, de-duplicated node ids now selected.
    SelectionSet { ids: Vec<NodeId> },
    /// The first visible row moved — a mouse wheel notch, a scrollbar
    /// drag/track click, or a selection move into view. The host should
    /// store `scroll_offset` as [`TreeTableModel::scroll_offset`].
    ScrollChanged { scroll_offset: usize },
    /// Event consumed (e.g. a resize, or a scroll that didn't move) —
    /// caller should redraw.
    Consumed,
    /// Event not relevant to this controller.
    Ignored,
}

/// One flattened row, carrying both its [`NodeId`] and the positional
/// [`crate::TreePath`] [`TreeNavCore`] navigates by — the seam
/// [`TreeTableController`]'s id/path translation crosses on every
/// navigation call. Not `pub`: a caller never sees this, only
/// [`TreeTable`]/[`TreeTableNode`] (via [`TreeTableController::flatten`])
/// or a [`NodeId`] (via every `TreeTableControllerEvent`).
#[derive(Debug, Clone)]
struct FlatRow {
    id: NodeId,
    path: TreePath,
    indent: u16,
    is_expanded: Option<bool>,
    icon: Option<Icon>,
    cells: Vec<StyledText>,
    /// `true` for the synthetic "…" row standing in for a lazy branch's
    /// not-yet-loaded children — never a real node, so never selectable
    /// or activatable.
    loading: bool,
    /// A lazy branch whose children have not arrived.
    children_pending: bool,
    /// `(branch, index)` for a direct child of a windowed branch
    /// ([`TreeTableNodeData::children_window`]), loaded or a window
    /// placeholder: `index` is the child's absolute position among the
    /// branch's real children. The scroll anchor keys such a row by this
    /// position, which stays the same when the loaded slice moves.
    window_slot: Option<(NodeId, usize)>,
}

/// The most empty placeholder rows [`TreeTableController`] flattens on
/// each side of a windowed branch's loaded slice, standing in for the
/// unloaded children next to it so scrolling can move past the loaded
/// edge — see the module doc's *Row windowing* section. A few viewports
/// tall, so a request for the next slice fires well before the scroll
/// reaches the end of the placeholders.
pub const WINDOW_PAD_ROWS: usize = 256;

/// What a [`FlatRow`] is, independent of where it currently sits in the
/// flattened rows — the scroll anchor kept across a change to the model.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RowKey {
    /// A windowed branch's child at this absolute position.
    Slot(NodeId, usize),
    /// Any other row, by its id.
    Node(NodeId),
}

impl RowKey {
    fn of(row: &FlatRow) -> Self {
        match &row.window_slot {
            Some((branch, index)) => Self::Slot(branch.clone(), *index),
            None => Self::Node(row.id.clone()),
        }
    }
}

impl NavRow for FlatRow {
    fn path(&self) -> &TreePath {
        &self.path
    }
    fn indent(&self) -> u16 {
        self.indent
    }
    fn is_expanded(&self) -> Option<bool> {
        self.is_expanded
    }
}

pub struct TreeTableController {
    id: WidgetId,
    roots: Vec<TreeTableNodeData>,
    expanded: HashSet<NodeId>,
    /// Nodes for which [`TreeTableControllerEvent::ChildrenRequested`] has
    /// already fired and not yet been answered by [`Self::set_children`] —
    /// the once-per-node guard [`Self::set_expanded`] checks.
    requested: HashSet<NodeId>,
    selected_id: Option<NodeId>,
    /// [`SelectionMode::Multi`] lets Ctrl/Cmd and Shift clicks, Shift+arrow
    /// keys, Ctrl/Cmd+A and Ctrl+Space/Insert grow a multi-selection,
    /// reported as [`TreeTableControllerEvent::SelectionSet`]. Default
    /// `Single`.
    selection_mode: SelectionMode,
    /// The multi-selection to paint, usually the last
    /// [`TreeTableControllerEvent::SelectionSet`]'s `ids` echoed back.
    /// Painted with the selection colour alongside `selected_id`; empty
    /// paints `selected_id` alone.
    selected_ids: Vec<NodeId>,
    sort: Option<(usize, bool)>,
    folders_first: bool,
    /// Whether `j`/`k` navigate alongside the arrow keys — forwarded to
    /// the flattened [`TreeTable::vim_keys`].
    vim_keys: bool,
    /// The widget's own gesture state; its navigation core carries the
    /// scroll position the descriptor is flattened with.
    state: TreeTableState,
    has_focus: bool,
    show_scrollbar: bool,
    /// Minimum total width for all columns — forwarded to the flattened
    /// [`DataTable::min_total_width`].
    min_total_width: Option<f32>,
    /// Horizontal scroll offset in surface-native units — forwarded to
    /// the flattened [`DataTable::h_scroll`].
    h_scroll: f32,
    bordered: bool,
    /// Tint every other body row ("zebra striping") — forwarded to the
    /// flattened [`DataTable::striped`].
    striped: bool,
    /// Horizontal padding inside every cell — forwarded to the flattened
    /// [`DataTable::cell_padding_x`].
    cell_padding_x: Option<f32>,
    /// `roots` is only the loaded window `[start, start + roots.len())` of
    /// `total` real top-level nodes when set — see the module doc's *Row
    /// windowing* section. `None` means `roots` is the whole collection, as
    /// every other field above already assumes.
    items_window: Option<ItemsWindow>,
    /// Per-controller repeat suppression for the row-window request
    /// [`Self::rows_requested`] computes.
    rows_requested: RowsRequestLatch,
    /// Per-branch repeat suppression for [`Self::children_window_requested`],
    /// keyed by the windowed branch's own [`NodeId`].
    window_requests: std::collections::HashMap<NodeId, RowsRequestLatch>,
}

impl TreeTableController {
    pub fn new(id: impl Into<String>) -> Self {
        Self::with_id(WidgetId::new(id))
    }

    fn with_id(id: WidgetId) -> Self {
        Self {
            id,
            roots: Vec::new(),
            expanded: HashSet::new(),
            requested: HashSet::new(),
            selected_id: None,
            selection_mode: SelectionMode::default(),
            selected_ids: Vec::new(),
            sort: None,
            folders_first: false,
            vim_keys: true,
            state: TreeTableState::default(),
            has_focus: true,
            show_scrollbar: true,
            min_total_width: None,
            h_scroll: 0.0,
            bordered: false,
            striped: false,
            cell_padding_x: None,
            items_window: None,
            rows_requested: RowsRequestLatch::default(),
            window_requests: std::collections::HashMap::new(),
        }
    }

    // ── Per-frame / model data ────────────────────────────────────────

    /// Replace the top-level nodes. `expanded`/`selected_id`/`requested`
    /// are keyed by [`NodeId`] and untouched, so a host that re-sends the
    /// same ids (e.g. after a sort override, or a server refresh that
    /// keeps paths stable) doesn't lose expand/selection state — only ids
    /// absent from the new tree simply stop resolving to a row.
    pub fn set_nodes(&mut self, nodes: Vec<TreeTableNodeData>) {
        self.keeping_scroll_anchor(|c| c.roots = nodes);
    }

    /// Answer a [`TreeTableControllerEvent::ChildrenRequested`]: attach
    /// `children` to the node at `id` (found anywhere in the tree, not
    /// just at the top level) and clear it from the pending-request set,
    /// so a later collapse/expand of the same node can request again if
    /// the host ever clears its children back to "not loaded" itself.
    /// A no-op (never panics) if `id` isn't found.
    pub fn set_children(&mut self, id: &NodeId, children: Vec<TreeTableNodeData>) {
        self.keeping_scroll_anchor(|c| {
            if let Some(node) = TreeTableNodeData::find_mut(&mut c.roots, id) {
                node.children = Some(children);
            }
        });
        self.requested.remove(id);
    }

    /// Mark `id`'s [`Self::set_children`] as the window `[window.start,
    /// window.start + children.len())` of `window.total` real children, or
    /// clear a windowed branch back to fully loaded with `None` — see the
    /// module doc's *Row windowing* section. Answers a
    /// [`TreeTableModelEvent::ChildrenWindowRequested`]/
    /// [`Self::children_window_requested`] alongside a [`Self::set_children`]
    /// call. A no-op (never panics) if `id` isn't found.
    pub fn set_children_window(&mut self, id: &NodeId, window: Option<ItemsWindow>) {
        self.keeping_scroll_anchor(|c| {
            if let Some(node) = TreeTableNodeData::find_mut(&mut c.roots, id) {
                node.children_window = window;
            }
        });
    }

    /// Folders-before-files tie-break for [`Self::header_clicked`]'s
    /// default comparator: when `true`, every branch node sorts before
    /// every leaf at the same level, regardless of column text. Default
    /// `false` (pure lexicographic-on-cell-text, matching a plain
    /// [`DataTable`]'s own header-click convention).
    pub fn set_folders_first(&mut self, folders_first: bool) {
        self.folders_first = folders_first;
    }

    pub fn set_has_focus(&mut self, has_focus: bool) {
        self.has_focus = has_focus;
    }

    pub fn has_focus(&self) -> bool {
        self.has_focus
    }

    pub fn set_show_scrollbar(&mut self, show: bool) {
        self.show_scrollbar = show;
    }

    /// See [`DataTable::min_total_width`]; forwarded to the flattened
    /// table's own field of the same name.
    pub fn set_min_total_width(&mut self, min_total_width: Option<f32>) {
        self.min_total_width = min_total_width;
    }

    /// See [`DataTable::h_scroll`]; forwarded to the flattened table's
    /// own field of the same name.
    pub fn set_h_scroll(&mut self, h_scroll: f32) {
        self.h_scroll = h_scroll;
    }

    pub fn set_bordered(&mut self, bordered: bool) {
        self.bordered = bordered;
    }

    /// Mark `roots` as the loaded slice `[start, start + roots.len())` of
    /// `total` real top-level nodes, or `None` to mean `roots` already is
    /// the whole collection — see the module doc's *Row windowing*
    /// section. A changed window re-arms [`Self::rows_requested`]'s own
    /// repeat suppression.
    pub fn set_items_window(&mut self, window: Option<ItemsWindow>) {
        self.items_window = window;
    }

    /// The `(start, count)` of top-level nodes the host should load next
    /// through [`Self::set_nodes`], or `None` while [`Self::items_window`]
    /// is unset or the loaded slice already covers the visible range —
    /// what [`TreeTableModel::data_requested`] answers a
    /// [`crate::UiEvent::RowsRequested`] with, and what a host driving
    /// this controller directly polls after every [`Self::handle`]/
    /// navigation call. See [`crate::behaviour::row_window`].
    pub fn rows_requested(&mut self, viewport_rows: usize) -> Option<(usize, usize)> {
        let window = self.items_window?;
        let loaded_len = self.flatten_rows().len();
        let scroll = self.scroll_offset();
        self.rows_requested
            .request(self.id, window, loaded_len, scroll, viewport_rows)
            .map(|event| match event {
                UiEvent::RowsRequested { start, count, .. } => (start, count),
                _ => unreachable!("RowsRequestLatch::request only ever returns RowsRequested"),
            })
    }

    /// Every expanded, windowed branch — `(id, children_window, loaded
    /// child count)` — [`Self::children_window_requested`] checks, found
    /// by walking only as deep as each branch's own
    /// [`TreeTableNodeData::children_window`]: a windowed branch's own
    /// (necessarily small) loaded slice is never searched for a nested
    /// windowed branch of its own, so this costs no more than the number
    /// of expanded branches, never the number of loaded rows.
    fn collect_windowed_branches<'a>(
        nodes: &'a [TreeTableNodeData],
        expanded: &HashSet<NodeId>,
        out: &mut Vec<(&'a NodeId, ItemsWindow, usize)>,
    ) {
        for node in nodes {
            if !node.has_children || !expanded.contains(&node.id) {
                continue;
            }
            if let Some(window) = node.children_window {
                let loaded_len = node.children.as_ref().map_or(0, Vec::len);
                out.push((&node.id, window, loaded_len));
                continue;
            }
            if let Some(children) = &node.children {
                Self::collect_windowed_branches(children, expanded, out);
            }
        }
    }

    /// The `(id, start, count)` of an expanded, windowed branch's own
    /// children ([`TreeTableNodeData::children_window`]) the host should
    /// load next through [`Self::set_children`]/[`Self::set_children_window`],
    /// or `None` while no expanded branch is windowed or every windowed
    /// branch's loaded slice already covers the visible range around it
    /// — the per-branch counterpart of [`Self::rows_requested`], what
    /// [`TreeTableModel::data_requested`] answers a
    /// [`TreeTableModelEvent::ChildrenWindowRequested`] with. See the
    /// module doc's *Row windowing* section.
    pub fn children_window_requested(
        &mut self,
        viewport_rows: usize,
    ) -> Option<(NodeId, usize, usize)> {
        let mut windowed = Vec::new();
        Self::collect_windowed_branches(&self.roots, &self.expanded, &mut windowed);
        if windowed.is_empty() {
            return None;
        }
        let windowed: Vec<(NodeId, ItemsWindow, usize)> = windowed
            .into_iter()
            .map(|(id, window, loaded_len)| (id.clone(), window, loaded_len))
            .collect();
        let rows = self.flatten_rows();
        let scroll = self.scroll_offset();
        let visible = rows.get(scroll..).unwrap_or(&[]);
        let visible = &visible[..visible.len().min(viewport_rows)];
        for (id, window, loaded_len) in windowed {
            // The branch's first visible child row (loaded or a window
            // placeholder) is the absolute child position its visible
            // range starts at; a branch with no child row on screen asks
            // for nothing.
            let Some(first) = visible.iter().find_map(|r| match &r.window_slot {
                Some((branch, index)) if *branch == id => Some(*index),
                _ => None,
            }) else {
                continue;
            };
            let latch = self.window_requests.entry(id.clone()).or_default();
            if let Some(UiEvent::RowsRequested { start, count, .. }) =
                latch.request(self.id, window, loaded_len, first, viewport_rows)
            {
                return Some((id, start, count));
            }
        }
        None
    }

    // ── State accessors ───────────────────────────────────────────────

    pub fn selected_id(&self) -> Option<&NodeId> {
        self.selected_id.as_ref()
    }

    pub fn set_selected_id(&mut self, id: Option<NodeId>) {
        self.selected_id = id;
    }

    /// The multi-selection [`Self::flatten`] paints alongside
    /// `selected_id`, usually the last
    /// [`TreeTableControllerEvent::SelectionSet`]'s `ids`.
    pub fn selected_ids(&self) -> &[NodeId] {
        &self.selected_ids
    }

    pub fn set_selected_ids(&mut self, ids: Vec<NodeId>) {
        self.selected_ids = ids;
    }

    /// [`Self::selected_ids`] resolved to the flattened row positions a
    /// row-addressed hit (a click, or a binding resolving a drag gesture's
    /// source indices) counts by — the row-positional counterpart of the
    /// id-keyed [`Self::selected_ids`], kept in sync with it on every
    /// click/key path through the private `apply`, which mirrors the
    /// wrapped [`TreeTable`]'s own [`DataTableState`] selection back into
    /// `selected_ids` and vice versa. A binding resolving a drag gesture's
    /// source indices reads this to widen a press on an already-selected
    /// row to the whole multi-selection, the same as
    /// [`crate::primitives::list::ListViewState`]/
    /// [`crate::primitives::tree::TreeViewState`] already let it.
    ///
    /// [`DataTableState`]: crate::primitives::data_table::DataTableState
    pub fn selected_rows(&self) -> &[usize] {
        &self.state.table.selection.selected
    }

    pub fn selection_mode(&self) -> SelectionMode {
        self.selection_mode
    }

    /// [`SelectionMode::Multi`] lets Ctrl/Cmd and Shift clicks, Shift+arrow
    /// keys, Ctrl/Cmd+A and Ctrl+Space/Insert grow [`Self::selected_ids`],
    /// reported as [`TreeTableControllerEvent::SelectionSet`]. Default
    /// `Single`.
    pub fn set_selection_mode(&mut self, mode: SelectionMode) {
        self.selection_mode = mode;
    }

    /// Tint every other body row ("zebra striping").
    pub fn set_striped(&mut self, striped: bool) {
        self.striped = striped;
    }

    /// Horizontal padding inside every header and body cell, with
    /// [`DataTable::cell_padding_x`]'s semantics: pixels on GTK/macOS/Win,
    /// whole terminal cells on TUI, applied on both sides of a cell's
    /// content so a right-aligned column keeps a gap before the next one.
    /// `None` (the default) keeps text flush with the column edge.
    pub fn set_cell_padding_x(&mut self, cell_padding_x: Option<f32>) {
        self.cell_padding_x = cell_padding_x;
    }

    pub fn is_expanded(&self, id: &NodeId) -> bool {
        self.expanded.contains(id)
    }

    pub fn scroll_offset(&self) -> usize {
        self.state.nav.scroll_offset()
    }

    pub fn set_scroll_offset(&mut self, offset: usize) {
        self.state.nav.set_scroll_offset(offset);
    }

    pub fn node(&self, id: &NodeId) -> Option<&TreeTableNodeData> {
        TreeTableNodeData::find(&self.roots, id)
    }

    // ── Flatten + render ──────────────────────────────────────────────

    /// Flatten the current model (honoring the expanded set and the
    /// not-yet-loaded placeholder) into a [`TreeTable`] — what
    /// [`Self::render`] paints, and what a caller doing its own
    /// hit-testing (rather than going through [`Self::handle`]) should
    /// resolve clicks against via the table's own laid-out layout.
    ///
    /// `columns` is taken by value each call rather than stored (a host
    /// typically recomputes it from the current viewport width, e.g. to
    /// drop trailing columns on a narrow rect — see
    /// [`crate::primitives::tree_table::TreeTable::layout`]'s own
    /// `min_tree_col_width` rule), so this never goes stale the way a
    /// `set_columns` cached on the controller would across a resize that
    /// doesn't otherwise touch the model.
    pub fn flatten(&self, columns: Vec<Column>) -> TreeTable {
        self.flatten_with(
            &self.roots,
            self.selected_id.as_ref(),
            &self.selected_ids,
            columns,
        )
    }

    /// [`Self::flatten`] for `roots`, `selected` and `selected_ids` in
    /// place of the stored model and selection, keeping this controller's
    /// expanded set, sort indicator, scroll position and flags.
    fn flatten_with(
        &self,
        roots: &[TreeTableNodeData],
        selected: Option<&NodeId>,
        selected_ids: &[NodeId],
        columns: Vec<Column>,
    ) -> TreeTable {
        let rows = self.flatten_rows_of(roots);
        let selected_idx = selected.and_then(|id| rows.iter().position(|r| &r.id == id));
        let selected_indices: Vec<usize> = selected_ids
            .iter()
            .filter_map(|id| rows.iter().position(|r| &r.id == id))
            .collect();
        let mut table_rows = Vec::with_capacity(rows.len());
        let mut tree = Vec::with_capacity(rows.len());
        for row in &rows {
            table_rows.push(DataRow {
                cells: row.cells.clone(),
                decoration: if row.loading {
                    Decoration::Muted
                } else {
                    Decoration::Normal
                },
            });
            let mut node = TreeTableNode::new(row.path.clone(), row.indent);
            if let Some(expanded) = row.is_expanded {
                node = node.with_expanded(expanded);
            }
            if let Some(icon) = &row.icon {
                node = node.with_icon(icon.clone());
            }
            if row.children_pending {
                node = node.with_children_pending();
            }
            if row.loading {
                node = node.as_placeholder();
            }
            tree.push(node);
        }
        TreeTable {
            vim_keys: self.vim_keys,
            table: DataTable {
                selection_mode: self.selection_mode,
                selected_indices,
                id: self.id,
                columns,
                rows: table_rows,
                selected_idx,
                scroll_offset: self.state.nav.scroll_offset(),
                items_window: None,
                scroll_px: None,
                sort: self.sort.map(|(col, ascending)| {
                    (
                        col,
                        if ascending {
                            SortDirection::Ascending
                        } else {
                            SortDirection::Descending
                        },
                    )
                }),
                has_focus: self.has_focus,
                show_scrollbar: self.show_scrollbar,
                min_total_width: self.min_total_width,
                h_scroll: self.h_scroll,
                column_overrides: Vec::new(),
                footer: None,
                bordered: self.bordered,
                striped: self.striped,
                glyphs: None,
                row_height: None,
                cell_padding_x: self.cell_padding_x,
                editing: None,
            },
            tree,
        }
    }

    pub fn render(&self, backend: &mut dyn Backend, rect: Rect, columns: Vec<Column>) {
        let table = self.flatten(columns);
        backend.draw_dyn(rect, &table, &());
    }

    // ── Handle ────────────────────────────────────────────────────────

    /// Drive the widget with a backend-neutral [`UiEvent`] against the
    /// layout [`Self::render`] paints at `rect`, and apply what it reports
    /// to the model.
    pub fn handle(
        &mut self,
        event: &UiEvent,
        backend: &mut dyn Backend,
        rect: Rect,
        columns: Vec<Column>,
    ) -> TreeTableControllerEvent {
        if let UiEvent::MouseDown { position, .. } | UiEvent::DoubleClick { position, .. } = event {
            if !rect.contains(*position) {
                return TreeTableControllerEvent::Ignored;
            }
        }
        let table = self.flatten(columns);
        let layout = backend.layout_primitive(rect, &table);
        let routed = match event {
            // The widget scrolls by whole rows; the backend converts its
            // native wheel delta.
            UiEvent::Scroll {
                delta, position, ..
            } => RoutedEvent::Wheel {
                dx: 0.0,
                dy: backend.wheel_delta_rows(delta.y, layout.layout.table.row_height),
                local: crate::Point::new(position.x - rect.x, position.y - rect.y),
                mods: crate::Modifiers::default(),
            },
            _ => {
                let subs = Interactive::sub_regions(&table, &layout);
                match widget_host::routed_event(event, rect, &subs) {
                    Some(routed) => routed,
                    None => return TreeTableControllerEvent::Ignored,
                }
            }
        };
        let units = crate::backend::primitive_layout_ctx(backend).units();
        let (outcome, _) = widget_host::with_cx(table.table.id, units, |cx| {
            self.handle_routed(&table, &routed, &layout, cx)
        });
        outcome
    }

    /// Drive `table` — this model flattened, laid out as `layout` — with
    /// one routed event against `cx`, and apply what it reports to the
    /// model. Focus, pointer-capture and cursor requests go to `cx`; the
    /// table's own events are translated into the one event this
    /// controller reports.
    fn handle_routed(
        &mut self,
        table: &TreeTable,
        routed: &RoutedEvent,
        layout: &TreeTablePrimitiveLayout,
        cx: &mut EventCx,
    ) -> TreeTableControllerEvent {
        // The controller claims the tree's navigation keys only; the
        // wrapped table's type-to-jump and select-all keys stay the app's
        // shortcuts.
        if let RoutedEvent::Key(key) = routed {
            if !TreeNavCore::claims_key(key, table.vim_keys) {
                return TreeTableControllerEvent::Ignored;
            }
        }
        let scroll_before = self.scroll_offset();
        let mut host = ChildHost::same(cx).collecting();
        let handled = {
            let mut table_cx = EventCx::new(table.table.id, &mut host);
            Interactive::handle(table, &mut self.state, routed, layout, &mut table_cx)
        };
        let emitted = host.take_collected();
        let pressed = matches!(
            routed,
            RoutedEvent::Pointer {
                kind: PointerKind::Down(_),
                ..
            }
        );
        let rows = self.flatten_rows();
        let mut outcome = match handled {
            Handled::Event(ev) => self.apply(ev, &rows, pressed),
            Handled::Consumed => TreeTableControllerEvent::Consumed,
            Handled::Ignored => TreeTableControllerEvent::Ignored,
        };
        for emitted in emitted {
            if let UiEvent::TreeTable(_, ev) = emitted {
                let applied = self.apply(ev, &rows, pressed);
                if matches!(
                    outcome,
                    TreeTableControllerEvent::Consumed | TreeTableControllerEvent::Ignored
                ) {
                    outcome = applied;
                }
            }
        }
        if let RoutedEvent::Key(key) = routed {
            let unmoved = matches!(
                outcome,
                TreeTableControllerEvent::Consumed | TreeTableControllerEvent::Ignored
            ) && self.scroll_offset() == scroll_before;
            if unmoved {
                let viewport_rows = layout.layout.table.visible_rows;
                if let Some(scrolled) = self.scroll_into_window_pad(key, viewport_rows) {
                    outcome = scrolled;
                }
            }
        }
        outcome
    }

    /// A Up/Down/Page Up/Page Down that found no loaded row to move the
    /// selection to because a windowed branch's placeholder pad is next
    /// to the cursor: scroll the viewport into the pad by the move's
    /// step instead, so the unloaded children there come into view and
    /// [`Self::children_window_requested`] asks for them. Once they load,
    /// the next move selects them. `None` for any other key, or when the
    /// row next to the cursor in the move's direction is not a window
    /// placeholder.
    fn scroll_into_window_pad(
        &mut self,
        key: &crate::interactive::KeyEvent,
        viewport_rows: usize,
    ) -> Option<TreeTableControllerEvent> {
        let no_accel = !(key.modifiers.ctrl || key.modifiers.alt || key.modifiers.cmd);
        let vim = no_accel && self.vim_keys;
        let nav = NavKey::from_key(key).or(match key.key {
            crate::event::Key::Char('j') if vim => Some(NavKey::Down),
            crate::event::Key::Char('k') if vim => Some(NavKey::Up),
            _ => None,
        })?;
        let viewport_rows = viewport_rows.max(1);
        let page = (viewport_rows - 1).max(1);
        let (forward, step) = match nav {
            NavKey::Down => (true, 1),
            NavKey::Up => (false, 1),
            NavKey::PageDown(_) => (true, page),
            NavKey::PageUp(_) => (false, page),
            _ => return None,
        };
        let rows = self.flatten_rows();
        let cursor = self.current_idx(&rows)?;
        let next = if forward {
            cursor.checked_add(1)
        } else {
            cursor.checked_sub(1)
        }?;
        if !rows
            .get(next)
            .is_some_and(|r| r.loading && r.window_slot.is_some())
        {
            return None;
        }
        let scroll = self.scroll_offset();
        let target = if forward {
            scroll
                .saturating_add(step)
                .min(rows.len().saturating_sub(viewport_rows))
        } else {
            scroll.saturating_sub(step)
        };
        if target == scroll {
            return None;
        }
        self.set_scroll_offset(target);
        Some(TreeTableControllerEvent::ScrollChanged {
            scroll_offset: target,
        })
    }

    /// Apply one event the widget reported to the model, as the event
    /// this controller reports for it. `pressed` marks an event a pointer
    /// press produced: a chevron press also selects its row.
    fn apply(
        &mut self,
        event: TreeTableEvent,
        rows: &[FlatRow],
        pressed: bool,
    ) -> TreeTableControllerEvent {
        let id_at = |idx: usize| rows.get(idx).filter(|r| !r.loading).map(|r| r.id.clone());
        match event {
            TreeTableEvent::RowSelected { idx, .. } => match id_at(idx) {
                Some(id) => {
                    self.selected_id = Some(id.clone());
                    self.selected_ids = vec![id.clone()];
                    TreeTableControllerEvent::RowSelected { id }
                }
                None => TreeTableControllerEvent::Consumed,
            },
            TreeTableEvent::RowActivated { idx, .. }
            | TreeTableEvent::RowDoubleClicked { idx, .. } => match id_at(idx) {
                Some(id) => {
                    self.selected_id = Some(id.clone());
                    self.selected_ids = vec![id.clone()];
                    TreeTableControllerEvent::RowActivated { id }
                }
                None => TreeTableControllerEvent::Consumed,
            },
            TreeTableEvent::ToggleExpanded { path, expand } => {
                let Some(id) = Self::id_for_path(rows, &path) else {
                    return TreeTableControllerEvent::Ignored;
                };
                if pressed {
                    self.selected_id = Some(id.clone());
                    self.selected_ids = vec![id.clone()];
                }
                self.set_expanded(id, expand)
            }
            TreeTableEvent::SortChanged { col, ascending } => {
                self.sort_by(col, ascending);
                TreeTableControllerEvent::SortChanged { col, ascending }
            }
            // The wrapped `TreeTable`/`DataTable` only ever reports
            // `ScrollChanged` for a real move (see
            // `TreeTable::scroll_outcome`/`DataTable::scroll_to`) and has
            // already written it into `self.state.nav` by the time this
            // runs, so there is nothing left to compare here.
            TreeTableEvent::ScrollChanged { scroll_offset } => {
                TreeTableControllerEvent::ScrollChanged { scroll_offset }
            }
            TreeTableEvent::SelectionSet { indices, .. } => {
                let ids: Vec<NodeId> = indices.into_iter().filter_map(id_at).collect();
                self.selected_ids = ids.clone();
                TreeTableControllerEvent::SelectionSet { ids }
            }
            // `set_expanded` already answers a lazy expand with its own
            // once-per-node request.
            TreeTableEvent::ChildrenRequested { .. } | TreeTableEvent::Scroll { .. } => {
                TreeTableControllerEvent::Consumed
            }
            TreeTableEvent::ColumnResized { col, overrides } => {
                TreeTableControllerEvent::ColumnResized { col, overrides }
            }
            TreeTableEvent::ContextMenuRequested {
                idx, col, position, ..
            } => match id_at(idx) {
                Some(id) => TreeTableControllerEvent::ContextMenuRequested { id, col, position },
                None => TreeTableControllerEvent::Consumed,
            },
            TreeTableEvent::HeaderContextMenuRequested { col, position } => {
                TreeTableControllerEvent::HeaderContextMenuRequested { col, position }
            }
            TreeTableEvent::RowClicked { .. } => TreeTableControllerEvent::Ignored,
            TreeTableEvent::KeyPressed { .. } => TreeTableControllerEvent::Ignored,
        }
    }

    // ── Navigation primitives ─────────────────────────────────────────

    /// Move the selection by `delta` rows, reporting
    /// [`TreeTableControllerEvent::SelectionSet`] instead of
    /// [`TreeTableControllerEvent::RowSelected`] when `extend`
    /// (`Shift`+arrow, in [`Self::selection_mode`]'s `Multi`) grows the
    /// multi-selection by range from [`Self::current_idx`] rather than
    /// replacing it — mirrors
    /// [`crate::primitives::data_table::DataTable::move_cursor`], the
    /// pattern [`crate::primitives::tree_table::TreeTable`]'s own keyboard
    /// handling (driven through [`Self::handle`]) already follows.
    pub fn move_selection_by(
        &mut self,
        delta: isize,
        viewport_rows: usize,
        extend: bool,
    ) -> TreeTableControllerEvent {
        let rows = self.navigable_rows();
        self.sync_selection_core(&rows);
        self.sync_nav_selection(&rows);
        let outcome = self
            .state
            .nav
            .move_selection_by(&rows, delta, viewport_rows);
        self.apply_nav_outcome(&rows, outcome, extend)
    }

    /// [`Self::move_selection_by`]'s `Home`/`End` counterpart, with the
    /// same `extend` behaviour.
    pub fn move_selection_to_edge(
        &mut self,
        edge: Edge,
        viewport_rows: usize,
        extend: bool,
    ) -> TreeTableControllerEvent {
        let rows = self.navigable_rows();
        self.sync_selection_core(&rows);
        self.sync_nav_selection(&rows);
        let outcome = self
            .state
            .nav
            .move_selection_to_edge(&rows, edge, viewport_rows);
        self.apply_nav_outcome(&rows, outcome, extend)
    }

    /// Resolve a [`TreeNavCore`] move outcome into the event this
    /// controller reports. A plain move that didn't change the cursor
    /// (already at an edge) still collapses an active multi-selection
    /// onto it instead of reporting nothing — the same collapse a move
    /// that did change the cursor already reports through
    /// [`Self::select_idx`].
    fn apply_nav_outcome(
        &mut self,
        rows: &[FlatRow],
        outcome: NavOutcome,
        extend: bool,
    ) -> TreeTableControllerEvent {
        match outcome {
            NavOutcome::Empty => TreeTableControllerEvent::Ignored,
            NavOutcome::Unchanged => {
                if !extend && self.state.table.selection.selected.len() > 1 {
                    if let Some(idx) = self.current_idx(rows) {
                        return self.select_idx(rows, idx, extend);
                    }
                }
                TreeTableControllerEvent::Consumed
            }
            NavOutcome::Selected(path) => match rows.iter().position(|r| r.path == path) {
                Some(idx) => self.select_idx(rows, idx, extend),
                None => TreeTableControllerEvent::Ignored,
            },
        }
    }

    pub fn activate_selection(&self) -> TreeTableControllerEvent {
        match &self.selected_id {
            Some(id) => TreeTableControllerEvent::RowActivated { id: id.clone() },
            None => TreeTableControllerEvent::Ignored,
        }
    }

    /// Toggle expand/collapse on the currently selected row — the Space
    /// handler. [`TreeTableControllerEvent::Ignored`] when nothing is
    /// selected or the selection is a leaf.
    pub fn toggle_expand_selected(&mut self) -> TreeTableControllerEvent {
        let rows = self.navigable_rows();
        self.sync_nav_selection(&rows);
        let Some(path) = self.state.nav.toggle_expand(&rows) else {
            return TreeTableControllerEvent::Ignored;
        };
        let Some(id) = Self::id_for_path(&rows, &path) else {
            return TreeTableControllerEvent::Ignored;
        };
        let expand = !self.expanded.contains(&id);
        self.set_expanded(id, expand)
    }

    /// Left/Right: collapse-or-select-parent / expand-or-select-first-child,
    /// via [`crate::behaviour::nav::TreeNavCore::horizontal_nav`] —
    /// the same rule [`crate::TreeTableLayout::chevron_toggle`]'s
    /// Left/Right counterpart documents, applied against this
    /// controller's own id-keyed model instead of re-derived.
    pub fn handle_horizontal(&mut self, dir: HorizontalDir) -> TreeTableControllerEvent {
        let rows = self.navigable_rows();
        self.sync_nav_selection(&rows);
        match self.state.nav.horizontal_nav(&rows, dir) {
            HorizontalNav::Collapse(path) => match Self::id_for_path(&rows, &path) {
                Some(id) => self.set_expanded(id, false),
                None => TreeTableControllerEvent::Ignored,
            },
            HorizontalNav::Expand(path) => match Self::id_for_path(&rows, &path) {
                Some(id) => self.set_expanded(id, true),
                None => TreeTableControllerEvent::Ignored,
            },
            HorizontalNav::SelectParent(path) | HorizontalNav::SelectFirstChild(path) => {
                self.select_path(&rows, &path)
            }
            HorizontalNav::None => TreeTableControllerEvent::Ignored,
        }
    }

    pub fn scroll_to_visible(&mut self, row: usize, viewport_rows: usize) {
        self.state.nav.scroll_to_visible(row, viewport_rows);
    }

    pub fn page_scroll(&mut self, delta: isize, viewport_rows: usize) {
        let total = self.flatten_rows().len();
        self.state.nav.page_scroll(delta, total, viewport_rows);
    }

    // ── Sort ──────────────────────────────────────────────────────────

    /// An app's own header-click resolution: toggles
    /// ascending/descending on a repeat click of the same column (else
    /// starts ascending on a new one), then sorts every loaded level's
    /// children by that column's cell text — case-sensitive
    /// lexicographic, [`Self::set_folders_first`]-aware — recursively, so
    /// the hierarchy survives. A host wanting a different comparator
    /// (numeric, locale-aware, …) reacts to the returned
    /// [`TreeTableControllerEvent::SortChanged`] with its own
    /// [`Self::set_nodes`]/[`Self::set_children`] call, re-ordering
    /// children however it likes — this method's own reorder is simply
    /// overwritten by that follow-up.
    pub fn header_clicked(&mut self, col: usize) -> TreeTableControllerEvent {
        let ascending = match self.sort {
            Some((c, ascending)) if c == col => !ascending,
            _ => true,
        };
        self.sort_by(col, ascending);
        TreeTableControllerEvent::SortChanged { col, ascending }
    }

    /// Sort every loaded level's children by `col`'s cell text.
    fn sort_by(&mut self, col: usize, ascending: bool) {
        self.sort = Some((col, ascending));
        Self::sort_level(&mut self.roots, col, ascending, self.folders_first);
    }

    fn sort_level(
        nodes: &mut [TreeTableNodeData],
        col: usize,
        ascending: bool,
        folders_first: bool,
    ) {
        nodes.sort_by(|a, b| {
            if folders_first {
                match (a.has_children, b.has_children) {
                    (true, false) => return Ordering::Less,
                    (false, true) => return Ordering::Greater,
                    _ => {}
                }
            }
            let at = cell_text(a.cells.get(col));
            let bt = cell_text(b.cells.get(col));
            if ascending {
                at.cmp(&bt)
            } else {
                bt.cmp(&at)
            }
        });
        for node in nodes.iter_mut() {
            if let Some(children) = node.children.as_mut() {
                Self::sort_level(children, col, ascending, folders_first);
            }
        }
    }

    // ── Lazy loading / expand-collapse ────────────────────────────────

    /// Expand or collapse `id` directly — what [`Self::handle`]'s own
    /// chevron-click/Left/Right/Space dispatch calls internally, exposed
    /// for a host that wants to drive expand state programmatically (e.g.
    /// restoring a persisted expanded set, or "expand all"). Returns
    /// [`TreeTableControllerEvent::ChildrenRequested`] exactly once per
    /// not-yet-loaded lazy branch — see the module doc's *Lazy loading*
    /// section.
    pub fn set_expanded(&mut self, id: NodeId, expand: bool) -> TreeTableControllerEvent {
        if expand {
            self.expanded.insert(id.clone());
            let needs_children = self
                .node(&id)
                .map(|n| n.has_children && n.children.is_none())
                .unwrap_or(false);
            if needs_children {
                if self.requested.insert(id.clone()) {
                    return TreeTableControllerEvent::ChildrenRequested { id };
                }
                // Already requested and still unanswered — a repeat
                // expand attempt is a no-op, not a second request.
                return TreeTableControllerEvent::Consumed;
            }
        } else {
            self.expanded.remove(&id);
        }
        TreeTableControllerEvent::ToggleExpand { id, expand }
    }

    /// A node in [`Self::expanded`] whose children haven't loaded and
    /// haven't been requested yet — the gap between a node the app
    /// expanded through its own `expanded` field (adopted straight into
    /// [`Self::expanded`] by [`TreeTableModelState::sync`], bypassing
    /// [`Self::set_expanded`]'s own request bookkeeping) and the chevron
    /// click/key path, which always goes through [`Self::set_expanded`]
    /// and requests as it expands. [`TreeTableModel::data_requested`]
    /// closes it by calling [`Self::set_expanded`] on the id this
    /// returns, the same as a real toggle would.
    fn pending_lazy_expansion(&self) -> Option<NodeId> {
        self.expanded
            .iter()
            .find(|id| {
                !self.requested.contains(*id)
                    && self
                        .node(id)
                        .map(|n| n.has_children && n.children.is_none())
                        .unwrap_or(false)
            })
            .cloned()
    }

    // ── Internal: id/path translation, flatten, hit dispatch ─────────

    /// Adopt [`Self::selected_ids`] into `self.state.table.selection`
    /// before resolving a keyboard move — the id-based counterpart of
    /// [`crate::primitives::tree_table::TreeTable::handle_key`]'s
    /// `SelectionCore::sync_painted` call. An app that changes the
    /// selection (or the rows themselves) between two keyboard moves must
    /// win over a stale `selection`/`anchor`/keyboard cursor left over
    /// from the previous move, not the other way around. A no-op when
    /// the painted set hasn't changed since the last call, so an app
    /// that leaves `selected_ids` alone (or simply echoes
    /// [`Self::current_idx`]'s own last report back) never resets an
    /// in-progress gesture. Resets the anchor and the keyboard cursor
    /// when the adopted set no longer contains them.
    fn sync_selection_core(&mut self, rows: &[FlatRow]) {
        let painted: Vec<usize> = self
            .selected_ids
            .iter()
            .filter_map(|id| rows.iter().position(|r| &r.id == id))
            .collect();
        if self.state.table.selection.painted == painted {
            return;
        }
        self.state.table.selection.sync_painted(&painted);
        let anchor_stale = self
            .state
            .table
            .selection
            .anchor
            .is_some_and(|a| !self.state.table.selection.selected.contains(&a));
        if anchor_stale {
            self.state.table.selection.anchor = None;
        }
        let cursor_stale = self
            .state
            .table
            .cursor
            .is_some_and(|c| !self.state.table.selection.selected.contains(&c));
        if cursor_stale {
            self.state.table.cursor = None;
        }
    }

    /// Point [`TreeNavCore`]'s own selection at [`Self::current_idx`]'s
    /// row — `None` if it doesn't resolve there (the node was removed, or
    /// nothing is selected yet).
    fn sync_nav_selection(&mut self, rows: &[FlatRow]) {
        let path = self
            .current_idx(rows)
            .and_then(|idx| rows.get(idx))
            .map(|r| r.path.clone());
        self.state.nav.set_selected_path(path);
    }

    /// The keyboard cursor row before a move, mirroring
    /// [`crate::primitives::tree_table::TreeTable`]'s own cursor
    /// resolution (shared [`TreeTableState`]): the last row a keyboard
    /// move or a click forwarded through [`Self::handle`] landed on
    /// ([`crate::primitives::data_table::DataTableState::cursor`]) while
    /// it is still part of the live multi-selection, else wherever
    /// `self.selected_id` currently lands in `rows`.
    fn current_idx(&self, rows: &[FlatRow]) -> Option<usize> {
        let selected = self
            .selected_id
            .as_ref()
            .and_then(|id| rows.iter().position(|r| &r.id == id));
        let in_set = selected.is_some_and(|idx| self.state.table.selection.selected.contains(&idx));
        match self.state.table.cursor {
            Some(cursor) if in_set && cursor < rows.len() => Some(cursor),
            _ => selected,
        }
    }

    fn select_path(&mut self, rows: &[FlatRow], path: &TreePath) -> TreeTableControllerEvent {
        match rows.iter().position(|r| &r.path == path) {
            Some(idx) => self.select_idx(rows, idx, false),
            None => TreeTableControllerEvent::Ignored,
        }
    }

    /// Select row `idx` of `rows`, reported by [`NodeId`] rather than
    /// index — extending the multi-selection by range from
    /// [`Self::current_idx`] instead of replacing it when `extend` (in
    /// [`Self::selection_mode`]'s `Multi`, and only outside a row window,
    /// whose selection set could span the whole collection).
    fn select_idx(
        &mut self,
        rows: &[FlatRow],
        idx: usize,
        extend: bool,
    ) -> TreeTableControllerEvent {
        let Some(id) = rows.get(idx).map(|r| r.id.clone()) else {
            return TreeTableControllerEvent::Ignored;
        };
        let current = self.current_idx(rows);
        self.state.table.cursor = Some(idx);
        if extend && self.selection_mode == SelectionMode::Multi && self.items_window.is_none() {
            let indices =
                self.state
                    .table
                    .selection
                    .on_gesture(current, idx, SelectionGesture::Range);
            let ids: Vec<NodeId> = indices
                .iter()
                .filter_map(|&i| rows.get(i).map(|r| r.id.clone()))
                .collect();
            self.selected_ids = ids.clone();
            return TreeTableControllerEvent::SelectionSet { ids };
        }
        self.state
            .table
            .selection
            .on_gesture(Some(idx), idx, SelectionGesture::Replace);
        self.selected_id = Some(id.clone());
        self.selected_ids = vec![id.clone()];
        TreeTableControllerEvent::RowSelected { id }
    }

    fn id_for_path(rows: &[FlatRow], path: &TreePath) -> Option<NodeId> {
        rows.iter().find(|r| &r.path == path).map(|r| r.id.clone())
    }

    fn flatten_rows(&self) -> Vec<FlatRow> {
        self.flatten_rows_of(&self.roots)
    }

    fn flatten_rows_of(&self, roots: &[TreeTableNodeData]) -> Vec<FlatRow> {
        let mut out = Vec::new();
        Self::flatten_into(roots, 0, &[], None, &self.expanded, &mut out);
        out
    }

    /// `nodes`' own flattened rows. `window` is `(branch, start)` when
    /// `nodes` is a windowed branch's loaded slice
    /// ([`TreeTableNodeData::children_window`]): each row then carries
    /// its real position `start + i` among the branch's whole (possibly
    /// far larger) child collection, in its [`TreePath`] and its
    /// [`FlatRow::window_slot`], rather than its position within just the
    /// loaded slice.
    ///
    /// [`TreePath`] segments are `u16`, so a position past `u16::MAX`
    /// cannot be addressed exactly; [`path_segment`] saturates at
    /// `u16::MAX` instead of overflowing (a panic in an overflow-checked
    /// build) or silently wrapping, so paths past that point clamp
    /// together rather than colliding with an unrelated low sibling or
    /// crashing the app.
    fn flatten_into(
        nodes: &[TreeTableNodeData],
        indent: u16,
        prefix: &[u16],
        window: Option<(&NodeId, usize)>,
        expanded: &HashSet<NodeId>,
        out: &mut Vec<FlatRow>,
    ) {
        for (i, node) in nodes.iter().enumerate() {
            let index = window.map_or(i, |(_, start)| start.saturating_add(i));
            let mut path = prefix.to_vec();
            path.push(path_segment(index));
            let is_expanded = node.has_children.then(|| expanded.contains(&node.id));
            out.push(FlatRow {
                id: node.id.clone(),
                path: path.clone(),
                indent,
                is_expanded,
                icon: node.icon.clone(),
                cells: node.cells.clone(),
                loading: false,
                children_pending: node.has_children && node.children.is_none(),
                window_slot: window.map(|(branch, _)| (branch.clone(), index)),
            });
            if node.has_children && expanded.contains(&node.id) {
                match (&node.children, node.children_window) {
                    (Some(children), None) => {
                        Self::flatten_into(children, indent + 1, &path, None, expanded, out)
                    }
                    // A windowed branch flattens its loaded slice between
                    // at most `WINDOW_PAD_ROWS` placeholders on each side,
                    // never one row per child of its real total. See the
                    // module doc's *Row windowing* section.
                    (Some(children), Some(w)) => {
                        let end = w.start.saturating_add(children.len());
                        let total = w.row_count(children.len());
                        let lead = w.start.min(WINDOW_PAD_ROWS);
                        let trail = (total - end).min(WINDOW_PAD_ROWS);
                        let placeholder = |index: usize| {
                            Self::window_placeholder(&node.id, &path, indent + 1, index)
                        };
                        out.extend((w.start - lead..w.start).map(placeholder));
                        Self::flatten_into(
                            children,
                            indent + 1,
                            &path,
                            Some((&node.id, w.start)),
                            expanded,
                            out,
                        );
                        out.extend((end..end + trail).map(placeholder));
                    }
                    (None, _) => {
                        let mut loading_path = path.clone();
                        loading_path.push(0);
                        out.push(FlatRow {
                            id: format!("{}::__loading__", node.id),
                            path: loading_path,
                            indent: indent + 1,
                            is_expanded: None,
                            icon: None,
                            cells: vec![StyledText::plain("…")],
                            loading: true,
                            children_pending: false,
                            window_slot: None,
                        });
                    }
                }
            }
        }
    }

    /// The empty, non-selectable row standing in for `branch`'s unloaded
    /// child at absolute position `index`.
    fn window_placeholder(branch: &NodeId, prefix: &[u16], indent: u16, index: usize) -> FlatRow {
        let mut path = prefix.to_vec();
        path.push(path_segment(index));
        FlatRow {
            id: format!("{branch}::__window__{index}"),
            path,
            indent,
            is_expanded: None,
            icon: None,
            cells: Vec::new(),
            loading: true,
            children_pending: false,
            window_slot: Some((branch.clone(), index)),
        }
    }

    /// The scroll anchor for `rows` scrolled to `scroll`: the key of the
    /// row at the top of the viewport, or `None` when `rows` has no
    /// windowed branch (nothing a model change could shift by a moved
    /// slice) or `scroll` is past the end.
    fn scroll_anchor(rows: &[FlatRow], scroll: usize) -> Option<RowKey> {
        if !rows.iter().any(|r| r.window_slot.is_some()) {
            return None;
        }
        rows.get(scroll).map(RowKey::of)
    }

    /// Where `anchor` sits in `rows`, if it is still there.
    fn anchored_scroll(rows: &[FlatRow], anchor: &RowKey) -> Option<usize> {
        rows.iter().position(|r| &RowKey::of(r) == anchor)
    }

    /// Run `change` on the model, then scroll back to the row that was at
    /// the top of the viewport before it — so a windowed branch whose
    /// loaded slice moved keeps showing the same children rather than
    /// whatever now sits at the old row index.
    fn keeping_scroll_anchor(&mut self, change: impl FnOnce(&mut Self)) {
        let anchor = Self::scroll_anchor(&self.flatten_rows(), self.scroll_offset());
        change(self);
        if let Some(scroll) = anchor.and_then(|a| Self::anchored_scroll(&self.flatten_rows(), &a)) {
            self.set_scroll_offset(scroll);
        }
    }

    /// [`Self::flatten_rows`] with the synthetic "…" lazy-load placeholder
    /// filtered out — what every keyboard navigation entry point
    /// ([`Self::move_selection_by`], [`Self::move_selection_to_edge`],
    /// [`Self::toggle_expand_selected`], [`Self::handle_horizontal`]) feeds
    /// [`crate::behaviour::nav::TreeNavCore`], so Down/Right/Home/End
    /// skip over a pending lazy branch's placeholder row, instead of
    /// selecting or activating a row with no real [`NodeId`] behind it.
    fn navigable_rows(&self) -> Vec<FlatRow> {
        self.flatten_rows()
            .into_iter()
            .filter(|r| !r.loading)
            .collect()
    }
}

// ── The hierarchical model as a contract widget ──────────────────────

/// A child's position as a [`TreePath`] segment, saturating at
/// `u16::MAX` for a position past what a segment can hold.
fn path_segment(index: usize) -> u16 {
    u16::try_from(index).unwrap_or(u16::MAX)
}

/// `serde(default = ...)` for [`TreeTableModel`]'s flags whose default
/// is `true`.
fn default_true() -> bool {
    true
}

/// A hierarchical tree table as a contract widget — the wire kind
/// `"tree_table_controller"`.
///
/// The descriptor is content: the app sends the whole node tree every
/// frame, lazily loaded children included, in the order it wants when it
/// sorts rows itself (`sort_override`). The widget keeps what the user
/// does to that tree — which branches are expanded, the selection, the
/// scroll position and the header sort — in its [`TreeTableModelState`],
/// keyed by node id so it survives a re-sort or a refresh, and reports
/// each change as a [`TreeTableModelEvent`].
///
/// Behaviour is [`TreeTableController`]'s: the state holds one, synced
/// to the descriptor before every event, and layout, paint and routing
/// all go through the [`TreeTable`] it flattens to.
///
/// `selected_id` selects a node whenever the app changes it; between
/// changes the user's own selection stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TreeTableControllerDescriptor"))]
pub struct TreeTableModel {
    pub id: WidgetId,
    #[serde(default)]
    pub columns: Vec<Column>,
    #[serde(default)]
    pub nodes: Vec<TreeTableNodeData>,
    #[serde(default)]
    pub selected_id: Option<NodeId>,
    /// [`SelectionMode::Multi`] lets Ctrl/Cmd and Shift clicks, Shift+arrow
    /// keys, Ctrl/Cmd+A and Ctrl+Space/Insert grow a multi-selection,
    /// reported as [`TreeTableModelEvent::SelectionSet`]. Default
    /// `Single`.
    #[serde(default)]
    pub selection_mode: SelectionMode,
    /// The multi-selection to paint, whenever the app changes it; between
    /// changes the user's own selection (the last
    /// [`TreeTableModelEvent::SelectionSet`]'s `ids` echoed back) stands
    /// — the same "app wins only when it moves" rule [`Self::selected_id`]
    /// follows. Painted alongside `selected_id`; empty paints
    /// `selected_id` alone.
    #[serde(default)]
    pub selected_ids: Vec<NodeId>,
    /// Nodes expanded whenever the app changes this set; between changes
    /// the user's own expand/collapse (chevron, Left/Right/Space) stands
    /// — the same "app wins only when it moves" rule [`Self::selected_id`]
    /// follows. A lazy branch named here that the widget hasn't already
    /// requested children for fires
    /// [`TreeTableModelEvent::ChildrenRequested`] the next time the host
    /// asks [`crate::interactive::Interactive::data_requested`], the same
    /// request a chevron click on it would make.
    #[serde(default)]
    pub expanded: Vec<NodeId>,
    #[serde(default = "default_true")]
    pub has_focus: bool,
    #[serde(default = "default_true")]
    pub show_scrollbar: bool,
    /// Minimum total width for all columns, forwarded to the flattened
    /// [`DataTable::min_total_width`]. When the viewport is narrower,
    /// columns are laid out at this width and a horizontal scrollbar
    /// appears. `None` = columns squeeze to fit.
    #[serde(default)]
    pub min_total_width: Option<f32>,
    /// Horizontal scroll offset in surface-native units (pixels for GTK,
    /// cells for TUI), forwarded to the flattened [`DataTable::h_scroll`].
    /// Only meaningful when `min_total_width` causes the content to be
    /// wider than the viewport.
    #[serde(default)]
    pub h_scroll: f32,
    #[serde(default)]
    pub bordered: bool,
    /// Tint every other body row ("zebra striping"), forwarded to the
    /// flattened [`DataTable::striped`].
    #[serde(default)]
    pub striped: bool,
    /// Horizontal padding inside every header and body cell, forwarded to
    /// the flattened [`DataTable::cell_padding_x`] — pixels on
    /// GTK/macOS/Win, terminal cells on TUI (rounded to the nearest whole
    /// cell), applied on both sides of the content so a right-aligned
    /// column keeps a gap before the next column's text. `None` (the
    /// default) keeps text flush with the column edge.
    #[serde(default)]
    pub cell_padding_x: Option<f32>,
    /// Sort branches before leaves at every level when a header click
    /// sorts.
    #[serde(default)]
    pub folders_first: bool,
    /// `j`/`k` navigate alongside the arrow keys.
    #[serde(default = "default_true")]
    pub vim_keys: bool,
    /// The column sorted and its direction, painting the header's
    /// indicator — seeded whenever the app changes it, the same
    /// "app wins only when it moves" rule [`Self::selected_id`] follows;
    /// a header click still re-sorts and reports
    /// [`TreeTableModelEvent::SortChanged`] on top of it. `None` = no
    /// indicator shown yet.
    #[serde(default)]
    pub sort: Option<(usize, SortDirection)>,
    /// `nodes` already arrive in the app's own order for the current
    /// sort: a header click still toggles the sort indicator and reports
    /// [`TreeTableModelEvent::SortChanged`], but the widget does not
    /// re-order the rows itself.
    #[serde(default)]
    pub sort_override: bool,
    /// `nodes` is the loaded slice `[start, start + nodes.len())` of
    /// `total` real top-level nodes — see the module doc's *Row
    /// windowing* section. The widget asks for the window it needs next
    /// through [`crate::UiEvent::RowsRequested`]; answer it the way
    /// [`Self::expanded`]'s own doc describes a lazy node's
    /// `ChildrenRequested`, by re-rendering with that slice of `nodes`
    /// and an updated `items_window`.
    #[serde(default)]
    pub items_window: Option<crate::behaviour::row_window::ItemsWindow>,
    /// The first visible row, whenever the app changes it; between
    /// changes the user's own scroll (wheel, scrollbar, a selection move
    /// into view) stands — the same "app wins only when it moves" rule
    /// [`Self::selected_id`] follows. `None` leaves the widget's own
    /// scroll untouched, so a render that never names this field never
    /// resets it. [`TreeTableModelEvent::ScrollChanged`] reports every
    /// move.
    #[serde(default)]
    pub scroll_offset: Option<usize>,
}

/// [`Interactive::State`] for [`TreeTableModel`]: the controller holding
/// the user's expand, selection, scroll and sort state, created on the
/// first event, and the descriptor `selected_id`/`expanded`/`sort` it
/// last adopted.
#[derive(Default)]
pub struct TreeTableModelState {
    controller: Option<TreeTableController>,
    adopted_selection: Option<Option<NodeId>>,
    adopted_selected_ids: Option<Vec<NodeId>>,
    adopted_expanded: Option<HashSet<NodeId>>,
    adopted_sort: Option<Option<(usize, SortDirection)>>,
    adopted_scroll: Option<Option<usize>>,
}

impl TreeTableModelState {
    /// [`TreeTableController::selected_rows`]'s own answer, or an empty
    /// slice before the first event has created [`Self::controller`] — a
    /// binding reading this on a widget that has never handled an event
    /// (a press arming a drag gesture is itself the first event, so this
    /// only ever sees that empty case before the widget has painted at
    /// all) sees no selection rather than panicking.
    pub fn selected_rows(&self) -> &[usize] {
        self.controller
            .as_ref()
            .map(TreeTableController::selected_rows)
            .unwrap_or(&[])
    }

    /// The controller, brought up to date with `model`: its nodes (sorted
    /// by the current header sort unless the app sorts them), its flags,
    /// a changed `selected_id`/`expanded`/`sort`, and the pending child
    /// requests still unanswered.
    fn sync(&mut self, model: &TreeTableModel) -> &mut TreeTableController {
        let selection = model.selection(self).cloned();
        let selected_ids = model.selected_ids(self).to_vec();
        let adopted = Some(model.selected_id.clone());
        let adopted_ids = Some(model.selected_ids.clone());
        let expanded: HashSet<NodeId> = model.expanded.iter().cloned().collect();
        let adopt_expanded = self.adopted_expanded.as_ref() != Some(&expanded);
        let adopt_sort = self.adopted_sort.as_ref() != Some(&model.sort);
        let adopt_scroll = self.adopted_scroll.as_ref() != Some(&model.scroll_offset);
        // A scroll the app moves this sync wins; otherwise the row at the
        // top of the viewport stays there across a moved window slice.
        let anchor = match (
            &self.controller,
            adopt_scroll && model.scroll_offset.is_some(),
        ) {
            (Some(ctl), false) => {
                TreeTableController::scroll_anchor(&ctl.flatten_rows(), ctl.scroll_offset())
            }
            _ => None,
        };
        let ctl = self
            .controller
            .get_or_insert_with(|| TreeTableController::with_id(model.id));
        if adopt_sort {
            ctl.sort = model
                .sort
                .map(|(col, dir)| (col, dir == SortDirection::Ascending));
        }
        if adopt_expanded {
            ctl.expanded = expanded.clone();
        }
        if adopt_scroll {
            if let Some(offset) = model.scroll_offset {
                ctl.set_scroll_offset(offset);
            }
        }
        self.adopted_expanded = Some(expanded);
        self.adopted_sort = Some(model.sort);
        self.adopted_scroll = Some(model.scroll_offset);
        ctl.vim_keys = model.vim_keys;
        ctl.id = model.id;
        ctl.roots = model.ordered_nodes(ctl.sort);
        if let Some(scroll) =
            anchor.and_then(|a| TreeTableController::anchored_scroll(&ctl.flatten_rows(), &a))
        {
            ctl.set_scroll_offset(scroll);
        }
        ctl.selected_id = selection;
        ctl.selected_ids = selected_ids;
        ctl.selection_mode = model.selection_mode;
        ctl.folders_first = model.folders_first;
        ctl.has_focus = model.has_focus;
        ctl.show_scrollbar = model.show_scrollbar;
        ctl.min_total_width = model.min_total_width;
        ctl.h_scroll = model.h_scroll;
        ctl.bordered = model.bordered;
        ctl.striped = model.striped;
        ctl.cell_padding_x = model.cell_padding_x;
        ctl.items_window = model.items_window;
        let roots = &ctl.roots;
        ctl.requested.retain(|id| {
            TreeTableNodeData::find(roots, id)
                .is_some_and(|n| n.has_children && n.children.is_none())
        });
        ctl.window_requests.retain(|id, _| {
            TreeTableNodeData::find(roots, id).is_some_and(|n| n.children_window.is_some())
        });
        self.adopted_selection = adopted;
        self.adopted_selected_ids = adopted_ids;
        ctl
    }
}

impl TreeTableModel {
    /// `nodes` in the order the widget shows them: sorted by `sort`'s
    /// column the way a header click sorts, unless the app sorts them
    /// itself or nothing is sorted yet.
    fn ordered_nodes(&self, sort: Option<(usize, bool)>) -> Vec<TreeTableNodeData> {
        let mut nodes = self.nodes.clone();
        if let (Some((col, ascending)), false) = (sort, self.sort_override) {
            TreeTableController::sort_level(&mut nodes, col, ascending, self.folders_first);
        }
        nodes
    }

    /// The node the widget shows selected: `selected_id` when the app
    /// changed it since the widget last adopted it, else the user's own
    /// selection.
    fn selection<'a>(&'a self, state: &'a TreeTableModelState) -> Option<&'a NodeId> {
        match (&state.controller, &state.adopted_selection) {
            (Some(ctl), Some(adopted)) if *adopted == self.selected_id => ctl.selected_id.as_ref(),
            _ => self.selected_id.as_ref(),
        }
    }

    /// The multi-selection the widget shows: `selected_ids` when the app
    /// changed it since the widget last adopted it, else the user's own
    /// selection — [`Self::selection`]'s rule applied to the full set.
    fn selected_ids<'a>(&'a self, state: &'a TreeTableModelState) -> &'a [NodeId] {
        match (&state.controller, &state.adopted_selected_ids) {
            (Some(ctl), Some(adopted)) if adopted.as_slice() == self.selected_ids.as_slice() => {
                ctl.selected_ids()
            }
            _ => self.selected_ids.as_slice(),
        }
    }

    /// The flat [`TreeTable`] this model shows for `state` (no state yet:
    /// `expanded`/`sort`/`vim_keys` straight from the descriptor, nothing
    /// the widget hasn't been told about yet, scrolled to the top).
    fn flatten(&self, state: Option<&TreeTableModelState>) -> TreeTable {
        let fresh;
        let ctl = match state.and_then(|s| s.controller.as_ref()) {
            Some(ctl) => ctl,
            None => {
                let mut c = TreeTableController::with_id(self.id);
                c.expanded = self.expanded.iter().cloned().collect();
                c.sort = self
                    .sort
                    .map(|(col, dir)| (col, dir == SortDirection::Ascending));
                c.vim_keys = self.vim_keys;
                c.items_window = self.items_window;
                c.selected_ids = self.selected_ids.clone();
                c.selection_mode = self.selection_mode;
                c.striped = self.striped;
                c.cell_padding_x = self.cell_padding_x;
                c.min_total_width = self.min_total_width;
                c.h_scroll = self.h_scroll;
                if let Some(offset) = self.scroll_offset {
                    c.set_scroll_offset(offset);
                }
                fresh = c;
                &fresh
            }
        };
        let selected = match state {
            Some(state) => self.selection(state),
            None => self.selected_id.as_ref(),
        };
        let selected_ids: Vec<NodeId> = match state {
            Some(state) => self.selected_ids(state).to_vec(),
            None => self.selected_ids.clone(),
        };
        let roots = self.ordered_nodes(ctl.sort);
        let mut table = ctl.flatten_with(&roots, selected, &selected_ids, self.columns.clone());
        // Nodes the app re-rendered since the last event (a moved window
        // slice) paint scrolled to the row the stored scroll showed, the
        // offset the next event's sync adopts.
        if let Some(scroll) =
            TreeTableController::scroll_anchor(&ctl.flatten_rows(), ctl.scroll_offset()).and_then(
                |a| TreeTableController::anchored_scroll(&ctl.flatten_rows_of(&roots), &a),
            )
        {
            table.table.scroll_offset = scroll;
        }
        table.table.id = self.id;
        table.table.has_focus = self.has_focus;
        table.table.show_scrollbar = self.show_scrollbar;
        table.table.min_total_width = self.min_total_width;
        table.table.h_scroll = self.h_scroll;
        table.table.bordered = self.bordered;
        table
    }

    /// [`Self::flatten`] against this widget's stored state.
    fn flatten_stored(&self) -> TreeTable {
        crate::widget_state::with_widget_state_ref(Some(&self.id), |state| {
            self.flatten(state.and_then(|s| s.downcast_ref::<TreeTableModelState>()))
        })
    }
}

/// [`Primitive::Layout`] for [`TreeTableModel`]: the flat table the model
/// was laid out as, and that table's own layout.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeTableModelLayout {
    /// The model flattened against the widget's state at layout time.
    pub table: TreeTable,
    /// [`Self::table`]'s layout.
    pub inner: TreeTablePrimitiveLayout,
}

impl A11yPrimitive for TreeTableModel {
    fn a11y_info(&self) -> A11yInfo {
        A11yPrimitive::a11y_info(&self.flatten_stored())
    }

    fn a11y_children(&self) -> Vec<A11yChild> {
        A11yPrimitive::a11y_children(&self.flatten_stored())
    }
}

impl Primitive for TreeTableModel {
    type Layout = TreeTableModelLayout;
    type Event = TreeTableModelEvent;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// Lays out the model as flattened against the widget's stored state,
    /// which decides the rows a layout has: the expanded branches, the
    /// sort and the scroll position.
    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> Self::Layout {
        let table = self.flatten_stored();
        let inner = Primitive::layout(&table, ctx, rect);
        TreeTableModelLayout { table, inner }
    }

    fn paint(
        &self,
        layout: &Self::Layout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &PaintEnv,
    ) {
        Primitive::paint(&layout.table, &layout.inner, surface, env);
    }

    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &Self::Layout,
        cells: &mut dyn crate::CellSurface,
        env: &PaintEnv,
    ) {
        Primitive::paint_cells(&layout.table, &layout.inner, cells, env);
    }
}

impl Interactive for TreeTableModel {
    type State = TreeTableModelState;
    type Action = TreeTableModelEvent;

    fn focus(&self) -> FocusSpec {
        FocusSpec::Stop
    }

    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, SubTarget)> {
        Interactive::sub_regions(&layout.table, &layout.inner)
    }

    fn handle(
        &self,
        state: &mut TreeTableModelState,
        event: &RoutedEvent,
        layout: &Self::Layout,
        cx: &mut EventCx,
    ) -> Handled<TreeTableModelEvent> {
        let outcome = state
            .sync(self)
            .handle_routed(&layout.table, event, &layout.inner, cx);
        let event = match outcome {
            TreeTableControllerEvent::Ignored => return Handled::Ignored,
            TreeTableControllerEvent::Consumed => None,
            TreeTableControllerEvent::RowSelected { id } => {
                Some(TreeTableModelEvent::RowSelected { id })
            }
            TreeTableControllerEvent::RowActivated { id } => {
                Some(TreeTableModelEvent::RowActivated { id })
            }
            TreeTableControllerEvent::ToggleExpand { id, expand } => {
                Some(TreeTableModelEvent::ToggleExpand { id, expand })
            }
            TreeTableControllerEvent::ChildrenRequested { id } => {
                Some(TreeTableModelEvent::ChildrenRequested { id })
            }
            TreeTableControllerEvent::SortChanged { col, ascending } => {
                Some(TreeTableModelEvent::SortChanged { col, ascending })
            }
            TreeTableControllerEvent::ContextMenuRequested { id, col, position } => {
                Some(TreeTableModelEvent::ContextMenuRequested { id, col, position })
            }
            TreeTableControllerEvent::HeaderContextMenuRequested { col, position } => {
                Some(TreeTableModelEvent::HeaderContextMenuRequested { col, position })
            }
            TreeTableControllerEvent::ColumnResized { col, overrides } => {
                Some(TreeTableModelEvent::ColumnResized { col, overrides })
            }
            TreeTableControllerEvent::SelectionSet { ids } => {
                Some(TreeTableModelEvent::SelectionSet { ids })
            }
            TreeTableControllerEvent::ScrollChanged { scroll_offset } => {
                Some(TreeTableModelEvent::ScrollChanged { scroll_offset })
            }
        };
        // The rows, selection or scroll the widget paints from its own
        // state may have moved even when the app is told nothing.
        cx.request_redraw();
        match event {
            Some(event) => Handled::Event(event),
            None => Handled::Consumed,
        }
    }

    /// A node the app's own `expanded` was adopted onto
    /// ([`TreeTableModelState::sync`]) whose children haven't loaded or
    /// been requested yet — the once-per-node
    /// [`TreeTableModelEvent::ChildrenRequested`] a chevron/key expand on
    /// the same node would already have fired — else, when
    /// [`TreeTableModel::items_window`] is set and the loaded roots no
    /// longer cover the visible range, [`TreeTableController::rows_requested`]'s
    /// own request — else an expanded, windowed branch's
    /// [`TreeTableController::children_window_requested`].
    fn data_requested(
        &self,
        state: &mut TreeTableModelState,
        layout: &Self::Layout,
    ) -> Option<UiEvent> {
        let ctl = state.controller.as_mut()?;
        if let Some(id) = ctl.pending_lazy_expansion() {
            if let TreeTableControllerEvent::ChildrenRequested { id } = ctl.set_expanded(id, true) {
                return Some(TreeTableModelEvent::ChildrenRequested { id }.into_ui_event(self.id));
            }
        }
        let viewport_rows = layout.inner.layout.table.visible_rows;
        if let Some((start, count)) = ctl.rows_requested(viewport_rows) {
            return Some(UiEvent::RowsRequested {
                id: self.id,
                start,
                count,
            });
        }
        let (id, start, count) = ctl.children_window_requested(viewport_rows)?;
        Some(
            TreeTableModelEvent::ChildrenWindowRequested { id, start, count }
                .into_ui_event(self.id),
        )
    }

    fn a11y_actions(&self, state: &TreeTableModelState) -> Vec<crate::a11y::A11yAction> {
        Interactive::a11y_actions(&self.flatten(Some(state)), &TreeTableState::default())
    }
}

/// Plain concatenated text of a cell — the default sort key
/// [`TreeTableController::header_clicked`] uses. A missing cell (a row
/// shorter than `col`) sorts as empty text, matching
/// [`crate::primitives::data_table`]'s own "degrade without panicking"
/// convention for a short row.
fn cell_text(cell: Option<&StyledText>) -> String {
    cell.map(|c| c.spans.iter().map(|s| s.text.as_str()).collect::<String>())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::data_table::ColumnWidth;
    use crate::ColumnAlign;

    fn leaf(id: &str, label: &str) -> TreeTableNodeData {
        TreeTableNodeData::leaf(id, vec![StyledText::plain(label)])
    }

    fn branch(id: &str, label: &str, children: Vec<TreeTableNodeData>) -> TreeTableNodeData {
        TreeTableNodeData::branch(id, vec![StyledText::plain(label)], children)
    }

    fn lazy(id: &str, label: &str) -> TreeTableNodeData {
        TreeTableNodeData::lazy_branch(id, vec![StyledText::plain(label)])
    }

    fn columns() -> Vec<Column> {
        vec![Column {
            detail: None,
            title: "Name".into(),
            width: ColumnWidth::Flex(1.0),
            align: ColumnAlign::Left,
        }]
    }

    fn controller(nodes: Vec<TreeTableNodeData>) -> TreeTableController {
        let mut c = TreeTableController::new("tt");
        c.set_nodes(nodes);
        c
    }

    fn labels(table: &TreeTable) -> Vec<String> {
        table
            .table
            .rows
            .iter()
            .map(|r| cell_text(r.cells.first()))
            .collect()
    }

    // ── Flatten order / expand / collapse ─────────────────────────────

    #[test]
    fn collapsed_branch_hides_its_children() {
        let c = controller(vec![
            branch("src", "src", vec![leaf("main", "main.rs")]),
            leaf("cargo", "Cargo.toml"),
        ]);
        let table = c.flatten(columns());
        assert_eq!(labels(&table), vec!["src", "Cargo.toml"]);
    }

    #[test]
    fn expand_reveals_children_in_depth_first_order() {
        let mut c = controller(vec![
            branch(
                "src",
                "src",
                vec![leaf("main", "main.rs"), leaf("lib", "lib.rs")],
            ),
            leaf("cargo", "Cargo.toml"),
        ]);
        let ev = c.set_expanded("src".to_string(), true);
        assert_eq!(
            ev,
            TreeTableControllerEvent::ToggleExpand {
                id: "src".to_string(),
                expand: true,
            }
        );
        let table = c.flatten(columns());
        assert_eq!(
            labels(&table),
            vec!["src", "main.rs", "lib.rs", "Cargo.toml"]
        );
    }

    #[test]
    fn collapse_hides_descendants_again() {
        let mut c = controller(vec![branch(
            "src",
            "src",
            vec![branch("util", "util", vec![leaf("h", "helpers.rs")])],
        )]);
        c.set_expanded("src".to_string(), true);
        c.set_expanded("util".to_string(), true);
        assert_eq!(
            labels(&c.flatten(columns())),
            vec!["src", "util", "helpers.rs"]
        );

        c.set_expanded("src".to_string(), false);
        assert_eq!(
            labels(&c.flatten(columns())),
            vec!["src"],
            "collapsing an ancestor hides every descendant, not just its direct children"
        );
    }

    // ── Lazy loading ───────────────────────────────────────────────────

    #[test]
    fn expanding_a_lazy_branch_requests_children_once() {
        let mut c = controller(vec![lazy("remote", "remote/")]);
        let ev = c.set_expanded("remote".to_string(), true);
        assert_eq!(
            ev,
            TreeTableControllerEvent::ChildrenRequested {
                id: "remote".to_string()
            }
        );
        // Collapsing and re-expanding before the host answers must not
        // fire a second request.
        c.set_expanded("remote".to_string(), false);
        let ev2 = c.set_expanded("remote".to_string(), true);
        assert_ne!(
            ev2,
            TreeTableControllerEvent::ChildrenRequested {
                id: "remote".to_string()
            },
            "ChildrenRequested must fire once per node while unanswered"
        );
    }

    #[test]
    fn loading_placeholder_shown_while_children_are_pending() {
        let mut c = controller(vec![lazy("remote", "remote/")]);
        c.set_expanded("remote".to_string(), true);
        let table = c.flatten(columns());
        assert_eq!(labels(&table), vec!["remote/", "…"]);
        assert_eq!(table.table.rows[1].decoration, Decoration::Muted);
    }

    #[test]
    fn set_children_answers_the_request_and_clears_the_placeholder() {
        let mut c = controller(vec![lazy("remote", "remote/")]);
        c.set_expanded("remote".to_string(), true);
        c.set_children(
            &"remote".to_string(),
            vec![leaf("f1", "one.txt"), leaf("f2", "two.txt")],
        );
        let table = c.flatten(columns());
        assert_eq!(labels(&table), vec!["remote/", "one.txt", "two.txt"]);

        // Having answered once, a later collapse/expand resolves to a
        // plain toggle (children are now loaded) rather than a fresh
        // ChildrenRequested.
        c.set_expanded("remote".to_string(), false);
        let ev = c.set_expanded("remote".to_string(), true);
        assert_eq!(
            ev,
            TreeTableControllerEvent::ToggleExpand {
                id: "remote".to_string(),
                expand: true,
            }
        );
    }

    // ── Sibling-scoped sort ────────────────────────────────────────────

    #[test]
    fn header_click_sorts_each_parents_children_independently() {
        let mut c = controller(vec![
            branch("b", "b-dir", vec![leaf("b2", "zeta"), leaf("b1", "alpha")]),
            branch(
                "a",
                "a-dir",
                vec![leaf("a2", "yankee"), leaf("a1", "bravo")],
            ),
        ]);
        c.set_expanded("a".to_string(), true);
        c.set_expanded("b".to_string(), true);
        let ev = c.header_clicked(0);
        assert_eq!(
            ev,
            TreeTableControllerEvent::SortChanged {
                col: 0,
                ascending: true,
            }
        );
        let table = c.flatten(columns());
        // Roots sort ascending by their own label, and each root's own
        // children sort ascending independently — the hierarchy survives,
        // it isn't flattened into one column-sorted list.
        assert_eq!(
            labels(&table),
            vec!["a-dir", "bravo", "yankee", "b-dir", "alpha", "zeta"]
        );
    }

    #[test]
    fn repeat_header_click_on_the_same_column_reverses_direction() {
        let mut c = controller(vec![leaf("a", "alpha"), leaf("b", "bravo")]);
        c.header_clicked(0);
        let ev = c.header_clicked(0);
        assert_eq!(
            ev,
            TreeTableControllerEvent::SortChanged {
                col: 0,
                ascending: false,
            }
        );
        assert_eq!(labels(&c.flatten(columns())), vec!["bravo", "alpha"]);
    }

    #[test]
    fn folders_first_keeps_branches_ahead_of_leaves_regardless_of_text() {
        let mut c = controller(vec![leaf("z", "zzz"), branch("a", "aaa-dir", vec![])]);
        c.set_folders_first(true);
        c.header_clicked(0);
        assert_eq!(labels(&c.flatten(columns())), vec!["aaa-dir", "zzz"]);
    }

    // ── Selection stability ─────────────────────────────────────────────

    #[test]
    fn selection_survives_a_sort_by_node_id() {
        let mut c = controller(vec![leaf("z", "zebra"), leaf("a", "apple")]);
        c.set_selected_id(Some("z".to_string()));
        c.header_clicked(0); // ascending: apple, zebra — "z" moves to index 1
        assert_eq!(c.selected_id(), Some(&"z".to_string()));
        let table = c.flatten(columns());
        assert_eq!(table.table.selected_idx, Some(1));
    }

    #[test]
    fn selected_ids_paint_as_the_flattened_tables_selected_indices() {
        let mut c = controller(vec![leaf("z", "zebra"), leaf("a", "apple")]);
        c.set_selected_ids(vec!["z".to_string(), "a".to_string()]);
        let table = c.flatten(columns());
        assert_eq!(table.table.selected_indices, vec![0, 1]);

        // Stable by id across a sort too — "z" moves to index 1, "a" to 0.
        c.header_clicked(0); // ascending: apple, zebra
        assert_eq!(
            c.flatten(columns()).table.selected_indices,
            vec![1, 0],
            "both ids are still selected, just at their new positions"
        );
    }

    #[test]
    fn striped_and_selection_mode_pass_through_to_the_flattened_table() {
        let c = controller(vec![leaf("a", "a")]);
        let table = c.flatten(columns());
        assert!(!table.table.striped);
        assert_eq!(table.table.selection_mode, SelectionMode::Single);

        let mut c = c;
        c.set_striped(true);
        c.set_selection_mode(SelectionMode::Multi);
        let table = c.flatten(columns());
        assert!(table.table.striped);
        assert_eq!(table.table.selection_mode, SelectionMode::Multi);
    }

    #[test]
    fn selection_survives_expand_and_collapse() {
        let mut c = controller(vec![
            branch("src", "src", vec![leaf("main", "main.rs")]),
            leaf("cargo", "Cargo.toml"),
        ]);
        c.set_selected_id(Some("cargo".to_string()));
        c.set_expanded("src".to_string(), true);
        assert_eq!(c.selected_id(), Some(&"cargo".to_string()));
        c.set_expanded("src".to_string(), false);
        assert_eq!(c.selected_id(), Some(&"cargo".to_string()));
    }

    // ── Navigation (delegated to TreeNavCore) ──────────────────────────

    #[test]
    fn move_selection_down_through_expanded_children() {
        let mut c = controller(vec![
            branch("src", "src", vec![leaf("main", "main.rs")]),
            leaf("cargo", "Cargo.toml"),
        ]);
        c.set_expanded("src".to_string(), true);
        let ev = c.move_selection_by(1, 10, false);
        assert_eq!(
            ev,
            TreeTableControllerEvent::RowSelected { id: "src".into() }
        );
        let ev = c.move_selection_by(1, 10, false);
        assert_eq!(
            ev,
            TreeTableControllerEvent::RowSelected { id: "main".into() }
        );
        let ev = c.move_selection_by(1, 10, false);
        assert_eq!(
            ev,
            TreeTableControllerEvent::RowSelected { id: "cargo".into() }
        );
    }

    #[test]
    fn move_to_edge_selects_first_and_last_row() {
        let mut c = controller(vec![leaf("a", "a"), leaf("b", "b"), leaf("c", "c")]);
        c.move_selection_to_edge(Edge::End, 10, false);
        assert_eq!(c.selected_id(), Some(&"c".to_string()));
        c.move_selection_to_edge(Edge::Start, 10, false);
        assert_eq!(c.selected_id(), Some(&"a".to_string()));
    }

    #[test]
    fn shift_down_grows_the_multi_selection_by_range_instead_of_replacing() {
        let mut c = controller(vec![
            leaf("a", "a"),
            leaf("b", "b"),
            leaf("c", "c"),
            leaf("d", "d"),
        ]);
        c.set_selection_mode(SelectionMode::Multi);
        c.set_selected_id(Some("b".to_string()));

        let ev = c.move_selection_by(1, 10, true);
        assert_eq!(
            ev,
            TreeTableControllerEvent::SelectionSet {
                ids: vec!["b".into(), "c".into()],
            }
        );

        // A second `Shift`+`Down` keeps growing the same range from the
        // first call's anchor rather than restarting it from `b`.
        let ev = c.move_selection_by(1, 10, true);
        assert_eq!(
            ev,
            TreeTableControllerEvent::SelectionSet {
                ids: vec!["b".into(), "c".into(), "d".into()],
            }
        );

        // `Shift`+`Up` shrinks the same range back from its moving end.
        let ev = c.move_selection_by(-1, 10, true);
        assert_eq!(
            ev,
            TreeTableControllerEvent::SelectionSet {
                ids: vec!["b".into(), "c".into()],
            }
        );
    }

    #[test]
    fn a_plain_move_collapses_an_active_multi_selection_onto_the_cursor() {
        let mut c = controller(vec![
            leaf("a", "a"),
            leaf("b", "b"),
            leaf("c", "c"),
            leaf("d", "d"),
        ]);
        c.set_selection_mode(SelectionMode::Multi);
        c.set_selected_id(Some("b".to_string()));
        c.move_selection_by(1, 10, true);
        assert_eq!(c.selected_ids(), ["b".to_string(), "c".to_string()]);

        // A plain `Down` (no `Shift`) with that multi-selection still
        // active collapses it onto the row it moves to, rather than
        // leaving the multi-selection stranded and reporting nothing.
        let ev = c.move_selection_by(1, 10, false);
        assert_eq!(ev, TreeTableControllerEvent::RowSelected { id: "d".into() });
        assert_eq!(c.selected_ids(), ["d".to_string()]);
    }

    #[test]
    fn an_app_driven_selection_change_between_two_shift_moves_wins_over_the_stale_anchor() {
        let mut c = controller(vec![
            leaf("a", "a"),
            leaf("b", "b"),
            leaf("c", "c"),
            leaf("d", "d"),
        ]);
        c.set_selection_mode(SelectionMode::Multi);
        c.set_selected_id(Some("b".to_string()));
        c.move_selection_by(1, 10, true);
        c.move_selection_by(1, 10, true);
        assert_eq!(
            c.selected_ids(),
            ["b".to_string(), "c".to_string(), "d".to_string()]
        );

        // The app swaps in a new tree and a fresh single-row selection —
        // e.g. navigating into another directory — between the two
        // `Shift`+`Down` presses above and the next one.
        c.set_nodes(vec![leaf("x", "x"), leaf("y", "y"), leaf("z", "z")]);
        c.set_selected_id(Some("x".to_string()));
        c.set_selected_ids(vec!["x".to_string()]);

        // `Shift`+`Down` must grow the range from the app's own row
        // (`x`), not from the stale anchor the old tree's selection left
        // behind.
        let ev = c.move_selection_by(1, 10, true);
        assert_eq!(
            ev,
            TreeTableControllerEvent::SelectionSet {
                ids: vec!["x".into(), "y".into()],
            }
        );
    }

    #[test]
    fn an_app_driven_single_row_selection_stops_an_edge_clamped_move_reporting_a_spurious_row_selected(
    ) {
        let mut c = controller(vec![
            leaf("a", "a"),
            leaf("b", "b"),
            leaf("c", "c"),
            leaf("d", "d"),
        ]);
        c.set_selection_mode(SelectionMode::Multi);
        c.set_selected_id(Some("b".to_string()));
        c.move_selection_by(1, 10, true);
        c.move_selection_by(1, 10, true);
        assert_eq!(
            c.selected_ids(),
            ["b".to_string(), "c".to_string(), "d".to_string()]
        );

        // The app collapses the selection to a single row at the last
        // row, between this move and the next.
        c.set_selected_id(Some("d".to_string()));
        c.set_selected_ids(vec!["d".to_string()]);

        // `Down` can't move past the last row: with the stale 3-row
        // selection, this would wrongly report `RowSelected` as if it
        // were still collapsing a live multi-selection onto the cursor.
        // With the app's own single-row selection adopted first, it's
        // just consumed.
        let ev = c.move_selection_by(1, 10, false);
        assert_eq!(ev, TreeTableControllerEvent::Consumed);
    }

    #[test]
    fn a_plain_move_clamped_at_the_edge_still_collapses_the_multi_selection() {
        let mut c = controller(vec![
            leaf("a", "a"),
            leaf("b", "b"),
            leaf("c", "c"),
            leaf("d", "d"),
        ]);
        c.set_selection_mode(SelectionMode::Multi);
        c.set_selected_id(Some("b".to_string()));
        c.move_selection_by(1, 10, true);
        c.move_selection_by(1, 10, true);
        assert_eq!(
            c.selected_ids(),
            ["b".to_string(), "c".to_string(), "d".to_string()]
        );

        // The cursor is already on the last row (`d`): a plain `Down`
        // can't move it further, but the multi-selection is still
        // collapsed onto it instead of the event being swallowed as
        // `Consumed`.
        let ev = c.move_selection_by(1, 10, false);
        assert_eq!(ev, TreeTableControllerEvent::RowSelected { id: "d".into() });
        assert_eq!(c.selected_ids(), ["d".to_string()]);
    }

    #[test]
    fn toggle_expand_selected_toggles_the_current_branch() {
        let mut c = controller(vec![branch("src", "src", vec![leaf("main", "main.rs")])]);
        c.set_selected_id(Some("src".to_string()));
        let ev = c.toggle_expand_selected();
        assert_eq!(
            ev,
            TreeTableControllerEvent::ToggleExpand {
                id: "src".to_string(),
                expand: true,
            }
        );
        assert!(c.is_expanded(&"src".to_string()));
    }

    #[test]
    fn horizontal_right_on_collapsed_branch_expands() {
        let mut c = controller(vec![branch("src", "src", vec![leaf("main", "main.rs")])]);
        c.set_selected_id(Some("src".to_string()));
        let ev = c.handle_horizontal(HorizontalDir::Right);
        assert_eq!(
            ev,
            TreeTableControllerEvent::ToggleExpand {
                id: "src".to_string(),
                expand: true,
            }
        );
    }

    #[test]
    fn horizontal_right_on_expanded_branch_selects_first_child() {
        let mut c = controller(vec![branch("src", "src", vec![leaf("main", "main.rs")])]);
        c.set_selected_id(Some("src".to_string()));
        c.set_expanded("src".to_string(), true);
        let ev = c.handle_horizontal(HorizontalDir::Right);
        assert_eq!(
            ev,
            TreeTableControllerEvent::RowSelected { id: "main".into() }
        );
    }

    #[test]
    fn horizontal_left_on_leaf_selects_parent() {
        let mut c = controller(vec![branch("src", "src", vec![leaf("main", "main.rs")])]);
        c.set_expanded("src".to_string(), true);
        c.set_selected_id(Some("main".to_string()));
        let ev = c.handle_horizontal(HorizontalDir::Left);
        assert_eq!(
            ev,
            TreeTableControllerEvent::RowSelected { id: "src".into() }
        );
    }

    #[test]
    fn move_selection_on_empty_tree_is_ignored() {
        let mut c = TreeTableController::new("tt");
        assert_eq!(
            c.move_selection_by(1, 10, false),
            TreeTableControllerEvent::Ignored
        );
    }

    #[test]
    fn activate_with_no_selection_is_ignored() {
        let c = controller(vec![leaf("a", "a")]);
        assert_eq!(c.activate_selection(), TreeTableControllerEvent::Ignored);
    }

    #[test]
    fn activate_selection_emits_row_activated() {
        let mut c = controller(vec![leaf("a", "a")]);
        c.set_selected_id(Some("a".to_string()));
        assert_eq!(
            c.activate_selection(),
            TreeTableControllerEvent::RowActivated { id: "a".into() }
        );
    }

    #[test]
    fn set_nodes_preserves_expanded_and_selection_state_by_id() {
        let mut c = controller(vec![branch("src", "src", vec![leaf("main", "main.rs")])]);
        c.set_expanded("src".to_string(), true);
        c.set_selected_id(Some("main".to_string()));
        c.set_nodes(vec![branch(
            "src",
            "src",
            vec![leaf("main", "main.rs"), leaf("lib", "lib.rs")],
        )]);
        assert!(c.is_expanded(&"src".to_string()));
        assert_eq!(c.selected_id(), Some(&"main".to_string()));
        assert_eq!(
            labels(&c.flatten(columns())),
            vec!["src", "main.rs", "lib.rs"]
        );
    }

    // ── Keyboard navigation never lands on the lazy-load placeholder ──

    #[test]
    fn moving_down_from_an_unanswered_lazy_branch_skips_its_placeholder_row() {
        let mut c = controller(vec![lazy("remote", "remote/"), leaf("local", "local")]);
        c.set_selected_id(Some("remote".to_string()));
        // Expanding fires `ChildrenRequested` and leaves the "…" placeholder
        // as `remote`'s only visible child until `set_children` answers it.
        assert_eq!(
            c.set_expanded("remote".to_string(), true),
            TreeTableControllerEvent::ChildrenRequested {
                id: "remote".to_string()
            }
        );
        assert_eq!(labels(&c.flatten(columns())), vec!["remote/", "…", "local"]);

        // Down from `remote` must land on the real `local` sibling, never
        // on the synthetic placeholder row in between.
        let ev = c.move_selection_by(1, 10, false);
        assert_eq!(
            ev,
            TreeTableControllerEvent::RowSelected { id: "local".into() }
        );
        assert_eq!(c.selected_id(), Some(&"local".to_string()));
    }

    #[test]
    fn move_to_end_on_an_unanswered_lazy_branch_stops_before_the_placeholder() {
        let mut c = controller(vec![lazy("remote", "remote/")]);
        c.set_expanded("remote".to_string(), true);
        c.set_selected_id(Some("remote".to_string()));
        // No real row after the placeholder, so End resolves back to
        // `remote` itself rather than the synthetic "…" row: `remote` is
        // already the last *navigable* row.
        assert_eq!(
            c.move_selection_to_edge(Edge::End, 10, false),
            TreeTableControllerEvent::RowSelected {
                id: "remote".into()
            }
        );
        assert_eq!(c.selected_id(), Some(&"remote".to_string()));
    }

    #[test]
    fn right_arrow_on_an_expanded_lazy_branch_never_selects_the_placeholder() {
        let mut c = controller(vec![lazy("remote", "remote/")]);
        c.set_expanded("remote".to_string(), true);
        c.set_selected_id(Some("remote".to_string()));
        // "Select first child" would otherwise resolve to the placeholder's
        // path; with no real child yet, there is nothing to select.
        assert_eq!(
            c.handle_horizontal(HorizontalDir::Right),
            TreeTableControllerEvent::Ignored
        );
        assert_eq!(c.selected_id(), Some(&"remote".to_string()));
    }

    // ── Row windowing ──────────────────────────────────────────────────

    #[test]
    fn rows_requested_asks_for_the_window_around_the_scroll_once_the_loaded_slice_falls_short() {
        let nodes: Vec<TreeTableNodeData> = (0..30)
            .map(|i| leaf(&i.to_string(), &i.to_string()))
            .collect();
        let mut c = controller(nodes);
        c.set_items_window(Some(ItemsWindow::new(0, 50_000)));
        c.set_scroll_offset(25);

        // 30 loaded, scrolled to 25 with a 10-row viewport: the loaded
        // slice (`[0, 30)`) doesn't cover the visible range (`[25, 35)`),
        // so a window is requested — bounded by the viewport, never by
        // the 50,000-row total.
        assert_eq!(c.rows_requested(10), Some((15, 30)));
        // Asking again before the window (or the scroll) changes is a
        // no-op, not a repeat request.
        assert_eq!(c.rows_requested(10), None);

        // A scroll that still leaves the same request answered stays
        // suppressed; one that asks for a genuinely different range
        // re-arms it.
        c.set_scroll_offset(26);
        assert_eq!(c.rows_requested(10), Some((16, 30)));
    }

    #[test]
    fn rows_requested_is_none_once_the_loaded_slice_covers_the_total() {
        let nodes: Vec<TreeTableNodeData> = (0..10)
            .map(|i| leaf(&i.to_string(), &i.to_string()))
            .collect();
        let mut c = controller(nodes);
        c.set_items_window(Some(ItemsWindow::new(0, 10)));
        assert_eq!(c.rows_requested(10), None);
    }

    #[test]
    fn rows_requested_is_none_without_an_items_window() {
        let nodes: Vec<TreeTableNodeData> = (0..30)
            .map(|i| leaf(&i.to_string(), &i.to_string()))
            .collect();
        let mut c = controller(nodes);
        c.set_scroll_offset(25);
        assert_eq!(c.rows_requested(10), None);
    }

    /// A windowed branch's loaded slice at `start` of `total` — the
    /// `children_window_requested_*` tests' shared fixture: one root
    /// `"section"`, already expanded, whose own children are the window
    /// `[start, start + count)` of 10,000 real children.
    fn windowed_section(start: usize, count: usize, total: usize) -> TreeTableController {
        let children: Vec<TreeTableNodeData> = (start..start + count)
            .map(|i| leaf(&format!("c{i}"), &i.to_string()))
            .collect();
        let section = TreeTableNodeData::windowed_branch(
            "section",
            vec![StyledText::plain("section")],
            ItemsWindow::new(start, total),
            children,
        );
        let mut c = controller(vec![section]);
        c.set_expanded("section".into(), true);
        c
    }

    /// The flattened row index of `section`'s child at absolute position
    /// `index`.
    fn row_of_child(c: &TreeTableController, index: usize) -> usize {
        c.flatten_rows()
            .iter()
            .position(|r| r.window_slot == Some(("section".to_string(), index)))
            .expect("child is in the flattened rows")
    }

    #[test]
    fn windowed_branch_flattens_its_loaded_slice_and_a_bounded_pad() {
        // 10,000 real children, only 100 loaded: flattening never walks
        // (or materialises a placeholder for) all of the other 9,900 —
        // only the bounded pad past the loaded edge.
        let c = windowed_section(0, 100, 10_000);
        let table = c.flatten(columns());
        // The branch's own row, the 100 loaded children and the trailing
        // pad — not 10,000.
        assert_eq!(table.table.rows.len(), 1 + 100 + WINDOW_PAD_ROWS);
        assert_eq!(labels(&table)[1], "0");
        assert_eq!(labels(&table)[100], "99");
        let pad = &table.tree[101];
        assert!(pad.placeholder, "past the loaded edge is a placeholder");
        assert_eq!(pad.path, vec![0, 100]);
        assert_eq!(table.table.rows[101].decoration, Decoration::Muted);
    }

    #[test]
    fn a_fully_loaded_windowed_branch_has_no_pad() {
        let c = windowed_section(0, 10, 10);
        assert_eq!(c.flatten_rows().len(), 11);
    }

    #[test]
    fn windowed_branch_children_carry_their_absolute_window_position() {
        // A loaded slice that starts partway through the real collection
        // still addresses its rows by their true position, not their
        // position within just the loaded slice, after the leading pad
        // standing in for the children just before it.
        let c = windowed_section(500, 10, 10_000);
        let rows = c.flatten_rows();
        assert!(rows[1].loading);
        assert_eq!(rows[1].path, vec![0, 500 - WINDOW_PAD_ROWS as u16]);
        let first = 1 + WINDOW_PAD_ROWS;
        assert_eq!(rows[first].id, "c500");
        assert_eq!(rows[first].path, vec![0, 500]);
        assert_eq!(rows[first + 9].id, "c509");
        assert_eq!(rows[first + 9].path, vec![0, 509]);
        assert_eq!(rows.len(), first + 10 + WINDOW_PAD_ROWS);
    }

    #[test]
    fn windowed_branch_past_u16_max_flattens_without_panicking() {
        // `TreePath` segments are `u16`; a position past `u16::MAX` must
        // saturate rather than overflow — a panicking add in any build
        // with overflow checks on (the default dev profile) — or silently
        // wrap and collide with an unrelated low sibling.
        let c = windowed_section(70_000, 5, 100_000);
        let rows = c.flatten_rows();
        let first = 1 + WINDOW_PAD_ROWS;
        assert_eq!(rows.len(), first + 5 + WINDOW_PAD_ROWS);
        assert_eq!(rows[first].id, "c70000");
        assert!(
            rows[1..].iter().all(|r| r.path[1] == u16::MAX),
            "paths past u16::MAX clamp together instead of colliding with a real low index"
        );
    }

    #[test]
    fn children_window_requested_asks_for_the_range_around_the_scroll() {
        let mut c = windowed_section(0, 30, 50_000);
        // Row 0 is the branch itself; rows `[1, 31)` are its 30 loaded
        // children. Scrolled to 25, a 10-row viewport reaches row 35 —
        // past the loaded slice — so more of the branch's own children
        // are requested, bounded by the viewport, never by the 50,000
        // total.
        c.set_scroll_offset(25);
        assert_eq!(
            c.children_window_requested(10),
            Some(("section".to_string(), 14, 30))
        );
        // Repeating the same request before anything changes is a no-op.
        assert_eq!(c.children_window_requested(10), None);
    }

    #[test]
    fn children_window_requested_is_none_once_the_loaded_slice_covers_the_total() {
        let mut c = windowed_section(0, 10, 10);
        c.set_scroll_offset(0);
        assert_eq!(c.children_window_requested(10), None);
    }

    #[test]
    fn children_window_requested_is_none_while_the_viewport_shows_loaded_children_only() {
        // The loaded slice starts at 500, not 0: scrolled to its first
        // loaded child, the visible range is absolute [500, 510), which
        // the loaded slice [500, 530) already covers.
        let mut c = windowed_section(500, 30, 50_000);
        let first = row_of_child(&c, 500);
        c.set_scroll_offset(first);
        assert_eq!(c.children_window_requested(10), None);
    }

    #[test]
    fn children_window_requested_asks_around_the_absolute_scroll_past_a_nonzero_window_start() {
        // Scrolled to the child at absolute 528, a 10-row viewport reaches
        // absolute 538 — past the loaded slice [500, 530) — so the request
        // is expressed in absolute terms (around 528), not rebased onto
        // the loaded slice's own local offset (around 28).
        let mut c = windowed_section(500, 30, 50_000);
        let row = row_of_child(&c, 528);
        c.set_scroll_offset(row);
        assert_eq!(
            c.children_window_requested(10),
            Some(("section".to_string(), 518, 30))
        );
    }

    #[test]
    fn children_window_requested_asks_for_the_children_before_the_slice_scrolled_into_the_lead_pad()
    {
        let mut c = windowed_section(500, 30, 50_000);
        let row = row_of_child(&c, 480);
        c.set_scroll_offset(row);
        assert_eq!(
            c.children_window_requested(10),
            Some(("section".to_string(), 470, 30))
        );
    }

    #[test]
    fn children_window_requested_ignores_a_windowed_branch_with_no_child_on_screen() {
        // Two sections; the windowed one is far below a 10-row viewport
        // scrolled to the top, so none of its children are visible and
        // nothing is requested for it.
        let mut nodes: Vec<TreeTableNodeData> = vec![branch(
            "first",
            "first",
            (0..40).map(|i| leaf(&format!("f{i}"), "f")).collect(),
        )];
        nodes.push(TreeTableNodeData::windowed_branch(
            "section",
            vec![StyledText::plain("section")],
            ItemsWindow::new(0, 5),
            (0..2).map(|i| leaf(&format!("c{i}"), "c")).collect(),
        ));
        let mut c = controller(nodes);
        c.set_expanded("first".into(), true);
        c.set_expanded("section".into(), true);
        c.set_scroll_offset(0);
        assert_eq!(c.children_window_requested(10), None);
    }

    #[test]
    fn answering_a_children_window_request_keeps_the_same_child_at_the_top() {
        let mut c = windowed_section(0, 30, 50_000);
        // Scrolled into the trailing pad, child 40 (not loaded yet) is at
        // the top of the viewport.
        let row = row_of_child(&c, 40);
        c.set_scroll_offset(row);
        let (id, start, count) = c.children_window_requested(10).expect("a request");
        assert_eq!((start, count), (30, 30));
        let slice: Vec<TreeTableNodeData> = (start..start + count)
            .map(|i| leaf(&format!("c{i}"), &i.to_string()))
            .collect();
        c.set_children(&id, slice);
        c.set_children_window(&id, Some(ItemsWindow::new(start, 50_000)));
        let rows = c.flatten_rows();
        let top = &rows[c.scroll_offset()];
        assert_eq!(top.id, "c40", "the same child stays at the top, now loaded");
        assert_eq!(c.scroll_offset(), row_of_child(&c, 40));
        // Loaded now, so the same viewport asks for nothing more.
        assert_eq!(c.children_window_requested(10), None);
    }

    #[test]
    fn children_window_requested_is_none_without_an_expanded_windowed_branch() {
        let mut c = controller(vec![branch(
            "section",
            "section",
            vec![leaf("a", "a"), leaf("b", "b")],
        )]);
        c.set_expanded("section".into(), true);
        assert_eq!(c.children_window_requested(10), None);
    }

    // ── `handle` — scrollbar drag + wheel scroll ──────────────────────

    #[cfg(feature = "tui")]
    mod handle_tests {
        use super::*;
        use crate::tui::TuiBackend;
        use crate::{ButtonMask, Modifiers, MouseButton, Point};

        fn many_leaves(n: usize) -> Vec<TreeTableNodeData> {
            (0..n)
                .map(|i| leaf(&i.to_string(), &i.to_string()))
                .collect()
        }

        fn mouse_down(x: f32, y: f32) -> UiEvent {
            UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(x, y),
                modifiers: Modifiers::default(),
            }
        }

        fn mouse_moved(x: f32, y: f32) -> UiEvent {
            UiEvent::MouseMoved {
                position: Point::new(x, y),
                buttons: ButtonMask {
                    left: true,
                    ..Default::default()
                },
            }
        }

        fn mouse_up(x: f32, y: f32) -> UiEvent {
            UiEvent::MouseUp {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(x, y),
            }
        }

        /// 20 rows in a 6-row-tall rect (1 header + 5 visible body rows) —
        /// enough overflow for `TreeTableController::scrollbar` to paint a
        /// track, on TUI's `row_height == header_height == scrollbar_width
        /// == 1.0`: track = `Rect(19, 1, 1, 5)`, thumb `len == 1.25`
        /// starting at the track's top (`fit_thumb`'s own math — see that
        /// function's doc).
        #[test]
        fn dragging_the_scrollbar_thumb_moves_the_scroll_offset() {
            let mut c = controller(many_leaves(20));
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);

            // Press inside the thumb (track y in [1, 6), thumb spans
            // [1, 2.25)).
            let ev = c.handle(&mouse_down(19.5, 1.5), &mut backend, rect, columns());
            assert_eq!(ev, TreeTableControllerEvent::Consumed);
            assert_eq!(c.scroll_offset(), 0, "a thumb press alone doesn't scroll");

            // Drag to the bottom of the track's travel — clamps to the max
            // offset (20 total - 5 visible == 15).
            let ev = c.handle(&mouse_moved(19.5, 5.25), &mut backend, rect, columns());
            assert_eq!(
                ev,
                TreeTableControllerEvent::ScrollChanged { scroll_offset: 15 }
            );
            assert_eq!(c.scroll_offset(), 15);

            c.handle(&mouse_up(19.5, 5.25), &mut backend, rect, columns());
            // Once released, a further `MouseMoved` with the button held
            // (a stray event after release) has no active drag to advance.
            let ev = c.handle(&mouse_moved(19.5, 1.5), &mut backend, rect, columns());
            assert_eq!(ev, TreeTableControllerEvent::Ignored);
            assert_eq!(c.scroll_offset(), 15);
        }

        #[test]
        fn clicking_the_track_above_the_thumb_pages_up() {
            let mut c = controller(many_leaves(20));
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);
            c.set_scroll_offset(10);

            // Thumb for a scroll offset of 10 sits well below the track's
            // top (`thumb_start == 2.5` of a `3.75`-long travel); clicking
            // at the very top (`y == 1.0`) lands "Before" it.
            let ev = c.handle(&mouse_down(19.5, 1.0), &mut backend, rect, columns());
            assert_eq!(
                ev,
                TreeTableControllerEvent::ScrollChanged { scroll_offset: 5 }
            );
            assert_eq!(c.scroll_offset(), 5, "page up by the 5 visible rows");
        }

        #[test]
        fn dragging_the_scrollbar_thumb_to_the_bottom_scrolls_a_windowed_branch_past_its_loaded_children(
        ) {
            // 5 of 10,000 children loaded: the thumb's travel spans the
            // padded extent, so dragging it to the bottom reaches the
            // pad past the loaded edge rather than stopping at child 4.
            let mut c = windowed_section(0, 5, 10_000);
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);
            let _ = c.handle(&mouse_down(19.5, 1.2), &mut backend, rect, columns());
            let _ = c.handle(&mouse_moved(19.5, 6.0), &mut backend, rect, columns());
            let _ = c.handle(&mouse_up(19.5, 6.0), &mut backend, rect, columns());
            assert!(
                c.scroll_offset() > 6,
                "past the 5 loaded children: {}",
                c.scroll_offset()
            );
            assert!(c.children_window_requested(5).is_some());
        }

        #[test]
        fn wheel_scroll_advances_the_offset_by_the_real_row_pitch() {
            let mut c = controller(many_leaves(20));
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);

            // Negative `delta.y` scrolls content *down* (increases the
            // offset) per `ScrollDelta`'s own sign convention.
            let ev = c.handle(
                &UiEvent::Scroll {
                    widget: None,
                    delta: crate::ScrollDelta::new(0.0, -3.0),
                    position: Point::new(0.0, 0.0),
                },
                &mut backend,
                rect,
                columns(),
            );
            assert_eq!(
                ev,
                TreeTableControllerEvent::ScrollChanged { scroll_offset: 3 }
            );
            // TUI's `row_height == line_height == 1.0`, so this doesn't by
            // itself distinguish the two — the regression this guards is
            // `handle`'s `Scroll` arm reading `DataTableLayout::row_height`
            // (via `TreeTableController::layout`) rather than
            // `Backend::line_height` directly, matching
            // the backend's own row pitch
            // rule.
            assert_eq!(c.scroll_offset(), 3);
        }

        #[test]
        fn right_click_reports_the_rows_id_and_position() {
            let mut c = controller(vec![leaf("alpha", "alpha"), leaf("beta", "beta")]);
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);
            let right_click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Right,
                position: Point::new(2.0, 2.0),
                modifiers: Modifiers::default(),
            };
            let ev = c.handle(&right_click, &mut backend, rect, columns());
            assert_eq!(
                ev,
                TreeTableControllerEvent::ContextMenuRequested {
                    id: "beta".into(),
                    col: Some(0),
                    position: Point::new(2.0, 2.0),
                }
            );
        }

        #[test]
        fn right_click_on_the_header_reports_the_column_and_position() {
            let mut c = controller(vec![leaf("alpha", "alpha"), leaf("beta", "beta")]);
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);
            let right_click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Right,
                position: Point::new(2.0, 0.0),
                modifiers: Modifiers::default(),
            };
            let ev = c.handle(&right_click, &mut backend, rect, columns());
            assert_eq!(
                ev,
                TreeTableControllerEvent::HeaderContextMenuRequested {
                    col: 0,
                    position: Point::new(2.0, 0.0),
                }
            );
        }

        #[test]
        fn ctrl_click_in_multi_mode_grows_the_selection_set() {
            let mut c = controller(vec![
                leaf("a", "alpha"),
                leaf("b", "beta"),
                leaf("c", "gamma"),
            ]);
            c.set_selection_mode(SelectionMode::Multi);
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);

            // A plain click selects "alpha" alone.
            let ev = c.handle(&mouse_down(2.0, 1.5), &mut backend, rect, columns());
            assert_eq!(ev, TreeTableControllerEvent::RowSelected { id: "a".into() });

            // Ctrl-click on "gamma" grows the set instead of replacing it.
            let ctrl_click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(2.0, 3.5),
                modifiers: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            };
            let ev = c.handle(&ctrl_click, &mut backend, rect, columns());
            assert_eq!(
                ev,
                TreeTableControllerEvent::SelectionSet {
                    ids: vec!["a".into(), "c".into()]
                }
            );
            assert_eq!(c.selected_ids(), &["a".to_string(), "c".to_string()]);
            assert_eq!(c.flatten(columns()).table.selected_indices, vec![0, 2]);
        }

        #[test]
        fn plain_click_after_multi_select_clears_the_stale_set() {
            let mut c = controller(vec![
                leaf("a", "alpha"),
                leaf("b", "beta"),
                leaf("c", "gamma"),
            ]);
            c.set_selection_mode(SelectionMode::Multi);
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);

            // Ctrl-click "alpha" and "gamma" to grow the multi-selection.
            c.handle(&mouse_down(2.0, 1.5), &mut backend, rect, columns());
            let ctrl_click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(2.0, 3.5),
                modifiers: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            };
            c.handle(&ctrl_click, &mut backend, rect, columns());
            assert_eq!(c.selected_ids(), &["a".to_string(), "c".to_string()]);

            // A plain click on "beta" is a replace gesture: it must drop
            // "alpha" and "gamma" from the multi-selection, not just move
            // `selected_id`.
            let ev = c.handle(&mouse_down(2.0, 2.5), &mut backend, rect, columns());
            assert_eq!(ev, TreeTableControllerEvent::RowSelected { id: "b".into() });
            assert_eq!(c.selected_ids(), &["b".to_string()]);
            assert_eq!(c.flatten(columns()).table.selected_indices, vec![1]);
        }

        #[test]
        fn dragging_a_column_divider_reports_the_resize() {
            let mut c = controller(vec![leaf("alpha", "alpha"), leaf("beta", "beta")]);
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 20.0, 6.0);
            let two_columns = vec![
                Column {
                    detail: None,
                    title: "Name".into(),
                    width: crate::primitives::data_table::ColumnWidth::Native(10.0),
                    align: crate::ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "Extra".into(),
                    width: crate::primitives::data_table::ColumnWidth::Native(5.0),
                    align: crate::ColumnAlign::Left,
                },
            ];
            // On this cell-granular layout, column 0's divider grab zone
            // is the one cell its `│` glyph paints at — the last cell of
            // its own resolved width, i.e. `[9, 10)`, not `10.0` itself
            // (column 1's own first cell).
            let ev = c.handle(
                &mouse_down(9.0, 0.0),
                &mut backend,
                rect,
                two_columns.clone(),
            );
            assert_eq!(ev, TreeTableControllerEvent::Consumed);
            let ev = c.handle(&mouse_moved(14.0, 0.0), &mut backend, rect, two_columns);
            // Reciprocal resize: column 0 and column 1, the last column,
            // trade space — the same `DataTableLayout::drag_divider` a
            // direct call against this same layout would produce.
            assert_eq!(
                ev,
                TreeTableControllerEvent::ColumnResized {
                    col: 0,
                    overrides: vec![Some(14.0), Some(5.0)],
                }
            );
        }

        fn key_with(key: crate::Key, modifiers: Modifiers) -> UiEvent {
            UiEvent::KeyPressed {
                key,
                modifiers,
                repeat: false,
            }
        }

        fn press_key(c: &mut TreeTableController, key: crate::Key) -> TreeTableControllerEvent {
            let mut backend = TuiBackend::new();
            let rect = Rect::new(0.0, 0.0, 30.0, 12.0);
            c.handle(
                &key_with(key, Modifiers::default()),
                &mut backend,
                rect,
                columns(),
            )
        }

        fn down(c: &mut TreeTableController) -> TreeTableControllerEvent {
            press_key(c, crate::Key::Named(crate::NamedKey::Down))
        }

        #[test]
        fn letters_and_select_all_stay_the_apps_keys() {
            let mut c = controller(vec![leaf("alpha", "alpha"), leaf("beta", "beta")]);
            assert_eq!(
                press_key(&mut c, crate::Key::Char('q')),
                TreeTableControllerEvent::Ignored
            );
            // A letter that would type-ahead to a row is not claimed either.
            assert_eq!(
                press_key(&mut c, crate::Key::Char('b')),
                TreeTableControllerEvent::Ignored
            );
            assert_eq!(c.selected_id(), None);
            let mut backend = TuiBackend::new();
            let ctrl_a = key_with(
                crate::Key::Char('a'),
                Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            );
            assert_eq!(
                c.handle(
                    &ctrl_a,
                    &mut backend,
                    Rect::new(0.0, 0.0, 30.0, 12.0),
                    columns()
                ),
                TreeTableControllerEvent::Ignored
            );
            assert_eq!(
                down(&mut c),
                TreeTableControllerEvent::RowSelected {
                    id: "alpha".to_string()
                }
            );
        }

        #[test]
        fn down_after_clearing_the_selection_starts_at_the_first_row() {
            let mut c = controller(vec![leaf("a", "a"), leaf("b", "b"), leaf("c", "c")]);
            down(&mut c);
            down(&mut c);
            assert_eq!(c.selected_id(), Some(&"b".to_string()));
            c.set_selected_id(None);
            assert_eq!(
                down(&mut c),
                TreeTableControllerEvent::RowSelected {
                    id: "a".to_string()
                }
            );
        }

        /// A selected leaf has nothing to expand/collapse, so a bare Space
        /// must stay `Ignored` through the full `handle` entry point
        /// rather than being swallowed as `Consumed` — the latter would
        /// drop the key before it ever reaches the host's own handler.
        #[test]
        fn space_on_a_selected_leaf_row_stays_ignored() {
            let mut c = controller(vec![leaf("alpha", "alpha"), leaf("beta", "beta")]);
            down(&mut c);
            assert_eq!(c.selected_id(), Some(&"alpha".to_string()));
            assert_eq!(
                press_key(&mut c, crate::Key::Char(' ')),
                TreeTableControllerEvent::Ignored
            );
        }
    }

    // ── TreeTableModel: the descriptor is content, the state is the user's ──

    mod model {
        use super::*;
        use crate::event::{Key, NamedKey, Point};
        use crate::interactive::KeyEvent;
        use crate::types::Modifiers;

        fn model(nodes: Vec<TreeTableNodeData>) -> TreeTableModel {
            TreeTableModel {
                id: WidgetId::new("tt"),
                columns: columns(),
                nodes,
                selected_id: None,
                selection_mode: SelectionMode::default(),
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

        fn layout(m: &TreeTableModel, state: &TreeTableModelState) -> TreeTableModelLayout {
            let table = m.flatten(Some(state));
            let inner = Primitive::layout(
                &table,
                &LayoutCtx::new(1.0, 1.0, false),
                Rect::new(0.0, 0.0, 30.0, 12.0),
            );
            TreeTableModelLayout { table, inner }
        }

        fn run(
            m: &TreeTableModel,
            state: &mut TreeTableModelState,
            event: RoutedEvent,
        ) -> Handled<TreeTableModelEvent> {
            let layout = layout(m, state);
            let (handled, _) = widget_host::with_cx(m.id, crate::primitive::Units::Cells, |cx| {
                Interactive::handle(m, state, &event, &layout, cx)
            });
            handled
        }

        fn key(key: Key) -> RoutedEvent {
            RoutedEvent::Key(KeyEvent {
                key,
                modifiers: Modifiers::default(),
                repeat: false,
            })
        }

        fn header_click() -> RoutedEvent {
            RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Left),
                sub: None,
                local: Point::new(2.0, 0.0),
                mods: Modifiers::default(),
            }
        }

        fn shown(m: &TreeTableModel, state: &TreeTableModelState) -> Vec<String> {
            labels(&m.flatten(Some(state)))
        }

        #[test]
        fn lazy_children_arrive_as_descriptor_content() {
            let mut m = model(vec![lazy("root", "root")]);
            m.selected_id = Some("root".into());
            let mut state = TreeTableModelState::default();
            assert_eq!(
                run(&m, &mut state, key(Key::Char(' '))),
                Handled::Event(TreeTableModelEvent::ChildrenRequested { id: "root".into() })
            );
            assert_eq!(shown(&m, &state), vec!["root", "…"]);
            // Expanding again before the app answers asks nothing more.
            let _ = run(&m, &mut state, key(Key::Named(NamedKey::Left)));
            assert_eq!(
                run(&m, &mut state, key(Key::Named(NamedKey::Right))),
                Handled::Consumed
            );

            m.nodes = vec![branch("root", "root", vec![leaf("b", "b"), leaf("a", "a")])];
            assert_eq!(shown(&m, &state), vec!["root", "b", "a"]);
            assert_eq!(
                run(&m, &mut state, key(Key::Named(NamedKey::Down))),
                Handled::Event(TreeTableModelEvent::RowSelected { id: "b".into() })
            );
        }

        #[test]
        fn a_header_click_sorts_the_sent_nodes_unless_the_app_sorts_them() {
            let mut m = model(vec![leaf("b", "b"), leaf("c", "c"), leaf("a", "a")]);
            let mut state = TreeTableModelState::default();
            assert_eq!(
                run(&m, &mut state, header_click()),
                Handled::Event(TreeTableModelEvent::SortChanged {
                    col: 0,
                    ascending: true
                })
            );
            assert_eq!(shown(&m, &state), vec!["a", "b", "c"]);

            m.sort_override = true;
            m.nodes = vec![leaf("c", "c"), leaf("a", "a"), leaf("b", "b")];
            assert_eq!(shown(&m, &state), vec!["c", "a", "b"]);
        }

        #[test]
        fn the_user_selection_stands_until_the_app_changes_selected_id() {
            let mut m = model(vec![leaf("a", "a"), leaf("b", "b"), leaf("c", "c")]);
            m.selected_id = Some("a".into());
            let mut state = TreeTableModelState::default();
            let _ = run(&m, &mut state, key(Key::Named(NamedKey::Down)));
            assert_eq!(m.selection(&state), Some(&"b".to_string()));

            m.selected_id = Some("c".into());
            assert_eq!(m.selection(&state), Some(&"c".to_string()));
            assert_eq!(
                run(&m, &mut state, key(Key::Named(NamedKey::Up))),
                Handled::Event(TreeTableModelEvent::RowSelected { id: "b".into() })
            );
        }

        #[test]
        fn ctrl_click_grows_the_multi_selection_and_the_app_can_override_it() {
            let mut m = model(vec![leaf("a", "a"), leaf("b", "b"), leaf("c", "c")]);
            m.selection_mode = SelectionMode::Multi;
            let mut state = TreeTableModelState::default();

            let click_a = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Left),
                sub: None,
                local: Point::new(2.0, 1.5),
                mods: Modifiers::default(),
            };
            let _ = run(&m, &mut state, click_a);

            let ctrl_click_c = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Left),
                sub: None,
                local: Point::new(2.0, 3.5),
                mods: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            };
            assert_eq!(
                run(&m, &mut state, ctrl_click_c),
                Handled::Event(TreeTableModelEvent::SelectionSet {
                    ids: vec!["a".into(), "c".into()]
                })
            );
            assert_eq!(
                m.selected_ids(&state),
                ["a".to_string(), "c".to_string()].as_slice()
            );

            // The app sending a changed `selected_ids` wins over the
            // user's own set.
            m.selected_ids = vec!["b".into()];
            assert_eq!(m.selected_ids(&state), ["b".to_string()].as_slice());
        }

        #[test]
        fn plain_click_after_ctrl_click_drops_the_stale_multi_selection() {
            let mut m = model(vec![leaf("a", "a"), leaf("b", "b"), leaf("c", "c")]);
            m.selection_mode = SelectionMode::Multi;
            let mut state = TreeTableModelState::default();

            let click_a = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Left),
                sub: None,
                local: Point::new(2.0, 1.5),
                mods: Modifiers::default(),
            };
            let _ = run(&m, &mut state, click_a);

            let ctrl_click_c = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Left),
                sub: None,
                local: Point::new(2.0, 3.5),
                mods: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            };
            let _ = run(&m, &mut state, ctrl_click_c);
            assert_eq!(
                m.selected_ids(&state),
                ["a".to_string(), "c".to_string()].as_slice()
            );

            // A plain click on "b" is a replace gesture: it must drop "a"
            // and "c" from the multi-selection, so only "b" paints
            // selected, not all three.
            let click_b = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Left),
                sub: None,
                local: Point::new(2.0, 2.5),
                mods: Modifiers::default(),
            };
            assert_eq!(
                run(&m, &mut state, click_b),
                Handled::Event(TreeTableModelEvent::RowSelected { id: "b".into() })
            );
            assert_eq!(m.selected_ids(&state), ["b".to_string()].as_slice());
            assert_eq!(m.flatten(Some(&state)).table.selected_indices, vec![1]);
        }

        #[test]
        fn letter_keys_stay_the_apps() {
            let m = model(vec![leaf("a", "a")]);
            let mut state = TreeTableModelState::default();
            assert_eq!(run(&m, &mut state, key(Key::Char('x'))), Handled::Ignored);
        }

        #[test]
        fn striped_flag_reaches_the_flattened_table() {
            let mut m = model(vec![leaf("a", "a")]);
            assert!(!m.flatten(None).table.striped);
            m.striped = true;
            assert!(m.flatten(None).table.striped);
        }

        #[test]
        fn cell_padding_x_reaches_the_flattened_table_before_and_after_an_event() {
            let mut m = model(vec![leaf("a", "a")]);
            assert_eq!(m.flatten(None).table.cell_padding_x, None);
            m.cell_padding_x = Some(2.0);
            assert_eq!(m.flatten(None).table.cell_padding_x, Some(2.0));
            let mut state = TreeTableModelState::default();
            let _ = run(&m, &mut state, key(Key::Named(NamedKey::Down)));
            assert_eq!(m.flatten(Some(&state)).table.cell_padding_x, Some(2.0));
        }

        /// A right-aligned `Size` cell followed by `Kind` paints the two
        /// texts with only the column separator between them;
        /// `cell_padding_x = 1.0` pads both sides of every cell, adding a
        /// blank cell before and after that separator.
        #[cfg(feature = "tui")]
        #[test]
        fn cell_padding_x_separates_a_right_aligned_column_from_the_next_on_tui() {
            use crate::primitive::PaintEnv;
            use crate::style::Style;
            use crate::theme::Theme;

            fn painted_row(cell_padding_x: Option<f32>) -> String {
                let mut m = model(vec![TreeTableNodeData::leaf(
                    "f",
                    vec![
                        StyledText::plain("file"),
                        StyledText::plain("5"),
                        StyledText::plain("BCSV"),
                    ],
                )]);
                m.columns = vec![
                    Column {
                        detail: None,
                        title: "Name".into(),
                        width: ColumnWidth::Flex(1.0),
                        align: ColumnAlign::Left,
                    },
                    Column {
                        detail: None,
                        title: "Size".into(),
                        width: ColumnWidth::Native(6.0),
                        align: ColumnAlign::Right,
                    },
                    Column {
                        detail: None,
                        title: "Kind".into(),
                        width: ColumnWidth::Native(10.0),
                        align: ColumnAlign::Left,
                    },
                ];
                m.cell_padding_x = cell_padding_x;
                let state = TreeTableModelState::default();
                let layout = Primitive::layout(
                    &m,
                    &LayoutCtx::new(1.0, 1.0, false),
                    Rect::new(0.0, 0.0, 40.0, 6.0),
                );
                let area = ratatui::layout::Rect::new(0, 0, 40, 6);
                let mut buf = ratatui::buffer::Buffer::empty(area);
                let (theme, style) = (Theme::default(), Style::default());
                let env = PaintEnv::new(&theme, &style).with_widget_state(Some(&state));
                Primitive::paint_cells(
                    &m,
                    &layout,
                    &mut crate::tui::BufferCellSurface::new(&mut buf),
                    &env,
                );
                (0..area.height)
                    .map(|y| {
                        (0..area.width)
                            .map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' '))
                            .collect::<String>()
                    })
                    .find(|row| row.contains("BCSV"))
                    .expect("the body row paints its Kind cell")
            }

            fn gap(row: &str) -> usize {
                let chars: Vec<char> = row.chars().collect();
                let size = chars.iter().position(|&c| c == '5').expect("Size cell");
                let kind = chars.iter().position(|&c| c == 'B').expect("Kind cell");
                kind - size
            }
            let flush = painted_row(None);
            let padded = painted_row(Some(1.0));
            assert_eq!(
                gap(&padded),
                gap(&flush) + 2,
                "one cell of padding on each side widens the gap by two cells:\n{flush}\n{padded}"
            );
        }

        #[test]
        fn min_total_width_and_h_scroll_reach_the_flattened_table() {
            let mut m = model(vec![leaf("a", "a")]);
            assert_eq!(m.flatten(None).table.min_total_width, None);
            assert_eq!(m.flatten(None).table.h_scroll, 0.0);
            m.min_total_width = Some(90.0);
            m.h_scroll = 5.0;
            assert_eq!(m.flatten(None).table.min_total_width, Some(90.0));
            assert_eq!(m.flatten(None).table.h_scroll, 5.0);
        }

        #[test]
        fn min_total_width_and_h_scroll_survive_a_synced_state() {
            let mut m = model(vec![leaf("a", "a")]);
            m.min_total_width = Some(90.0);
            m.h_scroll = 5.0;
            let mut state = TreeTableModelState::default();
            // Any event syncs the controller from the descriptor.
            let _ = run(&m, &mut state, key(Key::Named(NamedKey::Down)));
            let table = m.flatten(Some(&state));
            assert_eq!(table.table.min_total_width, Some(90.0));
            assert_eq!(table.table.h_scroll, 5.0);
        }

        // ── `expanded` ──────────────────────────────────────────────────

        #[test]
        fn expanded_field_shows_already_loaded_children_before_any_event() {
            let mut m = model(vec![branch("src", "src", vec![leaf("main", "main.rs")])]);
            m.expanded = vec!["src".into()];
            assert_eq!(
                shown(&m, &TreeTableModelState::default()),
                vec!["src", "main.rs"]
            );
        }

        #[test]
        fn the_user_collapse_stands_until_the_app_changes_expanded() {
            let mut m = model(vec![branch("src", "src", vec![leaf("main", "main.rs")])]);
            m.selected_id = Some("src".into());
            m.expanded = vec!["src".into()];
            let mut state = TreeTableModelState::default();
            assert_eq!(shown(&m, &state), vec!["src", "main.rs"]);

            let _ = run(&m, &mut state, key(Key::Char(' ')));
            assert_eq!(shown(&m, &state), vec!["src"]);

            // A later sync with the same `expanded` doesn't snap the user's
            // collapse back open.
            let _ = run(&m, &mut state, key(Key::Char('q')));
            assert_eq!(shown(&m, &state), vec!["src"]);

            // Only a changed `expanded` re-opens it.
            m.expanded = vec!["src".into(), "nope".into()];
            let _ = run(&m, &mut state, key(Key::Char('q')));
            assert_eq!(shown(&m, &state), vec!["src", "main.rs"]);
        }

        #[test]
        fn expanded_field_requests_children_for_a_lazy_node_without_a_chevron_click() {
            let mut m = model(vec![lazy("remote", "remote/")]);
            m.expanded = vec!["remote".into()];
            let mut state = TreeTableModelState::default();
            let _ = run(&m, &mut state, key(Key::Named(NamedKey::Down)));
            let lay = layout(&m, &state);
            assert_eq!(
                Interactive::data_requested(&m, &mut state, &lay),
                Some(crate::UiEvent::TreeTableModel(
                    m.id,
                    TreeTableModelEvent::ChildrenRequested {
                        id: "remote".into()
                    }
                ))
            );
            // Already requested once -- asking again is a no-op, not a
            // second `ChildrenRequested`.
            assert_eq!(Interactive::data_requested(&m, &mut state, &lay), None);
        }

        // ── `items_window` ───────────────────────────────────────────────

        #[test]
        fn items_window_requests_the_next_slice_once_scrolled_to_the_loaded_edge() {
            let nodes: Vec<TreeTableNodeData> = (0..30)
                .map(|i| leaf(&i.to_string(), &i.to_string()))
                .collect();
            let mut m = model(nodes);
            m.items_window = Some(ItemsWindow::new(0, 50_000));
            let mut state = TreeTableModelState::default();
            // Any event forces a sync, standing in for the host's first
            // render. Selection-driven navigation never scrolls past the
            // last *loaded* row (there is nothing loaded to land on past
            // it), so the falls-short scroll this test needs comes from a
            // host-driven scroll instead — independent of selection, since
            // the real collection (50,000 rows) is far bigger than the 30
            // loaded here.
            let _ = run(&m, &mut state, key(Key::Named(NamedKey::Down)));
            state.controller.as_mut().unwrap().set_scroll_offset(28);
            let lay = layout(&m, &state);
            let requested = Interactive::data_requested(&m, &mut state, &lay);
            match requested {
                Some(crate::UiEvent::RowsRequested { id, start, count }) => {
                    assert_eq!(id, m.id);
                    // Only the 30 loaded nodes plus a viewport's worth of
                    // margin, not anywhere near the 50,000-row total.
                    assert!(count < 200, "bounded by the viewport: {count}");
                    assert!(start < 50_000);
                }
                other => panic!("expected RowsRequested, got {other:?}"),
            }
            // Asking again against the same, unanswered window is a no-op.
            assert_eq!(Interactive::data_requested(&m, &mut state, &lay), None);
        }

        #[test]
        fn children_window_requested_surfaces_through_the_model() {
            let children: Vec<TreeTableNodeData> = (0..30)
                .map(|i| leaf(&i.to_string(), &i.to_string()))
                .collect();
            let section = TreeTableNodeData::windowed_branch(
                "section",
                vec![StyledText::plain("section")],
                ItemsWindow::new(0, 50_000),
                children,
            );
            let mut m = model(vec![section]);
            m.expanded = vec!["section".into()];
            let mut state = TreeTableModelState::default();
            // A sync (any event) stands in for the host's first render.
            let _ = run(&m, &mut state, key(Key::Named(NamedKey::Down)));
            state.controller.as_mut().unwrap().set_scroll_offset(28);
            let lay = layout(&m, &state);
            let requested = Interactive::data_requested(&m, &mut state, &lay);
            match requested {
                Some(crate::UiEvent::TreeTableModel(
                    id,
                    TreeTableModelEvent::ChildrenWindowRequested {
                        id: node_id,
                        start,
                        count,
                    },
                )) => {
                    assert_eq!(id, m.id);
                    assert_eq!(node_id, "section");
                    // Only "section"'s own loaded children plus a
                    // viewport's worth of margin, not anywhere near the
                    // 50,000-row total.
                    assert!(count < 200, "bounded by the viewport: {count}");
                    assert!(start < 50_000);
                }
                other => panic!("expected ChildrenWindowRequested, got {other:?}"),
            }
            // Asking again against the same, unanswered window is a no-op.
            assert_eq!(Interactive::data_requested(&m, &mut state, &lay), None);
        }

        /// `section` as the window `[start, start + count)` of `total`
        /// real children.
        fn windowed_section_node(start: usize, count: usize, total: usize) -> TreeTableNodeData {
            TreeTableNodeData::windowed_branch(
                "section",
                vec![StyledText::plain("section")],
                ItemsWindow::new(start, total),
                (start..start + count)
                    .map(|i| leaf(&format!("c{i}"), &format!("child {i}")))
                    .collect(),
            )
        }

        /// The label of the first row `m` paints for `state`.
        fn top_label(m: &TreeTableModel, state: &TreeTableModelState) -> String {
            let lay = layout(m, state);
            let top = lay.table.table.scroll_offset;
            cell_text(lay.table.table.rows[top].cells.first())
        }

        #[test]
        fn the_wheel_scrolls_a_windowed_branch_past_its_loaded_children_and_on_through_each_answer()
        {
            const TOTAL: usize = 10_000;
            let mut m = model(vec![windowed_section_node(0, 30, TOTAL)]);
            m.expanded = vec!["section".into()];
            let mut state = TreeTableModelState::default();
            let _ = run(&m, &mut state, key(Key::Char('q')));
            // Far more wheel travel than the 30 loaded children: each
            // `ChildrenWindowRequested` is answered the way an app does,
            // by re-rendering with the requested slice, and the wheel
            // keeps going.
            let mut answers = 0;
            for _ in 0..200 {
                let _ = run(&m, &mut state, wheel(-3.0));
                let lay = layout(&m, &state);
                if let Some(crate::UiEvent::TreeTableModel(
                    _,
                    TreeTableModelEvent::ChildrenWindowRequested { id, start, count },
                )) = Interactive::data_requested(&m, &mut state, &lay)
                {
                    assert_eq!(id, "section");
                    assert!(count < 200, "bounded by the viewport: {count}");
                    let before = top_label(&m, &state);
                    m.nodes = vec![windowed_section_node(start, count, TOTAL)];
                    // The re-rendered slice paints with the same child at
                    // the top, before and after the next event adopts it.
                    assert_eq!(top_label(&m, &state), before);
                    let _ = run(&m, &mut state, key(Key::Char('q')));
                    assert_eq!(top_label(&m, &state), before);
                    answers += 1;
                }
            }
            assert!(answers > 10, "the wheel kept asking for slices: {answers}");
            // 600 rows of wheel travel reached child ~600 of 10,000 — far
            // past the 30 first loaded — and it paints loaded, not as a
            // placeholder.
            let top = top_label(&m, &state);
            let n: usize = top
                .strip_prefix("child ")
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("top row is a loaded child: {top:?}"));
            assert!(n > 500, "scrolled to child {n}");
            // Never more than the loaded slice and its pads per frame.
            let lay = layout(&m, &state);
            assert!(lay.table.table.rows.len() < 1 + 200 + 2 * WINDOW_PAD_ROWS);
        }

        #[test]
        fn page_down_scrolls_a_windowed_branch_past_its_loaded_children() {
            let mut m = model(vec![windowed_section_node(0, 30, 10_000)]);
            m.expanded = vec!["section".into()];
            m.selected_id = Some("c29".into());
            let mut state = TreeTableModelState::default();
            let _ = run(&m, &mut state, key(Key::Char('q')));
            for _ in 0..5 {
                let _ = run(&m, &mut state, key(Key::Named(NamedKey::PageDown)));
            }
            let scroll = state.controller.as_ref().unwrap().scroll_offset();
            assert!(scroll > 31, "paged past the last loaded child: {scroll}");
            let lay = layout(&m, &state);
            let Some(crate::UiEvent::TreeTableModel(
                _,
                TreeTableModelEvent::ChildrenWindowRequested { start, count, .. },
            )) = Interactive::data_requested(&m, &mut state, &lay)
            else {
                panic!("paging into the pad asks for the children there");
            };
            // Once the app answers with a slice reaching back to the
            // selection, Down selects the next child, now loaded.
            let start = start.min(29);
            m.nodes = vec![windowed_section_node(start, count, 10_000)];
            assert_eq!(
                run(&m, &mut state, key(Key::Named(NamedKey::Down))),
                Handled::Event(TreeTableModelEvent::RowSelected { id: "c30".into() })
            );
        }

        // ── `ContextMenuRequested` / `ColumnResized` ──────────────────────

        #[test]
        fn right_click_reports_the_rows_id_and_position() {
            let m = model(vec![leaf("a", "alpha"), leaf("b", "beta")]);
            let mut state = TreeTableModelState::default();
            // Row 0 is the header; "alpha" paints at y 1..2 and "beta" at
            // y 2..3.
            let position = Point::new(2.0, 2.0);
            let right_click = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Right),
                sub: None,
                local: position,
                mods: Modifiers::default(),
            };
            assert_eq!(
                run(&m, &mut state, right_click),
                Handled::Event(TreeTableModelEvent::ContextMenuRequested {
                    id: "b".into(),
                    col: Some(0),
                    position,
                })
            );
        }

        #[test]
        fn right_click_on_the_header_reports_the_column_and_position() {
            let m = model(vec![leaf("a", "alpha"), leaf("b", "beta")]);
            let mut state = TreeTableModelState::default();
            // Row 0 is the header strip.
            let position = Point::new(2.0, 0.0);
            let right_click = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Right),
                sub: None,
                local: position,
                mods: Modifiers::default(),
            };
            assert_eq!(
                run(&m, &mut state, right_click),
                Handled::Event(TreeTableModelEvent::HeaderContextMenuRequested {
                    col: 0,
                    position,
                })
            );
        }

        #[test]
        fn a_column_divider_drag_reports_on_column_resized() {
            let mut m = model(vec![leaf("a", "alpha"), leaf("b", "beta")]);
            m.columns = vec![
                Column {
                    detail: None,
                    title: "Name".into(),
                    width: crate::primitives::data_table::ColumnWidth::Native(10.0),
                    align: crate::ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "Extra".into(),
                    width: crate::primitives::data_table::ColumnWidth::Native(5.0),
                    align: crate::ColumnAlign::Left,
                },
            ];
            let mut state = TreeTableModelState::default();
            // On this cell-granular layout, column 0's divider grab zone
            // is the one cell its `│` glyph paints at — the last cell of
            // its own resolved width, i.e. `[9, 10)`, not `10.0` itself
            // (column 1's own first cell).
            let press = RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::event::MouseButton::Left),
                sub: None,
                local: Point::new(9.0, 0.0),
                mods: Modifiers::default(),
            };
            assert_eq!(run(&m, &mut state, press), Handled::Consumed);
            let drag = RoutedEvent::Pointer {
                kind: PointerKind::Move,
                sub: None,
                local: Point::new(14.0, 0.0),
                mods: Modifiers::default(),
            };
            assert_eq!(
                run(&m, &mut state, drag),
                Handled::Event(TreeTableModelEvent::ColumnResized {
                    col: 0,
                    overrides: vec![Some(14.0), Some(16.0)],
                })
            );
        }

        // ── `vim_keys` ──────────────────────────────────────────────────

        #[test]
        fn vim_keys_false_disables_the_j_k_shortcuts() {
            let m_no_vim = {
                let mut m = model(vec![leaf("a", "a"), leaf("b", "b")]);
                m.vim_keys = false;
                m
            };
            let mut state = TreeTableModelState::default();
            assert_eq!(
                run(&m_no_vim, &mut state, key(Key::Char('j'))),
                Handled::Ignored
            );

            let m_vim = {
                let mut m = model(vec![leaf("a", "a"), leaf("b", "b")]);
                m.vim_keys = true;
                m
            };
            let mut state = TreeTableModelState::default();
            assert_eq!(
                run(&m_vim, &mut state, key(Key::Char('j'))),
                Handled::Event(TreeTableModelEvent::RowSelected { id: "a".into() })
            );
        }

        // ── `sort` ──────────────────────────────────────────────────────

        #[test]
        fn the_user_sort_stands_until_the_app_changes_sort() {
            let mut m = model(vec![leaf("b", "b"), leaf("a", "a")]);
            m.sort = Some((0, SortDirection::Ascending));
            let mut state = TreeTableModelState::default();
            assert_eq!(shown(&m, &state), vec!["a", "b"]);

            assert_eq!(
                run(&m, &mut state, header_click()),
                Handled::Event(TreeTableModelEvent::SortChanged {
                    col: 0,
                    ascending: false
                })
            );
            assert_eq!(shown(&m, &state), vec!["b", "a"]);

            // The app re-syncs the same `sort`: the user's own click stands.
            let _ = run(&m, &mut state, key(Key::Char('q')));
            assert_eq!(shown(&m, &state), vec!["b", "a"]);

            // Only a changed `sort` wins over it -- reasserting the same
            // value the widget already settled on is a no-op, so flip it
            // first to prove the next, genuinely different value sticks.
            m.sort = Some((0, SortDirection::Descending));
            let _ = run(&m, &mut state, key(Key::Char('q')));
            m.sort = Some((0, SortDirection::Ascending));
            let _ = run(&m, &mut state, key(Key::Char('q')));
            assert_eq!(shown(&m, &state), vec!["a", "b"]);
        }

        // ── `scroll_offset` ─────────────────────────────────────────────

        fn many_leaves(n: usize) -> Vec<TreeTableNodeData> {
            (0..n)
                .map(|i| leaf(&i.to_string(), &i.to_string()))
                .collect()
        }

        fn wheel(dy: f32) -> RoutedEvent {
            RoutedEvent::Wheel {
                dx: 0.0,
                dy,
                local: Point::new(0.0, 0.0),
                mods: Modifiers::default(),
            }
        }

        #[test]
        fn scroll_offset_pins_the_widgets_own_scroll_only_when_it_changes() {
            let mut m = model(many_leaves(20));
            m.scroll_offset = Some(5);
            let mut state = TreeTableModelState::default();
            // Any event forces the first sync, standing in for the host's
            // first render.
            let _ = run(&m, &mut state, key(Key::Char('q')));
            assert_eq!(state.controller.as_ref().unwrap().scroll_offset(), 5);

            // The user scrolls further on their own; the app's next render
            // leaves `scroll_offset` unset (`None`), so the user's own move
            // stands rather than snapping back to 5.
            state.controller.as_mut().unwrap().set_scroll_offset(8);
            m.scroll_offset = None;
            let _ = run(&m, &mut state, key(Key::Char('q')));
            assert_eq!(state.controller.as_ref().unwrap().scroll_offset(), 8);

            // A genuinely different `scroll_offset` from the app still wins
            // over it.
            m.scroll_offset = Some(2);
            let _ = run(&m, &mut state, key(Key::Char('q')));
            assert_eq!(state.controller.as_ref().unwrap().scroll_offset(), 2);
        }

        #[test]
        fn a_wheel_notch_reports_scroll_changed_and_a_no_op_scroll_is_consumed() {
            let m = model(many_leaves(20));
            let mut state = TreeTableModelState::default();

            // Negative `dy` scrolls content down (increases the offset),
            // per `ScrollDelta`'s own sign convention.
            assert_eq!(
                run(&m, &mut state, wheel(-3.0)),
                Handled::Event(TreeTableModelEvent::ScrollChanged { scroll_offset: 3 })
            );
            assert_eq!(state.controller.as_ref().unwrap().scroll_offset(), 3);

            // Scrolling back up past the top clamps at 0 rather than going
            // negative; once there, a further "up" notch is a no-op.
            let _ = run(&m, &mut state, wheel(3.0));
            assert_eq!(state.controller.as_ref().unwrap().scroll_offset(), 0);
            assert_eq!(run(&m, &mut state, wheel(3.0)), Handled::Consumed);
        }
    }
}
