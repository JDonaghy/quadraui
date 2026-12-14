//! `CommandCenter` demo — the editor title-bar strip: back/forward
//! history arrows plus a clickable search box, sized to its host's
//! title/menu-bar row the same way `MenuBarDemo` sizes `AppMenu`
//! (`resolve_bar_height(backend.chrome_line_height())`).
//!
//! **Distinct from [`super::palette::PaletteDemo`]:** `CommandCenter` is
//! a persistent chrome strip (back arrow / forward arrow / search box),
//! not a popup. A press on its search box only reports
//! [`quadraui::UiEvent::CommandCenterActivated`] — the strip never opens
//! an overlay on its own. `Palette`/`DualModePalette` (see `palette.rs`)
//! is the overlay primitive an app pairs with this strip for an actual
//! Ctrl+K "go to anywhere" popup. This demo's status line says so
//! explicitly when the search box is clicked, so the distinction is
//! visible, not just documented in a doc comment.
//!
//! Variant 0 walks a simulated navigation history — clicking ◀/▶ moves
//! through it, and each arrow disables itself exactly at its end of the
//! history, matching the primitive's own doc example. Variant 1 sets
//! `search_label` to the empty string, which hides the search box
//! outright (`CommandCenter::search_label`'s documented behaviour) —
//! the strip still paints its two arrows and still answers the same
//! history navigation.

use quadraui::{
    resolve_bar_height, Backend, BackendCaps, Color, CommandCenter, CommandCenterHit,
    DrawsPrimitives, MouseButton, Reaction, Rect, StatusBar, StatusBarSegment, UiEvent, WidgetId,
};

use crate::demo::{extract_region, CaptureAction, Demo};

const SOURCE: &str = include_str!("command_center.rs");

// gallery:begin
/// A simulated browse history — the rows a connections-tree app might
/// push as the user opens tables and query results, in visiting order.
const HISTORY: &[&str] = &[
    "Connections",
    "public.customers",
    "public.orders",
    "Query Result #1",
];

pub struct CommandCenterDemo {
    position: usize,
    status: String,
}

impl CommandCenterDemo {
    pub fn new() -> Self {
        Self {
            // Start in the middle of the history so both arrows are
            // enabled from the first paint.
            position: 1,
            status: "click ◀ / ▶ to browse history, or the search box".into(),
        }
    }

    fn current(&self) -> &'static str {
        HISTORY[self.position]
    }

    /// Build the strip for `variant`. `back_enabled`/`forward_enabled`
    /// are derived from `position` fresh every call — this primitive has
    /// no internal state of its own (`Interactive::State = ()`), so the
    /// host is always the one tracking and recomputing them.
    fn strip(&self, variant: usize) -> CommandCenter {
        CommandCenter {
            id: WidgetId::new("gallery:command-center"),
            back_enabled: self.position > 0,
            forward_enabled: self.position + 1 < HISTORY.len(),
            search_label: if variant == 0 {
                self.current().to_string()
            } else {
                // Empty label: `CommandCenter::layout` reports no
                // `search_bounds` at all, so the strip is arrows-only.
                String::new()
            },
        }
    }

    fn bar_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let h = resolve_bar_height(backend.chrome_line_height());
        Rect::new(area.x, area.y, area.width, h)
    }

    fn status_bar(&self) -> StatusBar {
        StatusBar {
            id: WidgetId::new("gallery:command-center:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.status),
                fg: Color::rgb(220, 220, 220),
                bg: Color::rgb(35, 55, 90),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: format!("  at: {}  ", self.current()),
                fg: Color::rgb(180, 255, 140),
                bg: Color::rgb(30, 80, 30),
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for CommandCenterDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for CommandCenterDemo {
    fn name(&self) -> &'static str {
        "Command Center"
    }

    fn group(&self) -> &'static str {
        "Chrome"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["With search box", "Arrows only (empty search_label)"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let bar_rect = Self::bar_rect(area, backend);
        let _ = backend.draw_dyn(bar_rect, &self.strip(variant), &());

        let status_rect = Rect::new(
            area.x,
            area.y + bar_rect.height,
            area.width,
            bar_rect.height.max(1.0),
        );
        let _ = backend.draw_dyn(status_rect, &self.status_bar(), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        backend: &mut dyn Backend,
        area: Rect,
    ) -> Reaction {
        let bar_rect = Self::bar_rect(area, backend);
        if let UiEvent::MouseDown {
            button: MouseButton::Left,
            position,
            ..
        } = event
        {
            if position.y < bar_rect.y || position.y >= bar_rect.y + bar_rect.height {
                return Reaction::Continue;
            }
            let strip = self.strip(variant);
            // Resolved through the same `Primitive::layout` `render`
            // paints with, so the hit test reads exactly the geometry
            // that was painted, without repainting here (the same
            // pattern `breadcrumbs.rs`/`window_control.rs` use).
            let layout = backend.layout_primitive(bar_rect, &strip);
            let local_x = position.x - bar_rect.x;
            let local_y = position.y - bar_rect.y;
            match layout.hit_test(local_x, local_y) {
                CommandCenterHit::Back if strip.back_enabled => {
                    self.position -= 1;
                    self.status = format!("back — now at '{}'", self.current());
                    return Reaction::Redraw;
                }
                CommandCenterHit::Forward if strip.forward_enabled => {
                    self.position += 1;
                    self.status = format!("forward — now at '{}'", self.current());
                    return Reaction::Redraw;
                }
                CommandCenterHit::SearchBox => {
                    self.status = "search box activated — CommandCenter only reports the \
                                    click; it does not open a popup. Pair it with a \
                                    Palette/DualModePalette overlay for a real Ctrl+K \
                                    \"go to anywhere\" popup."
                        .into();
                    return Reaction::Redraw;
                }
                _ => {}
            }
        }
        Reaction::Continue
    }

    fn source(&self) -> &'static str {
        extract_region(SOURCE)
    }

    fn data(&self, variant: usize) -> serde_json::Value {
        let strip = self.strip(variant);
        serde_json::json!({
            "position": self.position,
            "current": self.current(),
            "back_enabled": strip.back_enabled,
            "forward_enabled": strip.forward_enabled,
            "search_label": strip.search_label,
            "status": self.status,
        })
    }

    fn caps_note(&self, _variant: usize, _caps: &BackendCaps) -> Option<String> {
        None
    }

    fn capture_action(&self, _variant: usize) -> CaptureAction {
        // The strip paints its full look (arrows + search box, or
        // arrows alone) on idle render already — nothing is hidden
        // behind an interaction to open first.
        CaptureAction::None
    }

    fn hover_action(&self, _variant: usize) -> Option<CaptureAction> {
        // Neither the arrows nor the search box paint a distinct hover
        // tint (see `native_surface_paint`/`cell_paint` in
        // `command_center.rs`: colour depends only on `back_enabled`/
        // `forward_enabled`, never on `PaintEnv::is_hovered`), so there
        // is no second, hover-only look to capture here.
        None
    }
}
// gallery:end

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_mid_history_with_both_arrows_enabled() {
        let demo = CommandCenterDemo::new();
        let strip = demo.strip(0);
        assert!(strip.back_enabled);
        assert!(strip.forward_enabled);
        assert_eq!(demo.current(), "public.customers");
    }

    #[test]
    fn variant_one_hides_the_search_box() {
        let demo = CommandCenterDemo::new();
        assert_eq!(demo.strip(0).search_label, "public.customers");
        assert!(demo.strip(1).search_label.is_empty());
    }

    #[test]
    fn clicking_back_then_forward_round_trips_the_position() {
        let mut demo = CommandCenterDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let bar_rect = CommandCenterDemo::bar_rect(area, &backend);
        let strip = demo.strip(0);
        let layout = backend.layout_primitive(bar_rect, &strip);
        let back = layout.back_bounds.expect("back arrow painted");

        let click_back = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: quadraui::Point::new(bar_rect.x + back.x + 1.0, bar_rect.y + back.y),
            modifiers: Default::default(),
        };
        let reaction = demo.handle(0, &click_back, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.position, 0);
        assert!(!demo.strip(0).back_enabled);

        let strip = demo.strip(0);
        let layout = backend.layout_primitive(bar_rect, &strip);
        let forward = layout.forward_bounds.expect("forward arrow painted");
        let click_forward = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: quadraui::Point::new(bar_rect.x + forward.x + 1.0, bar_rect.y + forward.y),
            modifiers: Default::default(),
        };
        let reaction = demo.handle(0, &click_forward, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.position, 1);
    }

    #[test]
    fn clicking_the_search_box_reports_it_is_not_an_overlay() {
        let mut demo = CommandCenterDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let bar_rect = CommandCenterDemo::bar_rect(area, &backend);
        let strip = demo.strip(0);
        let layout = backend.layout_primitive(bar_rect, &strip);
        let search = layout.search_bounds.expect("search box painted");

        let click = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: quadraui::Point::new(bar_rect.x + search.x + 2.0, bar_rect.y + search.y),
            modifiers: Default::default(),
        };
        let reaction = demo.handle(0, &click, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert!(demo.status.contains("does not open a popup"));
    }
}
