//! `Breadcrumbs` demo — a file manager's address bar: a narrow strip
//! painted through the `Breadcrumbs` primitive's own widget contract
//! (`draw_dyn`, hit-tested through `DrawsPrimitives::layout_primitive`,
//! the same pattern `tab_bar.rs`'s own demo uses), deliberately narrow
//! enough that the path overflows and collapses into the `…` token.
//!
//! Two variants show the two overflow policies
//! [`quadraui::BreadcrumbsOverflow`] offers: leading crumbs collapse
//! first (`Left`, an address bar's usual convention, since the current
//! folder matters most), or the first and last crumbs are kept and the
//! crumbs between them collapse first (`Middle`).
//!
//! Clicking a crumb navigates "up" to it (truncating the path there);
//! clicking the `…` token reports how many crumbs it hides; clicking the
//! bar's empty trailing space reports the host's "Go to Folder" hook;
//! right-clicking a crumb reports the sibling-menu hook.

use quadraui::{
    Backend, BackendCaps, Breadcrumbs, BreadcrumbsHit, BreadcrumbsOverflow, Color, Crumb,
    DrawsPrimitives, MouseButton, Reaction, Rect, Style, UiEvent, WidgetId,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("breadcrumbs.rs");

/// `Style`'s chrome-metric `token`, floored at the chrome line height on
/// a pixel backend, or the plain chrome line height on TUI's fixed cell
/// grid. Mirrors every other demo's own copy of this carve (e.g.
/// `tab_bar.rs`'s own `chrome_strip_height`).
fn chrome_strip_height(backend: &dyn Backend, token: impl Fn(&Style) -> f32) -> f32 {
    let lh = backend.chrome_line_height();
    if lh <= 1.0 {
        backend.snap_height(lh)
    } else {
        backend.snap_height(lh.max(token(&backend.style())))
    }
}

// gallery:begin
pub struct BreadcrumbsDemo {
    path: Vec<String>,
    last_action: String,
}

/// A path deep enough to force overflow at the demo's deliberately
/// narrow strip width.
const FULL_PATH: [&str; 6] = ["Users", "jane", "Documents", "Projects", "quadraui", "src"];

impl BreadcrumbsDemo {
    pub fn new() -> Self {
        Self {
            path: FULL_PATH.iter().map(|s| s.to_string()).collect(),
            last_action: "click a crumb, the … token, or empty space".to_string(),
        }
    }

    fn bar(&self, variant: usize) -> Breadcrumbs {
        let overflow = if variant == 0 {
            BreadcrumbsOverflow::Left
        } else {
            BreadcrumbsOverflow::Middle
        };
        let crumbs = self.path.iter().map(|s| Crumb::new(s.clone())).collect();
        let mut bar = Breadcrumbs::new(WidgetId::new("gallery:breadcrumbs"), crumbs);
        bar.overflow = overflow;
        bar.has_focus = true;
        bar
    }

    /// `area`'s top strip. Deliberately narrower than the full path's
    /// natural width (even at the gallery's default window size) so the
    /// `…` token is always on screen to click.
    fn rect(area: Rect, backend: &dyn Backend) -> Rect {
        let h = chrome_strip_height(backend, |s| s.toolbar_height);
        let w = (area.width * 0.5).min(area.width);
        Rect::new(area.x, area.y, w, h)
    }

    fn status(&self) -> quadraui::StatusBar {
        quadraui::StatusBar {
            id: WidgetId::new("gallery:breadcrumbs:status"),
            left_segments: vec![quadraui::StatusBarSegment {
                text: format!(" {} ", self.last_action),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        }
    }

    fn status_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let strip = chrome_strip_height(backend, |s| s.toolbar_height);
        let lh = chrome_strip_height(backend, |s| s.status_bar_height);
        Rect::new(area.x, area.y + strip, area.width, lh)
    }
}

impl Default for BreadcrumbsDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for BreadcrumbsDemo {
    fn name(&self) -> &'static str {
        "Breadcrumbs"
    }

    fn group(&self) -> &'static str {
        "Chrome"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["Left overflow", "Middle overflow"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let rect = Self::rect(area, backend);
        backend.draw_dyn(rect, &self.bar(variant), &());

        let status_rect = Self::status_rect(area, backend);
        let _ = backend.draw_dyn(status_rect, &self.status(), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        backend: &mut dyn Backend,
        area: Rect,
    ) -> Reaction {
        let rect = Self::rect(area, backend);
        match event {
            UiEvent::MouseDown {
                button: button @ (MouseButton::Left | MouseButton::Right),
                position,
                ..
            } => {
                if position.y < rect.y || position.y >= rect.y + rect.height {
                    return Reaction::Continue;
                }
                let local_x = position.x - rect.x;
                let local_y = position.y - rect.y;
                let bar = self.bar(variant);
                // Resolved through the same `Primitive::layout` `render`
                // paints with, so the hit test reads exactly the
                // geometry that was painted, without repainting here.
                let layout = backend.layout_primitive(rect, &bar).layout;
                match (button, layout.hit_test(local_x, local_y)) {
                    (MouseButton::Left, BreadcrumbsHit::Crumb(idx)) => {
                        let name = self.path[idx].clone();
                        self.path.truncate(idx + 1);
                        self.last_action = format!("navigated to {name}");
                        Reaction::Redraw
                    }
                    (MouseButton::Left, BreadcrumbsHit::Overflow) => {
                        self.last_action = format!(
                            "{} hidden crumbs — host opens its own overflow menu",
                            layout.hidden.len()
                        );
                        Reaction::Redraw
                    }
                    (MouseButton::Left, BreadcrumbsHit::Empty) => {
                        self.last_action = "Go to Folder — host swaps in a text field".to_string();
                        Reaction::Redraw
                    }
                    (MouseButton::Right, BreadcrumbsHit::Crumb(idx)) => {
                        self.last_action = format!("sibling menu for {}", self.path[idx]);
                        Reaction::Redraw
                    }
                    _ => Reaction::Continue,
                }
            }
            _ => Reaction::Continue,
        }
    }

    fn source(&self) -> &'static str {
        extract_region(SOURCE)
    }

    fn data(&self, variant: usize) -> serde_json::Value {
        let mut value = serde_json::to_value(self.bar(variant)).unwrap_or(serde_json::Value::Null);
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "last_action".into(),
                serde_json::Value::String(self.last_action.clone()),
            );
        }
        value
    }

    fn caps_note(&self, _variant: usize, _caps: &BackendCaps) -> Option<String> {
        None
    }
}

// gallery:end

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_a_crumb_truncates_the_path() {
        let mut demo = BreadcrumbsDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        // Wide enough that `Left` overflow only hides the very first
        // crumb ("Users"), so crumb 1 ("jane") is still a visible token
        // to click.
        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let rect = BreadcrumbsDemo::rect(area, &backend);
        let bar = demo.bar(0);
        let layout = backend.layout_primitive(rect, &bar).layout;
        let crumb1 = layout
            .tokens
            .iter()
            .find(|t| matches!(t.token, quadraui::BreadcrumbsSubPart::Crumb(1)))
            .expect("crumb 1 is visible");
        let event = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: quadraui::Point::new(
                rect.x + crumb1.bounds.x + 1.0,
                rect.y + crumb1.bounds.y,
            ),
            modifiers: Default::default(),
        };
        let reaction = demo.handle(0, &event, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.path, vec!["Users".to_string(), "jane".to_string()]);
    }

    #[test]
    fn clicking_the_overflow_token_reports_the_hidden_count() {
        let mut demo = BreadcrumbsDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 30.0, 20.0);
        let rect = BreadcrumbsDemo::rect(area, &backend);
        let bar = demo.bar(0);
        let layout = backend.layout_primitive(rect, &bar).layout;
        let overflow = layout.overflow_bounds().expect("narrow bar overflows");
        let event = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: quadraui::Point::new(rect.x + overflow.x, rect.y + overflow.y),
            modifiers: Default::default(),
        };
        let reaction = demo.handle(0, &event, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert!(demo.last_action.contains("hidden crumbs"));
    }
}
