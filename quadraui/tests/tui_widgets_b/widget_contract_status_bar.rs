#![cfg(feature = "tui")]
//! Black-box `TuiDriver` test for `StatusBar` on the widget contract: the
//! bar reaches the frame as a type-erased `Surface::Widget`, is painted
//! through `DynWidget::paint` → `Primitive::paint_cells`, and is
//! registered in the app's `FrameTree` so input routes through the shared
//! widget-contract engine — `UiEvent` into
//! `quadraui::runtime::preprocess_event`'s routing step (hit test,
//! pointer capture, `Interactive::handle`) and back out as the
//! `UiEvent::StatusBar(_, StatusBarEvent::SegmentClicked { .. })` this
//! test's own `AppLogic::handle` records.
//!
//! Never a direct call into `StatusBar::handle`/`Primitive::layout` that
//! would skip the routing engine.
//!
//! This is the runtime leg of the event-parity check; the binding-host
//! leg (`quadraui-binding-core`'s `InteractionEngine` painting a
//! `"status_bar"` leaf) lives in that crate's engine tests, and both
//! resolve a click on a clickable segment to the same
//! `UiEvent::StatusBar(bar, SegmentClicked { .. })`. `StatusBar` declares
//! no a11y actions, so there is no `a11y::route_widget_action` leg.
//!
//! ## Exception: the cascading style context
//!
//! The `style_context` module at the bottom is the one deliberate
//! exception to the "never a direct call" rule above — see
//! `widget_contract_toolbar.rs`'s own module doc for why: `Backend
//! ::draw_dyn` always builds `PaintEnv::new` with the empty default
//! `StyleContext`, and there is no `AppLogic`/`FrameTree` hook to attach
//! a non-empty one to a pushed `Surface::Widget`. Painting carries no
//! click/key dispatch of its own, so there is no routing step to skip
//! here either.

use quadraui::tui::testing::TuiDriver;
use quadraui::{
    AppLogic, Backend, Color, FrameTree, Reaction, Rect, ScreenLayout, StatusBar, StatusBarEvent,
    StatusBarSegment, Surface, UiEvent, WidgetId,
};

const COLS: u16 = 40;
const ROWS: u16 = 6;
/// The bar occupies the screen's bottom row — a non-zero origin, so a
/// click's bar-local translation is actually exercised.
const AREA: Rect = Rect::new(0.0, (ROWS - 1) as f32, COLS as f32, 1.0);

const MODE: &str = "NORMAL";
const PLAIN: &str = " main.rs ";
const CURSOR: &str = " 1:1 ";

fn mode_id() -> WidgetId {
    WidgetId::new("status:mode")
}

fn cursor_id() -> WidgetId {
    WidgetId::new("status:cursor")
}

fn segment(text: &str, action: Option<WidgetId>) -> StatusBarSegment {
    StatusBarSegment {
        text: text.to_string(),
        fg: Color::rgb(230, 230, 230),
        bg: Color::rgb(40, 80, 120),
        bold: false,
        action_id: action,
    }
}

/// One status bar routed through the generic `Interactive`/`FrameTree`
/// engine, plus a log of what the app saw.
struct StatusBarApp {
    bar: StatusBar,
    clicked: Vec<WidgetId>,
    events: Vec<UiEvent>,
}

impl StatusBarApp {
    fn new() -> Self {
        Self {
            bar: StatusBar {
                id: WidgetId::new("status:editor"),
                left_segments: vec![segment(MODE, Some(mode_id())), segment(PLAIN, None)],
                right_segments: vec![segment(CURSOR, Some(cursor_id()))],
            },
            clicked: Vec::new(),
            events: Vec::new(),
        }
    }
}

impl AppLogic for StatusBarApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: AREA,
            widget: Box::new(self.bar.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.bar.id, AREA, Box::new(self.bar.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::StatusBar(_, StatusBarEvent::SegmentClicked { id }) = &event {
            self.clicked.push(*id);
        }
        self.events.push(event);
        Reaction::Redraw
    }
}

/// Press and release the left button on the first cell of `label`'s
/// painted run — the status bar only activates a segment when the press
/// and the release land on the same one.
fn click_segment(driver: &mut TuiDriver<StatusBarApp>, label: &str) {
    let bounds = driver
        .find_bounds(label)
        .unwrap_or_else(|| panic!("{label} on screen"));
    let (x, y) = (bounds.x + 0.5, bounds.y);
    driver.mouse_down(x, y);
    driver.mouse_up(x, y);
}

#[test]
fn surface_widget_status_bar_paints_both_segment_groups() {
    let driver = TuiDriver::new(StatusBarApp::new(), COLS, ROWS);

    assert!(driver.screen_contains(MODE), "{}", driver.screen());
    assert!(driver.screen_contains("main.rs"), "{}", driver.screen());
    assert!(driver.screen_contains("1:1"), "{}", driver.screen());

    // The left group starts flush at the bar's own left edge and the right
    // group is right-aligned against its right edge — both on the bar's
    // own row, not anywhere else on screen.
    let mode = driver.find_bounds(MODE).expect("mode segment on screen");
    assert_eq!(mode.x, 0.0, "{}", driver.screen());
    assert_eq!(mode.y, AREA.y, "{}", driver.screen());

    let cursor = driver.find_bounds("1:1").expect("cursor segment on screen");
    assert_eq!(cursor.y, AREA.y, "{}", driver.screen());
    assert!(
        cursor.x + cursor.width >= COLS as f32 - 1.0,
        "the right group should sit against the bar's right edge: {}",
        driver.screen()
    );
}

#[test]
fn clicking_a_clickable_segment_reports_that_segment() {
    let mut driver = TuiDriver::new(StatusBarApp::new(), COLS, ROWS);

    click_segment(&mut driver, MODE);

    assert_eq!(driver.app().clicked, vec![mode_id()]);
}

/// Each group resolves its own segment — the right group's bar-local
/// offset has to survive the round trip for this to land on `cursor`
/// rather than on `mode`.
#[test]
fn clicking_the_right_group_reports_the_right_groups_segment() {
    let mut driver = TuiDriver::new(StatusBarApp::new(), COLS, ROWS);

    click_segment(&mut driver, "1:1");

    assert_eq!(driver.app().clicked, vec![cursor_id()]);
}

#[test]
fn clicking_a_segment_with_no_action_id_reports_nothing() {
    let mut driver = TuiDriver::new(StatusBarApp::new(), COLS, ROWS);

    click_segment(&mut driver, "main.rs");

    assert!(
        driver.app().clicked.is_empty(),
        "a non-clickable segment must not report a click: {:?}",
        driver.app().clicked
    );
}

/// A press that drifts off its segment before the release activates
/// nothing — the release still reaches the bar (it captured the pointer),
/// it just resolves to a different segment.
#[test]
fn a_press_released_on_another_segment_reports_nothing() {
    let mut driver = TuiDriver::new(StatusBarApp::new(), COLS, ROWS);
    let mode = driver.find_bounds(MODE).expect("mode segment on screen");
    let cursor = driver.find_bounds("1:1").expect("cursor segment on screen");

    driver.mouse_down(mode.x + 0.5, mode.y);
    driver.mouse_up(cursor.x + 0.5, cursor.y);

    assert!(
        driver.app().clicked.is_empty(),
        "a press that drifts off its segment must activate nothing: {:?}",
        driver.app().clicked
    );
}

/// A press anywhere above the bar's own row never reaches it — the plain
/// mouse event still bubbles to the app.
#[test]
fn a_press_outside_the_bar_bubbles_to_the_app_unclaimed() {
    let mut driver = TuiDriver::new(StatusBarApp::new(), COLS, ROWS);

    driver.mouse_down(2.0, 0.0);
    driver.mouse_up(2.0, 0.0);

    assert!(driver.app().clicked.is_empty());
    assert!(
        driver.app().events.iter().any(|e| matches!(
            e,
            UiEvent::MouseDown { position, .. } if position.y == 0.0
        )),
        "the plain mouse-down must bubble to the app: {:?}",
        driver.app().events
    );
}

/// The runtime leg of the event parity: a mouse click on a clickable
/// segment resolves to exactly the event the binding-host leg asserts.
#[test]
fn a_mouse_click_on_a_segment_matches_the_parity_event() {
    let mut driver = TuiDriver::new(StatusBarApp::new(), COLS, ROWS);

    click_segment(&mut driver, MODE);

    let bar_id = driver.app().bar.id;
    let bar_events: Vec<&UiEvent> = driver
        .app()
        .events
        .iter()
        .filter(|e| matches!(e, UiEvent::StatusBar(..)))
        .collect();
    assert_eq!(
        bar_events,
        vec![&UiEvent::StatusBar(
            bar_id,
            StatusBarEvent::SegmentClicked { id: mode_id() }
        )]
    );
}

// ── Cascading style context (#3731) ─────────────────────────────────────────

mod style_context {
    use quadraui::primitives::status_bar::StatusBarPrimitiveLayout;
    use quadraui::tui::{ratatui_color, BufferCellSurface};
    use quadraui::{Color, PaintEnv, Primitive, Rect, Style, StyleContext, Theme, WidgetId};

    use super::{segment, StatusBar};

    const AREA: Rect = Rect::new(0.0, 0.0, 12.0, 1.0);

    fn empty_bar() -> StatusBar {
        StatusBar {
            id: WidgetId::new("status:ctx"),
            left_segments: Vec::new(),
            right_segments: Vec::new(),
        }
    }

    fn layout(bar: &StatusBar) -> StatusBarPrimitiveLayout {
        Primitive::layout(bar, &quadraui::LayoutCtx::new(1.0, 1.0, false), AREA)
    }

    fn paint(bar: &StatusBar, env: &PaintEnv) -> ratatui::buffer::Buffer {
        let cell_area = ratatui::layout::Rect::new(
            AREA.x as u16,
            AREA.y as u16,
            AREA.width as u16,
            AREA.height as u16,
        );
        let mut buf = ratatui::buffer::Buffer::empty(cell_area);
        Primitive::paint_cells(
            bar,
            &layout(bar),
            &mut BufferCellSurface::new(&mut buf),
            env,
        );
        buf
    }

    /// A bar with no segments at all has no explicit colour of its own
    /// anywhere, so the empty-bar wash falls through to the cascading
    /// [`StyleContext::surface`], when one is set.
    #[test]
    fn style_context_surface_becomes_the_empty_bars_background() {
        let style = Style::default();
        let theme = Theme::default();
        let tint = Color::rgb(12, 34, 56);
        let bar = empty_bar();

        let ctx = StyleContext::default().with_surface(tint);
        let buf = paint(&bar, &PaintEnv::new(&theme, &style).with_style_context(ctx));

        assert_eq!(
            buf[(0u16, 0u16)].bg,
            ratatui_color(tint),
            "the empty bar washes with the cascading surface colour"
        );
    }

    /// A bar with at least one segment keeps that segment's own `bg`
    /// regardless of the ambient context — the context only ever
    /// supplies the empty-bar fallback, never overriding an explicit
    /// segment colour.
    #[test]
    fn a_populated_bars_segment_colours_are_unaffected_by_the_context() {
        let style = Style::default();
        let theme = Theme::default();
        let bar = StatusBar {
            id: WidgetId::new("status:ctx"),
            left_segments: vec![segment("NORMAL", None)],
            right_segments: Vec::new(),
        };

        let ctx = StyleContext::default().with_surface(Color::rgb(200, 10, 10));
        let with_context = paint(&bar, &PaintEnv::new(&theme, &style).with_style_context(ctx));
        let without_context = paint(&bar, &PaintEnv::new(&theme, &style));

        assert_eq!(
            with_context, without_context,
            "a populated bar's own segment colours must not be overridden by the context"
        );
    }

    /// The empty `StyleContext` every call site starts from (no ancestor
    /// context set) leaves the empty-bar wash at its pre-existing
    /// [`Theme::background`] default.
    #[test]
    fn the_empty_style_context_leaves_the_empty_bar_at_the_theme_default() {
        let style = Style::default();
        let theme = Theme::default();
        let bar = empty_bar();

        let buf = paint(&bar, &PaintEnv::new(&theme, &style));

        assert_eq!(buf[(0u16, 0u16)].bg, ratatui_color(theme.background));
    }
}
