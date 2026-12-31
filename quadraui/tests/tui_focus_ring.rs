#![cfg(feature = "tui")]
//! Black-box `TuiDriver` tests for the focus ring on TUI: a focused button
//! keeps its `[ Label ]` glyphs, the ring fits the button rather than the
//! layout cell it sits in, plain text is not a Tab stop, and a mouse
//! click focuses a widget without drawing the ring (keyboard focus earns
//! it), whether the app declares Tab stops or routes through
//! `AppLogic::frame_tree` alone.
//!
//! The app mirrors the hero counter's shape: a text readout above two
//! buttons, each button laid out in a cell three rows tall and much wider
//! than its label, the equal-share cells the Python and Node `Row` hand it.

use quadraui::tui::testing::{Modifier, TuiDriver};
use quadraui::{
    AppLogic, Backend, Button, FrameTree, NamedKey, Reaction, Rect, ScreenLayout, StyledSpan,
    Surface, TextDisplay, TextDisplayLine, UiEvent, WidgetId,
};

const COLS: u16 = 30;
const ROWS: u16 = 6;
const TEXT: Rect = Rect::new(0.0, 0.0, 30.0, 2.0);
const DEC: Rect = Rect::new(0.0, 2.0, 15.0, 3.0);
const INC: Rect = Rect::new(15.0, 2.0, 15.0, 3.0);

struct Counter {
    count: i32,
    /// Whether the app hands its stops to Tab cycling, or routes its
    /// widgets through `frame_tree` alone.
    tab_stops: bool,
}

impl Counter {
    fn new(tab_stops: bool) -> Self {
        Self {
            count: 0,
            tab_stops,
        }
    }

    fn view(&self) -> ScreenLayout {
        let mut label = TextDisplay::new(WidgetId::new("count"));
        label.lines = vec![TextDisplayLine {
            spans: vec![StyledSpan::plain(format!("Count: {}", self.count))],
            decoration: Default::default(),
            timestamp: None,
        }];
        let mut ui = ScreenLayout::new();
        ui.push(Surface::Widget {
            rect: TEXT,
            widget: Box::new(label),
        });
        ui.push(Surface::Widget {
            rect: DEC,
            widget: Box::new(Button::new(WidgetId::new("dec"), "-")),
        });
        ui.push(Surface::Widget {
            rect: INC,
            widget: Box::new(Button::new(WidgetId::new("inc"), "+")),
        });
        ui
    }
}

impl AppLogic for Counter {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        self.view().draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        self.view().into_frame_tree()
    }

    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        if self.tab_stops {
            self.view().tab_stops()
        } else {
            Vec::new()
        }
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        let _ = backend;
        match event {
            UiEvent::ButtonActivated { widget } if widget.as_str() == "inc" => self.count += 1,
            UiEvent::ButtonActivated { widget } if widget.as_str() == "dec" => self.count -= 1,
            _ => return Reaction::Continue,
        }
        Reaction::Redraw
    }
}

fn row<A: AppLogic>(driver: &TuiDriver<A>, y: u16) -> String {
    driver
        .screen()
        .lines()
        .nth(y as usize)
        .unwrap_or("")
        .to_string()
}

fn underlined<A: AppLogic>(driver: &TuiDriver<A>, x: u16, y: u16) -> bool {
    driver
        .style_at(x, y)
        .is_some_and(|s| s.modifiers.contains(Modifier::UNDERLINED))
}

/// Tab focuses the first button; the ring underlines `[ - ]` and leaves
/// both brackets and the cell's empty rows alone.
#[test]
fn a_focused_button_keeps_both_brackets() {
    let mut driver = TuiDriver::new(Counter::new(true), COLS, ROWS);
    let (_, y) = driver.find("[ - ]").expect("the button paints");
    driver.press_named(NamedKey::Tab);
    driver.render();

    let label_row = y as u16;
    assert!(
        row(&driver, label_row).starts_with("[ - ]"),
        "{}",
        driver.screen()
    );
    for y in 2..5 {
        let r = row(&driver, y);
        assert!(
            !r.contains(['╭', '╮', '╰', '╯', '│']),
            "row {y} carries ring glyphs over the button's cell:\n{}",
            driver.screen()
        );
    }
    assert!(
        (0..5).all(|x| underlined(&driver, x, label_row)),
        "the ring underlines the button's label"
    );
}

/// The ring fits the button's natural size, not the 15-column cell it was
/// laid out in.
#[test]
fn the_ring_fits_the_button_not_its_layout_cell() {
    let mut driver = TuiDriver::new(Counter::new(true), COLS, ROWS);
    let (_, y) = driver.find("[ - ]").expect("the button paints");
    driver.press_named(NamedKey::Tab);
    driver.render();

    let label_row = y as u16;
    assert!(underlined(&driver, 4, label_row));
    assert!(
        (5..15).all(|x| !underlined(&driver, x, label_row)),
        "the ring stops at the button's closing bracket"
    );
}

/// The text readout is not in the Tab order: Tab from nothing lands on
/// the first button.
#[test]
fn plain_text_is_not_a_tab_stop() {
    let mut driver = TuiDriver::new(Counter::new(true), COLS, ROWS);
    let stops = driver.app().view().tab_stops();
    assert!(
        stops.iter().all(|(id, _)| id.as_str() != "count"),
        "{stops:?}"
    );

    driver.press_named(NamedKey::Tab);
    driver.render();
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&WidgetId::new("dec"))
    );
    assert!(
        row(&driver, 0).starts_with("Count: 0"),
        "{}",
        driver.screen()
    );
}

/// A focused button's brackets switch to the accent colour, the half of
/// its focus a glyph/colour comparison (the cross-language parity check)
/// sees.
#[test]
fn a_focused_buttons_brackets_take_the_accent_colour() {
    let mut driver = TuiDriver::new(Counter::new(true), COLS, ROWS);
    let (x, y) = driver.find("[ + ]").expect("the button paints");
    let (bx, by) = (x as u16, y as u16);
    let before = driver.style_at(bx, by).expect("cell").fg;
    driver.click(x + 2.0, y);
    driver.render();
    let after = driver.style_at(bx, by).expect("cell").fg;
    assert_ne!(before, after, "focus recolours the bracket");
    assert_eq!(after, driver.style_at(bx + 4, by).expect("cell").fg);
}

/// A click focuses and activates a button without drawing the ring; the
/// ring is reserved for keyboard focus.
#[test]
fn a_clicked_button_shows_no_ring() {
    let mut driver = TuiDriver::new(Counter::new(true), COLS, ROWS);
    let (x, y) = driver.find("[ + ]").expect("the button paints");
    driver.click(x + 2.0, y);
    driver.render();

    assert_eq!(driver.app().count, 1);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&WidgetId::new("inc"))
    );
    assert!(
        (0..COLS).all(|cx| !underlined(&driver, cx, y as u16)),
        "a click must not draw the ring:\n{}",
        driver.screen()
    );
}

/// An app that routes its widgets through `frame_tree` and declares no
/// `extra_tab_stops` focuses and activates the clicked button, and — as
/// with tab stops — the click draws no ring.
#[test]
fn a_frame_tree_app_click_focuses_without_a_ring() {
    let mut driver = TuiDriver::new(Counter::new(false), COLS, ROWS);
    let (x, y) = driver.find("[ + ]").expect("the button paints");
    driver.click(x + 2.0, y);
    driver.render();

    assert_eq!(driver.app().count, 1);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&WidgetId::new("inc"))
    );
    assert!(
        (0..COLS).all(|cx| !underlined(&driver, cx, y as u16)),
        "a click must not draw the ring:\n{}",
        driver.screen()
    );
}

// ── A focused `Tree` immediately below a filter row (a `SidebarPanel`
// shape: no gap, no reserved margin) ───────────────────────────────────

const SB_COLS: u16 = 40;
const SB_ROWS: u16 = 6;
const SB_FILTER: Rect = Rect::new(0.0, 0.0, 40.0, 1.0);
const SB_TREE: Rect = Rect::new(0.0, 1.0, 40.0, 5.0);

/// A filter `TextInput` row with a `TreeView` painted flush beneath it —
/// the same unpadded stack a `SidebarPanel` body hands its content.
struct SidebarTree;

impl SidebarTree {
    fn tree() -> quadraui::TreeView {
        quadraui::TreeView {
            id: WidgetId::new("tree"),
            rows: vec![
                quadraui::TreeRow {
                    path: vec![0],
                    indent: 0,
                    icon: None,
                    text: quadraui::StyledText::plain("echo"),
                    badge: None,
                    is_expanded: Some(false),
                    decoration: Default::default(),
                    edit: None,
                    actions: Vec::new(),
                },
                quadraui::TreeRow {
                    path: vec![0, 0],
                    indent: 1,
                    icon: None,
                    text: quadraui::StyledText::plain("GET ping"),
                    badge: None,
                    is_expanded: None,
                    decoration: Default::default(),
                    edit: None,
                    actions: Vec::new(),
                },
            ],
            selection_mode: quadraui::SelectionMode::Single,
            selected_path: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            style: quadraui::TreeStyle::default(),
            has_focus: false,
        }
    }

    fn view(&self) -> ScreenLayout {
        let mut ui = ScreenLayout::new();
        ui.push(Surface::Widget {
            rect: SB_FILTER,
            widget: Box::new(quadraui::TextInput::new(WidgetId::new("filter"))),
        });
        ui.push(Surface::Widget {
            rect: SB_TREE,
            widget: Box::new(Self::tree()),
        });
        ui
    }
}

impl AppLogic for SidebarTree {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        self.view().draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        self.view().into_frame_tree()
    }

    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        self.view().tab_stops()
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Redraw
    }
}

/// Clicking the tree's first row (right under the filter row, no
/// reserved gap) focuses and selects it; Tab away and Shift-Tab back
/// brings keyboard focus, and so the ring, to it. The row's own glyphs and the
/// row below's column must survive — the host-drawn ring narrows to the
/// selected row and becomes an underline there rather than a box with no
/// padding to land in.
#[test]
fn a_focused_tree_row_under_a_filter_row_keeps_its_row_and_column() {
    let mut driver = TuiDriver::new(SidebarTree, SB_COLS, SB_ROWS);
    driver.render();

    let row1_before = row(&driver, 2);
    let (x, y) = driver.find("echo").expect("the tree paints its first row");

    driver.click(x, y);
    driver.press_named(NamedKey::Tab);
    driver.press_named(NamedKey::BackTab);
    driver.render();
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&WidgetId::new("tree"))
    );

    assert!(
        row(&driver, 1).contains("echo"),
        "the focused row's own label must survive:\n{}",
        driver.screen()
    );
    assert_eq!(
        row(&driver, 2),
        row1_before,
        "the row below must keep its column — no left-border shift:\n{}",
        driver.screen()
    );
    for y in 1..3 {
        assert!(
            !row(&driver, y).contains(['╭', '╮', '╰', '╯', '│']),
            "row {y} carries ring glyphs over tree content with no padding to hide them in:\n{}",
            driver.screen()
        );
    }
    assert!(
        (0..SB_COLS).any(|x| underlined(&driver, x, 1)),
        "the focused row shows a style-only ring (an underline), not a box:\n{}",
        driver.screen()
    );
}
