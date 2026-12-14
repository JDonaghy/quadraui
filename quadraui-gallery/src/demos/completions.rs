//! `Completions` demo — an LSP-style SQL autocomplete popup, host-driven
//! by a minimal single-line input the way a real editor would drive it:
//! [`Completions`] has no query of its own (see its own module doc —
//! "the query isn't inside the primitive"), so this demo is the host
//! that supplies one.
//!
//! The popup is driven directly with [`quadraui::drive_ui_event`] — the
//! same generic "controller drives a contract widget with raw
//! `UiEvent`s" seam [`palette.rs`][crate::demos::palette]'s
//! `DualModePalette` and [`find_replace.rs`][crate::demos::find_replace]'s
//! `FindReplacePanel` each use for a widget this demo wants to own
//! outright rather than hand to [`Demo::frame_tree`]'s generic routing —
//! which matters here because the input and the popup take turns owning
//! the keyboard: typing a character always reaches the input, while
//! `Completions`'s own nav/Enter/Tab/Escape keys reach the popup first
//! and only fall through to the input when it reports
//! [`Handled::Ignored`][quadraui::Handled::Ignored].
//!
//! Every input keystroke that changes the value re-derives the current
//! word (the run of identifier characters ending at the caret) and
//! re-filters a fixed SQL keyword/table/column vocabulary by its prefix
//! — the "app filters its source against the current word-under-cursor"
//! contract [`Completions`]'s own doc names. A match opens the popup,
//! anchored under the caret via [`Completions::layout`]'s own
//! cursor-anchored placement (the exact anchor math a real editor's
//! autocomplete uses, not a hand-rolled position). Enter/Tab/a
//! double-click splices the highlighted candidate into the input in
//! place of the word being typed; Escape, or a click away, dismisses
//! the popup without touching it.
//!
//! Two variants show [`CompletionItem::detail`] both ways: "With detail"
//! keeps the right-aligned kind label (`"keyword"` / `"table"` /
//! `"column"`) every candidate carries; "Plain" clears it, so the
//! popup's layout without that column is on screen too — each variant
//! starts with a different prefix already typed, so the popup opens
//! immediately on selecting the demo rather than only after a keypress.

use quadraui::primitives::completions::CompletionsEvent;
use quadraui::DrawsPrimitives;
use quadraui::{
    drive_ui_event, Backend, CompletionItem, CompletionItemMeasure, CompletionKind, Completions,
    EditOp, Handled, Key, Reaction, Rect, StatusBar, StatusBarSegment, StyledText, TextField,
    TextFieldHit, UiEvent, WidgetId,
};

use crate::demo::{extract_region, Demo};

const SOURCE: &str = include_str!("completions.rs");

// gallery:begin
/// `(text, kind, detail)` — a small SQL vocabulary wide enough to
/// exercise every `CompletionKind` icon this demo paints: keywords,
/// tables and columns.
const CANDIDATES: &[(&str, CompletionKind, &str)] = &[
    ("SELECT", CompletionKind::Keyword, "keyword"),
    ("FROM", CompletionKind::Keyword, "keyword"),
    ("WHERE", CompletionKind::Keyword, "keyword"),
    ("ORDER BY", CompletionKind::Keyword, "keyword"),
    ("GROUP BY", CompletionKind::Keyword, "keyword"),
    ("LIMIT", CompletionKind::Keyword, "keyword"),
    ("customers", CompletionKind::Class, "table"),
    ("orders", CompletionKind::Class, "table"),
    ("order_items", CompletionKind::Class, "table"),
    ("products", CompletionKind::Class, "table"),
    ("customer_id", CompletionKind::Field, "column"),
    ("order_id", CompletionKind::Field, "column"),
    ("product_id", CompletionKind::Field, "column"),
    ("created_at", CompletionKind::Field, "column"),
    ("total_amount", CompletionKind::Field, "column"),
];

/// The run of identifier characters (alphanumeric or `_`) ending at byte
/// offset `cursor` — SQL's own identifier alphabet, close enough for a
/// demo vocabulary that is itself plain identifiers and keywords. Returns
/// the word's start byte offset alongside the word itself so a caller can
/// splice a replacement over exactly that range.
fn current_word(value: &str, cursor: usize) -> (usize, &str) {
    let cursor = cursor.min(value.len());
    let start = value[..cursor]
        .rfind(|c: char| !c.is_alphanumeric() && c != '_')
        .map(|i| i + 1)
        .unwrap_or(0);
    (start, &value[start..cursor])
}

/// Every candidate whose text starts with `word`, case-insensitively —
/// empty for an empty word, so a bare caret (nothing typed yet) never
/// opens the popup. `with_detail` controls whether
/// [`CompletionItem::detail`] carries the kind label, for the "Plain"
/// variant's bare layout.
fn candidates_for(word: &str, with_detail: bool) -> Vec<CompletionItem> {
    if word.is_empty() {
        return Vec::new();
    }
    let needle = word.to_lowercase();
    CANDIDATES
        .iter()
        .filter(|(text, ..)| text.to_lowercase().starts_with(&needle))
        .map(|(text, kind, detail)| CompletionItem {
            label: StyledText::plain(*text),
            detail: with_detail.then(|| StyledText::plain(*detail)),
            documentation: None,
            kind: *kind,
            icon: None,
        })
        .collect()
}

pub struct CompletionsDemo {
    /// `inputs[0]`/`popups[0]` is the "With detail" variant,
    /// `inputs[1]`/`popups[1]` is "Plain" — independent so switching the
    /// gallery's variant picker never leaks one box's edit into the
    /// other's, the same independence `TextFieldDemo` keeps between its
    /// own variants.
    inputs: Vec<TextField>,
    popups: Vec<Completions>,
    last_action: String,
}

impl CompletionsDemo {
    pub fn new() -> Self {
        let seed = |id: &str, value: &str| {
            TextField::new(WidgetId::new(id))
                .with_value(value)
                .with_cursor(Some(value.len()))
                .with_has_focus(true)
        };
        let mut demo = Self {
            inputs: vec![
                seed("gallery:completions:input:detail", "SELECT * FROM ord"),
                seed("gallery:completions:input:plain", "SELECT * FROM prod"),
            ],
            popups: vec![
                Completions {
                    id: WidgetId::new("gallery:completions:popup:detail"),
                    ..Completions::default()
                },
                Completions {
                    id: WidgetId::new("gallery:completions:popup:plain"),
                    ..Completions::default()
                },
            ],
            last_action: "type a SQL keyword/table/column prefix".to_string(),
        };
        demo.refresh_popup(0);
        demo.refresh_popup(1);
        demo
    }

    fn idx(&self, variant: usize) -> usize {
        variant.min(self.inputs.len() - 1)
    }

    fn with_detail(variant: usize) -> bool {
        variant == 0
    }

    /// Re-derive `popups[idx]`'s candidates from `inputs[idx]`'s current
    /// word, opening or closing the popup to match. Called after every
    /// edit that changes the input's value or caret.
    fn refresh_popup(&mut self, variant: usize) {
        let idx = self.idx(variant);
        let cursor = self.inputs[idx]
            .cursor
            .unwrap_or(self.inputs[idx].value.len());
        let (_, word) = current_word(&self.inputs[idx].value, cursor);
        let items = candidates_for(word, Self::with_detail(idx));
        self.popups[idx].has_focus = !items.is_empty();
        self.popups[idx].selected_idx = 0;
        self.popups[idx].scroll_offset = 0;
        self.popups[idx].items = items;
    }

    /// Splice `popups[idx].items[item_idx]`'s label over the word the
    /// input's caret currently sits inside, move the caret to just past
    /// it, and close the popup — the accept contract `Completions`'s own
    /// doc assigns the host.
    fn accept(&mut self, variant: usize, item_idx: usize) {
        let idx = self.idx(variant);
        let Some(item) = self.popups[idx].items.get(item_idx) else {
            self.popups[idx].items.clear();
            return;
        };
        let label: String = item.label.spans.iter().map(|s| s.text.as_str()).collect();
        let cursor = self.inputs[idx]
            .cursor
            .unwrap_or(self.inputs[idx].value.len());
        let (start, _) = current_word(&self.inputs[idx].value, cursor);
        self.inputs[idx].value.replace_range(start..cursor, &label);
        self.inputs[idx].cursor = Some(start + label.len());
        self.last_action = format!("accepted {label:?}");
        self.popups[idx].items.clear();
    }

    /// The input's own one-row box, pinned to `area`'s top-left.
    fn field_rect(area: Rect, backend: &dyn Backend) -> Rect {
        let h = backend.line_height().max(1.0);
        Rect::new(
            area.x,
            area.y,
            area.width.min(40.0 * backend.char_width()),
            h,
        )
    }

    /// The popup's placed box: [`Completions::layout`]'s own
    /// cursor-anchored placement, run against the input's own painted
    /// caret ([`quadraui::TextFieldLayout::cursor_bounds`]) — the same
    /// geometry [`Self::render`] paints the caret at, so the popup opens
    /// exactly where the caret on screen says it should.
    fn popup_rect(&self, variant: usize, area: Rect, backend: &dyn Backend) -> Rect {
        let idx = self.idx(variant);
        let field_rect = Self::field_rect(area, backend);
        let field_layout = backend.layout_primitive(field_rect, &self.inputs[idx]);
        let line_height = backend.line_height().max(1.0);
        let char_w = backend.char_width().max(1.0);
        let caret = field_layout.layout.cursor_bounds.unwrap_or(Rect::new(
            field_rect.x + char_w,
            field_rect.y,
            char_w,
            line_height,
        ));
        let popup_width = (28.0 * char_w).min(area.width);
        let max_popup_height = (8.0 * line_height).min(area.height);
        self.popups[idx]
            .layout(
                caret.x,
                caret.y,
                line_height,
                area,
                popup_width,
                max_popup_height,
                |_| CompletionItemMeasure::new(line_height),
            )
            .bounds
    }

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
        StatusBar {
            id: WidgetId::new("gallery:completions:status"),
            left_segments: vec![StatusBarSegment {
                text: format!(" {} ", self.last_action),
                fg: quadraui::Color::rgb(220, 220, 220),
                bg: quadraui::Color::rgb(35, 55, 90),
                bold: false,
                action_id: None,
            }],
            right_segments: vec![StatusBarSegment {
                text: format!(" value={:?} ", self.inputs[idx].value),
                fg: quadraui::Color::rgb(180, 255, 140),
                bg: quadraui::Color::rgb(30, 80, 30),
                bold: false,
                action_id: None,
            }],
        }
    }
}

impl Default for CompletionsDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo for CompletionsDemo {
    fn name(&self) -> &'static str {
        "Completions"
    }

    fn group(&self) -> &'static str {
        "Overlays"
    }

    fn variants(&self) -> &'static [&'static str] {
        &["With detail", "Plain"]
    }

    fn render(&self, variant: usize, backend: &mut dyn Backend, area: Rect) {
        let idx = self.idx(variant);
        let field_rect = Self::field_rect(area, backend);
        backend.draw_dyn(field_rect, &self.inputs[idx], &());

        if !self.popups[idx].items.is_empty() {
            let popup_rect = self.popup_rect(variant, area, backend);
            backend.draw_dyn(popup_rect, &self.popups[idx], &());
        }

        let status_rect = Self::status_rect(area, backend);
        backend.draw_dyn(status_rect, &self.status(idx), &());
    }

    fn handle(
        &mut self,
        variant: usize,
        event: &UiEvent,
        backend: &mut dyn Backend,
        area: Rect,
    ) -> Reaction {
        let idx = self.idx(variant);

        // The popup takes first look at the event while it's open — its
        // own nav/Enter/Tab/Escape keys and its own clicks — and only a
        // key it reports `Ignored` for (a character, Backspace, an
        // arrow) falls through to the input below. A `Dismissed` from a
        // pointer event (a click outside the popup) still falls through
        // after closing it, so the same click can also focus the input;
        // a `Dismissed` from Escape has nothing further to apply.
        if !self.popups[idx].items.is_empty() {
            let popup_rect = self.popup_rect(variant, area, backend);
            if let Some(driven) =
                drive_ui_event(&self.popups[idx], &mut (), event, backend, popup_rect)
            {
                match driven.handled {
                    Handled::Event(CompletionsEvent::SelectionChanged { idx: sel }) => {
                        self.popups[idx].selected_idx = sel;
                        self.last_action = format!("highlight → {sel}");
                        return Reaction::Redraw;
                    }
                    Handled::Event(CompletionsEvent::Accepted { idx: item_idx }) => {
                        self.accept(variant, item_idx);
                        return Reaction::Redraw;
                    }
                    Handled::Event(CompletionsEvent::Dismissed) => {
                        self.popups[idx].items.clear();
                        self.last_action = "dismissed".to_string();
                        if matches!(event, UiEvent::KeyPressed { .. }) {
                            return Reaction::Redraw;
                        }
                    }
                    Handled::Consumed => return Reaction::Redraw,
                    Handled::Ignored => {}
                }
            }
        }

        match event {
            UiEvent::MouseDown { position, .. } => {
                let field_rect = Self::field_rect(area, backend);
                let layout = backend.layout_primitive(field_rect, &self.inputs[idx]);
                match layout.hit_test(position.x, position.y) {
                    TextFieldHit::Text => {
                        self.inputs[idx].has_focus = true;
                        Reaction::Redraw
                    }
                    _ => Reaction::Continue,
                }
            }
            UiEvent::KeyPressed { key, modifiers, .. } => {
                if matches!(key, Key::Char(_)) && (modifiers.ctrl || modifiers.cmd) {
                    return Reaction::Continue;
                }
                match EditOp::from_key(key, *modifiers) {
                    Some(op) => {
                        if self.inputs[idx].apply_edit_op(op) {
                            self.refresh_popup(variant);
                            self.last_action = "typing".to_string();
                            Reaction::Redraw
                        } else {
                            Reaction::Continue
                        }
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
        let idx = self.idx(variant);
        serde_json::json!({
            "input": serde_json::to_value(&self.inputs[idx]).unwrap_or(serde_json::Value::Null),
            "popup": serde_json::to_value(&self.popups[idx]).unwrap_or(serde_json::Value::Null),
            "last_action": self.last_action,
        })
    }
}
// gallery:end

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_word_is_the_identifier_run_ending_at_the_cursor() {
        assert_eq!(current_word("SELECT * FROM ord", 17), (14, "ord"));
        assert_eq!(current_word("SELECT * FROM ord", 6), (0, "SELECT"));
        assert_eq!(current_word("", 0), (0, ""));
    }

    #[test]
    fn with_detail_variant_opens_on_a_matching_prefix_with_detail_text() {
        let demo = CompletionsDemo::new();
        assert!(!demo.popups[0].items.is_empty(), "'ord' should match");
        assert!(demo.popups[0].items.iter().all(|i| i.detail.is_some()));
    }

    #[test]
    fn plain_variant_opens_on_a_matching_prefix_without_detail_text() {
        let demo = CompletionsDemo::new();
        assert!(!demo.popups[1].items.is_empty(), "'prod' should match");
        assert!(demo.popups[1].items.iter().all(|i| i.detail.is_none()));
    }

    #[test]
    fn accepting_a_candidate_splices_it_over_the_word_and_closes_the_popup() {
        let mut demo = CompletionsDemo::new();
        let before = demo.popups[0]
            .items
            .iter()
            .position(|i| i.label.spans.iter().any(|s| s.text == "orders"))
            .expect("'orders' is one of the 'ord' matches");
        demo.accept(0, before);
        assert_eq!(demo.inputs[0].value, "SELECT * FROM orders");
        assert_eq!(demo.inputs[0].cursor, Some("SELECT * FROM orders".len()));
        assert!(demo.popups[0].items.is_empty());
    }

    #[test]
    fn typing_a_non_matching_character_closes_the_popup() {
        let mut demo = CompletionsDemo::new();
        assert!(!demo.popups[0].items.is_empty());
        let mut backend = quadraui::testing::RecordingBackend::new();
        let area = Rect::new(0.0, 0.0, 80.0, 20.0);
        let event = UiEvent::KeyPressed {
            key: Key::Char(' '),
            modifiers: Default::default(),
            repeat: false,
        };
        // A space breaks the identifier run, so the new (empty) word has
        // no candidates and the popup closes.
        let reaction = demo.handle(0, &event, &mut backend, area);
        assert!(matches!(reaction, Reaction::Redraw));
        assert!(demo.popups[0].items.is_empty());
    }
}
