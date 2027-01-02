//! Backend-agnostic app code for the per-row action button demo
//! ([`tui_tree_row_actions`]) — a sidebar-shaped flat list, painted as a
//! [`quadraui::RowActionTree`], where every row carries one
//! [`quadraui::RowAction`] pin button at its right edge, reported back as
//! [`quadraui::TreeEvent::RowAction`].
//!
//! A click on a row's pin button toggles that row into/out of `pinned`
//! without selecting, activating, or otherwise touching the row itself
//! (`RowAction` is its own event, never folded into `RowClicked`). `v`
//! flips every action's [`quadraui::RowActionVisibility`] between
//! `OnHover` (shown only on the hovered or keyboard-selected row — the
//! default) and `Always` (shown on every row, whether hovered or not).
//!
//! Backend-neutral `AppLogic`, run by both [`tui_tree_row_actions`] and
//! `gtk_tree_row_actions` — `RowActionTree` paints and hit-tests the pin
//! button identically on TUI's cell grid and GTK's pixel surface.
//!
//! Controls:
//! - click a row to select it; arrow keys navigate
//! - click (or Enter while a row's action is visible) the pin button to
//!   toggle that row pinned
//! - `v` toggle always-shown vs on-hover/selection action visibility
//! - `q` / `Esc` quit

use quadraui::{
    AppLogic, Backend, Color, Decoration, DrawsPrimitives, FrameTree, Icon, Key, NamedKey,
    Reaction, Rect, RowAction, RowActionTree, RowActionVisibility, SelectionMode, StatusBar,
    StatusBarSegment, StyledText, TreeEvent, TreePath, TreeRow, TreeRowActions, TreeStyle,
    TreeView, UiEvent, WidgetId,
};
use std::cell::Cell;
use std::collections::HashSet;

const STATUS_BAR_LINES: f32 = 1.0;

/// Project files a sidebar might list — enough rows to show several pin
/// buttons at once with no scrollbar.
const LABELS: [&str; 5] = ["main.rs", "lib.rs", "types.rs", "Cargo.toml", "README.md"];

pub struct TreeRowActionsDemo {
    id: WidgetId,
    pinned: HashSet<usize>,
    selected: Option<TreePath>,
    always_shown: bool,
    /// The last rect `render` painted the tree into — `frame_tree` has no
    /// backend to re-derive the viewport from, so it reads this back
    /// (the same cached-rect pattern `db_client_app`'s own panes use).
    tree_rect: Cell<Option<Rect>>,
}

impl TreeRowActionsDemo {
    pub fn new() -> Self {
        Self {
            id: WidgetId::new("tree-row-actions-demo:tree"),
            pinned: HashSet::new(),
            selected: None,
            always_shown: false,
            tree_rect: Cell::new(None),
        }
    }

    /// Current always-shown flag, for test assertions
    /// (`driver.app().always_shown()`).
    pub fn always_shown(&self) -> bool {
        self.always_shown
    }

    /// Whether row `idx` is currently pinned, for test assertions.
    pub fn is_pinned(&self, idx: usize) -> bool {
        self.pinned.contains(&idx)
    }

    /// The row selected by a row click (not a pin button press), for test
    /// assertions.
    pub fn selected(&self) -> Option<&TreePath> {
        self.selected.as_ref()
    }

    fn visibility(&self) -> RowActionVisibility {
        if self.always_shown {
            RowActionVisibility::Always
        } else {
            RowActionVisibility::OnHover
        }
    }

    fn rows(&self) -> Vec<TreeRow> {
        LABELS
            .iter()
            .enumerate()
            .map(|(i, label)| TreeRow {
                path: vec![i as u16],
                indent: 0,
                icon: None,
                text: StyledText::plain(*label),
                badge: None,
                is_expanded: None,
                decoration: Decoration::Normal,
                edit: None,
            })
            .collect()
    }

    /// One pin/unpin button per row, keyed by the row's path.
    fn row_actions(&self) -> Vec<TreeRowActions> {
        let visibility = self.visibility();
        (0..LABELS.len())
            .map(|i| {
                let pinned = self.pinned.contains(&i);
                TreeRowActions {
                    path: vec![i as u16],
                    actions: vec![RowAction {
                        id: "pin".to_string(),
                        icon: Icon::new("📌", if pinned { "UNPIN" } else { "PIN" }),
                        tooltip: Some(if pinned { "Unpin" } else { "Pin" }.to_string()),
                        visibility,
                    }],
                }
            })
            .collect()
    }

    fn tree(&self) -> RowActionTree {
        RowActionTree {
            tree: TreeView {
                id: self.id,
                rows: self.rows(),
                selection_mode: SelectionMode::Single,
                selected_path: self.selected.clone(),
                scroll_offset: 0,
                items_window: None,
                scroll_px: None,
                style: TreeStyle::default(),
                has_focus: true,
            },
            row_actions: self.row_actions(),
        }
    }

    fn compute_tree_rect(backend: &dyn Backend) -> Rect {
        let vp = backend.viewport();
        let status_h = backend.line_height() * STATUS_BAR_LINES;
        Rect::new(0.0, 0.0, vp.width, (vp.height - status_h).max(0.0))
    }

    fn status_rect(backend: &dyn Backend) -> Rect {
        let vp = backend.viewport();
        let status_h = backend.line_height() * STATUS_BAR_LINES;
        Rect::new(0.0, (vp.height - status_h).max(0.0), vp.width, status_h)
    }

    fn status_bar(&self) -> StatusBar {
        let fg = Color::rgb(220, 220, 220);
        let bg = Color::rgb(40, 40, 60);
        StatusBar {
            id: WidgetId::new("tree-row-actions-demo:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(
                    " pinned={} always_shown={} ",
                    self.pinned.len(),
                    self.always_shown
                ),
                fg,
                bg,
                bold: false,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: " click pin | v=toggle visibility | q=quit ".into(),
                fg,
                bg,
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for TreeRowActionsDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLogic for TreeRowActionsDemo {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let rect = Self::compute_tree_rect(backend);
        self.tree_rect.set(Some(rect));
        let _ = backend.draw_dyn(rect, &self.tree(), &());
        let _ = backend.draw_dyn(Self::status_rect(backend), &self.status_bar(), &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        if let Some(rect) = self.tree_rect.get() {
            tree.push(self.id, rect, Box::new(self.tree()));
        }
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::Tree(id, tree_event) if id == self.id => match tree_event {
                TreeEvent::RowAction { path, action_id } if action_id == "pin" => {
                    if let Some(&idx) = path.first() {
                        let idx = idx as usize;
                        if !self.pinned.remove(&idx) {
                            self.pinned.insert(idx);
                        }
                    }
                    Reaction::Redraw
                }
                TreeEvent::RowClicked { path, .. } | TreeEvent::SelectionChanged { path } => {
                    self.selected = Some(path);
                    Reaction::Redraw
                }
                _ => Reaction::Continue,
            },
            UiEvent::KeyPressed {
                key: Key::Char('v'),
                ..
            } => {
                self.always_shown = !self.always_shown;
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('q') | Key::Named(NamedKey::Escape),
                ..
            } => Reaction::Exit,
            UiEvent::WindowResized { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }
}
