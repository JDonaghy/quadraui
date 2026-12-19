//! `NumberInput` demo — a bounded numeric field with stepper buttons.
//!
//! Every edit goes through the primitive's own `&self` methods
//! (`click`, `handle_key`, `handle_wheel`), never hand-rolled
//! increment/decrement or draft-parsing logic — the host (this demo)
//! only applies the `NumberInputEvent` those methods hand back, the same
//! division of responsibility `tests/tui_widgets_b/widget_contract_number_input.rs`
//! and `tests/number_input_combo_box_driver.rs` exercise against the
//! real primitive.
//!
//! Two variants show the field's two meaningfully different states:
//! "Volume" is enabled and fully interactive (stepper clicks, arrow
//! keys, mouse wheel, typed-draft commit/cancel); "Max retries
//! (disabled)" shows the muted disabled treatment, where every one of
//! those same inputs is inert — `NumberInput`'s own "disabled means
//! inert, not hidden" contract, not a second disabled-handling path in
//! this demo.

use quadraui::DrawsPrimitives;
use quadraui::{
    Backend, BackendCaps, Color, NumberInput, NumberInputEvent, NumberInputHit, Reaction, Rect,
    StatusBar, StatusBarSegment, Style, UiEvent, WidgetId,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("number_input.rs");

/// `Style`'s chrome-metric `token`, floored at the chrome line height on
/// a pixel backend, or the plain chrome line height on TUI's fixed cell
/// grid. Mirrors every other demo's own copy of this carve (e.g.
/// `breadcrumbs.rs`'s own `chrome_strip_height`).
fn chrome_strip_height(backend: &dyn Backend, token: impl Fn(&Style) -> f32) -> f32 {
    let lh = backend.chrome_line_height();
    if lh <= 1.0 {
        backend.snap_height(lh)
    } else {
        backend.snap_height(lh.max(token(&backend.style())))
    }
}

// gallery:begin
pub struct NumberInputDemo {
    /// `inputs[0]` is the "Volume" variant, `inputs[1]` is the "Max
    /// retries (disabled)" variant — independent so stepping/typing in
    /// one never leaks into the other when the gallery's variant picker
    /// switches.
    inputs: Vec<NumberInput>,
    /// One status line per variant, describing the last event the
    /// primitive's own methods handed back.
    last_action: Vec<String>,
}

impl NumberInputDemo {
    pub fn new() -> Self {
        let mut volume = NumberInput::new(WidgetId::new("gallery:number-input:volume"), 0.0, 100.0);
        volume.value = 50.0;
        volume.focused = true;

        let mut max_retries =
            NumberInput::new(WidgetId::new("gallery:number-input:max-retries"), 0.0, 10.0);
        max_retries.value = 3.0;
        max_retries.disabled = true;

        Self {
            inputs: vec![volume, max_retries],
            last_action: vec![
                "type digits + Enter to commit, Esc to cancel, ↑/↓ or the stepper/wheel to step"
                    .to_string(),
                "disabled — clicks, keys and the wheel are all ignored".to_string(),
            ],
        }
    }

    fn idx(&self, variant: usize) -> usize {
        variant.min(self.inputs.len() - 1)
    }

    fn input(&self, variant: usize) -> &NumberInput {
        &self.inputs[self.idx(variant)]
    }

    /// Apply `event` back onto the field it came from, same as
    /// `tests/tui_widgets_b/widget_contract_number_input.rs`'s `NumberApp::handle` and
    /// `tests/number_input_combo_box_driver.rs`'s `apply_number_event`.
    fn apply(&mut self, variant: usize, event: NumberInputEvent) {
        let idx = self.idx(variant);
        self.last_action[idx] = match &event {
            NumberInputEvent::ValueChanged { value, .. } => format!("stepped to {value}"),
            NumberInputEvent::DraftChanged { draft, .. } => format!("typing \"{draft}\""),
            NumberInputEvent::Committed { value, .. } => format!("committed {value}"),
            NumberInputEvent::Cancelled { .. } => "cancelled — value unchanged".to_string(),
        };
        match event {
            NumberInputEvent::ValueChanged { value, .. } => self.inputs[idx].value = value,
            NumberInputEvent::DraftChanged { draft, .. } => self.inputs[idx].draft = Some(draft),
            NumberInputEvent::Committed { value, .. } => {
                self.inputs[idx].value = value;
                self.inputs[idx].draft = None;
            }
            NumberInputEvent::Cancelled { .. } => self.inputs[idx].draft = None,
        }
    }

    /// `area`'s field, sized to show the full text area plus stepper
    /// column comfortably — three text rows tall, matching
    /// `NumberInput::measure`'s own cell-grid natural height
    /// (`STEPPER_WIDTH` split in half needs at least two rows to keep
    /// each stepper button a real target, not a sliver).
    fn field_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let h = (backend.line_height().max(1.0) * 3.0).min(area.height);
        let w = (16.0 * backend.char_width()).min(area.width);
        Rect::new(area.x, area.y, w, h)
    }

    fn status_rect(area: Rect, backend: &dyn Backend, field: Rect) -> Rect {
        let h = chrome_strip_height(backend, |s| s.status_bar_height);
        Rect::new(area.x, field.y + field.height, area.width, h)
    }

    fn status(&self, variant: usize) -> StatusBar {
        StatusBar {
            id: WidgetId::new("gallery:number-input:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.last_action[self.idx(variant)]),
                fg: Color::rgb(255, 255, 255),
                bg: Color::rgb(40, 80, 120),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        }
    }
}

impl Default for NumberInputDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for NumberInputDemo {
    fn name(&self) -> &'static str {
        "Number Input"
    }

    fn group(&self) -> &'static str {
        "Content"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["Volume", "Max retries (disabled)"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let rect = Self::field_rect(area, backend);
        backend.draw_dyn(rect, self.input(variant), &());

        let status_rect = Self::status_rect(area, backend, rect);
        backend.draw_dyn(status_rect, &self.status(variant), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        backend: &mut dyn Backend,
        area: Rect,
    ) -> Reaction {
        let idx = self.idx(variant);
        let rect = Self::field_rect(area, backend);
        match event {
            UiEvent::MouseDown { position, .. } => {
                let layout = backend.layout_primitive(rect, &self.inputs[idx]);
                let hit = layout.layout.hit_test(*position);
                if matches!(hit, NumberInputHit::Increment | NumberInputHit::Decrement) {
                    match self.inputs[idx].click(hit) {
                        Some(event) => {
                            self.apply(variant, event);
                            Reaction::Redraw
                        }
                        None => Reaction::Continue,
                    }
                } else {
                    Reaction::Continue
                }
            }
            UiEvent::KeyPressed { key, modifiers, .. } => {
                match self.inputs[idx].handle_key(key, modifiers) {
                    Some(event) => {
                        self.apply(variant, event);
                        Reaction::Redraw
                    }
                    None => Reaction::Continue,
                }
            }
            UiEvent::Scroll {
                delta, position, ..
            } => {
                let bounds = self.inputs[idx].layout(rect).bounds;
                if !bounds.contains(*position) {
                    return Reaction::Continue;
                }
                match self.inputs[idx].handle_wheel(*delta, self.inputs[idx].step) {
                    Some(event) => {
                        self.apply(variant, event);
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
            serde_json::to_value(self.input(variant)).unwrap_or(serde_json::Value::Null);
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "last_action".into(),
                serde_json::Value::String(self.last_action[self.idx(variant)].clone()),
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
    fn volume_variant_starts_enabled_focused_with_a_seeded_value() {
        let demo = NumberInputDemo::new();
        assert_eq!(demo.inputs[0].value, 50.0);
        assert!(!demo.inputs[0].disabled);
        assert!(demo.inputs[0].focused);
    }

    #[test]
    fn max_retries_variant_starts_disabled() {
        let demo = NumberInputDemo::new();
        assert_eq!(demo.inputs[1].value, 3.0);
        assert!(demo.inputs[1].disabled);
    }

    #[test]
    fn clicking_the_increment_stepper_steps_the_value() {
        let mut demo = NumberInputDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);
        let rect = NumberInputDemo::field_rect(area, &backend);
        let layout = demo.inputs[0].layout(rect);
        let event = quadraui::mouse_down(
            quadraui::MouseButton::Left,
            layout.increment.x + 0.5,
            layout.increment.y + 0.5,
            Default::default(),
        );
        let reaction = demo.handle(0, &event, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.inputs[0].value, 51.0);
        assert!(demo.last_action[0].contains("stepped to 51"));
    }

    #[test]
    fn typed_digits_then_enter_commit_a_clamped_value() {
        let mut demo = NumberInputDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);

        let digit = |c: char| UiEvent::KeyPressed {
            key: quadraui::Key::Char(c),
            modifiers: Default::default(),
            repeat: false,
        };
        demo.handle(0, &digit('9'), &mut backend, area);
        demo.handle(0, &digit('9'), &mut backend, area);
        demo.handle(0, &digit('9'), &mut backend, area);
        assert_eq!(demo.inputs[0].draft.as_deref(), Some("999"));

        let enter = UiEvent::KeyPressed {
            key: quadraui::Key::Named(quadraui::NamedKey::Enter),
            modifiers: Default::default(),
            repeat: false,
        };
        let reaction = demo.handle(0, &enter, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.inputs[0].value, 100.0, "999 clamps to max");
        assert_eq!(demo.inputs[0].draft, None);
    }

    #[test]
    fn escape_cancels_a_pending_draft_without_touching_value() {
        let mut demo = NumberInputDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);

        let digit = UiEvent::KeyPressed {
            key: quadraui::Key::Char('7'),
            modifiers: Default::default(),
            repeat: false,
        };
        demo.handle(0, &digit, &mut backend, area);
        assert_eq!(demo.inputs[0].draft.as_deref(), Some("7"));

        let escape = UiEvent::KeyPressed {
            key: quadraui::Key::Named(quadraui::NamedKey::Escape),
            modifiers: Default::default(),
            repeat: false,
        };
        let reaction = demo.handle(0, &escape, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.inputs[0].draft, None);
        assert_eq!(demo.inputs[0].value, 50.0);
        assert!(demo.last_action[0].contains("cancelled"));
    }

    #[test]
    fn the_disabled_variant_ignores_clicks_and_keys() {
        let mut demo = NumberInputDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);
        let rect = NumberInputDemo::field_rect(area, &backend);
        let layout = demo.inputs[1].layout(rect);

        let click = quadraui::mouse_down(
            quadraui::MouseButton::Left,
            layout.increment.x + 0.5,
            layout.increment.y + 0.5,
            Default::default(),
        );
        assert!(matches!(
            demo.handle(1, &click, &mut backend, area),
            Reaction::Continue
        ));
        assert_eq!(demo.inputs[1].value, 3.0);

        let key = UiEvent::KeyPressed {
            key: quadraui::Key::Named(quadraui::NamedKey::Up),
            modifiers: Default::default(),
            repeat: false,
        };
        assert!(matches!(
            demo.handle(1, &key, &mut backend, area),
            Reaction::Continue
        ));
        assert_eq!(demo.inputs[1].value, 3.0);
    }

    #[test]
    fn mouse_wheel_steps_the_value_under_the_cursor() {
        let mut demo = NumberInputDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);
        let rect = NumberInputDemo::field_rect(area, &backend);

        // Scroll "up" (content moves up, the field should step up) over
        // the field's own bounds.
        let event = quadraui::scroll(0.0, -1.0, rect.x + 1.0, rect.y + 1.0);
        let reaction = demo.handle(0, &event, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.inputs[0].value, 51.0);
    }
}
