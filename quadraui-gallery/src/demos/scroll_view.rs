//! `ScrollView` demo — adapted from
//! `quadraui/examples/common/scroll_view_demo.rs` (wheel + scrollbar-drag
//! input) and the content-painting technique in
//! `quadraui/tests/scroll_view_driver.rs` (rebuild a [`TextDisplay`] each
//! frame from only the rows [`ScrollView::is_visible`] reports, so the
//! view never needs to know what its content actually is).
//!
//! `ScrollView` is the crate's generic scrollable clip region: it tracks
//! offset/clamping/scrollbar-thumb state for content a host lays out
//! itself (a form section, a help panel, a schema browser), unlike
//! `List`/`TreeView`/`DataTable`, which own their own row layout. This
//! demo plays a tall, schema-browser-style list of rows through it —
//! painted via `backend.draw_primitive`, so the scrollbar gutter and
//! thumb are sized correctly on every backend (one cell on TUI, a real
//! pixel gutter on GTK/macOS/Win) without this module re-deriving that
//! math itself.
//!
//! Two variants show the two states [`ScrollView`]'s own tests cover:
//! "Overflowing" (more rows than fit — wheel, arrow/Page/Home/End keys,
//! and a draggable scrollbar thumb all move the offset) and "Fits" (few
//! enough rows that [`ScrollView::layout`] paints no scrollbar at all —
//! the graceful-degradation branch `scroll_view_driver.rs`'s own
//! `content_that_fits_paints_no_scrollbar` asserts on the primitive
//! directly).

use quadraui::primitives::scroll_view::paint_clipped;
use quadraui::primitives::scrollbar::ThumbDrag;
use quadraui::{
    Backend, BackendCaps, Color, Decoration, DrawsPrimitives, MouseButton, PressZone, Reaction,
    Rect, ScrollView, ScrollViewEvent, StatusBar, StatusBarSegment, Style, StyledSpan, TextDisplay,
    TextDisplayLine, UiEvent, WidgetId,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("scroll_view.rs");

/// `Style`'s chrome-metric `token`, floored at the chrome line height on
/// a pixel backend, or the plain chrome line height on TUI's fixed cell
/// grid. Mirrors every other demo's own copy of this carve (e.g.
/// `split.rs`'s own `chrome_strip_height`).
fn chrome_strip_height(backend: &dyn Backend, token: impl Fn(&Style) -> f32) -> f32 {
    let lh = backend.chrome_line_height();
    if lh <= 1.0 {
        backend.snap_height(lh)
    } else {
        backend.snap_height(lh.max(token(&backend.style())))
    }
}

// gallery:begin
/// Rows in the "Overflowing" variant — comfortably more than fit in any
/// reasonably sized Demo-tab pane.
const OVERFLOW_ROWS: usize = 40;
/// Rows in the "Fits" variant — few enough that it never needs a
/// scrollbar at any window size the gallery opens at.
const FIT_ROWS: usize = 3;
/// Wheel notches move three rows at a time, matching most native list
/// widgets' own feel.
const WHEEL_STEP_ROWS: f32 = 3.0;

/// A schema-browser-style row: a table name, tinted by how "hot" it is
/// — the kind of arbitrary, host-owned content `ScrollView` is for.
fn row_text(row: usize) -> String {
    format!("table_{row:02} — {} rows", (row + 1) * 137)
}

fn row_decoration(row: usize) -> Decoration {
    match row % 5 {
        0 => Decoration::Warning,
        _ => Decoration::Normal,
    }
}

/// Wheel/scrollbar/keyboard-driven [`ScrollView`] over a tall list of
/// host-painted rows. Variant 0 overflows its viewport; variant 1 fits
/// inside it with no scrollbar at all.
pub struct ScrollViewDemo {
    scroll_offset: [f32; 2],
    drag: [Option<ThumbDrag>; 2],
    last_action: [String; 2],
}

impl ScrollViewDemo {
    pub fn new() -> Self {
        Self {
            scroll_offset: [0.0, 0.0],
            drag: [None, None],
            last_action: [
                "wheel, drag the thumb, or arrow/Page/Home/End keys".to_string(),
                "fewer rows than fit — no scrollbar to show".to_string(),
            ],
        }
    }

    fn row_count(variant: usize) -> usize {
        if variant == 0 {
            OVERFLOW_ROWS
        } else {
            FIT_ROWS
        }
    }

    fn view_id(variant: usize) -> WidgetId {
        WidgetId::new(format!("gallery:scroll-view:{variant}"))
    }

    /// One row's pitch in this backend's own units — a cell on TUI, a
    /// real line height in pixels on GTK/macOS/Win. Keeping the content
    /// grid in the same unit [`ScrollView::layout`] uses for its own
    /// wheel/key step means a wheel notch and a row always agree.
    fn row_height(backend: &dyn Backend) -> f32 {
        backend.line_height()
    }

    fn content_len(variant: usize, backend: &dyn Backend) -> f32 {
        Self::row_count(variant) as f32 * Self::row_height(backend)
    }

    /// `area`'s content region: everything above the bottom status strip.
    fn content_area(area: Rect, backend: &dyn Backend) -> Rect {
        let status_h = chrome_strip_height(backend, |s| s.status_bar_height);
        Rect::new(
            area.x,
            area.y,
            area.width,
            (area.height - status_h).max(0.0),
        )
    }

    fn status_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let status_h = chrome_strip_height(backend, |s| s.status_bar_height);
        Rect::new(
            area.x,
            area.y + area.height - status_h,
            area.width,
            status_h,
        )
    }

    /// Build a fresh [`ScrollView`] from the current area and the
    /// persisted offset, rather than caching one — the viewport rect
    /// would otherwise go stale across a window resize, same as
    /// `examples/common/scroll_view_demo.rs`'s own `view()`.
    fn view(&self, variant: usize, backend: &dyn Backend, area: Rect) -> ScrollView {
        let mut view = ScrollView::vertical(
            Self::view_id(variant),
            Self::content_area(area, backend),
            Self::content_len(variant, backend),
        );
        view.focused = true;
        view.scroll_offset = self.scroll_offset[variant];
        view.clamp_offset();
        view
    }

    fn status(&self, variant: usize) -> StatusBar {
        StatusBar {
            id: WidgetId::new(format!("gallery:scroll-view:{variant}:status")),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.last_action[variant]),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        }
    }

    fn apply_scroll(
        &mut self,
        variant: usize,
        view: &ScrollView,
        delta: f32,
        row_height: f32,
    ) -> Reaction {
        match view.scroll_by(delta) {
            Some(ScrollViewEvent::Scrolled { offset }) => {
                self.scroll_offset[variant] = offset;
                self.last_action[variant] = format!("scrolled to row {:.0}", offset / row_height);
                Reaction::Redraw
            }
            None => Reaction::Continue,
        }
    }
}

impl Default for ScrollViewDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for ScrollViewDemo {
    fn name(&self) -> &'static str {
        // Not "Scroll View": the gallery's headless capture harness
        // resolves every `CaptureAction::ClickText`/`HoverText` by a
        // first-match substring scan over every painted run on screen —
        // GTK's own leg (`GtkDriver::find_bounds`) scans in *paint*
        // order, not screen position, and the sidebar (this demo's own
        // row among them) paints before the main content pane. `"Scroll
        // View"` contains "View" as a substring, so once this demo sits
        // in the sidebar's "Chrome" group next to `MenuBarDemo`, its own
        // row's text silently wins `MenuBarDemo::capture_action`'s
        // `ClickText("View")` over that demo's real top-level "View"
        // menu — the gallery navigates to this demo instead of opening
        // Menu Bar's dropdown, and the next hover step then fails to
        // find "Export" at all. See `menu_bar.rs`'s own `last_action`
        // hint strings for the same hazard from the other direction.
        "Scroll Region"
    }

    fn group(&self) -> &'static str {
        "Chrome"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["Overflowing", "Fits"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let view = self.view(variant, backend, area);
        let content_area = Self::content_area(area, backend);
        let row_height = Self::row_height(backend);
        let row_count = Self::row_count(variant);

        // The full widget contract: sizes the scrollbar gutter correctly
        // for this backend's units and paints the scrollbar itself,
        // through `Scrollbar`'s own painter — this module never
        // re-derives that geometry.
        let layout = backend.draw_primitive(content_area, &view);

        let mut clip_view = view.clone();
        clip_view.viewport = layout.content;
        let content_rect = layout.content;
        paint_clipped(backend, &clip_view, |backend| {
            let mut display =
                TextDisplay::new(WidgetId::new(format!("gallery:scroll-view:{variant}:rows")));
            for row in 0..row_count {
                let row_top = row as f32 * row_height;
                if !view.is_visible(row_top, row_height) {
                    continue;
                }
                display.append_line(TextDisplayLine {
                    spans: vec![StyledSpan::plain(row_text(row))],
                    decoration: row_decoration(row),
                    timestamp: None,
                });
            }
            backend.draw_dyn(content_rect, &display, &());
        });

        let status_rect = Self::status_rect(area, backend);
        let _ = backend.draw_dyn(status_rect, &self.status(variant), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        backend: &mut dyn Backend,
        area: Rect,
    ) -> Reaction {
        let view = self.view(variant, backend, area);
        let content_area = Self::content_area(area, backend);
        let step = Self::row_height(backend) * WHEEL_STEP_ROWS;

        match event {
            UiEvent::Scroll { delta, .. } => match view.handle_wheel(*delta, step) {
                Some(ScrollViewEvent::Scrolled { offset }) => {
                    self.scroll_offset[variant] = offset;
                    self.last_action[variant] =
                        format!("scrolled to row {:.0}", offset / Self::row_height(backend));
                    Reaction::Redraw
                }
                None => Reaction::Continue,
            },
            UiEvent::KeyPressed { key, modifiers, .. } => {
                match view.handle_key(key, modifiers, Self::row_height(backend)) {
                    Some(ScrollViewEvent::Scrolled { offset }) => {
                        self.scroll_offset[variant] = offset;
                        self.last_action[variant] =
                            format!("scrolled to row {:.0}", offset / Self::row_height(backend));
                        Reaction::Redraw
                    }
                    None => Reaction::Continue,
                }
            }
            UiEvent::MouseDown {
                button: MouseButton::Left,
                position,
                ..
            } => {
                let layout = backend.layout_primitive(content_area, &view);
                let Some(scrollbar) = layout.scrollbar else {
                    return Reaction::Continue;
                };
                if !scrollbar.track.contains(*position) {
                    return Reaction::Continue;
                }
                match scrollbar.press_zone(position.y) {
                    PressZone::Thumb => {
                        self.drag[variant] = Some(ThumbDrag::begin(
                            position.y,
                            view.clamped_offset(),
                            scrollbar.travel(),
                            view.max_offset(),
                        ));
                        self.last_action[variant] = "dragging the scrollbar thumb".to_string();
                        Reaction::Redraw
                    }
                    PressZone::Before => {
                        self.apply_scroll(variant, &view, -step, Self::row_height(backend))
                    }
                    PressZone::After => {
                        self.apply_scroll(variant, &view, step, Self::row_height(backend))
                    }
                }
            }
            UiEvent::MouseMoved { position, buttons } => {
                if !buttons.left {
                    return Reaction::Continue;
                }
                let Some(drag) = &self.drag[variant] else {
                    return Reaction::Continue;
                };
                let Some(new_offset) = drag.offset_at(position.y) else {
                    return Reaction::Continue;
                };
                if new_offset == self.scroll_offset[variant] {
                    return Reaction::Continue;
                }
                self.scroll_offset[variant] = new_offset;
                self.last_action[variant] = format!(
                    "scrolled to row {:.0}",
                    new_offset / Self::row_height(backend)
                );
                Reaction::Redraw
            }
            UiEvent::MouseUp {
                button: MouseButton::Left,
                ..
            } => {
                if self.drag[variant].take().is_some() {
                    Reaction::Redraw
                } else {
                    Reaction::Continue
                }
            }
            _ => Reaction::Continue,
        }
    }

    fn source(&self) -> &'static str {
        extract_region(SOURCE)
    }

    fn data(&self, variant: usize) -> serde_json::Value {
        serde_json::json!({
            "scroll_offset": self.scroll_offset[variant],
            "row_count": Self::row_count(variant),
            "last_action": self.last_action[variant],
        })
    }

    fn caps_note(&self, _variant: usize, _caps: &BackendCaps) -> Option<String> {
        None
    }
}
// gallery:end

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui::testing::RecordingBackend;

    const AREA: Rect = Rect::new(0.0, 0.0, 60.0, 20.0);

    #[test]
    fn overflowing_variant_starts_at_the_top_and_wheel_scrolls_it() {
        let mut demo = ScrollViewDemo::new();
        let mut backend = RecordingBackend::new();
        assert_eq!(demo.scroll_offset[0], 0.0);

        let event = UiEvent::Scroll {
            widget: None,
            delta: quadraui::ScrollDelta::new(0.0, 2.0),
            position: quadraui::Point::new(1.0, 1.0),
        };
        let reaction = demo.handle(0, &event, &mut backend, AREA);
        assert!(matches!(reaction, Reaction::Redraw));
        assert!(demo.scroll_offset[0] > 0.0);
    }

    #[test]
    fn fits_variant_never_scrolls_past_zero() {
        let mut demo = ScrollViewDemo::new();
        let mut backend = RecordingBackend::new();
        let event = UiEvent::Scroll {
            widget: None,
            delta: quadraui::ScrollDelta::new(0.0, 5.0),
            position: quadraui::Point::new(1.0, 1.0),
        };
        let reaction = demo.handle(1, &event, &mut backend, AREA);
        assert!(matches!(reaction, Reaction::Continue));
        assert_eq!(demo.scroll_offset[1], 0.0);
    }

    #[test]
    fn fits_variant_paints_no_scrollbar() {
        let demo = ScrollViewDemo::new();
        let backend = RecordingBackend::new();
        let view = demo.view(1, &backend, AREA);
        let layout = backend.layout_primitive(AREA, &view);
        assert!(layout.scrollbar.is_none());
    }

    #[test]
    fn overflowing_variant_paints_a_scrollbar() {
        let demo = ScrollViewDemo::new();
        let backend = RecordingBackend::new();
        let view = demo.view(0, &backend, AREA);
        let layout = backend.layout_primitive(AREA, &view);
        assert!(layout.scrollbar.is_some());
    }
}
