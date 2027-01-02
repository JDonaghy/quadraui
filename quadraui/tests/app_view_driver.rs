#![cfg(feature = "tui")]
//! The app layer (`quadraui::app`) driven headless through `TuiDriver`: a
//! [`View`] wrapped in [`Run`] builds its tree once per frame, lays it out
//! with per-child sizes, routes clicks and keys to the right leaf, and
//! applies the resulting messages through `update`.

use std::cell::Cell;

use quadraui::prelude::*;
use quadraui::primitive::Size;
use quadraui::primitives::container::Container;
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    A11yInfo, A11yPrimitive, FontRole, LayoutCtx, NaturalSize, PaintEnv, PaintSurface, Primitive,
};

#[derive(Default)]
struct Counter {
    count: i32,
    builds: Cell<usize>,
    unclaimed: Vec<String>,
}

#[derive(Clone)]
enum Msg {
    Inc,
    Dec,
    Key(String),
    Stop,
}

impl View for Counter {
    type Msg = Msg;
    fn view(&self) -> Node<Msg> {
        self.builds.set(self.builds.get() + 1);
        column([
            text(format!("Count: {}", self.count)).id("count").content(),
            row([
                button("-").id("dec").on_click(Msg::Dec).content(),
                button("+").on_click(Msg::Inc).content(),
                button("stop").id("stop").on_click(Msg::Stop).content(),
            ])
            .gap(8.0)
            .content(),
        ])
        .gap(16.0)
    }
    fn update(&mut self, msg: Msg) -> Command {
        match msg {
            Msg::Inc => self.count += 1,
            Msg::Dec => self.count -= 1,
            Msg::Key(name) => self.unclaimed.push(name),
            Msg::Stop => return Command::Exit,
        }
        Command::None
    }
    fn on_event(&self, event: &UiEvent) -> Option<Msg> {
        match event {
            UiEvent::KeyPressed {
                key: Key::Char(c @ ('a' | 'b')),
                ..
            } => Some(Msg::Key(c.to_string())),
            _ => None,
        }
    }
}

/// The cell where `needle` starts on screen.
fn at(driver: &TuiDriver<Run<impl View>>, needle: &str) -> Option<(usize, usize)> {
    let screen = driver.screen();
    screen
        .lines()
        .enumerate()
        .find_map(|(y, line)| line.find(needle).map(|x| (line[..x].chars().count(), y)))
}

fn click(driver: &mut TuiDriver<Run<impl View>>, label: &str) -> Reaction {
    let (x, y) = driver
        .find(label)
        .unwrap_or_else(|| panic!("{label:?} not on screen:\n{}", driver.screen()));
    driver.click(x, y)
}

#[test]
fn a_message_updates_the_state_and_the_next_frame_shows_it() {
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    assert!(driver.screen_contains("Count: 0"), "{}", driver.screen());
    click(&mut driver, "[ + ]");
    driver.render();
    assert_eq!(driver.app().count, 1);
    assert!(driver.screen_contains("Count: 1"), "{}", driver.screen());
    click(&mut driver, "[ - ]");
    driver.render();
    assert_eq!(driver.app().count, 0);
    assert!(driver.screen_contains("Count: 0"), "{}", driver.screen());
}

#[test]
fn each_paint_builds_the_view_once_and_routing_reuses_it() {
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    let after_first_paint = driver.app().builds.get();
    // A press on empty space routes against the kept frame: no rebuild.
    driver.click(25.0, 4.0);
    assert_eq!(driver.app().builds.get(), after_first_paint);
    driver.render();
    assert_eq!(driver.app().builds.get(), after_first_paint + 1);
}

#[test]
fn an_event_routed_before_the_next_paint_sees_the_updated_state() {
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    // No render between the clicks: the second routes against a tree
    // rebuilt from the state the first one changed.
    click(&mut driver, "[ + ]");
    let (x, y) = driver.find("[ - ]").expect("dec on screen");
    driver.click(x, y);
    assert_eq!(driver.app().count, 0);
}

#[test]
fn per_child_sizes_place_content_sized_children_with_gaps() {
    let driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    // The label is one row, a 16px gap is one row, and the content-sized
    // buttons sit side by side with a one-cell (8px) gap.
    assert_eq!(at(&driver, "Count: 0"), Some((0, 0)), "{}", driver.screen());
    assert_eq!(at(&driver, "[ - ]"), Some((0, 2)), "{}", driver.screen());
    assert_eq!(at(&driver, "[ + ]"), Some((6, 2)), "{}", driver.screen());
}

#[test]
fn an_unnamed_leaf_is_routed_by_its_path_id() {
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    // `+` has no `.id(..)`; it is still addressable and routed.
    click(&mut driver, "[ + ]");
    assert_eq!(driver.app().count, 1);
}

#[test]
fn update_returning_exit_stops_the_app() {
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    assert_eq!(click(&mut driver, "stop"), Reaction::Exit);
}

#[test]
fn on_event_sees_keys_no_widget_claimed() {
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    assert_eq!(driver.press(Key::Char('b')), Reaction::Redraw);
    assert_eq!(driver.app().unclaimed, vec!["b".to_string()]);
    assert_eq!(driver.press(Key::Char('z')), Reaction::Continue);
}

#[test]
fn q_escape_and_ctrl_c_quit_by_default() {
    for key in [Key::Char('q'), Key::Named(NamedKey::Escape)] {
        let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
        assert_eq!(driver.press(key.clone()), Reaction::Exit, "{key:?}");
    }
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    assert_eq!(driver.ctrl_char('c'), Reaction::Exit);
}

struct NoQuit;

impl View for NoQuit {
    type Msg = ();
    fn view(&self) -> Node<()> {
        text("stays open")
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
    fn quits_on(&self, _: &UiEvent) -> bool {
        false
    }
}

#[test]
fn a_view_can_opt_out_of_the_quit_keys() {
    let mut driver = TuiDriver::new(Run::new(NoQuit), 20, 2);
    assert_eq!(driver.press(Key::Char('q')), Reaction::Continue);
    assert!(driver.screen_contains("stays open"));
}

struct Sizes;

impl View for Sizes {
    type Msg = ();
    fn view(&self) -> Node<()> {
        column([
            row([
                text("AAAA").id("a").fixed(32),
                text("BBBB").id("b").weight(1.0),
                text("CCCC").id("c").weight(3.0),
            ])
            .content(),
            row([
                text("DDDD").id("d").weight(1.0).max(32.0),
                text("EEEE").id("e").weight(1.0),
            ]),
            row([
                text("FFFF").id("f").weight(1.0).min(240.0),
                text("GGGG").id("g").weight(1.0),
            ]),
        ])
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
}

#[test]
fn fixed_weight_min_and_max_resolve_through_the_stack_solver() {
    let driver = TuiDriver::new(Run::new(Sizes), 44, 3);
    let tree = driver.app().frame_tree(());
    let rect = |id: &str| {
        let node = tree.find(&WidgetId::new(id)).expect("leaf routed");
        (node.rect.x, node.rect.y, node.rect.width, node.rect.height)
    };
    // Row 1 is content-sized (one row): `fixed(32)` is four cells and the
    // 40 left split 1:3.
    assert_eq!(rect("a"), (0.0, 0.0, 4.0, 1.0));
    assert_eq!(rect("b"), (4.0, 0.0, 10.0, 1.0));
    assert_eq!(rect("c"), (14.0, 0.0, 30.0, 1.0));
    // Rows 2 and 3 share the two rows left and split 44 cells equally
    // before the clamps: `max(32.0)` caps D at four cells, so E follows it
    // at once, and `min(240.0)` raises F to thirty. G keeps its share
    // but is cut at the row's right edge, so it stays inside the 44 cells.
    assert_eq!(rect("d"), (0.0, 1.0, 4.0, 1.0));
    assert_eq!(rect("e"), (4.0, 1.0, 22.0, 1.0));
    assert_eq!(rect("f"), (0.0, 2.0, 30.0, 1.0));
    assert_eq!(rect("g"), (30.0, 2.0, 14.0, 1.0));
}

struct Label;

impl View for Label {
    type Msg = ();
    fn view(&self) -> Node<()> {
        column([text("Two\nlines").id("label"), button("OK").id("ok")])
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
}

#[test]
fn text_takes_its_content_height_and_leaves_the_rest_to_its_siblings() {
    let driver = TuiDriver::new(Run::new(Label), 20, 6);
    let tree = driver.app().frame_tree(());
    let rect = |id: &str| {
        let node = tree.find(&WidgetId::new(id)).expect("leaf routed");
        (node.rect.y, node.rect.height)
    };
    // One row per line, as Python's `Text` and Node's `<text>` size
    // themselves; the button takes the four rows left.
    assert_eq!(rect("label"), (0.0, 2.0));
    assert_eq!(rect("ok"), (2.0, 4.0));
    assert_eq!(at(&driver, "lines"), Some((0, 1)), "{}", driver.screen());
}

struct Labels;

impl View for Labels {
    type Msg = ();
    fn view(&self) -> Node<()> {
        row([text("Name:"), text("Ada Lovelace")])
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
}

#[test]
fn text_in_a_row_takes_its_whole_line_width() {
    let driver = TuiDriver::new(Run::new(Labels), 30, 2);
    let first = driver
        .screen()
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    assert!(first.contains("Name:"), "{}", driver.screen());
    assert!(first.contains("Ada Lovelace"), "{}", driver.screen());
}

#[derive(Default)]
struct Todo {
    draft: String,
    items: Vec<String>,
    selected: usize,
}

#[derive(Clone)]
enum TodoMsg {
    Edit(String),
    Add,
    Select(usize),
}

impl View for Todo {
    type Msg = TodoMsg;
    fn view(&self) -> Node<TodoMsg> {
        let field = text_field("draft", &self.draft).label("New");
        column([
            form([field.on_change(TodoMsg::Edit).on_submit(|_| TodoMsg::Add)]).id("form"),
            list(&self.items)
                .selected(self.selected)
                .id("items")
                .on_select(TodoMsg::Select),
        ])
    }
    fn update(&mut self, msg: TodoMsg) -> Command {
        match msg {
            TodoMsg::Edit(text) => self.draft = text,
            TodoMsg::Add => self.items.push(std::mem::take(&mut self.draft)),
            TodoMsg::Select(idx) => self.selected = idx,
        }
        Command::None
    }
}

#[test]
fn a_form_field_reports_edits_and_submit_and_keeps_its_focus() {
    let mut driver = TuiDriver::new(Run::new(Todo::default()), 30, 8);
    let (x, y) = driver.find("New").expect("field label on screen");
    driver.click(x + 10.0, y);
    // Typed without a paint in between: each key lands on the field the
    // previous one updated.
    for c in "Tea".chars() {
        driver.press(Key::Char(c));
    }
    assert_eq!(driver.app().draft, "Tea");
    driver.press(Key::Named(NamedKey::Enter));
    driver.render();
    assert_eq!(driver.app().items, vec!["Tea".to_string()]);
    assert!(driver.screen_contains("Tea"), "{}", driver.screen());
}

#[test]
fn a_list_click_reports_the_selected_row() {
    let todo = Todo {
        items: vec!["one".into(), "two".into()],
        ..Todo::default()
    };
    let mut driver = TuiDriver::new(Run::new(todo), 30, 8);
    click(&mut driver, "two");
    assert_eq!(driver.app().selected, 1);
}

#[cfg(not(any(
    feature = "gtk",
    all(feature = "macos", target_os = "macos"),
    all(feature = "win", target_os = "windows")
)))]
#[test]
fn run_native_without_a_native_backend_reports_unsupported() {
    let err = run_native(NoQuit).expect_err("no native backend in this build");
    assert!(
        matches!(
            err,
            quadraui::RunError::Backend(quadraui::BackendError::Unsupported)
        ),
        "{err}"
    );
}

#[test]
fn a_focused_list_keeps_q_and_escape_but_ctrl_c_still_quits() {
    let todo = || Todo {
        items: vec!["one".into(), "two".into()],
        ..Todo::default()
    };
    for key in [Key::Char('q'), Key::Named(NamedKey::Escape)] {
        let mut driver = TuiDriver::new(Run::new(todo()), 30, 8);
        click(&mut driver, "two");
        assert_ne!(driver.press(key.clone()), Reaction::Exit, "{key:?}");
        assert!(!driver.exited(), "{key:?}");
    }
    let mut driver = TuiDriver::new(Run::new(todo()), 30, 8);
    click(&mut driver, "two");
    assert_eq!(driver.ctrl_char('c'), Reaction::Exit);
}

#[test]
fn tab_repaints_the_focus_ring_with_no_other_event() {
    let mut driver = TuiDriver::new(Run::new(Counter::default()), 30, 5);
    let (x, y) = at(&driver, "[ - ]").expect("the - button on screen");
    let (x, y) = (x as u16 + 2, y as u16);
    let before = driver.style_at(x, y);
    assert_eq!(driver.press(Key::Named(NamedKey::Tab)), Reaction::Redraw);
    assert_ne!(
        driver.style_at(x, y),
        before,
        "the ring is painted on the focused button:\n{}",
        driver.screen()
    );
}

#[derive(Default)]
struct FormThenButton {
    draft: String,
    pressed: usize,
}

#[derive(Clone)]
enum FormThenButtonMsg {
    Edit(String),
    Press,
}

impl View for FormThenButton {
    type Msg = FormThenButtonMsg;
    fn view(&self) -> Node<FormThenButtonMsg> {
        column([
            form([text_field("draft", &self.draft)
                .label("New")
                .on_change(FormThenButtonMsg::Edit)])
            .id("form")
            .content(),
            button("Go")
                .id("go")
                .on_click(FormThenButtonMsg::Press)
                .content(),
        ])
    }
    fn update(&mut self, msg: FormThenButtonMsg) -> Command {
        match msg {
            FormThenButtonMsg::Edit(text) => self.draft = text,
            FormThenButtonMsg::Press => self.pressed += 1,
        }
        Command::None
    }
}

#[test]
fn tab_at_a_forms_last_field_moves_focus_on_past_the_form() {
    let mut driver = TuiDriver::new(Run::new(FormThenButton::default()), 30, 6);
    let (x, y) = driver.find("New").expect("field label on screen");
    driver.click(x + 10.0, y);
    driver.press(Key::Char('a'));
    assert_eq!(driver.app().draft, "a");
    driver.press(Key::Named(NamedKey::Tab));
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&WidgetId::new("go")),
        "Tab at the form's only field leaves the form"
    );
    driver.press(Key::Named(NamedKey::Enter));
    assert_eq!(driver.app().pressed, 1);
    assert_eq!(driver.app().draft, "a");
}

#[derive(Default)]
struct BlurOnEscape {
    draft: String,
}

#[derive(Clone)]
enum BlurMsg {
    Edit(String),
    Blur,
}

impl View for BlurOnEscape {
    type Msg = BlurMsg;
    fn view(&self) -> Node<BlurMsg> {
        form([text_field("draft", &self.draft)
            .label("New")
            .on_change(BlurMsg::Edit)])
        .id("form")
    }
    fn update(&mut self, msg: BlurMsg) -> Command {
        match msg {
            BlurMsg::Edit(text) => self.draft = text,
            BlurMsg::Blur => return Command::Blur,
        }
        Command::None
    }
    fn on_event(&self, event: &UiEvent) -> Option<BlurMsg> {
        matches!(
            event,
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape),
                ..
            }
        )
        .then_some(BlurMsg::Blur)
    }
}

/// `Command::Blur` clears keyboard focus — the way a view reaches past
/// `View::update`'s default Escape-quits behavior to blur a field
/// instead, e.g. the URL/params fields a form-heavy app wants Escape to
/// leave rather than close the whole app.
#[test]
fn command_blur_clears_focus_without_quitting() {
    let mut driver = TuiDriver::new(Run::new(BlurOnEscape::default()), 30, 6);
    let (x, y) = driver.find("New").expect("field label on screen");
    driver.click(x + 10.0, y);
    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        Some(&WidgetId::new("form")),
        "the click focused the field inside the form"
    );

    assert_eq!(driver.press(Key::Named(NamedKey::Escape)), Reaction::Redraw);

    assert_eq!(
        driver.backend().focus_tree().focused_id(),
        None,
        "Escape ran Command::Blur, clearing focus"
    );
    assert!(
        !driver.exited(),
        "on_event claimed Escape, so the default quit-on-Escape never ran"
    );
}

struct Padded;

impl View for Padded {
    type Msg = ();
    fn view(&self) -> Node<()> {
        column([
            row([button("ok").id("ok").content()])
                .padding(16.0)
                .content(),
            text("below"),
        ])
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
}

#[test]
fn a_padded_content_sized_row_keeps_its_children() {
    let driver = TuiDriver::new(Run::new(Padded), 30, 8);
    let (_, ok_y) =
        at(&driver, "[ ok ]").unwrap_or_else(|| panic!("button clipped:\n{}", driver.screen()));
    let (_, below_y) = at(&driver, "below").expect("text on screen");
    assert!(
        ok_y >= 1,
        "the padding sits above the button:\n{}",
        driver.screen()
    );
    assert!(
        below_y > ok_y + 1,
        "the padding sits below the button:\n{}",
        driver.screen()
    );
}

// ── Background tasks (`View::bind_tasks` + `quadraui::task`) ────────────────

/// A view with no `&mut dyn Backend` of its own that still starts a
/// background task from `update` — the gap `Tasks` closes (see
/// `View::bind_tasks`'s doc) — and turns the task's result back into a
/// `Msg` from `on_event`, exactly the way any other unclaimed event
/// would be.
#[derive(Default)]
struct TaskCounter {
    tasks: Option<Tasks>,
    result: Option<i32>,
}

#[derive(Clone)]
enum TaskMsg {
    Start,
    Loaded(i32),
}

impl View for TaskCounter {
    type Msg = TaskMsg;

    fn bind_tasks(&mut self, tasks: Tasks) {
        self.tasks = Some(tasks);
    }

    fn view(&self) -> Node<TaskMsg> {
        column([
            text(match self.result {
                Some(v) => format!("Result: {v}"),
                None => "Result: pending".into(),
            })
            .id("result"),
            button("start").id("start").on_click(TaskMsg::Start),
        ])
    }

    fn update(&mut self, msg: TaskMsg) -> Command {
        match msg {
            TaskMsg::Start => {
                if let Some(tasks) = &self.tasks {
                    tasks.spawn(|| 40 + 2);
                }
            }
            TaskMsg::Loaded(value) => self.result = Some(value),
        }
        Command::None
    }

    fn on_event(&self, event: &UiEvent) -> Option<TaskMsg> {
        let (_, value) = quadraui::task::recv::<i32>(event)?;
        Some(TaskMsg::Loaded(*value))
    }
}

#[test]
fn update_can_start_a_task_whose_result_arrives_as_a_msg() {
    let mut driver = TuiDriver::new(Run::new(TaskCounter::default()), 30, 5);
    assert!(driver.screen_contains("pending"), "{}", driver.screen());

    click(&mut driver, "start");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        driver.pump_user_events();
        if driver.screen_contains("Result: 42") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "task result never arrived:\n{}",
            driver.screen()
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[path = "../examples/common/container_click.rs"]
mod container_click;

fn gallery() -> TuiDriver<Run<container_click::Gallery>> {
    TuiDriver::new(Run::new(container_click::Gallery::new()), 60, 10)
}

#[test]
fn a_click_on_a_tiles_caption_selects_the_tile_as_a_whole() {
    let mut driver = gallery();
    click(&mut driver, "photo.png");
    driver.render();
    assert_eq!(driver.app().selected, Some(1));
    assert!(
        driver.screen_contains("Selected: photo.png"),
        "{}",
        driver.screen()
    );
    click(&mut driver, "[ogg]");
    assert_eq!(driver.app().selected, Some(2));
}

#[test]
fn a_click_on_a_tiles_padding_selects_it() {
    let mut driver = gallery();
    let (x, y) = driver.find("notes.txt").expect("caption on screen");
    // The tile's padding is one row above its icon line.
    assert!(y >= 2.0, "{}", driver.screen());
    driver.click(x, y - 2.0);
    assert_eq!(driver.app().selected, Some(0), "{}", driver.screen());
}

#[test]
fn a_button_inside_a_tile_keeps_its_own_click() {
    let mut driver = gallery();
    let (_, caption_y) = driver.find("song.ogg").expect("caption on screen");
    let screen = driver.screen();
    let (y, line) = screen
        .lines()
        .enumerate()
        .find(|(y, _)| *y as f32 > caption_y)
        .expect("the star buttons' row");
    let x = line.rfind("star").expect("third tile's star button");
    driver.click(line[..x].chars().count() as f32 + 1.0, y as f32);
    assert!(driver.app().starred[2], "{screen}");
    assert_eq!(driver.app().selected, None, "the button claimed the press");
}

#[test]
fn a_double_click_on_a_tile_opens_it() {
    let mut driver = gallery();
    let (x, y) = driver.find("photo.png").expect("caption on screen");
    driver.double_click(x, y);
    driver.render();
    assert_eq!(driver.app().opened, Some(1));
    assert!(
        driver.screen_contains("Opened: photo.png"),
        "{}",
        driver.screen()
    );
}

#[test]
fn a_click_outside_every_tile_reaches_no_container() {
    let mut driver = gallery();
    let (x, y) = driver.find("Click a tile").expect("hint on screen");
    driver.click(x, y);
    assert_eq!(driver.app().selected, None);
}

#[derive(Default)]
struct Nested {
    clicks: Vec<&'static str>,
}

impl View for Nested {
    type Msg = &'static str;
    fn view(&self) -> Node<&'static str> {
        column([
            text("outer").content(),
            column([text("inner").content()])
                .on_click("inner")
                .padding(16.0)
                .content(),
            text("after").content(),
        ])
        .on_click("outer")
    }
    fn update(&mut self, msg: &'static str) -> Command {
        self.clicks.push(msg);
        Command::None
    }
}

#[test]
fn unnamed_containers_are_routed_by_path_and_the_innermost_wins() {
    let mut driver = TuiDriver::new(Run::new(Nested::default()), 20, 8);
    click(&mut driver, "inner");
    click(&mut driver, "outer");
    click(&mut driver, "after");
    assert_eq!(driver.app().clicks, ["inner", "outer", "outer"]);
}

#[test]
fn a_right_click_reports_a_container_click_on_click_leaves_alone() {
    let mut driver = TuiDriver::new(Run::new(Nested::default()), 20, 8);
    let (x, y) = driver.find("inner").expect("on screen");
    driver.right_click(x, y);
    assert!(driver.app().clicks.is_empty());
    driver.click(x, y);
    assert_eq!(driver.app().clicks, ["inner"]);
}

#[derive(Default)]
struct ThreeDeep {
    messages: Vec<&'static str>,
}

impl View for ThreeDeep {
    type Msg = &'static str;
    fn view(&self) -> Node<&'static str> {
        column([
            text("top").content(),
            row([
                column([
                    text("label").content(),
                    button("go").id("go").on_click("go").content(),
                ])
                .id("inner")
                .on_click("inner")
                .padding(16.0)
                .content(),
                text("side").content(),
            ])
            .content(),
        ])
        .id("outer")
        .on_click("outer")
    }
    fn update(&mut self, msg: &'static str) -> Command {
        self.messages.push(msg);
        Command::None
    }
}

#[test]
fn a_three_deep_view_tree_routes_through_one_container_tree() {
    let mut driver = TuiDriver::new(Run::new(ThreeDeep::default()), 30, 10);
    let tree = driver.app().frame_tree(());
    // The whole view is one root node: the outer column as a `Container`,
    // holding the row and the inner column as nested `Container`s.
    assert_eq!(tree.nodes().len(), 1, "one root node");
    let root = &tree.nodes()[0];
    assert_eq!(root.id, WidgetId::new("outer"));
    assert!(
        root.widget.as_any().is::<Container>(),
        "the root is a Container"
    );
    assert!(tree.containers().is_empty(), "no flat clickable containers");
    // A leaf three containers down is still found by id at its placed rect.
    let go = tree.find(&WidgetId::new("go")).expect("nested leaf found");
    let (x, y) = driver.find("go").expect("button on screen");
    assert!(go.rect.contains(Point::new(x, y)));

    // The nested button answers a click, and the press bubbled through no
    // container: its own message only.
    click(&mut driver, "go");
    assert_eq!(driver.app().messages, ["go"]);
    // Passive text inside the inner column reports the inner column.
    click(&mut driver, "label");
    assert_eq!(driver.app().messages, ["go", "inner"]);
    // Text in the (unclickable) middle row bubbles past it to the outer
    // column.
    click(&mut driver, "side");
    assert_eq!(driver.app().messages, ["go", "inner", "outer"]);

    // Keyboard focus reaches the nested button and Enter activates it.
    driver.press_named(NamedKey::Tab);
    driver.press_named(NamedKey::Enter);
    assert_eq!(driver.app().messages, ["go", "inner", "outer", "go"]);
}

/// A leaf whose measured width always goes through
/// [`quadraui::LayoutCtx::text_width`] — unlike every built-in widget,
/// which measures a cell-grid `Units::Cells` width straight off
/// [`quadraui::text_util::display_width`] and so never disagrees with
/// [`LayoutCtx::text_width`]'s own no-measurer fallback
/// (`char_width * chars().count()`) on pure ASCII. Stands in for a
/// GTK/macOS/Win proportional-font widget: a wide (double-width) label
/// makes the fallback and the measurer-resolved width diverge even on
/// TUI, the only way this crate's own test suite can pin "the rect
/// `Run::render` paints at is the rect routing hit-tests against" without
/// a pixel backend.
#[derive(Clone)]
struct WideLabel {
    id: WidgetId,
    label: String,
}

impl A11yPrimitive for WideLabel {
    fn a11y_info(&self) -> A11yInfo {
        A11yInfo::default()
    }
}

impl Primitive for WideLabel {
    type Layout = Rect;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    fn measure(&self, ctx: &LayoutCtx, _avail: Size) -> NaturalSize {
        NaturalSize::new(
            Some(ctx.text_width(&self.label, FontRole::Chrome)),
            Some(1.0),
        )
    }

    fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
        rect
    }

    fn paint(&self, _layout: &Rect, _surface: &mut dyn PaintSurface, _env: &PaintEnv) {}
}

quadraui::non_interactive!(WideLabel);

impl Leaf for WideLabel {
    fn set_id(&mut self, id: WidgetId) {
        self.id = id;
    }
}

struct WideRow;

impl View for WideRow {
    type Msg = ();
    fn view(&self) -> Node<()> {
        row([
            widget(WideLabel {
                id: WidgetId::new("wide"),
                label: "水水".to_string(),
            })
            .content(),
            button("B").id("b").content(),
        ])
    }
    fn update(&mut self, _: ()) -> Command {
        Command::None
    }
}

#[test]
fn a_wide_glyph_leafs_content_width_paints_where_routing_hit_tests_it() {
    let driver = TuiDriver::new(Run::new(WideRow), 20, 1);
    let tree = driver.app().frame_tree(());
    let b = tree.find(&WidgetId::new("b")).expect("button routed");
    // "水水" is two `char`s but a four-cell display width: the
    // no-measurer fallback this regressed to would place "b" at x=2.0,
    // two cells short of where the backend's real (measurer-resolved,
    // same as `display_width` on TUI) width puts it.
    assert_eq!(b.rect.x, 4.0, "{}", driver.screen());
}
