#![cfg(feature = "tui")]
//! Black-box `TuiDriver` test for `Form` on the widget contract: the
//! form reaches the frame as a type-erased `Surface::Widget`, is painted
//! through `DynWidget::paint` → `Primitive::paint_cells`, and is
//! registered in the app's `FrameTree` so input is routed through the
//! shared widget-contract engine — `UiEvent` into
//! `quadraui::runtime::preprocess_event`'s widget routing (hit test,
//! click-to-focus, `Interactive::handle`) and back out as the `UiEvent`
//! this test's own `AppLogic::handle` applies onto the owned `Form`,
//! which the next `render` paints.
//!
//! Never a direct call into `Interactive::handle`/`Primitive::layout`
//! that would skip the routing engine, and never a call into
//! `ScrolledForm::handle_event` — this is the routing-engine
//! path, not the raw-event-host one.

use quadraui::{
    AppLogic, Backend, FieldKind, Form, FormEvent, FormField, FrameTree, Key, Modifiers, NamedKey,
    Reaction, Rect, ScreenLayout, StyledText, Surface, UiEvent, WidgetId,
};

use quadraui::tui::testing::TuiDriver;

const COLS: u16 = 44;
const ROWS: u16 = 12;
const FORM: Rect = Rect::new(1.0, 1.0, 40.0, 8.0);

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

/// One form, drawn and routed as a `Surface::Widget`, plus a record of
/// every event the host was told to apply.
struct FormApp {
    form: Form,
    applied: Vec<String>,
}

impl FormApp {
    fn new() -> Self {
        let form = Form {
            id: WidgetId::new("settings"),
            fields: vec![
                field("hdr", "Editor", FieldKind::Label),
                field("wrap", "Wrap", FieldKind::Toggle { value: false }),
                field(
                    "font",
                    "Font",
                    FieldKind::TextInput {
                        value: "Mono".to_string(),
                        placeholder: String::new(),
                        cursor: None,
                        selection_anchor: None,
                    },
                ),
                field("apply", "Apply", FieldKind::Button),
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

    /// `kind` of the field named `id`, for asserting on an applied value.
    fn kind(&self, id: &str) -> &FieldKind {
        let id = WidgetId::new(id);
        &self
            .form
            .fields
            .iter()
            .find(|f| f.id == id)
            .expect("field is on the form")
            .kind
    }
}

impl FormApp {
    /// A one-field form, so that field is both the first and the last
    /// focus stop — every `Up`/`Down` on it is at
    /// `focus_at_boundary`, the case that must still reach
    /// [`AppLogic::handle`] as a raw `KeyPressed` rather than being
    /// swallowed with nowhere to move focus to.
    fn with_single_text_field() -> Self {
        let mut app = Self::new();
        app.form.fields = vec![field(
            "font",
            "Font",
            FieldKind::TextInput {
                value: "Mono".to_string(),
                placeholder: String::new(),
                cursor: None,
                selection_anchor: None,
            },
        )];
        app
    }
}

impl AppLogic for FormApp {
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

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::TextCopied(text) = &event {
            self.applied.push(format!("copied({text})"));
            return Reaction::Continue;
        }
        // Proof an unclaimed arrow key actually reaches the app, the
        // same way an unclaimed `Escape` already does — not merely
        // "no longer swallowed inside `Form`".
        if let UiEvent::KeyPressed {
            key: Key::Named(named @ (NamedKey::Up | NamedKey::Down)),
            ..
        } = &event
        {
            self.applied.push(format!("raw_key({named:?})"));
            return Reaction::Continue;
        }
        let UiEvent::Form(id, form_event) = event else {
            return Reaction::Continue;
        };
        if id != self.form.id {
            return Reaction::Continue;
        }
        match form_event {
            FormEvent::FocusChanged { id } => {
                self.applied.push(format!("focus({})", id.as_str()));
                self.form.focused_field = Some(id);
            }
            FormEvent::ToggleChanged { id, value } => {
                self.applied
                    .push(format!("toggle({}={value})", id.as_str()));
                if let Some(f) = self.form.fields.iter_mut().find(|f| f.id == id) {
                    if let FieldKind::Toggle { value: v } = &mut f.kind {
                        *v = value;
                    }
                }
            }
            FormEvent::TextInputChanged { id, ref value } => {
                self.applied.push(format!("text({}={value})", id.as_str()));
                if let Some(f) = self.form.fields.iter_mut().find(|f| f.id == id) {
                    if let FieldKind::TextInput { value: v, .. } = &mut f.kind {
                        *v = value.clone();
                    }
                }
            }
            FormEvent::ButtonClicked { id } => {
                self.applied.push(format!("click({})", id.as_str()));
            }
            _ => return Reaction::Continue,
        }
        Reaction::Redraw
    }
}

fn driver() -> TuiDriver<FormApp> {
    let mut driver = TuiDriver::new(FormApp::new(), COLS, ROWS);
    // Two deliberate single clicks on the same row back to back would
    // otherwise fold into one double-click.
    driver.set_double_click_folding(false);
    driver
}

/// Shift-Tab, which `TuiDriver` has no shorthand for — delivered as the
/// `KeyPressed` a backend sends, so it goes through the same routing
/// engine every other key in this file does.
fn shift_tab(driver: &mut TuiDriver<FormApp>) {
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Named(NamedKey::Tab),
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
}

/// Click a row so the widget-contract click-to-focus step runs —
/// nothing routes a key to the form until then. Found by its label, so
/// this never hardcodes a coordinate. Generic over the app so
/// [`DropdownApp`]'s own tests share it with [`FormApp`]'s.
fn click_row<A: AppLogic<AreaId = ()>>(driver: &mut TuiDriver<A>, label: &str) {
    let (x, y) = driver
        .find(label)
        .unwrap_or_else(|| panic!("{label}'s row is painted:\n{}", driver.screen()));
    driver.click(x, y);
}

#[test]
fn a_surface_widget_form_paints_its_label_column_and_every_field_control() {
    let driver = driver();
    let screen = driver.screen();
    for label in ["Editor", "Wrap", "Font", "Apply"] {
        assert!(driver.screen_contains(label), "{label}:\n{screen}");
    }
    // The toggle's own glyph and the text field's value, not just the
    // labels — proof the per-`FieldKind` controls painted too.
    assert!(driver.screen_contains("[ ]"), "toggle glyph:\n{screen}");
    assert!(driver.screen_contains("Mono"), "text value:\n{screen}");
}

#[test]
fn clicking_a_toggle_row_flips_it_through_the_routing_engine() {
    let mut driver = driver();
    click_row(&mut driver, "Wrap");

    assert_eq!(
        driver.app().applied,
        vec!["toggle(wrap=true)".to_string()],
        "{}",
        driver.screen()
    );
    assert_eq!(
        driver.app().kind("wrap"),
        &FieldKind::Toggle { value: true }
    );
    assert!(driver.screen_contains("[x]"), "{}", driver.screen());
}

#[test]
fn clicking_a_button_row_emits_its_click_not_a_focus_change() {
    let mut driver = driver();
    click_row(&mut driver, "Apply");
    assert_eq!(
        driver.app().applied,
        vec!["click(apply)".to_string()],
        "{}",
        driver.screen()
    );
}

#[test]
fn tab_walks_the_forms_own_focus_stops_and_shift_tab_walks_back() {
    let mut driver = driver();
    // Focus the form by clicking a row that only focuses (a text field),
    // then let Tab take over from there.
    click_row(&mut driver, "Font");
    assert_eq!(driver.app().form.focused_field, Some(WidgetId::new("font")));

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        driver.app().form.focused_field,
        Some(WidgetId::new("apply")),
        "Tab moves to the next focusable field, skipping the Label header"
    );

    // Wrapping round the end lands back on the first stop, not on the
    // `FieldKind::Label` header, which is not a focus stop.
    driver.press_named(NamedKey::Tab);
    assert_eq!(driver.app().form.focused_field, Some(WidgetId::new("wrap")));

    shift_tab(&mut driver);
    assert_eq!(
        driver.app().form.focused_field,
        Some(WidgetId::new("apply"))
    );
}

#[test]
fn typing_into_a_focused_text_field_edits_it_and_repaints_the_value() {
    let mut driver = driver();
    click_row(&mut driver, "Font");

    driver.type_char('X');
    assert_eq!(
        driver.app().kind("font"),
        &FieldKind::TextInput {
            value: "MonoX".to_string(),
            placeholder: String::new(),
            cursor: None,
            selection_anchor: None,
        },
        "{}",
        driver.screen()
    );
    assert!(driver.screen_contains("MonoX"), "{}", driver.screen());

    driver.press_named(NamedKey::Backspace);
    driver.press_named(NamedKey::Backspace);
    assert!(driver.screen_contains("Mon"), "{}", driver.screen());
    assert!(!driver.screen_contains("Mono"), "{}", driver.screen());
}

#[test]
fn a_space_on_a_focused_toggle_flips_it_instead_of_typing_into_it() {
    let mut driver = driver();
    click_row(&mut driver, "Font");
    shift_tab(&mut driver);
    assert_eq!(driver.app().form.focused_field, Some(WidgetId::new("wrap")));

    driver.type_char(' ');
    assert_eq!(
        driver.app().kind("wrap"),
        &FieldKind::Toggle { value: true }
    );
    assert!(driver.screen_contains("[x]"), "{}", driver.screen());
}

fn chord(driver: &mut TuiDriver<FormApp>, ch: char) {
    driver.dispatch(UiEvent::KeyPressed {
        key: Key::Char(ch),
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
}

#[test]
fn ctrl_a_then_ctrl_c_copies_a_focused_text_fields_value() {
    let mut driver = driver();
    click_row(&mut driver, "Font");
    driver.app_mut().applied.clear();

    chord(&mut driver, 'a');
    chord(&mut driver, 'c');
    assert_eq!(driver.app().applied, vec!["copied(Mono)".to_string()]);
}

#[test]
fn ctrl_z_on_a_focused_text_field_does_not_type_a_z() {
    let mut driver = driver();
    click_row(&mut driver, "Font");
    driver.app_mut().applied.clear();

    chord(&mut driver, 'z');
    assert!(
        driver.app().applied.is_empty(),
        "{:?}",
        driver.app().applied
    );
    assert!(driver.screen_contains("Mono"), "{}", driver.screen());
    assert!(!driver.screen_contains("Monoz"), "{}", driver.screen());
}

#[test]
fn ctrl_z_on_a_focused_text_field_undoes_the_last_keystroke() {
    let mut driver = driver();
    click_row(&mut driver, "Font");
    driver.type_char('X');
    driver.type_char('Y');
    assert!(driver.screen_contains("MonoXY"), "{}", driver.screen());

    chord(&mut driver, 'z');
    assert!(driver.screen_contains("MonoX"), "{}", driver.screen());
    assert!(!driver.screen_contains("MonoXY"), "{}", driver.screen());

    chord(&mut driver, 'z');
    assert!(!driver.screen_contains("MonoX"), "{}", driver.screen());
    assert!(driver.screen_contains("Mono"), "{}", driver.screen());
}

#[test]
fn down_on_a_focused_text_field_moves_focus_to_the_next_field() {
    let mut driver = driver();
    click_row(&mut driver, "Font");
    assert_eq!(driver.app().form.focused_field, Some(WidgetId::new("font")));

    driver.press_named(NamedKey::Down);
    assert_eq!(
        driver.app().form.focused_field,
        Some(WidgetId::new("apply")),
        "Down moves focus to the next focus stop, same as Tab, instead \
         of being swallowed by the focused TextInput with no effect:\n{}",
        driver.screen()
    );
}

#[test]
fn up_on_a_focused_text_field_moves_focus_to_the_previous_field() {
    let mut driver = driver();
    click_row(&mut driver, "Font");

    driver.press_named(NamedKey::Up);
    assert_eq!(
        driver.app().form.focused_field,
        Some(WidgetId::new("wrap")),
        "{}",
        driver.screen()
    );
}

#[test]
fn down_on_a_focused_text_field_at_the_last_focus_stop_reaches_the_app_as_a_raw_key() {
    let mut driver = TuiDriver::new(FormApp::with_single_text_field(), COLS, ROWS);
    click_row(&mut driver, "Font");
    assert_eq!(driver.app().form.focused_field, Some(WidgetId::new("font")));
    driver.app_mut().applied.clear();

    driver.press_named(NamedKey::Down);
    assert_eq!(
        driver.app().applied,
        vec!["raw_key(Down)".to_string()],
        "an arrow key with nowhere left to move focus to must still \
         reach the app unclaimed, the same way an unmapped key like \
         Escape already does, instead of being swallowed with zero \
         observable effect:\n{}",
        driver.screen()
    );
}

/// A `Dropdown` field with two plain fields below it, to prove its open
/// option-list popup floats above them instead of growing the field's
/// own row the way `cell_layout`'s measure once did — pushing `Wrap`
/// and `Font` down a row for every option the list needed.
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
                        options: vec![
                            StyledText::plain("Light"),
                            StyledText::plain("Dark"),
                            StyledText::plain("Solarized"),
                        ],
                        selected_idx: 0,
                    },
                ),
                // Three filler rows, exactly as many as the dropdown has
                // options, so the open popup's own three rows land on
                // these instead of on `Wrap`/`Font` below — those two
                // stay outside the popup's painted area the whole time,
                // so their *positions* (not just their visibility) are
                // the proof the row layout never grows to fit the list.
                field("pad1", "Pad", FieldKind::Label),
                field("pad2", "Pad", FieldKind::Label),
                field("pad3", "Pad", FieldKind::Label),
                field("wrap", "Wrap", FieldKind::Toggle { value: false }),
                field(
                    "font",
                    "Font",
                    FieldKind::TextInput {
                        value: "Mono".to_string(),
                        placeholder: String::new(),
                        cursor: None,
                        selection_anchor: None,
                    },
                ),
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

    fn kind(&self, id: &str) -> &FieldKind {
        let id = WidgetId::new(id);
        &self
            .form
            .fields
            .iter()
            .find(|f| f.id == id)
            .expect("field is on the form")
            .kind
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

    // Deliberately never applies `FormEvent::FocusChanged` back onto
    // `self.form.focused_field` — proof the open latch is `Form`'s own
    // persistent state, not something the host has to round-trip.
    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        let UiEvent::Form(id, form_event) = event else {
            return Reaction::Continue;
        };
        if id != self.form.id {
            return Reaction::Continue;
        }
        match form_event {
            FormEvent::DropdownChanged { id, selected_idx } => {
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
            }
            _ => return Reaction::Continue,
        }
        Reaction::Redraw
    }
}

fn dropdown_driver() -> TuiDriver<DropdownApp> {
    let mut driver = TuiDriver::new(DropdownApp::new(), COLS, ROWS);
    driver.set_double_click_folding(false);
    driver
}

#[test]
fn clicking_a_dropdown_field_opens_its_popup_without_moving_the_content_below() {
    let mut driver = dropdown_driver();
    let wrap_before = driver.find("Wrap").expect("Wrap row painted");
    let font_before = driver.find("Font").expect("Font row painted");

    click_row(&mut driver, "Theme");
    assert!(
        driver.screen_contains("Dark"),
        "the open list's options must paint:\n{}",
        driver.screen()
    );

    let wrap_after = driver.find("Wrap").expect("Wrap row still painted");
    let font_after = driver.find("Font").expect("Font row still painted");
    assert_eq!(
        wrap_before,
        wrap_after,
        "the row right below the dropdown must not move when its popup \
         opens:\n{}",
        driver.screen()
    );
    assert_eq!(
        font_before,
        font_after,
        "a row further below must not move either:\n{}",
        driver.screen()
    );
}

#[test]
fn picking_an_option_commits_it_and_closes_the_popup() {
    let mut driver = dropdown_driver();
    click_row(&mut driver, "Theme");
    assert!(driver.screen_contains("Solarized"), "{}", driver.screen());

    click_row(&mut driver, "Solarized");
    assert_eq!(driver.app().applied, vec!["dropdown(theme=2)".to_string()]);
    assert_eq!(
        driver.app().kind("theme"),
        &FieldKind::Dropdown {
            options: vec![
                StyledText::plain("Light"),
                StyledText::plain("Dark"),
                StyledText::plain("Solarized"),
            ],
            selected_idx: 2,
        }
    );
    // Only the compact row's own "Solarized" remains — "Light" and
    // "Dark" were popup-only rows, so their disappearing proves the
    // list closed rather than merely re-painting with a new selection.
    assert!(!driver.screen_contains("Light"), "{}", driver.screen());
    assert!(!driver.screen_contains("Dark"), "{}", driver.screen());
}

/// A form holding one `NumberInput`, drawn and routed as a
/// `Surface::Widget`.
struct NumberFormApp {
    form: Form,
}

impl NumberFormApp {
    fn new() -> Self {
        let mut port = quadraui::NumberInput::new(WidgetId::new("port"), 0.0, 65535.0);
        port.value = 5432.0;
        Self {
            form: Form {
                id: WidgetId::new("conn"),
                fields: vec![field("port", "Port", FieldKind::NumberInput(port))],
                focused_field: None,
                scroll_offset: 0,
                has_focus: false,
                label_position: Default::default(),
                label_align: Default::default(),
                label_width: None,
                control_width: Default::default(),
                min_control_width: None,
                spacing: Default::default(),
            },
        }
    }
}

impl AppLogic for NumberFormApp {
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

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

/// Hovering an embedded `NumberInput`'s `+` stepper tints that stepper's
/// cell (and only that one) through the form's own sub-regions; moving off
/// restores it.
#[test]
fn hovering_an_embedded_number_inputs_stepper_tints_it() {
    let mut driver = TuiDriver::new(NumberFormApp::new(), COLS, ROWS);
    let plus = driver.find("+").expect("+ stepper");
    let minus = driver.find("-").expect("- stepper");
    let bg_at = |d: &TuiDriver<NumberFormApp>, p: (f32, f32)| {
        d.style_at(p.0 as u16, p.1 as u16).expect("cell").bg
    };
    let rest_plus = bg_at(&driver, plus);
    let rest_minus = bg_at(&driver, minus);

    driver.mouse_move(plus.0, plus.1);
    assert_ne!(bg_at(&driver, plus), rest_plus, "hovered + is tinted");
    assert_eq!(bg_at(&driver, minus), rest_minus, "- is untouched");

    driver.mouse_move(minus.0, minus.1);
    assert_eq!(bg_at(&driver, plus), rest_plus, "+ restored");
    assert_ne!(bg_at(&driver, minus), rest_minus, "hovered - is tinted");
}
