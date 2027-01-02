#![cfg(feature = "tui")]
//! Black-box tests for live popup content (`ContentRouting::Content`): a
//! group button opens a popup holding a real `ComboBox`, and the combo —
//! not the group — receives the events that land on it, reports its own
//! `UiEvent`s under its own id, owns the dropdown it opens from inside
//! the popup, and keeps keyboard focus inside the popup's scope. The
//! group still learns when its popup is dismissed.
//!
//! Every test drives the real `TuiDriver` through the shared routing
//! engine; the app only applies the events it receives back onto the
//! descriptors it owns.

use quadraui::interactive::{RoutedEvent, SubTarget, WidgetAction};
use quadraui::popup::{ContentRouting, Popup, PopupKey};
use quadraui::primitive::{painted_sub_center, Size};
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    A11yInfo, A11yPrimitive, AppLogic, Backend, Button, Color, ComboBox, DrawsPrimitives, EventCx,
    FocusSpec, FormEvent, FrameTree, Handled, Interactive, LayoutCtx, NamedKey, PaintSurface,
    PointerKind, Primitive, Reaction, Rect, UiEvent, WidgetId,
};

const OPTIONS: [&str; 3] = ["Apple", "Apricot", "Banana"];
const GROUP_POPUP: PopupKey = PopupKey(1);

const GROUP: Rect = Rect::new(1.0, 1.0, 10.0, 1.0);
/// Where the group's popup drops: directly under the group button.
const POPUP: Rect = Rect::new(1.0, 2.0, 16.0, 1.0);
/// A button painted under the group's popup.
const UNDER: Rect = Rect::new(1.0, 2.0, 16.0, 1.0);
/// A button the popups never cover.
const ASIDE: Rect = Rect::new(24.0, 1.0, 10.0, 1.0);

/// A collapsed group: a one-row button whose popup holds the group's
/// combo as live content while `open` is set.
#[derive(Clone)]
struct Group {
    id: WidgetId,
    open: bool,
    combo: ComboBox,
}

enum GroupAction {
    Toggle,
    Dismissed,
    /// A `PopupEvent` reached the owner — live content must never send one.
    PopupEvent,
}

impl WidgetAction for GroupAction {
    fn into_ui_event(self, id: WidgetId) -> UiEvent {
        UiEvent::TextCopied(match self {
            GroupAction::Toggle => format!("{id}:toggle"),
            GroupAction::Dismissed => format!("{id}:dismissed"),
            GroupAction::PopupEvent => format!("{id}:popup-event"),
        })
    }
}

impl A11yPrimitive for Group {
    fn a11y_info(&self) -> A11yInfo {
        A11yInfo::default()
    }
}

impl Primitive for Group {
    type Layout = Rect;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
        rect
    }

    fn paint(&self, layout: &Rect, surface: &mut dyn PaintSurface, _env: &quadraui::PaintEnv) {
        surface.surface_draw_text_run(*layout, "GROUP", Color::rgb(255, 255, 255));
    }

    fn paint_cells(
        &self,
        layout: &Rect,
        cells: &mut dyn quadraui::CellSurface,
        _env: &quadraui::PaintEnv,
    ) {
        cells.put_str_clipped(
            layout.x as u16,
            layout.y as u16,
            "GROUP",
            layout.width as u16,
            quadraui::CellSurfaceStyle::default(),
        );
    }
}

impl Interactive for Group {
    type State = ();
    type Action = GroupAction;

    const OPENS_POPUPS: bool = true;

    fn focus(&self) -> FocusSpec {
        FocusSpec::Stop
    }

    fn handle(
        &self,
        _state: &mut (),
        event: &RoutedEvent,
        _layout: &Rect,
        _cx: &mut EventCx,
    ) -> Handled<GroupAction> {
        match event {
            RoutedEvent::Pointer {
                kind: PointerKind::Down(_),
                ..
            } => Handled::Event(GroupAction::Toggle),
            RoutedEvent::PopupDismissed { popup, .. } if *popup == GROUP_POPUP => {
                Handled::Event(GroupAction::Dismissed)
            }
            RoutedEvent::PopupEvent { .. } => Handled::Event(GroupAction::PopupEvent),
            _ => Handled::Ignored,
        }
    }

    fn popups(&self, _state: &(), layout: &Rect) -> Vec<Popup> {
        if !self.open {
            return Vec::new();
        }
        let anchor = Rect::new(0.0, 0.0, layout.width, layout.height);
        vec![Popup::new(
            GROUP_POPUP,
            anchor,
            Size::new(POPUP.width, POPUP.height),
            self.combo.clone(),
        )
        .routing(ContentRouting::Content)]
    }
}

struct ContentApp {
    group: Group,
    under: Button,
    aside: Button,
    received: Vec<String>,
}

impl ContentApp {
    fn new() -> Self {
        let mut combo = ComboBox::new(
            WidgetId::new("group:fruit"),
            OPTIONS.iter().map(|s| (*s).to_string()).collect(),
        );
        combo.focused = true;
        Self {
            group: Group {
                id: WidgetId::new("group"),
                open: false,
                combo,
            },
            under: Button::new(WidgetId::new("under"), "UNDERNEATH"),
            aside: Button::new(WidgetId::new("aside"), "ASIDE"),
            received: Vec::new(),
        }
    }

    fn combo(&self) -> &ComboBox {
        &self.group.combo
    }
}

impl AppLogic for ContentApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let _ = backend.draw_dyn(GROUP, &self.group, &());
        let _ = backend.draw_dyn(UNDER, &self.under, &());
        let _ = backend.draw_dyn(ASIDE, &self.aside, &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.group.id, GROUP, Box::new(self.group.clone()));
        tree.push(self.under.id, UNDER, Box::new(self.under.clone()));
        tree.push(self.aside.id, ASIDE, Box::new(self.aside.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        let combo_id = self.group.combo.id;
        let combo = &mut self.group.combo;
        match event {
            UiEvent::TextCopied(text) => {
                if text == "group:toggle" {
                    self.group.open = !self.group.open;
                } else if text == "group:dismissed" {
                    self.group.open = false;
                }
                self.received.push(text);
            }
            UiEvent::Form(id, form) if id == combo_id => match form {
                FormEvent::ComboBoxTextChanged { value, .. } => {
                    self.received.push(format!("{id}:text({value})"));
                    combo.text = value;
                    combo.open = true;
                }
                FormEvent::ComboBoxHighlightChanged { index, .. } => {
                    self.received.push(format!("{id}:highlight({index})"));
                    combo.highlighted = Some(index);
                }
                FormEvent::ComboBoxCommitted { value, .. } => {
                    self.received.push(format!("{id}:committed({value})"));
                    combo.committed = value.clone();
                    combo.text = value;
                    combo.open = false;
                    combo.highlighted = None;
                }
                FormEvent::ComboBoxCancelled { .. } => {
                    self.received.push(format!("{id}:cancelled"));
                    combo.text = combo.committed.clone();
                    combo.open = false;
                    combo.highlighted = None;
                }
                _ => return Reaction::Continue,
            },
            UiEvent::ButtonActivated { widget } => {
                self.received.push(format!("button({widget})"));
            }
            _ => return Reaction::Continue,
        }
        Reaction::Redraw
    }
}

fn driver() -> TuiDriver<ContentApp> {
    let mut driver = TuiDriver::new(ContentApp::new(), 40, 12);
    driver.set_double_click_folding(false);
    driver.render();
    driver
}

/// Open the group's popup, then open the combo inside it by clicking its
/// field.
fn open_combo_in_popup(driver: &mut TuiDriver<ContentApp>) {
    driver.click(GROUP.x + 1.0, GROUP.y);
    assert!(driver.app().group.open, "a click on the group opens it");
    driver.click(POPUP.x + 1.0, POPUP.y);
    assert!(
        driver.app().combo().open,
        "a click on the combo inside the popup opens its list: {:?}",
        driver.app().received
    );
}

fn leaked(driver: &TuiDriver<ContentApp>) -> Vec<String> {
    driver
        .app()
        .received
        .iter()
        .filter(|e| e.as_str() == "group:popup-event" || e.starts_with("button("))
        .cloned()
        .collect()
}

#[test]
fn the_popup_paints_its_live_content_over_the_widget_beneath() {
    let mut driver = driver();
    assert!(driver.screen_contains("UNDERNEATH"), "{}", driver.screen());
    driver.click(GROUP.x + 1.0, GROUP.y);
    assert!(!driver.screen_contains("UNDERNEATH"), "{}", driver.screen());
    let popups = quadraui::popup::painted_popups();
    assert_eq!(popups.len(), 1);
    assert_eq!(popups[0].owner, driver.app().group.id);
    assert_eq!(popups[0].rect, POPUP);
}

#[test]
fn a_press_on_the_content_reaches_the_content_not_the_owner() {
    let mut driver = driver();
    open_combo_in_popup(&mut driver);
    let combo = driver.app().combo().id;
    assert!(
        driver
            .app()
            .received
            .iter()
            .any(|e| e.starts_with(&format!("{combo}:"))),
        "the combo reports its own event under its own id: {:?}",
        driver.app().received
    );
    assert!(leaked(&driver).is_empty(), "{:?}", leaked(&driver));
    assert!(driver.app().group.open, "the group's popup stays open");
}

#[test]
fn the_content_owns_the_dropdown_it_opens_and_a_row_click_commits() {
    let mut driver = driver();
    open_combo_in_popup(&mut driver);
    let combo = driver.app().combo().id;

    let popups = quadraui::popup::painted_popups();
    assert_eq!(popups.len(), 2, "{popups:?}");
    assert_eq!(
        popups[1].owner, combo,
        "the combo's list belongs to the combo, not the group"
    );
    for option in OPTIONS {
        assert!(driver.screen_contains(option), "{}", driver.screen());
    }

    let dropdown = driver.app().combo().dropdown_id();
    let (x, y) = painted_sub_center(&dropdown, SubTarget(2)).expect("third row painted");
    driver.click(x, y);

    assert_eq!(driver.app().combo().committed, "Banana");
    assert!(!driver.app().combo().open);
    assert!(
        driver
            .app()
            .received
            .contains(&format!("{combo}:committed(Banana)")),
        "{:?}",
        driver.app().received
    );
    assert!(driver.app().group.open, "choosing keeps the group open");
    assert!(leaked(&driver).is_empty(), "{:?}", leaked(&driver));
}

#[test]
fn keys_reach_the_focused_content_inside_the_popup() {
    let mut driver = driver();
    open_combo_in_popup(&mut driver);
    let combo = driver.app().combo().id;
    let focused =
        |driver: &TuiDriver<ContentApp>| driver.backend().focus_tree().focused_id().copied();
    assert_eq!(focused(&driver), Some(combo), "a press focuses the content");

    driver.press_named(NamedKey::Down);
    driver.press_named(NamedKey::Down);
    assert_eq!(
        driver.app().combo().highlighted,
        Some(1),
        "{:?}",
        driver.app().received
    );
    driver.press_named(NamedKey::Enter);
    assert_eq!(driver.app().combo().committed, "Apricot");
    assert!(driver.app().group.open);
    assert_eq!(
        focused(&driver),
        Some(combo),
        "focus stays in the popup's scope"
    );
    assert!(leaked(&driver).is_empty(), "{:?}", leaked(&driver));
}

#[test]
fn tab_cycles_within_the_popups_focus_scope() {
    let mut driver = driver();
    open_combo_in_popup(&mut driver);
    let combo = driver.app().combo().id;
    driver.press_named(NamedKey::Escape);
    assert!(!driver.app().combo().open);

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.backend().focus_tree().focused_id().copied(),
        Some(combo),
        "the popup's only stop keeps focus; Tab never reaches the buttons beneath"
    );
}

#[test]
fn escape_closes_the_innermost_popup_first() {
    let mut driver = driver();
    open_combo_in_popup(&mut driver);

    driver.press_named(NamedKey::Escape);
    assert!(!driver.app().combo().open, "Escape closes the combo's list");
    assert!(driver.app().group.open, "the group's popup stays open");

    driver.press_named(NamedKey::Escape);
    assert!(!driver.app().group.open, "a second Escape closes the group");
    assert!(driver
        .app()
        .received
        .contains(&"group:dismissed".to_string()));
}

#[test]
fn an_outside_click_dismisses_the_popup_to_its_owner() {
    let mut driver = driver();
    open_combo_in_popup(&mut driver);

    driver.click(ASIDE.x + 1.0, ASIDE.y);
    assert!(!driver.app().group.open);
    assert!(!driver.app().combo().open);
    let received = &driver.app().received;
    assert!(
        received.contains(&"group:dismissed".to_string()),
        "{received:?}"
    );
    assert!(
        received.contains(&"button(aside)".to_string()),
        "the press still reaches its target: {received:?}"
    );
    assert!(quadraui::popup::painted_popups().is_empty());
}
