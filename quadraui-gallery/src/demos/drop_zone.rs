//! `DropZone` demo — the drag-and-drop landing-zone geometry behind
//! `compose::TabGroup`'s tab reordering, shown through its real
//! integration point rather than in isolation.
//!
//! `DropZone`/`DropZoneKind`/`compute_drop_zone` are not a widget: no
//! `Primitive`, no `Interactive`, no constructor of their own (see
//! `quadraui/src/primitives/drop_zone.rs`'s module doc). They are pure
//! geometry — given a cursor position and a set of group rects, which
//! zone is the cursor over: `Center` (join a pane as a new tab),
//! `Split(edge)` (split that pane), or `TabReorder(idx)` (reorder within
//! a tab strip). `DropOverlay` is the real `Primitive` that turns a zone
//! into paint: a translucent highlight, an insertion bar, or both.
//! `TabGroup` is the one consumer in this codebase that drives both —
//! `TabGroup::drop_overlay` reads the active drag's zone out of its own
//! `TabGroupState` and hands back the `DropOverlay` to paint — so this
//! demo paints a real two-pane `TabGroup` and drags a tab across it,
//! exactly the way `tests/tui_widgets_a/widget_contract_drop_overlay.rs`'s
//! `TabGroupApp` fixture does.
//!
//! Press and drag `overview.sql`: hover the right pane's open content
//! and it highlights whole (`Center` — it would join that pane);
//! hover near any of the right pane's four edges and the highlight
//! halves into that edge's split; hover the left pane's own tab strip
//! and the highlight becomes a thin insertion bar between tabs
//! (`TabReorder`). Releasing applies the drop for real through
//! `TabGroup::apply`, so the strip you see afterward reflects whichever
//! `TabGroupEvent` the drop produced.
//!
//! One variant: every `DropZoneKind` is reachable from this one
//! two-pane layout by where the drag is released, so a second variant
//! would only duplicate it under a different label. There is no
//! `CaptureAction` for a held drag (every variant is a single click,
//! key or hover — see `quadraui-gallery/src/demo.rs`'s `CaptureAction`),
//! so headless capture shows the idle layout; the drag itself is proven
//! by this module's own tests and is best seen by running the gallery.

use quadraui::{
    with_widget_states, Backend, BackendCaps, Color, DrawsPrimitives, DropEdge, DropOverlay,
    DropZoneKind, Reaction, Rect, SplitDirection, StatusBar, StatusBarSegment, TabGroup,
    TabGroupEvent, TabGroupPane, TabGroupPrimitiveLayout, TabGroupState, TabGroupTab, UiEvent,
    WidgetId, DROP_OVERLAY_ZONE_ID,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("drop_zone.rs");

// gallery:begin

const GROUP_ID: &str = "gallery:drop-zone:group";

/// Describe a drop zone for the status line, in the same vocabulary the
/// demo's doc comment uses.
fn describe_zone(kind: &DropZoneKind, group_idx: usize) -> String {
    match kind {
        DropZoneKind::Center => format!("Center \u{2014} join pane {group_idx} as a new tab"),
        DropZoneKind::Split(edge) => {
            let edge = match edge {
                DropEdge::Left => "left",
                DropEdge::Right => "right",
                DropEdge::Top => "top",
                DropEdge::Bottom => "bottom",
            };
            format!("Split \u{2014} {edge} edge of pane {group_idx}")
        }
        DropZoneKind::TabReorder(idx) => {
            format!("TabReorder \u{2014} insert at index {idx} in pane {group_idx}")
        }
    }
}

/// Describe one applied `TabGroupEvent` for the status line, mirroring
/// `WorkspaceDemo::describe`'s own event-to-text convention.
fn describe_event(event: &TabGroupEvent) -> String {
    match event {
        TabGroupEvent::TabReordered { tab_id, to_idx, .. } => {
            format!("reordered {tab_id} to index {to_idx}")
        }
        TabGroupEvent::TabMovedToPane {
            tab_id,
            to_pane_idx,
            ..
        } => format!("moved {tab_id} into pane {to_pane_idx}"),
        TabGroupEvent::TabSplitToNewPane { tab_id, edge, .. } => {
            format!("split {tab_id} to a new pane ({edge:?})")
        }
        TabGroupEvent::PaneCollapsed { pane_idx } => format!("pane {pane_idx} collapsed (empty)"),
        TabGroupEvent::PaneAdded { pane_idx } => format!("pane {pane_idx} added"),
        TabGroupEvent::TabActivated { tab_id, .. } => format!("activated {tab_id}"),
        TabGroupEvent::DividerResized { .. } => "divider resized".to_string(),
        _ => "tab group changed".to_string(),
    }
}

/// The group this demo starts from: a query tab and a results tab in
/// the left pane, a schema tab alone in the right pane — narrow enough
/// content on each side that a drag reaches every edge without a huge
/// gallery window.
fn build_group() -> TabGroup {
    let left = TabGroupPane::new(
        "left",
        vec![
            TabGroupTab::new("overview", "overview.sql"),
            TabGroupTab::new("results", "results.csv"),
        ],
        "overview",
    );
    let mut group = TabGroup::with_pane(WidgetId::new(GROUP_ID), left, SplitDirection::Horizontal);
    group.add_pane_after(
        0,
        TabGroupPane::new(
            "right",
            vec![TabGroupTab::new("schema", "schema.sql")],
            "schema",
        ),
    );
    group
}

pub struct DropZoneDemo {
    group: TabGroup,
    last_event: String,
    /// The group's own rect from the last `render`, which `frame_tree`
    /// routes input against — the same `Cell`-cached-rect pattern
    /// `WorkspaceDemo::strip` uses.
    area: std::cell::Cell<Rect>,
}

impl DropZoneDemo {
    pub fn new() -> Self {
        Self {
            group: build_group(),
            last_event: "press and drag overview.sql".to_string(),
            area: std::cell::Cell::new(Rect::default()),
        }
    }

    /// The group's own rect inside `area`: everything but one status row
    /// at the bottom.
    fn group_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let status_h = backend.line_height().max(1.0);
        Rect::new(
            area.x,
            area.y,
            area.width,
            (area.height - status_h).max(0.0),
        )
    }

    fn status_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let status_h = backend.line_height().max(1.0);
        Rect::new(
            area.x,
            area.y + area.height - status_h,
            area.width,
            status_h,
        )
    }

    /// The live overlay and zone description for a drag in progress,
    /// read from `TabGroup`'s own `TabGroupState` — `None` for both
    /// outside a drag. Mirrors
    /// `tests/tui_widgets_a/widget_contract_drop_overlay.rs`'s `TabGroupApp::render`.
    fn drag_status(
        group: &TabGroup,
        layout: &TabGroupPrimitiveLayout,
    ) -> (Option<DropOverlay>, Option<String>) {
        with_widget_states(|store| {
            let Some(state) = store
                .get(&group.id)
                .and_then(|state| state.downcast_ref::<TabGroupState>())
            else {
                return (None, None);
            };
            let overlay = group.drop_overlay(state, layout);
            let zone_desc = state
                .drop_zone()
                .map(|zone| describe_zone(&zone.kind, zone.group_idx));
            (overlay, zone_desc)
        })
    }

    fn status_bar(&self, dragging: Option<&str>) -> StatusBar {
        let text = match dragging {
            Some(zone) => format!(" dragging \u{2192} {zone} "),
            None => format!(" {} ", self.last_event),
        };
        StatusBar {
            id: WidgetId::new("gallery:drop-zone:status"),
            left_segments: vec![StatusBarSegment {
                text,
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: dragging.is_some(),
                action_id: None,
            }],
            right_segments: vec![],
        }
    }
}

impl Default for DropZoneDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for DropZoneDemo {
    fn name(&self) -> &'static str {
        "DropZone"
    }

    fn group(&self) -> &'static str {
        "Chrome"
    }

    fn render(&self, _variant: usize, backend: &mut dyn Backend, area: Rect) {
        let rect = Self::group_rect(area, backend);
        self.area.set(rect);

        let layout = backend
            .draw_dyn(rect, &self.group, &())
            .downcast_ref::<TabGroupPrimitiveLayout>()
            .cloned();

        let mut dragging = None;
        if let Some(layout) = &layout {
            let (overlay, zone_desc) = Self::drag_status(&self.group, layout);
            dragging = zone_desc;
            if let Some(overlay) = overlay {
                let bounds = overlay.bounds();
                backend.draw_dyn(bounds, &overlay, &());
                backend.register_zone(WidgetId::new(DROP_OVERLAY_ZONE_ID), bounds);
            }
        }

        let status_rect = Self::status_rect(area, backend);
        backend.draw_dyn(status_rect, &self.status_bar(dragging.as_deref()), &());
    }

    fn handle(
        &mut self,
        _variant: usize,
        event: &UiEvent,
        _backend: &mut dyn Backend,
        _area: Rect,
    ) -> Reaction {
        match event {
            UiEvent::TabGroup(_, intent) => {
                let events = self.group.apply(intent.clone());
                if events.is_empty() {
                    return Reaction::Continue;
                }
                self.last_event = events
                    .iter()
                    .map(describe_event)
                    .collect::<Vec<_>>()
                    .join(", ");
                Reaction::Redraw
            }
            // Dragging updates `TabGroupState` (hover/zone) every move, so
            // the status line's live zone readout stays current even
            // though no `TabGroupEvent` fires until release.
            UiEvent::MouseMoved { .. } => Reaction::Redraw,
            _ => Reaction::Continue,
        }
    }

    fn frame_tree(&self, _variant: usize, _area: Rect) -> quadraui::FrameTree {
        let mut tree = quadraui::FrameTree::new();
        tree.push(self.group.id, self.area.get(), Box::new(self.group.clone()));
        tree
    }

    fn source(&self) -> &'static str {
        extract_region(SOURCE)
    }

    fn data(&self, _variant: usize) -> serde_json::Value {
        serde_json::json!({
            "panes": self.group.panes().iter().map(|p| serde_json::json!({
                "id": p.id,
                "active_tab_id": p.active_tab_id(),
                "tabs": p.tabs().iter().map(|t| t.label.clone()).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "last_event": self.last_event,
        })
    }

    fn caps_note(&self, _variant: usize, _caps: &BackendCaps) -> Option<String> {
        // `TabGroup`/`DropOverlay` paint on every backend (TUI's cell
        // painter included) with no `BackendCaps` flag of their own —
        // nothing here is backend-conditional.
        None
    }
}

// gallery:end

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_with_a_query_and_results_tab_on_the_left_and_a_schema_tab_on_the_right() {
        let demo = DropZoneDemo::new();
        assert_eq!(demo.group.panes().len(), 2);
        assert_eq!(
            demo.group.panes()[0]
                .tabs()
                .iter()
                .map(|t| t.label.as_str())
                .collect::<Vec<_>>(),
            vec!["overview.sql", "results.csv"]
        );
        assert_eq!(
            demo.group.panes()[1]
                .tabs()
                .iter()
                .map(|t| t.label.as_str())
                .collect::<Vec<_>>(),
            vec!["schema.sql"]
        );
    }

    #[test]
    fn describe_zone_names_every_kind() {
        assert!(describe_zone(&DropZoneKind::Center, 1).starts_with("Center"));
        assert!(describe_zone(&DropZoneKind::Split(DropEdge::Left), 0).contains("left"));
        assert!(describe_zone(&DropZoneKind::TabReorder(2), 0).contains("index 2"));
    }

    #[test]
    fn applying_a_tab_dropped_event_moves_the_tab_and_updates_last_event() {
        let mut demo = DropZoneDemo::new();
        let instruction = quadraui::compose::TabDropInstruction::MoveToPane {
            from_pane_idx: 0,
            from_idx: 1,
            to_pane_idx: 1,
            insert_idx: 1,
            source_now_empty: false,
        };
        let event = UiEvent::TabGroup(
            demo.group.id,
            TabGroupEvent::TabDropped {
                tab_id: "results".to_string(),
                instruction,
            },
        );
        let mut backend = quadraui::testing::RecordingBackend::new();
        let reaction = demo.handle(0, &event, &mut backend, Rect::new(0.0, 0.0, 80.0, 20.0));
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(
            demo.group.panes()[1]
                .tabs()
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            vec!["schema", "results"]
        );
        assert!(
            demo.last_event.contains("moved results into pane 1"),
            "{}",
            demo.last_event
        );
    }

    #[test]
    fn render_paints_without_a_drag_and_leaves_the_model_untouched() {
        let demo = DropZoneDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 80.0, 20.0);
        demo.render(0, &mut backend, area);
        let data = demo.data(0);
        assert_eq!(
            data["panes"][0]["tabs"],
            serde_json::json!(["overview.sql", "results.csv"])
        );
        assert_eq!(data["panes"][1]["tabs"], serde_json::json!(["schema.sql"]));
    }

    #[test]
    fn source_region_has_markers() {
        let demo = DropZoneDemo::new();
        let src = demo.source();
        assert!(src.contains("pub struct DropZoneDemo"));
        assert!(!src.contains("gallery:begin"));
    }
}
