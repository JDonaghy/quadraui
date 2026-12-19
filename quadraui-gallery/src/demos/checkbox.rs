//! `Checkbox` demo — the standalone boolean toggle, painted through the
//! same per-kind control painter a label-less `Form` `FieldKind::Toggle`
//! row uses (`form::paint_bare_field_{cells,pixels}`), so this exhibit's
//! `[ ]`/`[x]` glyph is exactly what a bare toggle row looks like inside
//! a `Form`.
//!
//! Two variants: a plain, focused, enabled box that flips on a left
//! click, Enter or Space — every gesture `Checkbox::handle` recognises
//! (`quadraui/src/primitives/checkbox.rs`) — and a checked, disabled box
//! that dims and ignores all three, the other state this primitive
//! exists for (`tests/tui_widgets_a/widget_contract_checkbox.rs`'s
//! `a_disabled_checkbox_ignores_a_click`).

use quadraui::{
    Backend, BackendCaps, Checkbox, Color, DrawsPrimitives, Key, MouseButton, NamedKey, Reaction,
    Rect, StatusBar, StatusBarSegment, UiEvent, WidgetId,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("checkbox.rs");

// gallery:begin
pub struct CheckboxDemo {
    /// `boxes[0]` is the "Enabled" variant, `boxes[1]` is the "Disabled"
    /// variant — independent so clicking one never leaks into the other
    /// when the gallery's variant picker switches, the same split
    /// `TextFieldDemo` uses for its "Plain"/"Search" variants.
    boxes: Vec<Checkbox>,
    /// What the last gesture on the *enabled* box did — the disabled
    /// box's status line is a fixed explanation instead, since nothing
    /// a user does to it ever changes anything.
    last_action: String,
}

impl CheckboxDemo {
    pub fn new() -> Self {
        let mut enabled = Checkbox::new(WidgetId::new("gallery:checkbox:enabled"));
        enabled.focused = true;

        let mut disabled = Checkbox::new(WidgetId::new("gallery:checkbox:disabled"));
        disabled.value = true;
        disabled.disabled = true;

        Self {
            boxes: vec![enabled, disabled],
            last_action: "click the box, or press Enter / Space".to_string(),
        }
    }

    fn checkbox(&self, variant: usize) -> &Checkbox {
        &self.boxes[variant.min(self.boxes.len() - 1)]
    }

    /// `area`'s top-left corner, just wide enough for the `[ ]`/`[x]`
    /// glyph on either backend: `backend.char_width()` is `1.0` on TUI's
    /// fixed cell grid, so this is 6 cells there and 6 glyph-widths on a
    /// pixel backend — mirrors `TextFieldDemo::field_rect`'s own
    /// `char_width()`-scaled width.
    fn checkbox_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let h = backend.line_height().max(1.0);
        Rect::new(
            area.x,
            area.y,
            area.width.min(6.0 * backend.char_width()),
            h,
        )
    }

    fn status(&self, variant: usize) -> StatusBar {
        let text = if self.checkbox(variant).disabled {
            " disabled \u{2014} click, Enter and Space are all ignored ".to_string()
        } else {
            format!(" {} ", self.last_action)
        };
        StatusBar {
            id: WidgetId::new("gallery:checkbox:status"),
            left_segments: vec![StatusBarSegment {
                text,
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        }
    }

    /// Two rows below the box, leaving a blank row so the status text
    /// never crowds the glyph it is reporting on.
    fn status_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let row = backend.line_height().max(1.0);
        Rect::new(area.x, area.y + row * 2.0, area.width, row)
    }
}

impl Default for CheckboxDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for CheckboxDemo {
    fn name(&self) -> &'static str {
        "Checkbox"
    }

    fn group(&self) -> &'static str {
        "Content"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["Enabled", "Disabled"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let rect = Self::checkbox_rect(area, backend);
        backend.draw_dyn(rect, self.checkbox(variant), &());

        let status_rect = Self::status_rect(area, backend);
        backend.draw_dyn(status_rect, &self.status(variant), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        backend: &mut dyn Backend,
        area: Rect,
    ) -> Reaction {
        let idx = variant.min(self.boxes.len() - 1);
        // A disabled box ignores every gesture outright — the same
        // contract `Checkbox::handle` enforces itself, so this demo
        // never even looks at the event for that variant.
        if self.boxes[idx].disabled {
            return Reaction::Continue;
        }
        match event {
            UiEvent::MouseDown {
                button: MouseButton::Left,
                position,
                ..
            } => {
                let rect = Self::checkbox_rect(area, backend);
                if rect.contains(*position) {
                    self.boxes[idx].value = !self.boxes[idx].value;
                    self.last_action =
                        format!("clicked \u{2192} value = {}", self.boxes[idx].value);
                    Reaction::Redraw
                } else {
                    Reaction::Continue
                }
            }
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Enter) | Key::Char(' '),
                ..
            } => {
                self.boxes[idx].value = !self.boxes[idx].value;
                self.last_action = format!("key \u{2192} value = {}", self.boxes[idx].value);
                Reaction::Redraw
            }
            _ => Reaction::Continue,
        }
    }

    fn source(&self) -> &'static str {
        extract_region(SOURCE)
    }

    fn data(&self, variant: usize) -> serde_json::Value {
        let mut value =
            serde_json::to_value(self.checkbox(variant)).unwrap_or(serde_json::Value::Null);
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

    #[test]
    fn enabled_variant_starts_unchecked_and_focused() {
        let demo = CheckboxDemo::new();
        assert!(!demo.boxes[0].value);
        assert!(demo.boxes[0].focused);
        assert!(!demo.boxes[0].disabled);
    }

    #[test]
    fn disabled_variant_is_checked_and_disabled() {
        let demo = CheckboxDemo::new();
        assert!(demo.boxes[1].value);
        assert!(demo.boxes[1].disabled);
    }

    #[test]
    fn clicking_the_enabled_box_flips_it() {
        let mut demo = CheckboxDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 40.0, 10.0);
        let rect = CheckboxDemo::checkbox_rect(area, &backend);
        let event = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: quadraui::Point::new(rect.x, rect.y),
            modifiers: Default::default(),
        };
        let reaction = demo.handle(0, &event, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert!(demo.boxes[0].value);
        assert!(demo.last_action.contains("value = true"));
    }

    #[test]
    fn space_and_enter_also_flip_the_enabled_box() {
        let mut demo = CheckboxDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 40.0, 10.0);
        let space = UiEvent::KeyPressed {
            key: Key::Char(' '),
            modifiers: Default::default(),
            repeat: false,
        };
        assert!(matches!(
            demo.handle(0, &space, &mut backend, area),
            Reaction::Redraw
        ));
        assert!(demo.boxes[0].value);

        let enter = UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Enter),
            modifiers: Default::default(),
            repeat: false,
        };
        assert!(matches!(
            demo.handle(0, &enter, &mut backend, area),
            Reaction::Redraw
        ));
        assert!(!demo.boxes[0].value);
    }

    #[test]
    fn clicking_the_disabled_box_does_nothing() {
        let mut demo = CheckboxDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 40.0, 10.0);
        let rect = CheckboxDemo::checkbox_rect(area, &backend);
        let event = UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: quadraui::Point::new(rect.x, rect.y),
            modifiers: Default::default(),
        };
        let reaction = demo.handle(1, &event, &mut backend, area);
        assert!(matches!(reaction, Reaction::Continue));
        assert!(demo.boxes[1].value, "still checked, untouched");
    }

    #[test]
    fn source_region_has_markers() {
        let demo = CheckboxDemo::new();
        let src = demo.source();
        assert!(src.contains("pub struct CheckboxDemo"));
        assert!(!src.contains("gallery:begin"));
    }
}
