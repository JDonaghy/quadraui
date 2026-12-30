#![cfg(any(feature = "tui", feature = "gtk"))]
//! Black-box tests for a `ToolbarButton::Stack` inside a toolbar `Group`
//! on the widget contract: the bar is painted as a widget through
//! `DrawsPrimitives::draw_dyn`, registered in the app's `FrameTree`, and
//! driven through the real routing engine — no app-side hit-testing. A
//! click on each stacked button must reach the app as that button's own
//! `ToolbarEvent::ButtonClicked`, and hovering one stacked button must
//! repaint only that button's row.

use quadraui::{
    AppLogic, Backend, DrawsPrimitives, FrameTree, Reaction, Rect, Toolbar, ToolbarEvent, UiEvent,
};

#[path = "../examples/common/toolbar_stack_demo.rs"]
#[allow(dead_code)]
mod toolbar_stack_demo;
use toolbar_stack_demo::ToolbarStackDemo;

/// The demo's ribbon bar, painted and routed as a plain widget.
struct StackBarApp {
    bar: Toolbar,
    rect: Rect,
    events: Vec<UiEvent>,
}

impl StackBarApp {
    fn new(rect: Rect) -> Self {
        Self {
            bar: ToolbarStackDemo::new().toolbar(),
            rect,
            events: Vec::new(),
        }
    }

    /// The id of the last button the routed events report clicked.
    fn last_clicked(&self) -> Option<String> {
        self.events.iter().rev().find_map(|e| match e {
            UiEvent::Toolbar(_, ToolbarEvent::ButtonClicked { id, .. }) => {
                Some(id.as_str().to_string())
            }
            _ => None,
        })
    }
}

impl AppLogic for StackBarApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        backend.draw_dyn(self.rect, &self.bar, &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.bar.id, self.rect, Box::new(self.bar.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        self.events.push(event);
        Reaction::Continue
    }
}

const STACKED: [(&str, &str); 7] = [
    ("Cut", "demo:cut"),
    ("Copy", "demo:copy"),
    ("Painter", "demo:painter"),
    ("Bold", "demo:bold"),
    ("Italic", "demo:italic"),
    ("Underline", "demo:underline"),
    ("Strike", "demo:strike"),
];

#[cfg(feature = "tui")]
mod tui {
    use super::*;
    use quadraui::tui::testing::TuiDriver;

    /// Four rows: three stacked rows plus the caption row.
    const RECT: Rect = Rect::new(0.0, 0.0, 80.0, 4.0);

    #[test]
    fn tui_clicking_a_stacked_button_routes_its_own_click_event() {
        for (label, id) in STACKED {
            let mut driver = TuiDriver::new(StackBarApp::new(RECT), 80, 6);
            let (x, y) = driver
                .find(label)
                .unwrap_or_else(|| panic!("{label} painted:\n{}", driver.screen()));
            driver.click(x, y);
            assert_eq!(
                driver.app().last_clicked().as_deref(),
                Some(id),
                "a click on {label} routes {id}:\n{}",
                driver.screen()
            );
        }
    }

    #[test]
    fn tui_hovering_a_stacked_button_tints_only_its_own_row() {
        let mut driver = TuiDriver::new(StackBarApp::new(RECT), 80, 6);
        let bg_at = |d: &TuiDriver<StackBarApp>, label: &str| {
            let (x, y) = d.find(label).expect("painted");
            d.style_at(x as u16, y as u16).expect("cell").bg
        };
        let (cut_rest, copy_rest) = (bg_at(&driver, "Cut"), bg_at(&driver, "Copy"));
        let (x, y) = driver.find("Copy").expect("Copy painted");
        driver.mouse_move(x, y);
        assert_ne!(bg_at(&driver, "Copy"), copy_rest, "hovered Copy tints");
        assert_eq!(bg_at(&driver, "Cut"), cut_rest, "Cut above it does not");
    }
}

#[cfg(feature = "gtk")]
mod gtk {
    use super::*;
    use quadraui::gtk::testing::GtkDriver;

    const RECT: Rect = Rect::new(0.0, 0.0, 700.0, 120.0);

    #[test]
    fn gtk_clicking_a_stacked_button_routes_its_own_click_event() {
        for (label, id) in STACKED {
            let mut driver = GtkDriver::new(StackBarApp::new(RECT), 720, 140);
            let (x, y) = driver
                .find(label)
                .unwrap_or_else(|| panic!("{label} painted: {:?}", driver.painted_texts()));
            driver.click(x, y);
            assert_eq!(
                driver.app().last_clicked().as_deref(),
                Some(id),
                "a click on {label} routes {id}"
            );
        }
    }
}
