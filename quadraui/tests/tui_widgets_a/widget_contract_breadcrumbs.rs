#![cfg(feature = "tui")]
//! Black-box `TuiDriver` test for `Breadcrumbs` on the widget contract:
//! the bar reaches the frame as a type-erased `Surface::Widget`, is
//! painted through `DynWidget::paint_cells` → `Primitive::paint_cells`,
//! and is registered in the app's `FrameTree` so every gesture routes
//! through the shared widget-contract engine — hit test, click-to-focus,
//! `Interactive::handle` — and comes back out as a
//! `UiEvent::Breadcrumbs` this app records.

use quadraui::tui::testing::TuiDriver;
use quadraui::{
    breadcrumbs_part_center, AppLogic, Backend, Breadcrumbs, BreadcrumbsEvent, BreadcrumbsSubPart,
    Crumb, FrameTree, NamedKey, Reaction, Rect, ScreenLayout, Surface, UiEvent, WidgetId,
};

fn bar_id() -> WidgetId {
    WidgetId::new("path:address")
}

fn letters(letters: &[&str]) -> Vec<Crumb> {
    letters.iter().map(|s| Crumb::new(*s)).collect()
}

/// One breadcrumb bar, drawn and routed as a `Surface::Widget`.
/// `events` records every `UiEvent::Breadcrumbs` payload this app has
/// seen.
struct BreadcrumbsApp {
    bar: Breadcrumbs,
    area: Rect,
    events: Vec<BreadcrumbsEvent>,
}

impl BreadcrumbsApp {
    fn new(crumbs: Vec<Crumb>, area: Rect) -> Self {
        Self {
            bar: Breadcrumbs::new(bar_id(), crumbs),
            area,
            events: Vec::new(),
        }
    }
}

impl AppLogic for BreadcrumbsApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: self.area,
            widget: Box::new(self.bar.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.bar.id, self.area, Box::new(self.bar.clone()));
        tree
    }

    /// Makes the bar reachable by Tab before any click has focused it —
    /// the same seam `quadraui::AppLogic::extra_tab_stops`'s own doc
    /// describes a host using to feed a widget-contract widget into
    /// Tab/Shift+Tab cycling.
    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        vec![(self.bar.id, self.area)]
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::Breadcrumbs(widget, ev) = event {
            assert_eq!(widget, bar_id(), "the bar's own id rides the event");
            self.events.push(ev);
        }
        Reaction::Continue
    }
}

const COLS: u16 = 20;
const ROWS: u16 = 3;

fn eight_crumbs() -> Vec<Crumb> {
    letters(&["a", "b", "c", "d", "e", "f", "g", "h"])
}

#[test]
fn clicking_g_emits_crumb_clicked_index_6() {
    // Narrow enough that the strip collapses to `… › g › h` (see
    // `src/primitives/breadcrumbs.rs`'s own
    // `clicking_the_overflow_token_emits_overflow_clicked_with_hidden_indices`
    // for the same budget), so `g` (index 6) is a real visible crumb to
    // click.
    let area = Rect::new(1.0, 1.0, 9.0, 1.0);
    let mut driver = TuiDriver::new(BreadcrumbsApp::new(eight_crumbs(), area), COLS, ROWS);

    let (x, y) = breadcrumbs_part_center(&bar_id(), BreadcrumbsSubPart::Crumb(6))
        .expect("g is visible this frame");
    driver.click(x, y);

    assert_eq!(
        driver.app().events,
        vec![BreadcrumbsEvent::CrumbClicked { index: 6 }]
    );
}

#[test]
fn clicking_the_overflow_token_emits_overflow_clicked_with_hidden_0_through_5() {
    let area = Rect::new(1.0, 1.0, 9.0, 1.0);
    let mut driver = TuiDriver::new(BreadcrumbsApp::new(eight_crumbs(), area), COLS, ROWS);

    let (x, y) = breadcrumbs_part_center(&bar_id(), BreadcrumbsSubPart::Overflow)
        .expect("the overflow token is visible this frame");
    driver.click(x, y);

    match driver.app().events.as_slice() {
        [BreadcrumbsEvent::OverflowClicked { hidden, .. }] => {
            assert_eq!(hidden, &vec![0, 1, 2, 3, 4, 5]);
        }
        other => panic!("expected one OverflowClicked event, got {other:?}"),
    }
}

#[test]
fn clicking_empty_space_emits_edit_requested() {
    // One short crumb in a wide area: most of the bar is empty space.
    let area = Rect::new(1.0, 1.0, 16.0, 1.0);
    let mut driver = TuiDriver::new(BreadcrumbsApp::new(letters(&["a"]), area), COLS, ROWS);

    driver.click(area.x + area.width - 1.0, area.y);

    assert_eq!(driver.app().events, vec![BreadcrumbsEvent::EditRequested]);
}

#[test]
fn right_clicking_a_crumb_emits_crumb_menu_requested() {
    let area = Rect::new(1.0, 1.0, 16.0, 1.0);
    let mut driver = TuiDriver::new(
        BreadcrumbsApp::new(letters(&["a", "b", "c"]), area),
        COLS,
        ROWS,
    );

    let (x, y) =
        breadcrumbs_part_center(&bar_id(), BreadcrumbsSubPart::Crumb(0)).expect("a is visible");
    driver.right_click(x, y);

    match driver.app().events.as_slice() {
        [BreadcrumbsEvent::CrumbMenuRequested { index, .. }] => assert_eq!(*index, 0),
        other => panic!("expected one CrumbMenuRequested event, got {other:?}"),
    }
}

/// Focus, Left/Left, Enter activates the crumb two to the left of the
/// last. The bar is too narrow for all 8 crumbs (`a`-`d` collapse into
/// `…`), but keyboard navigation moves by index regardless of what's
/// painted, so the scenario still only exercises Left/Right/Enter, not
/// overflow.
#[test]
fn focus_left_left_enter_activates_two_crumbs_left_of_the_last() {
    let area = Rect::new(1.0, 1.0, 17.0, 1.0);
    let mut driver = TuiDriver::new(BreadcrumbsApp::new(eight_crumbs(), area), COLS, ROWS);

    driver.press_named(NamedKey::Tab);
    assert!(
        driver.app().events.is_empty(),
        "Tab alone must not activate a crumb"
    );

    driver.press_named(NamedKey::Left);
    driver.press_named(NamedKey::Left);
    driver.press_named(NamedKey::Enter);

    assert_eq!(
        driver.app().events,
        vec![
            BreadcrumbsEvent::FocusMoved { index: 6 },
            BreadcrumbsEvent::FocusMoved { index: 5 },
            BreadcrumbsEvent::CrumbClicked { index: 5 },
        ]
    );
}
