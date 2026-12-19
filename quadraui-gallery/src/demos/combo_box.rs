//! `ComboBox` demo — a free-text field backed by a fixed option list,
//! styled here as a database-engine picker (the first gallery exhibit
//! for this primitive).
//!
//! The box is registered through [`Demo::frame_tree`], exactly the way
//! `WorkspaceDemo` registers `Workspace`: the gallery shell's runtime
//! hit-tests and routes every click and keystroke through `ComboBox`'s
//! own `Interactive` impl (click-to-focus, the open dropdown's
//! `Popup`, `Up`/`Down` highlight navigation, typeahead, `Enter`
//! commit, `Escape`/outside-click cancel) instead of this demo
//! re-deriving any of that. `render` only paints the field through
//! `backend.draw_dyn` — the open dropdown is `ComboBox`'s own popup, and
//! painting it is already part of what `draw_dyn` does for a widget that
//! opens one, the same contract `examples/common/form_combo_box.rs`
//! relies on. `handle` only applies the `FormEvent::ComboBox*` variant
//! the routed engine reports, per each variant's own documented apply
//! contract (`quadraui/src/primitives/combo_box.rs`'s module doc).
//!
//! Two variants: "Editable" is a live, focused box with every option
//! available; "Disabled" starts with a value already committed and
//! shows the same box inert to input — `ComboBox::disabled`'s "means
//! inert, not hidden" contract, verified by the fact that clicking or
//! typing into it never reaches this demo's `handle` as a `FormEvent`
//! at all (the routed `Interactive::handle` returns `Ignored` first).

use quadraui::DrawsPrimitives;
use quadraui::{
    Backend, Color, ComboBox, FormEvent, FrameTree, Reaction, Rect, StatusBar, StatusBarSegment,
    UiEvent, WidgetId,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("combo_box.rs");

// gallery:begin
/// Database engines a connection dialog might offer — on-theme for this
/// gallery's eventual Beekeeper-Studio-shaped showcase, but otherwise an
/// ordinary fixed option list like any other `ComboBox` host's.
const ENGINES: [&str; 7] = [
    "PostgreSQL",
    "MySQL",
    "SQLite",
    "SQL Server",
    "MariaDB",
    "CockroachDB",
    "Oracle",
];

pub struct ComboBoxDemo {
    /// `combos[0]` is the "Editable" variant, `combos[1]` is "Disabled"
    /// — independent instances so switching the gallery's variant picker
    /// never leaks one box's edit into the other's.
    combos: Vec<ComboBox>,
    last_action: String,
    /// The field rect the last `render` painted, which `frame_tree`
    /// routes clicks and keys against — the same `Cell`-cached-rect
    /// pattern `WorkspaceDemo` uses for its tab strip.
    field: std::cell::Cell<Rect>,
}

impl ComboBoxDemo {
    pub fn new() -> Self {
        let options: Vec<String> = ENGINES.iter().map(|s| s.to_string()).collect();

        let mut editable =
            ComboBox::new(WidgetId::new("gallery:combo-box:editable"), options.clone());
        editable.focused = true;

        let mut disabled = ComboBox::new(WidgetId::new("gallery:combo-box:disabled"), options);
        disabled.text = "SQLite".into();
        disabled.committed = "SQLite".into();
        disabled.disabled = true;

        Self {
            combos: vec![editable, disabled],
            last_action: "type, ↑/↓, Enter, Esc, or click an option".into(),
            field: std::cell::Cell::new(Rect::default()),
        }
    }

    fn idx(&self, variant: usize) -> usize {
        variant.min(self.combos.len() - 1)
    }

    /// The field's own row: as wide as the longest engine name needs,
    /// capped to `area`, one line tall — the open dropdown is a popup
    /// `ComboBox` positions itself, so this never reserves room below.
    fn field_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let h = backend.line_height().max(1.0);
        let w = area.width.min(22.0 * backend.char_width());
        Rect::new(area.x, area.y, w, h)
    }

    /// Pinned to the bottom of `area`, clear of the field, so an open
    /// dropdown (up to `MAX_DROPDOWN_ROWS` rows) never overlaps it.
    fn status_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let h = backend.line_height().max(1.0) * 1.5;
        Rect::new(
            area.x,
            (area.y + area.height - h).max(area.y),
            area.width,
            h,
        )
    }

    fn status(&self, idx: usize) -> StatusBar {
        let fg = Color::rgb(220, 220, 220);
        let bg = Color::rgb(40, 40, 60);
        let combo = &self.combos[idx];
        let committed = if combo.committed.is_empty() {
            "(none)".to_string()
        } else {
            combo.committed.clone()
        };
        let hint = if combo.disabled {
            " disabled — inert to input ".to_string()
        } else {
            " type / ↑ / ↓ / Enter / Esc / click ".to_string()
        };
        StatusBar {
            id: WidgetId::new("gallery:combo-box:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" engine={committed} | {} ", self.last_action),
                fg,
                bg,
                bold: false,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: hint,
                fg,
                bg,
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for ComboBoxDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for ComboBoxDemo {
    fn name(&self) -> &'static str {
        "Combo Box"
    }

    fn group(&self) -> &'static str {
        "Content"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["Editable", "Disabled"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let idx = self.idx(variant);
        let rect = Self::field_rect(area, backend);
        self.field.set(rect);
        // Paints the field; while `self.combos[idx].open`, the same call
        // also paints the box's own dropdown popup above the frame —
        // `ComboBox` resolves and paints it, this demo doesn't.
        backend.draw_dyn(rect, &self.combos[idx], &());

        let status_rect = Self::status_rect(area, backend);
        backend.draw_dyn(status_rect, &self.status(idx), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        _backend: &mut dyn Backend,
        _area: Rect,
    ) -> Reaction {
        let idx = self.idx(variant);
        let UiEvent::Form(id, form_event) = event else {
            return Reaction::Continue;
        };
        if id != &self.combos[idx].id {
            return Reaction::Continue;
        }
        // Each arm applies exactly the apply contract
        // `quadraui::FormEvent`'s own doc comments document for that
        // `ComboBox*` variant — the same one every `ComboBox` host
        // (`examples/common/form_combo_box.rs`,
        // `tests/tui_widgets_a/widget_contract_combo_box.rs`) applies.
        match form_event.clone() {
            FormEvent::ComboBoxTextChanged { value, .. } => {
                self.last_action = format!("typing {value:?}");
                self.combos[idx].text = value;
                self.combos[idx].open = true;
            }
            FormEvent::ComboBoxHighlightChanged { index, .. } => {
                self.last_action = format!("highlight {index}");
                self.combos[idx].highlighted = Some(index);
            }
            FormEvent::ComboBoxCommitted { value, .. } => {
                self.last_action = format!("committed {value:?}");
                self.combos[idx].committed = value.clone();
                self.combos[idx].text = value;
                self.combos[idx].open = false;
            }
            FormEvent::ComboBoxCancelled { .. } => {
                self.last_action = "cancelled".into();
                self.combos[idx].text = self.combos[idx].committed.clone();
                self.combos[idx].open = false;
            }
            other => {
                self.last_action = format!("{other:?}");
            }
        }
        Reaction::Redraw
    }

    fn frame_tree(&self, variant: usize, _area: Rect) -> FrameTree {
        let idx = self.idx(variant);
        let combo = &self.combos[idx];
        let mut tree = FrameTree::new();
        tree.push(combo.id, self.field.get(), Box::new(combo.clone()));
        tree
    }

    fn source(&self) -> &'static str {
        extract_region(SOURCE)
    }

    fn data(&self, variant: usize) -> serde_json::Value {
        let idx = self.idx(variant);
        let mut value = serde_json::to_value(&self.combos[idx]).unwrap_or(serde_json::Value::Null);
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "last_action".into(),
                serde_json::Value::String(self.last_action.clone()),
            );
        }
        value
    }
}
// gallery:end

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: WidgetId, fe: FormEvent) -> UiEvent {
        UiEvent::Form(id, fe)
    }

    #[test]
    fn editable_variant_starts_empty_and_focused() {
        let demo = ComboBoxDemo::new();
        assert!(demo.combos[0].text.is_empty());
        assert!(demo.combos[0].focused);
        assert!(!demo.combos[0].disabled);
    }

    #[test]
    fn disabled_variant_starts_with_a_committed_value_and_is_marked_disabled() {
        let demo = ComboBoxDemo::new();
        assert_eq!(demo.combos[1].committed, "SQLite");
        assert!(demo.combos[1].disabled);
    }

    #[test]
    fn text_changed_event_updates_the_buffer_and_opens_the_list() {
        let mut demo = ComboBoxDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);
        let id = demo.combos[0].id;
        let ev = event(
            id,
            FormEvent::ComboBoxTextChanged {
                id,
                value: "sql".into(),
            },
        );
        let reaction = demo.handle(0, &ev, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.combos[0].text, "sql");
        assert!(demo.combos[0].open);
    }

    #[test]
    fn committed_event_closes_the_list_and_updates_the_status_line() {
        let mut demo = ComboBoxDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);
        let id = demo.combos[0].id;
        demo.combos[0].open = true;
        let ev = event(
            id,
            FormEvent::ComboBoxCommitted {
                id,
                value: "PostgreSQL".into(),
            },
        );
        let reaction = demo.handle(0, &ev, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert_eq!(demo.combos[0].committed, "PostgreSQL");
        assert!(!demo.combos[0].open);
        assert!(demo.last_action.contains("PostgreSQL"));
    }

    #[test]
    fn an_event_for_the_other_variants_widget_id_is_ignored() {
        let mut demo = ComboBoxDemo::new();
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 60.0, 20.0);
        let other_id = demo.combos[1].id;
        let ev = event(
            other_id,
            FormEvent::ComboBoxTextChanged {
                id: other_id,
                value: "x".into(),
            },
        );
        // Handled against variant 0 (whose widget id differs), so it's a
        // miss rather than mutating the editable box.
        let reaction = demo.handle(0, &ev, &mut backend, area);
        assert!(matches!(reaction, Reaction::Continue));
        assert!(demo.combos[0].text.is_empty());
    }

    #[test]
    fn frame_tree_registers_the_active_variants_box_at_the_painted_field_rect() {
        let demo = ComboBoxDemo::new();
        let rect = Rect::new(2.0, 3.0, 20.0, 1.0);
        demo.field.set(rect);
        let tree = demo.frame_tree(0, Rect::new(0.0, 0.0, 60.0, 20.0));
        assert_eq!(tree.nodes().len(), 1);
        assert_eq!(tree.nodes()[0].rect, rect);
    }
}
