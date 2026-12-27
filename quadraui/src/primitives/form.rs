//! `Form` primitive: a vertical stack of labeled field rows for settings
//! pages, dialogs, connection-config screens, and any other
//! "fill-in-the-fields" UI.
//!
//! A `Form` describes a sequence of `FormField`s. Each field has a
//! stable `WidgetId` (so events carry the field identity back to the
//! app), an optional `label` (rendered to the left of the input), and
//! a `FieldKind` that determines how it's drawn and what events it emits.
//!
//! Field state (toggle values, text content, focus) is owned by the
//! description — the app rebuilds the `Form` each frame from its own
//! canonical state. The primitive does not retain field values between
//! frames. (Scroll offset, if added later, follows the same
//! primitive-owned-via-WidgetId pattern as `TreeView`.)
//!
//! Keyboard editing, click routing and Tab/Shift-Tab focus traversal
//! are the widget's [`crate::interactive::Interactive`] impl (in
//! `contract`): a form on the runtime's routing engine, or one a
//! raw-event host resolves through
//! [`crate::ScrolledForm::handle_event`], edits with no app-side
//! key decoding. The *shape* of what gets emitted is described below.
//!
//! # Backend contract
//!
//! **Mostly declarative.** Render fields top-to-bottom from
//! `fields[scroll_offset..]`. Per-field rendering depends on `FieldKind`:
//!
//! - `Toggle` — checkbox / switch UI; click flips value, emit
//!   `FormEvent::ToggleChanged`.
//! - `TextInput` — render text + cursor + selection; a consumer going
//!   gets keystroke routing from the widget's own `Interactive` (see
//!   this module's doc above); emits `FormEvent::TextInputChanged` per
//!   keystroke and `TextInputCommitted` on Enter.
//! - `Button` — render label, click emits `FormEvent::ButtonClicked`.
//! - `Label` — non-interactive header / divider.
//! - `DatePicker` — render the focused/selected date as a compact
//!   single-line summary (the row stays one `row_h` tall like every
//!   other field); the widget's `Interactive` gives it
//!   arrow/page-key day/month navigation and Enter-to-confirm for free,
//!   emitting `FormEvent::DateChanged` on confirm.
//! - `ComboBox` — render the live `text` buffer plus a chevron as a
//!   compact single-line field (the row stays one `row_h` tall); a
//!   the widget's `Interactive` gives it type-to-filter and
//!   Enter-to-commit for free, emitting `FormEvent::ComboBoxTextChanged`
//!   per keystroke and `ComboBoxCommitted` on confirm. The *app* is
//!   responsible for painting the open dropdown overlay itself, mirroring
//!   `ColorPicker`'s popup contract, since `Form` doesn't grow the row to
//!   show it.
//! - `NumberInput` — unlike `DatePicker`/`ComboBox` above, render the
//!   embedded control's own real layout (bordered text area plus stepper
//!   buttons) through its existing standalone rasteriser, not a compact
//!   summary; the widget's `Interactive` gives it Up/Down
//!   stepping, typed-digit drafting, and Enter-to-commit (clamped/rounded
//!   to `[min, max]`/`precision`) for free, emitting
//!   `FormEvent::NumberChanged`/`NumberDraftChanged`/`NumberCommitted`/
//!   `NumberCancelled`.
//! - `RadioGroup` — the one `FieldKind` whose row spans one sub-row per
//!   option rather than staying a single `row_h` (see
//!   `crate::primitives::layout_metrics::form_field_measure`'s doc),
//!   rendered through the embedded group's own existing standalone
//!   rasteriser; the widget's `Interactive` gives it Up/Down/
//!   Left/Right cursor movement (wrapping, skipping disabled options) for
//!   free, emitting `FormEvent::RadioChanged`.
//!
//! Tab / Shift-Tab move `focused_field` forward/backward through
//! interactive fields (skip `Label`, skip disabled fields); emit
//! `FormEvent::FocusChanged { id }`. The *app* updates `focused_field`
//! on the next frame — the widget computes `id`, it does not
//! mutate `Form.focused_field` itself (the description stays app-owned,
//! per this module's first paragraph). A `quadraui-py`/`quadraui-node`
//! render callback can instead leave `focused_field` unset every frame
//! and let its host move it — see [`Form::focused_field`]'s own doc for
//! that controlled/uncontrolled split.
//!
//! `ToggleGroup` / `ButtonRow` / `Toolbar` carry more than one clickable
//! item under a single field id. Tab/Shift-Tab still only move
//! `focused_field` between *fields*, never into one of these items —
//! item-level keyboard focus (Left/Right move it, Enter/Space activate
//! it) is an index in the widget's [`FormState`], not a property of
//! this declarative `Form`/`FormField` shape; see `contract`'s
//! "Item-level keyboard focus" doc section. [`focusable_items`]
//! enumerates each of the three kinds' navigable items for it.
//!
//! No measurement-dependent state — fields are uniform-height per
//! backend.

// The cell-grid layout resolver and rasteriser for this widget. They
// live beside the descriptor, next to `Primitive::layout`/`paint_cells`,
// which reach them — so a form painted through the widget contract and
// one embedded in a `MultiSectionView` section are the same code.
//
// `pub` rather than `pub(crate)` so a consumer writing its own
// cell-grid renderer can reach the same layout/painter pair the
// contract uses. `#[doc(hidden)]` keeps them off the documented
// surface, the same way every `crate::tui::draw_*` rasteriser
// re-export is hidden.
#[cfg(feature = "tui")]
#[doc(hidden)]
pub mod cell_layout;
#[cfg(feature = "tui")]
#[doc(hidden)]
pub mod cell_paint;

/// Whether `field` needs an extra cell row below its control for a
/// validation message or a hint: a non-empty validation message always
/// claims one; a non-empty [`FormField::hint`] claims one too, but only
/// when there is no validation message to show instead
/// (`FormField::validation`'s doc: "Overrides hint visually when
/// present"). Consulted both by `cell_layout::tui_form_layout_with_label_width`
/// (to reserve the row) and `cell_paint` (to know whether to
/// paint it).
pub(crate) fn has_message_row(field: &FormField) -> bool {
    match &field.validation {
        Some(ValidationState::Error(m)) | Some(ValidationState::Warning(m)) => !m.is_empty(),
        None => field.hint.visible_width() > 0,
    }
}

/// `field`'s row count on a cell grid: [`Form::field_rows`] (the
/// backend-neutral count the pixel painter also sizes against) plus the
/// extra row [`has_message_row`] claims below the control. TUI is the only
/// backend that gives the message its own row rather than squeezing it
/// into the control's existing row (`Form::paint`'s message-strip squeeze), so `Form::field_rows` itself stays message-row-agnostic —
/// correct for the pixel backend — and a TUI-side sizer that needs to agree
/// with `cell_layout::tui_form_layout_with_label_width`'s own reservation reads it
/// from here instead.
pub(crate) fn field_cell_rows(form: &Form, field: &FormField) -> f32 {
    form.field_rows(field) + if has_message_row(field) { 1.0 } else { 0.0 }
}

/// Total rows every field in `form` occupies on a cell grid — the sum of
/// [`field_cell_rows`]. A TUI dialog sizing its form input slot
/// ([`crate::primitives::dialog::cell_measure`]) reads this rather than
/// [`Form::total_field_rows`], which omits the message row TUI reserves.
pub(crate) fn total_cell_rows(form: &Form) -> f32 {
    form.fields.iter().map(|f| field_cell_rows(form, f)).sum()
}

// The widget contract: `Primitive`, `Interactive`, and the one
// implementation of this widget's keyboard, focus and click behaviour.
//
// `pub(crate)` on the module (with its API re-exported below) so the
// composites that host a form (`crate::ScrolledForm`,
// `crate::compose::FormDialog`) reach the same behaviour functions a
// `Surface::Widget` form does, rather than carrying a second copy.
pub(crate) mod contract;
// [`ScrolledForm`]: a form with the vertical scrollbar its fields need
// when they overflow, for a host that scrolls a form on its own.
mod scrolled;
pub use scrolled::{ScrolledForm, ScrolledFormLayout};

#[cfg(all(test, feature = "macos", target_os = "macos"))]
mod macos_paint_tests;

pub use contract::{DateCursor, FormPrimitiveLayout, FormState, ItemCursor, TextCursor};

use crate::event::Rect;
use crate::types::{Modifiers, StyledText, WidgetId};
use serde::{Deserialize, Serialize};

/// The stepper hover and press feedback for the `NumberInput` fields a
/// form embeds, resolved by [`Interactive::sub_regions`]' stepper regions
/// and read back from [`crate::PaintEnv`].
#[cfg_attr(
    not(any(
        feature = "tui",
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    )),
    allow(dead_code)
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FormStepperFeedback {
    pub(crate) hovered: Option<(WidgetId, crate::primitives::number_input::Stepper)>,
    pub(crate) pressed: Option<(WidgetId, crate::primitives::number_input::Stepper)>,
}

#[cfg_attr(
    not(any(
        feature = "tui",
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    )),
    allow(dead_code)
)]
impl FormStepperFeedback {
    /// The feedback for the field `id`'s own stepper, if any.
    pub(crate) fn for_field(
        &self,
        id: &WidgetId,
    ) -> crate::primitives::number_input::StepperFeedback {
        let pick = |t: Option<(WidgetId, crate::primitives::number_input::Stepper)>| {
            t.filter(|(f, _)| f == id).map(|(_, s)| s)
        };
        crate::primitives::number_input::StepperFeedback {
            hovered: pick(self.hovered),
            pressed: pick(self.pressed),
        }
    }
}
/// Declarative description of a `Form` widget.
///
/// Note: `Eq` is not derivable because `FieldKind::Slider` carries
/// `f32` values. Apps should not put `Form` into hash maps or use
/// struct equality for state diffing — compare field IDs and
/// individual values instead.
///
/// # Examples
///
/// ```
/// use quadraui::{FieldKind, Form, FormField, FormFieldMeasure, FormHit, StyledText, WidgetId};
///
/// let form = Form {
///     id: WidgetId::new("form:settings"),
///     fields: vec![FormField {
///         id: WidgetId::new("form:word_wrap"),
///         label: StyledText::plain("Word wrap"),
///         kind: FieldKind::Toggle { value: true },
///         hint: StyledText::plain(""),
///         disabled: false,
///         validation: None,
///         label_position: None,
///         label_align: None,
///         label_width: None,
///         tab_index: None,
///         control_width: None,
///         min_control_width: None,
///         row_align: None,
///     }],
///     focused_field: None,
///     scroll_offset: 0,
///     has_focus: true,
///     label_position: Default::default(),
///     label_align: Default::default(),
///     label_width: None,
///     control_width: Default::default(),
///     min_control_width: None,
///     spacing: Default::default(),
/// };
///
/// let layout = form.layout(40.0, 10.0, |_| FormFieldMeasure::new(1.0));
/// assert_eq!(
///     layout.hit_test(0.0, 0.0),
///     FormHit::Field(WidgetId::new("form:word_wrap"))
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Form {
    pub id: WidgetId,
    pub fields: Vec<FormField>,
    /// `WidgetId` of the field that currently has keyboard focus.
    ///
    /// A `quadraui-py`/`quadraui-node` host resolves this the same
    /// controlled/uncontrolled way it resolves a scroll offset or a
    /// checked flag (see `docs/bindings-wire-format.md`'s "Controlled vs.
    /// uncontrolled fields"): `Some(id)` pins the focused field outright
    /// (controlled) — the app owns it and must keep tracking Tab/
    /// Shift-Tab/Up/Down/click itself to move it. `None` leaves focus
    /// engine-owned (uncontrolled): the host's `InteractionEngine` moves
    /// it on Tab/Shift-Tab between fields (leaving the form once a cycle
    /// at either end has nowhere left to go inside it), on Up/Down
    /// between fields the focused one doesn't already consume itself,
    /// and on a field click — persisting the result itself rather than
    /// requiring the app to echo a `FormEvent::FocusChanged` back onto
    /// this field every frame. Either way, [`FormEvent::FocusChanged`]
    /// still reports every change, so a controlled app has something to
    /// assign back and an uncontrolled one can observe it without being
    /// required to.
    ///
    /// A Rust host that sets this field keeps control of it: the widget's
    /// [`FormState`] adopts focus moves only while it is unset.
    #[serde(default)]
    pub focused_field: Option<WidgetId>,
    /// How many rows have been scrolled past. App-owned for now; a
    /// later primitive stage may lift this into `ScrollState` keyed by
    /// `WidgetId` the same way `TreeView`'s scroll will.
    #[serde(default)]
    pub scroll_offset: usize,
    #[serde(default)]
    pub has_focus: bool,
    /// Form-wide default for where a field's label renders. A
    /// [`FormField::label_position`] override, when set, wins over this.
    /// `Left` reproduces today's only behaviour (label beside the
    /// input); `Top` is Ant Design's "vertical" form layout; `Inline`
    /// is its "inline" layout; `Hidden` suppresses labels form-wide.
    /// Use [`Form::resolved_label_position`] rather than reading this
    /// field directly so a per-field override is honored.
    #[serde(default)]
    pub label_position: LabelPosition,
    /// Form-wide default alignment for `Left`-positioned labels inside
    /// their label column. A [`FormField::label_align`] override, when
    /// set, wins over this. Use [`Form::resolved_label_align`] rather
    /// than reading this field directly.
    #[serde(default)]
    pub label_align: LabelAlign,
    /// Form-wide fixed width (cells for TUI, device pixels for GTK /
    /// macOS / Win) reserved for the label column when a field resolves
    /// to `Left` positioning. `None` lets the backend size the column to
    /// the widest label, as it does today. A [`FormField::label_width`]
    /// override, when set, wins over this. Use
    /// [`Form::resolved_label_width`] rather than reading this field
    /// directly.
    #[serde(default)]
    pub label_width: Option<f32>,
    /// Form-wide default for how a field's control column is sized.
    /// A [`FormField::control_width`] override, when set, wins over
    /// this. `Fill` (the default) stretches every field's control to
    /// the row's right edge, giving every field kind one shared,
    /// aligned column starting right after the label — use
    /// [`Form::resolved_control_width`] rather than reading this field
    /// directly so a per-field override is honored.
    #[serde(default)]
    pub control_width: ControlWidth,
    /// Form-wide floor (cells for TUI, device pixels for GTK / macOS /
    /// Win) under which a field's resolved control column never
    /// shrinks, regardless of [`ControlWidth`] mode — guards against a
    /// `Content`-sized or explicit `Fixed` column too narrow to show
    /// its value. `None` applies no floor. A
    /// [`FormField::min_control_width`] override, when set, wins over
    /// this. Use [`Form::resolved_min_control_width`] rather than
    /// reading this field directly.
    #[serde(default)]
    pub min_control_width: Option<f32>,
    /// Form-wide padding/item-gap/row-alignment knobs — see
    /// [`FormSpacing`]. Defaults to [`FormSpacing::default`] (no inset,
    /// backend-chosen item gap, `Start` alignment), reproducing today's
    /// only behavior bit-for-bit.
    #[serde(default)]
    pub spacing: FormSpacing,
}

/// How a [`FormField`]'s control column (the checkbox / input / slider
/// / dropdown etc., as opposed to its label) is sized. Set on
/// [`Form::control_width`] as the form-wide default, or on
/// [`FormField::control_width`] to override a single field. Every
/// non-item-based field kind (`Toggle`, `TextInput`, `PasswordInput`,
/// `TextArea`, `ReadOnly`, `Slider`, `ColorPicker`, `Dropdown`,
/// `ComboBox`, `DatePicker`, `Button`) starts its control at the same
/// column, right after the shared label column, in every mode but
/// [`ControlWidth::ContentEnd`], which places it against the row's right
/// edge instead.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ControlWidth {
    /// Stretch the control to fill the row's remaining width after the
    /// label column — every field's control ends at the same right
    /// edge. The GUI default.
    #[default]
    Fill,
    /// An exact width: cells for TUI, device pixels for GTK / macOS /
    /// Win (the same dual-unit convention as
    /// [`Form::label_width`]/[`FormField::label_width`]).
    Fixed(f32),
    /// Size the control to its own natural content — the pre-D1
    /// behaviour, just repositioned to start right after the label
    /// instead of hugging the row's right edge.
    Content,
    /// Size the control to its natural content, like `Content`, and place
    /// it flush against the row's right edge rather than right after the
    /// label column. On a cell grid the control leaves two blank cells
    /// before the edge (a bracketed text box or dropdown closes inside the
    /// first of them); on a pixel backend it ends at the same right edge a
    /// `Fill` control does. A row too narrow for both starts the control
    /// right after the label column, as `Content` does. `Button` is
    /// right-anchored in every mode; `Slider`, `NumberInput` and the
    /// item-bearing kinds place their items through the form layout and
    /// keep their `Content` position.
    ContentEnd,
}

impl ControlWidth {
    /// Resolve this mode to a concrete width given the control's
    /// natural `content_width` (used only by `Content`/`ContentEnd`), the
    /// `available_width` remaining after the label column (used only
    /// by `Fill`), and an optional `min_width` floor applied
    /// regardless of mode. Units are whatever the caller measures in
    /// (cells for TUI, pixels for GTK / macOS / Win).
    pub fn resolve(self, content_width: f32, available_width: f32, min_width: Option<f32>) -> f32 {
        let raw = match self {
            ControlWidth::Fill => available_width,
            ControlWidth::Fixed(w) => w,
            ControlWidth::Content | ControlWidth::ContentEnd => content_width,
        };
        raw.max(min_width.unwrap_or(0.0))
    }

    /// Where a control of resolved width `control_width` starts, given the
    /// shared control column's `control_start` and the `control_end` it
    /// may reach. `ContentEnd` ends the control at `control_end` without
    /// starting it before `control_start`; every other mode starts at
    /// `control_start`.
    pub fn place(self, control_start: f32, control_end: f32, control_width: f32) -> f32 {
        match self {
            ControlWidth::ContentEnd => (control_end - control_width).max(control_start),
            _ => control_start,
        }
    }
}

/// Where a field's label renders relative to its input. Set on
/// [`Form::label_position`] as the form-wide default, or on
/// [`FormField::label_position`] to override a single field. Modeled on
/// Ant Design's `Form` `layout` prop (`horizontal` / `vertical` /
/// `inline`), with `Hidden` added for label-less rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum LabelPosition {
    /// Label beside the input, on the same row. Ant's "horizontal"
    /// layout; quadraui's only behaviour before this field existed.
    #[default]
    Left,
    /// Label on its own row above the input. Ant's "vertical" layout.
    Top,
    /// Label and input share a line with no reserved label column —
    /// for standalone `Button`/`Toggle` rows or compact single-line
    /// forms. Ant's "inline" layout.
    Inline,
    /// The label is not rendered; the input takes the full row.
    Hidden,
}

/// Horizontal alignment of a `Left`-positioned label inside its label
/// column. Only meaningful when the resolved [`LabelPosition`] is
/// `Left` and a label column width is established (either an explicit
/// [`Form::label_width`]/[`FormField::label_width`] or the backend's
/// own widest-label measurement).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum LabelAlign {
    #[default]
    Start,
    Center,
    End,
}

/// Form-wide padding/item-gap/row-alignment knobs. Set on [`Form::spacing`];
/// every field defaults to `0.0`/`None`/`Start`, reproducing a `Form` built
/// before this type existed bit-for-bit.
///
/// # TUI story
///
/// Every value here is in the same dual-unit convention as
/// [`Form::label_width`]: cells for TUI, device pixels for GTK / macOS /
/// Win. [`Form::layout`] applies all three uniformly for every backend —
/// a backend's own measure closure (the `measure_field` callback) keeps
/// supplying each field's natural size exactly as it does today; only
/// the shared positioning math in [`Form::layout`] changes, so no
/// backend-specific code needs to change to pick this up.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FormSpacing {
    /// Uniform inset, applied on all four edges of the form's content
    /// area before any field is laid out. `0.0` (the default)
    /// reproduces today's only behavior: fields fill the full
    /// viewport passed to [`Form::layout`].
    #[serde(default)]
    pub padding: f32,
    /// Overrides every item-bearing field's own backend-supplied gap
    /// between items (`ToggleGroup` / `ButtonRow` / `SegmentedControl` /
    /// `Toolbar`'s buttons). `None` (the default) keeps each field's
    /// own gap, exactly as [`Form::layout`] already receives it from
    /// the `measure_field` callback.
    #[serde(default)]
    pub item_gap: Option<f32>,
    /// Form-wide default for how an item-bearing field's items pack
    /// within their row's available width (see [`RowAlign`]). A
    /// [`FormField::row_align`] override, when set, wins over this.
    /// Use [`Form::resolved_row_align`] rather than reading this field
    /// directly.
    #[serde(default)]
    pub row_align: RowAlign,
    /// Vertical space inserted *between* adjacent field rows (not
    /// before the first row or after the last). `0.0` (the default)
    /// reproduces today's only behavior: each row's top edge sits
    /// flush against the previous row's bottom edge, with
    /// [`Form::layout`] advancing `y` by exactly the previous row's
    /// height. This is distinct from `padding`, which insets the
    /// whole content area once, and from `item_gap`, which spaces the
    /// items *within* a single row.
    #[serde(default)]
    pub row_gap: f32,
}

/// How an item-bearing [`FieldKind`]'s items (`ToggleGroup` /
/// `ButtonRow` / `SegmentedControl` / `Toolbar`) pack within their
/// row's available width — the space between `items_start_x` (from the
/// field's [`FormFieldMeasure`]) and the row's right edge. Set on
/// [`FormSpacing::row_align`] as the form-wide default, or on
/// [`FormField::row_align`] to override a single field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum RowAlign {
    /// Items pack left-to-right starting at `items_start_x`, leaving
    /// any slack at the row's right edge — today's only behavior.
    #[default]
    Start,
    /// Items pack together, centered within the available width.
    Center,
    /// Items pack together, flush against the row's right edge.
    End,
    /// Slack is distributed evenly into the gaps *between* items
    /// (never before the first or after the last), so the first and
    /// last items stay at their `Start` positions while the row's
    /// whole width is used. A single item behaves like `Start` — there
    /// is no gap to stretch.
    Stretch,
}

/// Validation state rendered as a colored indicator + message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ValidationState {
    Error(String),
    Warning(String),
}

/// One row in a `Form`: a label + an input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FormField {
    pub id: WidgetId,
    /// Rendered to the left of the field. Omit (empty spans) for rows
    /// that are just buttons or labels standing alone.
    pub label: StyledText,
    pub kind: FieldKind,
    /// Tooltip / hint text rendered below the field (or to the right,
    /// depending on backend). Empty = no hint.
    #[serde(default)]
    pub hint: StyledText,
    /// When true, the field is rendered dimmed and will not emit events.
    #[serde(default)]
    pub disabled: bool,
    /// When set, backends render a red/yellow indicator + message.
    /// Overrides `hint` visually when present.
    #[serde(default)]
    pub validation: Option<ValidationState>,
    /// Overrides the form-wide [`Form::label_position`] for this field
    /// only. `None` defers to the form's default — read through
    /// [`Form::resolved_label_position`], never this field directly.
    #[serde(default)]
    pub label_position: Option<LabelPosition>,
    /// Overrides the form-wide [`Form::label_align`] for this field
    /// only. `None` defers to the form's default — read through
    /// [`Form::resolved_label_align`].
    #[serde(default)]
    pub label_align: Option<LabelAlign>,
    /// Overrides the form-wide [`Form::label_width`] for this field.
    /// `None` defers to the form's default — read through
    /// [`Form::resolved_label_width`]. Only meaningful when the field's
    /// resolved label position is [`LabelPosition::Left`]: a backend
    /// sharing one label column across `Left` fields (as the TUI
    /// backend does) folds this value into that column's width rather
    /// than sizing this field's label in isolation.
    #[serde(default)]
    pub label_width: Option<f32>,
    /// Explicit position in the Tab/Shift-Tab focus cycle. Fields are
    /// visited in ascending `tab_index` order, ties and `None` broken
    /// by `fields` order (so the Vec order is still the default when no
    /// field sets this). Consulted by the widget's own focus traversal
    /// ([`focus_order`]).
    #[serde(default)]
    pub tab_index: Option<i32>,
    /// Overrides the form-wide [`Form::control_width`] for this field
    /// only. `None` defers to the form's default — read through
    /// [`Form::resolved_control_width`], never this field directly.
    #[serde(default)]
    pub control_width: Option<ControlWidth>,
    /// Overrides the form-wide [`Form::min_control_width`] for this
    /// field. `None` defers to the form's default — read through
    /// [`Form::resolved_min_control_width`].
    #[serde(default)]
    pub min_control_width: Option<f32>,
    /// Overrides the form-wide [`Form::spacing`]'s
    /// [`FormSpacing::row_align`] for this field only. Only meaningful
    /// for an item-bearing [`FieldKind`] (`ToggleGroup`/`ButtonRow`/
    /// `SegmentedControl`/`Toolbar`). `None` defers to the form's
    /// default — read through [`Form::resolved_row_align`].
    #[serde(default)]
    pub row_align: Option<RowAlign>,
}

/// The input variant carried by a `FormField`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FieldKind {
    /// A bold/sectioned header row. Not interactive; used to group
    /// related fields. The field's `label` carries the header text;
    /// `FormEvent`s are never emitted from this kind.
    Label,
    /// Boolean toggle. `value` is the current state. Space / Enter
    /// toggles; emits `FormEvent::ToggleChanged`.
    Toggle { value: bool },
    /// Single-line text input. `value` is the current text. Typing
    /// modifies it; emits `FormEvent::TextInputChanged` on every keystroke
    /// and `FormEvent::TextInputCommitted` on Enter.
    ///
    /// `cursor` is a byte offset into `value`. When `Some(n)`, backends
    /// render a cursor at that position; when `None`, the field is
    /// displayed read-only (no cursor). The painters show whatever
    /// `cursor` says — but a host routing input through
    /// the widget's `Interactive` does not need to compute `cursor` by
    /// hand: the widget's [`FormState`] tracks it across keystrokes and
    /// overlays it when painting.
    ///
    /// `selection_anchor` is a byte offset into `value`. When `Some(n)`
    /// and `n != cursor`, backends render the range between `anchor` and
    /// `cursor` with a selection highlight. `None` means no selection.
    ///
    /// Scroll offset for long text is a later primitive extension.
    TextInput {
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        cursor: Option<usize>,
        #[serde(default)]
        selection_anchor: Option<usize>,
    },
    /// A clickable button. `label` on the containing field is also used
    /// as the button caption. Emits `FormEvent::ButtonClicked`.
    Button,
    /// Read-only display of a value computed elsewhere. Text-only; no
    /// events. Used for "current version: 0.10.0" style rows.
    ReadOnly { value: StyledText },
    /// Numeric slider bounded by `min`..=`max` with increment `step`.
    /// `value` is the current setting. Click-and-drag on the track
    /// updates value; arrow keys step by `step`; Home/End jump to
    /// bounds. Emits `FormEvent::SliderChanged` per adjustment.
    ///
    /// Use for tab width, font size multiplier, cursor-blink rate,
    /// anything with a natural numeric domain and a reasonable range.
    Slider {
        value: f32,
        min: f32,
        max: f32,
        #[serde(default = "slider_default_step")]
        step: f32,
    },
    /// Colour picker. `value` is the current selection. Click opens an
    /// app-provided palette / hex-input popup (the Form primitive
    /// doesn't render the popup itself — apps handle that). Emits
    /// `FormEvent::ColorChanged` when the user picks a new value.
    ///
    /// Use for theme customisation, highlight-group overrides, chart
    /// colour assignments.
    ColorPicker { value: crate::Color },
    /// Single-choice selection from a fixed list. `options` is the
    /// display list; `selected_idx` is the current choice. A field press
    /// (or Enter while already focused) latches the full option list open
    /// as a floating popup above the field, on every backend
    /// ([`FormState::dropdown_open`]); Up/Down move the selection and
    /// commit it immediately, emitting `FormEvent::DropdownChanged` on
    /// every move, whether or not the list is open — there's no separate
    /// open/confirm step.
    ///
    /// Use for enum-style settings (theme selection, cursor style,
    /// line-ending preference, language server choice).
    Dropdown {
        options: Vec<StyledText>,
        selected_idx: usize,
    },
    /// Multi-line text editing area. `visible_rows` controls the height
    /// hint (number of rows rendered). Emits `FormEvent::TextInputChanged`
    /// and `TextInputCommitted` like `TextInput`.
    TextArea {
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        cursor: Option<usize>,
        #[serde(default = "textarea_default_rows")]
        visible_rows: usize,
    },
    /// Masked single-line text input. Characters display as `mask_char`
    /// (default `'•'`). Value is stored in plaintext; only rendering is
    /// masked. Emits the same events as `TextInput`.
    PasswordInput {
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        cursor: Option<usize>,
        #[serde(default = "password_default_mask")]
        mask_char: char,
    },
    /// Horizontal row of N options where exactly one is selected.
    /// All options are visible (unlike Dropdown). Click selects; emits
    /// `FormEvent::SegmentedControlChanged`.
    SegmentedControl {
        options: Vec<String>,
        selected_idx: usize,
    },
    /// Horizontal row of named boolean toggles. Each toggle has its own
    /// `WidgetId`, label, and value. Click toggles the value; emits
    /// `FormEvent::ToggleChanged { id, value }` with the individual
    /// toggle's ID.
    ///
    /// Use for filter bars, toolbar toggle options, search-panel flags
    /// (case-sensitive / whole-word / regex).
    ToggleGroup { toggles: Vec<ToggleGroupItem> },
    /// Horizontal row of action buttons. Each button has its own
    /// `WidgetId` and label. Click emits `FormEvent::ButtonClicked { id }`
    /// with the individual button's ID.
    ///
    /// Use for dialog footers, form submit rows, search-panel actions
    /// (Find Next / Replace / Replace All).
    ButtonRow { buttons: Vec<ButtonRowItem> },
    /// A full [`crate::Toolbar`] strip embedded inside the form as a
    /// single field row. Renders all toolbar features (icons, key hints,
    /// separators, active/disabled states, tooltips) inside the field's
    /// value column. Click emits
    /// `FormEvent::ToolbarButtonClicked { field_id, button_id }`.
    ///
    /// Use for Settings → Reset / Import / Export rows, or any place
    /// where the toolbar idiom (hover states, separators, key hints) is
    /// more appropriate than `ButtonRow`'s simple bracketed labels.
    Toolbar(crate::primitives::toolbar::Toolbar),
    /// A full [`crate::primitives::date_picker::DatePicker`] embedded as a
    /// single field row. The field's row stays the same height as every
    /// other field — see [`crate::primitives::layout_metrics::form_field_measure`]'s
    /// doc for why no `FieldKind` grows the row — so only a compact
    /// single-line summary (the focused or selected date, formatted per
    /// the picker's locale) renders in the value column, not the full
    /// month grid.
    ///
    /// The widget's `Interactive` gives it arrow-key day/week navigation,
    /// Page Up/Down month navigation, and Enter-to-confirm: it calls the embedded picker's own
    /// [`crate::primitives::date_picker::DatePicker::navigate`] and emits
    /// `FormEvent::DateChanged` on confirmation. Clicking the field's row
    /// only moves focus to it (`FormEvent::FocusChanged`) — day-cell
    /// hit-testing is the keyboard path's job here, not the pointer's.
    DatePicker(crate::primitives::date_picker::DatePicker),
    /// A searchable / type-to-filter [`crate::primitives::combo_box::ComboBox`]
    /// embedded as a single field row: a text input backed by a fixed list
    /// of options, where typing filters the list instead of requiring an
    /// exact match. The field's row stays the same height as every other
    /// field — see [`crate::primitives::layout_metrics::form_field_measure`]'s
    /// doc for why no `FieldKind` grows the row — so only the live `text`
    /// buffer plus a chevron render in the value column; the open dropdown
    /// list is not part of this compact row.
    ///
    /// The widget's `Interactive` gives it keystroke routing (typing
    /// filters, arrows move the highlight, Enter commits, Escape
    /// cancels): it calls the embedded combo
    /// box's own [`crate::primitives::combo_box::ComboBox::handle_key`] and
    /// translates the result into `FormEvent::ComboBoxTextChanged`,
    /// `ComboBoxHighlightChanged`, `ComboBoxCommitted`, or
    /// `ComboBoxCancelled`. Painting and hit-testing the open dropdown
    /// itself is, like [`FieldKind::ColorPicker`]'s popup, the *app*'s job
    /// — `Form` doesn't render it. Painting the embedded box over its
    /// field shows the dropdown as the box's own popup, and
    /// [`crate::primitives::combo_box::ComboBox::pick`] commits a row.
    ///
    /// Use for anything picked from a long, fixed-but-searchable list:
    /// language-server choice, font family, git branch, command palette
    /// style pickers.
    ComboBox(crate::primitives::combo_box::ComboBox),
    /// A bounded [`crate::primitives::number_input::NumberInput`] embedded
    /// as a single field row: a text area showing the current value (or
    /// in-progress draft) plus stacked increment/decrement stepper
    /// buttons. Unlike [`FieldKind::DatePicker`]/[`FieldKind::ComboBox`],
    /// the row paints the embedded control's own layout via
    /// [`crate::primitives::number_input::NumberInput::layout`] rather
    /// than a compact summary — there is no popup to keep collapsed, so
    /// reusing the real control (through the same `FormLayout::item_bounds`
    /// mechanism [`FieldKind::ToggleGroup`]/[`FieldKind::ButtonRow`] use for
    /// their own items) avoids a second, form-only paint path.
    ///
    /// The widget's `Interactive` gives it Up/Down stepping, typed-digit
    /// drafting, and Enter-to-commit: it calls the embedded input's own
    /// [`crate::primitives::number_input::NumberInput::handle_key`] and
    /// [`crate::primitives::number_input::NumberInput::click`], translating
    /// the result into `FormEvent::NumberChanged`, `NumberDraftChanged`,
    /// `NumberCommitted`, or `NumberCancelled`.
    ///
    /// Use for anything numeric with stepper affordances: font size, tab
    /// width, a scroll/cursor-blink rate, a connection timeout.
    NumberInput(crate::primitives::number_input::NumberInput),
    /// A [`crate::primitives::radio_group::RadioGroup`] embedded as a
    /// field whose row spans one sub-row per option (unlike every other
    /// `FieldKind`, which stays a single row — see
    /// [`crate::primitives::layout_metrics::form_field_measure`]'s doc),
    /// painted through the embedded group's own
    /// [`crate::primitives::radio_group::RadioGroup::layout`] and backend
    /// rasteriser rather than a second paint path. Each option's hit
    /// region carries the *option's* `WidgetId` (via `FormLayout::item_bounds`,
    /// the same mechanism [`FieldKind::ToggleGroup`] uses for its own
    /// items), so a click resolves straight to the clicked option.
    ///
    /// The widget's `Interactive` gives it Up/Down/Left/Right cursor
    /// movement (wrapping, skipping disabled options): it calls the embedded group's own
    /// [`crate::primitives::radio_group::RadioGroup::handle_key`]/
    /// [`crate::primitives::radio_group::RadioGroup::select`] and
    /// translates the result into `FormEvent::RadioChanged`.
    ///
    /// Use for a short, always-visible set of mutually exclusive choices
    /// where every option should stay on screen (contrast
    /// [`FieldKind::Dropdown`], which collapses them behind a popup).
    RadioGroup(crate::primitives::radio_group::RadioGroup),
}

/// One toggle in a [`FieldKind::ToggleGroup`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ToggleGroupItem {
    pub id: WidgetId,
    pub label: String,
    pub value: bool,
}

/// One button in a [`FieldKind::ButtonRow`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ButtonRowItem {
    pub id: WidgetId,
    pub label: String,
    #[serde(default)]
    pub disabled: bool,
    /// Optional icon rendered before the label. Enables icon-button
    /// rows (commit, push, pull, fetch) in source-control panels. Feeds
    /// [`Self::resolved_button_spec`]'s derived spec when [`Self::spec`]
    /// is `None`; ignored once `spec` is `Some` — set the spec's own
    /// `icon` field to carry an icon on a spec-backed item.
    #[serde(default)]
    pub icon: Option<crate::types::Icon>,
    /// Optional [`crate::ButtonSpec`] override, carrying the B3a
    /// vocabulary (variant intent, icon placement/gap, a tooltip) this
    /// item's own legacy fields above can't express. `None` (the
    /// default) renders the plain bracket-chrome look; see
    /// [`Self::resolved_button_spec`].
    #[serde(default)]
    pub spec: Option<crate::primitives::button::ButtonSpec>,
}

impl ButtonRowItem {
    /// This item's explicit [`Self::spec`] override when set, otherwise
    /// one derived from its legacy `label`/`icon`/`disabled` fields.
    pub fn resolved_button_spec(&self) -> crate::primitives::button::ButtonSpec {
        if let Some(spec) = &self.spec {
            return spec.clone();
        }
        crate::primitives::button::ButtonSpec::from_legacy(
            self.label.clone(),
            self.icon.clone(),
            None,
            self.disabled,
        )
    }
}

/// The keyboard-focus-navigable items inside an item-bearing `FieldKind`
/// (`ButtonRow`, `ToggleGroup`, `Toolbar`) — each item's `WidgetId` paired
/// with whether it can currently receive item focus (`false` for a
/// disabled `ButtonRowItem`, or a `Toolbar`'s `ToolbarButton::Action` with
/// `enabled: false`; a `ToggleGroupItem` has no per-item disablement, so
/// every one of its entries is always enabled). `None` for every other
/// `FieldKind`, or for an item-bearing kind whose item list is empty.
///
/// Shared by the widget's item-level keyboard focus (Left/Right move it,
/// skipping disabled items with no wrap; Enter/Space activate it) — see
/// `contract`'s "Item-level keyboard focus" doc section — so the three
/// kinds' items
/// are enumerated in one place instead of three near-duplicate matches.
pub(crate) fn focusable_items(kind: &FieldKind) -> Option<Vec<(WidgetId, bool)>> {
    let items: Vec<(WidgetId, bool)> = match kind {
        FieldKind::ButtonRow { buttons } => buttons.iter().map(|b| (b.id, !b.disabled)).collect(),
        FieldKind::ToggleGroup { toggles } => toggles.iter().map(|t| (t.id, true)).collect(),
        FieldKind::Toolbar(toolbar) => toolbar
            .buttons
            .iter()
            .filter_map(|btn| match btn {
                crate::primitives::toolbar::ToolbarButton::Action { id, enabled, .. } => {
                    Some((*id, *enabled))
                }
                _ => None,
            })
            .collect(),
        _ => return None,
    };
    if items.is_empty() {
        None
    } else {
        Some(items)
    }
}

/// Whether `field` is a Tab stop: not a `Label`, not a non-interactive
/// `ReadOnly` display field, and not disabled — this module's own doc
/// ("Tab / Shift-Tab moves focused_field forward/backward through
/// interactive fields (skip Label)").
fn field_is_focusable(field: &FormField) -> bool {
    !matches!(field.kind, FieldKind::Label | FieldKind::ReadOnly { .. }) && !field.disabled
}

/// Focusable field ids of `form`, in Tab-order: explicit `tab_index` wins,
/// a field that leaves it `None` keeps its natural position in `fields`
/// as its sort key (so a form where nobody sets `tab_index` still
/// traverses in plain `Vec` order — see [`FormField::tab_index`]'s doc),
/// and [`field_is_focusable`] filters out `Label`/`ReadOnly`/disabled
/// fields.
///
/// Shared by the widget's own Tab traversal (which wraps within the
/// form) and
/// [`crate::compose::form_dialog::FormDialog`] (which needs to
/// detect stepping off either end *before* forwarding a Tab/Shift-Tab
/// keypress into the form, so it can hand focus to its own button row
/// instead), and by a `quadraui-py`/`quadraui-node` host's own
/// `InteractionEngine`, which needs the identical "detect either end"
/// check to hand focus to the *next app-level tab stop* instead of a
/// dialog's buttons — see [`Form::focused_field`]'s own doc for that
/// uncontrolled mode.
pub fn focus_order(form: &Form) -> Vec<WidgetId> {
    let mut ordered: Vec<(i32, usize, WidgetId)> = form
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| field_is_focusable(f))
        .map(|(i, f)| (f.tab_index.unwrap_or(i as i32), i, f.id))
        .collect();
    ordered.sort_by_key(|&(tab_index, i, _)| (tab_index, i));
    ordered.into_iter().map(|(_, _, id)| id).collect()
}

fn slider_default_step() -> f32 {
    1.0
}

fn textarea_default_rows() -> usize {
    3
}

fn password_default_mask() -> char {
    '•'
}

// ── D6 Layout API ───────────────────────────────────────────────────────────
//
// Per Decision D6: primitives return fully-resolved `Layout` structs.
// Seventh primitive on the new shape. Form is structurally a vertical
// stack of fields — same geometry as TreeView. The FieldKind distinction
// (Toggle / TextInput / Button / Label / ReadOnly) is about rendering,
// not layout, so it stays backend-owned: the layout just places rows.

/// Per-field measurement supplied by the backend.
///
/// `#[non_exhaustive]`: every field is set through [`Self::new`]/
/// [`Self::with_items`]/[`Self::with_vertical_items`]/
/// [`Self::with_items_start_y`] rather than a struct literal, so a future
/// field add here stays additive for a consumer building a `Backend`
/// impl instead of becoming a breaking change.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FormFieldMeasure {
    pub height: f32,
    /// Per-item extents for `ToggleGroup` / `ButtonRow` / `SegmentedControl`
    /// / `Toolbar` / `NumberInput` / `RadioGroup` fields. The layout uses
    /// these to compute per-item hit regions. Empty for other field kinds.
    /// [`FormItemMeasure::width`] is each item's extent along the packing
    /// axis — horizontal (left-to-right) unless [`Self::vertical`] is set,
    /// in which case it's each item's *height* (every field this crate
    /// ships stacks same-height rows, so no separate height field exists).
    pub item_measures: Vec<FormItemMeasure>,
    /// X offset where items start (after label + padding). Only used
    /// when `item_measures` is non-empty.
    pub items_start_x: f32,
    /// Y offset where items start, measured from the row's own top edge
    /// — nonzero only for a field whose label resolves to
    /// [`LabelPosition::Top`], in which case it equals the reserved
    /// label-row height so the control/option stack starts *below* the
    /// label line instead of underneath it. [`Form::layout`] both shifts
    /// `item_measures`' rects down by this amount and shrinks their
    /// available height by it, so a clipped row's items never overlap
    /// the label and never extend past the row's own clipped bottom
    /// edge. Set via [`Self::with_items_start_y`]; `0.0` (the default)
    /// reproduces every existing item-bearing kind's behavior unchanged.
    pub items_start_y: f32,
    /// Gap between items (cells for TUI, pixels for GTK). Only used
    /// when `item_measures` is non-empty and [`Self::vertical`] is `false`
    /// — a vertical stack (`FieldKind::RadioGroup`) packs its rows
    /// edge-to-edge, the same no-gap convention
    /// [`crate::primitives::radio_group::RadioGroup::layout`] itself uses.
    pub item_gap: f32,
    /// When `true`, [`Form::layout`] stacks `item_measures` top-to-bottom
    /// at `items_start_x` (each spanning the row's full remaining width)
    /// instead of left-to-right at the row's own height — the shape
    /// [`FieldKind::RadioGroup`] needs (one sub-row per option) and no
    /// other field kind does today. `false` (the default via
    /// [`Self::new`]/[`Self::with_items`]) reproduces every existing
    /// item-bearing kind's horizontal packing unchanged.
    pub vertical: bool,
    /// This field's own measured label width — `0.0` unless
    /// [`layout_metrics::form_field_measure`] set it (every call sets
    /// it, regardless of `FieldKind`; a hand-built `FormFieldMeasure`
    /// via one of this type's own constructors defaults to `0.0`, same
    /// as a field with an empty label).
    ///
    /// [`Form::layout`] takes the max of this value across every
    /// [`LabelPosition::Left`]-resolved, non-`Label`, non-empty-label
    /// field to get the shared label column width
    /// [`crate::primitives::form::paint`]'s own `left_label_column_width`
    /// already aligns every non-item `FieldKind`'s control to, then
    /// widens an item-bearing field's own `items_start_x` to that same
    /// column — see [`FormLayout::left_label_width`]'s doc for the
    /// exact rule.
    ///
    /// [`layout_metrics::form_field_measure`]: crate::primitives::layout_metrics::form_field_measure
    pub label_w: f32,
}

impl FormFieldMeasure {
    pub fn new(height: f32) -> Self {
        Self {
            height,
            item_measures: Vec::new(),
            items_start_x: 0.0,
            items_start_y: 0.0,
            item_gap: 0.0,
            vertical: false,
            label_w: 0.0,
        }
    }

    pub fn with_items(
        height: f32,
        items_start_x: f32,
        item_gap: f32,
        items: Vec<FormItemMeasure>,
    ) -> Self {
        Self {
            height,
            item_measures: items,
            items_start_x,
            items_start_y: 0.0,
            item_gap,
            vertical: false,
            label_w: 0.0,
        }
    }

    /// Like [`Self::with_items`], but stacked top-to-bottom — see
    /// [`Self::vertical`]'s doc. `items_start_x` is still the shared
    /// label-column-relative start column every other field honours;
    /// each item spans from there to the row's right edge.
    pub fn with_vertical_items(
        height: f32,
        items_start_x: f32,
        items: Vec<FormItemMeasure>,
    ) -> Self {
        Self {
            height,
            item_measures: items,
            items_start_x,
            items_start_y: 0.0,
            item_gap: 0.0,
            vertical: true,
            label_w: 0.0,
        }
    }

    /// Shift [`Self::item_measures`] down by `items_start_y` — see that
    /// field's doc. Chains onto [`Self::with_items`]/
    /// [`Self::with_vertical_items`]; a no-op left at the default `0.0`
    /// for every kind that doesn't reserve a label row above its items.
    pub fn with_items_start_y(mut self, items_start_y: f32) -> Self {
        self.items_start_y = items_start_y;
        self
    }
}

/// Extent of one item inside an item-bearing [`FieldKind`] along its
/// packing axis — width for a horizontal kind, height for a vertical one
/// (see [`FormFieldMeasure::vertical`]).
#[derive(Debug, Clone, PartialEq)]
pub struct FormItemMeasure {
    pub id: WidgetId,
    pub width: f32,
}

/// Resolved position of one visible form field after layout.
#[derive(Debug, Clone, PartialEq)]
pub struct VisibleFormField {
    /// Index into `Form.fields`.
    pub field_idx: usize,
    /// Clone of the field's `WidgetId` for click routing without a
    /// re-index into the primitive.
    pub id: WidgetId,
    pub bounds: Rect,
    /// Resolved per-item rects for `ToggleGroup` / `ButtonRow` fields.
    /// Empty for other field kinds. Rasterisers consume these to paint
    /// items at the layout-determined positions. Each rect's height
    /// matches `bounds`' height, so a field whose label resolves to
    /// [`LabelPosition::Top`] (which reserves an extra row above the
    /// items) gets item rects spanning both the label row and the item
    /// row rather than the item row alone; a hit-test against the top
    /// of such a rect lands on the item even though that row paints the
    /// label text.
    pub item_bounds: Vec<(WidgetId, Rect)>,
}

/// Classification of a hit-test result. Carries the field's `WidgetId`
/// so apps can dispatch via the same ID plumbing their event handlers
/// use — no secondary indirection through `fields[i].id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormHit {
    /// Click landed on a field row.
    Field(WidgetId),
    /// Click landed outside any field.
    Empty,
}

/// Fully-resolved form layout.
///
/// `#[non_exhaustive]` so a future field add here, like
/// [`Self::left_label_width`] itself, stays additive for a consumer
/// building a [`crate::Backend`] impl instead of becoming a breaking
/// change — same rationale as [`FormFieldMeasure`]'s own
/// `#[non_exhaustive]`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FormLayout {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub visible_fields: Vec<VisibleFormField>,
    pub hit_regions: Vec<(Rect, FormHit)>,
    /// Scroll offset actually used, clamped to `[0, fields.len())`.
    pub resolved_scroll_offset: usize,
    /// The shared `LabelPosition::Left` label column width — the
    /// widest measured label among every non-`Label`, `Left`-resolved,
    /// non-empty-label field in the whole form (every field, not only
    /// the ones that fit the viewport — the same scope
    /// `left_label_column_width` uses at paint time).
    ///
    /// Every non-item `FieldKind` already aligns its control to this
    /// column via `left_label_geometry` inside
    /// [`crate::primitives::form::paint`]; `ToggleGroup` / `ButtonRow` /
    /// `SegmentedControl` / `Toolbar` items align their
    /// `VisibleFormField::item_bounds` to it the same way (see
    /// [`Form::layout`]'s "Item alignment" section). A host that
    /// paints a `Toolbar` field's embedded control itself, rather than
    /// through the shared `paint`, reads this field instead of
    /// re-measuring the field's own label to find the same start `x` —
    /// see the form's widget-contract layout, which places each
    /// `FieldKind::Toolbar` field's embedded toolbar this way.
    pub left_label_width: f32,
}

impl FormLayout {
    /// Absolute `(x, width)` for an embedded `FieldKind::Toolbar`'s
    /// painted strip, given the row's own absolute left edge `row_x`
    /// and width `row_w`.
    ///
    /// The form's widget contract (and every `MultiSectionView`
    /// embedded form body) paints `FieldKind::Toolbar` itself,
    /// outside [`crate::primitives::form::paint`], so it needs the
    /// same start `x` [`Self::left_label_width`]'s doc describes
    /// [`Form::layout`] already widening `VisibleFormField::item_bounds`
    /// to — this is that formula, in one place, so a host reads it
    /// instead of re-deriving `6.0 + label_w + 12.0` from only the
    /// field's own (possibly much narrower) label.
    ///
    /// `label_w` is the field's own measured label width; `no_label`
    /// mirrors [`Form::layout`]'s empty-label special case (skip the
    /// `+ label_w + 12` entirely, start at the 6px row inset).
    pub fn toolbar_field_rect(
        &self,
        row_x: f64,
        row_w: f64,
        label_w: f64,
        no_label: bool,
    ) -> (f64, f64) {
        let x = if no_label {
            row_x + 6.0
        } else {
            row_x + 6.0 + (self.left_label_width as f64).max(label_w) + 12.0
        };
        let w = row_x + row_w - x;
        (x, w)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> FormHit {
        for (rect, hit) in &self.hit_regions {
            if x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height {
                return hit.clone();
            }
        }
        FormHit::Empty
    }
}

impl Form {
    /// The effective label position for `field`: its own
    /// [`FormField::label_position`] override if set, else this form's
    /// [`Form::label_position`] default.
    pub fn resolved_label_position(&self, field: &FormField) -> LabelPosition {
        field.label_position.unwrap_or(self.label_position)
    }

    /// Whether `field`'s label occupies a row of its own above the
    /// control, rather than a left-hand column — a [`LabelPosition::Top`]
    /// field with a non-empty label. A [`FieldKind::Label`] is its own
    /// text, so it never gets a second row.
    pub fn label_takes_its_own_row(&self, field: &FormField) -> bool {
        !matches!(field.kind, FieldKind::Label)
            && self.resolved_label_position(field) == LabelPosition::Top
            && field.label.visible_width() > 0
    }

    /// Whether `field` is this form's current keyboard focus — which
    /// decides, among other things, whether a [`FieldKind::Dropdown`]'s
    /// option list is open and therefore occupies rows of its own.
    pub fn field_has_focus(&self, field: &FormField) -> bool {
        self.has_focus
            && self
                .focused_field
                .as_ref()
                .is_some_and(|id| id == &field.id)
    }

    /// How many rows `field` occupies — one for its control, plus its
    /// own label row ([`Self::label_takes_its_own_row`]), plus whatever
    /// its kind expands to: a [`FieldKind::TextArea`]'s `visible_rows`, a
    /// focused [`FieldKind::Dropdown`]'s open option list, a
    /// [`FieldKind::RadioGroup`]'s one-row-per-option stack.
    ///
    /// Rows, not units: multiply by the laying-out surface's row pitch.
    /// Every host that needs a form's height before it has a backend
    /// layout in hand — a dialog reserving its input slot, a sizer
    /// measuring a form leaf — reads it from here, so none of them can
    /// disagree with what the rasteriser then lays out.
    pub fn field_rows(&self, field: &FormField) -> f32 {
        let label_row = if self.label_takes_its_own_row(field) {
            1.0
        } else {
            0.0
        };
        let control_rows = match &field.kind {
            FieldKind::TextArea { visible_rows, .. } => *visible_rows as f32,
            // A stepper paints its own up/down arrows above and below the
            // value row.
            FieldKind::NumberInput(_) => 3.0,
            FieldKind::Dropdown { options, .. }
                if self.field_has_focus(field) && !options.is_empty() =>
            {
                options.len() as f32 + 1.0
            }
            FieldKind::RadioGroup(group) if !group.inline => group.options.len().max(1) as f32,
            _ => 1.0,
        };
        label_row + control_rows
    }

    /// Total rows every field in this form occupies — the sum of
    /// [`Self::field_rows`]. Zero for an empty form.
    pub fn total_field_rows(&self) -> f32 {
        self.fields.iter().map(|f| self.field_rows(f)).sum()
    }

    /// The effective label alignment for `field`: its own
    /// [`FormField::label_align`] override if set, else this form's
    /// [`Form::label_align`] default.
    pub fn resolved_label_align(&self, field: &FormField) -> LabelAlign {
        field.label_align.unwrap_or(self.label_align)
    }

    /// The effective label column width for `field`: its own
    /// [`FormField::label_width`] override if set, else this form's
    /// [`Form::label_width`] default, else `None` (backend sizes the
    /// column to the widest label).
    pub fn resolved_label_width(&self, field: &FormField) -> Option<f32> {
        field.label_width.or(self.label_width)
    }

    /// The effective control-column sizing mode for `field`: its own
    /// [`FormField::control_width`] override if set, else this form's
    /// [`Form::control_width`] default.
    pub fn resolved_control_width(&self, field: &FormField) -> ControlWidth {
        field.control_width.unwrap_or(self.control_width)
    }

    /// The effective control-column minimum width for `field`: its own
    /// [`FormField::min_control_width`] override if set, else this
    /// form's [`Form::min_control_width`] default, else `None` (no
    /// floor).
    pub fn resolved_min_control_width(&self, field: &FormField) -> Option<f32> {
        field.min_control_width.or(self.min_control_width)
    }

    /// The effective row alignment for `field`: its own
    /// [`FormField::row_align`] override if set, else this form's
    /// [`FormSpacing::row_align`] default. Only meaningful for an
    /// item-bearing [`FieldKind`].
    pub fn resolved_row_align(&self, field: &FormField) -> RowAlign {
        field.row_align.unwrap_or(self.spacing.row_align)
    }

    /// Compute the full rendering + hit-test layout for this form.
    ///
    /// # Arguments
    ///
    /// - `viewport_width`, `viewport_height` — form area dimensions.
    /// - `measure_field(i)` — height for field `i`. Backends vary
    ///   height by `FieldKind` (e.g. `Label` may be shorter than
    ///   `TextInput`; fields with non-empty `hint` may be taller).
    ///
    /// # Row clipping
    ///
    /// The last visible field's `bounds.height` is clipped to what fits
    /// in the viewport (same semantics as `TreeView::layout`).
    pub fn layout<F>(
        &self,
        viewport_width: f32,
        viewport_height: f32,
        measure_field: F,
    ) -> FormLayout
    where
        F: Fn(usize) -> FormFieldMeasure,
    {
        let mut visible_fields: Vec<VisibleFormField> = Vec::new();
        let mut hit_regions: Vec<(Rect, FormHit)> = Vec::new();

        let resolved_scroll_offset = crate::primitives::scrollbar::clamp_scroll_offset(
            self.scroll_offset,
            self.fields.len(),
        );

        // `FormSpacing::padding` insets the content box on all four
        // edges before any field is laid out. `0.0` (the default)
        // reproduces today's only behavior: fields fill the whole
        // viewport, `content_*` equal to `viewport_*`.
        let pad = self.spacing.padding.max(0.0);
        let content_x = pad;
        let content_y = pad;
        let content_width = (viewport_width - pad * 2.0).max(0.0);
        let content_height = (viewport_height - pad * 2.0).max(0.0);
        // `FormSpacing::row_gap` inserts vertical space *between*
        // adjacent rows (not before the first or after the last) —
        // both here, where it counts toward "does the next row fit",
        // and in `row_y_positions` below, where it shifts every row
        // after the first.
        let row_gap = self.spacing.row_gap.max(0.0);

        // # Item alignment
        //
        // The shared `Left`-label column width, over *every* field in
        // the form (not just the ones that end up visible below) —
        // the same scope `paint`'s `left_label_column_width` uses, so
        // a field whose own label happens to be the widest one scrolled
        // or clipped off doesn't leave every other row under-indented.
        // `measure_field` is pure (no painting, no state), so calling it
        // here ahead of the selection pass below, which calls it again
        // per visible field, costs nothing but a second measurement.
        //
        // A field's own `resolved_label_width` override, when set, counts
        // toward this max instead of its raw measured label — the same
        // `unwrap_or_else` fallback `left_label_column_width` uses — so a
        // form pinning its label column via `Form::label_width`/
        // `FormField::label_width` gets the override honoured here too,
        // not just by the non-item field kinds `left_label_geometry` lays
        // out.
        let left_label_width = (0..self.fields.len())
            .filter(|&i| {
                let f = &self.fields[i];
                !matches!(f.kind, FieldKind::Label)
                    && self.resolved_label_position(f) == LabelPosition::Left
                    && f.label.spans.iter().any(|s| !s.text.is_empty())
            })
            .map(|i| {
                self.resolved_label_width(&self.fields[i])
                    .unwrap_or_else(|| measure_field(i).label_w)
            })
            .fold(0.0_f32, f32::max);

        // First pass: walk fields in order deciding which ones are
        // visible and how tall each renders, using the original
        // sequential "stop once the viewport is exhausted" rule. This
        // is a selection decision (how many fields fit), not layout
        // math, so it stays hand-rolled regardless of the `layout`
        // feature — a flex container has no notion of "stop adding
        // children partway through".
        struct Row {
            idx: usize,
            full_height: f32,
            clipped_height: f32,
            item_measures: Vec<FormItemMeasure>,
            items_start_x: f32,
            items_start_y: f32,
            item_gap: f32,
            row_align: RowAlign,
            vertical: bool,
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut y = 0.0_f32;
        for i in resolved_scroll_offset..self.fields.len() {
            if y >= content_height {
                break;
            }
            let m = measure_field(i);
            let remaining = content_height - y;
            let clipped_height = m.height.min(remaining).max(0.0);
            if clipped_height <= 0.0 {
                break;
            }
            y += m.height + row_gap;
            let field = &self.fields[i];
            // An item-bearing field (`ToggleGroup` / `ButtonRow` /
            // `SegmentedControl` / `Toolbar`) whose own label
            // qualified for `left_label_width` above widens its own
            // `items_start_x` to that shared column — mirroring
            // `left_label_geometry`'s `col_width = left_label_width.max(
            // label_w)` for every non-item `FieldKind` — instead of
            // reserving only its own (possibly much narrower) label's
            // width, which left its control starting well short of
            // where a wider-labelled row's control starts. A field
            // excluded from that filter (empty label, `Label` kind, or
            // a non-`Left` position) keeps `m.items_start_x` exactly as
            // measured, unchanged.
            // `m.label_w > 0.0` gates this on a `measure_field` that
            // actually populates it — only
            // `layout_metrics::form_field_measure` does (every pixel
            // backend). A caller that measures in a different unit
            // system instead (`compose::sidebar`'s own backend-free
            // TUI-cell fallback `form_field_measure`, hand-rolled and not
            // setting this field) leaves it at `FormFieldMeasure::
            // with_items`'s `0.0` default, so this never fires for
            // them — their own `items_start_x` (already unit-correct
            // for their own `char_w`-relative formula) is left exactly
            // as measured.
            let items_start_x = if !m.item_measures.is_empty()
                && m.label_w > 0.0
                && !matches!(field.kind, FieldKind::Label)
                && self.resolved_label_position(field) == LabelPosition::Left
                && field.label.spans.iter().any(|s| !s.text.is_empty())
            {
                6.0 + left_label_width.max(m.label_w) + 12.0
            } else {
                m.items_start_x
            };
            rows.push(Row {
                idx: i,
                full_height: m.height,
                clipped_height,
                item_measures: m.item_measures,
                items_start_x,
                items_start_y: m.items_start_y,
                // `FormSpacing::item_gap`, when set, overrides every
                // item-bearing field's own backend-supplied gap.
                item_gap: self.spacing.item_gap.unwrap_or(m.item_gap),
                row_align: self.resolved_row_align(&self.fields[i]),
                vertical: m.vertical,
            });
        }

        // Second pass: now that membership is settled, compute each
        // row's `y` from the cumulative full heights (unclipped, same
        // invariant as the selection pass above — a row's position
        // never shrinks to make room for its own clipped height).
        let full_heights: Vec<f32> = rows.iter().map(|r| r.full_height).collect();
        let ys = row_y_positions(row_gap, &full_heights);

        for (row, y) in rows.into_iter().zip(ys) {
            let bounds = Rect::new(content_x, content_y + y, content_width, row.clipped_height);
            let id = self.fields[row.idx].id;

            let mut item_bounds = Vec::new();
            if !row.item_measures.is_empty() && row.vertical {
                // `FieldKind::RadioGroup`'s shape: stack items top-to-bottom
                // at `items_start_x`, each spanning the row's full
                // remaining width — no `RowAlign`/gap math, since a
                // vertical stack has no horizontal slack to distribute and
                // packs its rows edge-to-edge (see
                // `FormFieldMeasure::vertical`'s doc). `items_start_y`
                // (see its doc) skips past a `Top`-resolved label's own
                // line, and `row_bottom` stops the stack at the row's own
                // clipped bottom edge so a partially scrolled-off group
                // never hands a backend painter a rect past its row.
                let item_x = content_x + row.items_start_x;
                let item_w = (content_width - row.items_start_x).max(0.0);
                let row_bottom = content_y + y + row.clipped_height;
                let mut item_y = content_y + y + row.items_start_y;
                for item in &row.item_measures {
                    let item_h = item.width.min((row_bottom - item_y).max(0.0));
                    if item_h <= 0.0 {
                        break;
                    }
                    let item_rect = Rect::new(item_x, item_y, item_w, item_h);
                    hit_regions.push((item_rect, FormHit::Field(item.id)));
                    item_bounds.push((item.id, item_rect));
                    item_y += item.width;
                }
            } else if !row.item_measures.is_empty() {
                let widths: Vec<f32> = row.item_measures.iter().map(|item| item.width).collect();
                // Slack between the items' own packed width and the
                // row's available width (from `items_start_x` to the
                // content box's right edge) — `RowAlign` decides where
                // that slack goes; see `RowAlign`'s doc.
                let available = (content_width - row.items_start_x).max(0.0);
                let packed_width = widths.iter().sum::<f32>()
                    + row.item_gap * widths.len().saturating_sub(1) as f32;
                let slack = (available - packed_width).max(0.0);
                let (extra_origin, extra_gap) = match row.row_align {
                    RowAlign::Start => (0.0, 0.0),
                    RowAlign::Center => (slack / 2.0, 0.0),
                    RowAlign::End => (slack, 0.0),
                    RowAlign::Stretch => {
                        if widths.len() > 1 {
                            (0.0, slack / (widths.len() - 1) as f32)
                        } else {
                            (0.0, 0.0)
                        }
                    }
                };
                let origin_x = content_x + row.items_start_x + extra_origin;
                let item_xs = item_x_positions(
                    origin_x,
                    row.clipped_height,
                    row.item_gap + extra_gap,
                    &widths,
                );
                // `items_start_y` (see its doc) skips past a
                // `Top`-resolved label's own line and shrinks the
                // available height to match, so an item like
                // `FieldKind::NumberInput`'s control rect is exactly the
                // control's own height rather than the row's — which
                // would include the label line on top of it.
                let item_y = content_y + y + row.items_start_y;
                let item_h = (row.clipped_height - row.items_start_y).max(0.0);
                for (item, item_x) in row.item_measures.iter().zip(item_xs) {
                    let item_rect = Rect::new(item_x, item_y, item.width, item_h);
                    hit_regions.push((item_rect, FormHit::Field(item.id)));
                    item_bounds.push((item.id, item_rect));
                }
            }
            hit_regions.push((bounds, FormHit::Field(id)));

            visible_fields.push(VisibleFormField {
                field_idx: row.idx,
                id,
                bounds,
                item_bounds,
            });
        }

        FormLayout {
            viewport_width,
            viewport_height,
            visible_fields,
            hit_regions,
            resolved_scroll_offset,
            left_label_width,
        }
    }
}

/// Compute each visible field row's top edge given its full
/// (unclipped) height, top-to-bottom, never shrinking — the vertical
/// counterpart of `Toolbar`'s item packing. `gap` (from
/// [`FormSpacing::row_gap`]) is inserted between adjacent rows, never
/// before the first or after the last.
fn row_y_positions(gap: f32, heights: &[f32]) -> Vec<f32> {
    let mut y = 0.0_f32;
    let mut ys = Vec::with_capacity(heights.len());
    for (i, &h) in heights.iter().enumerate() {
        if i > 0 {
            y += gap;
        }
        ys.push(y);
        y += h;
    }
    ys
}

/// Compute each `ToggleGroup`/`ButtonRow` item's left edge, left-to-right
/// starting at `origin_x` with `gap` between consecutive items, never
/// shrinking. `row_height` is every item's fixed cross-axis size.
fn item_x_positions(origin_x: f32, _row_height: f32, gap: f32, widths: &[f32]) -> Vec<f32> {
    let mut x = origin_x;
    let mut xs = Vec::with_capacity(widths.len());
    for &w in widths {
        xs.push(x);
        x += w + gap;
    }
    xs
}

// `paint` below is the one shared implementation, written against
// [`crate::paint_surface::PaintSurface`] instead of any one backend's
// drawing API. It handles all 14 variants; before unification, the macOS
// copy matched only 10 of 14 variants and silently fell through on
// `Slider`, `ColorPicker`, `Dropdown` and `TextArea`.
//
// `#[allow(dead_code)]`: `paint` and its private helpers are only called
// when a real pixel backend is compiled in — the widget contract's
// `Primitive::paint` and each backend's `MultiSectionView` form body are
// the call sites, and the Win one lives behind a further
// `target_os = "windows"` gate.
// `--features win` alone, on a non-Windows host compiles this module but
// reaches none of those call sites, so nothing here is "dead" in the lint
// sense; it's the same shape `paint_surface.rs`'s own `#[allow(dead_code)]`
// documents, one level up the call chain.
/// Pixels a bare (standalone, label-less) control starts in from its
/// rect's left edge — the inset a label-less form row gives its control
/// column.
pub(crate) const BARE_CONTROL_INSET: f32 = 6.0;

/// A standalone slider's track rect within its pixel `rect`: from the
/// bare control column, as wide as a form slider's track (clamped to the
/// room left before the value text's margin). The painter fills exactly
/// this rect and a standalone slider maps a press across it.
pub(crate) fn bare_pixel_slider_track(rect: Rect) -> Rect {
    let x = rect.x + BARE_CONTROL_INSET;
    let room = (rect.x + rect.width - 8.0 - x).max(0.0);
    Rect::new(
        x,
        rect.y,
        crate::primitives::layout_metrics::pixel::FORM_SLIDER_TRACK_WIDTH.min(room),
        rect.height,
    )
}

/// A standalone control's layout: the one rect it paints and hit-tests
/// in, plus, for a slider, the track a press maps across (in the same
/// units as `area`).
///
/// `#[non_exhaustive]`: a future field add here is additive, the same
/// convention [`FormPrimitiveLayout`] follows.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BareFieldLayout {
    /// The control's whole rect.
    pub area: Rect,
    /// A slider's track; `None` for every other control.
    pub track: Option<Rect>,
    /// Whether this was resolved against [`crate::primitive::Units::Cells`].
    /// [`crate::primitives::select::Select::popups`] only opens its
    /// pixel-backend option-list popup when this is `false` — on a cell
    /// grid, `cell_paint::paint_bare_field` already paints the open list
    /// in place past this layout's own one-row `area`, so a floating
    /// copy would double it.
    pub(crate) cells: bool,
    /// Row pitch a `Dropdown`'s open-option-list popup sizes itself to —
    /// `0.0` for every other `FieldKind`, which never reads it.
    pub(crate) row_height: f32,
}

/// Paint `kind` as a standalone control at `layout` on a pixel surface,
/// through the same per-kind painter a label-less form row uses — what
/// `Checkbox`, `Slider`, `Select`, `PasswordInput` and `TextArea` paint
/// through.
pub(crate) fn paint_bare_field_pixels(
    surface: &mut dyn crate::paint_surface::PaintSurface,
    layout: &BareFieldLayout,
    kind: &FieldKind,
    disabled: bool,
    focused: bool,
    theme: &crate::Theme,
) {
    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    native_surface_paint::paint_bare_field(
        surface,
        layout.area,
        kind,
        disabled,
        focused,
        layout.track,
        theme,
    );
    #[cfg(not(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    )))]
    let _ = (surface, layout, kind, disabled, focused, theme);
}

/// [`paint_bare_field_pixels`] on a cell grid, through
/// [`cell_paint::paint_bare_field`].
#[cfg(feature = "tui")]
pub(crate) fn paint_bare_field_cells(
    cells: &mut dyn crate::CellSurface,
    layout: &BareFieldLayout,
    kind: &FieldKind,
    disabled: bool,
    focused: bool,
    theme: &crate::Theme,
) {
    let area = crate::tui::backend::q_rect_to_ratatui(layout.area);
    let track = layout.track.map(|t| {
        (
            (t.x - layout.area.x).max(0.0).round() as usize,
            t.width.max(0.0).round() as usize,
        )
    });
    cell_paint::paint_bare_field(cells, area, kind, disabled, focused, track, theme);
}

#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[allow(dead_code)]
mod native_surface_paint {
    use super::{
        FieldKind, Form, FormField, FormLayout, LabelAlign, LabelPosition, ValidationState,
    };
    use crate::event::Rect;
    use crate::paint_surface::PaintSurface;
    // The selected-item background pill's rect and the widget-state decision
    // of whether to paint it are extracted to `paint_geometry` so both are
    // unit-tested outside this module's own feature-gated `mod tests` too —
    // see `paint_geometry::selected_item_fill`'s doc for details on unifying
    // the three backends' shapes (macOS painted it, GTK painted nothing,
    // Windows painted `hover_bg` at full row height).
    use crate::paint_geometry::selected_item_fill;
    use crate::primitives::button;
    use crate::primitives::layout_metrics;
    use crate::primitives::number_input;
    use crate::primitives::radio_group;
    use crate::style::Style;
    use crate::text_util::snap_to_char_boundary;
    use crate::theme::Theme;
    use crate::types::{Color, StyledText};

    /// Translate a form-local `Rect` (`FormLayout`'s `bounds`/
    /// `item_bounds` are always local to the form, origin at `(0, 0)` —
    /// see `FormLayout`'s doc) into `surface`-absolute coordinates.
    ///
    /// The single place every field-kind arm below crosses into absolute
    /// space, rather than re-deriving the translation per call site the
    /// way the three deleted per-backend copies did — one of which,
    /// `win::form::shift`, added the row's *already-translated* `y` to
    /// the item's still-form-local `y` a second time, over-shifting every
    /// `ToggleGroup` / `ButtonRow` / `SegmentedControl` item on every row
    /// but the first. Not reproduced here: an item's rect and its row's
    /// rect are translated by the same `origin`, once each.
    fn translate(r: &Rect, origin: crate::Point) -> Rect {
        Rect::new(origin.x + r.x, origin.y + r.y, r.width, r.height)
    }

    fn plain_text(t: &StyledText) -> String {
        t.spans.iter().map(|s| s.text.as_str()).collect()
    }

    /// Gap (in pixels) between the reserved label column's right edge
    /// and the x every field's control column starts at. One constant
    /// shared by [`paint`] and [`left_control_column_start`] so a
    /// backend test can't drift from the painter it checks.
    const CONTROL_GAP: f32 = 8.0;

    /// Shared label-column width (in pixels) for every `Left`-resolved
    /// field in `form`, mirroring `tui::form::left_label_column_width`'s
    /// semantics so the two renderers agree. An explicit
    /// `resolved_label_width` on any such field counts toward the max,
    /// so one wide override pulls the whole column wider; fields that
    /// leave it unset fall back to their own label's measured width.
    /// Fields resolved to `Top`/`Inline`/`Hidden`, and a bare
    /// `FieldKind::Label` header (which never reserves a label
    /// column), don't share this column and are excluded.
    fn left_label_column_width(form: &Form, surface: &dyn PaintSurface) -> f32 {
        form.fields
            .iter()
            .filter(|f| {
                !matches!(f.kind, FieldKind::Label)
                    && form.resolved_label_position(f) == LabelPosition::Left
                    && !plain_text(&f.label).is_empty()
            })
            .map(|f| {
                form.resolved_label_width(f)
                    .unwrap_or_else(|| surface.surface_measure_text(&plain_text(&f.label)).0)
            })
            .fold(0.0_f32, f32::max)
    }

    /// `LabelPosition::Left`'s label geometry: the label sits beside the
    /// field, positioned within a column shared by every `Left`-resolved
    /// field (`left_label_width`, from [`left_label_column_width`]) and
    /// widened to this field's own label when that's wider than the
    /// shared column. Also used as `Top`'s fallback when the row is too
    /// short to stack the label above the field (see the `Top` arm in
    /// [`paint`]).
    ///
    /// Returns `(label_x, label_y, label_right)` — `label_right` is the
    /// reserved column's right edge, not the painted text's own right
    /// edge, so every row in the column leaves the same field-body start
    /// regardless of `label_align`.
    fn left_label_geometry(
        form: &Form,
        field: &FormField,
        row_rect: Rect,
        row_h: f32,
        label_w: f32,
        label_h: f32,
        left_label_width: f32,
    ) -> (f32, f32, f32) {
        let col_width = left_label_width.max(label_w);
        let align_offset = match form.resolved_label_align(field) {
            LabelAlign::Start => 0.0,
            LabelAlign::Center => (col_width - label_w) / 2.0,
            LabelAlign::End => col_width - label_w,
        };
        (
            row_rect.x + 6.0 + align_offset,
            row_rect.y + (row_h - label_h) / 2.0,
            row_rect.x + 6.0 + col_width,
        )
    }

    /// The x within `row_rect` at which `field`'s control column
    /// starts, for a field whose label resolves to
    /// [`LabelPosition::Left`] and is non-empty — the single column
    /// every non-`Button` [`FieldKind`] begins painting at.
    ///
    /// Built from the same [`left_label_column_width`] +
    /// [`left_label_geometry`] + [`CONTROL_GAP`] chain [`paint`] uses,
    /// so a backend test asserting "this field painted something past
    /// its label column" reads the painter's own column instead of
    /// re-deriving it from a copy of the arithmetic.
    pub(crate) fn left_control_column_start(
        form: &Form,
        field: &FormField,
        row_rect: Rect,
        surface: &dyn PaintSurface,
    ) -> f32 {
        let left_label_width = left_label_column_width(form, surface);
        let label_text = plain_text(&field.label);
        let (label_w, label_h) = surface.surface_measure_text(&label_text);
        let (_label_x, _label_y, label_right) = left_label_geometry(
            form,
            field,
            row_rect,
            row_rect.height,
            label_w,
            label_h,
            left_label_width,
        );
        label_right + CONTROL_GAP
    }

    /// Resolved label geometry for one field row — decoded from the
    /// `match` in [`paint`] into named fields instead of a positional
    /// tuple, so each arm reads as names rather than tuple slots.
    struct LabelGeometry {
        /// Whether to paint the label text run at all (`false` for an
        /// empty label and for `Hidden`). `label_x`/`label_y` below are
        /// unused placeholders when this is `false`.
        draw_label: bool,
        label_x: f32,
        label_y: f32,
        /// The reserved label column's right edge — where the field
        /// body starts when a label column exists. Only meaningful
        /// when `!no_label`.
        label_right: f32,
        /// Whether this field has no reserved label column at all (an
        /// empty label, `Hidden`, or `Top`'s own input row) — the
        /// field body then starts flush left instead of past
        /// `label_right`.
        no_label: bool,
        /// The rect the field body paints within, instead of the
        /// row's full bounds — only narrower than the row for `Top`
        /// (when the row is tall enough to fit both bands), which
        /// carves the label's own band off the top.
        content_rect: Rect,
    }

    /// Paint a laid-out [`Form`] using `surface`'s [`PaintSurface`] verbs.
    ///
    /// `flayout` must be the *same* [`FormLayout`] the caller uses for
    /// hit-testing (typically the form's widget-contract layout for this
    /// `form`) — `paint` reads geometry only from `flayout`, never recomputes
    /// it, so paint and hit-test never disagree.
    ///
    /// `origin` places the form's local `(0, 0)` at `origin` in `surface`'s
    /// coordinate space — mirrors every other `*_layout` primitive's
    /// "local layout + host-supplied origin" contract.
    ///
    /// # `FieldKind::Toolbar` is not painted here
    ///
    /// `PaintSurface`'s drawing verbs have no rounded-rect or
    /// hover/pressed/focus-state support, so a `Toolbar` field's full chrome
    /// can't be reproduced through this trait without growing it well past
    /// this primitive's scope. `paint` still paints a `Toolbar` field's row
    /// background / label / validation indicator like any other field, but
    /// leaves the value column blank — callers must paint the embedded
    /// `Toolbar` themselves *after* `paint` returns (so the two never fight
    /// over `surface`'s exclusive borrow), using their existing per-backend
    /// toolbar rasteriser at the field's `VisibleFormField::bounds` /
    /// `item_bounds`. The widget contract's `Primitive::paint` paints it
    /// through the toolbar's own contract.
    ///
    /// # `label_position` doesn't reach item-based field kinds
    ///
    /// `ToggleGroup` / `ButtonRow` / `SegmentedControl` / `Toolbar` paint
    /// their items at `VisibleFormField::item_bounds`, whose start
    /// column (`layout_metrics::items_start_x`) reserves `label_w + 12`
    /// regardless of the resolved `label_position` — `Form::layout`'s
    /// own widening to the shared `FormLayout::left_label_width` column
    /// (see that field's doc) only fires when `label_position` resolves
    /// to `Left`, so those four kinds keep a label gutter even under
    /// `Hidden`, and don't yet get a `Top` row split. Fixing that needs
    /// `layout_metrics.rs` (`items_start_x`'s signature would need a
    /// `label_position` input), which is out of this painter's scope.
    pub(crate) fn paint(
        form: &Form,
        flayout: &FormLayout,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        origin: crate::Point,
    ) {
        paint_with_feedback(
            form,
            flayout,
            surface,
            theme,
            origin,
            super::FormStepperFeedback::default(),
        );
    }

    /// [`paint`] with `feedback` tinting the hovered or pressed stepper of
    /// an embedded `NumberInput`.
    pub(crate) fn paint_with_feedback(
        form: &Form,
        flayout: &FormLayout,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        origin: crate::Point,
        feedback: super::FormStepperFeedback,
    ) {
        let form_rect = Rect::new(
            origin.x,
            origin.y,
            flayout.viewport_width,
            flayout.viewport_height,
        );
        // Clip every row paint to `form_rect`: a row's own geometry is
        // already height-clamped by `Form::layout` (see its "Row
        // clipping" doc), but a control that draws at its *unclamped*
        // glyph/box height (e.g. a checkbox's fixed box size, or a
        // validation message's own line) can still paint a few pixels
        // past the clamped row — and past the form's own bottom edge —
        // into whatever the host paints below it (a status bar, another
        // section). The clip is the backstop that keeps that bleed from
        // reaching the screen regardless of backend.
        surface.surface_push_clip(form_rect);
        surface.surface_fill_rect(form_rect, theme.tab_bar_bg);
        let left_label_width = left_label_column_width(form, surface);

        for vf in &flayout.visible_fields {
            let Some(field) = form.fields.get(vf.field_idx) else {
                continue;
            };
            let row_rect = translate(&vf.bounds, origin);
            let row_h_full = row_rect.height;

            // When the field carries a non-empty validation message,
            // split the row into a content strip (label + input,
            // centred the same way every other field is) and a message
            // strip below it, instead of painting the message on top of
            // the label at the same vertical centre.
            let validation_info = field.validation.as_ref().and_then(|vs| {
                let (color, strip_bg, msg) = match vs {
                    ValidationState::Error(m) => (theme.error_fg, theme.danger_bg(), m.as_str()),
                    ValidationState::Warning(m) => {
                        (theme.warning_fg, theme.warning_bg(), m.as_str())
                    }
                };
                if msg.is_empty() {
                    None
                } else {
                    Some((color, strip_bg, msg))
                }
            });
            let message_h = validation_info
                .map(|(_, _, msg)| surface.surface_measure_text(msg).1)
                .unwrap_or(0.0);
            let row_h = (row_h_full - message_h).max(row_h_full * 0.5);

            let is_focused = form.has_focus
                && form
                    .focused_field
                    .as_ref()
                    .is_some_and(|id| id == &field.id);
            let is_header = matches!(field.kind, FieldKind::Label);

            let (default_fg, row_bg) = row_colors(theme, is_header, is_focused);
            surface.surface_fill_rect(row_rect, row_bg);

            let field_fg = if field.disabled {
                theme.muted_fg
            } else {
                default_fg
            };

            let label_text = plain_text(&field.label);
            let (label_w, label_h) = surface.surface_measure_text(&label_text);
            let position = if is_header {
                LabelPosition::Inline
            } else {
                form.resolved_label_position(field)
            };

            let geometry = if label_text.is_empty() {
                LabelGeometry {
                    draw_label: false,
                    label_x: row_rect.x + 6.0,
                    label_y: row_rect.y,
                    label_right: row_rect.x + 6.0,
                    no_label: true,
                    content_rect: row_rect,
                }
            } else {
                match position {
                    LabelPosition::Hidden => LabelGeometry {
                        draw_label: false,
                        label_x: row_rect.x + 6.0,
                        label_y: row_rect.y,
                        label_right: row_rect.x + 6.0,
                        no_label: true,
                        content_rect: row_rect,
                    },
                    LabelPosition::Top => {
                        let label_band = (label_h + 2.0).min(row_h);
                        let content_h = (row_h - label_band).max(0.0);
                        // `Form::layout` doesn't grow a row for `Top` —
                        // `form_field_measure` reserves extra height
                        // only for a validation message, never for a
                        // `Top`-resolved label's own line (see its
                        // doc). A `TextInput`/`PasswordInput` body needs
                        // its content band to host a full
                        // `TextInputMetrics::resolve` box (painted at
                        // `content_h - 4.0`, matching
                        // `paint_text_input_box`'s own math below), so
                        // that kind uses that height as its minimum
                        // instead of just the label's own line; every
                        // other `FieldKind` keeps the label-line
                        // minimum. Below the threshold, fall back to
                        // `Left`'s layout (label beside the field,
                        // sharing the row's full height) instead of
                        // stacking the label into a content strip too
                        // short for a usable field body.
                        let min_content_h = match &field.kind {
                            FieldKind::TextInput { .. } | FieldKind::PasswordInput { .. } => {
                                crate::primitives::text_input::TextInputMetrics::resolve(
                                    &crate::style::Style::default(),
                                )
                                .height
                                    + 4.0
                            }
                            _ => label_h,
                        };
                        if content_h < min_content_h {
                            let (label_x, label_y, label_right) = left_label_geometry(
                                form,
                                field,
                                row_rect,
                                row_h,
                                label_w,
                                label_h,
                                left_label_width,
                            );
                            LabelGeometry {
                                draw_label: true,
                                label_x,
                                label_y,
                                label_right,
                                no_label: false,
                                content_rect: row_rect,
                            }
                        } else {
                            let content_y = row_rect.y + label_band;
                            LabelGeometry {
                                draw_label: true,
                                label_x: row_rect.x + 6.0,
                                label_y: row_rect.y + 2.0,
                                label_right: row_rect.x + 6.0,
                                no_label: true,
                                content_rect: Rect::new(
                                    row_rect.x,
                                    content_y,
                                    row_rect.width,
                                    content_h,
                                ),
                            }
                        }
                    }
                    LabelPosition::Left => {
                        let (label_x, label_y, label_right) = left_label_geometry(
                            form,
                            field,
                            row_rect,
                            row_h,
                            label_w,
                            label_h,
                            left_label_width,
                        );
                        LabelGeometry {
                            draw_label: true,
                            label_x,
                            label_y,
                            label_right,
                            no_label: false,
                            content_rect: row_rect,
                        }
                    }
                    LabelPosition::Inline => LabelGeometry {
                        draw_label: true,
                        label_x: row_rect.x + 6.0,
                        label_y: row_rect.y + (row_h - label_h) / 2.0,
                        label_right: row_rect.x + 6.0 + label_w,
                        no_label: false,
                        content_rect: row_rect,
                    },
                }
            };
            let LabelGeometry {
                draw_label,
                label_x,
                label_y,
                label_right,
                no_label,
                content_rect,
            } = geometry;
            if draw_label {
                // Draw each span of the label at its own color (falling
                // back to `field_fg` for a plain span), advancing `x` by
                // each span's measured width — a required-field marker
                // span (appended by the controller) renders in its own
                // color this way, while a label with only one plain span
                // (every label without a marker) draws identically to a
                // single `surface_draw_text_run` call over the whole
                // text. `label_w`/`label_h` stay derived from the
                // flattened `label_text` so geometry/overlap sizing is
                // unaffected.
                let mut x = label_x;
                for span in &field.label.spans {
                    let (span_w, span_h) = surface.surface_measure_text(&span.text);
                    surface.surface_draw_text_run(
                        Rect::new(x, label_y, span_w, span_h.max(label_h)),
                        &span.text,
                        span.fg.unwrap_or(field_fg),
                    );
                    x += span_w;
                }
            }
            // The field body (checkbox, text input, dropdown, …) paints
            // within `content_rect` rather than the full row: for
            // `LabelPosition::Top` that excludes the label band reserved
            // above it, while every other position leaves it equal to the
            // row's full bounds. Shadowed only inside this block — the
            // validation message strip below still measures against the
            // row's original (message-adjusted) bounds.
            {
                let row_rect = content_rect;
                let row_h = row_rect.height;
                let input_right = row_rect.x + row_rect.width - 8.0;
                // Every control starts at the same column, right after
                // the shared label column (or at the label's own `x`
                // when there's no label to reserve one), so every
                // `FieldKind` lines up in one control column instead of
                // each sitting at its own position. `available` is what
                // `ControlWidth::Fill` stretches a control's box/track
                // to.
                let control_start = if no_label {
                    label_x
                } else {
                    label_right + CONTROL_GAP
                };
                let available = (input_right - control_start).max(0.0);
                let min_control_width = form.resolved_min_control_width(field);
                let resolved_control_width = form.resolved_control_width(field);
                let cc = ControlCtx {
                    row_rect,
                    control_start,
                    control_end: input_right,
                    available,
                    field_fg,
                    disabled: field.disabled,
                    control_width: resolved_control_width,
                    min_control_width,
                    theme,
                };

                match &field.kind {
                    FieldKind::Label => {}
                    FieldKind::Toggle { value } => paint_toggle(surface, &cc, *value),
                    FieldKind::TextInput {
                        value,
                        placeholder,
                        cursor,
                        selection_anchor,
                    } => paint_text_input(
                        surface,
                        &cc,
                        value,
                        placeholder,
                        *cursor,
                        *selection_anchor,
                    ),
                    FieldKind::PasswordInput {
                        value,
                        placeholder,
                        cursor,
                        mask_char,
                    } => {
                        paint_password_input(surface, &cc, value, placeholder, *cursor, *mask_char)
                    }
                    FieldKind::TextArea {
                        value,
                        placeholder,
                        cursor,
                        ..
                    } => paint_text_area(surface, &cc, value, placeholder, *cursor),
                    FieldKind::Button => {
                        // A real button, painted through the shared
                        // `button` chrome (fill/border/focus-ring at
                        // `Style::button_radius`) instead of `<label>`
                        // bracket glyphs — the TUI painter keeps the
                        // brackets, which read as a terminal affordance
                        // on a pixel canvas, not a GUI one.
                        let cap = label_text.clone();
                        let button_style = Style::default();
                        let metrics = button::ButtonMetrics::resolve(&button_style);
                        let total_w =
                            surface.surface_measure_text(&cap).0 + metrics.padding_x * 2.0;
                        // A standalone `Button`'s caption *is*
                        // `field.label` — unlike every other kind,
                        // there's no separate column-label/value split,
                        // so it doesn't participate in the shared
                        // control column: it keeps its own
                        // content-sized box, right-anchored against the
                        // row's edge.
                        let ix = if no_label {
                            label_x
                        } else {
                            input_right - total_w
                        };
                        if no_label || ix > row_rect.x + 8.0 {
                            let mut field_button = button::Button::new(field.id, cap);
                            field_button.variant = button::ButtonVariant::Secondary;
                            field_button.disabled = field.disabled;
                            field_button.focused = is_focused;
                            let rect =
                                Rect::new(ix, row_rect.y + 2.0, total_w, (row_h - 4.0).max(1.0));
                            button::native_surface_paint::paint(
                                &field_button,
                                surface,
                                theme,
                                rect,
                                &button_style,
                                false,
                                false,
                            );
                        }
                    }
                    FieldKind::ReadOnly { value } => {
                        let text = plain_text(value);
                        let (w, h) = surface.surface_measure_text(&text);
                        let ix = resolved_control_width.place(control_start, input_right, w);
                        if available > 0.0 {
                            let iy = row_rect.y + (row_h - h) / 2.0;
                            // Was unconditionally `theme.muted_fg`,
                            // so a focused (`selected_bg`) `ReadOnly` row painted
                            // its value in the same dim colour as an unfocused
                            // one — unreadable on `selected_bg`, unlike every
                            // other field kind here, which derives its value
                            // colour from `field_fg` (focus/disabled-aware).
                            surface.surface_draw_text_run(Rect::new(ix, iy, w, h), &text, field_fg);
                        }
                    }
                    FieldKind::Slider {
                        value, min, max, ..
                    } => {
                        // `vf.item_bounds`' single entry is the track rect
                        // the form's click routing maps across.
                        let track = vf.item_bounds.first().map(|(_, r)| translate(r, origin));
                        paint_slider(surface, &cc, track, *value, *min, *max)
                    }
                    FieldKind::ColorPicker { value } => {
                        let hex = format!("#{:02x}{:02x}{:02x}", value.r, value.g, value.b);
                        let (hw, hh) = surface.surface_measure_text(&hex);
                        let swatch = 12.0_f32;
                        let ix = resolved_control_width.place(
                            control_start,
                            input_right,
                            swatch + 6.0 + hw,
                        );
                        if available > 0.0 {
                            let sy = row_rect.y + (row_h - swatch) / 2.0;
                            surface.surface_fill_rect(Rect::new(ix, sy, swatch, swatch), *value);
                            let ty = row_rect.y + (row_h - hh) / 2.0;
                            surface.surface_draw_text_run(
                                Rect::new(ix + swatch + 6.0, ty, hw, hh),
                                &hex,
                                field_fg,
                            );
                        }
                    }
                    FieldKind::Dropdown {
                        options,
                        selected_idx,
                    } => paint_dropdown(surface, &cc, options, *selected_idx),
                    FieldKind::ToggleGroup { toggles } => {
                        for (item_id, item_rect) in &vf.item_bounds {
                            if let Some(t) = toggles.iter().find(|t| &t.id == item_id) {
                                let on = t.value && !field.disabled;
                                let fg = if on { theme.accent_fg } else { theme.muted_fg };
                                let r = translate(item_rect, origin);
                                if let Some((pill, bg)) =
                                    selected_item_fill(r, on, theme.selected_bg)
                                {
                                    surface.surface_fill_rect(pill, bg);
                                }
                                surface.surface_draw_text_run(r, &t.label, fg);
                            }
                        }
                    }
                    FieldKind::ButtonRow { buttons } => {
                        for (item_id, item_rect) in &vf.item_bounds {
                            if let Some(b) = buttons.iter().find(|b| &b.id == item_id) {
                                let r = translate(item_rect, origin);
                                let disabled = b.disabled || field.disabled;

                                // An explicit `spec` override paints
                                // through the shared `Button` fill/
                                // border/icon/intent-colour path instead
                                // of this item's own plain hover-tinted
                                // row look, so e.g. a `Danger` spec reads
                                // in `theme.button_danger_bg()` the same
                                // way a standalone `Button` does — see
                                // `button::native_surface_paint::paint`'s
                                // own doc. `Style::default()` stands in
                                // for a live `&Style`: this fn takes no
                                // `&Style` parameter, so a host's
                                // `Backend::set_style` override doesn't
                                // reach a spec-backed row button's corner
                                // radius/padding. A
                                // `spec: None` item keeps painting
                                // through the plain hover-tinted
                                // icon+label path below, unchanged.
                                if let Some(spec) = &b.spec {
                                    let mut resolved = spec.clone();
                                    resolved.disabled = resolved.disabled || disabled;
                                    let button = resolved.to_button(b.id, false);
                                    button::native_surface_paint::paint(
                                        &button,
                                        surface,
                                        theme,
                                        r,
                                        &Style::default(),
                                        false,
                                        false,
                                    );
                                    continue;
                                }

                                let bg = if disabled { row_bg } else { theme.hover_bg };
                                surface.surface_fill_rect(r, bg);
                                let fg = if disabled { theme.muted_fg } else { field_fg };
                                let mut tx = r.x + 4.0;
                                if let Some(ref icon) = b.icon {
                                    let (iw, ih) = surface.surface_measure_text(&icon.fallback);
                                    let iy = r.y + (r.height - ih) / 2.0;
                                    surface.surface_draw_text_run(
                                        Rect::new(tx, iy, iw, ih),
                                        &icon.fallback,
                                        fg,
                                    );
                                    tx += iw + 4.0;
                                }
                                let (lw, lh) = surface.surface_measure_text(&b.label);
                                let ly = r.y + (r.height - lh) / 2.0;
                                surface.surface_draw_text_run(
                                    Rect::new(tx, ly, lw, lh),
                                    &b.label,
                                    fg,
                                );
                            }
                        }
                    }
                    FieldKind::SegmentedControl {
                        options,
                        selected_idx,
                    } => {
                        for (i, (_item_id, item_rect)) in vf.item_bounds.iter().enumerate() {
                            let opt = options.get(i).map(|s| s.as_str()).unwrap_or("");
                            let fg = if i == *selected_idx {
                                theme.accent_fg
                            } else {
                                theme.muted_fg
                            };
                            let r = translate(item_rect, origin);
                            if let Some((pill, bg)) =
                                selected_item_fill(r, i == *selected_idx, theme.selected_bg)
                            {
                                surface.surface_fill_rect(pill, bg);
                            }
                            let (tw, th) = surface.surface_measure_text(opt);
                            let ty = r.y + (r.height - th) / 2.0;
                            surface.surface_draw_text_run(Rect::new(r.x, ty, tw, th), opt, fg);
                        }
                    }
                    FieldKind::Toolbar(_) => {
                        // See this fn's doc: painted by the caller after
                        // `paint` returns, using the backend's own toolbar
                        // rasteriser.
                    }
                    FieldKind::DatePicker(picker) => {
                        // While this row is focused, `focused` is the live
                        // scrub position the widget's `FormState` overlays
                        // per keystroke (see `contract`'s "Date picker
                        // fields" doc section) — showing `selected`
                        // instead would make every scrub past the first
                        // confirmation invisible. Once focus moves on,
                        // `selected` (falling back to `focused` pre-first-
                        // confirmation) is the field's settled value.
                        let date = if is_focused {
                            picker.focused
                        } else {
                            picker.selected.unwrap_or(picker.focused)
                        };
                        let text = date.format(picker.locale.format);
                        let (tw, th) = surface.surface_measure_text(&text);
                        let ix = resolved_control_width.place(control_start, input_right, tw);
                        if available > 0.0 {
                            let ty = row_rect.y + (row_h - th) / 2.0;
                            surface.surface_draw_text_run(
                                Rect::new(ix, ty, tw, th),
                                &text,
                                field_fg,
                            );
                        }
                    }
                    FieldKind::ComboBox(combo) => {
                        // Compact row only — `text` is the live, possibly
                        // mid-filter buffer; the open dropdown (if any) is
                        // painted by the app after this fn returns, per this
                        // field's doc.
                        let (tw, th) = surface.surface_measure_text(&combo.text);
                        // Codicon `chevron-down`, matching `FieldKind::Dropdown`'s
                        // own substitution above — see this field kind's doc for
                        // why the two share the same trailing-arrow affordance.
                        let chevron = crate::codicon::CHEVRON_DOWN.to_string();
                        let (chev_w, _) = surface.surface_measure_text(&chevron);
                        let ix = resolved_control_width.place(
                            control_start,
                            input_right,
                            tw + 4.0 + chev_w,
                        );
                        if available > 0.0 {
                            let ty = row_rect.y + (row_h - th) / 2.0;
                            surface.surface_draw_text_run(
                                Rect::new(ix, ty, tw, th),
                                &combo.text,
                                field_fg,
                            );
                            surface.surface_draw_text_run(
                                Rect::new(ix + tw + 4.0, ty, chev_w, th),
                                &chevron,
                                theme.muted_fg,
                            );
                        }
                    }
                    FieldKind::NumberInput(number) => {
                        // `vf.item_bounds`'s single entry (populated by the
                        // backend's `FieldKind::NumberInput` measure arm —
                        // see e.g. `form::cell_layout::tui_form_layout_with_label_width`'s
                        // pixel-measurer twin in `layout_metrics.rs`) is the
                        // control's on-screen rect; reuse it rather than
                        // re-deriving `control_start` here, so paint and
                        // click (the form's click routing reads the
                        // same `item_bounds`) always agree.
                        if let Some((_, item_rect)) = vf.item_bounds.first() {
                            let r = translate(item_rect, origin);
                            if r.width > 0.0 && r.height > 0.0 {
                                let n_layout = number.layout(r);
                                number_input::native_surface_paint::paint_with(
                                    number,
                                    &n_layout,
                                    surface,
                                    theme,
                                    feedback.for_field(&field.id),
                                );
                            }
                        }
                    }
                    FieldKind::RadioGroup(group) if group.inline => {
                        // One entry per option, already laid out side by
                        // side by the measure arm: paint each through the
                        // group's own painter at exactly those rects.
                        let mut g = group.clone();
                        g.focused = is_focused;
                        let items: Vec<Rect> = vf
                            .item_bounds
                            .iter()
                            .map(|(_, r)| translate(r, origin))
                            .collect();
                        let bounds = items.iter().fold(None::<Rect>, |acc, r| {
                            Some(match acc {
                                None => *r,
                                Some(a) => {
                                    let x0 = a.x.min(r.x);
                                    let x1 = (a.x + a.width).max(r.x + r.width);
                                    Rect::new(x0, a.y, x1 - x0, a.height)
                                }
                            })
                        });
                        if let Some(bounds) = bounds {
                            let layout = radio_group::RadioGroupLayout { bounds, items };
                            radio_group::native_surface_paint::paint_resolved(
                                &g, &layout, surface, theme, None, None,
                            );
                        }
                    }
                    FieldKind::RadioGroup(group) => {
                        // One `vf.item_bounds` entry per
                        // `RadioOption` (see this field kind's measure
                        // arm) — every entry shares the same x/width, so
                        // the first one gives the control's column and
                        // the entry count gives the per-option row
                        // height's divisor.
                        if let Some((_, first)) = vf.item_bounds.first() {
                            let r = translate(first, origin);
                            let n = vf.item_bounds.len() as f32;
                            if r.width > 0.0 && r.height > 0.0 && n > 0.0 {
                                let mut g = group.clone();
                                g.focused = is_focused;
                                let full_rect = Rect::new(r.x, r.y, r.width, r.height * n);
                                radio_group::native_surface_paint::paint(
                                    &g, surface, theme, full_rect, r.height, None, None,
                                );
                            }
                        }
                    }
                }
            }

            if let Some((color, strip_bg, msg)) = validation_info {
                // Message strip: below the content strip computed
                // above, not overlapping the label. Tinted with the
                // severity's own `Theme::danger_bg`/`warning_bg` so the
                // strip reads as a small banner (VS Code's own
                // validation-message styling), not just coloured text on
                // the plain row background. The fill spans only the
                // control column — the same `label_right + CONTROL_GAP`
                // .. `content_rect`'s right edge span the control body
                // itself paints into above — not the label column, so
                // the banner sits under the input the way VS Code's
                // does, rather than under the label too.
                let strip_y = row_rect.y + row_h;
                let strip_h = (row_h_full - row_h).max(0.0);
                let strip_x = if no_label {
                    label_x
                } else {
                    label_right + CONTROL_GAP
                };
                let strip_right = content_rect.x + content_rect.width - 8.0;
                let strip_w = (strip_right - strip_x).max(0.0);
                surface.surface_fill_rect(Rect::new(strip_x, strip_y, strip_w, strip_h), strip_bg);
                surface.surface_fill_rect(
                    Rect::new(
                        strip_x + 2.0,
                        strip_y + (strip_h - 3.0).max(0.0) / 2.0,
                        3.0,
                        3.0,
                    ),
                    color,
                );
                let (mw, mh) = surface.surface_measure_text(msg);
                let my = strip_y + (strip_h - mh).max(0.0) / 2.0;
                surface.surface_draw_text_run(Rect::new(strip_x + 8.0, my, mw, mh), msg, color);
            }
        }
        surface.surface_pop_clip();
    }

    /// Horizontal inset (in pixels) between a text input box's stroked
    /// edge and the value/placeholder run drawn inside it, on each
    /// side. [`ControlWidth::Content`] callers fold `TEXT_BOX_PADDING *
    /// 2.0` into the content width they resolve so the box this
    /// constant sizes always has room for the full run — the painted
    /// run itself is never clipped.
    const TEXT_BOX_PADDING: f32 = 8.0;

    /// Sub-pixel slack when deciding whether a run fits its box. A
    /// [`ControlWidth::Content`] box is sized *from* a measured width,
    /// so `measured + 2 * TEXT_BOX_PADDING - 2 * TEXT_BOX_PADDING`
    /// can land a rounding step below `measured`; without this slack
    /// that alone would drop the value's last character.
    const TEXT_FIT_EPSILON: f32 = 0.5;

    /// A row's `(foreground, background)`: the selection wash when
    /// focused, the header pair for a bare `Label` row, else the body
    /// pair.
    fn row_colors(theme: &Theme, is_header: bool, is_focused: bool) -> (Color, Color) {
        if is_focused {
            // `theme.foreground` (the editor-body text colour) has no
            // guaranteed contrast against `selected_bg` — on
            // `vscode-light` both are near-black on mid-blue and the
            // focused row goes unreadable. `header_fg` is `Theme`'s
            // documented on-selection foreground (see its doc comment);
            // `Tree` already pairs it with `selected_bg` the same way for
            // its focused row.
            (theme.header_fg, theme.selected_bg)
        } else if is_header {
            (theme.header_fg, theme.header_bg)
        } else {
            (theme.foreground, theme.tab_bar_bg)
        }
    }

    /// Paint `kind` as one bare control — no form chrome, no label —
    /// across `rect`: the same row wash and the same per-kind painter a
    /// label-less [`Form`] row of that kind uses, so a standalone control
    /// and a form field of the same kind cannot drift apart. Covers the
    /// kinds that stand alone as their own widget (`Toggle`, `Slider`,
    /// `Dropdown`, `TextInput`, `PasswordInput`, `TextArea`); any other
    /// kind paints only the row wash. `slider_track` is as
    /// [`paint_slider`] takes it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_bare_field(
        surface: &mut dyn PaintSurface,
        rect: Rect,
        kind: &FieldKind,
        disabled: bool,
        focused: bool,
        slider_track: Option<Rect>,
        theme: &Theme,
    ) {
        let (default_fg, row_bg) = row_colors(theme, false, focused);
        surface.surface_fill_rect(rect, row_bg);
        let control_start = rect.x + super::BARE_CONTROL_INSET;
        let control_end = rect.x + rect.width - 8.0;
        let cc = ControlCtx {
            row_rect: rect,
            control_start,
            control_end,
            available: (control_end - control_start).max(0.0),
            field_fg: if disabled { theme.muted_fg } else { default_fg },
            disabled,
            control_width: super::ControlWidth::Fill,
            min_control_width: None,
            theme,
        };
        match kind {
            FieldKind::Toggle { value } => paint_toggle(surface, &cc, *value),
            FieldKind::Slider {
                value, min, max, ..
            } => paint_slider(surface, &cc, slider_track, *value, *min, *max),
            FieldKind::Dropdown {
                options,
                selected_idx,
            } => paint_dropdown(surface, &cc, options, *selected_idx),
            FieldKind::TextInput {
                value,
                placeholder,
                cursor,
                selection_anchor,
            } => paint_text_input(surface, &cc, value, placeholder, *cursor, *selection_anchor),
            FieldKind::PasswordInput {
                value,
                placeholder,
                cursor,
                mask_char,
            } => paint_password_input(surface, &cc, value, placeholder, *cursor, *mask_char),
            FieldKind::TextArea {
                value,
                placeholder,
                cursor,
                ..
            } => paint_text_area(surface, &cc, value, placeholder, *cursor),
            _ => {}
        }
    }

    /// What every per-kind control painter below needs from the row it
    /// paints in: the (label-excluded) content rect, where the shared
    /// control column starts and how far right a control may reach, how
    /// much width `ControlWidth::Fill` stretches to, and the row's
    /// resolved foreground. A `Form` row and
    /// a standalone control ([`paint_bare_field`]) build one and call the
    /// same painter, so the two cannot drift apart.
    #[derive(Clone, Copy)]
    pub(crate) struct ControlCtx<'a> {
        pub(crate) row_rect: Rect,
        pub(crate) control_start: f32,
        pub(crate) control_end: f32,
        pub(crate) available: f32,
        pub(crate) field_fg: Color,
        pub(crate) disabled: bool,
        pub(crate) control_width: super::ControlWidth,
        pub(crate) min_control_width: Option<f32>,
        pub(crate) theme: &'a Theme,
    }

    /// A drawn checkbox box (filled with a check mark when `value`).
    pub(crate) fn paint_toggle(surface: &mut dyn PaintSurface, cc: &ControlCtx, value: bool) {
        let ControlCtx {
            row_rect,
            control_start,
            available,
            field_fg,
            theme,
            ..
        } = *cc;
        let row_h = row_rect.height;
        // Drawn checkbox rather than a `[x]` / `[ ]` text
        // glyph — the TUI painter keeps the glyph.
        let fg = if value && !cc.disabled {
            theme.accent_fg
        } else {
            field_fg
        };
        let box_size = (row_h - 8.0).clamp(10.0, 16.0);
        let ix = cc
            .control_width
            .place(control_start, cc.control_end, box_size);
        if available > 0.0 {
            let iy = row_rect.y + (row_h - box_size) / 2.0;
            let box_rect = Rect::new(ix, iy, box_size, box_size);
            if value {
                surface.surface_fill_rounded_rect(box_rect, 2.0, fg);
                let check_fg = theme.background;
                surface.surface_draw_line(
                    crate::Point::new(box_rect.x + box_size * 0.22, box_rect.y + box_size * 0.52),
                    crate::Point::new(box_rect.x + box_size * 0.42, box_rect.y + box_size * 0.75),
                    check_fg,
                    1.5,
                );
                surface.surface_draw_line(
                    crate::Point::new(box_rect.x + box_size * 0.42, box_rect.y + box_size * 0.75),
                    crate::Point::new(box_rect.x + box_size * 0.8, box_rect.y + box_size * 0.25),
                    check_fg,
                    1.5,
                );
            } else {
                surface.surface_stroke_rect(box_rect, fg, 1.0);
            }
        }
    }

    /// A boxed single-line text input.
    pub(crate) fn paint_text_input(
        surface: &mut dyn PaintSurface,
        cc: &ControlCtx,
        value: &str,
        placeholder: &str,
        cursor: Option<usize>,
        selection_anchor: Option<usize>,
    ) {
        let ControlCtx {
            row_rect,
            control_start,
            available,
            field_fg,
            control_width: resolved_control_width,
            min_control_width,
            theme,
            ..
        } = *cc;
        if available > 0.0 {
            let shown = if value.is_empty() { placeholder } else { value };
            let control_w = resolved_control_width.resolve(
                surface.surface_measure_text(shown).0 + TEXT_BOX_PADDING * 2.0,
                available,
                min_control_width,
            );
            paint_text_input_box(
                surface,
                row_rect,
                resolved_control_width.place(control_start, cc.control_end, control_w),
                control_w,
                value,
                placeholder,
                cursor,
                selection_anchor,
                field_fg,
                theme.muted_fg,
                theme.selection_bg,
                theme.accent_fg,
                false,
                '\0',
            );
        }
    }

    /// A boxed single-line input showing `mask_char` per character.
    pub(crate) fn paint_password_input(
        surface: &mut dyn PaintSurface,
        cc: &ControlCtx,
        value: &str,
        placeholder: &str,
        cursor: Option<usize>,
        mask_char: char,
    ) {
        let ControlCtx {
            row_rect,
            control_start,
            available,
            field_fg,
            control_width: resolved_control_width,
            min_control_width,
            theme,
            ..
        } = *cc;
        if available > 0.0 {
            let shown = if value.is_empty() { placeholder } else { value };
            let control_w = resolved_control_width.resolve(
                surface.surface_measure_text(shown).0 + TEXT_BOX_PADDING * 2.0,
                available,
                min_control_width,
            );
            paint_text_input_box(
                surface,
                row_rect,
                resolved_control_width.place(control_start, cc.control_end, control_w),
                control_w,
                value,
                placeholder,
                cursor,
                None,
                field_fg,
                theme.muted_fg,
                theme.selection_bg,
                theme.accent_fg,
                true,
                mask_char,
            );
        }
    }

    /// A text area's box, showing its first line.
    pub(crate) fn paint_text_area(
        surface: &mut dyn PaintSurface,
        cc: &ControlCtx,
        value: &str,
        placeholder: &str,
        cursor: Option<usize>,
    ) {
        let ControlCtx {
            row_rect,
            control_start,
            available,
            field_fg,
            control_width: resolved_control_width,
            min_control_width,
            theme,
            ..
        } = *cc;
        let first_line = value.lines().next().unwrap_or("");
        let shown = if first_line.is_empty() {
            placeholder
        } else {
            first_line
        };
        if available > 0.0 {
            let control_w = resolved_control_width.resolve(
                surface.surface_measure_text(shown).0 + TEXT_BOX_PADDING * 2.0,
                available,
                min_control_width,
            );
            paint_text_input_box(
                surface,
                row_rect,
                resolved_control_width.place(control_start, cc.control_end, control_w),
                control_w,
                first_line,
                placeholder,
                cursor,
                None,
                field_fg,
                theme.muted_fg,
                theme.selection_bg,
                theme.accent_fg,
                false,
                '\0',
            );
        }
    }

    /// A filled track plus the value text. `track` is the track rect
    /// click routing maps across, when the caller resolved one; else it
    /// starts at the control column, sized by the control width.
    pub(crate) fn paint_slider(
        surface: &mut dyn PaintSurface,
        cc: &ControlCtx,
        track: Option<Rect>,
        value: f32,
        min: f32,
        max: f32,
    ) {
        let ControlCtx {
            row_rect,
            control_start,
            available,
            field_fg,
            control_width: resolved_control_width,
            min_control_width,
            theme,
            ..
        } = *cc;
        let row_h = row_rect.height;
        let range = (max - min).max(f32::EPSILON);
        let frac = ((value - min) / range).clamp(0.0, 1.0);
        let value_str = format!("{value:.2}");
        let (value_w, value_h) = surface.surface_measure_text(&value_str);
        // `vf.item_bounds`'s single entry (populated by
        // `layout_metrics::form_field_measure`'s
        // `FieldKind::Slider` arm) *is* the track rect —
        // fill it rather than re-deriving the track's x
        // and width here, so paint and click
        // (the form's click routing maps a
        // pointer x across the same `item_bounds` entry)
        // always agree on where the track is. The
        // fallback keeps a measure closure that reports
        // no items painting a track at the shared
        // control column, sized by the field's resolved
        // `ControlWidth` against the same
        // `track + gap + value_w` budget.
        let (ix, track_w) = match track {
            Some(r) => (r.x, r.width),
            None => {
                let control_w = resolved_control_width.resolve(
                    layout_metrics::pixel::FORM_SLIDER_TRACK_WIDTH
                        + layout_metrics::pixel::FORM_SLIDER_VALUE_GAP
                        + value_w,
                    available,
                    min_control_width,
                );
                let track_w =
                    (control_w - layout_metrics::pixel::FORM_SLIDER_VALUE_GAP - value_w).max(16.0);
                (control_start, track_w)
            }
        };
        if available > 0.0 && track_w > 0.0 {
            let track_y = row_rect.y + row_h / 2.0 - 2.0;
            surface.surface_fill_rect(Rect::new(ix, track_y, track_w, 4.0), theme.muted_fg);
            surface.surface_fill_rect(Rect::new(ix, track_y, track_w * frac, 4.0), theme.accent_fg);
            let vy = row_rect.y + (row_h - value_h) / 2.0;
            surface.surface_draw_text_run(
                Rect::new(
                    ix + track_w + layout_metrics::pixel::FORM_SLIDER_VALUE_GAP,
                    vy,
                    value_w,
                    value_h,
                ),
                &value_str,
                field_fg,
            );
        }
    }

    /// A boxed field with the chosen option and a trailing chevron.
    pub(crate) fn paint_dropdown(
        surface: &mut dyn PaintSurface,
        cc: &ControlCtx,
        options: &[StyledText],
        selected_idx: usize,
    ) {
        let ControlCtx {
            row_rect,
            control_start,
            available,
            field_fg,
            control_width: resolved_control_width,
            min_control_width,
            theme,
            ..
        } = *cc;
        let row_h = row_rect.height;
        // A boxed field with a trailing chevron, like a
        // native `<select>` — not bare text next to a
        // floating glyph, so the control reads as
        // clickable even before its option list opens.
        let chosen = options
            .get(selected_idx)
            .map(plain_text)
            .unwrap_or_default();
        if available > 0.0 {
            // Codicon `chevron-down`, not the plain `▾`
            // TUI's own `tui::form` paints — see
            // `crate::codicon`'s module doc for why every
            // GUI backend substitutes this unconditionally.
            let chevron = crate::codicon::CHEVRON_DOWN.to_string();
            let (chev_w, _) = surface.surface_measure_text(&chevron);
            let natural_w =
                surface.surface_measure_text(&chosen).0 + TEXT_BOX_PADDING * 2.0 + chev_w + 4.0;
            let control_w = resolved_control_width.resolve(natural_w, available, min_control_width);
            let box_w = control_w.max(TEXT_BOX_PADDING * 2.0 + chev_w);
            let box_x = resolved_control_width.place(control_start, cc.control_end, box_w);
            let box_rect = Rect::new(box_x, row_rect.y + 2.0, box_w, (row_h - 4.0).max(1.0));
            surface.surface_stroke_rect(box_rect, theme.muted_fg, 1.0);
            let text_budget = (box_w - TEXT_BOX_PADDING * 2.0 - chev_w - 4.0).max(0.0);
            let (drawn_len, cw, ch) = clip_run_to_width(surface, &chosen, text_budget);
            let shown = &chosen[..drawn_len];
            let ty = box_rect.y + (box_rect.height - ch) / 2.0;
            surface.surface_draw_text_run(
                Rect::new(box_x + TEXT_BOX_PADDING, ty, cw, ch),
                shown,
                field_fg,
            );
            let chev_x = box_rect.x + box_rect.width - TEXT_BOX_PADDING - chev_w;
            surface.surface_draw_text_run(
                Rect::new(chev_x, ty, chev_w, ch),
                &chevron,
                theme.muted_fg,
            );
        }
    }

    /// Longest leading run of `text` that measures no wider than
    /// `budget`, as a byte length plus that prefix's `(width, height)`.
    /// The height is always the full run's, so a clipped value still
    /// centres on the same baseline as an unclipped one.
    ///
    /// `PaintSurface::surface_draw_text_run` ignores its rect's width
    /// on every pixel backend (cairo, Core Text and Direct2D all just
    /// lay the string out at the rect's origin), so a text input box
    /// narrower than its value has to clip the *string* rather than
    /// rely on the drawing verb. The common case — the whole run
    /// already fits — costs one measurement; a too-long run
    /// binary-searches its char boundaries.
    fn clip_run_to_width(surface: &dyn PaintSurface, text: &str, budget: f32) -> (usize, f32, f32) {
        let (w, h) = surface.surface_measure_text(text);
        if text.is_empty() || w <= budget + TEXT_FIT_EPSILON {
            return (text.len(), w, h);
        }
        let boundaries: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        // Invariant: the prefix ending at `boundaries[lo]` fits (the
        // empty prefix always does) and the one at `boundaries[hi]`
        // does not (the full run, checked above, does not).
        let (mut lo, mut hi) = (0usize, boundaries.len() - 1);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if surface.surface_measure_text(&text[..boundaries[mid]]).0 <= budget + TEXT_FIT_EPSILON
            {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let end = boundaries[lo];
        (end, surface.surface_measure_text(&text[..end]).0, h)
    }

    /// Shared text-input box painter for `TextInput` / `PasswordInput` /
    /// the single-line `TextArea` preview: a stroked box with px padding
    /// around the value, rather than literal `[value]` bracket glyphs —
    /// the TUI painter keeps the brackets, which read as a terminal
    /// affordance on a pixel canvas. `mask` replaces every character
    /// with `mask_char` when `masked` is true. Descends from
    /// `win::form::draw_bracketed_text` (the most complete of the three
    /// deleted copies — it already carried the selection highlight GTK's
    /// copy had and macOS's never gained).
    #[allow(clippy::too_many_arguments)]
    fn paint_text_input_box(
        surface: &mut dyn PaintSurface,
        row_rect: Rect,
        control_start: f32,
        control_width: f32,
        value: &str,
        placeholder: &str,
        cursor: Option<usize>,
        selection_anchor: Option<usize>,
        field_fg: Color,
        dim_fg: Color,
        sel_bg: Color,
        accent_fg: Color,
        masked: bool,
        mask_char: char,
    ) {
        let row_h = row_rect.height;

        // The box spans exactly `[control_start, control_start +
        // control_width)` — the caller already resolved `control_width`
        // from this field's `ControlWidth` mode, so every field's box
        // starts at the same column and `Fill` stretches it to the
        // row's right edge instead of hugging the content. For
        // `Content`, the caller already folded `TEXT_BOX_PADDING * 2.0`
        // into the resolved width, so the run drawn at `ix +
        // TEXT_BOX_PADDING` below always has room before this box's
        // right edge.
        let ix = control_start;
        let box_w = control_width.max(TEXT_BOX_PADDING * 2.0);
        let box_right = control_start + box_w;

        surface.surface_stroke_rect(
            Rect::new(ix, row_rect.y + 2.0, (box_right - ix).max(1.0), row_h - 4.0),
            dim_fg,
            1.0,
        );

        // A `Fixed` column narrower than its value — or a `Fill` one in
        // a narrow row — has to clip rather than spill the value past
        // the stroked edge, which is what makes `Fixed`'s exact width
        // and `min_control_width`'s floor observable here. The budget
        // comes from `box_w` rather than `box_right - ix` so it stays
        // independent of how far right the control column sits.
        let text_budget = (box_w - TEXT_BOX_PADDING * 2.0).max(0.0);
        paint_text_run_with_caret(
            surface,
            row_rect,
            ix + TEXT_BOX_PADDING,
            text_budget,
            value,
            placeholder,
            cursor,
            selection_anchor,
            field_fg,
            dim_fg,
            sel_bg,
            accent_fg,
            masked,
            mask_char,
        );
    }

    /// The inside-the-box half of [`paint_text_input_box`]: `value` (or
    /// dimmed `placeholder` when empty) clipped to `budget`, a selection
    /// highlight, and a block caret, all starting at the pre-resolved
    /// column `ix` — no stroke, no padding math. [`paint_text_input_box`]
    /// derives `ix`/`budget` from a field's `control_start`/
    /// `control_width` and calls this directly afterward;
    /// [`crate::primitives::text_field::TextField`]'s own GUI painter
    /// calls it with its `text_rect`'s own origin/width instead, so the
    /// two never carry separate copies of the selection/caret math.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_text_run_with_caret(
        surface: &mut dyn PaintSurface,
        row_rect: Rect,
        ix: f32,
        budget: f32,
        value: &str,
        placeholder: &str,
        cursor: Option<usize>,
        selection_anchor: Option<usize>,
        field_fg: Color,
        dim_fg: Color,
        sel_bg: Color,
        accent_fg: Color,
        masked: bool,
        mask_char: char,
    ) {
        let masked_value: String;
        let shown: &str = if value.is_empty() {
            placeholder
        } else if masked {
            masked_value = value.chars().map(|_| mask_char).collect();
            &masked_value
        } else {
            value
        };
        let input_fg = if value.is_empty() { dim_fg } else { field_fg };
        let row_h = row_rect.height;

        let (drawn_len, shown_w, shown_h) = clip_run_to_width(surface, shown, budget);
        let shown = &shown[..drawn_len];

        let y = row_rect.y + (row_h - shown_h) / 2.0;

        let has_sel = !masked
            && matches!((cursor, selection_anchor), (Some(c), Some(a)) if c != a && !value.is_empty());
        if has_sel {
            let (c, a) = (cursor.unwrap(), selection_anchor.unwrap());
            let (lo, hi) = (c.min(a), c.max(a));
            let lo = snap_to_char_boundary(shown, lo);
            let hi = snap_to_char_boundary(shown, hi);
            let prefix = &shown[..lo];
            let sel_text = &shown[lo..hi];
            let suffix = &shown[hi..];
            let (pw, _) = surface.surface_measure_text(prefix);
            let (sw, _) = surface.surface_measure_text(sel_text);
            surface.surface_fill_rect(
                Rect::new(ix + pw, row_rect.y + 2.0, sw, row_h - 4.0),
                sel_bg,
            );
            surface.surface_draw_text_run(Rect::new(ix, y, pw, shown_h), prefix, input_fg);
            surface.surface_draw_text_run(Rect::new(ix + pw, y, sw, shown_h), sel_text, field_fg);
            surface.surface_draw_text_run(
                Rect::new(ix + pw + sw, y, shown_w - pw - sw, shown_h),
                suffix,
                input_fg,
            );
        } else {
            surface.surface_draw_text_run(Rect::new(ix, y, shown_w, shown_h), shown, input_fg);
        }

        if !masked {
            if let Some(cur) = cursor {
                if !value.is_empty() {
                    let prefix = &shown[..snap_to_char_boundary(shown, cur)];
                    let (pw, _) = surface.surface_measure_text(prefix);
                    let cx = ix + pw;
                    surface.surface_fill_rect(
                        Rect::new(cx, row_rect.y + 3.0, 1.5, row_h - 6.0),
                        accent_fg,
                    );
                }
            }
        } else if let Some(cur) = cursor {
            if !value.is_empty() {
                let char_pos = value[..snap_to_char_boundary(value, cur)].chars().count();
                let prefix: String = shown.chars().take(char_pos).collect();
                let (pw, _) = surface.surface_measure_text(&prefix);
                let cx = ix + pw;
                surface.surface_fill_rect(
                    Rect::new(cx, row_rect.y + 3.0, 1.5, row_h - 6.0),
                    accent_fg,
                );
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::backend::ImagePaintResult;
        use crate::event::Viewport;
        use crate::primitives::form::{ButtonRowItem, ControlWidth, FormField, ToggleGroupItem};
        use crate::primitives::layout_metrics::{form_field_measure, form_row_height, TextMeasure};
        use crate::types::{StyledSpan, WidgetId};
        use crate::{FormFieldMeasure, Image};

        /// Records every drawing verb `paint` issues, so a paint
        /// assertion can run on any host — no cairo, Core Graphics or
        /// Direct2D needed. The pixel backends' own probes
        /// (the macOS `BitmapSurface`, GTK `ImageSurface` and Win
        /// headless-target tests) still cover "the verb reached real pixels";
        /// this covers "the shared painter emits the right verb at all",
        /// on every leg of the quality gate rather than only the macOS
        /// one.
        #[derive(Default)]
        struct RecordingSurface {
            fills: Vec<(Rect, Color)>,
            /// `(rect, text, color)` for every `surface_draw_text_run` call — tests
            /// assert a focused row's label/value colour, not just its fill.
            text_runs: Vec<(Rect, String, Color)>,
            /// `(rect, color, stroke_width)` for every
            /// `surface_stroke_rect` call, so tests can assert the drawn
            /// checkbox / text-input-box borders.
            strokes: Vec<(Rect, Color, f32)>,
            /// `(rect, radius, color, stroke_width)` for every
            /// `surface_stroke_rounded_rect` call — a real `Button`'s
            /// border and focus ring, unlike the square `strokes` list
            /// above.
            rounded_strokes: Vec<(Rect, f32, Color, f32)>,
            /// Every rect passed to `surface_push_clip`, in push order —
            /// so a regression test can assert `paint` clips to the
            /// form's own bounds exactly once.
            clip_pushes: Vec<Rect>,
            /// Count of `surface_pop_clip` calls, so a test can assert
            /// every push is balanced.
            clip_pops: usize,
        }

        /// 6 units per character — same fixed-width stand-in the
        /// `layout_metrics` tests use, so item widths stay predictable.
        struct FixedMeasure;

        impl TextMeasure for FixedMeasure {
            fn width_of(&self, text: &str) -> f32 {
                text.chars().count() as f32 * 6.0
            }
        }

        impl PaintSurface for RecordingSurface {
            fn surface_begin_frame(&mut self, _viewport: Viewport) {}
            fn surface_end_frame(&mut self) {}
            fn surface_viewport(&self) -> Viewport {
                Viewport::new(320.0, 160.0, 1.0)
            }
            fn surface_line_height(&self) -> f32 {
                14.0
            }
            fn surface_char_width(&self) -> f32 {
                6.0
            }
            fn surface_measure_text(&self, text: &str) -> (f32, f32) {
                (FixedMeasure.width_of(text), 12.0)
            }
            fn surface_fill_rect(&mut self, rect: Rect, color: Color) {
                self.fills.push((rect, color));
            }
            /// A checked `Toggle` fills its checkbox with
            /// `surface_fill_rounded_rect`. Records into the same
            /// `fills` list as `surface_fill_rect` (radius dropped).
            fn surface_fill_rounded_rect(&mut self, rect: Rect, _radius: f32, color: Color) {
                self.fills.push((rect, color));
            }
            fn surface_stroke_rect(&mut self, rect: Rect, color: Color, stroke_width: f32) {
                self.strokes.push((rect, color, stroke_width));
            }
            fn surface_stroke_rounded_rect(
                &mut self,
                rect: Rect,
                radius: f32,
                color: Color,
                stroke_width: f32,
            ) {
                self.rounded_strokes
                    .push((rect, radius, color, stroke_width));
            }
            fn surface_draw_text_run(&mut self, rect: Rect, text: &str, color: Color) {
                self.text_runs.push((rect, text.to_string(), color));
            }
            fn surface_draw_line(
                &mut self,
                _from: crate::Point,
                _to: crate::Point,
                _color: Color,
                _stroke_width: f32,
            ) {
            }
            fn surface_push_clip(&mut self, rect: Rect) {
                self.clip_pushes.push(rect);
            }
            fn surface_pop_clip(&mut self) {
                self.clip_pops += 1;
            }
            fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
                ImagePaintResult::Unsupported
            }
        }

        /// Lay `form` out the way the widget contract's pixel layout
        /// does, paint it through the shared painter, and hand back the
        /// recorded fills alongside the layout.
        fn paint_recorded(form: &Form) -> (RecordingSurface, FormLayout) {
            let row_h = form_row_height(14.0);
            let flayout = form.layout(320.0, 160.0, |i| {
                form_field_measure(&form.fields[i], row_h, &FixedMeasure)
            });
            let mut surface = RecordingSurface::default();
            paint(
                form,
                &flayout,
                &mut surface,
                &Theme::default(),
                crate::Point::new(0.0, 0.0),
            );
            (surface, flayout)
        }

        fn one_field_form(id: &str, kind: FieldKind) -> Form {
            Form {
                id: WidgetId::new("form"),
                fields: vec![FormField {
                    id: WidgetId::new(id),
                    label: StyledText::default(),
                    kind,
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                }],
                focused_field: None,
                scroll_offset: 0,
                has_focus: false,
                label_position: Default::default(),
                label_align: Default::default(),
                label_width: None,
                control_width: Default::default(),
                min_control_width: None,
                spacing: Default::default(),
            }
        }

        /// The groove a `FieldKind::Slider` field paints must be exactly
        /// its single `item_bounds` entry — that rect is what
        /// the form's click routing maps a pointer x across, so
        /// a drift between the two would hand a user a value that
        /// doesn't match the fill under their cursor. Asserted for a
        /// *labeled* field, the form-wide `LabelPosition::Left` default:
        /// mapping across the whole row instead would put `min` under
        /// the label text.
        #[test]
        fn slider_track_fill_matches_the_item_bounds_click_routing_reads() {
            let mut field_with_label = one_field_form(
                "font-size",
                FieldKind::Slider {
                    value: 20.0,
                    min: 8.0,
                    max: 32.0,
                    step: 1.0,
                },
            );
            field_with_label.fields[0].label = StyledText::plain("Font size");

            let (surface, flayout) = paint_recorded(&field_with_label);
            let vf = &flayout.visible_fields[0];
            let (item_id, track) = vf.item_bounds.first().expect("Slider has one item");
            assert_eq!(
                *item_id,
                WidgetId::new("font-size"),
                "the item carries the field's own id, so a click on it resolves to the field"
            );
            assert!(
                track.x > vf.bounds.x,
                "a labeled slider's track must start past its label column"
            );

            let groove = surface
                .fills
                .iter()
                .find(|(r, c)| *c == Theme::default().muted_fg && r.height == 4.0)
                .map(|(r, _)| *r)
                .expect("the slider paints a 4px groove");
            assert_eq!(groove.x, track.x, "groove x must be the item rect's x");
            assert_eq!(
                groove.width, track.width,
                "groove width must be the item rect's width"
            );

            // The accent fill is the same fraction of that rect a click
            // at the pointer resolves to: value 20 of [8, 32] is exactly
            // half way.
            let fill = surface
                .fills
                .iter()
                .find(|(r, c)| *c == Theme::default().accent_fg && r.height == 4.0)
                .map(|(r, _)| *r)
                .expect("the slider paints an accent fill");
            assert_eq!(
                fill.width,
                track.width / 2.0,
                "a half-way value must fill half the track rect"
            );
        }

        /// A `Danger` spec on a `ButtonRowItem` paints through
        /// `button::native_surface_paint::paint` —
        /// `theme.button_danger_bg()`, not this arm's own plain
        /// hover-tinted row look `spec: None` items still get.
        #[test]
        fn button_row_danger_spec_fills_the_shared_button_danger_colour() {
            let mut spec = crate::primitives::button::ButtonSpec::new("Delete all");
            spec.variant = crate::primitives::button::ButtonVariant::Danger;
            let form = one_field_form(
                "actions",
                FieldKind::ButtonRow {
                    buttons: vec![ButtonRowItem {
                        spec: Some(spec),
                        id: WidgetId::new("delete-all"),
                        label: "Delete all".into(),
                        disabled: false,
                        icon: None,
                    }],
                },
            );
            let theme = Theme::default();
            let (surface, _) = paint_recorded(&form);

            assert!(
                surface
                    .fills
                    .iter()
                    .any(|(_, c)| *c == theme.button_danger_bg()),
                "a Danger spec must fill the shared Button's danger colour; \
                 fills were {:?}",
                surface.fills,
            );
            assert!(
                surface.text_runs.iter().any(|(_, t, _)| t == "Delete all"),
                "the button label must still be painted through the shared \
                 Button path; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// A standalone `FieldKind::Button` paints through the shared
        /// `button::native_surface_paint::paint` chrome — a filled box
        /// carrying its caption — instead of `<label>` bracket glyphs.
        /// The fill/border must also actually reach `Style::control_height`
        /// (`26px`) and `button_radius` (`2.0`), not just exist — the
        /// row this paints at (`form_row_height(14.0) == 22`) is shorter
        /// than that on its own, so `form_field_measure_inner`'s
        /// `FieldKind::Button` arm must floor the row to make room.
        #[test]
        fn button_field_paints_through_shared_button_chrome_not_bracket_glyphs() {
            let mut form = one_field_form("save", FieldKind::Button);
            form.fields[0].label = StyledText::plain("Save");
            let theme = Theme::default();
            let style = crate::style::Style::default();
            let (surface, _) = paint_recorded(&form);

            let fill = surface
                .fills
                .iter()
                .find(|(_, c)| *c == theme.surface_bg)
                .unwrap_or_else(|| {
                    panic!(
                        "a plain (Secondary-variant) Button must fill through \
                         the shared button chrome; fills were {:?}",
                        surface.fills,
                    )
                });
            assert!(
                fill.0.height >= style.control_height,
                "the button box must be at least `Style::control_height` \
                 ({}) tall, got {}",
                style.control_height,
                fill.0.height,
            );
            let border = surface
                .rounded_strokes
                .iter()
                .find(|(_, _, c, _)| *c == theme.border_fg)
                .unwrap_or_else(|| {
                    panic!(
                        "an unfocused, enabled Button must stroke a border; \
                         rounded strokes were {:?}",
                        surface.rounded_strokes,
                    )
                });
            assert_eq!(
                border.1, style.button_radius,
                "the button border must be stroked at `Style::button_radius`",
            );
            assert!(
                border.0.height >= style.control_height,
                "the button border's own box must also be at least \
                 `Style::control_height` ({}) tall, got {}",
                style.control_height,
                border.0.height,
            );
            assert!(
                surface.text_runs.iter().any(|(_, t, _)| t == "Save"),
                "the caption must still be painted; text runs were {:?}",
                surface.text_runs,
            );
            assert!(
                !surface
                    .text_runs
                    .iter()
                    .any(|(_, t, _)| t == "<" || t == ">"),
                "no `<`/`>` bracket glyphs: text runs were {:?}",
                surface.text_runs,
            );
        }

        /// `FieldKind::Dropdown` paints a stroked box around its chosen
        /// option and trailing chevron, instead of bare text next to a
        /// floating glyph with no box.
        #[test]
        fn dropdown_field_paints_a_boxed_chevron_field() {
            let mut form = one_field_form(
                "theme-choice",
                FieldKind::Dropdown {
                    options: vec![StyledText::plain("Dark"), StyledText::plain("Light")],
                    selected_idx: 0,
                },
            );
            form.fields[0].label = StyledText::plain("Theme");
            let theme = Theme::default();
            let (surface, _) = paint_recorded(&form);

            assert!(
                surface.strokes.iter().any(|(_, c, _)| *c == theme.muted_fg),
                "the dropdown's value must be boxed with a stroked \
                 rect; strokes were {:?}",
                surface.strokes,
            );
            assert!(
                surface.text_runs.iter().any(|(_, t, _)| t == "Dark"),
                "the chosen option must still be painted; text runs \
                 were {:?}",
                surface.text_runs,
            );
            assert!(
                surface
                    .text_runs
                    .iter()
                    .any(|(_, t, _)| t == crate::codicon::CHEVRON_DOWN.to_string().as_str()),
                "the codicon chevron must still be painted; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// `FieldKind::ComboBox` paints the same codicon `chevron-down`
        /// trailing glyph `FieldKind::Dropdown` does, not the plain `▾`
        /// `tui::form`'s own cell-grid renderer keeps.
        #[test]
        fn combo_box_field_paints_the_codicon_chevron() {
            let form = one_field_form(
                "language",
                FieldKind::ComboBox(crate::primitives::combo_box::ComboBox::new(
                    WidgetId::new("language-combo"),
                    vec!["rust-analyzer".into(), "pyright".into()],
                )),
            );
            let (surface, _) = paint_recorded(&form);

            assert!(
                surface
                    .text_runs
                    .iter()
                    .any(|(_, t, _)| t == crate::codicon::CHEVRON_DOWN.to_string().as_str()),
                "the codicon chevron must be painted; text runs were {:?}",
                surface.text_runs,
            );
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t == "\u{25BE}"),
                "the plain Unicode chevron must not leak through on a pixel \
                 backend; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// Two toggle rows at `row_h = 20.0` in a viewport only 23px
        /// tall: the second (last) row's layout-clamped height is 3px —
        /// far below `Toggle`'s own checkbox-size floor of 10px (see
        /// the `box_size` clamp in `paint`'s `FieldKind::Toggle` arm).
        /// Without a pixel clip, that floor pushes the checkbox's fill
        /// rect below the row *and* past the form's own bottom edge —
        /// the exact "last row paints under the status bar" shape.
        fn two_toggle_form_overflowing_its_viewport() -> (Form, f32) {
            let row_h = 20.0_f32;
            let viewport_height = row_h + 3.0;
            let form = Form {
                id: WidgetId::new("settings"),
                fields: vec![
                    FormField {
                        id: WidgetId::new("toggle-0"),
                        label: StyledText::plain("Setting 1"),
                        kind: FieldKind::Toggle { value: false },
                        hint: StyledText::default(),
                        disabled: false,
                        validation: None,
                        label_position: None,
                        label_align: None,
                        label_width: None,
                        tab_index: None,
                        control_width: None,
                        min_control_width: None,
                        row_align: None,
                    },
                    FormField {
                        id: WidgetId::new("toggle-1"),
                        label: StyledText::plain("Setting 2"),
                        kind: FieldKind::Toggle { value: true },
                        hint: StyledText::default(),
                        disabled: false,
                        validation: None,
                        label_position: None,
                        label_align: None,
                        label_width: None,
                        tab_index: None,
                        control_width: None,
                        min_control_width: None,
                        row_align: None,
                    },
                ],
                focused_field: None,
                scroll_offset: 0,
                has_focus: false,
                label_position: Default::default(),
                label_align: Default::default(),
                label_width: None,
                control_width: Default::default(),
                min_control_width: None,
                spacing: Default::default(),
            };
            (form, viewport_height)
        }

        /// Regression: `paint` must clip to the form's own bounds on
        /// every backend, so a row whose content overflows a
        /// layout-clamped height (the `Toggle` checkbox floor above)
        /// never bleeds past the form into whatever a host paints below
        /// it (a status bar, another section).
        #[test]
        fn paint_clips_to_the_forms_own_bounds_when_scrolled() {
            let (form, viewport_height) = two_toggle_form_overflowing_its_viewport();
            let row_h = 20.0_f32;
            let flayout = form.layout(320.0, viewport_height, |_| FormFieldMeasure::new(row_h));
            let mut surface = RecordingSurface::default();
            paint(
                &form,
                &flayout,
                &mut surface,
                &Theme::default(),
                crate::Point::new(0.0, 0.0),
            );

            let form_rect = Rect::new(0.0, 0.0, 320.0, viewport_height);
            assert_eq!(
                surface.clip_pushes,
                vec![form_rect],
                "paint must push exactly one clip, at the form's own bounds"
            );
            assert_eq!(
                surface.clip_pops, 1,
                "every surface_push_clip must be balanced by surface_pop_clip"
            );

            // Prove the clip is load-bearing, not vacuous: the second
            // toggle's checked checkbox fill (`surface_fill_rounded_rect`,
            // recorded into the same `fills` list) geometrically
            // overflows past the form's clipped bottom edge — exactly
            // what a backend's `surface_push_clip` must cut off.
            let bottom = form_rect.y + form_rect.height;
            let overflowing = surface
                .fills
                .iter()
                .any(|(rect, _)| rect.y + rect.height > bottom);
            assert!(
                overflowing,
                "expected the last row's checkbox fill to extend past the \
                 form's clipped bottom edge ({bottom}) — otherwise this \
                 test doesn't exercise the bleed the clip guards against"
            );
        }

        /// The pill a selected item paints: full item width, inset 2 at
        /// top and bottom.
        fn expected_pill(item: &Rect) -> Rect {
            Rect::new(item.x, item.y + 2.0, item.width, item.height - 4.0)
        }

        /// [`left_control_column_start`] has to report the exact x the
        /// painter starts a control at, for every `Left`-labelled field
        /// in the form — it's the seam a backend's pixel probe uses to
        /// say "this field painted something past its label column", so
        /// a drift between the two would make that probe silently check
        /// the wrong band.
        ///
        /// `ColorPicker` is the probe kind: its swatch is a fixed
        /// 12x12 fill in the picker's own colour, so the fill is
        /// unambiguous in the recording and its `x` is the control
        /// column's start with no width-resolution arithmetic in
        /// between. Two fields with different label lengths pin that
        /// both share one column (the wider label's) rather than each
        /// sitting after its own label.
        #[test]
        fn left_control_column_start_matches_the_painted_control_x() {
            let swatch_a = Color::rgb(0x11, 0x22, 0x33);
            let swatch_b = Color::rgb(0x44, 0x55, 0x66);
            let color_field = |id: &str, label: &str, value: Color| FormField {
                id: WidgetId::new(id),
                label: StyledText::plain(label),
                kind: FieldKind::ColorPicker { value },
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            };
            let form = Form {
                id: WidgetId::new("control-column"),
                fields: vec![
                    color_field("accent", "A much longer label", swatch_a),
                    color_field("border", "Hi", swatch_b),
                ],
                focused_field: None,
                scroll_offset: 0,
                has_focus: false,
                label_position: Default::default(),
                label_align: Default::default(),
                label_width: None,
                control_width: Default::default(),
                min_control_width: None,
                spacing: Default::default(),
            };

            let (surface, flayout) = paint_recorded(&form);
            let probe = RecordingSurface::default();

            let mut starts = Vec::new();
            for vf in &flayout.visible_fields {
                let field = &form.fields[vf.field_idx];
                let expected = left_control_column_start(&form, field, vf.bounds, &probe);
                let swatch = surface
                    .fills
                    .iter()
                    .find(|(r, c)| {
                        *c == *match field.kind {
                            FieldKind::ColorPicker { ref value } => value,
                            _ => unreachable!("every field here is a ColorPicker"),
                        } && r.width == 12.0
                            && r.height == 12.0
                    })
                    .map(|(r, _)| *r)
                    .unwrap_or_else(|| {
                        panic!("field {:?} painted no 12x12 colour swatch", field.id)
                    });
                assert_eq!(
                    swatch.x, expected,
                    "field {:?}: painter started its control at x={}, but \
                     left_control_column_start reports x={expected}",
                    field.id, swatch.x,
                );
                starts.push(swatch.x);
            }

            assert_eq!(starts.len(), 2, "both fields must be visible");
            assert_eq!(
                starts[0], starts[1],
                "a short-labelled field must start its control at the same \
                 shared column as the long-labelled one, not right after its \
                 own label",
            );
        }

        /// [`FormLayout::toolbar_field_rect`] is the formula every
        /// embedded-`Toolbar` rasteriser (the widget contract's layout, the
        /// `MultiSectionView` form bodies)
        /// calls to find where to paint its toolbar strip. It has to
        /// report the exact `x` [`Form::layout`] already widened this
        /// same field's own `VisibleFormField::item_bounds` to — a drift
        /// between the two is paint↔hit-test divergence: a click lands on
        /// an `item_bounds` rect the painter never drew a button under.
        ///
        /// Runs on every feature config this module compiles for
        /// (`gtk`, `win`, `macos`), unlike the pixel-backend-specific
        /// form paint tests each of those backends carries, so a Linux
        /// `--features gtk,tui` CI job exercises this without a real
        /// macOS host.
        ///
        /// A short-labelled `Toolbar` field sharing a form with a much
        /// longer-labelled `TextInput` pins both: the `Toolbar`'s own
        /// `items_start_x` (and so its `item_bounds`) widens to the
        /// shared column, not just its own short label, and
        /// `toolbar_field_rect` reports that exact same `x`.
        #[test]
        fn toolbar_field_rect_matches_the_shared_item_bounds_start() {
            use crate::primitives::toolbar::{Toolbar, ToolbarButton};

            let toolbar_field = FormField {
                id: WidgetId::new("toolbar"),
                label: StyledText::plain("Go"),
                kind: FieldKind::Toolbar(Toolbar {
                    id: WidgetId::new("tb"),
                    buttons: vec![ToolbarButton::Separator],
                    bg: None,
                    focused_index: None,
                    ..Default::default()
                }),
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            };
            let long_labelled_field = FormField {
                id: WidgetId::new("name"),
                label: StyledText::plain("A much longer label"),
                kind: FieldKind::TextInput {
                    value: String::new(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            };
            let form = Form {
                id: WidgetId::new("toolbar-rect"),
                fields: vec![toolbar_field, long_labelled_field],
                focused_field: None,
                scroll_offset: 0,
                has_focus: false,
                label_position: Default::default(),
                label_align: Default::default(),
                label_width: None,
                control_width: Default::default(),
                min_control_width: None,
                spacing: Default::default(),
            };

            let (_, flayout) = paint_recorded(&form);
            let toolbar_vf = &flayout.visible_fields[0];
            let (item_id, item_rect) = toolbar_vf
                .item_bounds
                .first()
                .expect("Toolbar has one item (a Separator still measures a width)");
            assert_eq!(*item_id, WidgetId::new("toolbar"));

            // Same inputs a `draw_form`/`draw_form_body` call site has in
            // hand: the row's own absolute bounds (origin at (0, 0) here,
            // matching `paint_recorded`'s own origin) and the field's own
            // measured label width (`FixedMeasure`'s 6.0/char * 2 chars).
            let row_x = toolbar_vf.bounds.x as f64;
            let row_w = toolbar_vf.bounds.width as f64;
            let (toolbar_x, toolbar_w) = flayout.toolbar_field_rect(row_x, row_w, 12.0, false);

            assert_eq!(
                toolbar_x, item_rect.x as f64,
                "toolbar_field_rect's x must match the item_bounds x \
                 Form::layout already widened this field's own control to, \
                 or a backend painting from toolbar_field_rect draws at a \
                 different x than hit-testing uses",
            );
            assert!(toolbar_w > 0.0, "toolbar strip must have positive width");
        }

        /// [`FormLayout::left_label_width`] honours a `Form::label_width`
        /// override the same way [`left_label_column_width`] does at
        /// paint time — [`Form::resolved_label_width`] counts toward the
        /// max instead of each field's raw measured label — so an
        /// item-bearing field's widened `items_start_x` lines up with an
        /// explicitly pinned label column too, not just the widest
        /// measured label among the form's fields.
        #[test]
        fn left_label_width_honours_a_label_width_override() {
            use crate::primitives::toolbar::{Toolbar, ToolbarButton};

            let toolbar_field = FormField {
                id: WidgetId::new("toolbar"),
                label: StyledText::plain("Go"), // 2 chars * 6.0 = 12.0 measured
                kind: FieldKind::Toolbar(Toolbar {
                    id: WidgetId::new("tb"),
                    buttons: vec![ToolbarButton::Separator],
                    bg: None,
                    focused_index: None,
                    ..Default::default()
                }),
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            };
            let form = Form {
                id: WidgetId::new("toolbar-override"),
                fields: vec![toolbar_field],
                focused_field: None,
                scroll_offset: 0,
                has_focus: false,
                label_position: Default::default(),
                label_align: Default::default(),
                // Wider than the field's own measured 12.0 label — every
                // `Left`-resolved field (item-bearing or not) must widen
                // to this pinned column, not stop at its own label.
                label_width: Some(200.0),
                control_width: Default::default(),
                min_control_width: None,
                spacing: Default::default(),
            };

            let (_, flayout) = paint_recorded(&form);
            assert_eq!(
                flayout.left_label_width, 200.0,
                "the shared column must report the pinned override, not the \
                 field's own narrower measured label",
            );
            let item_rect = flayout.visible_fields[0]
                .item_bounds
                .first()
                .expect("Toolbar has one item")
                .1;
            assert_eq!(
                item_rect.x,
                6.0 + 200.0 + 12.0,
                "the toolbar's own items_start_x must widen to the pinned \
                 override column, not its own 12.0-wide measured label",
            );
        }

        fn text_input_field(
            id: &str,
            value: &str,
            control_width: Option<ControlWidth>,
        ) -> FormField {
            FormField {
                id: WidgetId::new(id),
                label: StyledText::plain("Name"),
                kind: FieldKind::TextInput {
                    value: value.to_string(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width,
                min_control_width: None,
                row_align: None,
            }
        }

        fn form_with_one_field(field: FormField) -> Form {
            Form {
                id: WidgetId::new("form"),
                fields: vec![field],
                focused_field: None,
                scroll_offset: 0,
                has_focus: false,
                label_position: Default::default(),
                label_align: Default::default(),
                label_width: None,
                control_width: Default::default(),
                min_control_width: None,
                spacing: Default::default(),
            }
        }

        /// `ControlWidth::Fixed(20.0)` must stroke an exact 20px box,
        /// starting at the field's shared control column — the "exact
        /// width regardless of content" promise `ControlWidth::Fixed`'s
        /// own doc makes.
        #[test]
        fn fixed_control_width_strokes_the_box_at_its_configured_width() {
            let field = text_input_field("name", "hi", Some(ControlWidth::Fixed(20.0)));
            let form = form_with_one_field(field);

            let (surface, flayout) = paint_recorded(&form);
            let vf = &flayout.visible_fields[0];
            let probe = RecordingSurface::default();
            let expected_start =
                left_control_column_start(&form, &form.fields[0], vf.bounds, &probe);

            let stroke = surface
                .strokes
                .first()
                .expect("TextInput paints a stroked box");
            assert_eq!(
                stroke.0.x, expected_start,
                "box starts at the control column"
            );
            assert_eq!(
                stroke.0.width, 20.0,
                "Fixed(20.0) should stroke an exact 20px box, not {}",
                stroke.0.width
            );
        }

        /// `ControlWidth::Content`'s stroked box must be wide enough to
        /// hold the full value run inside it: the caller folds
        /// `TEXT_BOX_PADDING * 2.0` into the content width it resolves,
        /// so the box always has room for the run drawn at `ix +
        /// TEXT_BOX_PADDING` — the box's right edge never cuts through
        /// the value.
        #[test]
        fn content_control_width_box_fits_the_full_value_run() {
            let field = text_input_field("name", "a longer value", Some(ControlWidth::Content));
            let form = form_with_one_field(field);

            let (surface, _flayout) = paint_recorded(&form);

            let stroke = surface
                .strokes
                .first()
                .expect("TextInput paints a stroked box");
            let box_right = stroke.0.x + stroke.0.width;

            let run = surface
                .text_runs
                .iter()
                .find(|(_, text, _)| text == "a longer value")
                .expect("the value is drawn as a text run");
            let run_right = run.0.x + run.0.width;

            assert!(
                run_right <= box_right,
                "value run (right edge {run_right}) must fit inside the stroked \
                 box (right edge {box_right}), not spill past it"
            );
        }

        /// `ControlWidth::ContentEnd` keeps `Content`'s box width but ends
        /// the box at the same right edge a `Fill` box reaches.
        #[test]
        fn content_end_control_width_box_ends_at_the_fill_edge() {
            let content = text_input_field("name", "value", Some(ControlWidth::Content));
            let (content_surface, _) = paint_recorded(&form_with_one_field(content));
            let content_box = content_surface.strokes.first().expect("stroked box").0;

            let fill = text_input_field("name", "value", Some(ControlWidth::Fill));
            let (fill_surface, _) = paint_recorded(&form_with_one_field(fill));
            let fill_box = fill_surface.strokes.first().expect("stroked box").0;

            let end = text_input_field("name", "value", Some(ControlWidth::ContentEnd));
            let (end_surface, _) = paint_recorded(&form_with_one_field(end));
            let end_box = end_surface.strokes.first().expect("stroked box").0;

            assert_eq!(end_box.width, content_box.width);
            assert_eq!(end_box.x + end_box.width, fill_box.x + fill_box.width);
            assert!(end_box.x > content_box.x);
            let run = end_surface
                .text_runs
                .iter()
                .find(|(_, text, _)| text == "value")
                .expect("the value is drawn as a text run");
            assert!(run.0.x > end_box.x && run.0.x + run.0.width <= end_box.x + end_box.width);
        }

        /// A `ControlWidth::Fixed` column narrower than its value must
        /// clip the drawn run at the box's inner edge rather than let it
        /// spill past the stroked border — the pixel backends'
        /// `surface_draw_text_run` ignores the rect's width, so the
        /// painter has to shorten the string itself.
        #[test]
        fn fixed_control_width_narrower_than_its_value_clips_the_run() {
            // `FixedMeasure` is 6 units per character, so a 32-unit box
            // leaves `32 - 2 * TEXT_BOX_PADDING = 16` units of text —
            // room for two characters, not six.
            let field = text_input_field("name", "abcdef", Some(ControlWidth::Fixed(32.0)));
            let form = form_with_one_field(field);

            let (surface, _flayout) = paint_recorded(&form);

            let stroke = surface
                .strokes
                .first()
                .expect("TextInput paints a stroked box");
            let box_right = stroke.0.x + stroke.0.width;

            let run = surface
                .text_runs
                .iter()
                .find(|(_, text, _)| text.starts_with('a'))
                .expect("the value is drawn as a text run");
            assert_eq!(
                run.1, "ab",
                "the value should be clipped to what the box can hold"
            );
            assert!(
                run.0.x + run.0.width <= box_right,
                "clipped run (right edge {}) must stay inside the stroked box \
                 (right edge {box_right})",
                run.0.x + run.0.width,
            );
        }

        /// `min_control_width` floors the resolved column, so a `Fixed`
        /// column too narrow for its value stops clipping once the floor
        /// is wide enough to hold it.
        #[test]
        fn min_control_width_floors_a_narrow_fixed_column_back_to_the_full_value() {
            let mut field = text_input_field("name", "abcdef", Some(ControlWidth::Fixed(32.0)));
            // 6 characters * 6 units + 2 * TEXT_BOX_PADDING.
            field.min_control_width = Some(52.0);
            let form = form_with_one_field(field);

            let (surface, _flayout) = paint_recorded(&form);

            assert!(
                surface
                    .text_runs
                    .iter()
                    .any(|(_, text, _)| text == "abcdef"),
                "min_control_width should widen the box enough to draw the whole \
                 value; runs were {:?}",
                surface.text_runs,
            );
        }

        /// The shared painter must paint an on-toggle background, matching
        #[test]
        fn toggle_group_fills_selected_bg_behind_on_items_only() {
            let form = one_field_form(
                "flags",
                FieldKind::ToggleGroup {
                    toggles: vec![
                        ToggleGroupItem {
                            id: WidgetId::new("case"),
                            label: "Aa".into(),
                            value: false,
                        },
                        ToggleGroupItem {
                            id: WidgetId::new("regex"),
                            label: ".*".into(),
                            value: true,
                        },
                    ],
                },
            );
            let (surface, flayout) = paint_recorded(&form);
            let theme = Theme::default();
            let items = &flayout.visible_fields[0].item_bounds;
            let on = &items
                .iter()
                .find(|(id, _)| id == &WidgetId::new("regex"))
                .expect("on toggle laid out")
                .1;
            let off = &items
                .iter()
                .find(|(id, _)| id == &WidgetId::new("case"))
                .expect("off toggle laid out")
                .1;

            assert!(
                surface
                    .fills
                    .contains(&(expected_pill(on), theme.selected_bg)),
                "on toggle should fill selected_bg inset 2 vertically; fills were {:?}",
                surface.fills,
            );
            assert!(
                !surface
                    .fills
                    .iter()
                    .any(|(r, c)| r.x == off.x && *c == theme.selected_bg),
                "off toggle must not paint a selected_bg pill; fills were {:?}",
                surface.fills,
            );
        }

        /// The selected segment must fill `selected_bg` as a pill, not `hover_bg`
        #[test]
        fn segmented_control_fills_selected_bg_behind_the_selected_segment_only() {
            let form = one_field_form(
                "scope",
                FieldKind::SegmentedControl {
                    options: vec!["File".into(), "Folder".into(), "Project".into()],
                    selected_idx: 1,
                },
            );
            let (surface, flayout) = paint_recorded(&form);
            let theme = Theme::default();
            let items = &flayout.visible_fields[0].item_bounds;
            assert_eq!(items.len(), 3, "three segments should be laid out");

            assert!(
                surface
                    .fills
                    .contains(&(expected_pill(&items[1].1), theme.selected_bg)),
                "selected segment should fill selected_bg inset 2 vertically; \
                 fills were {:?}",
                surface.fills,
            );
            for idx in [0usize, 2] {
                let seg = &items[idx].1;
                assert!(
                    !surface
                        .fills
                        .iter()
                        .any(|(r, c)| r.x == seg.x && *c == theme.selected_bg),
                    "unselected segment {idx} must not paint a selected_bg pill; \
                     fills were {:?}",
                    surface.fills,
                );
            }
            assert!(
                !surface.fills.iter().any(|(_, c)| *c == theme.hover_bg),
                "no segment should paint hover_bg — nothing is hovered; \
                 fills were {:?}",
                surface.fills,
            );
        }

        /// A focused row painted its label in
        /// `theme.foreground` — no guaranteed contrast against
        /// `selected_bg` (both near-black on mid-blue under
        /// `vscode-light`) — while `Tree`'s equivalent focused row
        /// already used `theme.header_fg`. Also covers the `ReadOnly`
        /// field kind, whose value was unconditionally painted in
        /// `theme.muted_fg` regardless of focus — the second half of
        /// the issue's "value is unreadable" report.
        #[test]
        fn focused_row_paints_label_and_value_in_header_fg_not_foreground_or_muted_fg() {
            let mut form = one_field_form(
                "note",
                FieldKind::ReadOnly {
                    value: StyledText::plain("hello"),
                },
            );
            form.fields[0].label = StyledText::plain("Note");
            form.focused_field = Some(WidgetId::new("note"));
            form.has_focus = true;

            let (surface, _flayout) = paint_recorded(&form);
            let theme = Theme::default();

            let (_, _, label_fg) = surface
                .text_runs
                .iter()
                .find(|(_, text, _)| text == "Note")
                .expect("label text run recorded");
            assert_eq!(
                *label_fg, theme.header_fg,
                "focused row's label must use theme.header_fg (Tree's \
                 on-selection convention), not theme.foreground; text runs \
                 were {:?}",
                surface.text_runs,
            );

            let (_, _, value_fg) = surface
                .text_runs
                .iter()
                .find(|(_, text, _)| text == "hello")
                .expect("value text run recorded");
            assert_eq!(
                *value_fg, theme.header_fg,
                "a focused ReadOnly row's value must track the row's \
                 on-selection foreground, not an unconditional \
                 theme.muted_fg; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// A `Toggle` paints as a drawn checkbox (a stroked box when
        /// off, a filled rounded box when on) — never the `[x]` /
        /// `[ ]` text glyph the TUI painter still uses.
        #[test]
        fn toggle_paints_drawn_checkbox_not_bracket_glyph() {
            let off = one_field_form("flag", FieldKind::Toggle { value: false });
            let (surface, _) = paint_recorded(&off);
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t.contains('[')),
                "an unchecked toggle must not paint a bracket glyph; \
                 text runs were {:?}",
                surface.text_runs,
            );
            assert_eq!(
                surface.strokes.len(),
                1,
                "an unchecked toggle strokes exactly one box; strokes \
                 were {:?}",
                surface.strokes,
            );

            let on = one_field_form("flag", FieldKind::Toggle { value: true });
            let (surface, _) = paint_recorded(&on);
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t.contains('[')),
                "a checked toggle must not paint a bracket glyph either; \
                 text runs were {:?}",
                surface.text_runs,
            );
            let theme = Theme::default();
            assert!(
                surface.fills.iter().any(|(_, c)| *c == theme.accent_fg),
                "a checked toggle fills its box with accent_fg; fills \
                 were {:?}",
                surface.fills,
            );
        }

        /// `TextInput` paints a stroked box around the value, not
        /// literal `[`/`]` text glyphs.
        #[test]
        fn text_input_paints_stroked_box_not_bracket_glyphs() {
            let form = one_field_form(
                "name",
                FieldKind::TextInput {
                    value: "hello".into(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
            );
            let (surface, _) = paint_recorded(&form);
            assert!(
                !surface
                    .text_runs
                    .iter()
                    .any(|(_, t, _)| t == "[" || t == "]"),
                "no bracket glyph should be painted around the value; \
                 text runs were {:?}",
                surface.text_runs,
            );
            assert!(
                surface.text_runs.iter().any(|(_, t, _)| t == "hello"),
                "the value itself must still be painted; text runs \
                 were {:?}",
                surface.text_runs,
            );
            assert_eq!(
                surface.strokes.len(),
                1,
                "exactly one stroked box should bound the input; strokes \
                 were {:?}",
                surface.strokes,
            );
        }

        /// A single-line `TextInput`/`PasswordInput`'s stroked box must
        /// actually reach `Style::control_height` (`26px`), not just
        /// exist — the row this paints at (`form_row_height(14.0) == 20`)
        /// is shorter than that on its own, so `layout_metrics::
        /// form_field_measure_inner`'s `TextInput`/`PasswordInput` arm
        /// must floor the row to make room, the same pattern
        /// `FieldKind::Button`'s own floor arm uses.
        #[test]
        fn text_input_and_password_input_box_reach_control_height() {
            let style = crate::style::Style::default();

            for kind in [
                FieldKind::TextInput {
                    value: "hello".into(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
                FieldKind::PasswordInput {
                    value: "hunter2".into(),
                    placeholder: String::new(),
                    cursor: None,
                    mask_char: '•',
                },
            ] {
                let form = one_field_form("name", kind);
                let (surface, _) = paint_recorded(&form);

                assert_eq!(
                    surface.strokes.len(),
                    1,
                    "exactly one stroked box should bound the input; \
                     strokes were {:?}",
                    surface.strokes,
                );
                let (box_rect, _, _) = surface.strokes[0];
                assert!(
                    box_rect.height >= style.control_height,
                    "the input box must be at least `Style::control_height` \
                     ({}) tall, got {}",
                    style.control_height,
                    box_rect.height,
                );
            }
        }

        /// A field's validation message must not overlap its label —
        /// regression for the bug where both were painted vertically
        /// centred in the same row.
        #[test]
        fn validation_message_does_not_overlap_label() {
            let mut form = one_field_form(
                "name",
                FieldKind::TextInput {
                    value: String::new(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
            );
            form.fields[0].label = StyledText::plain("Name");
            form.fields[0].validation = Some(ValidationState::Error("Required".to_string()));

            let row_h = form_row_height(14.0);
            let measure = form_field_measure(&form.fields[0], row_h, &FixedMeasure);
            let flayout = form.layout(320.0, 160.0, |_| measure.clone());
            let mut surface = RecordingSurface::default();
            paint(
                &form,
                &flayout,
                &mut surface,
                &Theme::default(),
                crate::Point::new(0.0, 0.0),
            );

            let (label_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label text run recorded");
            let (msg_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Required")
                .expect("validation message text run recorded");

            let label_bottom = label_rect.y + label_rect.height;
            assert!(
                label_bottom <= msg_rect.y + 0.01,
                "validation message (y={}) must start at or below the \
                 label's bottom edge (y={}); label was {:?}, message was {:?}",
                msg_rect.y,
                label_bottom,
                label_rect,
                msg_rect,
            );
        }

        /// The validation-message strip is painted with the severity's
        /// `Theme::danger_bg`/`warning_bg` tint, and only under the
        /// control column (not the label column) — so a later refactor
        /// can't silently drop the fill or widen it back under the
        /// label.
        #[test]
        fn validation_strip_fills_danger_bg_under_the_control_only() {
            let mut form = one_field_form(
                "name",
                FieldKind::TextInput {
                    value: String::new(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
            );
            form.fields[0].label = StyledText::plain("Name");
            form.fields[0].validation = Some(ValidationState::Error("Required".to_string()));

            let row_h = form_row_height(14.0);
            let measure = form_field_measure(&form.fields[0], row_h, &FixedMeasure);
            let flayout = form.layout(320.0, 160.0, |_| measure.clone());
            let mut surface = RecordingSurface::default();
            let theme = Theme::default();
            paint(
                &form,
                &flayout,
                &mut surface,
                &theme,
                crate::Point::new(0.0, 0.0),
            );

            let (label_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label text run recorded");
            let (msg_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Required")
                .expect("validation message text run recorded");

            let strip_fill = surface
                .fills
                .iter()
                .find(|(r, c)| *c == theme.danger_bg() && (r.y - msg_rect.y).abs() < r.height)
                .unwrap_or_else(|| {
                    panic!(
                        "expected a danger_bg fill behind the validation \
                         message; fills were {:?}",
                        surface.fills,
                    )
                });
            assert!(
                strip_fill.0.x >= label_rect.x + label_rect.width,
                "the validation strip (x={}) must start at or after the \
                 label's right edge (x={}), not span under the label \
                 column too; label was {:?}",
                strip_fill.0.x,
                label_rect.x + label_rect.width,
                label_rect,
            );
        }

        /// A required-field marker span (as [`crate::validation::mark_required`]
        /// appends to `label.spans`) paints as its own text run, in its own
        /// colour, laid out right after the label's own span — not merged
        /// into one plain-coloured string, and not overlapping the label or
        /// a validation message painted below.
        #[test]
        fn required_marker_span_paints_separately_from_label() {
            let mut form = one_field_form(
                "name",
                FieldKind::TextInput {
                    value: String::new(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
            );
            form.fields[0].label = StyledText {
                spans: vec![
                    StyledSpan::plain("Name"),
                    StyledSpan::with_fg(" *", Color::rgb(220, 80, 80)),
                ],
            };
            form.fields[0].validation = Some(ValidationState::Error("Required".to_string()));

            let row_h = form_row_height(14.0);
            let measure = form_field_measure(&form.fields[0], row_h, &FixedMeasure);
            let flayout = form.layout(320.0, 160.0, |_| measure.clone());
            let mut surface = RecordingSurface::default();
            paint(
                &form,
                &flayout,
                &mut surface,
                &Theme::default(),
                crate::Point::new(0.0, 0.0),
            );

            let (label_rect, _, label_color) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label text run recorded");
            let (marker_rect, _, marker_color) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == " *")
                .expect("marker text run recorded as its own text run");

            assert_eq!(
                *marker_color,
                Color::rgb(220, 80, 80),
                "marker keeps its own colour rather than the label's colour",
            );
            assert_ne!(
                marker_color, label_color,
                "marker colour must differ from the plain label colour",
            );
            assert!(
                marker_rect.x >= label_rect.x + label_rect.width - 0.01,
                "marker (x={}) must start at or after the label's right \
                 edge (x={}), never overlapping the label text",
                marker_rect.x,
                label_rect.x + label_rect.width,
            );

            let (msg_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Required")
                .expect("validation message text run recorded");
            let marker_bottom = marker_rect.y + marker_rect.height;
            assert!(
                marker_bottom <= msg_rect.y + 0.01,
                "validation message (y={}) must start at or below the \
                 marker's bottom edge (y={}); marker was {:?}, message was {:?}",
                msg_rect.y,
                marker_bottom,
                marker_rect,
                msg_rect,
            );
        }

        /// A field with no required marker renders its label as a single
        /// plain span — no stray `*` text run — confirming the per-span
        /// draw loop is a no-op generalisation for the common case.
        #[test]
        fn non_required_field_paints_no_marker() {
            let mut form = one_field_form(
                "name",
                FieldKind::TextInput {
                    value: String::new(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
            );
            form.fields[0].label = StyledText::plain("Name");

            let (surface, _) = paint_recorded(&form);
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t.contains('*')),
                "no marker text run should be painted for a field with a \
                 single plain label span; text runs were {:?}",
                surface.text_runs,
            );
        }

        // The pill's inset math (degenerate-row fallback, the normal
        // inset-by-2 case, the exact-boundary case) and the
        // widget-state → "does this item get filled at all" decision
        // both live in `paint_geometry` now and have their own
        // tests there (`form_selection_pill_*`, `selected_item_fill_*`)
        // — deliberately not duplicated here. What this module's tests
        // above still own is the one thing `paint_geometry`'s pure-math
        // tests can't see: that `paint()` actually wires `Form` state
        // through to `selected_item_fill` and issues the resulting fill
        // via `PaintSurface`, exercised through `RecordingSurface`.

        /// Builds a single text-input form and paints it, so each
        /// `label_position`/`label_align`/`label_width` test only has to
        /// state the override and read back where "Name" and the value
        /// text landed.
        fn labeled_text_field_form(
            label_position: Option<LabelPosition>,
            label_align: Option<LabelAlign>,
            label_width: Option<f32>,
        ) -> Form {
            let mut form = one_field_form(
                "name",
                FieldKind::TextInput {
                    value: "val".into(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
            );
            form.fields[0].label = StyledText::plain("Name");
            form.fields[0].label_position = label_position;
            form.fields[0].label_align = label_align;
            form.fields[0].label_width = label_width;
            form
        }

        /// A regression guard: an all-defaults form (no field ever sets
        /// `label_position`/`label_align`/`label_width`) must paint
        /// byte-for-byte identically before and after this module honours
        /// those fields — existing consumers that never set them see no
        /// change at all.
        #[test]
        fn default_label_position_paints_unchanged() {
            let form = labeled_text_field_form(None, None, None);
            let (surface, _) = paint_recorded(&form);

            let (label_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label text run recorded");
            // Today's default: label flush-left at `row.x + 6`, vertically
            // centred in the row.
            assert_eq!(label_rect.x, 6.0);

            let (value_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "val")
                .expect("value text run recorded");
            // The value sits to the right of the label with no gap beyond
            // the label's own measured width — unchanged from before
            // `label_position` existed.
            assert!(value_rect.x > label_rect.x + label_rect.width);
        }

        #[test]
        fn label_position_hidden_suppresses_label_and_widens_field() {
            let with_label = labeled_text_field_form(None, None, None);
            let (surface_label, _) = paint_recorded(&with_label);
            let (shown_label_rect, _, _) = surface_label
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label painted by default");

            let hidden = labeled_text_field_form(Some(LabelPosition::Hidden), None, None);
            let (surface_hidden, _) = paint_recorded(&hidden);
            assert!(
                !surface_hidden.text_runs.iter().any(|(_, t, _)| t == "Name"),
                "Hidden must suppress the label text run entirely; runs were {:?}",
                surface_hidden.text_runs,
            );

            let (hidden_value_rect, _, _) = surface_hidden
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "val")
                .expect("value still painted");
            let (shown_value_rect, _, _) = surface_label
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "val")
                .expect("value still painted");
            assert!(
                hidden_value_rect.x < shown_value_rect.x,
                "with the label hidden the field should start further \
                 left (no label column reserved); hidden value was at \
                 x={}, labeled value was at x={}, label rect was {:?}",
                hidden_value_rect.x,
                shown_value_rect.x,
                shown_label_rect,
            );
        }

        #[test]
        fn label_position_top_places_label_above_the_field_row() {
            let form = labeled_text_field_form(Some(LabelPosition::Top), None, None);
            // `Top` stacks the label above the value within the row
            // height it's given — `Form::layout` doesn't grow rows for it
            // (out of this painter's scope), so the test supplies a row
            // tall enough for both the label's line and a full
            // `control_height` box, the way a real backend's two-line
            // `measure_field` for a `Top`-labelled field would. Below
            // that, `TextInput`/`PasswordInput` falls back to `Left`
            // instead (see `text_input_top_label_fallback_box_reaches_
            // control_height`).
            let row_h = 64.0;
            let measure = form_field_measure(&form.fields[0], row_h, &FixedMeasure);
            let flayout = form.layout(320.0, 160.0, |_| measure.clone());
            let mut surface = RecordingSurface::default();
            paint(
                &form,
                &flayout,
                &mut surface,
                &Theme::default(),
                crate::Point::new(0.0, 0.0),
            );

            let (label_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label text run recorded");
            let (value_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "val")
                .expect("value text run recorded");

            assert!(
                label_rect.y + label_rect.height <= value_rect.y + 0.01,
                "Top must place the label's bottom edge at or above the \
                 value's top edge; label was {:?}, value was {:?}",
                label_rect,
                value_rect,
            );
            // Unlike `Left`, `Top` doesn't reserve a label column — the
            // value starts near the row's left edge, not to the right of
            // the label.
            assert!(value_rect.x < label_rect.x + label_rect.width);
        }

        #[test]
        fn label_position_inline_matches_default_left_placement() {
            // The TUI reference and this painter both treat `Inline`'s
            // geometry (label immediately left of the value, no reserved
            // column) the same as today's unconfigured default — this
            // guards that the explicit variant doesn't drift from it.
            let inline = labeled_text_field_form(Some(LabelPosition::Inline), None, None);
            let default = labeled_text_field_form(None, None, None);
            let (surface_inline, _) = paint_recorded(&inline);
            let (surface_default, _) = paint_recorded(&default);

            let inline_label = surface_inline
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label painted");
            let default_label = surface_default
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label painted");
            assert_eq!(inline_label.0, default_label.0);
        }

        #[test]
        fn label_align_shifts_label_within_an_explicit_column() {
            let col_width = 120.0;
            let start = labeled_text_field_form(
                Some(LabelPosition::Left),
                Some(LabelAlign::Start),
                Some(col_width),
            );
            let center = labeled_text_field_form(
                Some(LabelPosition::Left),
                Some(LabelAlign::Center),
                Some(col_width),
            );
            let end = labeled_text_field_form(
                Some(LabelPosition::Left),
                Some(LabelAlign::End),
                Some(col_width),
            );

            let label_x = |form: &Form| -> f32 {
                let (surface, _) = paint_recorded(form);
                surface
                    .text_runs
                    .iter()
                    .find(|(_, t, _)| t == "Name")
                    .expect("label painted")
                    .0
                    .x
            };

            let start_x = label_x(&start);
            let center_x = label_x(&center);
            let end_x = label_x(&end);

            assert!(
                start_x < center_x && center_x < end_x,
                "Start < Center < End within the label column; got \
                 start={start_x}, center={center_x}, end={end_x}",
            );
        }

        #[test]
        fn label_width_sizes_the_column() {
            // Every field kind anchors its own widget to the row's right
            // edge (not to the label column), so `label_width`'s only
            // painter-visible effect is on the label's own placement
            // within that column. `End` align makes the column width
            // observable directly: the label sits at
            // `row.x + 6 + (col_width - label_w)`, so a wider explicit
            // `label_width` must push an `End`-aligned label further
            // right.
            let narrow = labeled_text_field_form(
                Some(LabelPosition::Left),
                Some(LabelAlign::End),
                Some(20.0),
            );
            let wide = labeled_text_field_form(
                Some(LabelPosition::Left),
                Some(LabelAlign::End),
                Some(200.0),
            );

            let label_x = |form: &Form| -> f32 {
                let (surface, _) = paint_recorded(form);
                surface
                    .text_runs
                    .iter()
                    .find(|(_, t, _)| t == "Name")
                    .expect("label painted")
                    .0
                    .x
            };

            assert!(
                label_x(&narrow) < label_x(&wide),
                "a wider explicit label_width must reserve more column \
                 space, pushing an End-aligned label further right",
            );
        }

        #[test]
        fn label_width_none_falls_back_to_natural_label_width() {
            // With no explicit `label_width`, `Left` must size the column
            // to the label's own measured width (today's default), not an
            // arbitrary fallback. `End` align exposes this: the column
            // width always equals the label's own width, so the offset
            // `col_width - label_w` is zero regardless of how long the
            // label text is.
            let short =
                labeled_text_field_form(Some(LabelPosition::Left), Some(LabelAlign::End), None);
            let mut long_label_form = short.clone();
            long_label_form.fields[0].label = StyledText::plain("Much Longer Name");

            let label_x = |form: &Form| -> f32 {
                let (surface, _) = paint_recorded(form);
                surface
                    .text_runs
                    .iter()
                    .find(|(_, t, _)| t == "Name" || t == "Much Longer Name")
                    .expect("label painted")
                    .0
                    .x
            };

            assert_eq!(
                label_x(&short),
                label_x(&long_label_form),
                "with no explicit label_width, the column tracks the \
                 label's own width, so an End-aligned label always sits \
                 flush left regardless of its text length",
            );
        }

        #[test]
        fn label_position_top_falls_back_to_left_when_the_row_cannot_fit_both_bands() {
            // At a real backend's default row height (`form_row_height`)
            // — unlike `label_position_top_places_label_above_the_field_
            // row` above, which hands the row a tall enough height to
            // dodge this case — there isn't room for both the label's
            // own line and a usable field body, so `Top` must fall back
            // to `Left`'s side-by-side layout rather than collapsing the
            // field body to a zero/negative-height strip. This exercises
            // a `ReadOnly` field, which has no `control_height` floor of
            // its own and so falls back purely on the label-line
            // threshold; `text_input_top_label_fallback_box_reaches_
            // control_height` below covers the `TextInput`/
            // `PasswordInput` case, whose floor keeps the row taller but
            // still not tall enough to stack both bands.
            let mut form = one_field_form(
                "name",
                FieldKind::ReadOnly {
                    value: StyledText::plain("val"),
                },
            );
            form.fields[0].label = StyledText::plain("Name");
            form.fields[0].label_position = Some(LabelPosition::Top);
            let (surface, _) = paint_recorded(&form);

            let (label_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Name")
                .expect("label text run recorded");
            let (value_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "val")
                .expect("value text run recorded");

            assert!(
                value_rect.x > label_rect.x + label_rect.width,
                "fallback must place the value beside the label, not \
                 below it; label was {:?}, value was {:?}",
                label_rect,
                value_rect,
            );
            assert!(
                value_rect.height > 0.0,
                "fallback must give the field body positive height; \
                 value run was {value_rect:?}",
            );
        }

        /// A `Top`-labelled `TextInput`/`PasswordInput` row must still
        /// paint a box reaching `Style::control_height`: the row's own
        /// floor (`form_field_measure_inner`'s `TextInput`/
        /// `PasswordInput` arm) keeps the row taller than
        /// `form_row_height`, but not tall enough to stack both the
        /// label's line and a full-height box, so `native_surface_
        /// paint::paint`'s `Top` arm must fall back to `Left`'s
        /// side-by-side layout instead of shrinking the stroked box
        /// below `control_height`.
        #[test]
        fn text_input_top_label_fallback_box_reaches_control_height() {
            let style = crate::style::Style::default();
            let form = labeled_text_field_form(Some(LabelPosition::Top), None, None);
            let (surface, _) = paint_recorded(&form);

            let (box_rect, _, _) = surface
                .strokes
                .first()
                .expect("the input paints a stroked box");
            assert!(
                box_rect.height >= style.control_height,
                "a Top-labelled TextInput's box must still reach \
                 `Style::control_height` ({}) via the Left fallback, \
                 got {}",
                style.control_height,
                box_rect.height,
            );
        }

        #[test]
        fn left_label_column_is_shared_across_every_left_field_in_the_form() {
            // Mirrors `tui::form::left_label_column_width`: every
            // `Left`-resolved field in the form shares one label column
            // sized to the widest label (explicit `label_width` or
            // natural width), not each field's own label width. A short
            // label's `End`-aligned text must line up with a long
            // label's, both flush against the shared column's right
            // edge.
            let mut form = one_field_form(
                "short",
                FieldKind::TextInput {
                    value: "a".into(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
            );
            form.fields[0].label = StyledText::plain("ID");
            form.fields[0].label_position = Some(LabelPosition::Left);
            form.fields[0].label_align = Some(LabelAlign::End);
            form.fields.push(FormField {
                id: WidgetId::new("long"),
                label: StyledText::plain("Much Longer Label"),
                kind: FieldKind::TextInput {
                    value: "b".into(),
                    placeholder: String::new(),
                    cursor: None,
                    selection_anchor: None,
                },
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: Some(LabelPosition::Left),
                label_align: Some(LabelAlign::End),
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            });

            let (surface, _) = paint_recorded(&form);

            let (short_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "ID")
                .expect("short label painted");
            let (long_rect, _, _) = surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == "Much Longer Label")
                .expect("long label painted");

            assert_eq!(
                short_rect.x + short_rect.width,
                long_rect.x + long_rect.width,
                "both End-aligned labels must share one column sized to \
                 the widest label, so their right edges line up; short \
                 was {:?}, long was {:?}",
                short_rect,
                long_rect,
            );
            assert!(
                short_rect.x > long_rect.x,
                "the shorter label must sit further right than the \
                 longer one within the shared End-aligned column",
            );
        }

        // ── FieldKind::NumberInput / FieldKind::RadioGroup paint ──────

        use crate::primitives::number_input::NumberInput;
        use crate::primitives::radio_group::{RadioGroup, RadioOption};

        /// `FieldKind::NumberInput` paints through the real
        /// `number_input::native_surface_paint::paint`, not a second,
        /// form-only representation: the formatted value and both
        /// stepper glyphs must show up in the recorded surface calls.
        #[test]
        fn number_input_field_paints_through_the_shared_number_input_painter() {
            let number = NumberInput::new(WidgetId::new("volume"), 0.0, 100.0);
            let form = one_field_form("volume", FieldKind::NumberInput(number));
            let (surface, _) = paint_recorded(&form);

            assert!(
                surface.text_runs.iter().any(|(_, t, _)| t == "0"),
                "the committed value must be drawn: {:?}",
                surface.text_runs
            );
            assert!(surface.text_runs.iter().any(|(_, t, _)| t == "+"));
            assert!(surface.text_runs.iter().any(|(_, t, _)| t == "-"));
        }

        /// An in-progress `draft` overrides the displayed value — the
        /// embedded `NumberInput`'s own contract, not a form-specific
        /// rule.
        #[test]
        fn number_input_field_shows_draft_instead_of_committed_value() {
            let mut number = NumberInput::new(WidgetId::new("volume"), 0.0, 100.0);
            number.draft = Some("4".into());
            let form = one_field_form("volume", FieldKind::NumberInput(number));
            let (surface, _) = paint_recorded(&form);

            assert!(surface.text_runs.iter().any(|(_, t, _)| t == "4"));
            assert!(!surface.text_runs.iter().any(|(_, t, _)| t == "0"));
        }

        /// `FieldKind::RadioGroup` paints every option through the real
        /// `radio_group::native_surface_paint::paint`, one row each, with
        /// the selected option filled (not just stroked).
        #[test]
        fn radio_group_field_paints_one_row_per_option() {
            let mut group = RadioGroup::new(
                WidgetId::new("theme"),
                vec![
                    RadioOption::new(WidgetId::new("theme:light"), "Light"),
                    RadioOption::new(WidgetId::new("theme:dark"), "Dark"),
                ],
            );
            group.selected = Some(1);
            let form = one_field_form("theme", FieldKind::RadioGroup(group));
            let (surface, flayout) = paint_recorded(&form);

            assert!(surface.text_runs.iter().any(|(_, t, _)| t == "Light"));
            assert!(surface.text_runs.iter().any(|(_, t, _)| t == "Dark"));

            // Two options stack into two separate `item_bounds` rows at
            // the same x, different y — not a single collapsed row like
            // `DatePicker`/`ComboBox`.
            let items = &flayout.visible_fields[0].item_bounds;
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].1.x, items[1].1.x);
            assert!(items[1].1.y > items[0].1.y);
        }
    }
}

// `#[allow(unused_imports)]`: see `mod native_surface_paint`'s doc — a
// `--features win` build on a non-Windows host has no reachable call site
// for `paint` (the Win one is further gated to `target_os = "windows"`).
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[allow(unused_imports)]
pub(crate) use native_surface_paint::{
    left_control_column_start, paint, paint_text_run_with_caret,
};

/// A row's plain text, read off a [`StyledText`]'s spans — the same
/// extraction [`native_surface_paint`]'s own `plain_text` does, for code
/// outside that pixel-only module.
fn dropdown_option_label(t: &StyledText) -> String {
    t.spans.iter().map(|s| s.text.as_str()).collect()
}

/// The key of the one popup a focused `Dropdown` [`FormField`]
/// ([`Form::popups`]) or a standalone [`crate::Select`]
/// ([`crate::primitives::select::Select::popups`]) ever opens — each
/// owns its own `PopupKey` namespace, so the same constant is fine for
/// both (see [`crate::popup::PopupKey`]'s doc).
pub(crate) const DROPDOWN_OPTIONS: crate::popup::PopupKey = crate::popup::PopupKey(0);

/// Most rows [`DropdownOptionsPopup`] asks for, mirroring
/// [`crate::primitives::combo_box::MAX_DROPDOWN_ROWS`] — a longer list
/// scrolls so the selected row stays in view instead of growing past it.
pub(crate) const MAX_DROPDOWN_OPTION_ROWS: usize = crate::primitives::combo_box::MAX_DROPDOWN_ROWS;

/// Content of the open-option-list popup a focused `Dropdown`
/// [`FormField`] and a standalone [`crate::Select`] share — on every
/// backend, exactly as [`crate::primitives::combo_box::ComboBoxDropdown`]
/// already does: a [`crate::primitive::Primitive::paint`] for a pixel
/// surface and a [`crate::primitive::Primitive::paint_cells`] for a cell
/// grid, both painted above every row by the runtime rather than
/// growing the field's own row in place. [`ComboBoxDropdown`]'s simpler
/// sibling for a field kind with no filter and no separate open/confirm
/// step: every option is shown (scrolled so `selected_idx` stays in
/// view), the selected one tinted, and a press on a row is reported to
/// the owner verbatim (the owner, not this content widget, turns it
/// into a commit) via [`RoutedEvent::PopupEvent`].
///
/// [`ComboBoxDropdown`]: crate::primitives::combo_box::ComboBoxDropdown
#[derive(Debug)]
pub(crate) struct DropdownOptionsPopup {
    id: WidgetId,
    options: Vec<StyledText>,
    selected_idx: usize,
    /// The pitch every row lays out at — the same metric
    /// [`dropdown_options_popup`] sized this content's popup from, so
    /// sizing and layout can never disagree about how many rows fit.
    row_height: f32,
}

/// [`DropdownOptionsPopup`]'s resolved rows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DropdownOptionsPopupLayout {
    /// The popup's absolute rect.
    area: Rect,
    /// Each visible row's option index and absolute rect, top to
    /// bottom.
    rows: Vec<(usize, Rect)>,
}

impl DropdownOptionsPopup {
    /// The first visible row when `visible` rows show: scrolled just far
    /// enough that the selected row is the last one in view — mirrors
    /// [`crate::primitives::combo_box::ComboBoxDropdown::first_visible`],
    /// reading `selected_idx` where that one reads `highlighted`.
    fn first_visible(&self, visible: usize) -> usize {
        let last_start = self.options.len().saturating_sub(visible);
        if self.selected_idx >= visible {
            (self.selected_idx + 1 - visible).min(last_start)
        } else {
            0
        }
    }
}

impl crate::a11y::A11yPrimitive for DropdownOptionsPopup {
    fn a11y_info(&self) -> crate::a11y::A11yInfo {
        crate::a11y::A11yInfo::new()
            .with_role(crate::a11y::A11yRole::List)
            .with_set_size(self.options.len() as u32)
    }
}

impl crate::primitive::Primitive for DropdownOptionsPopup {
    type Layout = DropdownOptionsPopupLayout;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    fn layout(&self, _ctx: &crate::primitive::LayoutCtx, rect: Rect) -> DropdownOptionsPopupLayout {
        let row_height = if self.row_height > 0.0 {
            self.row_height
        } else {
            1.0
        };
        let fits = ((rect.height + 0.001) / row_height).floor().max(0.0) as usize;
        let visible = fits.min(self.options.len());
        let first = self.first_visible(visible);
        let rows = (0..visible)
            .map(|k| {
                let y = rect.y + k as f32 * row_height;
                (first + k, Rect::new(rect.x, y, rect.width, row_height))
            })
            .collect();
        DropdownOptionsPopupLayout { area: rect, rows }
    }

    fn paint(
        &self,
        layout: &DropdownOptionsPopupLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        let theme = env.theme();
        if layout.area.width <= 0.0 || layout.area.height <= 0.0 {
            return;
        }
        surface.surface_fill_rect(layout.area, theme.completion_bg);
        surface.surface_stroke_rect(layout.area, theme.completion_border, 1.0);
        for (index, row) in &layout.rows {
            if *index == self.selected_idx {
                surface.surface_fill_rect(*row, theme.completion_selected_bg);
            }
            if let Some(option) = self.options.get(*index) {
                surface.surface_draw_text_run(
                    *row,
                    &dropdown_option_label(option),
                    theme.completion_fg,
                );
            }
        }
    }

    /// The same rows as [`Self::paint`], through [`crate::CellSurface`]
    /// — the floating popup a `Form`'s `Dropdown` field and
    /// [`crate::Select`] share on a cell grid, mirroring
    /// [`crate::primitives::combo_box::ComboBoxDropdown`]'s own
    /// `cell_paint::dropdown`.
    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &DropdownOptionsPopupLayout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        let theme = env.theme();
        let pop_bg = theme.completion_bg;
        let border_style = crate::cell_surface::solid_style(theme.completion_border, pop_bg);
        let x = layout.area.x.round() as u16;
        let w = layout.area.width.round() as u16;
        if w < 3 {
            return;
        }
        for (index, row) in &layout.rows {
            let y = row.y.round() as u16;
            let row_bg = if *index == self.selected_idx {
                theme.completion_selected_bg
            } else {
                pop_bg
            };
            let row_style = crate::cell_surface::solid_style(theme.completion_fg, row_bg);
            cells.fill(Rect::new(x as f32, y as f32, w as f32, 1.0), row_style);
            cells.put_char(x, y, '\u{2502}', border_style);
            cells.put_char(x + w - 1, y, '\u{2502}', border_style);
            if let Some(option) = self.options.get(*index) {
                let label = dropdown_option_label(option);
                cells.put_str_clipped(
                    x + 1,
                    y,
                    &format!(" {label}"),
                    w.saturating_sub(2),
                    row_style,
                );
            }
        }
    }
}

impl crate::interactive::Interactive for DropdownOptionsPopup {
    type State = ();
    type Action = crate::interactive::Never;

    fn handle(
        &self,
        _state: &mut (),
        _event: &crate::interactive::RoutedEvent,
        _layout: &DropdownOptionsPopupLayout,
        _cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<crate::interactive::Never> {
        crate::Handled::Ignored
    }

    /// One sub-part per visible row, tagged with its option index.
    fn sub_regions(
        &self,
        layout: &DropdownOptionsPopupLayout,
    ) -> Vec<(Rect, crate::interactive::SubTarget)> {
        layout
            .rows
            .iter()
            .map(|(index, r)| {
                (
                    Rect::new(r.x - layout.area.x, r.y - layout.area.y, r.width, r.height),
                    crate::interactive::SubTarget(*index as u64),
                )
            })
            .collect()
    }
}

/// Build the popup [`Form::popups`] opens for its open `Dropdown` field
/// (on every backend) and [`crate::Select::popups`] opens for its own
/// (on a pixel backend — see that method's doc for why a cell grid still
/// doesn't call this): `options.len()` rows (capped at
/// [`MAX_DROPDOWN_OPTION_ROWS`], the selected one scrolled into view),
/// anchored directly under `anchor` — the owner's
/// own control rect, in the owner's local space (see
/// [`crate::popup::Popup::anchor`]'s doc). [`crate::popup::Popup::resolve`]
/// shrinks it to whatever space is actually free above or below.
///
/// `row_height` sizes the popup *and* is carried onto
/// [`DropdownOptionsPopup`] itself so its own [`Primitive::layout`](crate::primitive::Primitive::layout)
/// lays rows out at the exact pitch this sizing used — a backend's
/// `ctx.line_height` at paint time need not match a form's own row pitch
/// (see [`contract::FormPrimitiveLayout`]'s `row_height` field doc).
///
/// Escape is left for the app: the runtime only ever claims it to send
/// [`crate::interactive::RoutedEvent::PopupDismissed`], which neither
/// owner has anything to roll back for (a row pick, like Up/Down,
/// already committed on contact), so swallowing it here would stop
/// Escape from reaching whatever hosts the field (closing a dialog, for
/// example). An outside click still dismisses normally, moving focus off
/// the field the way it already does.
pub(crate) fn dropdown_options_popup(
    id: WidgetId,
    options: &[StyledText],
    selected_idx: usize,
    anchor: Rect,
    row_height: f32,
) -> crate::popup::Popup {
    let size = crate::primitives::combo_box::dropdown_popup_size(
        anchor.width,
        options.len(),
        MAX_DROPDOWN_OPTION_ROWS,
        row_height,
    );
    crate::popup::Popup::new(
        DROPDOWN_OPTIONS,
        anchor,
        size,
        DropdownOptionsPopup {
            id,
            options: options.to_vec(),
            selected_idx,
            row_height,
        },
    )
    .dismiss(crate::popup::PopupDismiss {
        outside_click: true,
        escape: false,
    })
}

/// Events a `Form` emits back to the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum FormEvent {
    /// A `Toggle` field's value changed.
    ToggleChanged { id: WidgetId, value: bool },
    /// A `TextInput` field's text changed. Fires on every keystroke that
    /// modifies the value.
    TextInputChanged { id: WidgetId, value: String },
    /// A `TextInput` received Enter while focused.
    TextInputCommitted { id: WidgetId, value: String },
    /// A `Slider` field's value changed (drag, arrow key, Home/End).
    SliderChanged { id: WidgetId, value: f32 },
    /// A `ColorPicker` field produced a new colour.
    ColorChanged { id: WidgetId, value: crate::Color },
    /// A `Dropdown` field committed a new selection.
    DropdownChanged { id: WidgetId, selected_idx: usize },
    /// A `SegmentedControl` field committed a new selection.
    SegmentedControlChanged { id: WidgetId, selected_idx: usize },
    /// A `DatePicker` field confirmed a new date (Enter on the focused
    /// day). Mirrors `TextInputCommitted`'s "fires once, on confirm" shape
    /// rather than `TextInputChanged`'s "fires every keystroke" shape —
    /// moving the focused day without confirming does not emit this.
    DateChanged {
        id: WidgetId,
        value: crate::primitives::date_picker::CalendarDate,
    },
    /// A `DatePicker`'s keyboard cursor moved to a different day without
    /// confirming it — the arrow-key / `PageUp` / `PageDown` scrubbing
    /// [`crate::primitives::date_picker::DatePickerEvent::FocusMoved`]
    /// reports. Mirrors `TextInputChanged`'s "fires every keystroke"
    /// shape, where [`Self::DateChanged`] is the confirm-only channel.
    ///
    /// Applying this event means writing `value` onto the picker's
    /// `focused`, and — when `value` falls outside the month on screen —
    /// its `visible_month` too.
    ///
    /// `id` names the picker the same way [`Self::DateChanged`]'s does:
    /// the widget's own id for a standalone picker reached through
    /// [`crate::frame::Surface::Widget`], the **`FormField`'s** id for
    /// one embedded in a `Form`. Only the standalone path reports it;
    /// the form keeps an embedded picker's scrub position in its
    /// [`FormState`] (`date_edit`) and surfaces only
    /// [`Self::DateChanged`].
    DateFocusMoved {
        id: WidgetId,
        value: crate::primitives::date_picker::CalendarDate,
    },
    /// A dropdown `DatePicker` asked for its calendar popup to open or
    /// close — [`crate::primitives::date_picker::DatePickerEvent::OpenChanged`].
    /// Applying it means writing `open` onto the picker's `open`. Only a
    /// standalone picker reports it, under its own id.
    DateOpenChanged { id: WidgetId, open: bool },
    /// Keyboard focus moved to a different field.
    FocusChanged { id: WidgetId },
    /// A `Button` was clicked or activated with Enter / Space.
    ButtonClicked { id: WidgetId },
    /// An action button inside a [`FieldKind::Toolbar`] field was
    /// clicked. `field_id` identifies the form field; `button_id`
    /// identifies the toolbar action within it.
    ToolbarButtonClicked {
        field_id: WidgetId,
        button_id: WidgetId,
    },
    /// A key was pressed while the form had focus and the primitive did
    /// not consume it. The app may interpret it (e.g. `?` opens help).
    KeyPressed { key: String, modifiers: Modifiers },
    /// A `ComboBox` field's text buffer changed (typing filters the
    /// dropdown). Fires on every keystroke that modifies the buffer,
    /// mirroring `TextInputChanged`'s "fires every keystroke" shape.
    /// `id` is the **`FormField`'s** id, not the embedded `ComboBox`
    /// primitive's own id — the same `id: focused_id` shape
    /// `FormEvent::DateChanged` uses — so a consumer can always resolve
    /// this back to a field via `form.fields.iter().find(|f| f.id ==
    /// id)`. Applying this event must also set `open = true` on the
    /// `ComboBox`, per [`crate::primitives::combo_box::ComboBox`]'s
    /// apply contract: the host owns opening the dropdown on the first
    /// keystroke, the form does not do it for you.
    ComboBoxTextChanged { id: WidgetId, value: String },
    /// A `ComboBox` field's highlighted dropdown item changed (arrow-key
    /// navigation while the dropdown is open). `id` is the `FormField`'s
    /// id, as with [`Self::ComboBoxTextChanged`]. `index` is into the
    /// *filtered* list (`ComboBox::filtered_indices`), not the field's
    /// raw `options` — index it against the currently-visible dropdown
    /// items, not the full option list.
    ComboBoxHighlightChanged { id: WidgetId, index: usize },
    /// A `ComboBox` field confirmed a value (Enter). Mirrors
    /// `TextInputCommitted`'s "fires once, on confirm" shape rather than
    /// `ComboBoxTextChanged`'s "fires every keystroke" shape. `id` is
    /// the `FormField`'s id, as with [`Self::ComboBoxTextChanged`].
    /// `Form` routes this only from a key press
    /// (`form_click_event` has no `ComboBox` arm); an app that wants a
    /// click on a dropdown item to also commit must call
    /// [`crate::primitives::combo_box::ComboBox::pick`] itself and
    /// apply the resulting event the same way.
    ComboBoxCommitted { id: WidgetId, value: String },
    /// A `ComboBox` field's in-progress edit was cancelled (Escape),
    /// reverting the live `text` buffer back to `committed`. `id` is the
    /// `FormField`'s id, as with [`Self::ComboBoxTextChanged`]. Applying
    /// this event means setting `text = committed.clone()` and `open =
    /// false` on the `ComboBox`.
    ComboBoxCancelled { id: WidgetId },
    /// A `NumberInput` field's committed value changed via a stepper
    /// click or arrow-key stepping — immediate, not waiting for a
    /// confirm step. `id` is the **`FormField`'s** id, not the embedded
    /// `NumberInput`'s own id, the same `id: focused_id` shape
    /// [`Self::DateChanged`] uses.
    NumberChanged { id: WidgetId, value: f64 },
    /// A `NumberInput` field's in-progress typed draft changed. Fires on
    /// every keystroke that modifies it, mirroring
    /// [`Self::TextInputChanged`]'s "fires every keystroke" shape. `id`
    /// is the `FormField`'s id, as with [`Self::NumberChanged`].
    NumberDraftChanged { id: WidgetId, draft: String },
    /// A `NumberInput` field's typed draft was confirmed (Enter):
    /// parsed, clamped to `[min, max]`, and rounded to the embedded
    /// input's `precision`. Mirrors [`Self::TextInputCommitted`]'s
    /// "fires once, on confirm" shape rather than
    /// [`Self::NumberDraftChanged`]'s "fires every keystroke" shape.
    /// `id` is the `FormField`'s id, as with [`Self::NumberChanged`].
    NumberCommitted { id: WidgetId, value: f64 },
    /// A `NumberInput` field's in-progress typed draft was cancelled
    /// (Escape), discarded without touching the committed value. `id`
    /// is the `FormField`'s id, as with [`Self::NumberChanged`].
    /// Applying this event means clearing the embedded `NumberInput`'s
    /// `draft`.
    NumberCancelled { id: WidgetId },
    /// A `RadioGroup` field's selection changed, via either the arrow
    /// keys or a click on one of its options. `id` is the **`FormField`'s**
    /// id, not the embedded `RadioGroup`'s own id, the same shape
    /// [`Self::NumberChanged`] uses; `selected` is the chosen option's
    /// index into the embedded group's `options`.
    RadioChanged { id: WidgetId, selected: usize },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Color;

    #[test]
    fn form_roundtrip_serde() {
        let form = Form {
            id: WidgetId::new("settings"),
            fields: vec![
                FormField {
                    id: WidgetId::new("header"),
                    label: StyledText::plain("Editor"),
                    kind: FieldKind::Label,
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new("line-numbers"),
                    label: StyledText::plain("Show line numbers"),
                    kind: FieldKind::Toggle { value: true },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new("tabstop"),
                    label: StyledText::plain("Tab width"),
                    kind: FieldKind::TextInput {
                        value: "4".to_string(),
                        placeholder: "2".to_string(),
                        cursor: Some(1),
                        selection_anchor: None,
                    },
                    hint: StyledText::plain("Number of spaces per tab"),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new("save"),
                    label: StyledText::plain("Save settings"),
                    kind: FieldKind::Button,
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new("language"),
                    label: StyledText::plain("Language server"),
                    kind: FieldKind::ComboBox(crate::primitives::combo_box::ComboBox::new(
                        WidgetId::new("language-combo"),
                        vec!["rust-analyzer".into(), "pyright".into(), "gopls".into()],
                    )),
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
            ],
            focused_field: Some(WidgetId::new("line-numbers")),
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        };
        let json = serde_json::to_string(&form).unwrap();
        let back: Form = serde_json::from_str(&json).unwrap();
        assert_eq!(form, back);
    }

    #[test]
    fn form_event_roundtrip_serde() {
        let events = vec![
            FormEvent::ToggleChanged {
                id: WidgetId::new("line-numbers"),
                value: false,
            },
            FormEvent::TextInputChanged {
                id: WidgetId::new("tabstop"),
                value: "8".to_string(),
            },
            FormEvent::TextInputCommitted {
                id: WidgetId::new("tabstop"),
                value: "8".to_string(),
            },
            FormEvent::FocusChanged {
                id: WidgetId::new("save"),
            },
            FormEvent::ButtonClicked {
                id: WidgetId::new("save"),
            },
            FormEvent::KeyPressed {
                key: "Escape".to_string(),
                modifiers: Modifiers::default(),
            },
            FormEvent::ComboBoxTextChanged {
                id: WidgetId::new("language"),
                value: "rust".to_string(),
            },
            FormEvent::ComboBoxHighlightChanged {
                id: WidgetId::new("language"),
                index: 0,
            },
            FormEvent::ComboBoxCommitted {
                id: WidgetId::new("language"),
                value: "rust-analyzer".to_string(),
            },
            FormEvent::ComboBoxCancelled {
                id: WidgetId::new("language"),
            },
        ];
        for event in &events {
            let json = serde_json::to_string(event).unwrap();
            let back: FormEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(event, &back);
        }
    }

    #[test]
    fn form_slider_field_serde() {
        let field = FormField {
            id: WidgetId::new("font-size"),
            label: StyledText::plain("Font size"),
            kind: FieldKind::Slider {
                value: 14.0,
                min: 8.0,
                max: 32.0,
                step: 1.0,
            },
            hint: StyledText::plain("Editor font size in px"),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        };
        let json = serde_json::to_string(&field).unwrap();
        let back: FormField = serde_json::from_str(&json).unwrap();
        assert_eq!(field, back);
    }

    #[test]
    fn form_field_legacy_deserialize_without_label_placement_fields() {
        // JSON written before `label_position`/`label_align`/
        // `label_width`/`tab_index` existed must still deserialize, with
        // every new field defaulting to `None`.
        let json = r#"{
            "id": "name",
            "label": {"spans":[{"text":"Name","fg":null,"bg":null}]},
            "kind": {"TextInput": {"value": "", "cursor": 0, "selection_anchor": null, "placeholder": ""}}
        }"#;
        let field: FormField = serde_json::from_str(json).unwrap();
        assert_eq!(field.label_position, None);
        assert_eq!(field.label_align, None);
        assert_eq!(field.label_width, None);
        assert_eq!(field.tab_index, None);
    }

    #[test]
    fn form_legacy_deserialize_without_label_placement_fields() {
        // JSON written before `label_position`/`label_align`/
        // `label_width` existed must still deserialize, with every new
        // field defaulting to its form-wide default (`Left`/`Start`/
        // `None`) — the same layout an old client always got.
        let json = r#"{
            "id": "settings",
            "fields": [],
            "focused_field": null
        }"#;
        let form: Form = serde_json::from_str(json).unwrap();
        assert_eq!(form.label_position, LabelPosition::Left);
        assert_eq!(form.label_align, LabelAlign::Start);
        assert_eq!(form.label_width, None);
    }

    #[test]
    fn form_deserialize_without_focused_field_key_defaults_to_none() {
        // `focused_field` is the uncontrolled-by-default wire field (see
        // its own doc): a `quadraui-py`/`quadraui-node` render callback
        // that never sets it at all must still decode, same as omitting
        // any other `#[serde(default)]` field.
        let json = r#"{
            "id": "settings",
            "fields": []
        }"#;
        let form: Form = serde_json::from_str(json).unwrap();
        assert_eq!(form.focused_field, None);
    }

    #[test]
    fn form_color_picker_field_serde() {
        let field = FormField {
            id: WidgetId::new("accent"),
            label: StyledText::plain("Accent colour"),
            kind: FieldKind::ColorPicker {
                value: Color::rgb(0x78, 0xb4, 0xff),
            },
            hint: StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        };
        let json = serde_json::to_string(&field).unwrap();
        let back: FormField = serde_json::from_str(&json).unwrap();
        assert_eq!(field, back);
    }

    #[test]
    fn form_dropdown_field_serde() {
        let field = FormField {
            id: WidgetId::new("theme"),
            label: StyledText::plain("Theme"),
            kind: FieldKind::Dropdown {
                options: vec![
                    StyledText::plain("One Dark"),
                    StyledText::plain("Solarized Light"),
                    StyledText::plain("Monokai"),
                ],
                selected_idx: 0,
            },
            hint: StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        };
        let json = serde_json::to_string(&field).unwrap();
        let back: FormField = serde_json::from_str(&json).unwrap();
        assert_eq!(field, back);
    }

    #[test]
    fn form_slider_legacy_deserialize_with_default_step() {
        // A client might omit `step` — it defaults to 1.0 via serde.
        let json = r#"{
            "id": "x",
            "label": {"spans":[{"text":"X","fg":null,"bg":null}]},
            "kind": {"Slider": {"value": 5.0, "min": 0.0, "max": 10.0}},
            "hint": {"spans":[]}
        }"#;
        let field: FormField = serde_json::from_str(json).unwrap();
        match field.kind {
            FieldKind::Slider { step, .. } => assert_eq!(step, 1.0),
            _ => panic!("expected Slider"),
        }
    }

    #[test]
    fn form_toggle_group_serde() {
        let field = FormField {
            id: WidgetId::new("opts"),
            label: StyledText::plain("Options"),
            kind: FieldKind::ToggleGroup {
                toggles: vec![
                    ToggleGroupItem {
                        id: WidgetId::new("case"),
                        label: "Aa".into(),
                        value: true,
                    },
                    ToggleGroupItem {
                        id: WidgetId::new("word"),
                        label: "Ab|".into(),
                        value: false,
                    },
                ],
            },
            hint: StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        };
        let json = serde_json::to_string(&field).unwrap();
        let back: FormField = serde_json::from_str(&json).unwrap();
        assert_eq!(field, back);
    }

    #[test]
    fn form_button_row_serde() {
        let field = FormField {
            id: WidgetId::new("actions"),
            label: StyledText::default(),
            kind: FieldKind::ButtonRow {
                buttons: vec![
                    ButtonRowItem {
                        spec: None,
                        id: WidgetId::new("next"),
                        label: "Find Next".into(),
                        disabled: false,
                        icon: None,
                    },
                    ButtonRowItem {
                        spec: None,
                        id: WidgetId::new("all"),
                        label: "Replace All".into(),
                        disabled: true,
                        icon: None,
                    },
                ],
            },
            hint: StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        };
        let json = serde_json::to_string(&field).unwrap();
        let back: FormField = serde_json::from_str(&json).unwrap();
        assert_eq!(field, back);
    }

    // ── D6 Form layout API tests ──────────────────────────────────────

    fn make_form_field(id: &str, label: &str, kind: FieldKind) -> FormField {
        FormField {
            id: WidgetId::new(id),
            label: StyledText::plain(label),
            kind,
            hint: StyledText::default(),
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

    fn make_form(fields: Vec<FormField>, scroll: usize) -> Form {
        Form {
            id: WidgetId::new("f"),
            fields,
            focused_field: None,
            scroll_offset: scroll,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        }
    }

    #[test]
    fn form_layout_empty() {
        let f = make_form(vec![], 0);
        let layout = f.layout(40.0, 20.0, |_| FormFieldMeasure::new(1.0));
        assert_eq!(layout.visible_fields.len(), 0);
        assert_eq!(layout.hit_test(5.0, 5.0), FormHit::Empty);
    }

    #[test]
    fn focus_order_skips_label_readonly_and_disabled_fields() {
        let mut disabled =
            make_form_field("skip-me", "Disabled", FieldKind::Toggle { value: false });
        disabled.disabled = true;
        let f = make_form(
            vec![
                make_form_field("header", "Section", FieldKind::Label),
                make_form_field(
                    "name",
                    "Name",
                    FieldKind::TextInput {
                        value: String::new(),
                        placeholder: String::new(),
                        cursor: Some(0),
                        selection_anchor: None,
                    },
                ),
                disabled,
                make_form_field(
                    "readonly",
                    "Read-only",
                    FieldKind::ReadOnly {
                        value: StyledText::plain("x"),
                    },
                ),
                make_form_field("flag", "Flag", FieldKind::Toggle { value: true }),
            ],
            0,
        );
        assert_eq!(
            focus_order(&f),
            vec![WidgetId::new("name"), WidgetId::new("flag")]
        );
    }

    #[test]
    fn focus_order_sorts_by_explicit_tab_index_then_natural_position() {
        let mut first = make_form_field("a", "A", FieldKind::Toggle { value: false });
        first.tab_index = Some(5);
        let mut second = make_form_field("b", "B", FieldKind::Toggle { value: false });
        second.tab_index = Some(1);
        let third = make_form_field("c", "C", FieldKind::Toggle { value: false });
        let f = make_form(vec![first, second, third], 0);
        assert_eq!(
            focus_order(&f),
            vec![WidgetId::new("b"), WidgetId::new("c"), WidgetId::new("a")]
        );
    }

    #[test]
    fn form_layout_stacks_fields() {
        let f = make_form(
            vec![
                make_form_field("header", "Editor", FieldKind::Label),
                make_form_field("toggle1", "Line numbers", FieldKind::Toggle { value: true }),
                make_form_field("btn", "Save", FieldKind::Button),
            ],
            0,
        );
        let layout = f.layout(40.0, 10.0, |_| FormFieldMeasure::new(1.0));
        assert_eq!(layout.visible_fields.len(), 3);
        assert_eq!(layout.visible_fields[0].bounds.y, 0.0);
        assert_eq!(layout.visible_fields[1].bounds.y, 1.0);
        assert_eq!(layout.visible_fields[2].bounds.y, 2.0);
        match layout.hit_test(10.0, 1.5) {
            FormHit::Field(id) => assert_eq!(id.as_str(), "toggle1"),
            _ => panic!("expected Field(toggle1)"),
        }
    }

    #[test]
    fn form_layout_hit_carries_widget_id_not_index() {
        // Adding fields in arbitrary order — hit_test returns the id,
        // not the flat index, so apps don't care about ordering.
        let f = make_form(
            vec![
                make_form_field("zebra", "Zebra", FieldKind::Button),
                make_form_field("alpha", "Alpha", FieldKind::Button),
            ],
            0,
        );
        let layout = f.layout(40.0, 5.0, |_| FormFieldMeasure::new(1.0));
        match layout.hit_test(10.0, 0.5) {
            FormHit::Field(id) => assert_eq!(id.as_str(), "zebra"),
            _ => panic!(),
        }
        match layout.hit_test(10.0, 1.5) {
            FormHit::Field(id) => assert_eq!(id.as_str(), "alpha"),
            _ => panic!(),
        }
    }

    #[test]
    fn form_layout_scroll_offset_skips() {
        let f = make_form(
            (0..5)
                .map(|i| make_form_field(&format!("f{i}"), &format!("F{i}"), FieldKind::Button))
                .collect(),
            2,
        );
        let layout = f.layout(40.0, 10.0, |_| FormFieldMeasure::new(1.0));
        assert_eq!(layout.visible_fields[0].field_idx, 2);
        assert_eq!(layout.visible_fields[0].id.as_str(), "f2");
    }

    #[test]
    fn form_layout_varying_heights_by_kind() {
        // Fields with hints are taller; Label rows can be shorter.
        let fields = vec![
            make_form_field("hdr", "Header", FieldKind::Label),
            make_form_field(
                "txt",
                "Name",
                FieldKind::TextInput {
                    value: "John".to_string(),
                    placeholder: String::new(),
                    cursor: Some(4),
                    selection_anchor: None,
                },
            ),
        ];
        let f = make_form(fields.clone(), 0);
        let layout = f.layout(40.0, 10.0, |i| {
            // Pretend TextInput fields are 2 rows tall (room for hint), Label is 1.
            match fields[i].kind {
                FieldKind::TextInput { .. } => FormFieldMeasure::new(2.0),
                _ => FormFieldMeasure::new(1.0),
            }
        });
        assert_eq!(layout.visible_fields[0].bounds.height, 1.0);
        assert_eq!(layout.visible_fields[1].bounds.y, 1.0);
        assert_eq!(layout.visible_fields[1].bounds.height, 2.0);
    }

    #[test]
    fn text_input_cursor_and_selection_serde() {
        // Round-trip a TextInput variant with explicit cursor + selection state.
        let field = FormField {
            id: WidgetId::new("name"),
            label: StyledText::plain("Name"),
            kind: FieldKind::TextInput {
                value: "hello world".to_string(),
                placeholder: String::new(),
                cursor: Some(5),
                selection_anchor: Some(0),
            },
            hint: StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width: None,
            min_control_width: None,
            row_align: None,
        };
        let json = serde_json::to_string(&field).unwrap();
        let back: FormField = serde_json::from_str(&json).unwrap();
        assert_eq!(field, back);

        // Legacy shape without cursor/selection_anchor also deserializes
        // (new fields default to None) — ensures the extension is
        // backward-compatible with pre-A.3d serialised forms.
        let legacy = r#"{
            "id": "legacy",
            "label": {"spans":[{"text":"Legacy","fg":null,"bg":null}]},
            "kind": {"TextInput": {"value": "x"}},
            "hint": {"spans":[]}
        }"#;
        let parsed: FormField = serde_json::from_str(legacy).unwrap();
        match parsed.kind {
            FieldKind::TextInput {
                cursor,
                selection_anchor,
                ..
            } => {
                assert_eq!(cursor, None);
                assert_eq!(selection_anchor, None);
            }
            other => panic!("unexpected kind: {:?}", other),
        }
    }

    #[test]
    fn control_width_resolve_picks_the_mode_specific_width() {
        assert_eq!(ControlWidth::Fill.resolve(10.0, 42.0, None), 42.0);
        assert_eq!(ControlWidth::Fixed(15.0).resolve(10.0, 42.0, None), 15.0);
        assert_eq!(ControlWidth::Content.resolve(10.0, 42.0, None), 10.0);
        assert_eq!(ControlWidth::ContentEnd.resolve(10.0, 42.0, None), 10.0);
    }

    #[test]
    fn control_width_place_ends_only_content_end_at_the_control_end() {
        assert_eq!(ControlWidth::ContentEnd.place(9.0, 38.0, 3.0), 35.0);
        assert_eq!(ControlWidth::Content.place(9.0, 38.0, 3.0), 9.0);
        assert_eq!(ControlWidth::Fill.place(9.0, 38.0, 29.0), 9.0);
        // Too narrow to end at `control_end`: never starts inside the
        // label column.
        assert_eq!(ControlWidth::ContentEnd.place(9.0, 10.0, 3.0), 9.0);
    }

    #[test]
    fn control_width_resolve_floors_every_mode_at_min_width() {
        assert_eq!(ControlWidth::Fill.resolve(10.0, 2.0, Some(30.0)), 30.0);
        assert_eq!(
            ControlWidth::Fixed(5.0).resolve(10.0, 42.0, Some(30.0)),
            30.0
        );
        assert_eq!(ControlWidth::Content.resolve(5.0, 42.0, Some(30.0)), 30.0);
        // A min_width below the mode's own raw value leaves it untouched.
        assert_eq!(
            ControlWidth::Fixed(40.0).resolve(10.0, 42.0, Some(30.0)),
            40.0
        );
    }

    fn control_width_test_field(control_width: Option<ControlWidth>) -> FormField {
        FormField {
            id: WidgetId::new("f"),
            label: StyledText::default(),
            kind: FieldKind::Toggle { value: false },
            hint: StyledText::default(),
            disabled: false,
            validation: None,
            label_position: None,
            label_align: None,
            label_width: None,
            tab_index: None,
            control_width,
            min_control_width: None,
            row_align: None,
        }
    }

    fn control_width_test_form(form_control_width: ControlWidth) -> Form {
        Form {
            id: WidgetId::new("form"),
            fields: vec![],
            focused_field: None,
            scroll_offset: 0,
            has_focus: false,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: form_control_width,
            min_control_width: None,
            spacing: Default::default(),
        }
    }

    #[test]
    fn resolved_control_width_prefers_the_field_override_over_the_form_default() {
        let form = control_width_test_form(ControlWidth::Fill);
        let overridden = control_width_test_field(Some(ControlWidth::Fixed(20.0)));
        assert_eq!(
            form.resolved_control_width(&overridden),
            ControlWidth::Fixed(20.0)
        );

        let unset = control_width_test_field(None);
        assert_eq!(form.resolved_control_width(&unset), ControlWidth::Fill);
    }

    #[test]
    fn resolved_min_control_width_prefers_the_field_override_over_the_form_default() {
        let mut form = control_width_test_form(ControlWidth::Fill);
        form.min_control_width = Some(40.0);

        let mut overridden = control_width_test_field(None);
        overridden.min_control_width = Some(60.0);
        assert_eq!(form.resolved_min_control_width(&overridden), Some(60.0));

        let unset = control_width_test_field(None);
        assert_eq!(form.resolved_min_control_width(&unset), Some(40.0));
    }

    // ── FormSpacing: padding / item_gap / row_align / row_gap ──────────

    #[test]
    fn spacing_row_gap_of_zero_leaves_rows_flush() {
        let f = make_form(
            vec![
                make_form_field("a", "A", FieldKind::Button),
                make_form_field("b", "B", FieldKind::Button),
            ],
            0,
        );
        let layout = f.layout(40.0, 20.0, |_| FormFieldMeasure::new(3.0));
        assert_eq!(layout.visible_fields[0].bounds.y, 0.0);
        // No `row_gap` set: the second row's top edge is exactly the
        // first row's height below it, reproducing today's flush
        // stacking.
        assert_eq!(layout.visible_fields[1].bounds.y, 3.0);
    }

    #[test]
    fn spacing_row_gap_inserts_space_between_adjacent_rows() {
        let mut f = make_form(
            vec![
                make_form_field("a", "A", FieldKind::Button),
                make_form_field("b", "B", FieldKind::Button),
            ],
            0,
        );
        f.spacing.row_gap = 2.0;
        let layout = f.layout(40.0, 20.0, |_| FormFieldMeasure::new(3.0));
        assert_eq!(layout.visible_fields.len(), 2);
        assert_eq!(layout.visible_fields[0].bounds.y, 0.0);
        // Second row's top edge is the first row's height *plus* the
        // gap below it, not just the height.
        assert_eq!(layout.visible_fields[1].bounds.y, 3.0 + 2.0);
    }

    // ── FormSpacing: padding / item_gap / row_align ────────────────────

    #[test]
    fn spacing_padding_insets_bounds_on_every_edge() {
        let mut f = make_form(vec![make_form_field("only", "Only", FieldKind::Button)], 0);
        f.spacing.padding = 2.0;
        let layout = f.layout(40.0, 20.0, |_| FormFieldMeasure::new(1.0));
        assert_eq!(layout.visible_fields.len(), 1);
        let bounds = layout.visible_fields[0].bounds;
        assert_eq!(bounds.x, 2.0);
        assert_eq!(bounds.y, 2.0);
        // Content width/height are shrunk by the inset on both edges.
        assert_eq!(bounds.width, 36.0);
    }

    #[test]
    fn spacing_padding_of_zero_reproduces_unpadded_layout() {
        let f = make_form(vec![make_form_field("only", "Only", FieldKind::Button)], 0);
        let layout = f.layout(40.0, 20.0, |_| FormFieldMeasure::new(1.0));
        let bounds = layout.visible_fields[0].bounds;
        assert_eq!(bounds, Rect::new(0.0, 0.0, 40.0, 1.0));
    }

    fn button_row_form(align: RowAlign) -> Form {
        let mut f = make_form(
            vec![make_form_field(
                "buttons",
                "",
                FieldKind::ButtonRow {
                    buttons: vec![
                        ButtonRowItem {
                            id: WidgetId::new("a"),
                            label: "A".into(),
                            disabled: false,
                            icon: None,
                            spec: None,
                        },
                        ButtonRowItem {
                            id: WidgetId::new("b"),
                            label: "B".into(),
                            disabled: false,
                            icon: None,
                            spec: None,
                        },
                    ],
                },
            )],
            0,
        );
        f.spacing.row_align = align;
        f
    }

    /// Two 10-wide items with a 2-wide gap packed into a 40-wide row
    /// starting at `items_start_x = 0.0` leave 18.0 of slack
    /// (`40.0 - (10.0 + 2.0 + 10.0)`), which `RowAlign` places
    /// differently depending on its mode.
    fn button_row_item_xs(align: RowAlign) -> Vec<f32> {
        let f = button_row_form(align);
        let layout = f.layout(40.0, 1.0, |_| {
            FormFieldMeasure::with_items(
                1.0,
                0.0,
                2.0,
                vec![
                    FormItemMeasure {
                        id: WidgetId::new("a"),
                        width: 10.0,
                    },
                    FormItemMeasure {
                        id: WidgetId::new("b"),
                        width: 10.0,
                    },
                ],
            )
        });
        layout.visible_fields[0]
            .item_bounds
            .iter()
            .map(|(_, r)| r.x)
            .collect()
    }

    #[test]
    fn row_align_start_packs_items_flush_left() {
        assert_eq!(button_row_item_xs(RowAlign::Start), vec![0.0, 12.0]);
    }

    #[test]
    fn row_align_center_centers_the_packed_items() {
        // 18.0 slack / 2 = 9.0 added to both items' start.
        assert_eq!(button_row_item_xs(RowAlign::Center), vec![9.0, 21.0]);
    }

    #[test]
    fn row_align_end_packs_items_flush_right() {
        // All 18.0 of slack added before the first item.
        assert_eq!(button_row_item_xs(RowAlign::End), vec![18.0, 30.0]);
    }

    #[test]
    fn row_align_stretch_distributes_slack_into_the_gap() {
        // Slack folds into the single gap between the two items: the
        // first item stays at its `Start` position, the second moves
        // to the row's right edge.
        assert_eq!(button_row_item_xs(RowAlign::Stretch), vec![0.0, 30.0]);
    }

    #[test]
    fn resolved_row_align_prefers_the_field_override_over_the_form_default() {
        let mut form = make_form(vec![], 0);
        form.spacing.row_align = RowAlign::Start;
        let mut field = make_form_field("buttons", "", FieldKind::Label);
        field.row_align = Some(RowAlign::End);
        assert_eq!(form.resolved_row_align(&field), RowAlign::End);

        field.row_align = None;
        assert_eq!(form.resolved_row_align(&field), RowAlign::Start);
    }

    #[test]
    fn spacing_item_gap_overrides_the_backend_supplied_gap() {
        let mut f = button_row_form(RowAlign::Start);
        f.spacing.item_gap = Some(5.0);
        let layout = f.layout(40.0, 1.0, |_| {
            FormFieldMeasure::with_items(
                1.0,
                0.0,
                2.0, // backend's own gap — overridden by `spacing.item_gap`.
                vec![
                    FormItemMeasure {
                        id: WidgetId::new("a"),
                        width: 10.0,
                    },
                    FormItemMeasure {
                        id: WidgetId::new("b"),
                        width: 10.0,
                    },
                ],
            )
        });
        let xs: Vec<f32> = layout.visible_fields[0]
            .item_bounds
            .iter()
            .map(|(_, r)| r.x)
            .collect();
        assert_eq!(xs, vec![0.0, 15.0]);
    }

    // ── B3b: ButtonSpec seam ─────────────────────────────────────────────

    #[test]
    fn button_row_item_without_spec_derives_one_from_its_legacy_fields() {
        let item = ButtonRowItem {
            id: WidgetId::new("row:commit"),
            label: "Commit".to_string(),
            disabled: true,
            icon: Some(crate::types::Icon::new("\u{f00c}", "+")),
            spec: None,
        };

        let spec = item.resolved_button_spec();
        assert_eq!(spec.label, "Commit");
        assert_eq!(spec.icon, item.icon);
        assert!(spec.disabled);
    }

    #[test]
    fn button_row_item_with_explicit_spec_overrides_the_legacy_fields() {
        let mut explicit = crate::primitives::button::ButtonSpec::new("Discard");
        explicit.variant = crate::primitives::button::ButtonVariant::Danger;
        let item = ButtonRowItem {
            id: WidgetId::new("row:discard"),
            label: "Discard changes".to_string(),
            disabled: false,
            icon: None,
            spec: Some(explicit.clone()),
        };

        assert_eq!(item.resolved_button_spec(), explicit);
    }
}

/// [`DropdownOptionsPopup`]'s own paint/layout, and [`Form::popups`]'s
/// wiring of it onto a focused `Dropdown` field — the pixel-backend half
/// of this field kind's open option list (TUI's inline-expand leg is
/// `form::cell_paint`'s own `mod tests`).
#[cfg(test)]
mod dropdown_options_popup_tests {
    use super::*;
    use crate::backend::ImagePaintResult;
    use crate::event::{Point, Viewport};
    use crate::interactive::{Interactive, PointerKind, RoutedEvent, SubTarget};
    use crate::paint_surface::PaintSurface;
    use crate::primitive::{LayoutCtx, Primitive, Units};
    use crate::types::Color;
    use crate::{Handled, Image};

    /// Records every surface verb the popup's paint uses — mirrors
    /// `combo_box`'s own identical test double, so this runs on any host
    /// without Cairo/Core Graphics/Direct2D.
    #[derive(Default)]
    struct RecordingSurface {
        fills: Vec<(Rect, Color)>,
        text_runs: Vec<(Rect, String, Color)>,
    }

    impl PaintSurface for RecordingSurface {
        fn surface_begin_frame(&mut self, _viewport: Viewport) {}
        fn surface_end_frame(&mut self) {}
        fn surface_viewport(&self) -> Viewport {
            Viewport::new(200.0, 200.0, 1.0)
        }
        fn surface_line_height(&self) -> f32 {
            20.0
        }
        fn surface_char_width(&self) -> f32 {
            10.0
        }
        fn surface_measure_text(&self, text: &str) -> (f32, f32) {
            (text.chars().count() as f32 * 10.0, 20.0)
        }
        fn surface_fill_rect(&mut self, rect: Rect, color: Color) {
            self.fills.push((rect, color));
        }
        fn surface_fill_rounded_rect(&mut self, rect: Rect, _radius: f32, color: Color) {
            self.fills.push((rect, color));
        }
        fn surface_stroke_rect(&mut self, _rect: Rect, _color: Color, _stroke_width: f32) {}
        fn surface_stroke_rounded_rect(
            &mut self,
            _rect: Rect,
            _radius: f32,
            _color: Color,
            _stroke_width: f32,
        ) {
        }
        fn surface_draw_text_run(&mut self, rect: Rect, text: &str, color: Color) {
            self.text_runs.push((rect, text.to_string(), color));
        }
        fn surface_draw_line(
            &mut self,
            _from: Point,
            _to: Point,
            _color: Color,
            _stroke_width: f32,
        ) {
        }
        fn surface_push_clip(&mut self, _rect: Rect) {}
        fn surface_pop_clip(&mut self) {}
        fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
            ImagePaintResult::Unsupported
        }
    }

    fn three_options() -> Vec<StyledText> {
        vec![
            StyledText::plain("local"),
            StyledText::plain("staging"),
            StyledText::plain("prod"),
        ]
    }

    fn one_field_form(id: &str, kind: FieldKind) -> Form {
        Form {
            id: WidgetId::new("form"),
            fields: vec![FormField {
                id: WidgetId::new(id),
                label: StyledText::default(),
                kind,
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            }],
            focused_field: None,
            scroll_offset: 0,
            has_focus: false,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        }
    }

    /// Three choices open a popup at least three native rows tall, with
    /// three fully painted, equally-tall row rects inside it — the
    /// acceptance bar this field's native story was missing.
    #[test]
    fn three_choices_paint_three_full_rows() {
        let content = DropdownOptionsPopup {
            id: WidgetId::new("env__dropdown-options"),
            options: three_options(),
            selected_idx: 0,
            row_height: 20.0,
        };
        let ctx = LayoutCtx::new(20.0, 10.0, false);
        let rect = Rect::new(0.0, 20.0, 80.0, 60.0);
        let layout = Primitive::layout(&content, &ctx, rect);
        assert_eq!(layout.rows.len(), 3);
        assert!(layout.rows.iter().all(|(_, r)| r.height == 20.0));

        let mut surface = RecordingSurface::default();
        let theme = crate::Theme::default();
        let style = crate::Style::default();
        let env = crate::PaintEnv::new(&theme, &style);
        Primitive::paint(&content, &layout, &mut surface, &env);
        let labels: Vec<&str> = surface
            .text_runs
            .iter()
            .map(|(_, t, _)| t.as_str())
            .collect();
        assert_eq!(labels, vec!["local", "staging", "prod"]);
    }

    /// The same three rows, through [`crate::CellSurface`] instead of
    /// [`crate::paint_surface::PaintSurface`] — the TUI/cell-grid half of
    /// this content's paint, which [`Form::popups`] now relies on for a
    /// `Dropdown` field's open list instead of growing its row.
    #[cfg(feature = "tui")]
    #[test]
    fn three_choices_paint_three_full_rows_on_cells() {
        let content = DropdownOptionsPopup {
            id: WidgetId::new("env__dropdown-options"),
            options: three_options(),
            selected_idx: 1,
            row_height: 1.0,
        };
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let rect = Rect::new(0.0, 1.0, 10.0, 3.0);
        let layout = Primitive::layout(&content, &ctx, rect);
        assert_eq!(layout.rows.len(), 3);

        let mut buf = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 10, 4));
        let theme = crate::Theme::default();
        let style = crate::Style::default();
        let env = crate::PaintEnv::new(&theme, &style);
        Primitive::paint_cells(
            &content,
            &layout,
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            &env,
        );

        let row = |y: u16| -> String {
            (0..10)
                .map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' '))
                .collect()
        };
        assert!(row(1).contains("local"), "row1={}", row(1));
        assert!(row(2).contains("staging"), "row2={}", row(2));
        assert!(row(3).contains("prod"), "row3={}", row(3));

        // The selected row (idx 1, "staging") is tinted differently from
        // the other two — column 2, inside the `│` side borders, which
        // stay a fixed background regardless of selection (mirroring
        // `combo_box::cell_paint::dropdown`).
        let selected_bg = buf[(2u16, 2u16)].bg;
        let plain_bg = buf[(2u16, 1u16)].bg;
        assert_ne!(selected_bg, plain_bg);
    }

    /// Escape must reach whatever hosts the field — closing a dialog
    /// that embeds a `Form`, for example — rather than being claimed to
    /// dismiss a popup neither owner has anything to roll back for. An
    /// outside click still dismisses normally.
    #[test]
    fn dropdown_options_popup_leaves_escape_for_the_app() {
        let popup = dropdown_options_popup(
            WidgetId::new("env"),
            &three_options(),
            0,
            Rect::new(0.0, 0.0, 80.0, 1.0),
            20.0,
        );
        assert!(!popup.dismiss.escape);
        assert!(popup.dismiss.outside_click);
    }

    /// `Form::popups` opens this list for a latched-open, non-empty
    /// `Dropdown` field on every backend — a cell grid included, now that the open
    /// list is this floating popup rather than the field's own row
    /// growing to show it in place.
    #[test]
    fn form_popups_opens_the_list_on_every_backend() {
        let field_id = WidgetId::new("env");
        let dropdown = FieldKind::Dropdown {
            options: three_options(),
            selected_idx: 0,
        };
        let mut f = one_field_form("env", dropdown);
        f.focused_field = Some(field_id);
        f.has_focus = true;

        let pixel_ctx = LayoutCtx::new(20.0, 10.0, false);
        let pixel_layout = Primitive::layout(&f, &pixel_ctx, Rect::new(0.0, 0.0, 200.0, 200.0));
        let state = FormState {
            dropdown_open: Some(field_id),
            ..FormState::default()
        };
        let popups = Interactive::popups(&f, &state, &pixel_layout);
        assert_eq!(popups.len(), 1);
        assert_eq!(popups[0].size.height, 3.0 * pixel_layout.row_height);
        assert!(pixel_layout.row_height > 0.0);

        #[cfg(feature = "tui")]
        {
            let cell_ctx = LayoutCtx::new(1.0, 1.0, false);
            let cell_layout = Primitive::layout(&f, &cell_ctx, Rect::new(0.0, 0.0, 40.0, 40.0));
            assert_eq!(cell_layout.row_height, 1.0);
            let cell_popups = Interactive::popups(&f, &state, &cell_layout);
            assert_eq!(cell_popups.len(), 1);
            assert_eq!(cell_popups[0].size.height, 3.0);
        }
    }

    /// Focus alone leaves a `Dropdown` field's list closed: `Form::popups`
    /// answers nothing until [`FormState::dropdown_open`] latches it.
    #[test]
    fn form_popups_stays_closed_while_the_field_is_only_focused() {
        let mut f = one_field_form(
            "env",
            FieldKind::Dropdown {
                options: three_options(),
                selected_idx: 0,
            },
        );
        f.focused_field = Some(WidgetId::new("env"));
        f.has_focus = true;
        let ctx = LayoutCtx::new(20.0, 10.0, false);
        let layout = Primitive::layout(&f, &ctx, Rect::new(0.0, 0.0, 200.0, 200.0));
        assert!(Interactive::popups(&f, &FormState::default(), &layout).is_empty());
    }

    /// The content [`Form::popups`] builds lays its rows out at exactly
    /// the row pitch the popup was *sized* at — the same class of bug as
    /// a cell/pixel row-height mismatch: a backend's own
    /// `ctx.line_height` at paint time (here, the surface's 20px line
    /// height a native `layout_like_paint` call would hand it) must never
    /// be read instead of the form's own row pitch, or the content lays
    /// out shorter than the popup it was sized for and leaves a blank
    /// strip at the bottom.
    #[test]
    fn form_popup_content_fills_its_own_requested_size() {
        let field_id = WidgetId::new("env");
        let dropdown = FieldKind::Dropdown {
            options: three_options(),
            selected_idx: 0,
        };
        let mut f = one_field_form("env", dropdown);
        f.focused_field = Some(field_id);
        f.has_focus = true;

        let pixel_ctx = LayoutCtx::new(20.0, 10.0, false);
        let pixel_layout = Primitive::layout(&f, &pixel_ctx, Rect::new(0.0, 0.0, 200.0, 200.0));
        let state = FormState {
            dropdown_open: Some(field_id),
            ..FormState::default()
        };
        let popups = Interactive::popups(&f, &state, &pixel_layout);
        assert_eq!(popups.len(), 1);
        let popup = &popups[0];
        let content_rect = Rect::new(0.0, 0.0, popup.size.width, popup.size.height);

        // A backend's own line height at paint time (unrelated to the
        // form's 28px row pitch at `editor_line_height() == 20.0`) must
        // not change how many rows the content lays out.
        let paint_ctx = LayoutCtx::new(13.0, 7.0, false);
        let layout =
            crate::primitive::DynWidget::layout(popup.content.as_ref(), &paint_ctx, content_rect);
        let rows = popup.content.sub_regions(layout.as_ref());
        assert_eq!(
            rows.len(),
            3,
            "every row the popup was sized for must lay out"
        );
        for (rect, _) in &rows {
            assert_eq!(rect.height, pixel_layout.row_height);
        }
        let total_height: f32 = rows.iter().map(|(r, _)| r.height).sum();
        assert_eq!(
            total_height, content_rect.height,
            "rows fill the popup with no blank strip"
        );
    }

    /// A press on the open list's 2nd or 3rd row commits that option,
    /// exactly as if Up/Down had moved there.
    #[test]
    fn a_press_on_the_second_or_third_row_commits_it() {
        let field_id = WidgetId::new("env");
        let dropdown = FieldKind::Dropdown {
            options: three_options(),
            selected_idx: 0,
        };
        let mut f = one_field_form("env", dropdown);
        f.focused_field = Some(field_id);
        f.has_focus = true;

        let row_click = |idx: u64| RoutedEvent::PopupEvent {
            popup: DROPDOWN_OPTIONS,
            event: Box::new(RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::MouseButton::Left),
                sub: Some(SubTarget(idx)),
                local: Point::new(0.0, 0.0),
                mods: Default::default(),
            }),
        };

        let layout = Primitive::layout(
            &f,
            &LayoutCtx::new(20.0, 10.0, false),
            Rect::new(0.0, 0.0, 200.0, 200.0),
        );
        let mut state = FormState::default();
        let second = crate::compose::widget_host::with_cx(field_id, Units::Pixels, |cx| {
            Interactive::handle(&f, &mut state, &row_click(1), &layout, cx)
        })
        .0;
        assert_eq!(
            second,
            Handled::Event(FormEvent::DropdownChanged {
                id: field_id,
                selected_idx: 1,
            })
        );
        let third = crate::compose::widget_host::with_cx(field_id, Units::Pixels, |cx| {
            Interactive::handle(&f, &mut state, &row_click(2), &layout, cx)
        })
        .0;
        assert_eq!(
            third,
            Handled::Event(FormEvent::DropdownChanged {
                id: field_id,
                selected_idx: 2,
            })
        );
    }

    /// A wheel notch over the open option list moves the focused
    /// `Dropdown` field's choice the same way Up/Down already does — the
    /// mouse-only path to an option past the popup's visible window.
    #[test]
    fn a_wheel_notch_over_the_popup_moves_the_choice() {
        let field_id = WidgetId::new("env");
        let dropdown = FieldKind::Dropdown {
            options: three_options(),
            selected_idx: 0,
        };
        let mut f = one_field_form("env", dropdown);
        f.focused_field = Some(field_id);
        f.has_focus = true;

        let wheel = |dy: f32| RoutedEvent::PopupEvent {
            popup: DROPDOWN_OPTIONS,
            event: Box::new(RoutedEvent::Wheel {
                dx: 0.0,
                dy,
                local: Point::new(0.0, 0.0),
                mods: Default::default(),
            }),
        };

        let layout = Primitive::layout(
            &f,
            &LayoutCtx::new(20.0, 10.0, false),
            Rect::new(0.0, 0.0, 200.0, 200.0),
        );
        let mut state = FormState::default();
        let moved = crate::compose::widget_host::with_cx(field_id, Units::Pixels, |cx| {
            Interactive::handle(&f, &mut state, &wheel(-1.0), &layout, cx)
        })
        .0;
        assert_eq!(
            moved,
            Handled::Event(FormEvent::DropdownChanged {
                id: field_id,
                selected_idx: 1,
            })
        );
    }
}

/// Event parity's assistive-technology leg for [`Form`]: an
/// [`crate::a11y::A11yAction::Click`] on a form whose focused field is a
/// toggle flips it with exactly the event a click on that row produces on
/// the `TuiDriver` leg (`tests/palette_form_event_parity.rs`) and the
/// binding-host leg (`quadraui-binding-core`'s engine tests).
#[cfg(test)]
mod event_parity_tests {
    use super::*;
    use crate::types::StyledText;

    fn form() -> Form {
        Form {
            id: WidgetId::new("settings"),
            fields: vec![FormField {
                id: WidgetId::new("notify"),
                label: StyledText::plain("Notify"),
                kind: FieldKind::Toggle { value: false },
                hint: StyledText::default(),
                disabled: false,
                validation: None,
                label_position: None,
                label_align: None,
                label_width: None,
                tab_index: None,
                control_width: None,
                min_control_width: None,
                row_align: None,
            }],
            focused_field: Some(WidgetId::new("notify")),
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        }
    }

    #[test]
    fn route_widget_action_click_matches_the_toggle_click_parity_event() {
        let f = form();
        let id = f.id;
        let mut tree = crate::frame_tree::FrameTree::new();
        tree.push(id, crate::Rect::new(2.0, 1.0, 30.0, 10.0), Box::new(f));
        let mut states = crate::widget_state::WidgetStateStore::new();
        let ctx = crate::primitive::LayoutCtx::new(1.0, 1.0, false);
        let events = crate::a11y::route_widget_action(
            &tree,
            &mut states,
            &ctx,
            id,
            crate::a11y::A11yAction::Click,
        );
        assert_eq!(
            events,
            vec![crate::UiEvent::Form(
                id,
                FormEvent::ToggleChanged {
                    id: WidgetId::new("notify"),
                    value: true
                }
            )]
        );
    }
}
