//! `RadioGroup` demo — adapted from `quadraui/examples/common/controls.rs`'s
//! own theme-picker radio group.
//!
//! `RadioGroup` is a standalone set of mutually-exclusive options: unlike
//! `Form`'s embedded `FieldKind::RadioGroup`, a host reaches for this one
//! directly when it wants a radio group outside a form (a settings panel,
//! a toolbar dropdown's contents). Two variants show its look and real
//! interactive behaviour:
//!
//! - **Interactive**: a plain three-option theme picker (Light/Dark/Auto).
//!   Click an option to select it; once a click has given the group focus,
//!   Up/Left and Down/Right walk the cursor, wrapping at either end.
//! - **With a disabled option**: the same group with "Dark" disabled — it
//!   still paints (muted), but a click on it is a no-op and arrow-key
//!   navigation skips over it, exactly as `RadioGroup::handle_key`'s own
//!   skip-disabled contract promises.
//!
//! Both variants share one group id scheme and one label table so
//! `render`/`handle`/`data` never drift from each other.

use quadraui::{
    Backend, BackendCaps, Color, DrawsPrimitives, MouseButton, Point, RadioGroup, RadioGroupEvent,
    RadioGroupHit, RadioOption, Reaction, Rect, StatusBar, StatusBarSegment, UiEvent, WidgetId,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("radio_group.rs");

// gallery:begin
const LABELS: [&str; 3] = ["Light", "Dark", "Auto"];
/// Index of the option the second variant disables, to show a disabled
/// option still painting (muted) while skipping clicks and arrow-key
/// navigation.
const DISABLED_INDEX: usize = 1;

fn group_id(variant: usize) -> WidgetId {
    WidgetId::new(format!("gallery:radio-group:{variant}"))
}

fn option_id(variant: usize, i: usize) -> WidgetId {
    WidgetId::new(format!("gallery:radio-group:{variant}:{i}"))
}

pub struct RadioGroupDemo {
    selected: [Option<usize>; 2],
    focused: [bool; 2],
    last_action: String,
}

impl RadioGroupDemo {
    pub fn new() -> Self {
        Self {
            selected: [Some(0), Some(0)],
            focused: [false, false],
            last_action: "click an option, then use Up/Down to move the cursor".to_string(),
        }
    }

    fn group(&self, variant: usize) -> RadioGroup {
        let options = LABELS
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let mut option = RadioOption::new(option_id(variant, i), *label);
                option.disabled = variant == 1 && i == DISABLED_INDEX;
                option
            })
            .collect();
        let mut group = RadioGroup::new(group_id(variant), options);
        group.selected = self.selected[variant];
        group.focused = self.focused[variant];
        group
    }

    /// The group's own strip: as wide as half the demo pane (never wider
    /// than it), tall enough for exactly one row per option — the same
    /// row height [`quadraui::primitive::Primitive::layout`] resolves
    /// internally, so this rect never clips or pads a row.
    fn rect(area: Rect, backend: &dyn Backend) -> Rect {
        let row_h = backend.chrome_line_height();
        let width = (area.width * 0.5).min(area.width);
        Rect::new(area.x, area.y, width, row_h * LABELS.len() as f32)
    }

    fn status(&self) -> StatusBar {
        StatusBar {
            id: WidgetId::new("gallery:radio-group:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.last_action),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        }
    }

    fn status_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let group_rect = Self::rect(area, backend);
        let status_h = backend.chrome_line_height().max(1.0);
        Rect::new(
            area.x,
            group_rect.y + group_rect.height + status_h,
            area.width,
            status_h,
        )
    }
}

impl Default for RadioGroupDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for RadioGroupDemo {
    fn name(&self) -> &'static str {
        "Radio Group"
    }

    fn group(&self) -> &'static str {
        "Content"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["Interactive", "With a disabled option"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let rect = Self::rect(area, backend);
        let group = self.group(variant);
        let _ = backend.draw_dyn(rect, &group, &());

        let status_rect = Self::status_rect(area, backend);
        let _ = backend.draw_dyn(status_rect, &self.status(), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        backend: &mut dyn Backend,
        area: Rect,
    ) -> Reaction {
        let rect = Self::rect(area, backend);
        match event {
            UiEvent::MouseDown {
                button: MouseButton::Left,
                position,
                ..
            } => {
                if position.x < rect.x
                    || position.x >= rect.x + rect.width
                    || position.y < rect.y
                    || position.y >= rect.y + rect.height
                {
                    return Reaction::Continue;
                }
                let group = self.group(variant);
                // Resolved through the same `Primitive::layout` `render`
                // paints with, so the hit test reads exactly the geometry
                // that was painted, without repainting here.
                let layout = backend.layout_primitive(rect, &group);
                let local = Point::new(position.x - rect.x, position.y - rect.y);
                match layout.hit_test(local) {
                    RadioGroupHit::Option(idx) => {
                        self.focused[variant] = true;
                        match group.select(idx) {
                            Some(RadioGroupEvent::SelectionChanged { index }) => {
                                self.selected[variant] = Some(index);
                                self.last_action = format!("selected {}", LABELS[index]);
                                Reaction::Redraw
                            }
                            None => {
                                self.last_action = format!("{} is disabled", LABELS[idx]);
                                Reaction::Redraw
                            }
                        }
                    }
                    RadioGroupHit::Outside => Reaction::Continue,
                }
            }
            UiEvent::KeyPressed { key, modifiers, .. } => {
                if !self.focused[variant] {
                    return Reaction::Continue;
                }
                let group = self.group(variant);
                match group.handle_key(key, modifiers) {
                    Some(RadioGroupEvent::SelectionChanged { index }) => {
                        self.selected[variant] = Some(index);
                        self.last_action = format!("selected {}", LABELS[index]);
                        Reaction::Redraw
                    }
                    None => Reaction::Continue,
                }
            }
            _ => Reaction::Continue,
        }
    }

    fn source(&self) -> &'static str {
        extract_region(SOURCE)
    }

    fn data(&self, variant: usize) -> serde_json::Value {
        let mut value =
            serde_json::to_value(self.group(variant)).unwrap_or(serde_json::Value::Null);
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "last_action".into(),
                serde_json::Value::String(self.last_action.clone()),
            );
        }
        value
    }

    fn caps_note(&self, _variant: usize, _caps: &BackendCaps) -> Option<String> {
        None
    }
}
// gallery:end

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui::{Key, Modifiers, NamedKey};

    fn click(demo: &mut RadioGroupDemo, variant: usize, backend: &mut dyn Backend, p: Point) {
        let event = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: p,
            modifiers: Modifiers::default(),
        };
        let _ = demo.handle(variant, &event, backend, Rect::new(0.0, 0.0, 100.0, 20.0));
    }

    fn press(demo: &mut RadioGroupDemo, variant: usize, backend: &mut dyn Backend, key: NamedKey) {
        let event = UiEvent::KeyPressed {
            key: Key::Named(key),
            modifiers: Modifiers::default(),
            repeat: false,
        };
        let _ = demo.handle(variant, &event, backend, Rect::new(0.0, 0.0, 100.0, 20.0));
    }

    #[test]
    fn clicking_an_option_selects_it() {
        let mut demo = RadioGroupDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let rect = RadioGroupDemo::rect(area, &backend);
        let group = demo.group(0);
        let layout = backend.layout_primitive(rect, &group);
        let dark_row = layout.items[1];

        click(
            &mut demo,
            0,
            &mut backend,
            Point::new(rect.x + dark_row.x + 1.0, rect.y + dark_row.y),
        );

        assert_eq!(demo.selected[0], Some(1));
        assert!(demo.last_action.contains("Dark"));
    }

    #[test]
    fn arrow_keys_only_move_the_cursor_after_a_click_has_focused_it() {
        let mut demo = RadioGroupDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();

        press(&mut demo, 0, &mut backend, NamedKey::Down);
        assert_eq!(
            demo.selected[0],
            Some(0),
            "unfocused group must ignore arrow keys"
        );

        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let rect = RadioGroupDemo::rect(area, &backend);
        let group = demo.group(0);
        let layout = backend.layout_primitive(rect, &group);
        let light_row = layout.items[0];
        click(
            &mut demo,
            0,
            &mut backend,
            Point::new(rect.x + light_row.x + 1.0, rect.y + light_row.y),
        );
        assert_eq!(demo.selected[0], Some(0));

        press(&mut demo, 0, &mut backend, NamedKey::Down);
        assert_eq!(demo.selected[0], Some(1));
    }

    #[test]
    fn a_disabled_option_still_paints_but_ignores_its_click() {
        let mut demo = RadioGroupDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let rect = RadioGroupDemo::rect(area, &backend);
        let group = demo.group(1);
        assert!(group.options[DISABLED_INDEX].disabled);
        let layout = backend.layout_primitive(rect, &group);
        let disabled_row = layout.items[DISABLED_INDEX];

        click(
            &mut demo,
            1,
            &mut backend,
            Point::new(rect.x + disabled_row.x + 1.0, rect.y + disabled_row.y),
        );

        assert_eq!(demo.selected[1], Some(0), "selection must not change");
        assert!(demo.last_action.contains("disabled"));
    }

    #[test]
    fn arrow_navigation_skips_the_disabled_option() {
        let mut demo = RadioGroupDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let rect = RadioGroupDemo::rect(area, &backend);
        let group = demo.group(1);
        let layout = backend.layout_primitive(rect, &group);
        let light_row = layout.items[0];
        click(
            &mut demo,
            1,
            &mut backend,
            Point::new(rect.x + light_row.x + 1.0, rect.y + light_row.y),
        );
        assert_eq!(demo.selected[1], Some(0));

        press(&mut demo, 1, &mut backend, NamedKey::Down);
        assert_eq!(
            demo.selected[1],
            Some(2),
            "Down from Light must skip disabled Dark and land on Auto"
        );
    }
}
