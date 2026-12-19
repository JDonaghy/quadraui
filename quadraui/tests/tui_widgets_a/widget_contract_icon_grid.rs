#![cfg(feature = "tui")]
//! Widget-contract tests for `IconGrid`'s `Interactive` impl.
//!
//! The first half drives `Interactive::handle` directly against a real
//! `Primitive::layout`: arrow keys move the selection in 2-D, Enter and a
//! double-click activate, a right-click / Menu key / Shift+F10 asks for a
//! context menu, and every event becomes `UiEvent::IconGrid` through
//! `WidgetAction`. The second half routes the same gestures through a
//! `FrameTree` with the headless `TuiDriver`, so the app sees the events
//! the real runtime produces.

use quadraui::interactive::SubTarget;
use quadraui::primitive::{LayoutCtx, Primitive, Units};
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    A11yAction, AppLogic, Backend, EventCx, EventHost, FocusSpec, FrameTree, Handled, Icon,
    IconGrid, IconGridEvent, IconGridItem, IconGridPrimitiveLayout, IconGridState, Interactive,
    Key, KeyEvent, Modifiers, MouseButton, NamedKey, Point, PointerKind, PointerShape, Reaction,
    Rect, RoutedEvent, ScreenLayout, StyledText, Surface, UiEvent, WidgetAction, WidgetId,
};

const NAMES: [&str; 10] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
];

fn grid_id() -> WidgetId {
    WidgetId::new("icon_grid:files")
}

fn grid(n: usize) -> IconGrid {
    IconGrid {
        id: grid_id(),
        items: NAMES[..n]
            .iter()
            .map(|name| IconGridItem {
                id: WidgetId::new(format!("file:{name}")),
                icon: Icon::new("\u{f15b}", "F"),
                image: None,
                label: StyledText::plain(*name),
                detail: None,
                decoration: Default::default(),
            })
            .collect(),
        selected_idx: 0,
        has_focus: true,
        scroll_offset: 0,
        tile_size: Some((10.0, 10.0)),
    }
}

/// A 40×30 pixel area at `(100, 50)`: 4 columns × 3 rows of 10×10 tiles.
fn area() -> Rect {
    Rect::new(100.0, 50.0, 40.0, 30.0)
}

fn layout_of(g: &IconGrid) -> IconGridPrimitiveLayout {
    Primitive::layout(g, &LayoutCtx::new(16.0, 8.0, false), area())
}

#[derive(Default)]
struct Host {
    focus_requests: usize,
}

impl EventHost for Host {
    fn is_focused(&self, _id: &WidgetId, _sub: Option<SubTarget>) -> bool {
        true
    }
    fn request_focus(&mut self, _id: &WidgetId, _sub: Option<SubTarget>) {
        self.focus_requests += 1;
    }
    fn capture_pointer(&mut self, _id: &WidgetId) {}
    fn release_pointer(&mut self) {}
    fn set_cursor(&mut self, _cursor: PointerShape) {}
    fn request_redraw(&mut self) {}
    fn emit(&mut self, _event: UiEvent) {}
    fn units(&self) -> Units {
        Units::Pixels
    }
}

/// Route `event` to `g` with `state`, laying `g` out as its live
/// (state-resolved) self first, the way the runtime does.
fn handle(
    g: &IconGrid,
    state: &mut IconGridState,
    host: &mut Host,
    event: RoutedEvent,
) -> Handled<IconGridEvent> {
    let layout = layout_of(&g.live(Some(state)));
    let mut cx = EventCx::new(g.id, host);
    g.handle(state, &event, &layout, &mut cx)
}

fn key(k: Key, modifiers: Modifiers) -> RoutedEvent {
    RoutedEvent::Key(KeyEvent {
        key: k,
        modifiers,
        repeat: false,
    })
}

fn named(k: NamedKey) -> RoutedEvent {
    key(Key::Named(k), Modifiers::default())
}

fn pointer(kind: PointerKind, local: Point) -> RoutedEvent {
    RoutedEvent::Pointer {
        kind,
        sub: None,
        local,
        mods: Modifiers::default(),
    }
}

/// Centre of tile `idx`, widget-local.
fn tile_center(g: &IconGrid, idx: usize) -> Point {
    let tile = layout_of(g)
        .layout
        .visible_tiles
        .iter()
        .find(|t| t.item_idx == idx)
        .expect("tile is visible")
        .bounds;
    Point::new(tile.x + tile.width / 2.0, tile.y + tile.height / 2.0)
}

fn moved_to(h: Handled<IconGridEvent>) -> usize {
    match h {
        Handled::Event(IconGridEvent::SelectionChanged { idx }) => idx,
        other => panic!("expected SelectionChanged, got {other:?}"),
    }
}

#[test]
fn arrow_keys_move_the_selection_in_two_dimensions() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    // 4 columns: Down from 0 lands on 4, Right on 5, Down on 9, Up on 5,
    // Left on 4, Left again wraps to row 0's last tile.
    let steps = [
        (NamedKey::Down, 4),
        (NamedKey::Right, 5),
        (NamedKey::Down, 9),
        (NamedKey::Up, 5),
        (NamedKey::Left, 4),
        (NamedKey::Left, 3),
    ];
    for (k, want) in steps {
        let got = moved_to(handle(&g, &mut state, &mut host, named(k)));
        assert_eq!(got, want, "after {k:?}");
    }
    // The app never echoed a move, so the grid's own selection stands.
    assert_eq!(g.live(Some(&state)).selected_idx, 3);
}

#[test]
fn home_and_end_jump_to_the_edges_and_a_blocked_move_is_consumed() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    assert_eq!(
        moved_to(handle(&g, &mut state, &mut host, named(NamedKey::End))),
        9
    );
    assert_eq!(
        moved_to(handle(&g, &mut state, &mut host, named(NamedKey::Home))),
        0
    );
    // Up from the top row has nowhere to go: claimed, no event.
    assert_eq!(
        handle(&g, &mut state, &mut host, named(NamedKey::Up)),
        Handled::Consumed
    );
}

#[test]
fn an_app_set_selection_wins_over_the_grids_own_move() {
    let mut g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    moved_to(handle(&g, &mut state, &mut host, named(NamedKey::Down)));
    assert_eq!(g.live(Some(&state)).selected_idx, 4);
    // The app jumps to 7 itself: the descriptor wins, and the next move
    // starts from there.
    g.selected_idx = 7;
    assert_eq!(g.live(Some(&state)).selected_idx, 7);
    assert_eq!(
        moved_to(handle(&g, &mut state, &mut host, named(NamedKey::Left))),
        6
    );
}

#[test]
fn enter_activates_the_selected_tile() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    moved_to(handle(&g, &mut state, &mut host, named(NamedKey::Right)));
    moved_to(handle(&g, &mut state, &mut host, named(NamedKey::Down)));
    assert_eq!(
        handle(&g, &mut state, &mut host, named(NamedKey::Enter)),
        Handled::Event(IconGridEvent::ItemActivated { idx: 5 })
    );
    assert_eq!(
        handle(
            &g,
            &mut state,
            &mut host,
            RoutedEvent::Action(A11yAction::Click)
        ),
        Handled::Event(IconGridEvent::ItemActivated { idx: 5 })
    );
}

#[test]
fn left_click_selects_and_focuses_double_click_activates() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    let at = tile_center(&g, 6);
    assert_eq!(
        moved_to(handle(
            &g,
            &mut state,
            &mut host,
            pointer(PointerKind::Down(MouseButton::Left), at)
        )),
        6
    );
    assert_eq!(host.focus_requests, 1);
    assert_eq!(
        handle(
            &g,
            &mut state,
            &mut host,
            pointer(PointerKind::DoubleClick(MouseButton::Left), at)
        ),
        Handled::Event(IconGridEvent::ItemActivated { idx: 6 })
    );
}

#[test]
fn right_click_requests_a_context_menu_at_the_pointer() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    let at = tile_center(&g, 2);
    assert_eq!(
        handle(
            &g,
            &mut state,
            &mut host,
            pointer(PointerKind::Down(MouseButton::Right), at)
        ),
        Handled::Event(IconGridEvent::ContextMenuRequested {
            idx: 2,
            position: Point::new(area().x + at.x, area().y + at.y),
        })
    );
    // A right-click does not move the selection.
    assert_eq!(g.live(Some(&state)).selected_idx, 0);
}

#[test]
fn menu_key_and_shift_f10_request_the_selected_tiles_context_menu() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    moved_to(handle(&g, &mut state, &mut host, named(NamedKey::Down)));
    let c = tile_center(&g.live(Some(&state)), 4);
    let want = Handled::Event(IconGridEvent::ContextMenuRequested {
        idx: 4,
        position: Point::new(area().x + c.x, area().y + c.y),
    });
    assert_eq!(
        handle(&g, &mut state, &mut host, named(NamedKey::Menu)),
        want
    );
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    assert_eq!(
        handle(
            &g,
            &mut state,
            &mut host,
            key(Key::Named(NamedKey::F(10)), shift)
        ),
        want
    );
}

#[test]
fn an_empty_grid_is_no_tab_stop_and_ignores_keys() {
    let g = grid(0);
    assert_eq!(g.focus(), FocusSpec::None);
    assert_eq!(grid(3).focus(), FocusSpec::Stop);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    for k in [NamedKey::Down, NamedKey::Enter, NamedKey::Menu] {
        assert_eq!(
            handle(&g, &mut state, &mut host, named(k)),
            Handled::Ignored
        );
    }
}

#[test]
fn icon_grid_events_become_ui_event_icon_grid() {
    let ev = IconGridEvent::ItemActivated { idx: 3 };
    assert_eq!(
        ev.clone().into_ui_event(grid_id()),
        UiEvent::IconGrid(grid_id(), ev)
    );
}

// ── Routed through `FrameTree` on the headless TUI driver ────────────

struct GridApp {
    grid: IconGrid,
    area: Rect,
    events: Vec<IconGridEvent>,
}

impl AppLogic for GridApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: self.area,
            widget: Box::new(self.grid.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.grid.id, self.area, Box::new(self.grid.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::IconGrid(widget, ev) = event {
            assert_eq!(widget, grid_id(), "the grid's own id rides the event");
            self.events.push(ev);
        }
        Reaction::Continue
    }
}

fn tui_driver() -> TuiDriver<GridApp> {
    let mut g = grid(8);
    // 4 columns of 10×2-cell tiles: icon row + label row.
    g.tile_size = Some((10.0, 2.0));
    let app = GridApp {
        grid: g,
        area: Rect::new(0.0, 0.0, 40.0, 4.0),
        events: Vec::new(),
    };
    TuiDriver::new(app, 40, 6)
}

#[test]
fn tui_click_then_arrow_keys_then_enter_reach_the_app() {
    let mut driver = tui_driver();
    let (x, y) = driver.find("bravo").expect("bravo's label is painted");
    driver.click(x, y);
    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Right);
    driver.press_named(NamedKey::Enter);
    assert_eq!(
        driver.app().events,
        vec![
            IconGridEvent::SelectionChanged { idx: 1 },
            IconGridEvent::SelectionChanged { idx: 5 },
            IconGridEvent::SelectionChanged { idx: 6 },
            IconGridEvent::ItemActivated { idx: 6 },
        ]
    );
}

#[test]
fn tui_right_click_requests_a_context_menu() {
    let mut driver = tui_driver();
    let (x, y) = driver.find("delta").expect("delta's label is painted");
    driver.right_click(x, y);
    match driver.app().events.as_slice() {
        [IconGridEvent::ContextMenuRequested { idx: 3, .. }] => {}
        other => panic!("expected one ContextMenuRequested for idx 3, got {other:?}"),
    }
}
