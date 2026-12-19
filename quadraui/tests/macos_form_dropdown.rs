#![cfg(all(feature = "macos", target_os = "macos"))]
//! Headless `MacDriver` paint->click round trip for a `Form`'s
//! `FieldKind::Dropdown` field, on the real CoreGraphics/CoreText
//! backend — the native-pixel twin of `tests/tui_widgets_a/widget_contract_form.rs`'s
//! `DropdownApp` suite.
//!
//! A click opens the option-list popup with no app round-trip through
//! `Form::focused_field` (the field press latches `FormState::dropdown_open`
//! directly), and the popup floats above the rows below the field —
//! their painted positions never move, on a pixel backend exactly as on
//! a cell grid.

use quadraui::macos::testing::MacDriver;
use quadraui::{
    AppLogic, Backend, FieldKind, Form, FormEvent, FormField, FrameTree, Reaction, Rect,
    ScreenLayout, StyledText, Surface, UiEvent, WidgetId,
};

const CANVAS_W: u32 = 360;
const CANVAS_H: u32 = 260;
const FORM: Rect = Rect::new(8.0, 8.0, 320.0, 240.0);

fn field(id: &str, label: &str, kind: FieldKind) -> FormField {
    FormField {
        id: WidgetId::new(id),
        label: StyledText::plain(label),
        kind,
        hint: StyledText::plain(""),
        disabled: false,
        validation: None,
        label_position: None,
        label_align: None,
        label_width: None,
        tab_index: None,
        control_width: None,
        min_control_width: None,
        row_align: None,
    }
}

/// A `Dropdown` field with a plain field below it, so the open popup's
/// own row(s) land on space the form otherwise leaves blank rather than
/// on `Wrap` — proof `Wrap`'s painted position never moves.
struct DropdownApp {
    form: Form,
    applied: Vec<String>,
}

impl DropdownApp {
    fn new() -> Self {
        let form = Form {
            id: WidgetId::new("settings"),
            fields: vec![
                field(
                    "theme",
                    "Theme",
                    FieldKind::Dropdown {
                        options: vec![StyledText::plain("Light"), StyledText::plain("Dark")],
                        selected_idx: 0,
                    },
                ),
                field("wrap", "Wrap", FieldKind::Toggle { value: false }),
            ],
            focused_field: None,
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        };
        Self {
            form,
            applied: Vec::new(),
        }
    }
}

impl AppLogic for DropdownApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: FORM,
            widget: Box::new(self.form.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.form.id, FORM, Box::new(self.form.clone()));
        tree
    }

    // Never applies `FormEvent::FocusChanged` back onto
    // `self.form.focused_field` — the open latch is `Form`'s own
    // persistent state, not something this host has to round-trip.
    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        let UiEvent::Form(id, form_event) = event else {
            return Reaction::Continue;
        };
        if id != self.form.id {
            return Reaction::Continue;
        }
        if let FormEvent::DropdownChanged { id, selected_idx } = form_event {
            self.applied
                .push(format!("dropdown({}={selected_idx})", id.as_str()));
            if let Some(f) = self.form.fields.iter_mut().find(|f| f.id == id) {
                if let FieldKind::Dropdown {
                    selected_idx: s, ..
                } = &mut f.kind
                {
                    *s = selected_idx;
                }
            }
            return Reaction::Redraw;
        }
        Reaction::Continue
    }
}

fn click_row(driver: &mut MacDriver<DropdownApp>, label: &str) {
    let (x, y) = driver
        .find(label)
        .unwrap_or_else(|| panic!("{label}'s row is painted:\n{:?}", driver.painted_texts()));
    driver.click(x, y);
}

#[test]
fn clicking_a_dropdown_field_opens_its_popup_without_moving_the_row_below() {
    let mut driver = MacDriver::new(DropdownApp::new(), CANVAS_W, CANVAS_H);
    let wrap_before = driver.find("Wrap").expect("Wrap row painted");

    click_row(&mut driver, "Theme");
    assert!(
        driver.screen_contains("Dark"),
        "the open list's option must paint: {:?}",
        driver.painted_texts()
    );

    let wrap_after = driver.find("Wrap").expect("Wrap row still painted");
    assert_eq!(
        wrap_before,
        wrap_after,
        "the row below the dropdown must not move when its popup opens \
         on a native pixel backend, same as on a cell grid: {:?}",
        driver.painted_texts()
    );
}

#[test]
fn picking_an_option_commits_it_and_closes_the_popup() {
    let mut driver = MacDriver::new(DropdownApp::new(), CANVAS_W, CANVAS_H);
    click_row(&mut driver, "Theme");
    assert!(driver.screen_contains("Dark"));

    click_row(&mut driver, "Dark");
    assert_eq!(driver.app().applied, vec!["dropdown(theme=1)".to_string()]);
    assert_eq!(
        driver.app().form.fields[0].kind,
        FieldKind::Dropdown {
            options: vec![StyledText::plain("Light"), StyledText::plain("Dark")],
            selected_idx: 1,
        }
    );
    // "Light" was only the popup's own row — its disappearing (not just
    // a new selection) proves the list closed.
    assert!(
        !driver.screen_contains("Light"),
        "{:?}",
        driver.painted_texts()
    );
}
