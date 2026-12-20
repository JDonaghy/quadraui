//! Learner widgets for an app with a modal keymap: a which-key popup for
//! a pending key prefix, a pending-keys ("showcmd") strip, and a one-line
//! per-mode hint.
//!
//! None of the three interprets a keymap. Which keys are valid after a
//! given prefix, what mode an app is in, and what a hint line should say
//! are the host's own modal-keymap engine's business (`quadraui-vim`'s
//! `VimEngine`, or a grid app's own cell-motion state machine). These
//! widgets only display what the host hands them — which is why
//! [`KeyHint`]/[`WhichKeyTable`] carry no vim vocabulary: a grid app
//! describes its own cell-motion prefixes the same way a text editor
//! describes operator motions.
//!
//! # Built from existing primitives
//!
//! - [`WhichKeyPopup`] is [`crate::Completions`] itself: a which-key
//!   entry (a key plus what it does) is exactly a completion candidate (a
//!   label plus a detail string), so the popup reuses `Completions`'s own
//!   cursor-anchored placement and cross-backend paint rather than a new
//!   floating-list primitive. [`Completions::has_focus`] is always
//!   `false` here — see [`crate::ModalStack`]'s "Focus vs. non-focus
//!   floats" doc for why a which-key popup must never steal keyboard
//!   focus from whatever else is focused.
//! - [`PendingKeysDisplay`] and [`HintLine`] are each a single-segment
//!   [`crate::StatusBar`] — the strip every backend that already paints
//!   `StatusBar` paints for free, with the same a11y tree entry any other
//!   status segment gets.
//!
//! No new `Backend` method and no per-backend file: every paint below
//! goes through the wrapped primitive's own `Primitive::paint`/
//! `paint_cells`.
//!
//! # Off by default
//!
//! Every widget here defaults to `enabled: false` — a learner aid an app
//! turns on deliberately, not a default every consumer inherits. An
//! expert user (or an app with no modal keymap at all) sees none of this
//! unless a host flips it on; flipping it back off (e.g. once the user
//! stops being a beginner) is the same field, so "switch it off for
//! experts" and "off until an app opts in" are the one knob.

use std::collections::BTreeMap;

use crate::a11y::{A11yChild, A11yInfo, A11yPrimitive};
use crate::event::Rect;
use crate::primitive::{LayoutCtx, Primitive, Size};
use crate::primitives::completions::{
    CompletionItem, CompletionItemMeasure, Completions, CompletionsPrimitiveLayout,
};
use crate::primitives::status_bar::{StatusBar, StatusBarPrimitiveLayout, StatusBarSegment};
use crate::types::{Color, Icon, StyledText, WidgetId};

// ── Data model ──────────────────────────────────────────────────────────

/// One valid next key after a pending prefix: the key itself (`"g"`,
/// `"<leader>f"`, a grid app's `"Ctrl+Right"`) and a short label for what
/// it does (`"go to start"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHint {
    pub key: String,
    pub description: String,
}

impl KeyHint {
    pub fn new(key: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            description: description.into(),
        }
    }
}

/// Host-built table from a pending prefix to the hints valid after it —
/// the "host-supplied key table" [`WhichKeyPopup`] is generic over. A
/// text editor registers `"g"` for go-to motions, `"z"` for scroll/fold
/// commands, `"\""` for register names; a grid app registers its own
/// cell-motion prefixes the same way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WhichKeyTable {
    entries: BTreeMap<String, Vec<KeyHint>>,
}

impl WhichKeyTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register (or replace) the hints shown after `prefix`.
    pub fn register(&mut self, prefix: impl Into<String>, hints: Vec<KeyHint>) -> &mut Self {
        self.entries.insert(prefix.into(), hints);
        self
    }

    /// The hints registered for `prefix`, or an empty slice when nothing
    /// is registered — [`WhichKeyPopup`] treats that the same as "no
    /// prefix pending" and stays hidden.
    pub fn hints_for(&self, prefix: &str) -> &[KeyHint] {
        self.entries.get(prefix).map(Vec::as_slice).unwrap_or(&[])
    }
}

// ── WhichKeyPopup ───────────────────────────────────────────────────────

/// A floating list of the valid next keys after a pending prefix (`g`,
/// `z`, `"`, `<leader>`, an operator awaiting a motion), and what each
/// does. See the module doc for why this is [`Completions`] rather than
/// a new floating-list primitive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhichKeyPopup {
    pub id: WidgetId,
    /// Whether the app wants which-key popups at all — see the module
    /// doc's "Off by default". `false` by default.
    pub enabled: bool,
    /// The hints to show now. The host populates this after its own
    /// pending-prefix + short-delay timer fires (via
    /// [`WhichKeyTable::hints_for`]); empty — no prefix pending, or the
    /// delay hasn't elapsed yet — hides the popup, which is the common
    /// case on every keystroke that isn't a prefix.
    pub hints: Vec<KeyHint>,
}

impl Default for WhichKeyPopup {
    fn default() -> Self {
        Self {
            id: WidgetId::new(""),
            enabled: false,
            hints: Vec::new(),
        }
    }
}

impl WhichKeyPopup {
    /// An off, empty popup under `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: WidgetId::new(id.into()),
            ..Default::default()
        }
    }

    /// Whether the popup should be shown this frame — enabled, with at
    /// least one hint. A host checks this before laying the popup out at
    /// all, the same `open`/empty-content gate [`crate::HelpOverlay`]
    /// applies to its own card.
    pub fn visible(&self) -> bool {
        self.enabled && !self.hints.is_empty()
    }

    /// The [`Completions`] descriptor this popup paints through: every
    /// hint becomes one candidate, its key the label and its description
    /// the (muted, right-aligned) detail text `Completions` already
    /// paints on every backend. [`Completions::has_focus`] is always
    /// `false` — see the module doc.
    pub fn completions(&self) -> Completions {
        Completions {
            id: self.id,
            items: self
                .hints
                .iter()
                .map(|hint| CompletionItem {
                    label: StyledText::plain(hint.key.clone()),
                    detail: Some(StyledText::plain(hint.description.clone())),
                    documentation: None,
                    kind: Default::default(),
                    // A key hint has no completion kind: an empty glyph
                    // suppresses the kind badge on every painter.
                    icon: Some(Icon::new("", "")),
                })
                .collect(),
            selected_idx: 0,
            scroll_offset: 0,
            has_focus: false,
        }
    }

    /// Resolve the popup's own bounds near `(anchor_x, anchor_y)` — the
    /// pending prefix's caret, or a grid app's active cell — by
    /// forwarding to [`Completions::layout`]'s cursor-anchored placement
    /// (prefer below, flip above on overflow, clamp into `viewport`), so
    /// a caller doesn't need its own anchor arithmetic to place a
    /// which-key popup instead of a completions one.
    #[allow(clippy::too_many_arguments)]
    pub fn place(
        &self,
        anchor_x: f32,
        anchor_y: f32,
        line_height: f32,
        viewport: Rect,
        popup_width: f32,
        max_popup_height: f32,
    ) -> Rect {
        self.completions()
            .layout(
                anchor_x,
                anchor_y,
                line_height,
                viewport,
                popup_width,
                max_popup_height,
                |_| CompletionItemMeasure::new(line_height),
            )
            .bounds
    }
}

impl A11yPrimitive for WhichKeyPopup {
    fn a11y_info(&self) -> A11yInfo {
        if self.visible() {
            A11yPrimitive::a11y_info(&self.completions())
        } else {
            A11yInfo::new()
        }
    }

    fn a11y_children(&self) -> Vec<A11yChild> {
        if self.visible() {
            A11yPrimitive::a11y_children(&self.completions())
        } else {
            Vec::new()
        }
    }

    /// Never focused — see the module doc on why this popup must never
    /// steal keyboard focus.
    fn a11y_focus_key(&self) -> Option<String> {
        None
    }
}

/// [`WhichKeyPopup`]'s resolved layout: the rect it was laid out in, and
/// the wrapped [`Completions`]'s own layout while the popup is visible.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct WhichKeyPopupLayout {
    pub area: Rect,
    pub completions: Option<CompletionsPrimitiveLayout>,
}

impl Primitive for WhichKeyPopup {
    type Layout = WhichKeyPopupLayout;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    fn measure(&self, ctx: &LayoutCtx, avail: Size) -> crate::NaturalSize {
        if self.visible() {
            Primitive::measure(&self.completions(), ctx, avail)
        } else {
            crate::NaturalSize::NONE
        }
    }

    /// `rect` is the popup's already-placed box — see [`Self::place`].
    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> WhichKeyPopupLayout {
        WhichKeyPopupLayout {
            area: rect,
            completions: self
                .visible()
                .then(|| Primitive::layout(&self.completions(), ctx, rect)),
        }
    }

    fn paint(
        &self,
        layout: &WhichKeyPopupLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        if let Some(completions_layout) = &layout.completions {
            Primitive::paint(&self.completions(), completions_layout, surface, env);
        }
    }

    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &WhichKeyPopupLayout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        if let Some(completions_layout) = &layout.completions {
            Primitive::paint_cells(&self.completions(), completions_layout, cells, env);
        }
    }
}

crate::non_interactive!(WhichKeyPopup);

// ── PendingKeysDisplay ("showcmd") ──────────────────────────────────────

/// The pending partial command ("showcmd") shown in the status area —
/// the chord typed so far (`"2d"`, `"\"a"`) before its motion or next key
/// arrives. A single [`StatusBar`] segment: see the module doc.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingKeysDisplay {
    pub id: WidgetId,
    /// `false` by default — see the module doc's "Off by default".
    pub enabled: bool,
    /// Keys typed so far toward a pending command. Empty hides the strip.
    pub pending: String,
    pub fg: Color,
    pub bg: Color,
}

impl PendingKeysDisplay {
    /// An off, empty strip under `id`, in a neutral dark chrome palette
    /// a host is free to override through [`Self::fg`]/[`Self::bg`].
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: WidgetId::new(id.into()),
            enabled: false,
            pending: String::new(),
            fg: Color::rgb(230, 230, 230),
            bg: Color::rgb(50, 50, 50),
        }
    }

    /// Whether the strip should be shown this frame — enabled, with a
    /// non-empty pending chord.
    pub fn visible(&self) -> bool {
        self.enabled && !self.pending.is_empty()
    }

    fn status_bar(&self) -> StatusBar {
        StatusBar {
            id: self.id,
            left_segments: if self.visible() {
                vec![StatusBarSegment {
                    text: format!(" {} ", self.pending),
                    fg: self.fg,
                    bg: self.bg,
                    bold: true,
                    action_id: None,
                }]
            } else {
                Vec::new()
            },
            right_segments: Vec::new(),
        }
    }
}

impl A11yPrimitive for PendingKeysDisplay {
    fn a11y_info(&self) -> A11yInfo {
        A11yPrimitive::a11y_info(&self.status_bar())
    }

    fn a11y_children(&self) -> Vec<A11yChild> {
        A11yPrimitive::a11y_children(&self.status_bar())
    }
}

/// [`PendingKeysDisplay`]'s resolved layout — the wrapped [`StatusBar`]'s
/// own layout, empty while the strip is hidden.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct PendingKeysDisplayLayout {
    pub area: Rect,
    pub status_bar: StatusBarPrimitiveLayout,
}

impl Primitive for PendingKeysDisplay {
    type Layout = PendingKeysDisplayLayout;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    fn measure(&self, ctx: &LayoutCtx, avail: Size) -> crate::NaturalSize {
        if self.visible() {
            Primitive::measure(&self.status_bar(), ctx, avail)
        } else {
            crate::NaturalSize::NONE
        }
    }

    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> PendingKeysDisplayLayout {
        PendingKeysDisplayLayout {
            area: rect,
            status_bar: Primitive::layout(&self.status_bar(), ctx, rect),
        }
    }

    fn paint(
        &self,
        layout: &PendingKeysDisplayLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        Primitive::paint(&self.status_bar(), &layout.status_bar, surface, env);
    }

    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &PendingKeysDisplayLayout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        Primitive::paint_cells(&self.status_bar(), &layout.status_bar, cells, env);
    }
}

crate::non_interactive!(PendingKeysDisplay);

// ── HintLine ────────────────────────────────────────────────────────────

/// An optional one-line, per-mode hint strip a host fills with its own
/// text (`"hjkl move, i edit, : command"`). A single [`StatusBar`]
/// segment: see the module doc.
#[derive(Debug, Clone, PartialEq)]
pub struct HintLine {
    pub id: WidgetId,
    /// `false` by default — see the module doc's "Off by default".
    pub enabled: bool,
    /// The hint text for the app's current mode. Empty hides the strip.
    pub text: String,
    pub fg: Color,
    pub bg: Color,
}

impl HintLine {
    /// An off, empty hint line under `id`, in a neutral dark chrome
    /// palette a host is free to override through [`Self::fg`]/
    /// [`Self::bg`].
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: WidgetId::new(id.into()),
            enabled: false,
            text: String::new(),
            fg: Color::rgb(160, 160, 160),
            bg: Color::rgb(30, 30, 30),
        }
    }

    /// Whether the strip should be shown this frame — enabled, with
    /// non-empty text.
    pub fn visible(&self) -> bool {
        self.enabled && !self.text.is_empty()
    }

    fn status_bar(&self) -> StatusBar {
        StatusBar {
            id: self.id,
            left_segments: if self.visible() {
                vec![StatusBarSegment {
                    text: format!(" {} ", self.text),
                    fg: self.fg,
                    bg: self.bg,
                    bold: false,
                    action_id: None,
                }]
            } else {
                Vec::new()
            },
            right_segments: Vec::new(),
        }
    }
}

impl A11yPrimitive for HintLine {
    fn a11y_info(&self) -> A11yInfo {
        A11yPrimitive::a11y_info(&self.status_bar())
    }

    fn a11y_children(&self) -> Vec<A11yChild> {
        A11yPrimitive::a11y_children(&self.status_bar())
    }
}

/// [`HintLine`]'s resolved layout — the wrapped [`StatusBar`]'s own
/// layout, empty while the strip is hidden.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct HintLineLayout {
    pub area: Rect,
    pub status_bar: StatusBarPrimitiveLayout,
}

impl Primitive for HintLine {
    type Layout = HintLineLayout;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    fn measure(&self, ctx: &LayoutCtx, avail: Size) -> crate::NaturalSize {
        if self.visible() {
            Primitive::measure(&self.status_bar(), ctx, avail)
        } else {
            crate::NaturalSize::NONE
        }
    }

    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> HintLineLayout {
        HintLineLayout {
            area: rect,
            status_bar: Primitive::layout(&self.status_bar(), ctx, rect),
        }
    }

    fn paint(
        &self,
        layout: &HintLineLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        Primitive::paint(&self.status_bar(), &layout.status_bar, surface, env);
    }

    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &HintLineLayout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        Primitive::paint_cells(&self.status_bar(), &layout.status_bar, cells, env);
    }
}

crate::non_interactive!(HintLine);

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitive::LayoutCtx;

    fn ctx() -> LayoutCtx<'static> {
        LayoutCtx::new(1.0, 1.0, false)
    }

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 80.0, 24.0)
    }

    // ── WhichKeyTable ───────────────────────────────────────────────

    #[test]
    fn unregistered_prefix_has_no_hints() {
        let table = WhichKeyTable::new();
        assert!(table.hints_for("g").is_empty());
    }

    #[test]
    fn registered_prefix_returns_its_hints() {
        let mut table = WhichKeyTable::new();
        table.register(
            "g",
            vec![
                KeyHint::new("gg", "go to first line"),
                KeyHint::new("g_", "go to last non-blank"),
            ],
        );
        assert_eq!(table.hints_for("g").len(), 2);
        assert_eq!(table.hints_for("g")[0].key, "gg");
        assert!(table.hints_for("z").is_empty());
    }

    // ── WhichKeyPopup ───────────────────────────────────────────────

    #[test]
    fn disabled_popup_is_never_visible_even_with_hints() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.hints = vec![KeyHint::new("g", "go to")];
        assert!(!popup.visible(), "enabled defaults to false");
    }

    #[test]
    fn enabled_popup_with_no_hints_is_hidden() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.enabled = true;
        assert!(!popup.visible());
    }

    #[test]
    fn enabled_popup_with_hints_is_visible() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.enabled = true;
        popup.hints = vec![KeyHint::new("g", "go to")];
        assert!(popup.visible());
    }

    #[test]
    fn completions_never_takes_focus() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.enabled = true;
        popup.hints = vec![KeyHint::new("g", "go to")];
        assert!(!popup.completions().has_focus);
    }

    #[test]
    fn completions_carries_key_as_label_and_description_as_detail() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.hints = vec![KeyHint::new("gg", "go to first line")];
        let completions = popup.completions();
        assert_eq!(completions.items.len(), 1);
        assert_eq!(
            completions.items[0].label,
            StyledText::plain("gg".to_string())
        );
        assert_eq!(
            completions.items[0].detail,
            Some(StyledText::plain("go to first line".to_string()))
        );
    }

    #[test]
    fn completions_items_paint_no_kind_badge() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.hints = vec![KeyHint::new("gg", "go to first line")];
        let icon = popup.completions().items[0].resolved_icon();
        assert!(icon.glyph.is_empty());
        assert!(icon.fallback.is_empty());
    }

    #[test]
    fn hidden_popup_measures_to_nothing() {
        let popup = WhichKeyPopup::new("whichkey");
        let c = ctx();
        let measured = Primitive::measure(&popup, &c, Size::new(80.0, 24.0));
        assert_eq!(measured, crate::NaturalSize::NONE);
    }

    #[test]
    fn hidden_popup_layout_has_no_completions_layout() {
        let popup = WhichKeyPopup::new("whichkey");
        let c = ctx();
        let layout = Primitive::layout(&popup, &c, Rect::new(0.0, 0.0, 20.0, 5.0));
        assert!(layout.completions.is_none());
    }

    #[test]
    fn visible_popup_layout_has_one_row_per_hint() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.enabled = true;
        popup.hints = vec![
            KeyHint::new("gg", "go to first"),
            KeyHint::new("g_", "go to last"),
        ];
        let c = ctx();
        let layout = Primitive::layout(&popup, &c, Rect::new(0.0, 0.0, 20.0, 5.0));
        let completions_layout = layout.completions.expect("visible popup has a layout");
        assert_eq!(completions_layout.layout.visible_items.len(), 2);
    }

    #[test]
    fn place_anchors_below_the_given_point_when_it_fits() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.enabled = true;
        popup.hints = vec![KeyHint::new("g", "go to")];
        let rect = popup.place(2.0, 2.0, 1.0, viewport(), 20.0, 10.0);
        assert_eq!(rect.y, 3.0, "placed directly below the anchor's line");
    }

    #[test]
    fn a11y_hides_children_while_not_visible() {
        let popup = WhichKeyPopup::new("whichkey");
        assert!(A11yPrimitive::a11y_children(&popup).is_empty());
        assert!(A11yPrimitive::a11y_focus_key(&popup).is_none());
    }

    #[test]
    fn a11y_reports_one_child_per_visible_hint() {
        let mut popup = WhichKeyPopup::new("whichkey");
        popup.enabled = true;
        popup.hints = vec![KeyHint::new("g", "go to"), KeyHint::new("z", "scroll")];
        assert_eq!(A11yPrimitive::a11y_children(&popup).len(), 2);
    }

    // ── PendingKeysDisplay ──────────────────────────────────────────

    #[test]
    fn pending_keys_display_defaults_to_off() {
        let display = PendingKeysDisplay::new("showcmd");
        assert!(!display.enabled);
        assert!(!display.visible());
    }

    #[test]
    fn pending_keys_display_shows_the_chord_once_enabled() {
        let mut display = PendingKeysDisplay::new("showcmd");
        display.enabled = true;
        display.pending = "2d".to_string();
        assert!(display.visible());
        let c = ctx();
        let layout = Primitive::layout(&display, &c, Rect::new(0.0, 0.0, 20.0, 1.0));
        assert_eq!(layout.status_bar.layout.visible_segments.len(), 1);
    }

    #[test]
    fn empty_pending_keys_hides_the_strip_even_when_enabled() {
        let mut display = PendingKeysDisplay::new("showcmd");
        display.enabled = true;
        assert!(!display.visible());
        let c = ctx();
        let layout = Primitive::layout(&display, &c, Rect::new(0.0, 0.0, 20.0, 1.0));
        assert!(layout.status_bar.layout.visible_segments.is_empty());
    }

    // ── HintLine ────────────────────────────────────────────────────

    #[test]
    fn hint_line_defaults_to_off() {
        let hint = HintLine::new("hint");
        assert!(!hint.enabled);
        assert!(!hint.visible());
    }

    #[test]
    fn hint_line_shows_its_text_once_enabled() {
        let mut hint = HintLine::new("hint");
        hint.enabled = true;
        hint.text = "hjkl move, i edit, : command".to_string();
        assert!(hint.visible());
        let c = ctx();
        let layout = Primitive::layout(&hint, &c, Rect::new(0.0, 0.0, 40.0, 1.0));
        assert_eq!(layout.status_bar.layout.visible_segments.len(), 1);
    }
}
