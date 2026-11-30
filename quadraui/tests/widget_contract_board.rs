#![cfg(feature = "tui")]
//! Black-box `TuiDriver` test for `BoardModel` on the widget contract:
//! the board reaches the frame as a type-erased `Surface::Widget`, paints
//! its columns and cards through `Primitive::paint_cells`, and keys and
//! clicks route through `Interactive::handle` back out as the
//! `UiEvent::Board` actions this app records — the host answering each
//! by writing `selected_card_id` back (controlled mode).

#[path = "common/one_widget.rs"]
mod one_widget;

use quadraui::tui::testing::TuiDriver;
use quadraui::{
    BadgeStatus, BoardAction, BoardCard, BoardColumn, BoardModel, CardBadge, MoveDir, Rect,
    UiEvent, WidgetId,
};

const COLS: u16 = 60;
const ROWS: u16 = 16;
const AREA: Rect = Rect::new(1.0, 1.0, 50.0, 13.0);

fn board_id() -> WidgetId {
    WidgetId::new("board:issues")
}

fn card(id: &str, title: &str) -> BoardCard {
    BoardCard {
        id: WidgetId::new(id),
        title: title.to_string(),
        labels: vec![],
        badges: vec![CardBadge {
            label: "T".into(),
            status: BadgeStatus::Passed,
        }],
        hint: None,
    }
}

fn model() -> BoardModel {
    BoardModel {
        id: board_id(),
        columns: vec![
            BoardColumn {
                id: WidgetId::new("col:todo"),
                title: "Todo".to_string(),
                cards: vec![card("card:1", "First card"), card("card:2", "Second card")],
                scroll_offset: 0,
            },
            BoardColumn {
                id: WidgetId::new("col:done"),
                title: "Done".to_string(),
                cards: vec![card("card:3", "Third card")],
                scroll_offset: 0,
            },
        ],
        selected_card_id: None,
        col_scroll_offset: 0,
        has_focus: true,
    }
}

type BoardApp = one_widget::OneWidgetApp<BoardModel>;

fn apply(board: &mut BoardModel, event: &UiEvent) -> bool {
    match event {
        UiEvent::Board(id, action) if *id == board.id => {
            match action {
                BoardAction::SelectCard(card) => board.selected_card_id = Some(*card),
                BoardAction::MoveSelection(dir) => board.move_selection(*dir),
                _ => {}
            }
            true
        }
        _ => false,
    }
}

fn driver() -> TuiDriver<BoardApp> {
    one_widget::driver(model(), AREA, COLS, ROWS, apply)
}

fn board_actions(driver: &TuiDriver<BoardApp>) -> Vec<BoardAction> {
    driver
        .app()
        .events
        .iter()
        .filter_map(|e| match e {
            UiEvent::Board(id, action) if *id == board_id() => Some(action.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn surface_widget_board_paints_column_titles_and_cards() {
    let driver = driver();
    for needle in ["Todo", "Done", "First card", "Second card", "Third card"] {
        assert!(
            driver.screen_contains(needle),
            "{needle}:\n{}",
            driver.screen()
        );
    }
}

#[test]
fn clicking_a_card_selects_it() {
    let mut driver = driver();
    let (x, y) = driver.find("Third card").expect("card painted");
    driver.click(x, y);
    assert_eq!(
        board_actions(&driver),
        vec![BoardAction::SelectCard(WidgetId::new("card:3"))]
    );
}

#[test]
fn keys_route_through_the_focused_board() {
    let mut driver = driver();
    let (x, y) = driver.find("First card").expect("card painted");
    driver.click(x, y);
    driver.type_char('j');
    driver.press_named(quadraui::NamedKey::Enter);
    driver.type_char('G');
    assert_eq!(
        board_actions(&driver),
        vec![
            BoardAction::SelectCard(WidgetId::new("card:1")),
            BoardAction::MoveSelection(MoveDir::Down),
            BoardAction::OpenIssue(WidgetId::new("card:2")),
            BoardAction::JumpToBottom,
        ]
    );
}

/// A card can be `selected_card_id` without the board holding keyboard
/// focus (the host's focus moved to a different panel) — the selection
/// highlight (accent border) is painted only while `has_focus` is true,
/// mirroring `ListView::has_focus`.
#[test]
fn unfocused_board_suppresses_the_selection_highlight() {
    let mut focused = model();
    focused.has_focus = true;
    focused.selected_card_id = Some(WidgetId::new("card:1"));
    let driver = one_widget::driver(focused, AREA, COLS, ROWS, apply);
    let title = driver
        .find_bounds("First card")
        .expect("selected card title painted");
    let border_x = title.x as u16 - 1;
    let border_y = title.y as u16 - 1;
    let focused_border = driver
        .style_at(border_x, border_y)
        .expect("selected card's border cell");

    let mut unfocused = model();
    unfocused.has_focus = false;
    unfocused.selected_card_id = Some(WidgetId::new("card:1"));
    let driver = one_widget::driver(unfocused, AREA, COLS, ROWS, apply);
    let unfocused_border = driver
        .style_at(border_x, border_y)
        .expect("selected card's border cell");

    // A non-selected card never gets the accent border regardless of
    // focus — its colour is the baseline the unfocused selected card
    // must match.
    let other_title = driver
        .find_bounds("Third card")
        .expect("other card title painted");
    let plain_border = driver
        .style_at(other_title.x as u16 - 1, other_title.y as u16 - 1)
        .expect("other card's border cell");

    assert_ne!(
        focused_border.fg, unfocused_border.fg,
        "a focused board's selected card must paint a different border colour \
         than an unfocused one"
    );
    assert_eq!(
        unfocused_border.fg, plain_border.fg,
        "an unfocused board's selected card border must match an ordinary, \
         non-selected card's border"
    );
}

#[test]
fn double_click_opens_and_right_click_asks_for_a_context_menu() {
    let mut driver = driver();
    let (x, y) = driver.find("Second card").expect("card painted");
    driver.double_click(x, y);
    driver.right_click(x, y);
    let actions = &board_actions(&driver);
    assert!(
        actions.contains(&BoardAction::OpenIssue(WidgetId::new("card:2"))),
        "{actions:?}"
    );
    assert!(
        actions.iter().any(|a| matches!(
            a,
            BoardAction::ContextMenu(id, at) if *id == WidgetId::new("card:2") && at.x == x && at.y == y
        )),
        "{actions:?}"
    );
}
