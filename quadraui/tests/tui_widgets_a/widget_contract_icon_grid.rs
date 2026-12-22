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
    Rect, RoutedEvent, ScreenLayout, ScrollDelta, StyledText, Surface, UiEvent, WidgetAction,
    WidgetId,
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

/// Like [`area`], but only 2 rows tall: a 10-item grid (4 columns × 3
/// rows of content) overflows by one row here, so a vertical scrollbar
/// is always present.
fn scroll_area() -> Rect {
    Rect::new(100.0, 50.0, 40.0, 20.0)
}

fn layout_at(g: &IconGrid, area: Rect) -> IconGridPrimitiveLayout {
    Primitive::layout(g, &LayoutCtx::new(16.0, 8.0, false), area)
}

fn layout_of(g: &IconGrid) -> IconGridPrimitiveLayout {
    layout_at(g, area())
}

#[derive(Default)]
struct Host {
    focus_requests: usize,
    emitted: Vec<UiEvent>,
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
    fn emit(&mut self, event: UiEvent) {
        self.emitted.push(event);
    }
    fn units(&self) -> Units {
        Units::Pixels
    }
}

/// Route `event` to `g` at `area` with `state`, laying `g` out as its
/// live (state-resolved) self first, the way the runtime does.
fn handle_at(
    g: &IconGrid,
    state: &mut IconGridState,
    host: &mut Host,
    area: Rect,
    event: RoutedEvent,
) -> Handled<IconGridEvent> {
    let layout = layout_at(&g.live(Some(state)), area);
    let mut cx = EventCx::new(g.id, host);
    g.handle(state, &event, &layout, &mut cx)
}

/// [`handle_at`] against the shared, exactly-fitting [`area`].
fn handle(
    g: &IconGrid,
    state: &mut IconGridState,
    host: &mut Host,
    event: RoutedEvent,
) -> Handled<IconGridEvent> {
    handle_at(g, state, host, area(), event)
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
fn arrow_keys_scroll_an_off_screen_selection_into_view() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    // 4 columns, 2 visible rows out of 3: item 9 (row 2) starts out of
    // view.
    assert_eq!(
        moved_to(handle_at(
            &g,
            &mut state,
            &mut host,
            scroll_area(),
            named(NamedKey::End)
        )),
        9
    );
    assert_eq!(
        g.live(Some(&state)).scroll_offset,
        1,
        "row 2 must become the last visible row so item 9 is on screen"
    );
    assert_eq!(
        moved_to(handle_at(
            &g,
            &mut state,
            &mut host,
            scroll_area(),
            named(NamedKey::Home)
        )),
        0
    );
    assert_eq!(
        g.live(Some(&state)).scroll_offset,
        0,
        "row 0 must become the first visible row again"
    );
}

fn wheel(local: Point, dy: f32) -> RoutedEvent {
    RoutedEvent::Wheel {
        dx: 0.0,
        dy,
        local,
        mods: Modifiers::default(),
    }
}

#[test]
fn a_grid_that_fits_entirely_has_no_scrollbar() {
    let g = grid(10);
    assert!(layout_of(&g).vscrollbar.is_none());
}

#[test]
fn wheel_scrolls_an_overflowing_grid_and_bubbles_at_the_limit() {
    let g = grid(10);
    assert!(
        layout_at(&g, scroll_area()).vscrollbar.is_some(),
        "3 rows of content in a 2-row viewport must show a scrollbar"
    );
    let mut state = IconGridState::default();
    let mut host = Host::default();
    let at = Point::new(5.0, 5.0);

    // Negative `dy` scrolls forward (down) — same sign convention
    // `ListView`'s own wheel handling documents.
    assert_eq!(
        handle_at(&g, &mut state, &mut host, scroll_area(), wheel(at, -1.0)),
        Handled::Consumed
    );
    assert_eq!(g.live(Some(&state)).scroll_offset, 1);
    assert_eq!(
        host.emitted,
        vec![UiEvent::ScrollOffsetChanged {
            widget: grid_id(),
            new_offset: 1,
        }]
    );

    // Only one row of overflow: a second forward notch can't move the
    // grid any further, so it bubbles to an enclosing scroller instead
    // of being silently swallowed.
    assert_eq!(
        handle_at(&g, &mut state, &mut host, scroll_area(), wheel(at, -1.0)),
        Handled::Ignored
    );
    assert_eq!(g.live(Some(&state)).scroll_offset, 1);

    // Positive `dy` scrolls back up.
    assert_eq!(
        handle_at(&g, &mut state, &mut host, scroll_area(), wheel(at, 1.0)),
        Handled::Consumed
    );
    assert_eq!(g.live(Some(&state)).scroll_offset, 0);
}

/// A host keeps no state for a widget whose first-frame `settle` changed
/// nothing, so the state a wheel notch writes into is fresh. The next
/// paint's `settle` must not mistake the untouched descriptor selection
/// for one the app just moved and scroll back to it.
#[test]
fn settle_after_a_wheel_scroll_on_fresh_state_keeps_the_scroll() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    assert_eq!(
        handle_at(
            &g,
            &mut state,
            &mut host,
            scroll_area(),
            wheel(Point::new(5.0, 5.0), -1.0)
        ),
        Handled::Consumed
    );
    assert_eq!(g.live(Some(&state)).scroll_offset, 1);
    let live = g.live(Some(&state)).into_owned();
    let layout = layout_at(&live, scroll_area());
    assert!(!Interactive::settle(&g, &mut state, &layout));
    assert_eq!(
        g.live(Some(&state)).scroll_offset,
        1,
        "the wheel's scroll must survive the next paint's settle"
    );
}

#[test]
fn a_forward_wheel_notch_never_moves_the_view_up_from_an_out_of_range_scroll() {
    // The app pinned `scroll_offset` past the row that keeps the
    // viewport full (3 rows of content, a 2-row viewport: the pure
    // layout only clamps to `total_rows - 1` == 2, not to the 1 that
    // `max_scroll_row` allows). A forward wheel notch from there must
    // bubble rather than clamp the view *back up* to row 1 — the row a
    // forward notch's own target (row 3, clamped to row 1) would land on
    // too, which must not read as "moved".
    let mut g = grid(10);
    g.scroll_offset = 2;
    let mut state = IconGridState::default();
    let mut host = Host::default();
    let at = Point::new(5.0, 5.0);

    assert_eq!(
        layout_at(&g, scroll_area()).layout.resolved_scroll_offset,
        2,
        "the pure layout clamps to total_rows - 1, not to the viewport-fitting max"
    );

    assert_eq!(
        handle_at(&g, &mut state, &mut host, scroll_area(), wheel(at, -1.0)),
        Handled::Ignored
    );
    assert_eq!(
        g.live(Some(&state)).scroll_offset,
        2,
        "an out-of-range scroll the app pinned must not move backwards"
    );
    assert!(host.emitted.is_empty());
}

#[test]
fn a_backward_wheel_notch_pulls_a_far_out_of_range_scroll_back_into_range() {
    // One column × three viewport rows of ten one-tile rows: the
    // viewport-fitting max is row 7, but the pure layout keeps a pinned
    // row 9 — two rows past it. A backward notch from there must scroll
    // (to the max), not compare two equally clamped rows and bubble.
    let area = Rect::new(100.0, 50.0, 10.0, 30.0);
    let mut g = grid(10);
    g.scroll_offset = 9;
    let pinned = layout_at(&g, area);
    assert_eq!(pinned.layout.columns, 1);
    assert_eq!(pinned.layout.resolved_scroll_offset, 9);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    let at = Point::new(5.0, 5.0);

    assert_eq!(
        handle_at(&g, &mut state, &mut host, area, wheel(at, 1.0)),
        Handled::Consumed
    );
    let after = g.live(Some(&state)).scroll_offset;
    assert!(
        after <= 7,
        "a backward notch must land in range, got {after}"
    );
    assert_eq!(
        host.emitted,
        vec![UiEvent::ScrollOffsetChanged {
            widget: grid_id(),
            new_offset: after,
        }]
    );

    // A forward notch from the in-range max still bubbles.
    assert_eq!(
        handle_at(&g, &mut state, &mut host, area, wheel(at, -1.0)),
        Handled::Ignored
    );
}

#[test]
fn scrollbar_track_press_pages_and_thumb_drag_scrolls_continuously() {
    let g = grid(10);
    let mut state = IconGridState::default();
    let mut host = Host::default();
    let layout = layout_at(&g, scroll_area());
    let sb = layout
        .vscrollbar
        .clone()
        .expect("3 rows overflow a 2-row viewport");

    // Below the thumb pages one viewport forward.
    let below_thumb = Point::new(
        sb.track.x - layout.area.x + 1.0,
        sb.track.y - layout.area.y + sb.track.height - 1.0,
    );
    assert_eq!(
        handle_at(
            &g,
            &mut state,
            &mut host,
            scroll_area(),
            pointer(PointerKind::Down(MouseButton::Left), below_thumb)
        ),
        Handled::Consumed
    );
    assert_eq!(g.live(Some(&state)).scroll_offset, 1);
    assert_eq!(host.focus_requests, 1);

    // Reset, then press the thumb itself and drag it to the track's
    // bottom: the drag clamps to the largest reachable scroll row.
    state = IconGridState::default();
    let on_thumb = Point::new(
        sb.track.x - layout.area.x + 1.0,
        sb.track.y - layout.area.y + sb.thumb_start + sb.thumb_len / 2.0,
    );
    assert_eq!(
        handle_at(
            &g,
            &mut state,
            &mut host,
            scroll_area(),
            pointer(PointerKind::Down(MouseButton::Left), on_thumb)
        ),
        Handled::Consumed
    );
    assert!(state.thumb.is_some(), "a press on the thumb starts a drag");

    let drag_to = Point::new(on_thumb.x, sb.track.y - layout.area.y + sb.track.height);
    assert_eq!(
        handle_at(
            &g,
            &mut state,
            &mut host,
            scroll_area(),
            pointer(PointerKind::Move, drag_to)
        ),
        Handled::Consumed
    );
    assert_eq!(g.live(Some(&state)).scroll_offset, 1);

    assert_eq!(
        handle_at(
            &g,
            &mut state,
            &mut host,
            scroll_area(),
            pointer(PointerKind::Up(MouseButton::Left), drag_to)
        ),
        Handled::Consumed
    );
    assert!(state.thumb.is_none(), "button-up ends the drag");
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
        match event {
            UiEvent::IconGrid(widget, ev) => {
                assert_eq!(widget, grid_id(), "the grid's own id rides the event");
                self.events.push(ev);
                Reaction::Continue
            }
            UiEvent::ScrollOffsetChanged { widget, new_offset } if widget == grid_id() => {
                self.grid.scroll_offset = new_offset;
                Reaction::Redraw
            }
            _ => Reaction::Continue,
        }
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

/// All 10 `NAMES`, 2 rows visible out of more than 2 total — enough for
/// the last tile to start scrolled out of view.
fn tui_driver_scrollable() -> TuiDriver<GridApp> {
    let mut g = grid(10);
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

#[test]
fn tui_wheel_scrolls_the_grid_into_and_back_out_of_view() {
    let mut driver = tui_driver_scrollable();
    assert!(
        driver.find("juliet").is_none(),
        "the last tile starts scrolled out of view: {}",
        driver.screen()
    );
    driver.dispatch(UiEvent::Scroll {
        widget: None,
        delta: ScrollDelta::new(0.0, -5.0),
        position: Point::new(2.0, 1.0),
    });
    assert!(
        driver.find("juliet").is_some(),
        "a forward wheel notch must scroll the last tile into view: {}",
        driver.screen()
    );
    driver.dispatch(UiEvent::Scroll {
        widget: None,
        delta: ScrollDelta::new(0.0, 5.0),
        position: Point::new(2.0, 1.0),
    });
    assert!(
        driver.find("juliet").is_none(),
        "a backward wheel notch must scroll it back out of view: {}",
        driver.screen()
    );
}

#[test]
fn an_app_set_selection_off_screen_scrolls_into_view_without_a_grid_move() {
    // The app itself moves `selected_idx` to a tile outside the current
    // viewport (selecting a renamed/newly created file, type-to-find) —
    // not a move the grid's own keys/clicks made. `Interactive::settle`
    // must still scroll it into view on the very next render, the same
    // as `arrow_keys_scroll_an_off_screen_selection_into_view` covers
    // for a grid-made move.
    let mut driver = tui_driver_scrollable();
    assert!(
        driver.find("juliet").is_none(),
        "the last tile starts scrolled out of view: {}",
        driver.screen()
    );
    driver.app_mut().grid.selected_idx = 9; // "juliet", the last item.
    driver.render();
    assert!(
        driver.find("juliet").is_some(),
        "an app-moved selection outside the viewport must scroll into view: {}",
        driver.screen()
    );
}
