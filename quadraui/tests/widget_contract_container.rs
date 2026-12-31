#![cfg(any(feature = "tui", feature = "gtk"))]
//! Black-box paint test for `Container` on the widget contract: a nested
//! `Row > Column > Row > leaf` tree, painted as a single
//! `Surface::Widget` through `DrawsPrimitives::draw_dyn`, lands every
//! leaf's text at the rect `Container::layout` resolved for it — on
//! TUI's cell grid and on GTK's pixel surface, with no app-side
//! placement of its own.

use quadraui::{
    AppLogic, Backend, Child, Container, DrawsPrimitives, Flow, Reaction, Rect, TextDisplay,
    TextDisplayLine, UiEvent, WidgetId,
};

fn leaf(id: &str, text: &str) -> TextDisplay {
    let mut display = TextDisplay::new(WidgetId::new(id));
    display.lines = vec![TextDisplayLine::plain(text)];
    display
}

/// `Row [ Column [ Row [ leaf("TOP") ], leaf("BOTTOM") ], leaf("RIGHT") ]`
/// — three levels of nesting, so a single leaf (`TOP`) is reached through
/// three containers' own layouts before it paints.
fn nested_tree() -> Container {
    let inner_row = Container::new(WidgetId::new("inner_row"), Flow::Row)
        .with_children([Child::new(leaf("top", "TOP"))]);
    let column = Container::new(WidgetId::new("column"), Flow::Column)
        .with_children([Child::new(inner_row), Child::new(leaf("bottom", "BOTTOM"))]);
    Container::new(WidgetId::new("outer_row"), Flow::Row)
        .with_children([Child::new(column), Child::new(leaf("right", "RIGHT"))])
}

struct ContainerApp {
    root: Container,
    rect: Rect,
}

impl AppLogic for ContainerApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        backend.draw_dyn(self.rect, &self.root, &());
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

#[cfg(feature = "tui")]
mod tui {
    use super::*;
    use quadraui::tui::testing::TuiDriver;

    const RECT: Rect = Rect::new(0.0, 0.0, 20.0, 4.0);

    #[test]
    fn tui_paints_every_nested_leaf_at_its_containers_resolved_rect() {
        let driver = TuiDriver::new(
            ContainerApp {
                root: nested_tree(),
                rect: RECT,
            },
            20,
            4,
        );
        let top = driver
            .find("TOP")
            .unwrap_or_else(|| panic!("TOP painted:\n{}", driver.screen()));
        let bottom = driver
            .find("BOTTOM")
            .unwrap_or_else(|| panic!("BOTTOM painted:\n{}", driver.screen()));
        let right = driver
            .find("RIGHT")
            .unwrap_or_else(|| panic!("RIGHT painted:\n{}", driver.screen()));

        // The column stacks `inner_row` (holding TOP) above BOTTOM.
        assert!(
            top.1 < bottom.1,
            "TOP must paint above BOTTOM in the nested column: {}",
            driver.screen()
        );
        // The outer row places the whole column to the left of RIGHT.
        assert!(
            top.0 < right.0 && bottom.0 < right.0,
            "the column must paint left of RIGHT: {}",
            driver.screen()
        );
    }
}

#[cfg(feature = "gtk")]
mod gtk {
    use super::*;
    use quadraui::gtk::testing::GtkDriver;

    const RECT: Rect = Rect::new(0.0, 0.0, 300.0, 120.0);

    #[test]
    fn gtk_paints_every_nested_leaf_at_its_containers_resolved_rect() {
        let driver = GtkDriver::new(
            ContainerApp {
                root: nested_tree(),
                rect: RECT,
            },
            320,
            140,
        );
        let top = driver
            .find("TOP")
            .unwrap_or_else(|| panic!("TOP painted: {:?}", driver.painted_texts()));
        let bottom = driver
            .find("BOTTOM")
            .unwrap_or_else(|| panic!("BOTTOM painted: {:?}", driver.painted_texts()));
        let right = driver
            .find("RIGHT")
            .unwrap_or_else(|| panic!("RIGHT painted: {:?}", driver.painted_texts()));

        assert!(
            top.1 < bottom.1,
            "TOP must paint above BOTTOM in the nested column: {:?}",
            driver.painted_texts()
        );
        assert!(
            top.0 < right.0 && bottom.0 < right.0,
            "the column must paint left of RIGHT: {:?}",
            driver.painted_texts()
        );
    }
}
