#![cfg(feature = "tui")]
//! Black-box tests for `ToolbarButton::Combo` on the widget contract: a
//! bar holding dropdown combos is painted as a widget through
//! `DrawsPrimitives::draw_dyn`, registered in the app's `FrameTree`, and
//! driven through the real routing engine. A combo's list is the bar's own
//! popup, so a row press must come back to the app as a
//! `ToolbarEvent::ComboCommitted` naming the combo's id — with no
//! app-side hit-testing.

use quadraui::tui::testing::TuiDriver;
use quadraui::{
    AppLogic, Backend, ComboBox, DrawsPrimitives, FrameTree, NamedKey, Reaction, Rect, Toolbar,
    ToolbarButton, ToolbarEvent, ToolbarItemWidth, UiEvent, WidgetId,
};

/// A plain, icon-less action — used only as a [`ToolbarButton::Group`]
/// child, so `IconOnly` buys the group nothing and
/// [`quadraui::ToolbarButton`]'s own degrade ladder (see
/// `choose_group_tiers`) steps straight to `Flat` once the bar is too
/// narrow for `Full`.
fn plain_action(id: &str, label: &str) -> ToolbarButton {
    ToolbarButton::Action {
        id: WidgetId::new(id),
        label: label.into(),
        icon: None,
        key_hint: None,
        enabled: true,
        is_active: false,
        tooltip: String::new(),
        spec: None,
    }
}

const BAR: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 60.0,
    height: 1.0,
};

fn combo(id: &str, options: &[&str], value: &str, editable: bool, disabled: bool) -> ToolbarButton {
    let id = WidgetId::new(id);
    let mut combo = ComboBox::new(id, options.iter().map(|o| o.to_string()).collect());
    combo.text = value.into();
    combo.committed = value.into();
    combo.disabled = disabled;
    ToolbarButton::Combo {
        id,
        combo,
        width: ToolbarItemWidth::Fixed(12.0),
        editable,
    }
}

/// A bar of combos, painted and routed as a plain widget; every
/// `ToolbarEvent` is recorded and applied back to the descriptor.
struct ComboBarApp {
    bar: Toolbar,
    events: Vec<ToolbarEvent>,
}

impl ComboBarApp {
    fn new() -> Self {
        Self {
            bar: Toolbar::new(WidgetId::new("bar")).with_buttons(vec![
                combo(
                    "font",
                    &["Arial", "Calibri", "Georgia"],
                    "Calibri",
                    false,
                    false,
                ),
                combo("size", &["10", "11", "12"], "11", true, false),
                combo("locked", &["One", "Two"], "One", false, true),
            ]),
            events: Vec::new(),
        }
    }

    fn last(&self) -> Option<&ToolbarEvent> {
        self.events.last()
    }

    fn committed(&self, id: &str) -> String {
        self.bar
            .buttons
            .iter()
            .find_map(|btn| match btn {
                ToolbarButton::Combo { id: bid, combo, .. } if bid.as_str() == id => {
                    Some(combo.committed.clone())
                }
                _ => None,
            })
            .unwrap_or_default()
    }
}

impl AppLogic for ComboBarApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        backend.draw_dyn(BAR, &self.bar, &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.bar.id, BAR, Box::new(self.bar.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::Toolbar(bar, event) => {
                assert_eq!(bar, self.bar.id, "events arrive under the bar's id");
                self.bar.apply_combo_event(&event);
                self.events.push(event);
                Reaction::Redraw
            }
            _ => Reaction::Continue,
        }
    }
}

fn driver() -> TuiDriver<ComboBarApp> {
    let mut driver = TuiDriver::new(ComboBarApp::new(), 60, 8);
    driver.set_double_click_folding(false);
    driver
}

#[test]
fn a_click_opens_the_list_and_a_row_press_commits_it() {
    let mut driver = driver();
    let (x, y) = driver.find("[Calibri").expect("font combo paints");
    driver.click(x + 1.0, y);
    assert_eq!(
        driver.app().last(),
        Some(&ToolbarEvent::ComboOpened {
            id: WidgetId::new("font")
        })
    );
    // The untouched combo lists every option, not only its own value.
    let (ax, ay) = driver.find("Arial").expect("list paints");
    driver.click(ax, ay);
    assert_eq!(
        driver.app().last(),
        Some(&ToolbarEvent::ComboCommitted {
            id: WidgetId::new("font"),
            value: "Arial".into()
        })
    );
    assert_eq!(driver.app().committed("font"), "Arial");
}

#[test]
fn a_second_click_on_an_open_combo_cancels_it() {
    let mut driver = driver();
    let (x, y) = driver.find("[Calibri").expect("font combo paints");
    driver.click(x + 1.0, y);
    driver.click(x + 1.0, y);
    assert_eq!(
        driver.app().last(),
        Some(&ToolbarEvent::ComboCancelled {
            id: WidgetId::new("font")
        })
    );
    assert!(!driver.screen_contains("Georgia"), "{}", driver.screen());
}

#[test]
fn typing_filters_an_editable_combo_and_enter_commits_the_text() {
    let mut driver = driver();
    let (x, y) = driver.find("[11").expect("size combo paints");
    driver.click(x + 1.0, y);
    driver.type_char('2');
    assert_eq!(
        driver.app().last(),
        Some(&ToolbarEvent::ComboChanged {
            id: WidgetId::new("size"),
            value: "112".into()
        })
    );
    driver.press_named(NamedKey::Backspace);
    driver.press_named(NamedKey::Backspace);
    // "1" filters the list; nothing is highlighted, so Enter commits the
    // typed text verbatim.
    driver.press_named(NamedKey::Enter);
    assert_eq!(
        driver.app().last(),
        Some(&ToolbarEvent::ComboCommitted {
            id: WidgetId::new("size"),
            value: "1".into()
        })
    );
}

#[test]
fn a_non_editable_combo_ignores_typing() {
    let mut driver = driver();
    let (x, y) = driver.find("[Calibri").expect("font combo paints");
    driver.click(x + 1.0, y);
    let before = driver.app().events.len();
    driver.type_char('z');
    assert_eq!(
        driver.app().events.len(),
        before,
        "{:?}",
        driver.app().events
    );
}

#[test]
fn a_disabled_combo_is_inert() {
    let mut driver = driver();
    let (x, y) = driver.find("[One").expect("disabled combo still paints");
    driver.click(x + 1.0, y);
    assert!(driver.app().events.is_empty(), "{:?}", driver.app().events);
    assert!(!driver.screen_contains("Two"), "{}", driver.screen());
}

/// Narrow enough that the leading [`ToolbarButton::Group`] below degrades
/// to `GroupDegradeTier::Flat`: its two icon-less children splice into
/// the bar as ordinary items, shifting the font combo's tiered index one
/// slot ahead of its own [`Toolbar::buttons`] index. A regression bed for
/// a popup keyed in the wrong index space.
const NARROW_BAR: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 26.0,
    height: 1.0,
};

struct FlattenedGroupBeforeComboApp {
    bar: Toolbar,
    events: Vec<ToolbarEvent>,
}

impl FlattenedGroupBeforeComboApp {
    fn new() -> Self {
        Self {
            bar: Toolbar::new(WidgetId::new("bar")).with_buttons(vec![
                ToolbarButton::Group {
                    id: WidgetId::new("edit"),
                    items: vec![plain_action("cut", "Cut"), plain_action("copy", "Copy")],
                    exclusive: false,
                    label: None,
                    caption: None,
                },
                combo(
                    "font",
                    &["Arial", "Calibri", "Georgia"],
                    "Calibri",
                    false,
                    false,
                ),
            ]),
            events: Vec::new(),
        }
    }

    fn last(&self) -> Option<&ToolbarEvent> {
        self.events.last()
    }
}

impl AppLogic for FlattenedGroupBeforeComboApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        backend.draw_dyn(NARROW_BAR, &self.bar, &());
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.bar.id, NARROW_BAR, Box::new(self.bar.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        match event {
            UiEvent::Toolbar(bar, event) => {
                assert_eq!(bar, self.bar.id, "events arrive under the bar's id");
                self.bar.apply_combo_event(&event);
                self.events.push(event);
                Reaction::Redraw
            }
            _ => Reaction::Continue,
        }
    }
}

#[test]
fn a_combo_after_a_flattened_group_still_opens_and_commits() {
    let mut driver = TuiDriver::new(FlattenedGroupBeforeComboApp::new(), 26, 8);
    driver.set_double_click_folding(false);
    // The group's two children now splice into the bar ahead of the
    // combo — proof the group actually flattened, not just "the combo
    // still paints".
    assert!(driver.screen_contains("[ Cut ]"), "{}", driver.screen());
    assert!(driver.screen_contains("[ Copy ]"), "{}", driver.screen());

    let (x, y) = driver.find("[Calibri").expect("font combo paints");
    driver.click(x + 1.0, y);
    assert_eq!(
        driver.app().last(),
        Some(&ToolbarEvent::ComboOpened {
            id: WidgetId::new("font")
        }),
        "a row press on the flattened bar must still resolve this combo's \
         own popup key, not whatever sits at its tiered index"
    );
    let (ax, ay) = driver.find("Arial").expect("list paints");
    driver.click(ax, ay);
    assert_eq!(
        driver.app().last(),
        Some(&ToolbarEvent::ComboCommitted {
            id: WidgetId::new("font"),
            value: "Arial".into()
        })
    );
}
