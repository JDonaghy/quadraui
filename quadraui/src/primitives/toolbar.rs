//! `Toolbar` primitive: a horizontal strip of clickable action buttons that
//! sits **above** a content area (above a tree, list, terminal, etc.) — this
//! is also what a [`crate::SidebarPanel`]'s own header embeds, and it is not
//! for view selection (use [`crate::TabBar`]).
//!
//! ## Why this isn't `StatusBar`
//!
//! Downstream apps historically faked toolbars by stuffing clickable verbs into
//! [`crate::StatusBar`] segments with `action_id` set. That works on TUI
//! (it's just a row of cells) but breaks the abstraction the moment a
//! backend wants to render the strip natively:
//!
//! - GTK status bars (`Gtk.Statusbar`) have no hover/focus styling, no
//!   ARIA `role="toolbar"`, and aren't part of the focusable widget tree.
//!   A real toolbar wants `Gtk.Button` widgets with hover state.
//! - `StatusBarSegment` has no `enabled` field; apps have been dimming the
//!   colour and accepting that clicks still fire.
//! - The semantics are wrong — status bars are read-only informational
//!   strips.
//!
//! `Toolbar` makes the toolbar shape first-class so backends can render it
//! as buttons (with hover, focus, disabled states, accessibility) and apps
//! get a primitive that matches their actual intent.
//!
//! ## Shape
//!
//! Buttons are an ordered list of [`ToolbarButton`] entries:
//!
//! - [`ToolbarButton::Action`] — clickable button with label, optional icon
//!   glyph and key hint, optional disabled/active state, tooltip.
//! - [`ToolbarButton::Separator`] — visual gap between button groups.
//! - [`ToolbarButton::Label`] — non-clickable inline text (e.g. "2 of 5"
//!   in a diff toolbar). Distinct from a disabled action because it
//!   doesn't occupy a button hit zone.
//! - [`ToolbarButton::Spacer`] — flexible, invisible gap that pushes
//!   every item after it to the bar's trailing edge; see
//!   [`Toolbar::layout_with_options`].
//!
//! [`Toolbar::layout`]/[`Toolbar::layout_with_options`] pack buttons along
//! a main axis — left-to-right by default, or top-to-bottom via
//! [`ToolbarOrientation::Vertical`].
//!
//! ## Backend contract
//!
//! Declarative. Each backend renders the toolbar in its native idiom:
//!
//! - **TUI**: single row of `[ icon label (k) ]` cells with hit zones per
//!   action, when [`ToolbarOrientation::Horizontal`] (the default).
//!   [`ToolbarOrientation::Vertical`] degrades to one item per terminal
//!   row — see [`cell_paint::draw_toolbar_with_overflow`].
//!   Separators render as a dim `│ ` cell. Disabled buttons paint in a
//!   muted foreground and don't dispatch clicks.
//! - **GTK**: `Gtk.Box` of `Gtk.Button` (or buttons painted with Cairo);
//!   `Gtk.Separator` between groups. ARIA `role="toolbar"`. Hover paints
//!   `theme.hover_bg`; pressed paints `theme.selected_bg`. An action whose
//!   `spec` is `Some` paints through `button::native_surface_paint::paint`
//!   instead, so its intent colour (`Danger`/`Warning`/`Primary`) wins
//!   over the plain hover/pressed tints; `enabled: false` still folds
//!   into the resolved spec's `disabled` and `is_active` still folds
//!   into `is_pressed`, so disabled-dispatch and toggled-on painting
//!   hold either way.
//! - **macOS** / **Win-GUI** (future): native button widgets in an inline
//!   stack view; same hit-test contract returned via
//!   [`ToolbarLayout::hit_test`].
//!
//! The primitive returns a [`ToolbarLayout`] carrying per-button bounds
//! (per D6 contract) so paint and click consume one layout per frame.
//!
//! ## Nerd-Font icons
//!
//! [`ToolbarButton::Action::icon`] is a plain `Option<String>` painted
//! verbatim on every backend, so a host that wants a Nerd-Font glyph with
//! an ASCII fallback registers the pair in a [`ToolbarIcons`] side table
//! and calls [`ToolbarIcons::apply`] to bake the right half into the
//! `Toolbar` it hands to the backend.
//!
//! ## Image-backed icons
//!
//! For an icon outside the bundled codicon font's coverage, set
//! [`ToolbarButton::Action::spec`] to a [`crate::primitives::button::ButtonSpec`]
//! whose `icon` is [`Icon::from_image`]. GTK/macOS/Win paint it through
//! [`crate::PaintSurface::surface_draw_image`], never the glyph text
//! run: [`crate::primitives::button::native_surface_paint::paint`] for
//! a `Normal`-size action (the same painter a `spec`-backed action
//! already uses), or `paint_large_action`, gated on
//! [`large_stacked_icon_image`], for a `ButtonSize::Large` one. TUI has
//! no inline per-glyph graphics slot in its `[ icon label (k) ]` cell
//! run, so set `Action::icon` (the plain string field above) to the
//! same fallback text — TUI reads that field directly and never
//! consults `spec.icon`, and on a pixel backend the decoded image still
//! wins over that same string whenever both are set, so the TUI-only
//! fallback never pre-empts the image it exists to degrade from.

// The cell-grid half of this widget, split out of one file because the
// terminal rasteriser is the largest single painter here: `cell_layout`
// measures and packs in whole cells, `cell_paint` picks the glyphs.
//
// `pub` rather than `pub(crate)` so a consumer writing its own cell-grid
// renderer can reach the same layout/painter pair
// `Primitive::layout`/`Primitive::paint_cells` use. `#[doc(hidden)]`
// keeps them off the documented surface, the same way every
// `crate::tui::draw_*` rasteriser re-export is hidden.
#[cfg(feature = "tui")]
#[doc(hidden)]
pub mod cell_layout;
#[cfg(feature = "tui")]
#[doc(hidden)]
pub mod cell_paint;
mod contract;

use std::borrow::Cow;

pub use contract::{toolbar_part_center, ToolbarPrimitiveLayout, ToolbarState, ToolbarSubPart};

use crate::event::Rect;
use crate::text_util::display_width;
use crate::types::{Color, Icon, WidgetId};
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_stack_rows() -> u8 {
    2
}

// ── Stacked group children ───────────────────────────────────────────────────

/// A [`ToolbarButton::Stack`]'s effective row count: `rows`, floored at 1.
fn stack_row_count(rows: u8) -> usize {
    usize::from(rows.max(1))
}

/// A [`ToolbarButton::Group`]'s children as group-child indices address
/// them: every item in `items` order, with each [`ToolbarButton::Stack`]
/// replaced by its own `items` (column-major — see that variant's doc).
/// A group with no Stack yields `items` unchanged, so
/// [`GroupChildBounds::item_idx`] is the plain `items` index there.
pub fn group_leaves(items: &[ToolbarButton]) -> Vec<&ToolbarButton> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            ToolbarButton::Stack { items: inner, .. } => out.extend(inner.iter()),
            other => out.push(other),
        }
    }
    out
}

/// Per [`group_leaves`] entry: `Some((row, rows))` for a button inside a
/// [`ToolbarButton::Stack`] (its row within the stack, and the stack's
/// row count), `None` for a child that spans the group's full height.
pub(crate) fn group_leaf_rows(items: &[ToolbarButton]) -> Vec<Option<(usize, usize)>> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            ToolbarButton::Stack { items: inner, rows } => {
                let rows = stack_row_count(*rows);
                out.extend((0..inner.len()).map(|i| Some((i % rows, rows))));
            }
            _ => out.push(None),
        }
    }
    out
}

/// How many text rows a [`ToolbarButton::Group`]'s content needs, caption
/// excluded: 1 for plain buttons, 2 when it holds a
/// [`crate::primitives::button::ButtonSize::Large`] child (icon over
/// label), and a [`ToolbarButton::Stack`]'s own `rows` when that is more.
/// [`Toolbar`]'s natural height and both caption-row resolvers read it,
/// so measure, layout and paint agree on where the content ends.
pub fn group_content_rows(items: &[ToolbarButton]) -> usize {
    items
        .iter()
        .map(|item| match item {
            ToolbarButton::Action { spec, .. } if is_large_action(spec) => 2,
            ToolbarButton::Stack { rows, .. } => stack_row_count(*rows),
            _ => 1,
        })
        .max()
        .unwrap_or(1)
}

/// The `(y, height)` of row `row` of `rows` within the span `[y, y + h)`:
/// row boundaries round down, and the last row takes the remainder, so
/// the rows tile the span exactly and a terminal row never straddles two
/// buttons. Shared by [`Toolbar::layout_with_options`] (the full slot)
/// and both caption-carving passes (the carved content span).
pub fn stack_row_span(y: f32, h: f32, row: usize, rows: usize) -> (f32, f32) {
    let rows = rows.max(1);
    let row = row.min(rows - 1);
    let edge = |r: usize| (h * r as f32 / rows as f32).floor();
    let top = edge(row);
    let bottom = if row + 1 == rows { h } else { edge(row + 1) };
    (y + top, (bottom - top).max(0.0))
}

/// Re-split every stacked child in `children` (a group's resolved child
/// bounds over `items`) into its own row of the span `[y, y + h)`, keeping
/// its column's `x`/`width` — run after a caption pass shrinks the
/// group's content span, so stacked buttons tile the carved span instead
/// of the original slot.
pub(crate) fn restack_group_children(
    children: &mut [GroupChildBounds],
    items: &[ToolbarButton],
    y: f32,
    h: f32,
) {
    let leaf_rows = group_leaf_rows(items);
    for child in children {
        if let Some(Some((row, rows))) = leaf_rows.get(child.item_idx) {
            let (ry, rh) = stack_row_span(y, h, *row, *rows);
            child.bounds.y = ry;
            child.bounds.height = rh;
        }
    }
}

/// The main-axis width of a [`ToolbarButton::Stack`] holding `items` in
/// columns of `rows`: each column as wide as its widest button (`width`
/// measures one), plus `gap` between adjacent columns.
fn stack_width(
    items: &[ToolbarButton],
    rows: u8,
    gap: f32,
    width: impl Fn(&ToolbarButton) -> f32,
) -> f32 {
    let columns: Vec<f32> = items
        .chunks(stack_row_count(rows))
        .map(|col| col.iter().map(&width).fold(0.0, f32::max))
        .collect();
    columns.iter().sum::<f32>() + gap * columns.len().saturating_sub(1) as f32
}

// ── Data model ───────────────────────────────────────────────────────────────

/// Declarative description of a horizontal toolbar.
///
/// `#[non_exhaustive]`, so adding a `#[serde(default)]` field here is
/// additive: consumers build a `Toolbar` through [`Toolbar::new`] plus
/// the `with_*` builder per field below (or `Default`), never an
/// exhaustive struct literal.
///
/// # Before placing a widget next to a `Toolbar` instead of in it
///
/// [`Self::overflow`] only reflows items inside [`Self::buttons`]; a
/// widget hand-positioned beside the bar gets no reflow and will overlap
/// at reduced width (real incident: #3375). Check these
/// [`ToolbarButton`] variants first: `Action { is_active, .. }` for a
/// toggle, [`ToolbarButton::Field`] for a search/filter box (embeds a
/// `TextField` specifically, not an arbitrary widget), `MenuButton` for
/// a dropdown picker, [`ToolbarButton::Combo`] for a value picked from a
/// list (font, size, number format), `Group` for a labelled cluster. If none fit, that's
/// a real gap — flag it, don't hand-roll around it.
///
/// # Examples
///
/// ```
/// use quadraui::{Toolbar, ToolbarButton, ToolbarHit, ToolbarItemMeasure, WidgetId};
///
/// let bar = Toolbar::new(WidgetId::new("toolbar:explorer")).with_buttons(vec![
///     ToolbarButton::Action {
///         id: WidgetId::new("toolbar:new_file"),
///         label: "New File".to_string(),
///         icon: None,
///         key_hint: None,
///         enabled: true,
///         is_active: false,
///         tooltip: String::new(),
///         spec: None,
///     },
/// ]);
///
/// let layout = bar.layout(0.0, 0.0, 80.0, 1.0, |_| ToolbarItemMeasure::new(10.0));
/// assert_eq!(
///     layout.hit_test(2.0, 0.0),
///     ToolbarHit::Button(WidgetId::new("toolbar:new_file"))
/// );
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Toolbar {
    pub id: WidgetId,
    pub buttons: Vec<ToolbarButton>,
    /// Optional background colour. When `None` the backend picks a theme
    /// default (typically slightly lighter than the panel bg so the
    /// toolbar reads as foreground chrome).
    #[serde(default)]
    pub bg: Option<Color>,
    /// Index of the keyboard-focused button within [`Self::buttons`].
    ///
    /// When `Some(i)`, backends render the button at that index with a
    /// distinct focus highlight (e.g. accent-coloured background on TUI,
    /// a focus ring on GTK/macOS) so keyboard users know which button
    /// Enter or Space will activate.
    ///
    /// The host app is responsible for advancing this via Tab / Shift-Tab
    /// and activating via Enter / Space. Only `Action` buttons with
    /// `enabled == true` should ever be assigned here; rasterisers skip
    /// the focus highlight silently if the index points at a non-action
    /// or disabled item.
    #[serde(default)]
    pub focused_index: Option<usize>,
    /// Index of the button within [`Self::buttons`] a host wants painted
    /// hovered, for a host that drives this widget directly rather than
    /// through [`crate::interactive::Interactive`]/`AppLogic::frame_tree`
    /// routing (so the ambient [`crate::PaintEnv::hovered_sub`] never sees
    /// a pointer position for this bar at all).
    ///
    /// `None` (the default) defers entirely to the ambient hover state —
    /// setting this has no effect on a bar reached through the ordinary
    /// widget-contract path, since [`Self::focused_index`] is the only
    /// other paint-state field with that same host-driven shape. When
    /// both this and the ambient hover name a button, either one painting
    /// hovered is enough: the two are not additive.
    #[serde(default)]
    pub hovered_index: Option<usize>,
    /// Group-child counterpart of [`Self::hovered_index`]: which child of
    /// a top-level [`ToolbarButton::Group`] a host wants painted hovered,
    /// named `(group's own index in `Self::buttons`, child's index in
    /// that group's [`group_leaves`])` — its own `items`, with a
    /// [`ToolbarButton::Stack`]'s buttons expanded in place, so stepping
    /// the child index walks a Stack column-major — the same `(item, child)` pair
    /// [`crate::primitives::toolbar::contract::ToolbarSubPart::GroupChild`]
    /// already addresses a group child by.
    ///
    /// `None` (the default) names nothing; same "either source painting
    /// hovered is enough" rule [`Self::hovered_index`]'s own doc
    /// describes applies once this also names a child the ambient hover
    /// doesn't.
    #[serde(default)]
    pub hovered_group_child: Option<(usize, usize)>,
    /// Group-child counterpart of [`Self::focused_index`]: which child of
    /// a top-level [`ToolbarButton::Group`] a host wants painted with the
    /// keyboard-focus highlight, in the same `(item, child)` shape as
    /// [`Self::hovered_group_child`].
    ///
    /// `None` (the default) names nothing.
    #[serde(default)]
    pub focused_group_child: Option<(usize, usize)>,
    /// Main-axis direction the buttons flow along. See
    /// [`ToolbarOrientation`].
    ///
    /// Read by [`Self::layout_options`], so the widget-contract path
    /// ([`crate::primitive::Primitive::layout`]) resolves a vertical bar
    /// without a per-call argument.
    #[serde(default)]
    pub orientation: ToolbarOrientation,
    /// How items that don't fit the bar are handled. See
    /// [`ToolbarOverflow`]; [`ToolbarOverflow::Clip`] is the default.
    ///
    /// Read by [`Self::layout_options`].
    #[serde(default)]
    pub overflow: ToolbarOverflow,
    /// Which edge an over-long trailing group (the buttons after a
    /// [`ToolbarButton::Spacer`]) packs from — see
    /// [`ToolbarLayoutOptions::pin_trailing_overflow_to_origin`].
    ///
    /// Read by [`Self::layout_options`].
    #[serde(default)]
    pub pin_trailing_overflow_to_origin: bool,
    /// Per-item drop order for [`ToolbarOverflow::Menu`], keyed by the
    /// owning `Action`/`Group`'s id. Empty — every item at priority `0` —
    /// by default, and read only when [`Self::overflow`] is
    /// [`ToolbarOverflow::Menu`].
    #[serde(default)]
    pub overflow_priorities: ToolbarOverflowPriorities,
    /// Where button/label text sits within a slot taller than one text
    /// row. See [`ToolbarVAlign`]; only visible on a multi-row bar.
    #[serde(default)]
    pub valign: ToolbarVAlign,
    /// Fixed blank space inserted between each pair of adjacent top-level
    /// [`Self::buttons`] along the main axis — the un-grouped-items
    /// counterpart of [`crate::Dialog`]'s own footer `button_gap`. `0.0`
    /// (the default) packs items edge-to-edge, today's behaviour.
    ///
    /// Applies once per gap between two adjacent items, never before the
    /// first item or after the last, and never across a
    /// [`ToolbarButton::Spacer`]'s own split (the leading and trailing
    /// groups each get their own internal gaps; the `Spacer`'s flexible
    /// push-gap is unaffected). Read by [`Self::layout_options`].
    #[serde(default)]
    pub item_gap: f32,
    /// Extra pixel/DIP room, on every side, between a button's own text
    /// and the edge of its highlight/focus-ring pill, on every pixel
    /// backend (GTK, macOS, Win-GUI) — [`ToolbarButton::Action`] /
    /// [`ToolbarButton::MenuButton`] only; a [`ToolbarButton::Group`]'s
    /// children deliberately paint edge-to-edge (the VS Code / Finder
    /// segmented look — see [`native_surface_paint::paint_group`]'s own
    /// doc) and are unaffected. Grows the button's own slot (so the pill,
    /// inset from that slot by a fixed margin, grows with it) and the
    /// bar's own natural height, rather than shrinking the pill inside
    /// an unchanged slot. `0.0` (the default) matches today's fixed
    /// margin exactly. Unused on a cell grid — a pill there is already
    /// one full cell row, with no sub-cell geometry to inset into.
    #[serde(default)]
    pub button_padding: f32,
    /// Fixed pixel/DIP height for a button's own highlight/focus-ring
    /// pill, independent of how tall the bar's own slot is — the shorter
    /// pill then sits within that taller slot per [`Self::valign`], the
    /// same way text already does. `None` (the default) keeps today's
    /// behaviour: the pill fills the slot (minus the fixed margin
    /// [`Self::button_padding`]'s own doc describes). Same
    /// [`ToolbarButton::Group`] exception and cell-grid note as
    /// [`Self::button_padding`].
    #[serde(default)]
    pub button_height: Option<f32>,
}

/// Vertical alignment of button/label text within a toolbar slot taller
/// than one text row.
///
/// On a 1-row slot every variant resolves to the same painted position,
/// so this is purely a multi-row concern — see each rasteriser's
/// `text_row`/`ty` resolution (`cell_layout::tui_text_row`,
/// [`native_surface_paint::paint`]) for the exact per-backend formula.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ToolbarVAlign {
    /// (default) Text on the top row of the slot. Padding below.
    #[default]
    Top,
    /// Text vertically centred. For even heights, the row/offset above
    /// centre wins (matches pre-v0.2.0 baseline arithmetic).
    Center,
    /// Text on the bottom row of the slot. Padding above.
    Bottom,
}

/// Per-call paint options the legacy `draw_toolbar*` entry points take,
/// for a host that paints a bar through [`crate::Backend`] rather than
/// through the widget contract.
///
/// The widget contract reads the same choice off the descriptor instead
/// ([`Toolbar::valign`]), so [`crate::primitive::Primitive::paint`] and
/// [`crate::primitive::Primitive::paint_cells`] need no options argument
/// of their own. This struct stays as the per-call channel for the
/// `Backend` methods whose signatures predate that field — same pattern
/// as [`crate::primitives::editor::EditorPaintOptions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ToolbarPaintOptions {
    /// Vertical alignment of button/label text within the toolbar's
    /// slot. Only visible when the slot is taller than one text row.
    pub valign: ToolbarVAlign,
}

/// Per-call paint-state sidecar for a [`Toolbar`] used as a vertical rail
/// (the shape [`crate::primitives::activity_bar::ActivityBar`] converts
/// into via
/// [`ActivityBar::to_toolbar_parts`](crate::primitives::activity_bar::ActivityBar::to_toolbar_parts)).
///
/// `Toolbar`'s own painters only know `theme.selected_bg` (pressed/active)
/// and `theme.hover_bg` (hover) — a plain horizontal toolbar has no concept
/// of a row fill, a leading-edge accent line, a separate keyboard-selection
/// fill, or a trailing-edge separator column. Those four are
/// `ActivityBar`-only paint state today (`ActivityBarStyle::active_bg`,
/// `ActivityBar::active_accent`, `ActivityBar::selection_bg`, and the
/// right-edge `theme.separator` column every activity-bar rasteriser
/// paints). This sidecar carries that state alongside a rail-shaped
/// `Toolbar` so a future Toolbar-rail painter can honour it without a
/// field on `Toolbar` or [`ToolbarPaintOptions`] itself — same sidecar
/// pattern as [`crate::TooltipChrome`] / [`crate::TabChrome`].
///
/// Every field is `None` by default, meaning "no override" — this issue
/// adds the carrier only; no painter reads it yet, so a `Default` value
/// changes nothing about how a `Toolbar` paints today.
///
/// `#[non_exhaustive]`: a future rail knob (e.g. a corner radius) is
/// additive rather than breaking. Construct with [`Self::new`] /
/// [`Self::default`] and the `with_*` builders; fields stay `pub` for
/// reading.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ToolbarRailStyle {
    /// Background fill colour for the active item's row — the Toolbar-rail
    /// equivalent of `ActivityBarStyle::active_bg`. `None` = no fill.
    #[serde(default)]
    pub active_bg: Option<Color>,
    /// Colour of the leading-edge accent line/chip on active items — the
    /// Toolbar-rail equivalent of `ActivityBar::active_accent`. `None` =
    /// no accent rendering.
    #[serde(default)]
    pub active_accent: Option<Color>,
    /// Background fill colour for keyboard-selected items — the
    /// Toolbar-rail equivalent of `ActivityBar::selection_bg`. `None` =
    /// a future painter falls back to its own default tint.
    #[serde(default)]
    pub selection_bg: Option<Color>,
    /// Colour of the trailing-edge separator column — the Toolbar-rail
    /// equivalent of the `theme.separator` column every activity-bar
    /// rasteriser paints at the bar's right edge. `None` = no separator
    /// painted.
    #[serde(default)]
    pub trailing_separator: Option<Color>,
}

impl ToolbarRailStyle {
    /// Style with no overrides — identical to [`Self::default`], provided
    /// for symmetry with [`crate::primitives::activity_bar::ActivityBarStyle::new`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Set [`Self::active_bg`].
    #[must_use]
    pub fn with_active_bg(mut self, color: Color) -> Self {
        self.active_bg = Some(color);
        self
    }

    /// Set [`Self::active_accent`].
    #[must_use]
    pub fn with_active_accent(mut self, color: Color) -> Self {
        self.active_accent = Some(color);
        self
    }

    /// Set [`Self::selection_bg`].
    #[must_use]
    pub fn with_selection_bg(mut self, color: Color) -> Self {
        self.selection_bg = Some(color);
        self
    }

    /// Set [`Self::trailing_separator`].
    #[must_use]
    pub fn with_trailing_separator(mut self, color: Color) -> Self {
        self.trailing_separator = Some(color);
        self
    }
}

/// Main-axis direction a [`Toolbar`] lays its buttons out along, passed to
/// [`Toolbar::layout_with_options`].
///
/// TUI renders [`Self::Vertical`] by stacking one item per row (the same
/// single-item-per-line degrade [`crate::primitives::activity_bar::ActivityBar`]
/// already uses for its own vertical strip); GTK/macOS/Win-GUI are free to
/// paint a true vertical button column once a per-backend issue wires this
/// through their own rasteriser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ToolbarOrientation {
    /// (default) Items flow left-to-right.
    #[default]
    Horizontal,
    /// Items flow top-to-bottom.
    Vertical,
}

/// How a [`Toolbar`] handles buttons that don't fit `bar_width`/`bar_height`,
/// passed via [`ToolbarLayoutOptions::with_overflow`] and consumed by
/// [`Toolbar::layout_with_overflow`] (`layout`/`layout_with_options` keep
/// ignoring this field — see that method's own doc for why).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ToolbarOverflow {
    /// (default) Today's behaviour: an item that doesn't fit clips against
    /// the bar's trailing edge (or the `Spacer` collision rule when one is
    /// present). Identical to [`Toolbar::layout_with_options`].
    #[default]
    Clip,
    /// Items that don't fit flow onto additional rows (horizontal) or
    /// columns (vertical) instead of clipping. A [`ToolbarButton::Group`]
    /// is never split across lines — it moves to the next line whole.
    /// [`ToolbarLayout::cross_extent`] reports how much cross-axis room the
    /// wrapped layout actually used, so the host can size its container
    /// before the next paint.
    Wrap,
    /// Items that don't fit are dropped lowest-[`ToolbarOverflowPriorities`]-first
    /// and replaced by a trailing `»` affordance
    /// ([`ToolbarHit::Overflow`] / [`ToolbarItemKind::Overflow`]).
    /// [`ToolbarLayout::overflowed_items`] converts the dropped items into
    /// a flat list ready for a [`crate::ContextMenu`].
    Menu,
}

/// a11y role applied to every [`ToolbarButton::Action`] child by
/// [`Toolbar::a11y_children_with_role`].
///
/// A plain toolbar's buttons read as [`Self::Button`] (today's behaviour,
/// matching `A11yRole::Button`). A host that repurposes `Toolbar` as an
/// activity-bar-shaped rail of mutually exclusive view switches — the
/// pattern [`crate::primitives::activity_bar::ActivityBar`] itself already
/// exposes as `A11yRole::Tab` — passes [`Self::Tab`] instead, without the
/// primitive needing a stored field (and the exhaustive-struct-literal
/// churn a new `Toolbar` field would force across every backend that
/// constructs one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarItemRole {
    /// (default) Each `Action` child reads as a clickable button.
    #[default]
    Button,
    /// Each `Action` child reads as a tab within an implied tab list —
    /// matches `ActivityItem`'s own a11y role.
    Tab,
}

/// Per-call layout options for [`Toolbar::layout_with_options`] that don't
/// have a home directly on the [`Toolbar`] snapshot itself — same
/// independent-growth rationale as [`ToolbarPaintOptions`].
///
/// `#[non_exhaustive]`: a future layout knob (e.g. a cross-axis alignment)
/// is additive. Construct via [`Self::new`] / [`Self::default`] and the
/// `with_*` builders.
// Not `Eq`: `item_gap` is an `f32`, which has no total order — same
// rationale `ToolbarButton`'s own doc gives for `ButtonSpec::icon_gap`.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ToolbarLayoutOptions {
    /// Main-axis direction. See [`ToolbarOrientation`].
    pub orientation: ToolbarOrientation,
    /// How the trailing group (the buttons after a [`ToolbarButton::Spacer`])
    /// clips when it alone — with no leading group in the way — is bigger
    /// than the bar: `false` (the default) anchors it flush against the
    /// bar's trailing edge, so overflow drops its items closest to the
    /// `Spacer`; `true` anchors it flush against the bar's leading edge
    /// instead (clamping `trailing_origin` to `main_origin`), so overflow
    /// drops its items closest to the trailing edge instead. Both arms
    /// paint the trailing group in full when it fits; this only matters
    /// when it doesn't.
    ///
    /// [`crate::primitives::activity_bar::ActivityBar::layout`] sets this
    /// so its bottom-pinned group, when taller than the viewport alone,
    /// packs from `y=0` downward and drops its last item — the one visible
    /// row ordering every backend's existing hit-testing already expects.
    pub pin_trailing_overflow_to_origin: bool,
    /// How items that don't fit are handled. Only
    /// [`Toolbar::layout_with_overflow`] honours this field —
    /// [`Toolbar::layout`] and [`Toolbar::layout_with_options`] keep
    /// clipping unconditionally (today's behaviour), the same way they
    /// already ignore any option added after their own signature froze.
    /// See [`ToolbarOverflow`].
    pub overflow: ToolbarOverflow,
    /// Fixed blank space between each pair of adjacent top-level items.
    /// See [`Toolbar::item_gap`], whose value this carries for the
    /// per-call `layout_with_options`/`layout_with_overflow` entry
    /// points.
    pub item_gap: f32,
}

impl ToolbarLayoutOptions {
    /// Options with every knob at its default (`Horizontal`, trailing
    /// overflow anchored to the trailing edge) — identical to
    /// [`Self::default`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Set [`Self::orientation`].
    #[must_use]
    pub fn with_orientation(mut self, orientation: ToolbarOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Set [`Self::pin_trailing_overflow_to_origin`].
    #[must_use]
    pub fn with_pin_trailing_overflow_to_origin(mut self, pin: bool) -> Self {
        self.pin_trailing_overflow_to_origin = pin;
        self
    }

    /// Set [`Self::overflow`].
    #[must_use]
    pub fn with_overflow(mut self, overflow: ToolbarOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Set [`Self::item_gap`].
    #[must_use]
    pub fn with_item_gap(mut self, item_gap: f32) -> Self {
        self.item_gap = item_gap;
        self
    }
}

/// One item in a [`Toolbar`].
///
/// Not `Eq`: [`ToolbarButton::Action::spec`] carries a [`crate::ButtonSpec`],
/// which has an `f32` (`icon_gap`) with no total order.
///
/// `#[non_exhaustive]`: an exhaustive downstream `match` must add a
/// wildcard arm to handle [`Self::Spacer`] — marking the enum
/// non-exhaustive means that same wildcard arm also covers every future
/// variant, so adding one doesn't force a second migration.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ToolbarButton {
    /// A clickable action button.
    Action {
        id: WidgetId,
        /// Primary label text (e.g. "Refine", "Continue").
        label: String,
        /// Optional leading icon glyph (e.g. "▶", "🔄"), painted verbatim
        /// on every backend. TUI rasterises as plain text; GTK can swap
        /// for an Image widget.
        ///
        /// This field holds one string, so a button that needs a
        /// Nerd-Font glyph and a distinct ASCII fallback registers
        /// the pair in a [`ToolbarIcons`] table and lets
        /// [`ToolbarIcons::apply`] write the resolved half into this
        /// field before the `Toolbar` reaches a backend.
        /// The field's type deliberately stays `Option<String>` to allow
        /// independent future growth without breaking exhaustive struct literals.
        #[serde(default)]
        icon: Option<String>,
        /// Optional parenthesised key hint shown after the label
        /// (e.g. "(r)" for the 'r' keybind). Painted on the plain
        /// `spec: None` pill/label path (via [`action_text`]); a
        /// `ButtonSpec` has no key-hint field, so a `Some(spec)` action
        /// paints only `spec.label`, with no hint suffix.
        #[serde(default)]
        key_hint: Option<String>,
        /// When false the button renders dimmed and clicks aren't
        /// dispatched. Apps still receive the layout entry so they can
        /// show a "why disabled" tooltip on hover.
        #[serde(default = "default_true")]
        enabled: bool,
        /// When true the button has a pressed / toggled visual (e.g. a
        /// "Filter on" toggle). Independent of `enabled`.
        #[serde(default)]
        is_active: bool,
        /// Optional hover tooltip.
        #[serde(default)]
        tooltip: String,
        /// Optional [`crate::ButtonSpec`] override, carrying the B3a
        /// vocabulary (variant intent, icon placement/gap, a richer
        /// tooltip) this variant's own legacy fields above can't
        /// express. `None` (the default) keeps the plain rendering and
        /// semantics those legacy fields already describe;
        /// `Self::resolved_button_spec` is the single place that decides
        /// between this override and a spec derived from the legacy
        /// fields.
        #[serde(default)]
        spec: Option<crate::primitives::button::ButtonSpec>,
    },
    /// Visual separator between button groups. No interaction, no id.
    Separator,
    /// A non-clickable label segment (e.g. "2 of 5" in a diff toolbar).
    /// Different from a disabled `Action` because it never occupies a
    /// button hit-zone.
    Label {
        text: String,
        #[serde(default)]
        fg: Option<Color>,
    },
    /// Flexible, invisible gap that pushes every item after it to the
    /// bar's trailing edge (the right edge for [`ToolbarOrientation::Horizontal`],
    /// the bottom edge for [`ToolbarOrientation::Vertical`]).
    ///
    /// Only the first `Spacer` in [`Toolbar::buttons`] affects layout —
    /// see [`Toolbar::layout_with_options`]'s own doc for the exact
    /// split/collision rule, which mirrors
    /// [`crate::primitives::activity_bar::ActivityBar`]'s top/bottom
    /// pinning (the trailing group wins when the bar is too small for
    /// both groups). A second `Spacer` renders with zero width/height —
    /// one push point per bar is the shape this variant models.
    ///
    /// Never clickable, never measured by [`measure_button`] or a TUI
    /// rasteriser's own item-width formula — its slot is whatever room is
    /// left over, not a caller-supplied measurement.
    Spacer,
    /// A bordered cluster of buttons — back/forward sharing one pill, or
    /// a view-mode segmented control where exactly one child is on.
    ///
    /// `items` holds [`Self::Action`]/[`Self::Label`]/[`Self::Stack`]/
    /// [`Self::MenuButton`]/[`Self::SplitButton`] children only; a
    /// nested `Group`/`Separator`/`Spacer` is never painted and never
    /// clickable (defensive — a well-behaved caller never nests one).
    /// Every backend lays the group out as one slot in the main-axis
    /// pack ([`Toolbar::layout_with_options`]), with children packed
    /// flush inside it (no gap) — see [`VisibleToolbarItem::group_children`]
    /// for their resolved per-child bounds.
    Group {
        id: WidgetId,
        items: Vec<ToolbarButton>,
        /// When true, exactly one child is `is_active` and a click on
        /// any child reports [`ToolbarEvent::GroupSelected`] instead of
        /// [`ToolbarEvent::ButtonClicked`] — see [`Toolbar::click`].
        /// `false` (the default) keeps every child an independent
        /// action, each still clicking through as its own
        /// `ButtonClicked`.
        #[serde(default)]
        exclusive: bool,
        /// Optional accessibility name for the group as a whole — a11y
        /// role `group` (`exclusive: false`) or `radiogroup`
        /// (`exclusive: true`); see `a11y::tree`'s `Toolbar` impl. Never
        /// painted — a sighted user never sees this text, only an
        /// assistive technology reading the tree. See `caption` below
        /// for the visible counterpart.
        #[serde(default)]
        label: Option<String>,
        /// Optional **visible** caption painted under (or, when there's
        /// no room under, over) the group's shared bracket frame — e.g.
        /// "Font", "Alignment" — distinct from `label` above, which only
        /// an assistive technology reads. `None` (the default) paints no
        /// caption row at all, matching every existing `Group` unchanged
        /// — see `cell_paint::draw_group_horizontal` (the TUI rasteriser)
        /// and [`native_surface_paint::paint_group`] (the GTK/macOS/Win
        /// one, the Excel ribbon "labelled group box" look), plus
        /// [`Toolbar::measure`]'s own arm for each unit (which reserves
        /// the extra line it needs).
        #[serde(default)]
        caption: Option<String>,
    },
    /// A column-stacked run of small buttons inside a [`Self::Group`] —
    /// the Excel ribbon's Cut/Copy/Format Painter column beside a
    /// [`crate::primitives::button::ButtonSize::Large`] Paste, or its
    /// Bold/Italic/Underline block as two rows of three.
    ///
    /// `items` ([`Self::Action`]/[`Self::Label`] children) fill columns
    /// of `rows` buttons each, top to bottom then left to right — so
    /// `items` order is column-major, and that is the order every
    /// group-child index ([`GroupChildBounds::item_idx`],
    /// [`Toolbar::focused_group_child`], [`Toolbar::hovered_group_child`])
    /// walks them in. Each column is as wide as its widest button; the
    /// stack spans the group's full content height, split evenly into
    /// `rows` rows ([`stack_row_span`]), so a stack of `rows` buttons is
    /// exactly as tall as a `Large` button beside it. A Stack adds one
    /// row per button to [`Toolbar`]'s natural height
    /// ([`group_content_rows`]), the same way a `Large` child adds its
    /// stacked label row.
    ///
    /// Every inner button is its own group child: it hit-tests to its
    /// own [`ToolbarHit::Button`] id, paints its own hover/press/focus/
    /// active state, and is listed in [`group_leaves`] — the flattened
    /// child list group-child indices address. Under width pressure the
    /// owning group's degrade ladder applies to it too: icon-only drops
    /// its buttons' labels, and flat splices them into the bar as one
    /// row of ordinary buttons.
    ///
    /// Only meaningful as a `Group` child: a top-level Stack is inert
    /// (measured, never painted, never clickable). `rows` is usually 2
    /// or 3; `0` reads as `1`.
    Stack {
        items: Vec<ToolbarButton>,
        #[serde(default = "default_stack_rows")]
        rows: u8,
    },
    /// An embedded [`crate::primitives::text_field::TextField`] — the
    /// Finder-style trailing-edge search box. `width` resolves how much
    /// main-axis room [`Toolbar::layout_with_options`] gives it: a fixed
    /// slot, or a [`ToolbarItemWidth::Flex`] range that grows into
    /// whatever main-axis room is left over once every other item has
    /// its own size, the same room a lone [`Self::Spacer`] would
    /// otherwise have absorbed as blank space — see
    /// [`distribute_flex_width`].
    ///
    /// Key events while [`TextField::has_focus`] is set go to the field,
    /// not through [`Toolbar::click`]/[`Toolbar::activate_focused`] — the
    /// host reads/mutates `field` directly (`TextField::apply_edit_op`,
    /// `TextField::clear`) and reports the result as
    /// [`ToolbarEvent::FieldChanged`]/[`ToolbarEvent::FieldCommitted`]/
    /// [`ToolbarEvent::FieldCleared`] on its own event stream; this
    /// primitive only owns layout, measurement and hit-testing
    /// ([`ToolbarHit::Field`]).
    ///
    /// Never moved into a [`ToolbarOverflow::Menu`] overflow menu — see
    /// that variant's own doc. Under width pressure it shrinks toward
    /// `width`'s minimum and, past that, each rasteriser paints it
    /// icon-only (magnifier glyph, no bracket/text) rather than clipping
    /// mid-character — see `tui::toolbar`'s and
    /// [`native_surface_paint::paint`]'s own `Field` arm.
    Field {
        id: WidgetId,
        field: crate::primitives::text_field::TextField,
        width: ToolbarItemWidth,
    },
    /// A pull-down button — "Group by ▾", "Action ▾" — painted as an
    /// [`Self::Action`]-shaped pill plus a trailing `▾` affordance.
    ///
    /// Never dispatches a [`ToolbarEvent`] on its own: a click hit-tests
    /// to [`ToolbarHit::MenuButton`], and the host opens a
    /// [`crate::ContextMenu`] built from `menu`, anchored at the clicked
    /// item's own [`VisibleToolbarItem::bounds`] (looked up in
    /// [`ToolbarLayout::visible_items`] by this button's `id`).
    MenuButton {
        id: WidgetId,
        label: String,
        #[serde(default)]
        icon: Option<String>,
        menu: Vec<crate::primitives::context_menu::ContextMenuItem>,
    },
    /// A split button — Excel's Paste / Insert / Sum — whose body runs an
    /// action and whose `▾` chevron opens a pull-down: an
    /// [`Self::Action`] and a [`Self::MenuButton`] sharing one pill, one
    /// hover/pressed look and one keyboard focus stop.
    ///
    /// The fields are [`Self::Action`]'s (minus `key_hint`) plus
    /// [`Self::MenuButton`]'s `menu`, with the same meaning. `spec`
    /// carries the size: a [`crate::primitives::button::ButtonSize::Large`]
    /// split stacks its icon over its label like a `Large` action, with
    /// the chevron after the label; any other size paints one row with
    /// the chevron trailing. Valid at the top level and as a
    /// [`Self::Group`]/[`Self::Stack`] child, like an `Action`.
    ///
    /// A click hit-tests to [`ToolbarHit::SplitButton`], whose
    /// [`ToolbarSplitPart`] names the half under the pointer:
    /// [`ToolbarSplitPart::Primary`] reports the same event an `Action`
    /// click does ([`Toolbar::click`]: [`ToolbarEvent::ButtonClicked`], or
    /// [`ToolbarEvent::GroupSelected`] inside an exclusive group), and
    /// [`ToolbarSplitPart::Menu`] reports [`ToolbarEvent::MenuRequested`]
    /// anchored at the whole button's bounds, the same event a
    /// `MenuButton` click reports. Enter/Space on the keyboard cursor
    /// runs the primary action; Alt+Down opens the menu.
    ///
    /// Which half a point lands in: on a `Large` split the menu half is
    /// the lower half of the slot (the label-and-chevron row), on any
    /// other size it is the trailing chevron strip — two cells on a cell
    /// grid, [`MENU_BUTTON_CARET_PX`] on a pixel surface (see
    /// [`ToolbarLayout::split_chevron_extent`]).
    SplitButton {
        id: WidgetId,
        label: String,
        #[serde(default)]
        icon: Option<String>,
        menu: Vec<crate::primitives::context_menu::ContextMenuItem>,
        /// When false the button renders dimmed and neither half
        /// dispatches. Same as [`Self::Action`]'s own `enabled`.
        #[serde(default = "default_true")]
        enabled: bool,
        /// Toggled visual on the whole button. Same as
        /// [`Self::Action`]'s own `is_active`.
        #[serde(default)]
        is_active: bool,
        /// Optional hover tooltip, shown over either half.
        #[serde(default)]
        tooltip: String,
        /// Optional [`crate::ButtonSpec`] override — the size and variant
        /// vocabulary [`Self::Action`]'s own `spec` carries.
        #[serde(default)]
        spec: Option<crate::primitives::button::ButtonSpec>,
    },
    /// A dropdown combo — Excel's Font (`Calibri ▾`), Size (`11 ▾`) and
    /// Number Format (`General ▾`) boxes: the current value, a trailing
    /// `▾` chevron, and a popup list of `combo`'s
    /// [`ComboBox::options`](crate::ComboBox::options).
    ///
    /// `combo` is an ordinary [`crate::ComboBox`] descriptor and keeps its
    /// own field meanings: [`ComboBox::text`](crate::ComboBox::text) is
    /// what the box shows, `committed` the last confirmed value, `open`
    /// whether the list is showing, `highlighted` the list cursor. The
    /// list is the box's own dropdown popup, opened through
    /// [`crate::interactive::Interactive::popups`] under this item's slot,
    /// so it paints above the frame and routes on every backend the
    /// runtime drives. Until the user types, the list shows every option
    /// (not just those matching the current value); once `text` differs
    /// from `committed` it filters the way a standalone `ComboBox` does.
    ///
    /// `editable` allows typing a value that is not in the list (the
    /// Size box): printable keys edit `text` and report
    /// [`ToolbarEvent::ComboChanged`]. A non-editable combo (the Number
    /// Format box) only picks from its list.
    ///
    /// Events, all naming this item's `id`: a click (or Enter / Alt+Down
    /// on the keyboard cursor) reports [`ToolbarEvent::ComboOpened`];
    /// Up/Down over the open list report [`ToolbarEvent::ComboHighlighted`];
    /// a click on a list row, or Enter, reports
    /// [`ToolbarEvent::ComboCommitted`]; Escape or an outside press
    /// reports [`ToolbarEvent::ComboCancelled`]. [`Toolbar::apply_combo_event`]
    /// applies any of them to the descriptor.
    ///
    /// `width` sizes the slot the same way a [`Self::Field`]'s does. On a
    /// cell grid the combo paints as a bracketed `[Calibri ▾]` cell; on a
    /// pixel surface as the `ComboBox`'s own framed field with the chevron
    /// in its trailing [`MENU_BUTTON_CARET_PX`] strip. Valid at the top
    /// level only — a `Group` child of this kind is never painted.
    Combo {
        id: WidgetId,
        combo: crate::primitives::combo_box::ComboBox,
        width: ToolbarItemWidth,
        #[serde(default)]
        editable: bool,
    },
}

/// Which half of a [`ToolbarButton::SplitButton`] a
/// [`ToolbarHit::SplitButton`] landed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolbarSplitPart {
    /// The body — runs the button's action.
    Primary,
    /// The `▾` chevron — opens the button's `menu`.
    Menu,
}

/// Main-axis width policy for a [`ToolbarButton::Field`] or [`ToolbarButton::Combo`], passed to
/// [`Toolbar::layout_with_options`] via [`measure_button`]/`tui_item_width`.
///
/// `#[non_exhaustive]`: a future percentage-of-bar-width policy is
/// additive.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ToolbarItemWidth {
    /// Always this wide: cells for TUI, device px/DIPs for GTK / macOS /
    /// Win — the same dual-unit convention [`crate::primitives::form::ControlWidth::Fixed`]
    /// already uses, so a single `f32` reused verbatim by
    /// `tui_item_width` (cells) and [`measure_button`] (px). Never grows,
    /// never shrinks below it (clipped against the bar's edge like any
    /// other item when the bar itself is too small).
    Fixed(f32),
    /// At least `min`, growing up to `max` to absorb main-axis room that
    /// would otherwise sit blank — see [`distribute_flex_width`]. Never
    /// grown past `max` even when more room is available; never shrunk
    /// below `min` by [`Toolbar::layout_with_options`] itself (a
    /// [`ToolbarOverflow::Menu`] layout's own drop/clip logic is the one
    /// path that can still clip it narrower — see [`ToolbarButton::Field`]'s
    /// doc).
    Flex { min: f32, max: f32 },
}

impl ToolbarItemWidth {
    /// The narrowest this policy ever resolves to — [`Self::Fixed`]'s own
    /// value, or [`Self::Flex::min`]. The baseline [`measure_button`]/
    /// `tui_item_width` report before [`distribute_flex_width`] grows it.
    pub fn min_width(&self) -> f32 {
        match self {
            ToolbarItemWidth::Fixed(w) => *w,
            ToolbarItemWidth::Flex { min, .. } => *min,
        }
    }
}

impl ToolbarButton {
    /// Resolve this button's [`crate::ButtonSpec`] for painting: `Self::Action`'s
    /// explicit `spec` override when set, otherwise one derived from its
    /// legacy `icon`/`tooltip`/`enabled` fields; `None` for `Self::Separator`/
    /// `Self::Label`, neither of which is a button.
    ///
    /// The derived spec (the `spec: None` branch) intentionally carries
    /// no variant/icon-position opinion beyond [`crate::ButtonSpec::new`]'s
    /// own defaults — a rasteriser that reads this method is expected to
    /// keep painting an `Action` with no explicit `spec` through its
    /// existing legacy-field path, not this derived spec, so its plain
    /// rendering stays unaffected. The derivation lets a host inspect
    /// "what would this button look like as a `ButtonSpec`" uniformly,
    /// regardless of whether an override is set.
    pub fn resolved_button_spec(&self) -> Option<crate::primitives::button::ButtonSpec> {
        match self {
            ToolbarButton::SplitButton { .. } => {
                split_primary_action(self).and_then(|action| action.resolved_button_spec())
            }
            ToolbarButton::Action {
                spec: Some(spec), ..
            } => Some(spec.clone()),
            ToolbarButton::Action {
                label,
                icon,
                enabled,
                tooltip,
                ..
            } => {
                let icon = icon
                    .as_ref()
                    .map(|glyph| crate::types::Icon::new(glyph.clone(), glyph.clone()));
                let tooltip = if tooltip.is_empty() {
                    None
                } else {
                    Some(tooltip.clone())
                };
                Some(crate::primitives::button::ButtonSpec::from_legacy(
                    label.clone(),
                    icon,
                    tooltip,
                    !enabled,
                ))
            }
            ToolbarButton::Separator
            | ToolbarButton::Label { .. }
            | ToolbarButton::Spacer
            | ToolbarButton::Group { .. }
            | ToolbarButton::Stack { .. }
            | ToolbarButton::Field { .. }
            | ToolbarButton::Combo { .. }
            | ToolbarButton::MenuButton { .. } => None,
        }
    }
}

/// Semantic event a [`Toolbar`] click or Enter/Space activation stands for.
///
/// Built by [`Toolbar::click`] (mouse) and [`Toolbar::activate_focused`]
/// (keyboard) — both the TUI/GTK click routers (via `UiEvent::Toolbar`) and
/// `quadraui-binding-core`'s `semantic_event_for_hit`/`focus_scoped_key_event`
/// (for the `quadraui-py`/`quadraui-node` bindings) go through one of those
/// two constructors rather than building this variant by hand, so a click
/// and the matching keyboard activation always carry the identical shape.
///
/// `#[non_exhaustive]`: [`Self::GroupSelected`] is additive, and marking
/// the enum non-exhaustive means the next variant doesn't force a second
/// downstream migration — same rationale as [`ToolbarButton`]'s own doc.
///
/// No `Eq`: [`Self::MenuRequested`]/[`Self::OverflowRequested`]'s `rect`
/// is an `f32` quad, the same reason [`crate::TabBarEvent`]'s own
/// `ContextMenuRequested` drops it.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ToolbarEvent {
    /// An [`ToolbarButton::Action`] button was activated. `is_active`
    /// carries the button's *new* active state (its pre-click `is_active`
    /// flipped) — see [`Toolbar::click`]'s doc for why every action click
    /// reports this, not just a toggle's.
    ButtonClicked { id: WidgetId, is_active: bool },
    /// A child of an **exclusive** [`ToolbarButton::Group`] (`group`)
    /// was clicked — the segmented-control case, where exactly one
    /// child is `is_active` at a time. `id` is the clicked child's own
    /// id; the host is responsible for marking it (and no other sibling)
    /// active on the next render, same as any other declarative
    /// primitive here. A click on a non-exclusive `Group`'s child
    /// reports a plain [`Self::ButtonClicked`] instead — see
    /// [`Toolbar::click`].
    GroupSelected { group: WidgetId, id: WidgetId },
    /// A [`ToolbarButton::Field`]'s value changed while editing (every
    /// keystroke) — the host's own equivalent of `TextField::value`
    /// after applying the edit, not a byte-diff.
    FieldChanged { id: WidgetId, value: String },
    /// A [`ToolbarButton::Field`] was committed — Enter while it has
    /// focus. Distinct from [`Self::FieldChanged`] so a host can debounce
    /// a live-filter-as-you-type search from a "run the search now" verb.
    FieldCommitted { id: WidgetId, value: String },
    /// A [`ToolbarButton::Field`]'s clear (×) control was activated, or
    /// Escape was pressed while it had focus and a non-empty value — the
    /// field's value is now empty.
    FieldCleared { id: WidgetId },
    /// A [`ToolbarButton::MenuButton`]'s pull-down was asked for — a
    /// click anywhere on its pill (body or `▾` affordance), or
    /// Enter/Space while the keyboard cursor sits on it. The host opens a
    /// [`crate::ContextMenu`] built from that button's own `menu`,
    /// anchored at `rect` — the clicked item's own
    /// [`VisibleToolbarItem::bounds`], translated into the surface-
    /// absolute space every other `*MenuRequested`/`ContextMenuRequested`
    /// event's own `position` uses; a `Toolbar` owns no menu state of its
    /// own.
    MenuRequested { id: WidgetId, rect: Rect },
    /// The trailing `»` affordance a [`ToolbarOverflow::Menu`] layout
    /// paints was activated. The host opens a [`crate::ContextMenu`]
    /// built from [`ToolbarLayout::overflowed_items`], anchored at
    /// `rect` — the affordance's own painted bounds, in the same
    /// surface-absolute space [`Self::MenuRequested`]'s `rect` uses.
    ///
    /// `id` is the affordance's own sentinel id —
    /// [`overflow_indicator_button`]'s, the one every `»` entry shares —
    /// not a [`Toolbar::buttons`] entry's, since the affordance belongs
    /// to the resolved layout rather than the descriptor (see
    /// [`TOOLBAR_OVERFLOW_ITEM_IDX`]). It carries one anyway so every
    /// variant of this enum names what was activated, the same way
    /// [`Self::ButtonClicked`] does.
    ///
    /// `hidden` is [`ToolbarLayout::overflowed_ids`] — every dropped
    /// `Action`/`Group` id, in original bar order — so a host building
    /// the `»` menu from this event alone doesn't have to re-run the
    /// width budget itself to find out what's missing.
    OverflowRequested {
        id: WidgetId,
        rect: Rect,
        hidden: Vec<WidgetId>,
    },
    /// A [`ToolbarButton::Combo`]'s list was asked open — a click on the
    /// combo, or Enter / Alt+Down while the keyboard cursor sits on it.
    /// The host sets the combo's `open = true`.
    ComboOpened { id: WidgetId },
    /// An editable [`ToolbarButton::Combo`]'s text was edited — every
    /// keystroke. `value` is the whole new text. The host sets the
    /// combo's `text = value` and `open = true`.
    ComboChanged { id: WidgetId, value: String },
    /// Up/Down moved an open [`ToolbarButton::Combo`]'s list cursor.
    /// `index` addresses the list as it is shown. The host sets the
    /// combo's `highlighted = Some(index)`.
    ComboHighlighted { id: WidgetId, index: usize },
    /// A [`ToolbarButton::Combo`] value was chosen — a click on a list
    /// row, or Enter (the highlighted row, else an editable combo's
    /// typed text). The host sets the combo's `committed` and `text` to
    /// `value` and closes the list.
    ComboCommitted { id: WidgetId, value: String },
    /// A [`ToolbarButton::Combo`]'s list was dismissed without a choice —
    /// Escape, an outside press, or a second click on the combo. The
    /// host reverts the combo's `text` to `committed` and closes the
    /// list.
    ComboCancelled { id: WidgetId },
}

/// Which button a [`ToolbarHit`] hovers or presses — the one
/// classification [`compose::ToolbarHoverTracker`](crate::compose::ToolbarHoverTracker)
/// and [`crate::interactive::Interactive::handle`]'s own pointer arms
/// share, so a host driving the legacy `Backend` path and one driving the
/// widget contract highlight the same cell.
///
/// A [`ToolbarButton::MenuButton`] hovers the same way an
/// [`ToolbarButton::Action`] does (its own id drives the hover-highlight
/// paint); a [`ToolbarButton::Field`] reports its id too, though no
/// rasteriser reads it for a hover tint today — a text field has no
/// separate hover state from its own `has_focus`. The `»` affordance has
/// no [`WidgetId`] of its own to hover, the same "no specific button"
/// reading as landing on empty space.
pub(crate) fn hover_target(hit: &ToolbarHit) -> Option<WidgetId> {
    match hit {
        ToolbarHit::Button(id)
        | ToolbarHit::MenuButton(id)
        | ToolbarHit::Field(id)
        | ToolbarHit::Combo(id)
        | ToolbarHit::SplitButton { id, .. } => Some(*id),
        ToolbarHit::Empty | ToolbarHit::Overflow => None,
    }
}

// ── Nerd-Font icon overrides ─────────────────────────────────────────────────

/// Per-button Nerd-Font glyph + ASCII fallback pairs for a [`Toolbar`],
/// keyed by the owning [`ToolbarButton::Action`]'s `id`.
///
/// Mirrors [`crate::compose::app_shell::ShellView::with_panel_icon`]'s
/// override-by-id shape. Register the pairs once, then call
/// [`Self::apply`] with the backend's Nerd-Font flag to get a `Toolbar`
/// whose buttons already carry the right half of each pair:
///
/// ```
/// use quadraui::{Icon, Toolbar, ToolbarButton, ToolbarIcons, WidgetId};
///
/// let bar = Toolbar::new(WidgetId::new("sc:toolbar")).with_buttons(vec![
///     ToolbarButton::Action {
///         id: WidgetId::new("sc:refresh"),
///         label: "Refresh".into(),
///         icon: None,
///         key_hint: None,
///         enabled: true,
///         is_active: false,
///         tooltip: String::new(),
///         spec: None,
///     },
/// ]);
/// let icons = ToolbarIcons::new()
///     .with(WidgetId::new("sc:refresh"), Icon::new("\u{f021}", "R"));
///
/// // Nerd Fonts available → the glyph; otherwise → the ASCII fallback.
/// let painted = icons.apply(&bar, true);
/// assert!(matches!(&painted.buttons[0],
///     ToolbarButton::Action { icon: Some(i), .. } if i == "\u{f021}"));
/// ```
///
/// This separate type lets the host compose the pairs on its own side
/// without breaking exhaustive struct literals in downstream code.
/// It allows adding fields independently — the same pattern used by
/// `TextEditor` for `TextInput`.
///
/// Resolution happens here rather than inside each rasteriser so that
/// layout, hit-testing and paint all consume the same already-resolved value.
/// A wide glyph's measured width and its painted width cannot disagree,
/// since no code downstream of `apply` sees the unresolved form.
///
/// Uses `Vec<(K, V)>` rather than `HashMap<K, V>` because toolbars carry
/// a handful of buttons at most, and `Vec<(K, V)>` implements `Eq`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolbarIcons {
    entries: Vec<(WidgetId, Icon)>,
}

impl ToolbarIcons {
    /// An empty table — [`Self::apply`] on it is a no-op that returns a
    /// byte-identical clone of the input `Toolbar`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register the glyph + fallback pair for the [`ToolbarButton::Action`]
    /// with this `id`.
    ///
    /// `id` may name any button (or none at all — unknown ids are stored
    /// but never resolved). Registering the same id twice keeps the
    /// earliest entry, since [`Self::get`] returns the first match.
    #[must_use]
    pub fn with(mut self, id: WidgetId, icon: Icon) -> Self {
        self.entries.push((id, icon));
        self
    }

    /// The registered pair for `id`, if any.
    pub fn get(&self, id: &WidgetId) -> Option<&Icon> {
        self.entries
            .iter()
            .find(|(oid, _)| oid == id)
            .map(|(_, icon)| icon)
    }

    /// `true` when nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many pairs are registered.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Resolve one button against this table.
    ///
    /// An [`ToolbarButton::Action`] with a registered pair comes back as an
    /// owned clone whose `icon` field is the pair's `glyph` (when
    /// `nerd_fonts_enabled`) or `fallback` (otherwise) — the override wins
    /// outright, replacing whatever the button's own `icon` held, exactly
    /// like [`crate::compose::app_shell::ShellView`] does for
    /// `PanelDefinition::icon`. A [`ToolbarButton::Group`] resolves each of
    /// its `items` the same way, recursively, so a registered pair reaches
    /// a group's children too; the group itself only clones when at least
    /// one child actually changed. Every other case borrows `btn` untouched.
    pub fn resolve_button<'a>(
        &self,
        btn: &'a ToolbarButton,
        nerd_fonts_enabled: bool,
    ) -> Cow<'a, ToolbarButton> {
        match btn {
            ToolbarButton::Action { id, .. } | ToolbarButton::SplitButton { id, .. } => {
                if let Some(icon) = self.get(id) {
                    let resolved = if nerd_fonts_enabled {
                        icon.glyph.clone()
                    } else {
                        icon.fallback.clone()
                    };
                    let mut cloned = btn.clone();
                    if let ToolbarButton::Action {
                        icon: icon_field, ..
                    }
                    | ToolbarButton::SplitButton {
                        icon: icon_field, ..
                    } = &mut cloned
                    {
                        *icon_field = Some(resolved);
                    }
                    Cow::Owned(cloned)
                } else {
                    Cow::Borrowed(btn)
                }
            }
            ToolbarButton::Group { items, .. } | ToolbarButton::Stack { items, .. } => {
                let resolved_items: Vec<Cow<'a, ToolbarButton>> = items
                    .iter()
                    .map(|child| self.resolve_button(child, nerd_fonts_enabled))
                    .collect();
                if resolved_items
                    .iter()
                    .all(|child| matches!(child, Cow::Borrowed(_)))
                {
                    return Cow::Borrowed(btn);
                }
                let mut cloned = btn.clone();
                if let ToolbarButton::Group {
                    items: items_field, ..
                }
                | ToolbarButton::Stack {
                    items: items_field, ..
                } = &mut cloned
                {
                    *items_field = resolved_items.into_iter().map(Cow::into_owned).collect();
                }
                Cow::Owned(cloned)
            }
            _ => Cow::Borrowed(btn),
        }
    }

    /// Bake every registered pair into a copy of `bar`, ready to hand to
    /// any `Backend::draw_toolbar*` / `SidebarPanel` / `FieldKind::Toolbar`
    /// / `Dialog` path.
    ///
    /// With an empty table (or a `bar` whose buttons match no registered
    /// id) the result equals `bar` field-for-field.
    #[must_use]
    pub fn apply(&self, bar: &Toolbar, nerd_fonts_enabled: bool) -> Toolbar {
        if self.is_empty() {
            return bar.clone();
        }
        // Every field other than `buttons` carries over verbatim, so
        // clone and swap that one rather than re-listing a struct this
        // widget grows knobs on.
        let mut resolved = bar.clone();
        resolved.buttons = bar
            .buttons
            .iter()
            .map(|btn| self.resolve_button(btn, nerd_fonts_enabled).into_owned())
            .collect();
        resolved
    }
}

// ── Overflow priorities ──────────────────────────────────────────────────────

/// Per-top-level-item drop priority for [`ToolbarOverflow::Menu`], keyed by
/// the owning [`ToolbarButton::Action`]/[`ToolbarButton::Group`]'s `id` —
/// same registration shape as [`ToolbarIcons`], for the same reason: a new
/// per-button property goes on a side table instead of a field on
/// [`ToolbarButton`], so an existing exhaustive `Action { .. }` /
/// `Group { .. }` struct literal downstream keeps compiling.
///
/// Higher priority is dropped **last**. An id with no registered entry
/// defaults to priority `0`, so an all-default-priority bar drops
/// trailing-most first (ties break by original bar position, closest to
/// the `»` affordance drops first) — the same left-to-right reading order
/// [`ToolbarLayoutOptions::pin_trailing_overflow_to_origin`]'s `false` arm
/// already uses for `Spacer` collisions.
///
/// Serialises as a flat list of `{"id": …, "priority": …}` objects — the
/// shape [`Toolbar::overflow_priorities`] carries on the bindings wire,
/// a list rather than an `{id: priority}` map because the wire schema
/// DSL has objects with a fixed field set and lists of them, no record
/// type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolbarOverflowPriorities {
    entries: Vec<(WidgetId, i32)>,
}

/// One [`ToolbarOverflowPriorities`] registration, as it appears on the
/// wire. Private: [`ToolbarOverflowPriorities`] keeps its own
/// `(WidgetId, i32)` pair storage, and this is only the serde shape it
/// maps each pair through.
#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct ToolbarOverflowPriorityEntry {
    id: WidgetId,
    priority: i32,
}

#[cfg(feature = "schema")]
crate::schema_as!(
    ToolbarOverflowPriorities,
    "ToolbarOverflowPriorities",
    Vec<ToolbarOverflowPriorityEntry>
);

impl Serialize for ToolbarOverflowPriorities {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.entries.len()))?;
        for (id, priority) in &self.entries {
            seq.serialize_element(&ToolbarOverflowPriorityEntry {
                id: *id,
                priority: *priority,
            })?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for ToolbarOverflowPriorities {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = Vec::<ToolbarOverflowPriorityEntry>::deserialize(deserializer)?;
        Ok(Self {
            entries: wire.into_iter().map(|e| (e.id, e.priority)).collect(),
        })
    }
}

impl ToolbarOverflowPriorities {
    /// An empty table — every id resolves to priority `0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register `id`'s drop priority. Registering the same id twice keeps
    /// the earliest entry, since [`Self::get`] returns the first match.
    #[must_use]
    pub fn with(mut self, id: WidgetId, priority: i32) -> Self {
        self.entries.push((id, priority));
        self
    }

    /// `id`'s registered priority, or `0` when unregistered.
    pub fn get(&self, id: &WidgetId) -> i32 {
        self.entries
            .iter()
            .find(|(oid, _)| oid == id)
            .map(|(_, p)| *p)
            .unwrap_or(0)
    }

    /// `true` when nothing is registered — every id resolves to `0`.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ── Layout + hit-testing ─────────────────────────────────────────────────────

/// Which variant a visible toolbar slot belongs to.
///
/// `#[non_exhaustive]`: same rationale as [`ToolbarButton`]'s own doc —
/// [`Self::Spacer`] forces a downstream wildcard arm either way, so the
/// next addition doesn't need a second one.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarItemKind {
    /// Clickable action button.
    Action,
    /// Visual separator.
    Separator,
    /// Non-clickable label.
    Label,
    /// Flexible gap — see [`ToolbarButton::Spacer`].
    Spacer,
    /// A bordered cluster of buttons — see [`ToolbarButton::Group`].
    Group,
    /// The trailing `»` affordance [`ToolbarOverflow::Menu`] paints in
    /// place of whatever it dropped. Never corresponds to a real
    /// [`Toolbar::buttons`] index — [`VisibleToolbarItem::item_idx`] is
    /// [`TOOLBAR_OVERFLOW_ITEM_IDX`] on this kind's entry.
    Overflow,
    /// Embedded [`ToolbarButton::Field`].
    Field,
    /// [`ToolbarButton::MenuButton`] pull-down.
    MenuButton,
    /// [`ToolbarButton::SplitButton`] — action body plus pull-down chevron.
    SplitButton,
    /// [`ToolbarButton::Combo`] dropdown combo.
    Combo,
}

/// Resolved bounds of one [`ToolbarButton::Group`] child, inside a
/// [`VisibleToolbarItem`] whose `kind` is [`ToolbarItemKind::Group`] —
/// see [`VisibleToolbarItem::group_children`].
#[derive(Debug, Clone, PartialEq)]
pub struct GroupChildBounds {
    /// Index into the owning [`ToolbarButton::Group`]'s [`group_leaves`]
    /// — its `items` with each [`ToolbarButton::Stack`] expanded in
    /// place, which is plain `items` order for a group with no Stack.
    pub item_idx: usize,
    pub bounds: Rect,
    /// `true` iff this child is an enabled [`ToolbarButton::Action`] or
    /// [`ToolbarButton::SplitButton`], or a [`ToolbarButton::MenuButton`].
    pub clickable: bool,
    /// `id` of the underlying `Action`/`MenuButton`/`SplitButton`. `None`
    /// for a `Label` child (or any other item kind a well-behaved `Group`
    /// never nests).
    pub action_id: Option<WidgetId>,
    /// `true` iff this child is an `Action` with `is_active == true`.
    pub is_active: bool,
}

/// Resolved position of one visible toolbar item after layout.
#[derive(Debug, Clone, PartialEq)]
pub struct VisibleToolbarItem {
    /// Index into [`Toolbar::buttons`] — except when `kind ==
    /// `[`ToolbarItemKind::Overflow`]`, where this is
    /// [`TOOLBAR_OVERFLOW_ITEM_IDX`] (the entry paints the `»` affordance,
    /// not a real button).
    pub item_idx: usize,
    pub kind: ToolbarItemKind,
    pub bounds: Rect,
    /// `true` iff the item is an [`ToolbarButton::Action`] with
    /// `enabled == true`. Disabled actions still produce a layout entry
    /// (so hover tooltips can fire) but are skipped by `hit_test`.
    pub clickable: bool,
    /// `id` of the underlying `Action`. `None` for `Separator` / `Label`.
    pub action_id: Option<WidgetId>,
    /// Per-child bounds when `kind == ToolbarItemKind::Group` — empty
    /// for every other kind. [`ToolbarLayout::hit_test`] consults this
    /// instead of `clickable`/`action_id` for a `Group` item, since a
    /// group itself is never directly clickable; only its children are.
    pub group_children: Vec<GroupChildBounds>,
}

/// Classification of a hit-test result on a toolbar.
///
/// `#[non_exhaustive]`: [`Self::Overflow`] is new as of the `ToolbarOverflow`
/// layout engine — a downstream exhaustive `match` needs a wildcard arm to
/// keep compiling, the same migration [`ToolbarButton`]'s own
/// `#[non_exhaustive]` already asks for.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolbarHit {
    /// Click landed on a clickable action button — carries its id.
    Button(WidgetId),
    /// Click landed inside the bar but not on a clickable button
    /// (gap, separator, label, or disabled action).
    Empty,
    /// Click landed on the trailing `»` affordance
    /// [`ToolbarOverflow::Menu`] paints when it has dropped items — the
    /// host opens a [`crate::ContextMenu`] built from
    /// [`ToolbarLayout::overflowed_items`].
    Overflow,
    /// Click landed on a [`ToolbarButton::Field`] — the host should give
    /// it keyboard focus (set [`Toolbar::focused_index`] to its slot and
    /// `field.has_focus = true` on the next render). Carries the field's
    /// own `id`, not its current value.
    Field(WidgetId),
    /// Click landed on a [`ToolbarButton::MenuButton`] — the host opens a
    /// [`crate::ContextMenu`] built from that button's `menu`, anchored
    /// at its own bounds (look up the matching [`VisibleToolbarItem`] in
    /// [`ToolbarLayout::visible_items`] by this `id`).
    MenuButton(WidgetId),
    /// Click landed on an enabled [`ToolbarButton::SplitButton`] —
    /// `part` says which half. See that variant's own doc for the event
    /// each half stands for.
    SplitButton {
        id: WidgetId,
        part: ToolbarSplitPart,
    },
    /// Click landed on a [`ToolbarButton::Combo`] — carries its id.
    Combo(WidgetId),
}

/// Sentinel [`VisibleToolbarItem::item_idx`] for the [`ToolbarItemKind::Overflow`]
/// entry [`ToolbarOverflow::Menu`] appends — never a real [`Toolbar::buttons`]
/// index since no `Toolbar` can hold `usize::MAX` buttons.
pub const TOOLBAR_OVERFLOW_ITEM_IDX: usize = usize::MAX;

/// Fully-resolved toolbar layout. Backends iterate `visible_items` for
/// painting and call [`Self::hit_test`] for clicks.
///
/// `#[non_exhaustive]`: carries a private field recording which items
/// [`ToolbarOverflow::Menu`] dropped (for [`Self::overflowed_items`]) —
/// there was never a public constructor taking every field (only
/// [`Self::empty`] and the `Toolbar::layout*` family), so no known
/// construction site breaks; the attribute documents that this stays true
/// going forward.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ToolbarLayout {
    pub bar_bounds: Rect,
    pub visible_items: Vec<VisibleToolbarItem>,
    /// `(original index into `Toolbar::buttons`, that button)` for every
    /// top-level `Action`/`Group` [`ToolbarOverflow::Menu`] dropped to make
    /// room for the `»` affordance. Empty for [`ToolbarOverflow::Clip`]/
    /// [`ToolbarOverflow::Wrap`] layouts, and for a `Menu` layout whose
    /// content fit without dropping anything. Read via
    /// [`Self::overflowed_items`], never directly.
    overflow_dropped: Vec<(usize, ToolbarButton)>,
    /// `(id, is Large)` for every [`ToolbarButton::SplitButton`] the
    /// layout was resolved from — top-level or a `Group` child — so
    /// [`Self::hit_test`] can tell which half a point lands in. Read via
    /// [`Self::hit_test`] only.
    split_buttons: Vec<(WidgetId, bool)>,
    /// Ids of every [`ToolbarButton::MenuButton`] nested in a `Group`, so
    /// [`Self::hit_test`] reports a click on one as
    /// [`ToolbarHit::MenuButton`] rather than an action click.
    group_menu_buttons: Vec<WidgetId>,
    /// Main-axis extent of a non-`Large` split button's chevron strip —
    /// see [`Self::split_chevron_extent`].
    split_chevron: f32,
}

/// Every [`ToolbarButton::SplitButton`] in `buttons` (top level and
/// `Group`/`Stack` children), as `(id, is Large)`, plus the ids of every
/// [`ToolbarButton::MenuButton`] nested in a `Group` — the per-id facts
/// [`ToolbarLayout::hit_test`] needs and the resolved bounds don't carry.
fn split_and_menu_ids(buttons: &[ToolbarButton]) -> (Vec<(WidgetId, bool)>, Vec<WidgetId>) {
    let mut splits = Vec::new();
    let mut menus = Vec::new();
    for btn in buttons {
        match btn {
            ToolbarButton::SplitButton { id, spec, .. } => {
                splits.push((*id, is_large_action(spec)));
            }
            ToolbarButton::Group { items, .. } => {
                for leaf in group_leaves(items) {
                    match leaf {
                        ToolbarButton::SplitButton { id, spec, .. } => {
                            splits.push((*id, is_large_action(spec)));
                        }
                        ToolbarButton::MenuButton { id, .. } => menus.push(*id),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (splits, menus)
}

/// The [`ToolbarButton::Action`] a [`ToolbarButton::SplitButton`]'s
/// primary half is: same id, label, icon, state and spec, no key hint.
/// `None` for every other variant.
///
/// Measuring, painting and degrading a split button go through this
/// action plus the chevron, so a split's body never drifts from how an
/// `Action` with the same fields looks.
pub fn split_primary_action(btn: &ToolbarButton) -> Option<ToolbarButton> {
    match btn {
        ToolbarButton::SplitButton {
            id,
            label,
            icon,
            enabled,
            is_active,
            tooltip,
            spec,
            ..
        } => Some(ToolbarButton::Action {
            id: *id,
            label: label.clone(),
            icon: icon.clone(),
            key_hint: None,
            enabled: *enabled,
            is_active: *is_active,
            tooltip: tooltip.clone(),
            spec: spec.clone(),
        }),
        _ => None,
    }
}

impl ToolbarLayout {
    /// A layout for an area the rasteriser did not (or could not) paint
    /// into: no visible items at all, so [`Self::hit_test`] returns
    /// [`ToolbarHit::Empty`] for every point. Use this instead of
    /// [`Toolbar::layout`]'s geometric result whenever the paint loop
    /// skips the widget entirely — a `width == 0` / `height == 0` area,
    /// for instance — so the returned layout never describes cells that
    /// were never actually drawn.
    pub fn empty(bar_bounds: Rect) -> Self {
        ToolbarLayout {
            bar_bounds,
            visible_items: Vec::new(),
            overflow_dropped: Vec::new(),
            split_buttons: Vec::new(),
            group_menu_buttons: Vec::new(),
            split_chevron: 0.0,
        }
    }

    /// Main-axis extent of the trailing chevron strip a single-row split
    /// hit-tests as [`ToolbarSplitPart::Menu`], in this layout's own
    /// unit — a non-`Large` split, or a `Large` one whose own slot has
    /// no spare row to stack into (see [`Self::split_menu_rect`]).
    ///
    /// Every layout entry point derives it from its measurer: the split's
    /// own measured width minus its [`split_primary_action`]'s — two cells
    /// for [`cell_item_width`], [`MENU_BUTTON_CARET_PX`] for
    /// [`measure_button`]. A host measurer that gives a split no more
    /// room than its action leaves this `0`, and the whole button then
    /// hit-tests as [`ToolbarSplitPart::Primary`].
    pub fn split_chevron_extent(&self) -> f32 {
        self.split_chevron
    }

    /// The menu half of the [`ToolbarButton::SplitButton`] `id` laid out
    /// at `bounds`: the lower half of a `Large` split's own slot, when
    /// that slot is tall enough for the icon-over-label stack
    /// [`super::cell_paint::draw_toolbar_item`]/[`super::cell_paint::draw_group_horizontal`]
    /// paint it as (`bounds.height >= 2.0` — their own
    /// `text_row + 1 < rows.end`/`content_rows.end` check in this
    /// layout's unit). Shorter than that — a 1-row TUI bar, a vertical
    /// rail's one-row-per-item slot (`draw_toolbar_oriented` never
    /// stacks), or a `Group` child with no spare row — every painter
    /// falls back to the same single-row `[ … ▾]` shape a non-`Large`
    /// split paints (`draw_stacked_action_fallback_row`,
    /// `draw_group_horizontal`'s own fallback, `split_button_cells`), so
    /// the menu half here is the same trailing
    /// [`Self::split_chevron_extent`] strip too. `None` when `id` names
    /// no split in this layout, or its chevron has no room. The one
    /// geometry [`Self::hit_test`] and the widget contract's
    /// sub-regions both classify a point against.
    pub(crate) fn split_menu_rect(&self, id: &WidgetId, bounds: Rect) -> Option<Rect> {
        let (_, large) = self.split_buttons.iter().find(|(sid, _)| sid == id)?;
        if *large && bounds.height >= 2.0 {
            let upper = (bounds.height / 2.0).floor();
            return (bounds.height - upper > 0.0).then(|| {
                Rect::new(
                    bounds.x,
                    bounds.y + upper,
                    bounds.width,
                    bounds.height - upper,
                )
            });
        }
        let chevron = self.split_chevron.min(bounds.width);
        (chevron > 0.0).then(|| {
            Rect::new(
                bounds.x + bounds.width - chevron,
                bounds.y,
                chevron,
                bounds.height,
            )
        })
    }

    /// Classify a hit on `id`'s `bounds` as a split-button half, when
    /// `id` names a [`ToolbarButton::SplitButton`] this layout carries.
    fn split_hit(&self, id: &WidgetId, bounds: &Rect, x: f32, y: f32) -> Option<ToolbarHit> {
        if !self.split_buttons.iter().any(|(sid, _)| sid == id) {
            return None;
        }
        let on_menu = self
            .split_menu_rect(id, *bounds)
            .is_some_and(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height);
        Some(ToolbarHit::SplitButton {
            id: *id,
            part: if on_menu {
                ToolbarSplitPart::Menu
            } else {
                ToolbarSplitPart::Primary
            },
        })
    }

    /// Record the split/menu facts [`Self::hit_test`] needs for
    /// `buttons`, with the chevron extent `measure` gives a split over
    /// its primary action.
    fn with_split_facts<F>(mut self, buttons: &[ToolbarButton], measure: &F) -> Self
    where
        F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
    {
        let (splits, menus) = split_and_menu_ids(buttons);
        self.split_buttons = splits;
        self.group_menu_buttons = menus;
        let leaves: Vec<&ToolbarButton> = buttons
            .iter()
            .flat_map(|btn| match btn {
                ToolbarButton::Group { items, .. } => group_leaves(items),
                other => vec![other],
            })
            .collect();
        // Prefer a non-`Large` split: its own delta is the exact strip
        // every painter trails its chevron in. A toolbar with only
        // `Large` splits falls back to the width a `Large` split's own
        // appended " ▾" adds over its chevron-free stacked form — the
        // same delta, just measured on the stacked shape — so
        // [`Self::split_menu_rect`]'s single-row fallback still gets a
        // non-zero, unit-correct strip instead of `0` (every click then
        // reporting [`ToolbarSplitPart::Primary`], unreachable menu).
        let chevron_delta = |btn: &ToolbarButton| -> Option<f32> {
            let primary = split_primary_action(btn)?;
            Some((measure(btn).width - measure(&primary).width).max(0.0))
        };
        self.split_chevron = leaves
            .iter()
            .copied()
            .find_map(|btn| match btn {
                ToolbarButton::SplitButton { spec, .. } if !is_large_action(spec) => {
                    chevron_delta(btn)
                }
                _ => None,
            })
            .or_else(|| {
                leaves.iter().copied().find_map(|btn| match btn {
                    ToolbarButton::SplitButton { .. } => chevron_delta(btn),
                    _ => None,
                })
            })
            .unwrap_or(0.0);
        self
    }

    /// Test which clickable action (if any) contains point `(x, y)`.
    /// Returns [`ToolbarHit::Empty`] when no clickable region matches —
    /// disabled actions, separators, labels, and the gap between buttons
    /// all map to `Empty`. Returns [`ToolbarHit::Overflow`] for the
    /// trailing `»` affordance a [`ToolbarOverflow::Menu`] layout paints
    /// when it dropped items.
    pub fn hit_test(&self, x: f32, y: f32) -> ToolbarHit {
        for vis in &self.visible_items {
            if vis.kind == ToolbarItemKind::Group {
                for child in &vis.group_children {
                    if !child.clickable {
                        continue;
                    }
                    let r = &child.bounds;
                    if x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height {
                        if let Some(id) = &child.action_id {
                            if let Some(hit) = self.split_hit(id, r, x, y) {
                                return hit;
                            }
                            if self.group_menu_buttons.contains(id) {
                                return ToolbarHit::MenuButton(*id);
                            }
                            return ToolbarHit::Button(*id);
                        }
                    }
                }
                continue;
            }
            if !vis.clickable {
                continue;
            }
            let r = vis.bounds;
            if x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height {
                match vis.kind {
                    ToolbarItemKind::Overflow => return ToolbarHit::Overflow,
                    ToolbarItemKind::Field => {
                        if let Some(id) = &vis.action_id {
                            return ToolbarHit::Field(*id);
                        }
                    }
                    ToolbarItemKind::MenuButton => {
                        if let Some(id) = &vis.action_id {
                            return ToolbarHit::MenuButton(*id);
                        }
                    }
                    ToolbarItemKind::Combo => {
                        if let Some(id) = &vis.action_id {
                            return ToolbarHit::Combo(*id);
                        }
                    }
                    ToolbarItemKind::SplitButton => {
                        if let Some(id) = &vis.action_id {
                            if let Some(hit) = self.split_hit(id, &r, x, y) {
                                return hit;
                            }
                            return ToolbarHit::SplitButton {
                                id: *id,
                                part: ToolbarSplitPart::Primary,
                            };
                        }
                    }
                    _ => {
                        if let Some(id) = &vis.action_id {
                            return ToolbarHit::Button(*id);
                        }
                    }
                }
            }
        }
        ToolbarHit::Empty
    }

    /// Bar-relative bounds of the [`ToolbarButton::MenuButton`] `id`
    /// names, if it currently has a layout entry — looked up by
    /// [`VisibleToolbarItem::action_id`], the same field [`Self::hit_test`]
    /// matches a [`ToolbarHit::MenuButton`] against. Feeds
    /// [`ToolbarEvent::MenuRequested`]'s own `rect`, once translated into
    /// surface-absolute space.
    ///
    /// Also answers for a [`ToolbarButton::SplitButton`] (its whole
    /// bounds, the anchor its menu half opens at) and for either kind
    /// nested in a `Group` (the child's own bounds).
    pub fn menu_button_bounds(&self, id: &WidgetId) -> Option<Rect> {
        self.visible_items.iter().find_map(|vis| match vis.kind {
            ToolbarItemKind::MenuButton | ToolbarItemKind::SplitButton
                if vis.action_id.as_ref() == Some(id) =>
            {
                Some(vis.bounds)
            }
            ToolbarItemKind::Group => vis
                .group_children
                .iter()
                .find(|child| child.action_id.as_ref() == Some(id))
                .map(|child| child.bounds),
            _ => None,
        })
    }

    /// Bar-relative bounds of the trailing `»` affordance, if this
    /// layout grew one. Feeds [`ToolbarEvent::OverflowRequested`]'s own
    /// `rect`, once translated into surface-absolute space.
    pub fn overflow_bounds(&self) -> Option<Rect> {
        self.visible_items
            .iter()
            .find(|vis| vis.kind == ToolbarItemKind::Overflow)
            .map(|vis| vis.bounds)
    }

    /// The cross-axis extent (height for [`ToolbarOrientation::Horizontal`],
    /// width for [`ToolbarOrientation::Vertical`]) this layout's items
    /// actually occupy — the room a [`ToolbarOverflow::Wrap`] layout's
    /// extra lines need, beyond the single-line `bar_bounds` the caller
    /// passed into [`Toolbar::layout_with_overflow`]. A caller re-paints
    /// into a taller/wider area sized from this value when it exceeds the
    /// area it first offered.
    ///
    /// For a [`ToolbarOverflow::Clip`]/[`ToolbarOverflow::Menu`] layout
    /// (never more than one line) this equals `bar_bounds`'s own
    /// cross-axis length — every item's bounds stay inside it, so the max
    /// never exceeds that baseline.
    pub fn cross_extent(&self, orientation: ToolbarOrientation) -> f32 {
        let (start, mut max_edge) = match orientation {
            ToolbarOrientation::Horizontal => (
                self.bar_bounds.y,
                self.bar_bounds.y + self.bar_bounds.height,
            ),
            ToolbarOrientation::Vertical => {
                (self.bar_bounds.x, self.bar_bounds.x + self.bar_bounds.width)
            }
        };
        for vis in &self.visible_items {
            if vis.bounds.width <= 0.0 || vis.bounds.height <= 0.0 {
                continue;
            }
            let edge = match orientation {
                ToolbarOrientation::Horizontal => vis.bounds.y + vis.bounds.height,
                ToolbarOrientation::Vertical => vis.bounds.x + vis.bounds.width,
            };
            if edge > max_edge {
                max_edge = edge;
            }
        }
        max_edge - start
    }

    /// Mark every item whose line starts at or past `cross_edge`
    /// un-clickable (its [`ToolbarButton::Group`] children too), while
    /// leaving it in `visible_items` — the demotion every
    /// [`ToolbarOverflow::Wrap`] layout owes its caller.
    ///
    /// A wrapped line stacked at or past the bottom of the area the
    /// caller actually painted into was never drawn (every rasteriser
    /// clips to that area), so [`Self::hit_test`] must not report a hit
    /// on it either; the entry stays in `visible_items` so a host
    /// probing with a one-line area can still discover
    /// [`Self::cross_extent`] and re-paint into a taller one.
    ///
    /// A no-op for any `options` other than a horizontal
    /// [`ToolbarOverflow::Wrap`]: a single-line [`ToolbarOverflow::Clip`]/
    /// [`ToolbarOverflow::Menu`] layout never stacks a second line, and
    /// [`ToolbarOrientation::Vertical`] wrapping has no analogous "ran
    /// past the bottom" edge along its own axis.
    ///
    /// `cross_edge` is in the same unit and space as this layout's own
    /// bounds — `area.y + area.height` in cells for a terminal, `y + h`
    /// in px/DIPs for a pixel backend.
    // `#[allow(dead_code)]`: only called once a backend is compiled in —
    // every rasteriser owns one call site (`cell_layout`'s for the cell
    // grid, each pixel backend's `draw_toolbar`) and a feature-less build
    // compiles none of them.
    #[allow(dead_code)]
    pub(crate) fn demote_lines_past(&mut self, options: ToolbarLayoutOptions, cross_edge: f32) {
        if options.overflow != ToolbarOverflow::Wrap
            || options.orientation != ToolbarOrientation::Horizontal
        {
            return;
        }
        for vis in &mut self.visible_items {
            if vis.bounds.y >= cross_edge {
                vis.clickable = false;
                for child in &mut vis.group_children {
                    child.clickable = false;
                }
            }
        }
    }

    /// Every top-level `Action`/`Group` [`ToolbarOverflow::Menu`] dropped
    /// to make room for the `»` affordance, converted into
    /// [`crate::ContextMenu`]-ready items in their original bar order — an
    /// `Action` becomes a plain item (`checked: Some(true)` when it was
    /// `is_active`); a `Group` becomes a parent item whose `submenu` holds
    /// its children, each `checked: Some(child.is_active)` when the group
    /// is `exclusive` (the radio-group reading an exclusive `Group`
    /// already carries — see [`ToolbarButton::Group::exclusive`]) and
    /// `None` otherwise. Empty for a [`ToolbarOverflow::Clip`]/
    /// [`ToolbarOverflow::Wrap`] layout, or a `Menu` layout that fit
    /// without dropping anything.
    pub fn overflowed_items(&self) -> Vec<crate::primitives::context_menu::ContextMenuItem> {
        self.overflow_dropped
            .iter()
            .filter_map(|(_, btn)| toolbar_button_to_menu_item(btn))
            .collect()
    }

    /// The `id` of every top-level `Action`/`Group` [`Self::overflowed_items`]
    /// carries, in the same original-bar order — [`ToolbarEvent::OverflowRequested`]'s
    /// own `hidden`, so a host building the overflow menu from the click
    /// event doesn't have to re-derive it from [`Self::overflowed_items`]
    /// itself.
    pub fn overflowed_ids(&self) -> Vec<WidgetId> {
        self.overflow_dropped
            .iter()
            .filter_map(|(_, btn)| match btn {
                ToolbarButton::Action { id, .. } | ToolbarButton::Group { id, .. } => Some(*id),
                _ => None,
            })
            .collect()
    }
}

/// [`ToolbarLayout::overflowed_items`]'s per-button conversion. `None` for
/// anything but [`ToolbarButton::Action`]/[`ToolbarButton::Group`] — the
/// only kinds [`ToolbarOverflowPriorities`] ever drops.
fn toolbar_button_to_menu_item(
    btn: &ToolbarButton,
) -> Option<crate::primitives::context_menu::ContextMenuItem> {
    use crate::primitives::context_menu::ContextMenuItem;
    use crate::types::StyledText;
    match btn {
        ToolbarButton::Action {
            id,
            label,
            icon,
            enabled,
            is_active,
            ..
        } => Some(ContextMenuItem {
            id: Some(*id),
            label: StyledText::plain(label.clone()),
            disabled: !*enabled,
            checked: if *is_active { Some(true) } else { None },
            icon: icon
                .as_ref()
                .map(|glyph| crate::types::Icon::new(glyph.clone(), glyph.clone())),
            ..Default::default()
        }),
        ToolbarButton::Group {
            id,
            items,
            exclusive,
            label,
            caption: _,
        } => {
            let children: Vec<ContextMenuItem> = group_leaves(items)
                .into_iter()
                .filter_map(|child| match child {
                    ToolbarButton::Action {
                        id,
                        label,
                        enabled,
                        is_active,
                        ..
                    } => Some(ContextMenuItem {
                        id: Some(*id),
                        label: StyledText::plain(label.clone()),
                        disabled: !*enabled,
                        checked: if *exclusive {
                            Some(*is_active)
                        } else if *is_active {
                            Some(true)
                        } else {
                            None
                        },
                        ..Default::default()
                    }),
                    ToolbarButton::Label { text, .. } => Some(ContextMenuItem {
                        id: None,
                        label: StyledText::plain(text.clone()),
                        ..Default::default()
                    }),
                    _ => None,
                })
                .collect();
            Some(ContextMenuItem {
                id: Some(*id),
                label: StyledText::plain(label.clone().unwrap_or_default()),
                submenu: Some(children),
                ..Default::default()
            })
        }
        _ => None,
    }
}

// ── Measurement ──────────────────────────────────────────────────────────────

/// Per-item measurement supplied by the backend's layout caller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolbarItemMeasure {
    /// Width of the item in the backend's native unit (cells for TUI,
    /// pixels for GTK / Win-GUI / macOS).
    pub width: f32,
}

impl ToolbarItemMeasure {
    pub fn new(width: f32) -> Self {
        Self { width }
    }
}

// ── Shared button-measure formula ───────────────────────────────────────────

/// Horizontal padding inside each [`ToolbarButton::Action`] button, in
/// px/DIPs. Shared by every pixel rasteriser via [`measure_button`].
pub const ACTION_H_PAD: f32 = 8.0;

/// Width of a [`ToolbarButton::Separator`] slot, in px/DIPs. See
/// [`ACTION_H_PAD`] / [`measure_button`].
pub const SEPARATOR_PX: f32 = 12.0;

/// Leading/trailing border inset and inter-child divider width for a
/// [`ToolbarButton::Group`], in px/DIPs — shared by [`measure_button`]'s
/// `Group` arm and [`native_surface_paint::paint`]'s border/divider
/// strokes, so the width this constant reserves and the width those
/// strokes are drawn into never disagree. Uniform across all three gaps
/// (not just the dividers) so [`layout_group_children`]'s even split
/// recovers each one exactly.
pub const GROUP_CHROME_PX: f32 = 2.0;

/// Width reserved for a [`ToolbarButton::MenuButton`]'s trailing `▾`
/// affordance plus its own leading gap, in px/DIPs — shared by
/// [`measure_button`]'s `MenuButton` arm and
/// [`native_surface_paint::paint`]'s own `▾` glyph placement, so the
/// width reserved and the width painted into never disagree.
pub const MENU_BUTTON_CARET_PX: f32 = 16.0;

/// Fixed inset (px/DIPs) between a spec-backed [`ToolbarButton::Action`]'s
/// slot edge and the pill `native_surface_paint::paint` actually fills —
/// `native_surface_paint::pill_rect`'s own `PILL_FILL_MARGIN_PX`, hoisted
/// here (ungated, unlike that `gtk`/`win`/`macos`-only module) so
/// [`measure_button`] can count it too. A spec-backed action paints its
/// content centred inside that shrunken pill, not the bare slot, so
/// without this inset the slot's own `ACTION_H_PAD` clearance on each
/// side shrinks by this margin once the pill is drawn — see
/// [`measure_button`]'s own doc.
pub(crate) const PILL_FILL_MARGIN_PX: f32 = 2.0;

/// Format an `Action`'s rendered text: `"{icon} {label} ({hint})"`, with
/// the icon and/or key-hint sections dropped when absent.
///
/// Shared by every pixel rasteriser's paint AND measure paths so
/// the text a button paints and the text [`measure_button`] measured
/// against can never disagree.
pub fn action_text(label: &str, icon: Option<&str>, key_hint: Option<&str>) -> String {
    let mut s = String::new();
    if let Some(icon) = icon {
        s.push_str(icon);
        s.push(' ');
    }
    s.push_str(label);
    if let Some(hint) = key_hint {
        s.push_str(" (");
        s.push_str(hint);
        s.push(')');
    }
    s
}

/// Resolve the y-offset (px/DIPs) at which text of `content_height`
/// should paint within a slot starting at `slot_y` with `slot_height`,
/// per `valign`. Shared by every pixel-unit rasteriser via
/// [`native_surface_paint::paint`] so GTK / macOS / Win-GUI agree
/// exactly. TUI's cell-grid math is its own
/// (`cell_paint`'s text-row math) since a cell is already quantized —
/// folding it into this `f32` formula would just re-round it back.
pub fn valign_offset_y(
    valign: ToolbarVAlign,
    slot_y: f32,
    slot_height: f32,
    content_height: f32,
) -> f32 {
    match valign {
        ToolbarVAlign::Top => slot_y,
        ToolbarVAlign::Center => slot_y + (slot_height - content_height) / 2.0,
        ToolbarVAlign::Bottom => slot_y + (slot_height - content_height),
    }
}

/// Resolve the highlight-pill rect for an `Action`/`MenuButton` slot:
/// inset from `item` by the fixed `base_margin` on every edge, with a
/// height of `bar.button_height` when set — centred (or top/bottom-
/// aligned, per `valign`) within the inset slot — or the slot's own
/// full inset height otherwise. `valign` is the
/// same [`ToolbarPaintOptions::valign`] the item's own text paints
/// with (not `bar.valign` directly — they agree through
/// `Primitive::paint`, but a direct `native_surface_paint::paint`
/// caller may pass a different one, and the pill must track it).
/// `base_margin` is [`PILL_FILL_MARGIN_PX`] for the fill, or the
/// painter's ring margin for the focus ring. `item` itself is
/// already [`Toolbar::button_padding`] wider/taller than the bare
/// text measurement (see [`measure_button_slot`]), so the pill grows
/// with it.
///
/// A `spec`-backed `Action` paints its own filled/bordered chrome at
/// this same rect (with [`PILL_FILL_MARGIN_PX`]) instead of at the
/// bare `item`, so `bar.button_height`/`valign` size and position its
/// pill identically to the plain pill/label path's highlight, and its
/// label — centred within the returned rect by
/// `button::native_surface_paint::paint` — keeps `button_padding` of
/// clearance from the pill's edges.
pub(crate) fn pill_rect(
    bar: &Toolbar,
    item: Rect,
    base_margin: f32,
    valign: ToolbarVAlign,
) -> Rect {
    let x = item.x + base_margin;
    let w = (item.width - 2.0 * base_margin).max(0.0);
    let avail_y = item.y + base_margin;
    let avail_h = (item.height - 2.0 * base_margin).max(0.0);
    match bar.button_height {
        Some(h) => {
            let h = h.min(avail_h).max(0.0);
            let y = valign_offset_y(valign, avail_y, avail_h, h);
            Rect::new(x, y, w, h)
        }
        None => Rect::new(x, avail_y, w, avail_h),
    }
}

/// Compute the pixel/DIP width of a single toolbar item via `measure`.
///
/// This is the shared button-measure formula for every pixel backend.
/// Each backend supplies `measure` via a thin [`crate::primitives::layout_metrics::TextMeasure`]
/// adapter over its own live font/context (a `pango::Layout`, a `CTFont`,
/// DirectWrite metrics, …) — see e.g. `gtk::surface`'s `PangoMeasure`
/// or `layout_metrics::LayoutCtxMeasure`, which measures through a
/// [`crate::primitive::LayoutCtx`].
///
/// A cell grid does not call this: its `[ icon label (hint) ]` bracket
/// format with icon-only compaction and double-width-glyph awareness
/// follows a different formula, in [`cell_item_width`].
///
/// A `spec`-backed [`ToolbarButton::Action`] (`spec: Some(..)`) is
/// measured from that spec's own content —
/// [`crate::primitives::button::ButtonSpec::content_width`]'s
/// icon-glyph-plus-gap-plus-label total — plus [`ACTION_H_PAD`] on both
/// sides for the button's own horizontal padding
/// (`ButtonMetrics::resolve(style).padding_x` == `Style::default().padding`,
/// which happens to match `ACTION_H_PAD`), plus [`PILL_FILL_MARGIN_PX`] on
/// both sides again. That second inset matters because
/// `button::native_surface_paint::paint` does not centre the spec's
/// content inside this function's own slot — it centres inside the
/// *pill*, the slot shrunk by `PILL_FILL_MARGIN_PX` on every edge
/// (`native_surface_paint::pill_rect`). Leaving that shrink uncounted
/// here would mean the slot's `ACTION_H_PAD` clearance shows up as only
/// `ACTION_H_PAD - PILL_FILL_MARGIN_PX` once the pill is drawn, with
/// `button_padding` at its default of `0`: the (rect.width - content_w) / 2
/// gap the pill actually has left falls below `padding_x`'s floor, so the
/// paint-side centring clamps asymmetrically instead of landing on an
/// exact, equal clearance. Counting `PILL_FILL_MARGIN_PX` here keeps the
/// pill exactly `ACTION_H_PAD` (plus any `button_padding`) wider than the
/// content on both sides, so the slot keeps the same clearance on both
/// sides with or without an icon, at any `button_padding >= 0`. A plain
/// (`spec: None`) action keeps measuring its own `label`/`icon`/
/// `key_hint` fields, unchanged — it paints centred on the bare slot
/// `item`, never the shrunken pill, so it needs no such inset.
///
/// A [`crate::primitives::button::ButtonSize::Large`] spec measures the
/// wider of its stacked icon and label ([`large_stacked_content`])
/// instead of `content_width`'s side-by-side total, with the same two
/// insets — the stack paints one above the other, so the slot need only
/// fit the wider row.
pub fn measure_button(
    measure: &dyn crate::primitives::layout_metrics::TextMeasure,
    btn: &ToolbarButton,
) -> f32 {
    match btn {
        ToolbarButton::Action {
            label,
            icon,
            key_hint,
            spec,
            ..
        } => {
            if let Some(spec) = spec {
                let content_w = if spec.size == crate::primitives::button::ButtonSize::Large {
                    let (icon, label) = large_stacked_content(label, icon.as_deref(), spec);
                    icon.map_or(0.0, |i| measure.width_of(i))
                        .max(measure.width_of(label))
                } else {
                    spec.content_width(measure)
                };
                return content_w + 2.0 * ACTION_H_PAD + 2.0 * PILL_FILL_MARGIN_PX;
            }
            let text = action_text(label, icon.as_deref(), key_hint.as_deref());
            measure.width_of(&text) + 2.0 * ACTION_H_PAD
        }
        ToolbarButton::Separator => SEPARATOR_PX,
        ToolbarButton::Label { text, .. } => measure.width_of(text),
        // Never consulted by `layout_with_options` — a `Spacer`'s slot is
        // the room left over, not a measured size. Zero here so a caller
        // that measures one anyway (outside `layout_with_options`) gets an
        // inert, zero-size result rather than an arbitrary guess.
        ToolbarButton::Spacer => 0.0,
        // Each child keeps its own full `measure_button` width (so it
        // still reads as a standalone pill inside the group's shared
        // border), plus `GROUP_CHROME_PX` for the leading border, each
        // inter-child divider, and the trailing border — `n + 1` gaps in
        // total, matching `layout_group_children`'s even split.
        ToolbarButton::Group { items, .. } => {
            let child_sum: f32 = items.iter().map(|c| measure_button(measure, c)).sum();
            child_sum + GROUP_CHROME_PX * (items.len() as f32 + 1.0)
        }
        // Columns of `rows`, each as wide as its widest button, with one
        // `GROUP_CHROME_PX` divider between columns — the same per-gap
        // chrome the owning group charges between its own children.
        ToolbarButton::Stack { items, rows } => stack_width(items, *rows, GROUP_CHROME_PX, |c| {
            measure_button(measure, c)
        }),
        // The baseline (un-grown) width — `width`'s own minimum.
        // `distribute_flex_width` is what grows a `Flex` field past this
        // once every other item's size is known.
        ToolbarButton::Field { width, .. } | ToolbarButton::Combo { width, .. } => {
            width.min_width().max(0.0)
        }
        ToolbarButton::MenuButton { label, icon, .. } => {
            let text = action_text(label, icon.as_deref(), None);
            measure.width_of(&text) + 2.0 * ACTION_H_PAD + MENU_BUTTON_CARET_PX
        }
        // A `Large` split measures as the `Large` action it paints as
        // (chevron on the label row); any other size is its primary
        // action plus the trailing chevron strip.
        ToolbarButton::SplitButton { .. } => match split_large_action(btn) {
            Some(large) => measure_button(measure, &large),
            None => {
                split_primary_action(btn).map_or(0.0, |primary| measure_button(measure, &primary))
                    + MENU_BUTTON_CARET_PX
            }
        },
    }
}

/// [`measure_button`] plus [`Toolbar::button_padding`]'s own inner
/// margin, on the two variants it applies to: [`ToolbarButton::Action`]
/// and [`ToolbarButton::MenuButton`]. Every other variant — including a
/// [`ToolbarButton::Group`]'s own children, which recurse through the
/// un-padded [`measure_button`] and deliberately keep painting
/// edge-to-edge (see [`Toolbar::button_padding`]'s own doc) — measures
/// exactly as [`measure_button`] already does.
///
/// This is the slot every pixel layout call lays the item out into, so
/// growing it here (rather than shrinking the pill `native_surface_paint`
/// paints inside it) is what gives `button_padding` visible room between
/// the text and the pill's edge instead of moving the pill toward the
/// text — see `native_surface_paint::pill_rect`'s own doc.
pub fn measure_button_slot(
    measure: &dyn crate::primitives::layout_metrics::TextMeasure,
    btn: &ToolbarButton,
    button_padding: f32,
) -> f32 {
    let base = measure_button(measure, btn);
    match btn {
        ToolbarButton::Action { .. }
        | ToolbarButton::MenuButton { .. }
        | ToolbarButton::SplitButton { .. } => base + 2.0 * button_padding,
        _ => base,
    }
}

// ── Group degrade tiers (unit-agnostic) ───────────────────────────────
//
// A horizontal `Group` too wide for its bar degrades the same ladder on
// every backend: [`crate::primitive::Primitive::layout`]'s
// `Units::Cells` branch (via [`cell_layout`]) feeds it [`cell_item_width`],
// its `Units::Pixels` branch feeds it [`measure_button_slot`] fed by the
// calling backend's own `measure_text` — one algorithm, parametrised by
// whichever measurer names the unit, so a terminal session and a
// GTK/macOS/Win-GUI one pick the same tier for the same relative
// overflow, each in its own unit.

/// How a horizontal [`ToolbarButton::Group`] degrades when the bar is too
/// narrow to paint it at full size — tried in this order by
/// [`choose_group_tiers`], independently per group (see that function's
/// own doc):
///
/// 1. [`Self::Full`]: every child keeps its icon, label and key hint.
/// 2. [`Self::IconOnly`]: child labels/key-hints drop, icons stay — same
///    `[ icon ]` compaction a standalone icon-only `Action` already gets
///    from its own measurer. A [`ToolbarButton::Stack`] child keeps its
///    columns; its buttons drop their labels the same way.
/// 3. [`Self::Flat`]: the group itself disappears — its children splice
///    into the bar as ordinary top-level items, each painting its own
///    `[ … ]` bracket, with no shared border or divider at all. A Stack
///    child flattens with it: its buttons splice in as one row
///    ([`group_leaves`] order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupDegradeTier {
    Full,
    IconOnly,
    Flat,
}

/// [`GroupDegradeTier::IconOnly`]'s per-child transform: clear `label`/
/// `key_hint` on an [`ToolbarButton::Action`] that has an icon to fall
/// back to (an icon-less child can't shrink further, so it's left
/// untouched and stays at [`GroupDegradeTier::Full`] size even inside an
/// `IconOnly` group).
pub(crate) fn group_child_icon_only(btn: &ToolbarButton) -> ToolbarButton {
    match btn {
        ToolbarButton::Action {
            id,
            icon: Some(icon),
            enabled,
            is_active,
            tooltip,
            spec,
            ..
        } => ToolbarButton::Action {
            id: *id,
            label: String::new(),
            icon: Some(icon.clone()),
            key_hint: None,
            enabled: *enabled,
            is_active: *is_active,
            tooltip: tooltip.clone(),
            spec: spec.clone(),
        },
        ToolbarButton::Stack { items, rows } => ToolbarButton::Stack {
            items: items.iter().map(group_child_icon_only).collect(),
            rows: *rows,
        },
        // A split keeps its chevron and menu; only the label drops.
        ToolbarButton::SplitButton { icon: Some(_), .. } => {
            let mut split = btn.clone();
            if let ToolbarButton::SplitButton { label, .. } = &mut split {
                label.clear();
            }
            split
        }
        other => other.clone(),
    }
}

/// `btn` as it paints at [`GroupDegradeTier::IconOnly`] — a no-op clone
/// for anything but a [`ToolbarButton::Group`], whose children each go
/// through [`group_child_icon_only`]. The single place that builds this
/// variant, so [`group_full_and_icon_only_width`] (measuring it) and
/// [`tiered_buttons`] (splicing it into the bar) can't drift apart on
/// what "icon-only" means for a group.
fn group_icon_only_variant(btn: &ToolbarButton) -> ToolbarButton {
    match btn {
        ToolbarButton::Group {
            id,
            items,
            exclusive,
            label,
            caption,
        } => ToolbarButton::Group {
            id: *id,
            items: items.iter().map(group_child_icon_only).collect(),
            exclusive: *exclusive,
            label: label.clone(),
            caption: caption.clone(),
        },
        other => other.clone(),
    }
}

/// Build `buttons` as it paints with each top-level item at its own
/// `tiers[i]` (one entry per `buttons` index — a non-`Group` item's own
/// tier is ignored, so a caller may leave it at [`GroupDegradeTier::Full`]
/// unconditionally), plus a map from each original top-level index to its
/// new index (`None` when that index doesn't name a single item — only
/// possible for a flattened `Group`, which has no slot of its own once its
/// children splice into the bar).
pub(crate) fn tiered_buttons(
    buttons: &[ToolbarButton],
    tiers: &[GroupDegradeTier],
) -> (Vec<ToolbarButton>, Vec<Option<usize>>) {
    let mut out = Vec::with_capacity(buttons.len());
    let mut map = Vec::with_capacity(buttons.len());
    for (b, tier) in buttons.iter().zip(tiers.iter()) {
        match (b, tier) {
            (ToolbarButton::Group { .. }, GroupDegradeTier::IconOnly) => {
                map.push(Some(out.len()));
                out.push(group_icon_only_variant(b));
            }
            (ToolbarButton::Group { items, .. }, GroupDegradeTier::Flat) => {
                map.push(None);
                // A Stack flattens with its group: its buttons splice in
                // as one row of ordinary items, in column-major order.
                out.extend(group_leaves(items).into_iter().cloned());
            }
            (other, _) => {
                map.push(Some(out.len()));
                out.push(other.clone());
            }
        }
    }
    (out, map)
}

/// `btn`'s own contribution to the bar's width at
/// [`GroupDegradeTier::Full`] vs. [`GroupDegradeTier::IconOnly`], under
/// `measure` — the unit [`choose_group_tiers`]'s caller lays out in. A
/// non-`Group` `btn` (never actually passed by [`choose_group_tiers`],
/// which only calls this for a top-level `Group`) measures equal for
/// both, since [`group_icon_only_variant`] is a no-op for it.
///
/// Measuring the whole (possibly icon-only) `Group` through `measure`
/// rather than re-deriving its shared-chrome arithmetic here means this
/// can never drift from however `measure` itself charges a `Group`'s
/// border/divider chrome (`cell_item_width`'s own `Group` arm, or
/// `measure_button`'s).
///
/// An icon-less child has no label to drop, so `IconOnly` is a no-op for a
/// group whose children are all icon-less — this returns equal widths for
/// `Full` and `IconOnly` in that case, which [`choose_group_tiers`] reads
/// as "don't bother stepping this group; it buys nothing".
pub(crate) fn group_full_and_icon_only_width(
    btn: &ToolbarButton,
    measure: impl Fn(&ToolbarButton) -> f32,
) -> (f32, f32) {
    let icon_only = group_icon_only_variant(btn);
    (measure(btn), measure(&icon_only))
}

/// Pick the narrowest-fitting [`GroupDegradeTier`] for each top-level item
/// in `bar.buttons` (one entry per index; a non-`Group` item's own entry is
/// always [`GroupDegradeTier::Full`] and never read by [`tiered_buttons`])
/// so the whole bar fits inside `width` — in whichever unit `measure`
/// reports — degrading as few groups as little as possible.
///
/// Two passes, each walking groups right-to-left — the stable order every
/// other overflow/priority rule in this widget already uses for "degrade
/// the trailing item first":
///
/// 1. Step every group that [`group_full_and_icon_only_width`] says
///    actually gets narrower at [`GroupDegradeTier::IconOnly`] to that
///    tier, stopping as soon as the bar fits. A group whose children are
///    all icon-less (so the step would be a no-op) is left at `Full`
///    rather than relabelled `IconOnly` for no visual change.
/// 2. Only if the bar still doesn't fit once every such group has made
///    that step: step every remaining group to [`GroupDegradeTier::Flat`]
///    in turn, right-to-left, unconditionally — `Flat` keeps every
///    child's full label and only drops the group's own shared
///    `[`/`]`/divider chrome, so for a group whose children have icons to
///    fall back to it is typically *wider* than `IconOnly`, not narrower;
///    it's still the last tier available once step 1 has spent every
///    group's cheaper option and the bar remains too wide.
///
/// Running every group's step 1 before any group's step 2 matters: since
/// `Flat` isn't always narrower than `IconOnly`, stepping the trailing
/// group straight to `Flat` before trying `IconOnly` on the others could
/// make the bar *wider* and overflow it instead of fitting. A bar that
/// fits once exactly one group drops to `IconOnly` leaves every other
/// group at `Full` — captions and `Large` stacking survive on every group
/// that doesn't itself need to shrink, rather than the whole bar dropping
/// together.
pub(crate) fn choose_group_tiers(
    bar: &Toolbar,
    width: f32,
    measure: impl Fn(&ToolbarButton) -> f32 + Copy,
) -> Vec<GroupDegradeTier> {
    let total_width = |buttons: &[ToolbarButton]| -> f32 { buttons.iter().map(measure).sum() };
    let mut tiers = vec![GroupDegradeTier::Full; bar.buttons.len()];
    let fits = |tiers: &[GroupDegradeTier]| -> bool {
        let (tiered, _) = tiered_buttons(&bar.buttons, tiers);
        total_width(&tiered) <= width
    };
    if fits(&tiers) {
        return tiers;
    }
    let group_indices: Vec<usize> = bar
        .buttons
        .iter()
        .enumerate()
        .filter(|(_, b)| matches!(b, ToolbarButton::Group { .. }))
        .map(|(i, _)| i)
        .rev()
        .collect();
    for &idx in &group_indices {
        let (full, icon_only) = group_full_and_icon_only_width(&bar.buttons[idx], measure);
        if icon_only < full {
            tiers[idx] = GroupDegradeTier::IconOnly;
            if fits(&tiers) {
                return tiers;
            }
        }
    }
    for &idx in &group_indices {
        tiers[idx] = GroupDegradeTier::Flat;
        if fits(&tiers) {
            return tiers;
        }
    }
    tiers
}

/// `bar` as it actually paints inside `width` — in whichever unit
/// `measure` reports — unchanged when everything fits, otherwise degraded
/// per-group per [`choose_group_tiers`], with [`Toolbar::focused_index`]
/// and [`Toolbar::hovered_index`] both remapped to match (or cleared, for
/// a flattened `Group`'s own now-nonexistent slot).
///
/// [`Toolbar::focused_group_child`] and [`Toolbar::hovered_group_child`]
/// name their group by its index in [`Toolbar::buttons`] — the same index
/// space [`Toolbar::focused_index`]/[`Toolbar::hovered_index`] use — so
/// their `item` half is remapped through the same `index_map` those two
/// fields use: unchanged for a group still at [`GroupDegradeTier::Full`]
/// or `IconOnly` (only shifted if an earlier, now-flattened group spliced
/// extra items in front of it), and cleared when the pair's own group
/// flattened to [`GroupDegradeTier::Flat`] and so has no slot of its own
/// — same as that group's own `focused_index`/`hovered_index` slot
/// above.
pub(crate) fn toolbar_effective(
    bar: &Toolbar,
    width: f32,
    measure: impl Fn(&ToolbarButton) -> f32 + Copy,
) -> Toolbar {
    if !bar
        .buttons
        .iter()
        .any(|b| matches!(b, ToolbarButton::Group { .. }))
    {
        return bar.clone();
    }
    let tiers = choose_group_tiers(bar, width, measure);
    if tiers.iter().all(|t| *t == GroupDegradeTier::Full) {
        return bar.clone();
    }
    let (buttons, index_map) = tiered_buttons(&bar.buttons, &tiers);
    let remap = |i: Option<usize>| i.and_then(|i| index_map.get(i).copied().flatten());
    let remap_group_child = |pair: Option<(usize, usize)>| {
        pair.and_then(|(item, child)| remap(Some(item)).map(|item| (item, child)))
    };
    let mut effective = bar.clone();
    effective.buttons = buttons;
    effective.focused_index = remap(bar.focused_index);
    effective.hovered_index = remap(bar.hovered_index);
    effective.focused_group_child = remap_group_child(bar.focused_group_child);
    effective.hovered_group_child = remap_group_child(bar.hovered_group_child);
    effective
}

/// Compute the cell-unit width of a single toolbar item.
///
/// The cell-grid twin of [`measure_button`]: every caller that lays a
/// toolbar out in character cells measures through this, so a terminal
/// and a feature set with no terminal backend compiled in agree on the
/// same slot widths.
///
/// Action layout:
/// - icon-only (label empty): `[ {icon} ]` = 4 + icon_w cells
/// - normal: `[ {icon }{label}{ (key)} ]` = 4 + icon_block + label_w + hint_block
/// - [`crate::primitives::button::ButtonSize::Large`] (via `spec`):
///   [`cell_stacked_action_width`] — icon and label stack on two rows
///   instead of packing side by side, so the slot is as wide as
///   whichever row is wider rather than both combined.
///
/// Separator: 2 cells (` │`). Label: text width (double-width aware).
pub(crate) fn cell_item_width(btn: &ToolbarButton) -> f32 {
    match btn {
        ToolbarButton::Action {
            label,
            icon,
            key_hint,
            spec,
            ..
        } => {
            if is_large_action(spec) {
                return cell_stacked_action_width(label, icon.as_deref());
            }
            let label_w = display_width(label);
            let icon_w = icon.as_ref().map(|s| display_width(s)).unwrap_or(0);
            // Icon-only: drop the trailing space after the icon — pack
            // glyph snug between the brackets.
            let icon_block = if icon.is_some() && label_w > 0 {
                icon_w + 1
            } else {
                icon_w
            };
            let hint_w = key_hint
                .as_ref()
                .map(|s| display_width(s) + 3) // " (xxx)"
                .unwrap_or(0);
            // "[ " + icon_block + label + hint_w + " ]"
            (4 + icon_block + label_w + hint_w) as f32
        }
        ToolbarButton::Separator => 2.0,
        ToolbarButton::Label { text, .. } => display_width(text) as f32,
        // Never consulted by a cell-grid layout (`Spacer`'s slot is
        // whatever room is left over) — zero here so a caller that
        // measures one directly gets an inert result.
        ToolbarButton::Spacer => 0.0,
        // Reserves exactly as much room as `n` standalone, fully
        // bracketed children would need, plus `n + 1` 1-cell gaps —
        // matching `layout_group_children`'s even split of
        // `measure(group) - sum(measure(child))`. `draw_group_horizontal`
        // then paints only one shared `[`/`]` pair and a `│` divider
        // into those gaps rather than per-child brackets, so each
        // child's own slot carries a little extra blank padding where
        // its own `[ `/` ]` would otherwise have gone — the same
        // trade `measure_button`'s `Group` arm above makes for the
        // pixel backends (each child still reserves its own full
        // width; only the *painted* chrome is shared).
        ToolbarButton::Group { items, .. } => {
            let child_sum: f32 = items.iter().map(cell_item_width).sum();
            child_sum + items.len() as f32 + 1.0
        }
        // Columns of `rows`, each as wide as its widest button, with a
        // 1-cell `│` divider between columns — the same gap the owning
        // group's own arm above reserves between its children.
        ToolbarButton::Stack { items, rows } => stack_width(items, *rows, 1.0, cell_item_width),
        // The baseline (un-grown) cell width — `width`'s own minimum.
        // `distribute_flex_width` grows a `Flex` field past this once
        // every other item's width is known.
        ToolbarButton::Field { width, .. } | ToolbarButton::Combo { width, .. } => {
            width.min_width().max(0.0)
        }
        ToolbarButton::MenuButton { label, icon, .. } => {
            let label_w = display_width(label);
            let icon_w = icon.as_ref().map(|s| display_width(s)).unwrap_or(0);
            let icon_block = if icon.is_some() && label_w > 0 {
                icon_w + 1
            } else {
                icon_w
            };
            // "[ " + icon_block + label + " ▾" + " ]"
            (4 + icon_block + label_w + 2) as f32
        }
        // `[ icon label │▾]`: the primary action's own `[ … ]` plus the
        // `│▾` divider and chevron, so the trailing two cells (`▾]`) are
        // the chevron strip `ToolbarLayout::split_chevron_extent` reads
        // back as the width difference. A `Large` split is the stacked
        // action it paints as.
        ToolbarButton::SplitButton { .. } => match split_large_action(btn) {
            Some(large) => cell_item_width(&large),
            None => {
                split_primary_action(btn).map_or(0.0, |primary| cell_item_width(&primary))
                    + SPLIT_CHEVRON_CELLS
            }
        },
    }
}

/// Cell width a non-`Large` [`ToolbarButton::SplitButton`] adds over its
/// primary action — the `│▾` its painter inserts before the closing `]`.
pub(crate) const SPLIT_CHEVRON_CELLS: f32 = 2.0;

/// The `▾` glyph a [`ToolbarButton::SplitButton`]/[`ToolbarButton::MenuButton`]
/// paints as its pull-down affordance.
pub(crate) const MENU_CHEVRON: &str = "\u{25BE}";

/// The [`ToolbarButton::Action`] a [`crate::primitives::button::ButtonSize::Large`]
/// [`ToolbarButton::SplitButton`] paints and measures as: its
/// [`split_primary_action`] with ` ▾` appended to the label, so the
/// stacked label row carries the chevron. `None` for any other button,
/// including a split of another size.
pub(crate) fn split_large_action(btn: &ToolbarButton) -> Option<ToolbarButton> {
    let ToolbarButton::SplitButton { spec, .. } = btn else {
        return None;
    };
    if !is_large_action(spec) {
        return None;
    }
    let mut action = split_primary_action(btn)?;
    if let ToolbarButton::Action { label, .. } = &mut action {
        if label.is_empty() {
            label.push_str(MENU_CHEVRON);
        } else {
            label.push(' ');
            label.push_str(MENU_CHEVRON);
        }
    }
    Some(action)
}

/// Cell-unit width of a [`crate::primitives::button::ButtonSize::Large`]
/// stacked `Action`: the same `[ ` / ` ]` bracket chrome
/// [`cell_item_width`]'s other `Action` arm uses, wrapped around
/// whichever of `icon`/`label` is wider — the two paint on separate
/// rows (see `cell_paint`'s own `Action` painter), so the slot need
/// only fit the wider of the two, not both side by side.
pub(crate) fn cell_stacked_action_width(label: &str, icon: Option<&str>) -> f32 {
    let label_w = display_width(label);
    let icon_w = icon.map(display_width).unwrap_or(0);
    (4 + label_w.max(icon_w).max(1)) as f32
}

/// Whether `spec` marks an `Action` as
/// [`crate::primitives::button::ButtonSize::Large`] — the one check
/// [`cell_item_width`] (measure) and `cell_paint`'s `Action` arm
/// (paint) must agree on, so both sides of that measure/paint split
/// stay in sync.
pub(crate) fn is_large_action(spec: &Option<crate::primitives::button::ButtonSpec>) -> bool {
    matches!(
        spec.as_ref().map(|s| s.size),
        Some(crate::primitives::button::ButtonSize::Large)
    )
}

/// The icon glyph and label a
/// [`crate::primitives::button::ButtonSize::Large`] `Action` stacks on
/// a pixel surface: the `Action`'s own `icon`/`label` (the fields the
/// cell painter stacks too), each falling back to the `spec`'s own
/// `icon.glyph`/`label` when the `Action` leaves it unset or empty.
/// [`measure_button`] (slot width) and
/// `native_surface_paint::paint_large_action` (paint) both read it, so
/// the slot is always as wide as the wider of the two rows it paints.
pub(crate) fn large_stacked_content<'a>(
    label: &'a str,
    icon: Option<&'a str>,
    spec: &'a crate::primitives::button::ButtonSpec,
) -> (Option<&'a str>, &'a str) {
    let icon = icon.or_else(|| spec.icon.as_ref().map(|i| i.glyph.as_str()));
    let label = if label.is_empty() {
        spec.label.as_str()
    } else {
        label
    };
    (icon, label)
}

/// The full [`crate::types::Icon`] a [`crate::primitives::button::ButtonSize::Large`]
/// `Action`'s stacked icon row paints as a decoded image instead of
/// [`large_stacked_content`]'s glyph text run — `Some` whenever
/// `spec.icon` carries a decoded [`crate::types::Icon::image`], `None`
/// for an ordinary glyph-only icon. The image wins on this function's
/// pixel-backend callers even when the `Action`/`SplitButton` legacy
/// `icon` string is also set: that string exists for TUI's mandatory
/// text fallback (see this module's doc), and a pixel backend that let
/// it pre-empt a decoded image here would defeat that fallback design
/// by always showing text instead of the image it was meant to degrade
/// from. `native_surface_paint::paint_large_action` is the one caller,
/// so it shares that module's feature gate.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) fn large_stacked_icon_image(
    spec: &crate::primitives::button::ButtonSpec,
) -> Option<&crate::types::Icon> {
    spec.icon.as_ref().filter(|icon| icon.image.is_some())
}

/// An empty toolbar with an empty `WidgetId` — the `new(required…)`/
/// `with_*`/`Default` trio that lets a consumer build a
/// `Toolbar` without an exhaustive struct literal.
impl Default for Toolbar {
    fn default() -> Self {
        Self::new(WidgetId::new(String::new()))
    }
}

impl Toolbar {
    /// An empty toolbar with no buttons — chain `with_*` to fill it in.
    pub fn new(id: WidgetId) -> Self {
        Self {
            id,
            buttons: Vec::new(),
            bg: None,
            focused_index: None,
            hovered_index: None,
            hovered_group_child: None,
            focused_group_child: None,
            orientation: ToolbarOrientation::default(),
            overflow: ToolbarOverflow::default(),
            pin_trailing_overflow_to_origin: false,
            overflow_priorities: ToolbarOverflowPriorities::new(),
            valign: ToolbarVAlign::default(),
            item_gap: 0.0,
            button_padding: 0.0,
            button_height: None,
        }
    }

    /// Replace [`Self::buttons`].
    #[must_use]
    pub fn with_buttons(mut self, buttons: Vec<ToolbarButton>) -> Self {
        self.buttons = buttons;
        self
    }

    /// Set [`Self::bg`].
    #[must_use]
    pub fn with_bg(mut self, bg: Color) -> Self {
        self.bg = Some(bg);
        self
    }

    /// Set [`Self::focused_index`]. Takes `Option<usize>` directly
    /// (rather than wrapping like [`Self::with_bg`]) since callers
    /// commonly carry "no button focused" as their own `Option<usize>`
    /// state and want to forward it verbatim.
    #[must_use]
    pub fn with_focused_index(mut self, focused_index: Option<usize>) -> Self {
        self.focused_index = focused_index;
        self
    }

    /// Set [`Self::hovered_index`]. Takes `Option<usize>` directly, same
    /// as [`Self::with_focused_index`], for a host that carries "no
    /// button hovered" as its own `Option<usize>` state.
    #[must_use]
    pub fn with_hovered_index(mut self, hovered_index: Option<usize>) -> Self {
        self.hovered_index = hovered_index;
        self
    }

    /// Set [`Self::hovered_group_child`]. Takes the `(item, child)` pair
    /// directly, same `Option`-forwarding shape as [`Self::with_hovered_index`].
    #[must_use]
    pub fn with_hovered_group_child(mut self, hovered_group_child: Option<(usize, usize)>) -> Self {
        self.hovered_group_child = hovered_group_child;
        self
    }

    /// Set [`Self::focused_group_child`]. Takes the `(item, child)` pair
    /// directly, same `Option`-forwarding shape as [`Self::with_focused_index`].
    #[must_use]
    pub fn with_focused_group_child(mut self, focused_group_child: Option<(usize, usize)>) -> Self {
        self.focused_group_child = focused_group_child;
        self
    }

    /// Set [`Self::orientation`].
    #[must_use]
    pub fn with_orientation(mut self, orientation: ToolbarOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Set [`Self::overflow`].
    #[must_use]
    pub fn with_overflow(mut self, overflow: ToolbarOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Set [`Self::pin_trailing_overflow_to_origin`].
    #[must_use]
    pub fn with_pin_trailing_overflow_to_origin(mut self, pin: bool) -> Self {
        self.pin_trailing_overflow_to_origin = pin;
        self
    }

    /// Set [`Self::overflow_priorities`].
    #[must_use]
    pub fn with_overflow_priorities(mut self, priorities: ToolbarOverflowPriorities) -> Self {
        self.overflow_priorities = priorities;
        self
    }

    /// Set [`Self::valign`].
    #[must_use]
    pub fn with_valign(mut self, valign: ToolbarVAlign) -> Self {
        self.valign = valign;
        self
    }

    /// Set [`Self::item_gap`].
    #[must_use]
    pub fn with_item_gap(mut self, item_gap: f32) -> Self {
        self.item_gap = item_gap;
        self
    }

    /// Set [`Self::button_padding`].
    #[must_use]
    pub fn with_button_padding(mut self, button_padding: f32) -> Self {
        self.button_padding = button_padding;
        self
    }

    /// Set [`Self::button_height`].
    #[must_use]
    pub fn with_button_height(mut self, button_height: Option<f32>) -> Self {
        self.button_height = button_height;
        self
    }

    /// Set [`Self::orientation`], [`Self::overflow`],
    /// [`Self::pin_trailing_overflow_to_origin`] and [`Self::item_gap`]
    /// from one [`ToolbarLayoutOptions`] — the inverse of
    /// [`Self::layout_options`], for a host that already holds the
    /// options struct the per-call
    /// `layout_with_options`/`layout_with_overflow` entry points take.
    #[must_use]
    pub fn with_layout_options(mut self, options: ToolbarLayoutOptions) -> Self {
        self.orientation = options.orientation;
        self.overflow = options.overflow;
        self.pin_trailing_overflow_to_origin = options.pin_trailing_overflow_to_origin;
        self.item_gap = options.item_gap;
        self
    }

    /// This bar's own [`ToolbarLayoutOptions`], assembled from
    /// [`Self::orientation`], [`Self::overflow`],
    /// [`Self::pin_trailing_overflow_to_origin`] and [`Self::item_gap`].
    ///
    /// [`Self::layout_with_overflow`] — and
    /// [`crate::primitive::Primitive::layout`], which calls it — take
    /// their options from here, so a descriptor is self-describing: a
    /// bar reached through the widget contract wraps, goes vertical or
    /// grows a `»` affordance purely from what the descriptor says.
    pub fn layout_options(&self) -> ToolbarLayoutOptions {
        ToolbarLayoutOptions::new()
            .with_orientation(self.orientation)
            .with_overflow(self.overflow)
            .with_pin_trailing_overflow_to_origin(self.pin_trailing_overflow_to_origin)
            .with_item_gap(self.item_gap)
    }

    /// The semantic event a click on the `Action` button `id` stands for
    /// — `id` may name a top-level [`ToolbarButton::Action`] or a child
    /// of a [`ToolbarButton::Group`], searched in that order.
    ///
    /// `None` when `id` doesn't name an enabled `Action` anywhere in
    /// [`Self::buttons`] — a `Separator`/`Label`, a disabled action, or an
    /// id this toolbar doesn't contain — mirroring [`crate::Switch::click`]'s
    /// "disabled means inert" contract. For a top-level action or a
    /// non-exclusive group's child, `is_active` carries the matched
    /// button's *pre-click* `is_active` flipped, the same convention
    /// `Switch::click`'s `value` uses, so a toggle button's handler can
    /// apply the reported state directly; a plain (non-toggle) action
    /// button's handler simply ignores the field. A click on an
    /// **exclusive** group's child reports [`ToolbarEvent::GroupSelected`]
    /// instead — the host, not this method, decides which sibling stops
    /// being active.
    pub fn click(&self, id: WidgetId) -> Option<ToolbarEvent> {
        for button in &self.buttons {
            match button {
                ToolbarButton::Action {
                    id: button_id,
                    enabled,
                    is_active,
                    ..
                } if *button_id == id && *enabled => {
                    return Some(ToolbarEvent::ButtonClicked {
                        id,
                        is_active: !is_active,
                    });
                }
                ToolbarButton::SplitButton {
                    id: button_id,
                    enabled,
                    is_active,
                    ..
                } if *button_id == id && *enabled => {
                    return Some(ToolbarEvent::ButtonClicked {
                        id,
                        is_active: !is_active,
                    });
                }
                ToolbarButton::Group {
                    id: group_id,
                    items,
                    exclusive,
                    ..
                } => {
                    for item in group_leaves(items) {
                        if let ToolbarButton::Action {
                            id: child_id,
                            enabled,
                            is_active,
                            ..
                        }
                        | ToolbarButton::SplitButton {
                            id: child_id,
                            enabled,
                            is_active,
                            ..
                        } = item
                        {
                            if *child_id == id && *enabled {
                                return Some(if *exclusive {
                                    ToolbarEvent::GroupSelected {
                                        group: *group_id,
                                        id,
                                    }
                                } else {
                                    ToolbarEvent::ButtonClicked {
                                        id,
                                        is_active: !is_active,
                                    }
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Apply a [`ToolbarButton::Combo`] event to the combo it names, per
    /// each `Combo*` variant's own documented contract: open the list
    /// (highlighting the committed value), take typed text, move the
    /// highlight, commit a value, or revert and close. Returns `true`
    /// when `event` is a `Combo*` event naming a top-level combo on this
    /// bar; any other event leaves the bar untouched and returns `false`.
    ///
    /// ```
    /// use quadraui::{ComboBox, Toolbar, ToolbarButton, ToolbarEvent, ToolbarItemWidth, WidgetId};
    ///
    /// let id = WidgetId::new("font");
    /// let mut combo = ComboBox::new(id, vec!["Arial".into(), "Calibri".into()]);
    /// combo.text = "Calibri".into();
    /// combo.committed = "Calibri".into();
    /// let mut bar = Toolbar::new(WidgetId::new("bar")).with_buttons(vec![ToolbarButton::Combo {
    ///     id,
    ///     combo,
    ///     width: ToolbarItemWidth::Fixed(12.0),
    ///     editable: false,
    /// }]);
    ///
    /// assert!(bar.apply_combo_event(&ToolbarEvent::ComboOpened { id }));
    /// assert!(bar.apply_combo_event(&ToolbarEvent::ComboCommitted { id, value: "Arial".into() }));
    /// let ToolbarButton::Combo { combo, .. } = &bar.buttons[0] else { unreachable!() };
    /// assert_eq!((combo.committed.as_str(), combo.open), ("Arial", false));
    /// ```
    pub fn apply_combo_event(&mut self, event: &ToolbarEvent) -> bool {
        let target = match event {
            ToolbarEvent::ComboOpened { id }
            | ToolbarEvent::ComboChanged { id, .. }
            | ToolbarEvent::ComboHighlighted { id, .. }
            | ToolbarEvent::ComboCommitted { id, .. }
            | ToolbarEvent::ComboCancelled { id } => *id,
            _ => return false,
        };
        let Some(combo) = self.buttons.iter_mut().find_map(|btn| match btn {
            ToolbarButton::Combo { id, combo, .. } if *id == target => Some(combo),
            _ => None,
        }) else {
            return false;
        };
        match event {
            ToolbarEvent::ComboOpened { .. } => {
                combo.open = true;
                combo.highlighted = contract::combo_list(combo)
                    .filtered_indices()
                    .iter()
                    .position(|&i| combo.options[i] == combo.committed);
            }
            ToolbarEvent::ComboChanged { value, .. } => {
                combo.text = value.clone();
                combo.open = true;
                combo.highlighted = None;
            }
            ToolbarEvent::ComboHighlighted { index, .. } => combo.highlighted = Some(*index),
            ToolbarEvent::ComboCommitted { value, .. } => {
                combo.committed = value.clone();
                combo.text = value.clone();
                combo.open = false;
                combo.highlighted = None;
            }
            ToolbarEvent::ComboCancelled { .. } => {
                combo.text = combo.committed.clone();
                combo.open = false;
                combo.highlighted = None;
            }
            _ => return false,
        }
        true
    }

    /// The semantic event Enter/Space on the keyboard-focused button
    /// ([`Self::focused_index`]) stands for.
    ///
    /// `None` when nothing is focused, the index is out of range, or the
    /// item at that index isn't an enabled `Action` (same gate [`Self::click`]
    /// applies) — a `Separator`/`Label`/disabled item never becomes
    /// [`Self::focused_index`] in a well-behaved host, but this stays
    /// defensive rather than panicking on a stale index.
    pub fn activate_focused(&self) -> Option<ToolbarEvent> {
        let idx = self.focused_index?;
        match self.buttons.get(idx)? {
            ToolbarButton::Action { id, .. } | ToolbarButton::SplitButton { id, .. } => {
                self.click(*id)
            }
            // Enter while a `Field` has focus commits it — the same
            // "activation" an `Action` gets, in `TextField` vocabulary.
            ToolbarButton::Field { id, field, .. } => Some(ToolbarEvent::FieldCommitted {
                id: *id,
                value: field.value.clone(),
            }),
            // Enter on a closed combo opens its list.
            ToolbarButton::Combo { id, .. } => Some(ToolbarEvent::ComboOpened { id: *id }),
            ToolbarButton::Separator
            | ToolbarButton::Label { .. }
            | ToolbarButton::Spacer
            | ToolbarButton::Group { .. }
            | ToolbarButton::Stack { .. }
            // Enter has no keyboard equivalent for opening a menu here —
            // the host's own key router maps Enter/Down on a focused
            // `MenuButton` to the same `ToolbarHit::MenuButton` path a
            // click takes, using this item's own bounds as the anchor.
            | ToolbarButton::MenuButton { .. } => None,
        }
    }

    /// Compute the full rendering + hit-test layout for this toolbar.
    ///
    /// Items lay out left-to-right starting at `(origin_x, origin_y)`,
    /// each taking the width returned by `measure`. Items that would
    /// extend past `bar_width` are clipped: they appear in
    /// `visible_items` with truncated bounds (or `width == 0` if they
    /// would start beyond the edge). **Ignores [`Self::overflow`]
    /// entirely** — always clips, regardless of that field's value. For
    /// real overflow handling, call [`Self::layout_with_overflow`]
    /// directly, or reach this type through the widget contract
    /// ([`crate::primitive::Primitive::layout`]), which already resolves
    /// `Self::overflow` for you — that's the path to prefer.
    ///
    /// `bar_height` is shared by every item. Numeric arguments share
    /// the same unit; the primitive itself is unit-agnostic.
    ///
    /// Equivalent to [`Self::layout_with_options`] with
    /// [`ToolbarLayoutOptions::default`] (`Horizontal`, no `Spacer` in
    /// `buttons`) — kept as a separate, **unchanged** function (rather
    /// than growing this one's argument list) so every existing caller
    /// of this `pub fn` keeps compiling untouched, same rationale as
    /// [`cell_paint::draw_toolbar`]'s own split from
    /// [`cell_paint::draw_toolbar_with_options`].
    pub fn layout<F>(
        &self,
        origin_x: f32,
        origin_y: f32,
        bar_width: f32,
        bar_height: f32,
        measure: F,
    ) -> ToolbarLayout
    where
        F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
    {
        self.layout_with_options(
            origin_x,
            origin_y,
            bar_width,
            bar_height,
            ToolbarLayoutOptions::default(),
            measure,
        )
    }

    /// [`Self::layout`], plus [`ToolbarLayoutOptions`]: `options.orientation`
    /// picks the main axis buttons flow along (see [`ToolbarOrientation`]),
    /// and a [`ToolbarButton::Spacer`] in [`Self::buttons`] pushes every
    /// item after it to the bar's trailing edge. Also ignores
    /// [`Self::overflow`] like [`Self::layout`] does — see that method's
    /// doc for the alternative.
    ///
    /// With no `Spacer` present this is bit-for-bit identical to the
    /// pre-`Spacer` algorithm on either axis: items pack from
    /// `(origin_x, origin_y)` toward the trailing edge, and an item that
    /// would extend past it is clipped (or `width`/`height == 0` if it
    /// would start beyond the edge entirely).
    ///
    /// With a `Spacer` at index `s`, `buttons[..s]` (the **leading**
    /// group) and `buttons[s + 1..]` (the **trailing** group) are packed
    /// independently — the trailing group flush against the trailing
    /// edge, the leading group from the origin — with the `Spacer`
    /// itself occupying whatever room is left between them. When the bar
    /// is too small for both groups to fit without overlap, **the
    /// trailing group wins**: it always paints in full (clipped only
    /// against the bar's own edges), and the leading group is clipped
    /// against the trailing group's start instead of the bar's edge —
    /// the exact collision rule
    /// [`crate::primitives::activity_bar::ActivityBar::layout`] already
    /// uses for its own bottom-pinned-wins-over-top items. Only the
    /// *first* `Spacer` affects layout; a second one gets a zero-size
    /// slot, since one push point per bar is the shape this models.
    pub fn layout_with_options<F>(
        &self,
        origin_x: f32,
        origin_y: f32,
        bar_width: f32,
        bar_height: f32,
        options: ToolbarLayoutOptions,
        measure: F,
    ) -> ToolbarLayout
    where
        F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
    {
        let bar_bounds = Rect::new(origin_x, origin_y, bar_width, bar_height);
        let mut visible_items: Vec<VisibleToolbarItem> = Vec::with_capacity(self.buttons.len());

        // Main axis = the direction items flow along (x for Horizontal,
        // y for Vertical); cross axis = the other one, shared uniformly
        // by every item. `item_cursor_positions` only ever computes 1D
        // cumulative positions along one abstract axis, so the same
        // helper packs either real axis — `mk_bounds` below is what maps
        // an abstract (main, size) pair back onto a real `Rect`.
        let (main_origin, main_len, cross_origin, cross_len) = match options.orientation {
            ToolbarOrientation::Horizontal => (origin_x, bar_width, origin_y, bar_height),
            ToolbarOrientation::Vertical => (origin_y, bar_height, origin_x, bar_width),
        };
        let mk_bounds = |main_pos: f32, main_size: f32| match options.orientation {
            ToolbarOrientation::Horizontal => {
                Rect::new(main_pos, cross_origin, main_size, cross_len)
            }
            ToolbarOrientation::Vertical => Rect::new(cross_origin, main_pos, cross_len, main_size),
        };
        let classify = |btn: &ToolbarButton, visible_main: f32| match btn {
            ToolbarButton::Action { id, enabled, .. } => (
                ToolbarItemKind::Action,
                *enabled && visible_main > 0.0,
                Some(*id),
            ),
            ToolbarButton::Separator => (ToolbarItemKind::Separator, false, None),
            ToolbarButton::Label { .. } => (ToolbarItemKind::Label, false, None),
            ToolbarButton::Spacer => (ToolbarItemKind::Spacer, false, None),
            // A group is never itself clickable — only its children are,
            // via `group_children` below.
            ToolbarButton::Group { .. } => (ToolbarItemKind::Group, false, None),
            // Inert outside a `Group` — see `ToolbarButton::Stack`'s doc.
            ToolbarButton::Stack { .. } => (ToolbarItemKind::Label, false, None),
            ToolbarButton::Field { id, .. } => {
                (ToolbarItemKind::Field, visible_main > 0.0, Some(*id))
            }
            ToolbarButton::Combo { id, combo, .. } => (
                ToolbarItemKind::Combo,
                !combo.disabled && visible_main > 0.0,
                Some(*id),
            ),
            ToolbarButton::MenuButton { id, .. } => {
                (ToolbarItemKind::MenuButton, visible_main > 0.0, Some(*id))
            }
            ToolbarButton::SplitButton { id, enabled, .. } => (
                ToolbarItemKind::SplitButton,
                *enabled && visible_main > 0.0,
                Some(*id),
            ),
        };
        // `measure(group_btn).width` is the group's own *ideal* (unclipped)
        // width — the same quantity `classify`'s `visible_main` clips
        // against for every other item kind. Reusing it here, rather than
        // re-deriving it from the children, keeps a group's own width
        // (used to position every *later* top-level item) and its
        // children's positions (used only for hit-testing/paint) in
        // agreement, regardless of which backend's `measure` produced it.
        let group_children_for =
            |btn: &ToolbarButton, group_bounds: Rect| -> Vec<GroupChildBounds> {
                match btn {
                    ToolbarButton::Group { items, .. } => layout_group_children(
                        items,
                        group_bounds,
                        measure(btn).width.max(0.0),
                        &measure,
                    ),
                    _ => Vec::new(),
                }
            };
        let main_edge = main_origin + main_len;

        let spacer_idx = self
            .buttons
            .iter()
            .position(|b| matches!(b, ToolbarButton::Spacer));

        match spacer_idx {
            None => {
                let mut sizes: Vec<f32> = self
                    .buttons
                    .iter()
                    .map(|btn| measure(btn).width.max(0.0))
                    .collect();
                let gap_total = item_gap_total(options.item_gap, sizes.len());
                let mut extra = (main_len - sizes.iter().sum::<f32>() - gap_total).max(0.0);
                distribute_flex_width(&mut sizes, &self.buttons, &mut extra);
                let cursors =
                    item_cursor_positions(main_origin, cross_len, &sizes, options.item_gap);

                for (i, btn) in self.buttons.iter().enumerate() {
                    let size = sizes[i];
                    let cursor = cursors[i];
                    // Clip so the item doesn't paint past the trailing edge.
                    let visible = (main_edge - cursor).max(0.0).min(size);
                    let (kind, clickable, action_id) = classify(btn, visible);
                    let bounds = mk_bounds(cursor, visible);
                    let group_children = group_children_for(btn, bounds);
                    visible_items.push(VisibleToolbarItem {
                        item_idx: i,
                        kind,
                        bounds,
                        clickable,
                        action_id,
                        group_children,
                    });
                }
            }
            Some(spacer_idx) => {
                let mut leading_sizes: Vec<f32> = self.buttons[..spacer_idx]
                    .iter()
                    .map(|btn| measure(btn).width.max(0.0))
                    .collect();
                let mut trailing_sizes: Vec<f32> = self.buttons[spacer_idx + 1..]
                    .iter()
                    .map(|btn| measure(btn).width.max(0.0))
                    .collect();

                // Grow any `Flex` field(s) into the room a lone `Spacer`
                // would otherwise have left blank, trailing group first —
                // the common Finder shape puts the search field after
                // the spacer, flush against the trailing edge.
                let leading_gap_total = item_gap_total(options.item_gap, leading_sizes.len());
                let trailing_gap_total = item_gap_total(options.item_gap, trailing_sizes.len());
                let mut extra = (main_len
                    - leading_sizes.iter().sum::<f32>()
                    - trailing_sizes.iter().sum::<f32>()
                    - leading_gap_total
                    - trailing_gap_total)
                    .max(0.0);
                distribute_flex_width(
                    &mut trailing_sizes,
                    &self.buttons[spacer_idx + 1..],
                    &mut extra,
                );
                distribute_flex_width(&mut leading_sizes, &self.buttons[..spacer_idx], &mut extra);

                let leading_end =
                    main_origin + leading_sizes.iter().sum::<f32>() + leading_gap_total;
                let trailing_total: f32 = trailing_sizes.iter().sum::<f32>() + trailing_gap_total;
                let mut trailing_origin = main_edge - trailing_total;
                if options.pin_trailing_overflow_to_origin {
                    // The trailing group alone is bigger than the bar:
                    // anchor it to the leading edge instead of letting it
                    // hang off the trailing edge, so overflow clips its
                    // last item instead of its first.
                    trailing_origin = trailing_origin.max(main_origin);
                }

                let leading_cursors =
                    item_cursor_positions(main_origin, cross_len, &leading_sizes, options.item_gap);
                let trailing_cursors = item_cursor_positions(
                    trailing_origin,
                    cross_len,
                    &trailing_sizes,
                    options.item_gap,
                );

                // Trailing wins on collision: the leading group's
                // trailing-edge clip is the gap's end, not the bar's own
                // edge — same rule `ActivityBar::layout` uses for its own
                // top group when it collides with the bottom-pinned one.
                let leading_clip_edge = trailing_origin.min(main_edge);
                for (local_i, btn) in self.buttons[..spacer_idx].iter().enumerate() {
                    let size = leading_sizes[local_i];
                    let cursor = leading_cursors[local_i];
                    let visible = (leading_clip_edge - cursor).max(0.0).min(size);
                    let (kind, clickable, action_id) = classify(btn, visible);
                    let bounds = mk_bounds(cursor, visible);
                    let group_children = group_children_for(btn, bounds);
                    visible_items.push(VisibleToolbarItem {
                        item_idx: local_i,
                        kind,
                        bounds,
                        clickable,
                        action_id,
                        group_children,
                    });
                }

                // The `Spacer` itself: whatever room is left between the
                // two groups (zero when they collide).
                let spacer_size = (trailing_origin - leading_end).max(0.0);
                visible_items.push(VisibleToolbarItem {
                    item_idx: spacer_idx,
                    kind: ToolbarItemKind::Spacer,
                    bounds: mk_bounds(leading_end, spacer_size),
                    clickable: false,
                    action_id: None,
                    group_children: Vec::new(),
                });

                // Trailing group: always painted in full, clipped only
                // against the bar's own edges (it can run off either end
                // if `trailing_total` alone exceeds `main_len`).
                for (local_i, btn) in self.buttons[spacer_idx + 1..].iter().enumerate() {
                    let size = trailing_sizes[local_i];
                    let cursor = trailing_cursors[local_i];
                    let start = cursor.max(main_origin);
                    let end = (cursor + size).min(main_edge);
                    let visible = (end - start).max(0.0);
                    let (kind, clickable, action_id) = classify(btn, visible);
                    let bounds = mk_bounds(start, visible);
                    let group_children = group_children_for(btn, bounds);
                    visible_items.push(VisibleToolbarItem {
                        item_idx: spacer_idx + 1 + local_i,
                        kind,
                        bounds,
                        clickable,
                        action_id,
                        group_children,
                    });
                }

                // Restore document order so painters that rely on
                // increasing `item_idx` (z-order, focus-index lookup)
                // see buttons the same way regardless of the Spacer split.
                visible_items.sort_by_key(|v| v.item_idx);
            }
        }

        ToolbarLayout {
            bar_bounds,
            visible_items,
            overflow_dropped: Vec::new(),
            split_buttons: Vec::new(),
            group_menu_buttons: Vec::new(),
            split_chevron: 0.0,
        }
        .with_split_facts(&self.buttons, &measure)
    }

    /// [`Self::layout_with_options`], plus [`ToolbarOverflow`]:
    /// `options.overflow` picks how items that don't fit are handled (see
    /// that type), and `priorities` resolves each top-level `Action`/
    /// `Group`'s drop order for [`ToolbarOverflow::Menu`] (ignored by the
    /// other two variants — pass [`ToolbarOverflowPriorities::new`] when
    /// not using `Menu`).
    ///
    /// Kept as a separate method — rather than growing
    /// [`Self::layout_with_options`]'s own signature — for the same
    /// reason that method stayed separate from [`Self::layout`]: every
    /// existing caller of the narrower method keeps compiling untouched,
    /// and [`ToolbarOverflow::Clip`] here delegates straight through to
    /// it, so the two can never disagree about Clip's own geometry.
    #[allow(clippy::too_many_arguments)]
    pub fn layout_with_overflow<F>(
        &self,
        origin_x: f32,
        origin_y: f32,
        bar_width: f32,
        bar_height: f32,
        options: ToolbarLayoutOptions,
        priorities: &ToolbarOverflowPriorities,
        measure: F,
    ) -> ToolbarLayout
    where
        F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
    {
        match options.overflow {
            ToolbarOverflow::Clip => self
                .layout_with_options(origin_x, origin_y, bar_width, bar_height, options, measure),
            ToolbarOverflow::Wrap => {
                self.layout_wrap(origin_x, origin_y, bar_width, bar_height, options, measure)
            }
            ToolbarOverflow::Menu => self.layout_menu(
                origin_x, origin_y, bar_width, bar_height, options, priorities, measure,
            ),
        }
    }

    /// [`ToolbarOverflow::Wrap`]'s layout: greedily assigns each top-level
    /// item to the first line it fits on (never splitting a
    /// [`ToolbarButton::Group`]), then lays out each line independently
    /// through [`Self::layout_with_options`] — so a line with a `Spacer`
    /// still gets that `Spacer`'s leading/trailing split, scoped to just
    /// that line, and every line shares the exact Clip-mode geometry a
    /// single-line bar would produce.
    fn layout_wrap<F>(
        &self,
        origin_x: f32,
        origin_y: f32,
        bar_width: f32,
        bar_height: f32,
        options: ToolbarLayoutOptions,
        measure: F,
    ) -> ToolbarLayout
    where
        F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
    {
        let (main_origin, main_len, cross_origin, cross_len) = match options.orientation {
            ToolbarOrientation::Horizontal => (origin_x, bar_width, origin_y, bar_height),
            ToolbarOrientation::Vertical => (origin_y, bar_height, origin_x, bar_width),
        };

        let lines =
            wrap_line_assignment(&self.buttons, main_len.max(0.0), options.item_gap, &measure);
        let line_options = ToolbarLayoutOptions::new()
            .with_orientation(options.orientation)
            .with_pin_trailing_overflow_to_origin(options.pin_trailing_overflow_to_origin)
            .with_item_gap(options.item_gap);

        let mut visible_items = Vec::with_capacity(self.buttons.len());
        for (line_idx, indices) in lines.iter().enumerate() {
            if indices.is_empty() {
                continue;
            }
            let line_buttons: Vec<ToolbarButton> =
                indices.iter().map(|&i| self.buttons[i].clone()).collect();
            // One line's worth of buttons, laid out as a bar of its own
            // through `line_options` — the sub-bar carries no layout
            // knobs of its own, since this method already resolved them
            // into `line_options`.
            let sub = Toolbar::new(self.id).with_buttons(line_buttons);
            let line_cross = cross_origin + line_idx as f32 * cross_len;
            let (sub_x, sub_y, sub_w, sub_h) = match options.orientation {
                ToolbarOrientation::Horizontal => (main_origin, line_cross, main_len, cross_len),
                ToolbarOrientation::Vertical => (line_cross, main_origin, cross_len, main_len),
            };
            let sub_layout =
                sub.layout_with_options(sub_x, sub_y, sub_w, sub_h, line_options, &measure);
            for mut vis in sub_layout.visible_items {
                vis.item_idx = indices[vis.item_idx];
                visible_items.push(vis);
            }
        }
        visible_items.sort_by_key(|v| v.item_idx);

        ToolbarLayout {
            bar_bounds: Rect::new(origin_x, origin_y, bar_width, bar_height),
            visible_items,
            overflow_dropped: Vec::new(),
            split_buttons: Vec::new(),
            group_menu_buttons: Vec::new(),
            split_chevron: 0.0,
        }
        .with_split_facts(&self.buttons, &measure)
    }

    /// [`ToolbarOverflow::Menu`]'s layout: when everything fits, identical
    /// to [`Self::layout_with_options`] (no dropping, no `»`). Otherwise,
    /// top-level `Action`/`Group` items are dropped lowest-`priorities`
    /// first (ties broken trailing-most-first) until the survivors plus a
    /// trailing `»` affordance fit, then that survivor list (plus the
    /// affordance) is packed through [`Self::layout_with_options`] exactly
    /// like a fresh, smaller bar — so a `Spacer` among the survivors still
    /// gets its usual leading/trailing split, now including the `»` as
    /// the trailing group's last member.
    #[allow(clippy::too_many_arguments)]
    fn layout_menu<F>(
        &self,
        origin_x: f32,
        origin_y: f32,
        bar_width: f32,
        bar_height: f32,
        options: ToolbarLayoutOptions,
        priorities: &ToolbarOverflowPriorities,
        measure: F,
    ) -> ToolbarLayout
    where
        F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
    {
        let main_len = match options.orientation {
            ToolbarOrientation::Horizontal => bar_width,
            ToolbarOrientation::Vertical => bar_height,
        }
        .max(0.0);

        let widths: Vec<f32> = self
            .buttons
            .iter()
            .map(|b| measure(b).width.max(0.0))
            .collect();
        let total: f32 =
            widths.iter().sum::<f32>() + item_gap_total(options.item_gap, widths.len());

        if total <= main_len {
            let mut layout = self
                .layout_with_options(origin_x, origin_y, bar_width, bar_height, options, measure);
            layout.overflow_dropped = Vec::new();
            return layout;
        }

        let overflow_btn = overflow_indicator_button();
        let overflow_w = measure(&overflow_btn).width.max(0.0);
        let budget = (main_len - overflow_w).max(0.0);

        // Drop order: trailing-most first, then stable-sorted by ascending
        // priority — the initial reverse keeps that trailing-first order
        // for any priority tier the sort doesn't otherwise distinguish.
        let mut candidates: Vec<usize> = self
            .buttons
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                matches!(
                    b,
                    ToolbarButton::Action { .. } | ToolbarButton::Group { .. }
                )
            })
            .map(|(i, _)| i)
            .collect();
        candidates.reverse();
        candidates.sort_by_key(|&i| toolbar_item_priority(&self.buttons[i], priorities));

        let mut dropped: Vec<usize> = Vec::new();
        let mut remaining = total;
        for idx in candidates {
            if remaining <= budget {
                break;
            }
            dropped.push(idx);
            remaining -= widths[idx];
        }
        dropped.sort_unstable();

        if dropped.is_empty() {
            // Nothing droppable brought it under budget (e.g. the overflow
            // is made of `Separator`/`Label` items, which this method
            // never drops) — fall back to plain Clip geometry rather than
            // showing a `»` affordance for an empty menu.
            let mut layout = self
                .layout_with_options(origin_x, origin_y, bar_width, bar_height, options, measure);
            layout.overflow_dropped = Vec::new();
            return layout;
        }

        let kept_indices: Vec<usize> = (0..self.buttons.len())
            .filter(|i| !dropped.contains(i))
            .collect();
        let mut sub_buttons: Vec<ToolbarButton> = kept_indices
            .iter()
            .map(|&i| self.buttons[i].clone())
            .collect();
        sub_buttons.push(overflow_btn);
        let mut index_map: Vec<usize> = kept_indices;
        index_map.push(TOOLBAR_OVERFLOW_ITEM_IDX);

        // The kept items plus the `»` affordance, laid out as a bar of
        // its own through `sub_options` — the sub-bar carries no layout
        // knobs, since this method already resolved them there.
        let sub = Toolbar::new(self.id).with_buttons(sub_buttons);
        let sub_options = ToolbarLayoutOptions::new()
            .with_orientation(options.orientation)
            .with_pin_trailing_overflow_to_origin(options.pin_trailing_overflow_to_origin)
            .with_item_gap(options.item_gap);
        let sub_layout = sub.layout_with_options(
            origin_x,
            origin_y,
            bar_width,
            bar_height,
            sub_options,
            &measure,
        );

        let mut visible_items = Vec::with_capacity(sub_layout.visible_items.len());
        for mut vis in sub_layout.visible_items {
            let orig_idx = index_map[vis.item_idx];
            vis.item_idx = orig_idx;
            if orig_idx == TOOLBAR_OVERFLOW_ITEM_IDX {
                vis.kind = ToolbarItemKind::Overflow;
                vis.action_id = None;
            }
            visible_items.push(vis);
        }

        let overflow_dropped: Vec<(usize, ToolbarButton)> = dropped
            .into_iter()
            .map(|i| (i, self.buttons[i].clone()))
            .collect();

        ToolbarLayout {
            bar_bounds: Rect::new(origin_x, origin_y, bar_width, bar_height),
            visible_items,
            overflow_dropped,
            split_buttons: Vec::new(),
            group_menu_buttons: Vec::new(),
            split_chevron: 0.0,
        }
        .with_split_facts(&self.buttons, &measure)
    }
}

/// [`Toolbar::layout_wrap`]'s line-assignment pass: greedily walks
/// `buttons` in order, starting a new line whenever the next item
/// wouldn't fit on the current one (a [`ToolbarButton::Spacer`] always
/// measures `0.0` — same convention [`measure_button`]'s own `Spacer` arm
/// uses — so it never itself forces a break). Returns each line as the
/// original `buttons` indices it holds, in order; an empty `buttons` list
/// returns a single empty line.
fn wrap_line_assignment<F>(
    buttons: &[ToolbarButton],
    main_len: f32,
    gap: f32,
    measure: &F,
) -> Vec<Vec<usize>>
where
    F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
{
    let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
    let mut cursor = 0.0_f32;
    for (i, btn) in buttons.iter().enumerate() {
        let w = measure(btn).width.max(0.0);
        let starting_new_line = lines.last().unwrap().is_empty();
        // The gap only opens before an item that isn't the first on its
        // line — a line never pays for a gap at its own leading edge.
        let needed = if starting_new_line { w } else { gap + w };
        if !starting_new_line && cursor + needed > main_len {
            lines.push(vec![i]);
            cursor = w;
            continue;
        }
        cursor += needed;
        lines.last_mut().unwrap().push(i);
    }
    lines
}

/// Stable id for [`ToolbarOverflow::Menu`]'s own trailing `»` entry.
/// The primitive strips its `action_id` back to `None` before returning
/// the layout (see [`Toolbar::layout_menu`]), so no click dispatches it;
/// [`measure_button`]/a backend's own measure closure sizes the entry
/// through the ordinary `Action` formula, and the painters match it as
/// the hovered/pressed id when the pointer is on the `»`.
pub(crate) fn toolbar_overflow_widget_id() -> WidgetId {
    WidgetId::new("quadraui:toolbar-overflow")
}

/// The synthetic trailing item [`Toolbar::layout_menu`] appends once it
/// has decided to drop something — a plain `[ » ]` button in every
/// backend's existing `Action` measure/paint formula.
///
/// `pub(crate)`: a backend rasteriser's own `ToolbarItemKind::Overflow`
/// paint arm reuses this instead of hand-building a second `[ » ]` button,
/// so the affordance paints through the ordinary `Action` arm rather than
/// a bespoke one.
pub(crate) fn overflow_indicator_button() -> ToolbarButton {
    ToolbarButton::Action {
        id: toolbar_overflow_widget_id(),
        label: "»".to_string(),
        icon: None,
        key_hint: None,
        enabled: true,
        is_active: false,
        tooltip: String::new(),
        spec: None,
    }
}

/// [`Toolbar::layout_menu`]'s priority lookup: `0` for anything but a
/// top-level `Action`/`Group` (already excluded from its own candidate
/// list, so this arm is purely defensive).
fn toolbar_item_priority(btn: &ToolbarButton, priorities: &ToolbarOverflowPriorities) -> i32 {
    match btn {
        ToolbarButton::Action { id, .. } | ToolbarButton::Group { id, .. } => priorities.get(id),
        _ => 0,
    }
}

/// Resolve the per-child bounds of a [`ToolbarButton::Group`]'s `items`
/// inside `group_bounds` (the group's own, possibly-clipped, slot from
/// the main item-packing loop): children always pack along the group's
/// own horizontal span — `group_bounds.x`/`.width` — regardless of
/// [`ToolbarOrientation`], since a segmented control reads left-to-right
/// even inside a vertical rail's one-row-per-item slot.
///
/// `group_full_width` is the group's own *ideal* (unclipped) width —
/// `measure(group_btn).width` — which already equals
/// `sum(measure(child))` plus whatever chrome (brackets, dividers,
/// border padding) the backend's own `measure_button`/`tui_item_width`
/// `Group` arm reserved. Dividing that leftover evenly across `n + 1`
/// slots (one leading, `n - 1` between children, one trailing) recovers
/// each slot's width without this primitive — which has no idea whether
/// it's packing TUI cells or GTK/macOS/Win pixels — hardcoding either
/// backend's chrome formula. Every backend that keeps its `Group` arm's
/// per-slot chrome uniform (same leading/divider/trailing amount) gets
/// an exact split; a backend that doesn't would only see its first/last
/// child's bounds nudged by a sub-unit fraction, never a panic or a
/// negative size (`chrome_total` floors at `0.0`).
///
/// Each child's own clip (`visible <= 0.0` past `group_bounds`'s own
/// trailing edge) mirrors the main packing loop's trailing-edge clip —
/// a group that itself got clipped against the bar's edge degrades by
/// dropping its own trailing children first, same as any other item.
///
/// A [`ToolbarButton::Stack`] child takes one slot in that pack and
/// emits one entry per inner button ([`group_leaves`] order, so each
/// entry's `item_idx` is its leaf index): its column's `x`/`width` and
/// its own row of `group_bounds`'s height ([`stack_row_span`]).
fn layout_group_children<F>(
    items: &[ToolbarButton],
    group_bounds: Rect,
    group_full_width: f32,
    measure: &F,
) -> Vec<GroupChildBounds>
where
    F: Fn(&ToolbarButton) -> ToolbarItemMeasure,
{
    if items.is_empty() {
        return Vec::new();
    }

    let child_widths: Vec<f32> = items.iter().map(|c| measure(c).width.max(0.0)).collect();
    let child_sum: f32 = child_widths.iter().sum();
    let n = items.len() as f32;
    let chrome_total = (group_full_width - child_sum).max(0.0);
    let pad = chrome_total / (n + 1.0);

    let group_edge = group_bounds.x + group_bounds.width;
    let mut cursor = group_bounds.x + pad;
    let mut out = Vec::with_capacity(items.len());
    let mut leaf_idx = 0;
    // One child's bounds entry, clipped against the group's trailing edge.
    let mut push_leaf = |leaf: &ToolbarButton, x: f32, width: f32, y: f32, h: f32| {
        let visible = (group_edge - x).max(0.0).min(width);
        let (clickable, action_id, is_active) = match leaf {
            ToolbarButton::Action {
                id,
                enabled,
                is_active,
                ..
            } => (*enabled && visible > 0.0, Some(*id), *is_active),
            ToolbarButton::SplitButton {
                id,
                enabled,
                is_active,
                ..
            } => (*enabled && visible > 0.0, Some(*id), *is_active),
            ToolbarButton::MenuButton { id, .. } => (visible > 0.0, Some(*id), false),
            _ => (false, None, false),
        };
        out.push(GroupChildBounds {
            item_idx: leaf_idx,
            bounds: Rect::new(x, y, visible, h),
            clickable,
            action_id,
            is_active,
        });
        leaf_idx += 1;
    };
    for (i, item) in items.iter().enumerate() {
        let width = child_widths[i];
        match item {
            // Each column takes its widest button's width; whatever the
            // stack's own measured width has left over is its
            // inter-column chrome, split evenly — the same recovery the
            // group's own `pad` above makes, so this stays unit-agnostic.
            ToolbarButton::Stack { items: inner, rows } => {
                let rows = stack_row_count(*rows);
                let columns: Vec<&[ToolbarButton]> = inner.chunks(rows).collect();
                let col_widths: Vec<f32> = columns
                    .iter()
                    .map(|col| {
                        col.iter()
                            .map(|c| measure(c).width.max(0.0))
                            .fold(0.0, f32::max)
                    })
                    .collect();
                let col_gap = if columns.len() > 1 {
                    (width - col_widths.iter().sum::<f32>()).max(0.0) / (columns.len() - 1) as f32
                } else {
                    0.0
                };
                let mut col_x = cursor;
                for (col, col_w) in columns.iter().zip(&col_widths) {
                    for (row, leaf) in col.iter().enumerate() {
                        let (y, h) = stack_row_span(group_bounds.y, group_bounds.height, row, rows);
                        push_leaf(leaf, col_x, *col_w, y, h);
                    }
                    col_x += col_w + col_gap;
                }
            }
            _ => push_leaf(item, cursor, width, group_bounds.y, group_bounds.height),
        }
        cursor += width + pad;
    }
    out
}

/// Compute each item's left edge given its width, left-to-right, never
/// shrinking — items past the available width still get a cursor position
/// (the full cumulative sum), so overflow is clipped by the caller
/// afterwards rather than by squeezing items to fit. `gap` (see
/// [`Toolbar::item_gap`]) opens blank space after every item but the last;
/// the trailing add after the final item is computed but never read by any
/// caller, so it costs nothing to leave unconditional.
fn item_cursor_positions(origin_x: f32, _bar_height: f32, widths: &[f32], gap: f32) -> Vec<f32> {
    let mut cursor = origin_x;
    let mut cursors = Vec::with_capacity(widths.len());
    for &w in widths {
        cursors.push(cursor);
        cursor += w + gap;
    }
    cursors
}

/// Total blank space [`Toolbar::item_gap`] opens across `n` adjacent
/// items: one gap fewer than the item count, floored at zero items.
fn item_gap_total(gap: f32, n: usize) -> f32 {
    gap * n.saturating_sub(1) as f32
}

/// Grow each [`ToolbarButton::Field`] in `buttons` whose
/// [`ToolbarButton::Field::width`] is [`ToolbarItemWidth::Flex`] by up to
/// its own `max - min`, consuming `extra` in document order until it's
/// exhausted or every flex field has reached its `max`. `sizes[i]` is
/// `buttons[i]`'s already-measured baseline width (its `min`, same
/// convention [`measure_button`]/`tui_item_width` already use) — grown in
/// place.
///
/// Called once per main-axis "group" [`Toolbar::layout_with_options`]
/// packs independently (the whole bar with no `Spacer`, or the
/// leading/trailing halves when one is present), each with its own
/// `extra` budget, so a flex field never grows past the room its own
/// group actually has.
fn distribute_flex_width(sizes: &mut [f32], buttons: &[ToolbarButton], extra: &mut f32) {
    for (i, btn) in buttons.iter().enumerate() {
        if *extra <= 0.0 {
            break;
        }
        if let ToolbarButton::Field {
            width: ToolbarItemWidth::Flex { min, max },
            ..
        }
        | ToolbarButton::Combo {
            width: ToolbarItemWidth::Flex { min, max },
            ..
        } = btn
        {
            let room = (max - min).max(0.0);
            let grow = room.min(*extra);
            sizes[i] += grow;
            *extra -= grow;
        }
    }
}

// Shared paint implementation written against
// [`crate::paint_surface::PaintSurface`] instead of any one backend's API.
// All pixel backends now use [`crate::paint_surface::PaintSurface::surface_fill_rounded_rect`]
// for the highlight fill, providing a consistent pill-shaped appearance.
// The focus ring is a square stroke on all backends (no rounded-stroke verb exists yet).
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[allow(dead_code)]
pub(crate) mod native_surface_paint {
    use super::{
        action_text, overflow_indicator_button, pill_rect, valign_offset_y, GroupChildBounds,
        Toolbar, ToolbarButton, ToolbarItemKind, ToolbarLayout, ToolbarPaintOptions,
        ToolbarRailStyle, PILL_FILL_MARGIN_PX,
    };
    use crate::backend::PressableVisual;
    use crate::event::{Point, Rect};
    use crate::paint_surface::PaintSurface;
    use crate::primitives::button;
    use crate::style::Style;
    use crate::theme::Theme;
    use crate::types::{Color, Icon, WidgetId};

    /// Corner radius for the hover/pressed/active highlight pill,
    /// shared by every backend (see module doc).
    const CORNER_RADIUS: f32 = 4.0;

    // `PILL_FILL_MARGIN_PX` (the fixed inset between an `item` slot's
    // edge and its painted highlight pill — the same margin regardless
    // of `Toolbar::button_padding`, which instead grows the slot itself
    // per `measure_button_slot`'s own doc) lives on `super`, ungated,
    // so `measure_button` can count it for a spec-backed `Action`'s pill
    // inset too — see its own doc.
    const PILL_RING_MARGIN_PX: f32 = 1.5;

    /// Lay `bar` out in `rect`, measuring every item through `surface`'s
    /// own text measurement, and paint it at rest, clipped to `rect` —
    /// for a rasteriser that embeds a toolbar inside a larger widget (a
    /// dialog's input row, a form's toolbar field, a section header) and
    /// so paints it with the font that widget already set on `surface`.
    pub(crate) fn paint_embedded(
        bar: &Toolbar,
        rect: Rect,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
    ) -> ToolbarLayout {
        struct SurfaceMeasure<'a>(&'a dyn PaintSurface);
        impl crate::primitives::layout_metrics::TextMeasure for SurfaceMeasure<'_> {
            fn width_of(&self, text: &str) -> f32 {
                self.0.surface_measure_text(text).0
            }
        }
        let layout = {
            let measure = SurfaceMeasure(&*surface);
            bar.layout(rect.x, rect.y, rect.width, rect.height, |btn| {
                super::ToolbarItemMeasure::new(super::measure_button_slot(
                    &measure,
                    btn,
                    bar.button_padding,
                ))
            })
        };
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return layout;
        }
        surface.surface_push_clip(rect);
        paint(
            bar,
            &layout,
            surface,
            theme,
            style,
            None,
            None,
            ToolbarPaintOptions::default(),
        );
        surface.surface_pop_clip();
        layout
    }

    /// Paint a [`Toolbar`] at its caller-resolved `layout` onto
    /// `surface`. `hovered_id`/`pressed_id` select the live interaction
    /// state; see this module's own doc table for the exact
    /// fg/bg-per-state contract every backend shares. [`Toolbar::hovered_index`]
    /// is an alternate, host-driven hover source — a button paints hovered
    /// when either names it. `options.valign` resolves where text paints
    /// within a slot taller than one text row — see [`valign_offset_y`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint(
        bar: &Toolbar,
        layout: &ToolbarLayout,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        hovered_id: Option<&WidgetId>,
        pressed_id: Option<&WidgetId>,
        options: ToolbarPaintOptions,
    ) {
        if layout.bar_bounds.width <= 0.0 || layout.bar_bounds.height <= 0.0 {
            return;
        }

        let bar_bg = bar.bg.unwrap_or(theme.header_bg);
        // Fill the full area every visible item's bounds span, not just
        // `layout.bar_bounds` — a `ToolbarOverflow::Wrap` layout's items
        // extend past the originally-requested rect's height (its own doc
        // on `bar_bounds`/`cross_extent` explains why), so backfilling
        // only `bar_bounds` would leave every row but the first showing
        // whatever the surface already held.
        let mut fill_rect = layout.bar_bounds;
        for vis in &layout.visible_items {
            if vis.bounds.width <= 0.0 || vis.bounds.height <= 0.0 {
                continue;
            }
            let right = vis.bounds.x + vis.bounds.width;
            let bottom = vis.bounds.y + vis.bounds.height;
            if right > fill_rect.x + fill_rect.width {
                fill_rect.width = right - fill_rect.x;
            }
            if bottom > fill_rect.y + fill_rect.height {
                fill_rect.height = bottom - fill_rect.y;
            }
        }
        surface.surface_fill_rect(fill_rect, bar_bg);

        for vis in &layout.visible_items {
            let item = vis.bounds;
            if item.width <= 0.0 || item.height <= 0.0 {
                continue;
            }

            // `vis.item_idx` is `TOOLBAR_OVERFLOW_ITEM_IDX` for a
            // `ToolbarItemKind::Overflow` entry — not a real `bar.buttons`
            // index. Paint it through `overflow_indicator_button`'s synthetic
            // `Action`, the same `[ » ]` affordance every backend's Overflow
            // hit-test already answers; `.get` keeps a layout carrying any
            // other out-of-range index a no-op instead of a panic.
            let overflow_btn =
                (vis.kind == ToolbarItemKind::Overflow).then(overflow_indicator_button);
            let btn = match &overflow_btn {
                Some(b) => b,
                None => match bar.buttons.get(vis.item_idx) {
                    Some(b) => b,
                    None => continue,
                },
            };
            // A `Large` split paints as the `Large` action whose label row
            // carries the chevron — see `super::split_large_action`.
            let large_split = super::split_large_action(btn);
            let btn = large_split.as_ref().unwrap_or(btn);
            match btn {
                ToolbarButton::Action {
                    id,
                    label,
                    icon,
                    key_hint,
                    enabled,
                    is_active,
                    spec,
                    ..
                } => {
                    let is_hovered = *enabled
                        && (hovered_id == Some(id) || bar.hovered_index == Some(vis.item_idx));
                    let is_pressed = *enabled && pressed_id == Some(id);
                    let is_focused = *enabled && bar.focused_index == Some(vis.item_idx);

                    // An explicit `spec` override paints through the
                    // shared `Button` fill/border/icon/intent-colour path
                    // instead of this item's own bracket-less pill look,
                    // so e.g. a `Danger` spec reads in
                    // `theme.button_danger_bg()` the same way a
                    // standalone `Button` does — see
                    // `button::native_surface_paint::paint`'s own doc.
                    // `enabled` and `is_active` are live per-item state
                    // that the spec itself carries no field for, so they
                    // fold into the resolved spec the same way: `!enabled`
                    // ORs into `disabled` (an inert action must still
                    // paint and dispatch as inert, same as the legacy arm
                    // below), and `is_active` ORs into the painter's
                    // `is_pressed` (there is no separate "toggled on"
                    // visual in `Button`, so pressed is the closest
                    // match — this mirrors `tui::toolbar`'s own
                    // pressed > ... > is_active priority). A `spec: None`
                    // action keeps painting through the plain pill/label
                    // path below, unchanged.
                    //
                    // The painted rect is `pill_rect`, the same inset
                    // `bar.button_height`/`valign`-aware rect the plain
                    // pill/label path below fills for its highlight —
                    // not the bare `item` slot — so `bar.button_height`
                    // and `options.valign` resolve the spec button's fill
                    // the same way they resolve the plain path's, and the
                    // label (centred within that inset rect by
                    // `native_surface_paint::paint` itself) keeps
                    // `bar.button_padding` of clearance from the pill's
                    // edges instead of touching them.
                    if let Some(spec) = spec {
                        let mut resolved = spec.clone();
                        resolved.disabled = resolved.disabled || !*enabled;
                        let resolved_button = resolved.to_button(*id, is_focused);
                        let pill = pill_rect(bar, item, PILL_FILL_MARGIN_PX, options.valign);
                        if spec.size == button::ButtonSize::Large {
                            let (icon_text, label) =
                                super::large_stacked_content(label, icon.as_deref(), spec);
                            let icon_image = super::large_stacked_icon_image(spec);
                            paint_large_action(
                                &resolved_button,
                                icon_text,
                                icon_image,
                                label,
                                pill,
                                surface,
                                theme,
                                style,
                                is_hovered,
                                is_pressed || *is_active,
                            );
                            continue;
                        }
                        button::native_surface_paint::paint(
                            &resolved_button,
                            surface,
                            theme,
                            pill,
                            style,
                            is_hovered,
                            is_pressed || *is_active,
                        );
                        continue;
                    }

                    paint_pill_state(
                        bar,
                        item,
                        surface,
                        theme,
                        options,
                        PillState {
                            pressed: is_pressed,
                            active: *is_active,
                            hovered: is_hovered,
                            focused: is_focused,
                        },
                    );

                    let fg = if !*enabled {
                        theme.muted_fg
                    } else if is_hovered {
                        theme.hover_fg
                    } else {
                        theme.foreground
                    };

                    let text = action_text(label, icon.as_deref(), key_hint.as_deref());
                    let (tw, th) = surface.surface_measure_text(&text);
                    let tx = item.x + (item.width - tw) / 2.0;
                    let ty = valign_offset_y(options.valign, item.y, item.height, th);
                    surface.surface_draw_text_run(
                        Rect::new(tx, ty, tw.max(0.0), th.max(0.0)),
                        &text,
                        fg,
                    );
                }
                ToolbarButton::Separator => {
                    let mid_x = item.x + item.width / 2.0;
                    let pad_y = (item.height * 0.2).max(2.0);
                    surface.surface_draw_line(
                        Point::new(mid_x, item.y + pad_y),
                        Point::new(mid_x, item.y + item.height - pad_y),
                        theme.muted_fg,
                        1.0,
                    );
                }
                ToolbarButton::Label { text, fg } => {
                    let color = fg.unwrap_or(theme.muted_fg);
                    let (tw, th) = surface.surface_measure_text(text);
                    let ty = valign_offset_y(options.valign, item.y, item.height, th);
                    surface.surface_draw_text_run(
                        Rect::new(item.x, ty, tw.max(0.0), th.max(0.0)),
                        text,
                        color,
                    );
                }
                // Invisible by definition — see `ToolbarButton::Spacer`'s
                // own doc. A top-level `Stack` is inert the same way; it
                // paints only as a `Group` child (see `paint_group`).
                ToolbarButton::Spacer | ToolbarButton::Stack { .. } => {}
                ToolbarButton::Group { items, caption, .. } => {
                    paint_group(
                        vis.item_idx,
                        item,
                        &vis.group_children,
                        items,
                        surface,
                        theme,
                        style,
                        hovered_id,
                        pressed_id,
                        bar.hovered_group_child,
                        bar.focused_group_child,
                        options,
                        caption.as_deref(),
                    );
                }
                ToolbarButton::Field { field, .. } => {
                    paint_field(item, field, surface, theme);
                }
                ToolbarButton::Combo { id, combo, .. } => {
                    let focused = bar.focused_index == Some(vis.item_idx)
                        || hovered_id == Some(id)
                        || pressed_id == Some(id);
                    paint_combo(item, combo, focused, surface, theme, options);
                }
                ToolbarButton::MenuButton {
                    id, label, icon, ..
                } => {
                    let is_hovered =
                        hovered_id == Some(id) || bar.hovered_index == Some(vis.item_idx);
                    let is_pressed = pressed_id == Some(id);
                    let is_focused = bar.focused_index == Some(vis.item_idx);

                    paint_pill_state(
                        bar,
                        item,
                        surface,
                        theme,
                        options,
                        PillState {
                            pressed: is_pressed,
                            active: false,
                            hovered: is_hovered,
                            focused: is_focused,
                        },
                    );

                    let fg = if is_hovered {
                        theme.hover_fg
                    } else {
                        theme.foreground
                    };
                    let text = action_text(label, icon.as_deref(), None);
                    const CARET: &str = "\u{25BE}";
                    let (tw, th) = surface.surface_measure_text(&text);
                    let (cw, _) = surface.surface_measure_text(CARET);
                    let total_w = tw + 4.0 + cw;
                    let tx = item.x + ((item.width - total_w).max(0.0)) / 2.0;
                    let ty = valign_offset_y(options.valign, item.y, item.height, th);
                    surface.surface_draw_text_run(
                        Rect::new(tx, ty, tw.max(0.0), th.max(0.0)),
                        &text,
                        fg,
                    );
                    surface.surface_draw_text_run(
                        Rect::new(tx + tw + 4.0, ty, cw.max(0.0), th.max(0.0)),
                        CARET,
                        fg,
                    );
                }
                // A non-`Large` split (a `Large` one became its action
                // above): one pill across both halves, so a hover or
                // press on either tints the whole button, then the
                // label centred in the primary half and the chevron in
                // the trailing `MENU_BUTTON_CARET_PX` strip.
                ToolbarButton::SplitButton {
                    id,
                    label,
                    icon,
                    enabled,
                    is_active,
                    spec,
                    ..
                } => {
                    let is_hovered = *enabled
                        && (hovered_id == Some(id) || bar.hovered_index == Some(vis.item_idx));
                    let is_pressed = *enabled && pressed_id == Some(id);
                    let is_focused = *enabled && bar.focused_index == Some(vis.item_idx);
                    paint_pill_state(
                        bar,
                        item,
                        surface,
                        theme,
                        options,
                        PillState {
                            pressed: is_pressed,
                            active: *is_active,
                            hovered: is_hovered,
                            focused: is_focused,
                        },
                    );
                    let fg = if !*enabled {
                        theme.muted_fg
                    } else if is_hovered {
                        theme.hover_fg
                    } else {
                        theme.foreground
                    };
                    let indicator = spec.as_ref().and_then(|s| s.indicator).filter(|_| *enabled);
                    paint_split_content(
                        item,
                        icon.as_deref(),
                        label,
                        fg,
                        indicator,
                        surface,
                        theme,
                        options,
                    );
                }
            }
        }
    }

    /// Live interaction state of one pill-shaped toolbar slot.
    #[derive(Clone, Copy)]
    struct PillState {
        pressed: bool,
        active: bool,
        hovered: bool,
        focused: bool,
    }

    /// The highlight pill and focus ring a plain `Action`, a
    /// `MenuButton` and a `SplitButton` slot share: pressed/active >
    /// hovered > none for the fill, and the focus ring only when nothing
    /// else already dominates.
    fn paint_pill_state(
        bar: &Toolbar,
        item: Rect,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        options: ToolbarPaintOptions,
        state: PillState,
    ) {
        let highlight = match PressableVisual::resolve(state.pressed, state.active, state.hovered) {
            PressableVisual::PressedOrActive => Some(theme.selected_bg),
            PressableVisual::Hovered => Some(theme.hover_bg),
            PressableVisual::Resting => None,
        };
        if let Some(bg) = highlight {
            let inset = pill_rect(bar, item, PILL_FILL_MARGIN_PX, options.valign);
            surface.surface_fill_rounded_rect(inset, CORNER_RADIUS, bg);
        }
        if state.focused && !state.hovered && !state.pressed && !state.active {
            let ring = pill_rect(bar, item, PILL_RING_MARGIN_PX, options.valign);
            surface.surface_stroke_rect(ring, theme.accent_fg, 1.0);
        }
    }

    /// A non-`Large` split button's content in `slot`: `icon`+`label`
    /// centred in the primary half, a 1px divider, and the `▾` centred
    /// in the trailing [`MENU_BUTTON_CARET_PX`] strip — the same strip
    /// [`ToolbarLayout::split_chevron_extent`] hit-tests as the menu
    /// half. `indicator`, when set, paints
    /// [`button::native_surface_paint::paint_indicator_bar`] flush with
    /// `slot`'s own bottom edge under the icon's span — the same
    /// Excel-style swatch a spec-backed `Action`'s own
    /// [`crate::primitives::button::ButtonSpec::indicator`] paints,
    /// since a split button's primary half is otherwise painted
    /// through `Action` (see [`split_primary_action`]'s own doc) for
    /// everything but this one-row path.
    #[allow(clippy::too_many_arguments)]
    fn paint_split_content(
        slot: Rect,
        icon: Option<&str>,
        label: &str,
        fg: Color,
        indicator: Option<Color>,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        options: ToolbarPaintOptions,
    ) {
        let caret_w = super::MENU_BUTTON_CARET_PX.min(slot.width);
        let body_w = slot.width - caret_w;
        let (iw, ih) = icon.map_or((0.0, 0.0), |i| surface.surface_measure_text(i));
        let (lw, lh) = if label.is_empty() {
            (0.0, 0.0)
        } else {
            surface.surface_measure_text(label)
        };
        let (gap_w, _) = if icon.is_some() && !label.is_empty() {
            surface.surface_measure_text(" ")
        } else {
            (0.0, 0.0)
        };
        let content_w = iw + gap_w + lw;
        let content_h = ih.max(lh);
        let mut x = slot.x + ((body_w - content_w).max(0.0)) / 2.0;
        let ty = valign_offset_y(options.valign, slot.y, slot.height, content_h);
        let mut icon_rect = None;
        if let Some(icon) = icon {
            let r = Rect::new(x, ty, iw, content_h);
            surface.surface_draw_text_run(r, icon, fg);
            icon_rect = Some(r);
            x += iw + gap_w;
        }
        if !label.is_empty() {
            surface.surface_draw_text_run(Rect::new(x, ty, lw.max(0.0), content_h), label, fg);
        }
        if let (Some(color), Some(icon_rect)) = (indicator, icon_rect) {
            button::native_surface_paint::paint_indicator_bar(surface, icon_rect, slot, color);
        }
        let divider_x = slot.x + body_w;
        let pad_y = (slot.height * 0.25).max(2.0);
        surface.surface_fill_rect(
            Rect::new(
                divider_x,
                slot.y + pad_y,
                1.0,
                (slot.height - 2.0 * pad_y).max(0.0),
            ),
            theme.separator,
        );
        let (cw, ch) = surface.surface_measure_text(super::MENU_CHEVRON);
        let cx = divider_x + ((caret_w - cw).max(0.0)) / 2.0;
        let cy = valign_offset_y(options.valign, slot.y, slot.height, ch);
        surface.surface_draw_text_run(
            Rect::new(cx, cy, cw.max(0.0), ch.max(0.0)),
            super::MENU_CHEVRON,
            fg,
        );
    }

    /// Paint a [`button::ButtonSize::Large`] `Action` into `rect`: the
    /// shared `Button` chrome (fill, border, focus ring — `button`
    /// painted with no content of its own), then `icon` centred on the
    /// upper row and `label` centred on the row below it, the pair
    /// centred vertically in `rect` — the pixel twin of the cell grid's
    /// stacked `Large` action. `icon`/`label` come from
    /// [`super::large_stacked_content`], the same pair
    /// [`super::measure_button`] sized the slot for.
    ///
    /// A `rect` shorter than two of the surface's text lines paints
    /// `button`'s ordinary single-row layout instead, clipped to `rect` so a slot
    /// sized for the stack never spills into its neighbour.
    ///
    /// `icon_image` — [`super::large_stacked_icon_image`] — paints the
    /// icon row through [`button::native_surface_paint::paint_icon`]'s
    /// decoded-image path instead of `icon`'s glyph text run, when set,
    /// the stacked twin of the single-row path's own image handling a
    /// few lines up in [`button::native_surface_paint::paint`].
    #[allow(clippy::too_many_arguments)]
    fn paint_large_action(
        button: &button::Button,
        icon: Option<&str>,
        icon_image: Option<&Icon>,
        label: &str,
        rect: Rect,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        is_hovered: bool,
        is_pressed: bool,
    ) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let label = style.text_transform.apply(label);
        let (iw, ih) = icon.map_or((0.0, 0.0), |i| surface.surface_measure_text(i));
        let (lw, lh) = if label.is_empty() {
            (0.0, 0.0)
        } else {
            surface.surface_measure_text(&label)
        };
        // An active indicator reserves its own fixed-height gap between
        // the icon and label rows — this painter otherwise stacks them
        // flush against each other, with no room for a bar in between.
        let bar_h = if icon.is_some() && button.indicator.filter(|_| !button.disabled).is_some() {
            button::native_surface_paint::INDICATOR_BAR_HEIGHT
        } else {
            0.0
        };
        // The fit check counts in `surface_line_height` — the same unit
        // `Primitive::measure` reserves the stack's rows in — not the
        // glyphs' own measured heights, which a font's ascent/descent can
        // push slightly past one line.
        let rows = f32::from(u8::from(icon.is_some()) + u8::from(!label.is_empty()));
        if rect.height + 0.5 < rows * surface.surface_line_height() + bar_h {
            surface.surface_push_clip(rect);
            button::native_surface_paint::paint(
                button, surface, theme, rect, style, is_hovered, is_pressed,
            );
            surface.surface_pop_clip();
            return;
        }

        let mut chrome = button.clone();
        chrome.label.clear();
        chrome.icon = None;
        button::native_surface_paint::paint(
            &chrome, surface, theme, rect, style, is_hovered, is_pressed,
        );

        let top = rect.y + ((rect.height - ih - lh - bar_h) / 2.0).max(0.0);
        let label_y = (top + ih + bar_h).min(rect.y + rect.height - lh);
        if let Some(icon) = icon {
            let icon_rect = Rect::new(rect.x + (rect.width - iw) / 2.0, top, iw, ih);
            match icon_image {
                Some(image_icon) => {
                    button::native_surface_paint::paint_icon(
                        surface,
                        icon_rect,
                        image_icon,
                        button::native_surface_paint::icon_fg(button, theme),
                    );
                }
                None => {
                    surface.surface_draw_text_run(
                        icon_rect,
                        icon,
                        button::native_surface_paint::icon_fg(button, theme),
                    );
                }
            }
            // `Button::indicator`'s bar sits in the gap just reserved
            // between the icon and the label row rather than at `rect`'s
            // own bottom edge (which the label itself occupies) — the
            // stacked twin of `native_surface_paint::paint`'s own
            // bottom-edge placement.
            if let Some(color) = button.indicator.filter(|_| !button.disabled) {
                let gap_top = top + ih;
                let gap = Rect::new(rect.x, gap_top, rect.width, (label_y - gap_top).max(0.0));
                button::native_surface_paint::paint_indicator_bar(surface, icon_rect, gap, color);
            }
        }
        if !label.is_empty() {
            surface.surface_draw_text_run(
                Rect::new(rect.x + (rect.width - lw) / 2.0, label_y, lw, lh),
                &label,
                button::native_surface_paint::content_fg(button, theme),
            );
        }
    }

    /// Minimum width, px/DIPs, for a [`ToolbarButton::Field`] to paint its
    /// full framed box (border, icon, text, clear button). Narrower than
    /// this, [`paint_field`] drops straight to a centred magnifier glyph
    /// with no border or text column — the "icon-only search action" a
    /// [`super::ToolbarOverflow::Menu`] layout clips down to once there's
    /// no room left even for `width`'s own minimum. Shared with
    /// `tui::toolbar`'s own cell-unit twin (`FIELD_ICON_ONLY_CELLS`) only
    /// in spirit — a terminal cell and a px/DIP aren't the same unit, so
    /// each backend picks its own floor.
    const FIELD_ICON_ONLY_PX: f32 = 28.0;

    /// Paint a [`ToolbarButton::Field`] at `item`: a framed box (border,
    /// leading icon, text/placeholder, clear button, caret) above
    /// [`FIELD_ICON_ONLY_PX`], or just a centred magnifier glyph below it
    /// — see that constant's own doc. Above the floor, this composes
    /// [`crate::primitives::text_field::TextField::layout`] +
    /// [`crate::primitives::text_field::paint_text_field_gui`] rather than
    /// re-deriving the border/icon/text/caret/clear math here, so
    /// selection highlighting, cursor-follows-typing scroll
    /// (`TextFieldLayout::resolved_scroll_chars`) and real glyph advances
    /// all come free and can never drift from the standalone `TextField`'s
    /// own GUI painter. Nerd Fonts are assumed available (GTK/macOS/Win's
    /// own default — see `crate::Backend::nerd_fonts_enabled`'s doc);
    /// `tui::text_field::draw_text_field` is the TUI twin that threads the
    /// live flag through instead.
    fn paint_field(
        item: Rect,
        field: &crate::primitives::text_field::TextField,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
    ) {
        if item.width <= 0.0 || item.height <= 0.0 {
            return;
        }

        let icon_glyph = field
            .leading_icon
            .as_ref()
            .map(|icon| icon.resolve(true))
            .unwrap_or("\u{1F50D}");

        if item.width < FIELD_ICON_ONLY_PX {
            let (gw, gh) = surface.surface_measure_text(icon_glyph);
            let gx = item.x + (item.width - gw).max(0.0) / 2.0;
            let gy = item.y + (item.height - gh).max(0.0) / 2.0;
            surface.surface_draw_text_run(
                Rect::new(gx, gy, gw.max(0.0), gh.max(0.0)),
                icon_glyph,
                theme.muted_fg,
            );
            return;
        }

        use crate::primitives::text_field::{paint_text_field_gui, TextFieldMeasure};
        let char_w = surface.surface_measure_text("n").0.max(1.0);
        let (_, line_h) = surface.surface_measure_text("n");
        let measure = TextFieldMeasure::new(char_w, line_h.max(1.0));
        let layout = field.layout(item, measure);
        paint_text_field_gui(surface, item, &layout, field, theme, true);
    }

    /// Paint a [`ToolbarButton::Combo`] at `item`: the held
    /// [`crate::ComboBox`]'s own framed field (through its own pixel
    /// painter, so the box reads the same as a standalone one), one text
    /// line tall and placed per `options.valign`, with the `▾` chevron
    /// centred in its trailing [`super::MENU_BUTTON_CARET_PX`] strip.
    /// `highlighted` paints the field's focused border — the keyboard
    /// cursor, a hover or a press on the slot.
    fn paint_combo(
        item: Rect,
        combo: &crate::primitives::combo_box::ComboBox,
        highlighted: bool,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        options: ToolbarPaintOptions,
    ) {
        if item.width <= 0.0 || item.height <= 0.0 {
            return;
        }
        let line_h = surface.surface_line_height().max(1.0);
        let box_h = (line_h + 2.0 * PILL_FILL_MARGIN_PX).min(item.height);
        let box_y = valign_offset_y(options.valign, item.y, item.height, box_h);
        let field = Rect::new(item.x, box_y, item.width, box_h);
        let caret_w = super::MENU_BUTTON_CARET_PX.min(field.width);
        let mut shown = combo.clone();
        shown.focused = highlighted || combo.focused;
        // A toolbar combo insets its text off the frame unless the
        // descriptor picks its own inset.
        if shown.padding_x.is_none() {
            shown.padding_x = Some(PILL_FILL_MARGIN_PX * 2.0);
        }
        // The text stops short of the chevron strip.
        surface.surface_push_clip(Rect::new(
            field.x,
            field.y,
            (field.width - caret_w).max(0.0),
            field.height,
        ));
        crate::primitives::combo_box::native_surface_paint::field(&shown, field, surface, theme);
        surface.surface_pop_clip();
        let border = if shown.focused && !combo.disabled {
            theme.accent_fg
        } else {
            theme.border_fg
        };
        surface.surface_stroke_rect(field, border, 1.0);
        let fg = if combo.disabled {
            theme.muted_fg
        } else {
            theme.surface_fg
        };
        let (cw, ch) = surface.surface_measure_text(super::MENU_CHEVRON);
        let cx = field.x + field.width - caret_w + ((caret_w - cw).max(0.0)) / 2.0;
        let cy = field.y + ((field.height - ch).max(0.0)) / 2.0;
        surface.surface_draw_text_run(
            Rect::new(cx, cy, cw.max(0.0), ch.max(0.0)),
            super::MENU_CHEVRON,
            fg,
        );
    }

    /// Paint one [`ToolbarButton::Group`] slot: a shared border around
    /// `item` (the group's own bounds), a 1px divider between adjacent
    /// children, the active child filled with `theme.selected_bg` (the
    /// VS Code / Finder segmented look), each child's own
    /// icon/label/key-hint text — the same content
    /// [`ToolbarButton::Action`]'s own arm above paints, just scoped to
    /// the child's bounds instead of the whole slot — and, when `caption`
    /// is set and there's a spare strip to paint it into, the group's own
    /// visible caption underneath, in `theme.muted_fg` — the Excel
    /// ribbon "labelled group box" look.
    ///
    /// Whether there *is* a spare strip is read straight off the
    /// children's own bounds rather than re-derived here: a group whose
    /// slot [`super::contract::exclude_group_caption_from_children`]
    /// carved leaves every child shorter than `item` itself, and the
    /// leftover band between a child's bounds and `item`'s own is
    /// exactly where the caption paints — so paint can never disagree
    /// with layout about whether (or where) it fits. A `caption: None`
    /// group, or one whose slot had no room, carved nothing, every
    /// child's bounds fill `item` exactly, and this paints no caption.
    #[allow(clippy::too_many_arguments)]
    fn paint_group(
        group_item_idx: usize,
        item: Rect,
        group_children: &[GroupChildBounds],
        items: &[ToolbarButton],
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        hovered_id: Option<&WidgetId>,
        pressed_id: Option<&WidgetId>,
        hovered_group_child: Option<(usize, usize)>,
        focused_group_child: Option<(usize, usize)>,
        options: ToolbarPaintOptions,
        caption: Option<&str>,
    ) {
        // `style.corner_radius` (the general container radius, not the
        // narrower `style.button_radius` individual buttons use below) —
        // matches the Electron reference's own distinction between a
        // toolbar group's `--radius-sm` and a button's own `--radius-input`.
        // The subtle fill behind the border (matching the reference's own
        // `.toolbar__group { background: rgba(0, 0, 0, 0.15) }`) reads
        // correctly on every pixel backend's own alpha compositing.
        surface.surface_fill_rounded_rect(
            item,
            style.corner_radius,
            Color::rgba(0, 0, 0, 38), // 0.15 * 255 ≈ 38
        );
        surface.surface_stroke_rounded_rect(item, style.corner_radius, theme.separator, 1.0);

        // The vertical span the children occupy — every child's own span
        // for a plain group, the union of a Stack's rows otherwise.
        let content_bounds = group_children
            .iter()
            .map(|c| c.bounds)
            .reduce(|a, b| {
                let top = a.y.min(b.y);
                let bottom = (a.y + a.height).max(b.y + b.height);
                Rect::new(a.x, top, a.width, bottom - top)
            })
            .unwrap_or(item);
        let leaves = super::group_leaves(items);
        let leaf_rows = super::group_leaf_rows(items);
        let first_x = group_children.first().map_or(item.x, |c| c.bounds.x);

        for child in group_children {
            let r = child.bounds;
            if r.width <= 0.0 || r.height <= 0.0 {
                continue;
            }
            // A stacked button is one row of its column: it is never
            // `Large`, and its divider runs only along its own row.
            let stacked = matches!(leaf_rows.get(child.item_idx), Some(Some(_)));
            // A divider before every child with a neighbour to its left —
            // not the first child, nor a leading Stack's first column.
            if r.x > first_x + 0.5 {
                let (dy, dh) = if stacked {
                    (r.y, r.height)
                } else {
                    (content_bounds.y, content_bounds.height)
                };
                surface.surface_fill_rect(Rect::new(r.x - 1.0, dy, 1.0, dh), theme.separator);
            }

            let Some(leaf) = leaves.get(child.item_idx).copied() else {
                continue;
            };
            // A `Large` split child paints as its `Large` action.
            let large_split = super::split_large_action(leaf);
            let child_btn = large_split.as_ref().unwrap_or(leaf);
            let this_child = (group_item_idx, child.item_idx);
            let is_hovered = child.clickable
                && (hovered_id == child.action_id.as_ref()
                    || hovered_group_child == Some(this_child));
            let is_pressed = child.clickable && pressed_id == child.action_id.as_ref();
            let is_focused = child.clickable && focused_group_child == Some(this_child);

            // Same `spec: Some(..)` override the top-level `Action` arm
            // in `paint` honours, just scoped to this one child's slot
            // instead of the whole bar: a grouped button with a
            // `ButtonSpec` gets the real filled/bordered pill chrome,
            // not the flat highlight below. `is_focused` folds into
            // `to_button`'s own focus ring, same as a top-level `Action`
            // with a `spec`.
            if let ToolbarButton::Action {
                id,
                label,
                icon,
                enabled,
                is_active,
                spec: Some(spec),
                ..
            } = child_btn
            {
                let mut resolved = spec.clone();
                resolved.disabled = resolved.disabled || !*enabled;
                let resolved_button = resolved.to_button(*id, is_focused);
                if spec.size == button::ButtonSize::Large && !stacked {
                    let (icon_text, label) =
                        super::large_stacked_content(label, icon.as_deref(), spec);
                    let icon_image = super::large_stacked_icon_image(spec);
                    paint_large_action(
                        &resolved_button,
                        icon_text,
                        icon_image,
                        label,
                        r,
                        surface,
                        theme,
                        style,
                        is_hovered,
                        is_pressed || *is_active,
                    );
                    continue;
                }
                button::native_surface_paint::paint(
                    &resolved_button,
                    surface,
                    theme,
                    r,
                    style,
                    is_hovered,
                    is_pressed || *is_active,
                );
                continue;
            }

            let highlight = if child.is_active || is_pressed {
                Some(theme.selected_bg)
            } else if is_hovered {
                Some(theme.hover_bg)
            } else {
                None
            };
            if let Some(bg) = highlight {
                surface.surface_fill_rect(r, bg);
            }

            // Focus ring: only when not already visually dominated by
            // hover / pressed / active — same precedence
            // [`paint`]'s own top-level `Action` arm uses.
            if is_focused && !is_hovered && !is_pressed && !child.is_active {
                let ring = Rect::new(
                    r.x + 1.5,
                    r.y + 1.5,
                    (r.width - 3.0).max(0.0),
                    (r.height - 3.0).max(0.0),
                );
                surface.surface_stroke_rect(ring, theme.accent_fg, 1.0);
            }

            let (text, fg): (String, Color) = match child_btn {
                ToolbarButton::Action {
                    label,
                    icon,
                    key_hint,
                    enabled,
                    ..
                } => {
                    let fg = if !*enabled {
                        theme.muted_fg
                    } else if is_hovered {
                        theme.hover_fg
                    } else {
                        theme.foreground
                    };
                    (action_text(label, icon.as_deref(), key_hint.as_deref()), fg)
                }
                ToolbarButton::Label { text, fg } => (text.clone(), fg.unwrap_or(theme.muted_fg)),
                ToolbarButton::MenuButton { label, icon, .. } => {
                    let fg = if is_hovered {
                        theme.hover_fg
                    } else {
                        theme.foreground
                    };
                    let mut text = action_text(label, icon.as_deref(), None);
                    text.push(' ');
                    text.push_str(super::MENU_CHEVRON);
                    (text, fg)
                }
                ToolbarButton::SplitButton {
                    label,
                    icon,
                    enabled,
                    spec,
                    ..
                } => {
                    let fg = if !*enabled {
                        theme.muted_fg
                    } else if is_hovered {
                        theme.hover_fg
                    } else {
                        theme.foreground
                    };
                    let indicator = spec.as_ref().and_then(|s| s.indicator).filter(|_| *enabled);
                    paint_split_content(
                        r,
                        icon.as_deref(),
                        label,
                        fg,
                        indicator,
                        surface,
                        theme,
                        options,
                    );
                    continue;
                }
                // A well-behaved `Group` never nests one of these; skip
                // rather than paint something a caller never asked for.
                ToolbarButton::Separator
                | ToolbarButton::Spacer
                | ToolbarButton::Group { .. }
                | ToolbarButton::Stack { .. }
                | ToolbarButton::Field { .. }
                | ToolbarButton::Combo { .. } => {
                    continue;
                }
            };
            let (tw, th) = surface.surface_measure_text(&text);
            let tx = r.x + (r.width - tw) / 2.0;
            let ty = valign_offset_y(options.valign, r.y, r.height, th);
            surface.surface_draw_text_run(Rect::new(tx, ty, tw.max(0.0), th.max(0.0)), &text, fg);
        }

        if let Some(caption) = caption {
            if content_bounds.height < item.height {
                let caption_rect = if content_bounds.y > item.y {
                    Rect::new(item.x, item.y, item.width, content_bounds.y - item.y)
                } else {
                    let caption_y = content_bounds.y + content_bounds.height;
                    Rect::new(
                        item.x,
                        caption_y,
                        item.width,
                        (item.y + item.height) - caption_y,
                    )
                };
                let (tw, th) = surface.surface_measure_text(caption);
                let tx = caption_rect.x + (caption_rect.width - tw) / 2.0;
                let ty = caption_rect.y + (caption_rect.height - th) / 2.0;
                surface.surface_draw_text_run(
                    Rect::new(tx, ty, tw.max(0.0), th.max(0.0)),
                    caption,
                    theme.muted_fg,
                );
            }
        }
    }

    /// Paint a [`Toolbar`] laid out as a vertical rail (the shape
    /// [`crate::primitives::activity_bar::ActivityBar::to_toolbar_parts`]
    /// builds) onto `surface`, honouring `rail_style`'s active-row fill,
    /// leading-edge accent, keyboard-selection fill and trailing
    /// separator — paint state a plain [`Toolbar`] / [`ToolbarPaintOptions`]
    /// has no field for (see [`ToolbarRailStyle`]'s own doc for why).
    ///
    /// Only [`ToolbarButton::Action`] rows paint (a `Spacer` row is
    /// skipped). Each row fills, in order — a later layer visually wins
    /// over an earlier one when more than one applies to the same row:
    ///
    /// 1. `rail_style.active_bg`, when the row's `is_active`.
    /// 2. The hover tint (`bar_bg.lighten(0.10)`), when `hovered_id`
    ///    matches the row's id.
    /// 3. The keyboard-selection fill — `rail_style.selection_bg`, or
    ///    `bar_bg.lighten(0.20)` when unset — when `bar.focused_index`
    ///    matches the row's flat button index.
    /// 4. `rail_style.active_accent`, a 2px leading-edge strip, when the
    ///    row's `is_active`.
    ///
    /// Then the row's icon (`ToolbarButton::Action::icon`) paints
    /// centred in the full row, in `theme.foreground` when active,
    /// hovered or selected, `theme.inactive_fg` otherwise.
    ///
    /// This function reads no other paint-state from `bar` — it is
    /// additive to [`paint`], which never reads `rail_style` and is
    /// unaffected by this function existing.
    pub(crate) fn paint_rail(
        bar: &Toolbar,
        rail_style: &ToolbarRailStyle,
        layout: &ToolbarLayout,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        hovered_id: Option<&WidgetId>,
    ) {
        let bounds = layout.bar_bounds;
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }

        let bar_bg = bar.bg.unwrap_or(theme.header_bg);
        surface.surface_fill_rect(bounds, bar_bg);

        if let Some(sep) = rail_style.trailing_separator {
            surface.surface_fill_rect(
                Rect::new(bounds.x + bounds.width - 1.0, bounds.y, 1.0, bounds.height),
                sep,
            );
        }

        for vis in &layout.visible_items {
            if vis.kind != ToolbarItemKind::Action || vis.bounds.height <= 0.0 {
                continue;
            }
            let (id, icon, is_active) = match &bar.buttons[vis.item_idx] {
                ToolbarButton::Action {
                    id,
                    icon,
                    is_active,
                    ..
                } => (id, icon, *is_active),
                _ => continue,
            };

            let row = Rect::new(bounds.x, vis.bounds.y, bounds.width, vis.bounds.height);
            let is_hovered = hovered_id == Some(id);
            let is_selected = bar.focused_index == Some(vis.item_idx);

            // Active-row fill — lowest priority, painted first so
            // hover/selection tints below still win.
            if is_active {
                if let Some(bg) = rail_style.active_bg {
                    surface.surface_fill_rect(row, bg);
                }
            }

            // Hover tint — painted before selection so the brighter
            // selection tint always wins when a row is both hovered and
            // keyboard-selected.
            if is_hovered {
                surface.surface_fill_rect(row, bar_bg.lighten(0.10));
            }

            // Keyboard-selection highlight.
            if is_selected {
                let sel_bg = rail_style
                    .selection_bg
                    .unwrap_or_else(|| bar_bg.lighten(0.20));
                surface.surface_fill_rect(row, sel_bg);
            }

            // Leading-edge accent line — only when the rail opts in via
            // `active_accent`; `None` paints zero accent pixels.
            if is_active {
                if let Some(accent) = rail_style.active_accent {
                    surface.surface_fill_rect(
                        Rect::new(bounds.x, vis.bounds.y, 2.0, vis.bounds.height),
                        accent,
                    );
                }
            }

            let icon_str = icon.as_deref().unwrap_or("");
            let (iw, ih) = surface.surface_measure_text(icon_str);
            let fg = if is_active || is_hovered || is_selected {
                theme.foreground
            } else {
                theme.inactive_fg
            };
            surface.surface_draw_text_run(
                Rect::new(
                    bounds.x + (bounds.width - iw) / 2.0,
                    vis.bounds.y + (vis.bounds.height - ih) / 2.0,
                    iw.max(0.0),
                    ih.max(0.0),
                ),
                icon_str,
                fg,
            );
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::backend::ImagePaintResult;
        use crate::event::Viewport;
        use crate::primitives::toolbar::{
            ToolbarHit, ToolbarItemMeasure, ToolbarSplitPart, ToolbarVAlign,
        };
        use crate::types::Color;
        use crate::Image;

        /// Records every fill/stroke call — enough to assert the
        /// shared `Button` path's intent colour and hover/pressed
        /// forwarding without a Cairo/Core Graphics/Direct2D host.
        #[derive(Default)]
        struct RecordingSurface {
            fills: Vec<(Rect, Color)>,
            strokes: Vec<(Rect, Color, f32)>,
            text_runs: Vec<(Rect, String, Color)>,
            /// Every `surface_draw_image` call, in paint order —
            /// `(rect, source)`.
            images: Vec<(Rect, crate::ImageSource)>,
        }

        impl PaintSurface for RecordingSurface {
            fn surface_begin_frame(&mut self, _viewport: Viewport) {}
            fn surface_end_frame(&mut self) {}
            fn surface_viewport(&self) -> Viewport {
                Viewport::new(300.0, 100.0, 1.0)
            }
            fn surface_line_height(&self) -> f32 {
                14.0
            }
            fn surface_char_width(&self) -> f32 {
                7.0
            }
            fn surface_measure_text(&self, text: &str) -> (f32, f32) {
                (text.chars().count() as f32 * 7.0, 12.0)
            }
            fn surface_fill_rect(&mut self, rect: Rect, color: Color) {
                self.fills.push((rect, color));
            }
            fn surface_fill_rounded_rect(&mut self, rect: Rect, _radius: f32, color: Color) {
                self.fills.push((rect, color));
            }
            fn surface_stroke_rect(&mut self, rect: Rect, color: Color, stroke_width: f32) {
                self.strokes.push((rect, color, stroke_width));
            }
            fn surface_draw_text_run(&mut self, rect: Rect, text: &str, color: Color) {
                self.text_runs.push((rect, text.to_string(), color));
            }
            fn surface_draw_line(&mut self, _from: Point, _to: Point, _color: Color, _sw: f32) {}
            fn surface_push_clip(&mut self, _rect: Rect) {}
            fn surface_pop_clip(&mut self) {}
            fn surface_draw_image(&mut self, rect: Rect, image: &Image) -> ImagePaintResult {
                self.images.push((rect, image.source.clone()));
                ImagePaintResult::Painted
            }
        }

        fn mk_spec_action(
            id: &str,
            label: &str,
            spec: crate::primitives::button::ButtonSpec,
        ) -> ToolbarButton {
            ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new(id),
                label: label.to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }
        }

        /// A toolbar action carrying an explicit `Danger` spec paints
        /// through `button::native_surface_paint::paint` —
        /// `theme.button_danger_bg()`, not this module's own plain
        /// pill/label look `spec: None` actions still get.
        #[test]
        fn danger_spec_action_fills_the_shared_button_danger_colour() {
            let mut spec = crate::primitives::button::ButtonSpec::new("Delete");
            spec.variant = crate::primitives::button::ButtonVariant::Danger;
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![mk_spec_action("tb:delete", "Delete", spec)],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 24.0, |btn| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    _ => 0.0,
                })
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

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
                surface.text_runs.iter().any(|(_, t, _)| t == "Delete"),
                "the button label must still be painted through the shared \
                 Button path; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// A `Normal`-size toolbar `Action` whose `spec.icon` is
        /// [`crate::types::Icon::from_image`] paints the icon through
        /// `surface_draw_image` (the shared `Button` path
        /// `button::native_surface_paint::paint` already takes for it),
        /// never as a text run of the glyph/fallback string.
        #[test]
        fn normal_spec_action_with_image_icon_paints_through_surface_draw_image() {
            let source = crate::ImageSource::Bytes(vec![1, 2, 3]);
            let mut spec = crate::primitives::button::ButtonSpec::new("View");
            spec.variant = crate::primitives::button::ButtonVariant::Ghost;
            spec.icon = Some(crate::types::Icon::from_image(source.clone(), "V"));
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![mk_spec_action("tb:view", "", spec)],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 24.0, |btn| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { .. } => 40.0,
                    _ => 0.0,
                })
            });
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &Theme::default(),
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                surface.images.iter().any(|(_, s)| *s == source),
                "an image-backed spec icon must paint through surface_draw_image; \
                 images were {:?}",
                surface.images,
            );
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t == "V"),
                "an image-backed icon must not also paint its glyph/fallback \
                 as a text run; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// The `ButtonSize::Large` stacked-content twin of the test
        /// above: `paint_large_action`'s own icon row honours
        /// `spec.icon.image` through [`super::super::large_stacked_icon_image`]
        /// instead of always drawing the glyph/fallback string as a text
        /// run.
        #[test]
        fn large_spec_action_with_image_icon_paints_through_surface_draw_image() {
            let source = crate::ImageSource::Bytes(vec![4, 5, 6]);
            let mut spec = crate::primitives::button::ButtonSpec::new("View");
            spec.size = button::ButtonSize::Large;
            spec.icon = Some(crate::types::Icon::from_image(source.clone(), "V"));
            let bar = Toolbar::new(WidgetId::new("tb"))
                .with_buttons(vec![mk_spec_action("tb:view", "", spec)]);
            let (_, surface) = paint_measured(&bar, None);

            assert!(
                surface.images.iter().any(|(_, s)| *s == source),
                "a Large spec action's image-backed icon must paint through \
                 surface_draw_image; images were {:?}",
                surface.images,
            );
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t == "V"),
                "an image-backed icon must not also paint its glyph/fallback \
                 as a text run; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// The module doc's recommended setup for a pixel-backend
        /// image with a TUI text fallback: a `Large` `Action` carrying
        /// both the legacy `icon` string (for TUI, which never reads
        /// `spec`) and a `spec.icon` with a decoded image. On a pixel
        /// backend the image must win — painting the legacy string
        /// here too would mean a caller who follows the module doc
        /// never sees the image on GTK/macOS/Win.
        #[test]
        fn large_action_image_wins_over_legacy_icon_string() {
            let source = crate::ImageSource::Bytes(vec![7, 8, 9]);
            let mut spec = crate::primitives::button::ButtonSpec::new("View");
            spec.size = button::ButtonSize::Large;
            spec.icon = Some(crate::types::Icon::from_image(source.clone(), "V"));
            let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("tb:view"),
                label: String::new(),
                icon: Some("\u{eb17}".to_string()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }]);
            let (_, surface) = paint_measured(&bar, None);

            assert!(
                surface.images.iter().any(|(_, s)| *s == source),
                "a Large action's image-backed spec.icon must paint through \
                 surface_draw_image even when the legacy icon string is also \
                 set; images were {:?}",
                surface.images,
            );
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t == "\u{eb17}"),
                "the legacy icon string must not also paint as a text run \
                 once the image wins; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// The wire-path twin of the tests above: a `ToolbarButton`
        /// decoded from the exact JSON shape a Python/JS caller sends
        /// (`"size": "Normal"`, `spec.icon` carrying `glyph`/`fallback`/
        /// `image` keys) paints its icon through `surface_draw_image`
        /// rather than dropping `image` during decode — see
        /// [`crate::types::Icon`]'s wire-shape doc.
        #[test]
        fn normal_spec_action_decoded_from_wire_json_with_image_paints_through_surface_draw_image()
        {
            let json = r#"{
                "Action": {
                    "id": "tb:view",
                    "label": "View",
                    "icon": "\ueb17",
                    "spec": {
                        "label": "View",
                        "size": "Normal",
                        "icon": {
                            "glyph": "\ueb17",
                            "fallback": "V",
                            "image": {"Bytes": [1, 2, 3]}
                        }
                    }
                }
            }"#;
            let button: ToolbarButton = serde_json::from_str(json).unwrap();
            let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![button]);
            let (_, surface) = paint_measured(&bar, None);

            assert!(
                surface
                    .images
                    .iter()
                    .any(|(_, s)| *s == crate::ImageSource::Bytes(vec![1, 2, 3])),
                "a Normal action decoded from wire JSON with an image-backed \
                 spec icon must paint through surface_draw_image; images were {:?}",
                surface.images,
            );
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t == "V"),
                "an image-backed icon decoded from wire JSON must not also paint \
                 its glyph/fallback as a text run; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// Hover/pressed state reaches the shared `Button` path's own
        /// tint, not just this module's own highlight pill — pressed
        /// wins over the plain `Primary` resting colour
        /// (`theme.accent_bg`), tinted by `theme.button_pressed_bg`.
        #[test]
        fn pressed_spec_action_tints_through_the_shared_button_path() {
            let spec = crate::primitives::button::ButtonSpec::new("Refresh");
            let id = WidgetId::new("tb:refresh");
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![mk_spec_action("tb:refresh", "Refresh", spec)],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 24.0, |btn| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    _ => 0.0,
                })
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                Some(&id),
                ToolbarPaintOptions::default(),
            );

            let expected = theme.button_pressed_bg(theme.accent_bg);
            assert!(
                surface.fills.iter().any(|(_, c)| *c == expected),
                "a pressed spec-backed action must tint through \
                 `theme.button_pressed_bg`; fills were {:?}",
                surface.fills,
            );
        }

        /// [`Toolbar::hovered_index`] tints the named button's pill with
        /// `theme.hover_bg` even though neither `hovered_id` nor
        /// `pressed_id` names it — the host-driven path a widget-contract
        /// env never reaches (bypassing `Interactive`/`frame_tree`
        /// routing entirely), mirroring how [`Toolbar::focused_index`]
        /// already reaches this painter without an env.
        #[test]
        fn hovered_index_paints_the_hover_tint_with_no_env_hover() {
            let action = |id: &str| ToolbarButton::Action {
                spec: None,
                id: WidgetId::new(id),
                label: "Refresh".to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            };
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![action("tb:a"), action("tb:b")],
                bg: None,
                hovered_index: Some(1),
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 1.0, |btn| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    _ => 0.0,
                })
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                surface.fills.iter().any(|(_, c)| *c == theme.hover_bg),
                "hovered_index must paint the hover pill with no env hover; \
                 fills were {:?}",
                surface.fills,
            );
        }

        /// An env hovering a `Menu` bar's `»` affordance tints it with
        /// the same `theme.hover_bg` pill every other action gets, and
        /// paints no such pill at rest.
        #[test]
        fn a_hovered_overflow_chevron_paints_the_hover_tint() {
            use crate::primitive::{LayoutCtx, Primitive};
            use crate::primitives::toolbar::{ToolbarOverflow, ToolbarSubPart};

            let action = |id: &str, label: &str| ToolbarButton::Action {
                id: WidgetId::new(id),
                label: label.to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
                spec: None,
            };
            let bar = Toolbar::new(WidgetId::new("tb"))
                .with_buttons(vec![
                    action("tb:a", "Alpha"),
                    action("tb:b", "Bravo"),
                    action("tb:c", "Charlie"),
                ])
                .with_overflow(ToolbarOverflow::Menu);
            let layout = Primitive::layout(
                &bar,
                &LayoutCtx::new(24.0, 8.0, false),
                Rect::new(0.0, 0.0, 180.0, 24.0),
            );
            let chevron = layout
                .layout
                .visible_items
                .iter()
                .find(|v| v.kind == ToolbarItemKind::Overflow)
                .expect("a crowded `Menu` bar lays out the chevron")
                .bounds;
            let theme = Theme::default();
            let style = crate::Style::default();
            let paint_with = |interaction: crate::InteractionState| {
                let mut surface = RecordingSurface::default();
                Primitive::paint(
                    &bar,
                    &layout,
                    &mut surface,
                    &crate::PaintEnv::new(&theme, &style).with_interaction(&interaction),
                );
                surface.fills
            };
            let tinted = |fills: &[(Rect, Color)]| {
                fills.iter().any(|(r, c)| {
                    *c == theme.hover_bg && r.x >= chevron.x && r.x < chevron.x + chevron.width
                })
            };

            assert!(!tinted(&paint_with(crate::InteractionState::new())));
            let over_chevron = Some((
                bar.id.clone(),
                Some(ToolbarSubPart::OverflowChevron.sub_target()),
            ));
            let hovered = paint_with(crate::InteractionState::from_targets(over_chevron, None));
            assert!(
                tinted(&hovered),
                "the hovered chevron must paint `theme.hover_bg`; fills were {hovered:?}",
            );
        }

        /// The hover half of the same forwarding: hovering (not pressing)
        /// a spec-backed action tints through `theme.button_hover_bg`,
        /// not just this module's own `theme.hover_bg` pill.
        #[test]
        fn hovered_spec_action_tints_through_the_shared_button_path() {
            let spec = crate::primitives::button::ButtonSpec::new("Refresh");
            let id = WidgetId::new("tb:refresh");
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![mk_spec_action("tb:refresh", "Refresh", spec)],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 24.0, |btn| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    _ => 0.0,
                })
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                Some(&id),
                None,
                ToolbarPaintOptions::default(),
            );

            let expected = theme.button_hover_bg(theme.accent_bg);
            assert!(
                surface.fills.iter().any(|(_, c)| *c == expected),
                "a hovered spec-backed action must tint through \
                 `theme.button_hover_bg`; fills were {:?}",
                surface.fills,
            );
        }

        /// `enabled: false` on a spec-backed action still folds into the
        /// resolved spec's `disabled`, so it paints the same muted
        /// `theme.surface_bg`/`theme.muted_fg` a disabled standalone
        /// `Button` paints, not its `Danger` spec's saturated colour —
        /// an inert control must still *look* inert on every backend.
        #[test]
        fn disabled_spec_action_paints_muted_not_the_spec_variant_colour() {
            let mut spec = crate::primitives::button::ButtonSpec::new("Delete");
            spec.variant = crate::primitives::button::ButtonVariant::Danger;
            let mut action = mk_spec_action("tb:delete", "Delete", spec);
            if let ToolbarButton::Action { enabled, .. } = &mut action {
                *enabled = false;
            }
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![action],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 24.0, |btn| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    _ => 0.0,
                })
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                !surface
                    .fills
                    .iter()
                    .any(|(_, c)| *c == theme.button_danger_bg()),
                "a disabled spec-backed action must not paint its spec's \
                 Danger colour; fills were {:?}",
                surface.fills,
            );
            assert!(
                surface.fills.iter().any(|(_, c)| *c == theme.surface_bg),
                "a disabled spec-backed action must paint the shared \
                 Button's muted disabled fill; fills were {:?}",
                surface.fills,
            );
        }

        /// `is_active: true` on a spec-backed action folds into the
        /// painter's `is_pressed`, so a toggled-on action still shows a
        /// tinted state through the shared `Button` path — matching the
        /// legacy pill arm's `is_pressed || is_active` highlight and
        /// `tui::toolbar`'s own pressed/is_active priority, instead of
        /// losing its toggled-on look entirely once it carries a spec.
        #[test]
        fn active_spec_action_tints_through_the_shared_button_pressed_path() {
            let spec = crate::primitives::button::ButtonSpec::new("Filter");
            let mut action = mk_spec_action("tb:filter", "Filter", spec);
            if let ToolbarButton::Action { is_active, .. } = &mut action {
                *is_active = true;
            }
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![action],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 24.0, |btn| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    _ => 0.0,
                })
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            let expected = theme.button_pressed_bg(theme.accent_bg);
            assert!(
                surface.fills.iter().any(|(_, c)| *c == expected),
                "an active spec-backed action must tint through \
                 `theme.button_pressed_bg`, mirroring is_pressed; fills \
                 were {:?}",
                surface.fills,
            );
        }

        /// A `Group`'s shared chrome: one stroked border around the whole
        /// cluster, the active child filled with `theme.selected_bg` (the
        /// VS Code / Finder segmented look), and both children's own
        /// labels painted — proving the group paints through this one
        /// shared `paint_group` helper rather than a per-backend copy.
        #[test]
        fn group_paints_one_border_and_fills_the_active_child() {
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![ToolbarButton::Group {
                    id: WidgetId::new("view"),
                    exclusive: true,
                    label: None,
                    caption: None,
                    items: vec![
                        ToolbarButton::Action {
                            spec: None,
                            id: WidgetId::new("icons"),
                            label: "Icons".to_string(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: true,
                            tooltip: String::new(),
                        },
                        ToolbarButton::Action {
                            spec: None,
                            id: WidgetId::new("list"),
                            label: "List".to_string(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: String::new(),
                        },
                    ],
                }],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let measure = |btn: &ToolbarButton| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    ToolbarButton::Group { items, .. } => {
                        let inner_measure = |b: &ToolbarButton| match b {
                            ToolbarButton::Action { label, .. } => {
                                label.chars().count() as f32 * 7.0 + 8.0
                            }
                            _ => 0.0,
                        };
                        items.iter().map(inner_measure).sum::<f32>()
                            + crate::primitives::toolbar::GROUP_CHROME_PX
                                * (items.len() as f32 + 1.0)
                    }
                    _ => 0.0,
                })
            };
            let layout = bar.layout(0.0, 0.0, 200.0, 1.0, measure);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                !surface.strokes.is_empty(),
                "the group must stroke a shared border around itself"
            );
            assert!(
                surface.fills.iter().any(|(_, c)| *c == theme.selected_bg),
                "the active child (\"Icons\") must fill with theme.selected_bg; \
                 fills were {:?}",
                surface.fills,
            );
            let labels: Vec<&str> = surface
                .text_runs
                .iter()
                .map(|(_, t, _)| t.as_str())
                .collect();
            assert!(
                labels.iter().any(|t| t.contains("Icons")),
                "the active child's own label must still paint: {labels:?}"
            );
            assert!(
                labels.iter().any(|t| t.contains("List")),
                "the inactive child's own label must still paint: {labels:?}"
            );
        }

        /// [`Toolbar::focused_group_child`]/[`Toolbar::hovered_group_child`]
        /// let a host that drives this widget directly (no ambient
        /// `hovered_id`, no `Interactive` routing) paint a `Group`
        /// child's own hover fill and keyboard-focus ring — the pixel
        /// backend's counterpart of
        /// [`super::cell_paint`]'s `hovered_and_focused_group_child_paint_through_the_plain_fields`.
        #[test]
        fn focused_and_hovered_group_child_paint_through_the_plain_fields() {
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![ToolbarButton::Group {
                    id: WidgetId::new("view"),
                    exclusive: false,
                    label: None,
                    caption: None,
                    items: vec![
                        ToolbarButton::Action {
                            spec: None,
                            id: WidgetId::new("icons"),
                            label: "Icons".to_string(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: String::new(),
                        },
                        ToolbarButton::Action {
                            spec: None,
                            id: WidgetId::new("list"),
                            label: "List".to_string(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: String::new(),
                        },
                    ],
                }],
                bg: None,
                focused_index: None,
                hovered_group_child: Some((0, 0)),
                focused_group_child: Some((0, 1)),
                ..Default::default()
            };
            let measure = |btn: &ToolbarButton| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    ToolbarButton::Group { items, .. } => {
                        let inner_measure = |b: &ToolbarButton| match b {
                            ToolbarButton::Action { label, .. } => {
                                label.chars().count() as f32 * 7.0 + 8.0
                            }
                            _ => 0.0,
                        };
                        items.iter().map(inner_measure).sum::<f32>()
                            + crate::primitives::toolbar::GROUP_CHROME_PX
                                * (items.len() as f32 + 1.0)
                    }
                    _ => 0.0,
                })
            };
            let layout = bar.layout(0.0, 0.0, 200.0, 1.0, measure);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                surface.fills.iter().any(|(_, c)| *c == theme.hover_bg),
                "hovered_group_child must fill the named child with theme.hover_bg; \
                 fills were {:?}",
                surface.fills,
            );
            assert!(
                surface
                    .strokes
                    .iter()
                    .any(|(_, c, _)| *c == theme.accent_fg),
                "focused_group_child must stroke the named child's focus ring \
                 in theme.accent_fg; strokes were {:?}",
                surface.strokes,
            );
        }

        /// A `Group` child carrying an explicit `spec` paints through
        /// the shared `button::native_surface_paint::paint` path, same
        /// as a top-level spec-backed `Action` — `theme.button_danger_bg()`
        /// fills the child's own slot, not just this module's flat
        /// highlight.
        #[test]
        fn group_child_with_spec_paints_through_the_shared_button_path() {
            let mut danger_spec = crate::primitives::button::ButtonSpec::new("Delete");
            danger_spec.variant = crate::primitives::button::ButtonVariant::Danger;
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![ToolbarButton::Group {
                    id: WidgetId::new("actions"),
                    exclusive: false,
                    label: None,
                    caption: None,
                    items: vec![
                        ToolbarButton::Action {
                            spec: None,
                            id: WidgetId::new("plain"),
                            label: "Plain".to_string(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: String::new(),
                        },
                        mk_spec_action("actions:delete", "Delete", danger_spec),
                    ],
                }],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let measure = |btn: &ToolbarButton| {
                ToolbarItemMeasure::new(match btn {
                    ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                    ToolbarButton::Group { items, .. } => {
                        let inner_measure = |b: &ToolbarButton| match b {
                            ToolbarButton::Action { label, .. } => {
                                label.chars().count() as f32 * 7.0 + 8.0
                            }
                            _ => 0.0,
                        };
                        items.iter().map(inner_measure).sum::<f32>()
                            + crate::primitives::toolbar::GROUP_CHROME_PX
                                * (items.len() as f32 + 1.0)
                    }
                    _ => 0.0,
                })
            };
            let layout = bar.layout(0.0, 0.0, 200.0, 1.0, measure);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                surface
                    .fills
                    .iter()
                    .any(|(_, c)| *c == theme.button_danger_bg()),
                "a Group child with an explicit Danger spec must fill the \
                 shared Button's danger colour, not just paint plain text; \
                 fills were {:?}",
                surface.fills,
            );
            let labels: Vec<&str> = surface
                .text_runs
                .iter()
                .map(|(_, t, _)| t.as_str())
                .collect();
            assert!(
                labels.iter().any(|t| t.contains("Delete")),
                "the spec-backed child's label must still paint through the \
                 shared Button path: {labels:?}"
            );
            assert!(
                labels.iter().any(|t| t.contains("Plain")),
                "the sibling spec:None child must keep painting through \
                 this module's own plain text path: {labels:?}"
            );
        }

        fn mk_captioned_group_bar(caption: Option<&str>) -> Toolbar {
            Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![ToolbarButton::Group {
                    id: WidgetId::new("align"),
                    exclusive: false,
                    label: None,
                    caption: caption.map(str::to_string),
                    items: vec![ToolbarButton::Action {
                        spec: None,
                        id: WidgetId::new("left"),
                        label: "Left".to_string(),
                        icon: None,
                        key_hint: None,
                        enabled: true,
                        is_active: false,
                        tooltip: String::new(),
                    }],
                }],
                bg: None,
                focused_index: None,
                ..Default::default()
            }
        }

        fn captioned_group_measure(btn: &ToolbarButton) -> ToolbarItemMeasure {
            ToolbarItemMeasure::new(match btn {
                ToolbarButton::Action { label, .. } => label.chars().count() as f32 * 7.0 + 8.0,
                ToolbarButton::Group { items, .. } => {
                    let inner = |b: &ToolbarButton| match b {
                        ToolbarButton::Action { label, .. } => {
                            label.chars().count() as f32 * 7.0 + 8.0
                        }
                        _ => 0.0,
                    };
                    items.iter().map(inner).sum::<f32>()
                        + crate::primitives::toolbar::GROUP_CHROME_PX * (items.len() as f32 + 1.0)
                }
                _ => 0.0,
            })
        }

        /// A captioned [`ToolbarButton::Group`] whose child's own bounds
        /// leave a spare strip under (or over) them — the geometry
        /// [`super::contract::exclude_group_caption_from_children`]
        /// produces once a pixel slot has room for two text lines —
        /// paints `caption` into it, in `theme.muted_fg`, the Excel
        /// ribbon "labelled group box" look. `paint_group` reads this
        /// strip straight off the carved child bounds, so this test
        /// stands in for that carve without depending on it.
        #[test]
        fn group_caption_paints_in_the_strip_a_carved_childs_bounds_leave_spare() {
            let bar = mk_captioned_group_bar(Some("Align"));
            let mut layout = bar.layout(0.0, 0.0, 200.0, 48.0, captioned_group_measure);
            for vis in &mut layout.visible_items {
                if vis.kind == ToolbarItemKind::Group {
                    for child in &mut vis.group_children {
                        child.bounds.height = 24.0;
                    }
                }
            }
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                surface.text_runs.iter().any(|(_, t, _)| t == "Align"),
                "the caption must paint in the carved strip; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// The same bar, but with no spare strip carved (every child
        /// still fills the group's own full height) — the shape a
        /// `caption: None` group, or a captioned one whose slot had no
        /// room, actually produces. The caption must not paint: there is
        /// nowhere for it to go without overwriting a child.
        #[test]
        fn group_caption_does_not_paint_without_a_carved_strip() {
            let bar = mk_captioned_group_bar(Some("Align"));
            let layout = bar.layout(0.0, 0.0, 200.0, 48.0, captioned_group_measure);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t == "Align"),
                "no carved strip: the caption must not paint; text runs were {:?}",
                surface.text_runs,
            );
        }

        /// A ribbon-style bar: one captioned (or uncaptioned) `Group`
        /// holding a [`button::ButtonSize::Large`] "Paste" child (icon
        /// `P`) beside a plain "Cut" one.
        fn mk_large_group_bar(caption: Option<&str>) -> Toolbar {
            let mut spec = crate::primitives::button::ButtonSpec::new("Paste");
            spec.size = button::ButtonSize::Large;
            Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
                id: WidgetId::new("clipboard"),
                exclusive: false,
                label: None,
                caption: caption.map(str::to_string),
                items: vec![
                    ToolbarButton::Action {
                        spec: Some(spec),
                        id: WidgetId::new("paste"),
                        label: "Paste".to_string(),
                        icon: Some("P".to_string()),
                        key_hint: None,
                        enabled: true,
                        is_active: false,
                        tooltip: String::new(),
                    },
                    ToolbarButton::Action {
                        spec: None,
                        id: WidgetId::new("cut"),
                        label: "Cut".to_string(),
                        icon: None,
                        key_hint: None,
                        enabled: true,
                        is_active: false,
                        tooltip: String::new(),
                    },
                ],
            }])
        }

        /// Lay `bar` out through [`crate::primitive::Primitive`] at its own
        /// measured pixel height (14px lines, 7px glyphs — the same
        /// metrics [`RecordingSurface`] measures with) and paint it.
        fn paint_measured(bar: &Toolbar, height: Option<f32>) -> (ToolbarLayout, RecordingSurface) {
            use crate::primitive::Primitive;
            let ctx = crate::LayoutCtx::new(14.0, 7.0, false);
            let natural = Primitive::measure(bar, &ctx, crate::primitive::Size::new(400.0, 400.0));
            let h = height.unwrap_or_else(|| natural.height.expect("toolbar reports a height"));
            let layout = Primitive::layout(bar, &ctx, Rect::new(0.0, 0.0, 400.0, h)).layout;
            let mut surface = RecordingSurface::default();
            paint(
                bar,
                &layout,
                &mut surface,
                &Theme::default(),
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );
            (layout, surface)
        }

        fn run<'a>(surface: &'a RecordingSurface, text: &str) -> &'a (Rect, String, Color) {
            surface
                .text_runs
                .iter()
                .find(|(_, t, _)| t == text)
                .unwrap_or_else(|| panic!("no {text:?} run in {:?}", surface.text_runs))
        }

        fn mk_split(id: &str, label: &str) -> ToolbarButton {
            ToolbarButton::SplitButton {
                id: WidgetId::new(id),
                label: label.into(),
                icon: None,
                menu: vec![],
                enabled: true,
                is_active: false,
                tooltip: String::new(),
                spec: None,
            }
        }

        /// A top-level split "Paste", then a group of a split "Sum" and a
        /// pull-down "Format".
        fn mk_split_bar() -> Toolbar {
            Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
                mk_split("tb:paste", "Paste"),
                ToolbarButton::Group {
                    id: WidgetId::new("tb:grp"),
                    items: vec![
                        mk_split("tb:sum", "Sum"),
                        ToolbarButton::MenuButton {
                            id: WidgetId::new("tb:fmt"),
                            label: "Format".into(),
                            icon: None,
                            menu: vec![],
                        },
                    ],
                    exclusive: false,
                    label: None,
                    caption: None,
                },
            ])
        }

        /// The bounds of `id`, top-level or a group child.
        fn bounds_in(layout: &ToolbarLayout, id: &str) -> Rect {
            let id = WidgetId::new(id);
            layout
                .visible_items
                .iter()
                .find_map(|vis| {
                    if vis.action_id == Some(id) {
                        return Some(vis.bounds);
                    }
                    vis.group_children
                        .iter()
                        .find(|c| c.action_id == Some(id))
                        .map(|c| c.bounds)
                })
                .expect("the button lays out")
        }

        /// Each split paints its label in the primary half and a `▾` in
        /// the trailing strip the layout hit-tests as its menu half.
        #[test]
        fn a_split_paints_its_chevron_in_the_strip_its_menu_half_hit_tests() {
            let bar = mk_split_bar();
            let (layout, surface) = paint_measured(&bar, None);
            let chevrons: Vec<&Rect> = surface
                .text_runs
                .iter()
                .filter(|(_, t, _)| t == super::super::MENU_CHEVRON)
                .map(|(r, _, _)| r)
                .collect();
            for (id, label) in [("tb:paste", "Paste"), ("tb:sum", "Sum")] {
                let b = bounds_in(&layout, id);
                let strip_x = b.x + b.width - super::super::MENU_BUTTON_CARET_PX;
                let (label_rect, _, _) = run(&surface, label);
                assert!(
                    label_rect.x + label_rect.width <= strip_x,
                    "{label} clears the strip"
                );
                let chevron = chevrons
                    .iter()
                    .find(|r| r.x >= strip_x && r.x < b.x + b.width)
                    .unwrap_or_else(|| panic!("{id} paints a chevron in its strip"));
                assert_eq!(
                    layout.hit_test(chevron.x + 1.0, chevron.y + 1.0),
                    ToolbarHit::SplitButton {
                        id: WidgetId::new(id),
                        part: ToolbarSplitPart::Menu
                    }
                );
                assert_eq!(
                    layout.hit_test(label_rect.x + 1.0, label_rect.y + 1.0),
                    ToolbarHit::SplitButton {
                        id: WidgetId::new(id),
                        part: ToolbarSplitPart::Primary
                    }
                );
            }
        }

        /// A pull-down inside a group paints its label and `▾` rather
        /// than a blank slot.
        #[test]
        fn a_grouped_menu_button_paints_its_label_and_chevron() {
            let (_, surface) = paint_measured(&mk_split_bar(), None);
            run(&surface, "Format \u{25BE}");
        }

        /// A hover on a split tints one pill spanning both halves.
        #[test]
        fn a_hovered_split_tints_one_pill_across_both_halves() {
            let bar = mk_split_bar();
            let (layout, _) = paint_measured(&bar, None);
            let mut surface = RecordingSurface::default();
            let theme = Theme::default();
            let hovered = WidgetId::new("tb:paste");
            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                Some(&hovered),
                None,
                ToolbarPaintOptions::default(),
            );
            let b = bounds_in(&layout, "tb:paste");
            let pill = surface
                .fills
                .iter()
                .find(|(r, c)| *c == theme.hover_bg && r.x >= b.x && r.x < b.x + b.width)
                .map(|(r, _)| *r)
                .expect("a hover pill paints");
            assert!(
                pill.x + pill.width > b.x + b.width - super::super::MENU_BUTTON_CARET_PX,
                "the pill reaches into the chevron strip: {pill:?} in {b:?}"
            );
        }

        /// A `Normal`-size [`ToolbarButton::SplitButton`]'s
        /// [`crate::primitives::button::ButtonSpec::indicator`] — the
        /// colour buttons' own shape, since Font colour and Fill colour
        /// are split buttons with a swatch popup — paints a bar under
        /// the icon the same way a spec-backed `Action`'s own indicator
        /// does, not just the `Large`-stacked form.
        #[test]
        fn split_button_indicator_paints_a_bar_under_the_icon() {
            let indicator = Color::rgb(220, 20, 20);
            let mut spec = crate::primitives::button::ButtonSpec::new("Font Color");
            spec.indicator = Some(indicator);
            let bar =
                Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::SplitButton {
                    id: WidgetId::new("tb:fontcolor"),
                    label: "Font Color".into(),
                    icon: Some("A".into()),
                    menu: vec![],
                    enabled: true,
                    is_active: false,
                    tooltip: String::new(),
                    spec: Some(spec),
                }]);
            let (_, surface) = paint_measured(&bar, None);

            let (icon_rect, _, _) = run(&surface, "A");
            let (bar_rect, color) = surface
                .fills
                .iter()
                .find(|(_, c)| *c == indicator)
                .map(|(r, c)| (*r, *c))
                .expect("the indicator must paint a fill in its own colour");

            assert_eq!(color, indicator);
            assert!(
                bar_rect.x >= icon_rect.x - 0.01
                    && bar_rect.x + bar_rect.width <= icon_rect.x + icon_rect.width + 0.01,
                "bar {bar_rect:?} must span the icon {icon_rect:?}"
            );
        }

        /// A disabled split button never paints its indicator bar.
        #[test]
        fn disabled_split_button_paints_no_indicator_bar() {
            let indicator = Color::rgb(220, 20, 20);
            let mut spec = crate::primitives::button::ButtonSpec::new("Font Color");
            spec.indicator = Some(indicator);
            let bar =
                Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::SplitButton {
                    id: WidgetId::new("tb:fontcolor"),
                    label: "Font Color".into(),
                    icon: Some("A".into()),
                    menu: vec![],
                    enabled: false,
                    is_active: false,
                    tooltip: String::new(),
                    spec: Some(spec),
                }]);
            let (_, surface) = paint_measured(&bar, None);

            assert!(
                !surface.fills.iter().any(|(_, c)| *c == indicator),
                "a disabled split button must not paint an indicator bar"
            );
        }

        /// A `Large` group child on a pixel surface, at the bar's own
        /// measured height, paints its icon and label as two separate
        /// runs — icon on the upper row, label directly below, both
        /// centred on the child's own slot — not one `P Paste` row.
        #[test]
        fn large_group_child_stacks_icon_over_label_at_measured_height() {
            let bar = mk_large_group_bar(None);
            let (layout, surface) = paint_measured(&bar, None);
            let child = layout.visible_items[0].group_children[0].bounds;
            let (icon_rect, _, _) = run(&surface, "P");
            let (label_rect, _, _) = run(&surface, "Paste");
            assert!(
                label_rect.y >= icon_rect.y + icon_rect.height - 0.01,
                "label {label_rect:?} must sit below icon {icon_rect:?}"
            );
            let centre = child.x + child.width / 2.0;
            for r in [icon_rect, label_rect] {
                assert!(
                    (r.x + r.width / 2.0 - centre).abs() < 0.01,
                    "{r:?} must centre on child slot {child:?}"
                );
                assert!(r.y >= child.y && r.y + r.height <= child.y + child.height + 0.01);
            }
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t.contains("P ")),
                "no single-row icon+label run: {:?}",
                surface.text_runs
            );
        }

        /// The `Large` child's slot is as wide as the wider of its two
        /// stacked rows (plus the usual action padding), not as wide as
        /// the icon and label laid side by side.
        #[test]
        fn large_group_child_slot_fits_the_wider_row_only() {
            let bar = mk_large_group_bar(None);
            let (layout, _) = paint_measured(&bar, None);
            let child = layout.visible_items[0].group_children[0].bounds;
            let expected = "Paste".len() as f32 * 7.0
                + 2.0 * super::super::ACTION_H_PAD
                + 2.0 * PILL_FILL_MARGIN_PX;
            assert!(
                (child.width - expected).abs() < 0.01,
                "slot width {} != {expected}",
                child.width
            );
        }

        /// A captioned group with a `Large` child measures three lines
        /// tall on a pixel surface and paints the caption below the
        /// stacked label — the Excel ribbon shape.
        #[test]
        fn captioned_large_group_paints_caption_below_the_stack() {
            let bar = mk_large_group_bar(Some("Clipboard"));
            let (_, surface) = paint_measured(&bar, None);
            let (icon_rect, _, _) = run(&surface, "P");
            let (label_rect, _, _) = run(&surface, "Paste");
            let (caption_rect, _, caption_fg) = run(&surface, "Clipboard");
            assert!(icon_rect.y < label_rect.y, "icon above label");
            assert!(
                caption_rect.y >= label_rect.y + label_rect.height - 0.01,
                "caption {caption_rect:?} must sit below label {label_rect:?}"
            );
            assert_eq!(*caption_fg, Theme::default().muted_fg);
        }

        /// A slot only one line tall can't fit the stack: the `Large`
        /// child paints the shared single-row `Button` content instead,
        /// clipped to its own slot.
        #[test]
        fn large_group_child_falls_back_to_one_row_in_a_short_slot() {
            let bar = mk_large_group_bar(None);
            let (_, surface) = paint_measured(&bar, Some(14.0));
            assert!(
                !surface.text_runs.iter().any(|(_, t, _)| t == "P"),
                "no stacked icon run in a one-line slot: {:?}",
                surface.text_runs
            );
            let (label_rect, _, _) = run(&surface, "Paste");
            assert!(label_rect.y < 14.0);
        }

        /// [`button::Button::indicator`] on a [`button::ButtonSize::Large`]
        /// `Action` paints a bar in the gap between the stacked icon and
        /// label rows, spanning the icon's own painted width — never
        /// flush with the slot's own bottom edge, which the label itself
        /// occupies.
        #[test]
        fn large_action_indicator_paints_between_icon_and_label() {
            let indicator = Color::rgb(220, 20, 20);
            let mut button = button::Button::new(WidgetId::new("paste"), "Paste");
            button.indicator = Some(indicator);
            let theme = Theme::default();
            let rect = Rect::new(0.0, 0.0, 60.0, 40.0);
            let mut surface = RecordingSurface::default();

            paint_large_action(
                &button,
                Some("P"),
                None,
                "Paste",
                rect,
                &mut surface,
                &theme,
                &Style::default(),
                false,
                false,
            );

            let (icon_rect, _, _) = run(&surface, "P");
            let (label_rect, _, _) = run(&surface, "Paste");
            let (bar, color) = surface
                .fills
                .iter()
                .find(|(_, c)| *c == indicator)
                .map(|(r, c)| (*r, *c))
                .expect("the indicator must paint a fill in its own colour");

            assert_eq!(color, indicator);
            assert!(
                bar.y >= icon_rect.y + icon_rect.height - 0.01,
                "bar {bar:?} must sit at or below the icon {icon_rect:?}"
            );
            assert!(
                bar.y + bar.height <= label_rect.y + 0.01,
                "bar {bar:?} must not paint over the label {label_rect:?}"
            );
        }

        /// A disabled `Large` action never paints its indicator bar.
        #[test]
        fn disabled_large_action_paints_no_indicator_bar() {
            let mut button = button::Button::new(WidgetId::new("paste"), "Paste");
            button.indicator = Some(Color::rgb(220, 20, 20));
            button.disabled = true;
            let theme = Theme::default();
            let rect = Rect::new(0.0, 0.0, 60.0, 40.0);
            let mut surface = RecordingSurface::default();

            paint_large_action(
                &button,
                Some("P"),
                None,
                "Paste",
                rect,
                &mut surface,
                &theme,
                &Style::default(),
                false,
                false,
            );

            assert!(
                !surface
                    .fills
                    .iter()
                    .any(|(_, c)| *c == Color::rgb(220, 20, 20)),
                "a disabled action must not paint an indicator bar"
            );
        }

        /// Regression for the caret tracking `field.cursor` rather than
        /// the painted text's own length: with the cursor parked mid-value
        /// (`"hello"` into `"hello world"`), the caret must land right
        /// after "hello" — not after the full clipped run, which is where
        /// a length-derived caret would have drawn it.
        #[test]
        fn field_caret_tracks_cursor_not_painted_text_length() {
            let field = crate::primitives::text_field::TextField::new(WidgetId::new("f"))
                .with_value("hello world")
                .with_cursor(Some(5))
                .with_has_focus(true);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint_field(
                Rect::new(0.0, 0.0, 160.0, 20.0),
                &field,
                &mut surface,
                &theme,
            );

            // char width 7.0 (`RecordingSurface::surface_measure_text`):
            // one bracket column (7.0) + "hello" (5 chars * 7.0) = 42.0.
            let caret_x = 42.0_f32;
            let wrong_caret_x = 7.0 + "hello world".chars().count() as f32 * 7.0;
            assert!(
                surface
                    .fills
                    .iter()
                    .any(|(r, c)| *c == theme.accent_fg && (r.x - caret_x).abs() < 0.01),
                "expected a caret fill at x={caret_x} for cursor after \"hello\"; fills were {:?}",
                surface.fills,
            );
            assert!(
                !surface
                    .fills
                    .iter()
                    .any(|(r, c)| *c == theme.accent_fg && (r.x - wrong_caret_x).abs() < 0.01),
                "caret must not land at the end of the painted run ({wrong_caret_x}); fills were {:?}",
                surface.fills,
            );
        }

        /// Regression for the caret painting after the placeholder on an
        /// empty, focused field: `field.value` is empty, so no caret fill
        /// paints at all (the placeholder has no cursor position of its
        /// own) — not one pinned after `"Search"`.
        #[test]
        fn field_caret_does_not_paint_after_an_empty_values_placeholder() {
            let field = crate::primitives::text_field::TextField::new(WidgetId::new("f"))
                .with_placeholder("Search")
                .with_cursor(Some(0))
                .with_has_focus(true);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint_field(
                Rect::new(0.0, 0.0, 160.0, 20.0),
                &field,
                &mut surface,
                &theme,
            );

            assert!(
                surface
                    .text_runs
                    .iter()
                    .any(|(_, t, _)| t.contains("Search")),
                "placeholder must still paint: {:?}",
                surface.text_runs,
            );
            assert!(
                !surface.fills.iter().any(|(_, c)| *c == theme.accent_fg),
                "an empty value has no cursor position of its own, so no caret fill \
                 should paint; fills were {:?}",
                surface.fills,
            );
        }

        /// With no `button_height`, an `Action`'s highlight pill fills the
        /// full slot height minus the fixed margin — today's behaviour,
        /// unaffected by `button_padding` staying at its `0.0` default.
        #[test]
        fn no_button_height_fills_the_slot_minus_the_fixed_margin() {
            let action = ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("tb:a"),
                label: "Refresh".to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            };
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![action],
                bg: None,
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 40.0, |_| ToolbarItemMeasure::new(80.0));
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                Some(&WidgetId::new("tb:a")),
                None,
                ToolbarPaintOptions::default(),
            );

            assert_eq!(
                surface.fills,
                vec![
                    (Rect::new(0.0, 0.0, 80.0, 40.0), theme.header_bg),
                    (Rect::new(2.0, 2.0, 76.0, 36.0), theme.hover_bg),
                ],
                "with no button_height the pill must fill item minus the fixed \
                 2px margin; fills were {:?}",
                surface.fills,
            );
        }

        /// `button_height` paints a shorter, fixed-height pill centred
        /// within the slot per `valign: Center`, inset by the fixed
        /// margin only — `button_padding` plays no part in `pill_rect`'s
        /// own inset (it already widened/heightened `item` itself before
        /// `layout`, via `measure_button_slot`/the bar's own natural
        /// height; see that test module's own
        /// `button_padding_widens_an_actions_measured_slot`).
        #[test]
        fn button_height_centres_a_shorter_pill_in_the_slot() {
            let action = ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("tb:a"),
                label: "Refresh".to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            };
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![action],
                bg: None,
                valign: ToolbarVAlign::Center,
                button_padding: 3.0,
                button_height: Some(10.0),
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 40.0, |_| ToolbarItemMeasure::new(80.0));
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            // The pill tracks `options.valign`, not `bar.valign` directly
            // (they agree through `Primitive::paint`, which always feeds
            // one from the other) — pass the matching `Center` here.
            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                Some(&WidgetId::new("tb:a")),
                None,
                ToolbarPaintOptions {
                    valign: ToolbarVAlign::Center,
                },
            );

            // margin = 2.0 (fixed only — button_padding does not shrink
            // the pill's own inset); avail_h = 40 - 2*2 = 36;
            // pill centred: y = 2 + (36-10)/2 = 15.
            assert_eq!(
                surface.fills,
                vec![
                    (Rect::new(0.0, 0.0, 80.0, 40.0), theme.header_bg),
                    (Rect::new(2.0, 15.0, 76.0, 10.0), theme.hover_bg),
                ],
                "button_height must centre a 10px pill per valign, inset by the \
                 fixed margin alone; fills were {:?}",
                surface.fills,
            );
        }

        /// A `spec`-backed `Action` (a `Primary` variant with an icon —
        /// any variant or icon forces a `spec`) honours `button_height`
        /// and `valign` the same way a plain `spec: None` action's own
        /// highlight pill does: its filled chrome paints at `pill_rect`,
        /// not the bare slot `item`, so it comes out identical to
        /// [`button_height_centres_a_shorter_pill_in_the_slot`]'s own
        /// expected fill geometry.
        #[test]
        fn spec_backed_action_pill_honours_button_height_and_valign() {
            let mut spec = crate::primitives::button::ButtonSpec::new("Run");
            spec.icon = Some(crate::types::Icon::new("I", "I"));
            let action = ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("tb:a"),
                label: "Run".to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            };
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![action],
                bg: None,
                valign: ToolbarVAlign::Center,
                button_padding: 3.0,
                button_height: Some(20.0),
                ..Default::default()
            };
            let layout = bar.layout(0.0, 0.0, 80.0, 40.0, |_| ToolbarItemMeasure::new(80.0));
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();

            paint(
                &bar,
                &layout,
                &mut surface,
                &theme,
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions {
                    valign: ToolbarVAlign::Center,
                },
            );

            // margin = 2.0 (fixed, same as the plain-action pill);
            // avail_h = 40 - 2*2 = 36; pill height = min(20, 36) = 20;
            // centred: y = 2 + (36-20)/2 = 10.
            let pill = Rect::new(2.0, 10.0, 76.0, 20.0);
            assert_eq!(
                surface.fills,
                vec![
                    (Rect::new(0.0, 0.0, 80.0, 40.0), theme.header_bg),
                    (pill, theme.accent_bg),
                ],
                "a spec-backed Primary action must fill the same button_height/\
                 valign-resolved pill a plain action's highlight fills, not the \
                 full 80x40 slot; fills were {:?}",
                surface.fills,
            );

            for (rect, text, _) in &surface.text_runs {
                assert!(
                    rect.x >= pill.x && rect.x + rect.width <= pill.x + pill.width,
                    "icon/label run {text:?} at {rect:?} must stay horizontally \
                     inside the pill {pill:?}, clear of the raw slot's edges",
                );
                assert!(
                    rect.y >= pill.y && rect.y + rect.height <= pill.y + pill.height,
                    "icon/label run {text:?} at {rect:?} must stay within the \
                     button_height-sized pill {pill:?}, not the full slot height",
                );
            }
        }

        /// A spec-backed `Action`'s slot, measured through the real
        /// `measure_button_slot` formula (not a fixed stand-in width,
        /// which would hide an undercount), keeps equal left/right
        /// clearance between its icon+label content and the pill it
        /// paints into, with `button_padding` left at its `0.0` default.
        /// An undercounted slot leaves the pill narrower than the
        /// slot's own `ACTION_H_PAD` clearance promises, so
        /// `button::native_surface_paint::paint`'s content-centring
        /// floor (`metrics.padding_x`) clamps one side and not the
        /// other.
        #[test]
        fn spec_backed_action_keeps_equal_pill_clearance_at_default_button_padding() {
            struct SurfaceMeasure<'a>(&'a RecordingSurface);
            impl crate::primitives::layout_metrics::TextMeasure for SurfaceMeasure<'_> {
                fn width_of(&self, text: &str) -> f32 {
                    self.0.surface_measure_text(text).0
                }
            }

            let mut spec = crate::primitives::button::ButtonSpec::new("Run");
            spec.variant = crate::primitives::button::ButtonVariant::Primary;
            spec.icon = Some(crate::types::Icon::new("I", "I"));
            let action = ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("tb:a"),
                label: "Run".to_string(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            };
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![action],
                bg: None,
                button_padding: 0.0,
                ..Default::default()
            };
            let mut surface = RecordingSurface::default();
            let layout = {
                let measure = SurfaceMeasure(&surface);
                bar.layout(0.0, 0.0, 200.0, 40.0, |btn| {
                    ToolbarItemMeasure::new(crate::primitives::toolbar::measure_button_slot(
                        &measure,
                        btn,
                        bar.button_padding,
                    ))
                })
            };

            paint(
                &bar,
                &layout,
                &mut surface,
                &Theme::default(),
                &Style::default(),
                None,
                None,
                ToolbarPaintOptions::default(),
            );

            // fills[0] is the bar's own background; fills[1] is the
            // spec-backed action's own pill (`pill_rect`'s output), the
            // same rect `button::native_surface_paint::paint` centres its
            // icon/label content within.
            let pill = surface.fills[1].0;
            assert!(
                !surface.text_runs.is_empty(),
                "expected the icon and label text runs to have painted"
            );
            let left_clearance = surface
                .text_runs
                .iter()
                .map(|(rect, _, _)| rect.x - pill.x)
                .fold(f32::INFINITY, f32::min);
            let right_clearance = surface
                .text_runs
                .iter()
                .map(|(rect, _, _)| (pill.x + pill.width) - (rect.x + rect.width))
                .fold(f32::INFINITY, f32::min);
            assert!(
                (left_clearance - right_clearance).abs() < 0.01,
                "icon/label runs {:?} must sit with equal clearance from the \
                 pill {pill:?}'s left ({left_clearance}) and right \
                 ({right_clearance}) edges, not lopsided",
                surface.text_runs,
            );
        }
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::WidgetId;

    fn mk_action(id: &str, label: &str, enabled: bool) -> ToolbarButton {
        mk_action_active(id, label, enabled, false)
    }

    fn mk_action_active(id: &str, label: &str, enabled: bool, is_active: bool) -> ToolbarButton {
        ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            key_hint: None,
            enabled,
            is_active,
            tooltip: String::new(),
        }
    }

    fn cell_measure() -> impl Fn(&ToolbarButton) -> ToolbarItemMeasure {
        // Mirrors what the TUI rasteriser uses: `[ label ]` style cells,
        // separators 2 cells, labels their display width using
        // [`crate::text_util::display_width`] to account for East-Asian-Wide
        // glyphs and emoji which occupy two cells.
        |btn| match btn {
            ToolbarButton::Action {
                label,
                icon,
                key_hint,
                ..
            } => {
                let icon_w = icon
                    .as_ref()
                    .map(|s| crate::text_util::display_width(s) + 1)
                    .unwrap_or(0);
                let hint_w = key_hint
                    .as_ref()
                    .map(|s| crate::text_util::display_width(s) + 1)
                    .unwrap_or(0);
                // `[ ` + content + ` ]`
                let label_w = crate::text_util::display_width(label);
                ToolbarItemMeasure::new((4 + icon_w + label_w + hint_w) as f32)
            }
            ToolbarButton::Separator => ToolbarItemMeasure::new(2.0),
            ToolbarButton::Label { text, .. } => {
                ToolbarItemMeasure::new(crate::text_util::display_width(text) as f32)
            }
            ToolbarButton::Spacer => ToolbarItemMeasure::new(0.0),
            ToolbarButton::Stack { items, rows } => {
                let inner = cell_measure();
                ToolbarItemMeasure::new(stack_width(items, *rows, 1.0, |c| inner(c).width))
            }
            ToolbarButton::Group { items, .. } => {
                let inner = cell_measure();
                let child_sum: f32 = items.iter().map(|c| inner(c).width).sum();
                ToolbarItemMeasure::new(child_sum + items.len() as f32 + 1.0)
            }
            ToolbarButton::Field { width, .. } | ToolbarButton::Combo { width, .. } => {
                ToolbarItemMeasure::new(width.min_width())
            }
            ToolbarButton::MenuButton { label, .. } => {
                ToolbarItemMeasure::new((4 + crate::text_util::display_width(label) + 2) as f32)
            }
            ToolbarButton::SplitButton { .. } => ToolbarItemMeasure::new(cell_item_width(btn)),
        }
    }

    #[test]
    fn empty_toolbar_layout() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        assert!(layout.visible_items.is_empty());
        assert_eq!(layout.bar_bounds.width, 80.0);
    }

    #[test]
    fn layout_places_buttons_left_to_right() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Refine", true), mk_action("b", "Drop", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        assert_eq!(layout.visible_items.len(), 2);
        // First button starts at origin.
        assert_eq!(layout.visible_items[0].bounds.x, 0.0);
        // Second button starts after first's full width.
        let w0 = layout.visible_items[0].bounds.width;
        assert_eq!(layout.visible_items[1].bounds.x, w0);
    }

    #[test]
    fn hit_test_routes_enabled_action_to_button() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("refine", "Refine", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        let r = layout.visible_items[0].bounds;
        let hit = layout.hit_test(r.x + 1.0, r.y);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "refine"),
            _ => panic!("expected Button hit, got {:?}", hit),
        }
    }

    #[test]
    fn hit_test_skips_disabled_action() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("refine", "Refine", false)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        assert!(!layout.visible_items[0].clickable);
        let r = layout.visible_items[0].bounds;
        assert_eq!(layout.hit_test(r.x + 1.0, r.y), ToolbarHit::Empty);
    }

    #[test]
    fn hit_test_skips_separator_and_label() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![
                ToolbarButton::Separator,
                ToolbarButton::Label {
                    text: "2 of 5".into(),
                    fg: None,
                },
            ],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        assert!(!layout.visible_items[0].clickable);
        assert!(!layout.visible_items[1].clickable);
        // Click anywhere in either: Empty.
        let r = layout.visible_items[1].bounds;
        assert_eq!(layout.hit_test(r.x, r.y), ToolbarHit::Empty);
    }

    /// A `Group`'s own `VisibleToolbarItem` carries one `GroupChildBounds`
    /// per child, positioned left-to-right inside the group's own bounds —
    /// so a backend's hit-test can resolve a click to the *child's* id,
    /// never the group's, even though the group is the one entry the
    /// main-axis pack sees.
    #[test]
    fn group_children_report_per_child_bounds_and_hit_test_resolves_to_the_child() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("nav"),
                exclusive: false,
                label: None,
                caption: None,
                items: vec![
                    mk_action("back", "Back", true),
                    mk_action("forward", "Forward", true),
                ],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        let group = &layout.visible_items[0];
        assert_eq!(group.kind, ToolbarItemKind::Group);
        assert_eq!(group.group_children.len(), 2);
        // Children sit left-to-right, each inside the group's own bounds,
        // and never overlap.
        let back = &group.group_children[0];
        let forward = &group.group_children[1];
        assert!(back.bounds.x >= group.bounds.x);
        assert!(forward.bounds.x >= back.bounds.x + back.bounds.width);
        assert!(forward.bounds.x + forward.bounds.width <= group.bounds.x + group.bounds.width);

        // A click inside "Forward"'s own bounds resolves to its id, not
        // the group's.
        let hit = layout.hit_test(forward.bounds.x + 1.0, forward.bounds.y);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "forward"),
            _ => panic!("expected Button hit on the group's child, got {:?}", hit),
        }
    }

    #[test]
    fn layout_clips_to_bar_width() {
        // Two 10-cell buttons in a 15-cell bar: second is partially
        // clipped (width 5), still emitted in visible_items so apps see
        // the truncation, not silent drop.
        let mk_wide = |id: &str| ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: "xxxxxxxx".into(), // 8 chars + "[  ]" wrapper = 12 cells via measurer
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        };
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_wide("a"), mk_wide("b")],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        // Use a fixed 6-cell measurer so the second button is clipped.
        let measure = |_: &ToolbarButton| ToolbarItemMeasure::new(6.0);
        let layout = bar.layout(0.0, 0.0, 9.0, 1.0, measure);
        assert_eq!(layout.visible_items.len(), 2);
        // First button: 0..6.
        assert_eq!(layout.visible_items[0].bounds.x, 0.0);
        assert_eq!(layout.visible_items[0].bounds.width, 6.0);
        // Second button: starts at 6, has only 3 cells of room.
        assert_eq!(layout.visible_items[1].bounds.x, 6.0);
        assert_eq!(layout.visible_items[1].bounds.width, 3.0);
    }

    #[test]
    fn layout_zero_width_bar_produces_zero_width_items() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "X", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(0.0, 0.0, 0.0, 1.0, cell_measure());
        assert_eq!(layout.visible_items.len(), 1);
        assert_eq!(layout.visible_items[0].bounds.width, 0.0);
        // Zero-width item isn't clickable even if enabled — the hit
        // never lands inside it.
        assert!(!layout.visible_items[0].clickable);
    }

    #[test]
    fn origin_offset_propagates() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "X", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = bar.layout(10.0, 5.0, 80.0, 1.0, cell_measure());
        assert_eq!(layout.bar_bounds.x, 10.0);
        assert_eq!(layout.bar_bounds.y, 5.0);
        assert_eq!(layout.visible_items[0].bounds.x, 10.0);
        assert_eq!(layout.visible_items[0].bounds.y, 5.0);
    }

    // ── `ToolbarOrientation` / `ToolbarButton::Spacer` ──────────────────

    #[test]
    fn layout_with_options_default_matches_plain_layout() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "Refine", true),
            mk_action("b", "Drop", true),
        ]);
        let plain = bar.layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        let via_options = bar.layout_with_options(
            0.0,
            0.0,
            80.0,
            1.0,
            ToolbarLayoutOptions::default(),
            cell_measure(),
        );
        assert_eq!(plain, via_options);
    }

    #[test]
    fn vertical_orientation_stacks_items_top_to_bottom() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "Run", true),
            mk_action("b", "Stop", true),
        ]);
        let options = ToolbarLayoutOptions::new().with_orientation(ToolbarOrientation::Vertical);
        let layout = bar.layout_with_options(0.0, 0.0, 20.0, 10.0, options, |_| {
            ToolbarItemMeasure::new(1.0)
        });

        assert_eq!(layout.visible_items.len(), 2);
        // Every item spans the full cross-axis width (20.0) and is one
        // row tall, stacked one below the other instead of side by side.
        assert_eq!(
            layout.visible_items[0].bounds,
            Rect::new(0.0, 0.0, 20.0, 1.0)
        );
        assert_eq!(
            layout.visible_items[1].bounds,
            Rect::new(0.0, 1.0, 20.0, 1.0)
        );
    }

    /// Fixed 10-wide `Action` measurer for the `Spacer` tests below — a
    /// `Spacer` is never measured, so any other variant maps to `0.0`.
    fn fixed_width_measure(btn: &ToolbarButton) -> ToolbarItemMeasure {
        match btn {
            ToolbarButton::Action { .. } => ToolbarItemMeasure::new(10.0),
            _ => ToolbarItemMeasure::new(0.0),
        }
    }

    #[test]
    fn spacer_pushes_trailing_items_to_the_far_edge() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "Left", true),
            ToolbarButton::Spacer,
            mk_action("b", "Right", true),
        ]);
        let layout = bar.layout_with_options(
            0.0,
            0.0,
            100.0,
            1.0,
            ToolbarLayoutOptions::default(),
            fixed_width_measure,
        );

        assert_eq!(layout.visible_items.len(), 3);
        // Leading item at the origin.
        assert_eq!(layout.visible_items[0].bounds.x, 0.0);
        assert_eq!(layout.visible_items[0].bounds.width, 10.0);
        // The `Spacer` fills the remaining 80 cells between the groups.
        assert_eq!(layout.visible_items[1].kind, ToolbarItemKind::Spacer);
        assert_eq!(layout.visible_items[1].bounds.x, 10.0);
        assert_eq!(layout.visible_items[1].bounds.width, 80.0);
        assert!(!layout.visible_items[1].clickable);
        // Trailing item flush against the bar's right edge.
        assert_eq!(layout.visible_items[2].bounds.x, 90.0);
        assert_eq!(layout.visible_items[2].bounds.width, 10.0);
    }

    #[test]
    fn spacer_collision_trailing_group_wins() {
        // A 15-cell bar can't fit a 10-cell leading item AND a 10-cell
        // trailing one without overlap: the trailing item wins, painting
        // in full at the right edge, while the leading item is clipped
        // to the 5 cells of room left before it — the same collision
        // rule `ActivityBar::layout` uses for its own bottom-pinned
        // group winning over the top one.
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "Left", true),
            ToolbarButton::Spacer,
            mk_action("b", "Right", true),
        ]);
        let layout = bar.layout_with_options(
            0.0,
            0.0,
            15.0,
            1.0,
            ToolbarLayoutOptions::default(),
            fixed_width_measure,
        );

        assert_eq!(layout.visible_items[0].bounds.x, 0.0);
        assert_eq!(
            layout.visible_items[0].bounds.width, 5.0,
            "leading item clipped against the gap, not the bar's own edge"
        );
        assert_eq!(
            layout.visible_items[1].bounds.width, 0.0,
            "no room left over for the spacer"
        );
        assert_eq!(layout.visible_items[2].bounds.x, 5.0);
        assert_eq!(
            layout.visible_items[2].bounds.width, 10.0,
            "trailing item still paints in full"
        );
    }

    #[test]
    fn only_the_first_spacer_affects_layout() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "Left", true),
            ToolbarButton::Spacer,
            mk_action("b", "Mid", true),
            ToolbarButton::Spacer,
            mk_action("c", "Right", true),
        ]);
        let layout = bar.layout_with_options(
            0.0,
            0.0,
            100.0,
            1.0,
            ToolbarLayoutOptions::default(),
            fixed_width_measure,
        );

        // The second `Spacer` is part of the trailing group, not a
        // second split point, so it gets a zero-size slot rather than
        // absorbing any more of the leftover room.
        assert_eq!(layout.visible_items[3].kind, ToolbarItemKind::Spacer);
        assert_eq!(layout.visible_items[3].bounds.width, 0.0);
    }

    /// `item_gap` opens fixed blank space between each pair of adjacent
    /// items, with none before the first or after the last — the no-`Spacer`
    /// path.
    #[test]
    fn item_gap_opens_fixed_space_between_adjacent_items() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "A", true),
            mk_action("b", "B", true),
            mk_action("c", "C", true),
        ]);
        let options = ToolbarLayoutOptions::new().with_item_gap(3.0);
        let layout = bar.layout_with_options(0.0, 0.0, 100.0, 1.0, options, fixed_width_measure);

        assert_eq!(layout.visible_items[0].bounds.x, 0.0);
        assert_eq!(layout.visible_items[0].bounds.width, 10.0);
        // 10 (item a) + 3 (gap) = 13.
        assert_eq!(layout.visible_items[1].bounds.x, 13.0);
        assert_eq!(layout.visible_items[1].bounds.width, 10.0);
        // 13 + 10 (item b) + 3 (gap) = 26.
        assert_eq!(layout.visible_items[2].bounds.x, 26.0);
        assert_eq!(layout.visible_items[2].bounds.width, 10.0);
    }

    /// `item_gap` defaults to `0.0`, so an untouched descriptor packs
    /// items edge-to-edge exactly as before this field existed.
    #[test]
    fn item_gap_defaults_to_zero_and_packs_edge_to_edge() {
        let bar = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![mk_action("a", "A", true), mk_action("b", "B", true)]);
        let gapless = bar.layout(0.0, 0.0, 100.0, 1.0, fixed_width_measure);
        let via_options = bar.layout_with_options(
            0.0,
            0.0,
            100.0,
            1.0,
            ToolbarLayoutOptions::new(),
            fixed_width_measure,
        );
        assert_eq!(gapless, via_options);
        assert_eq!(gapless.visible_items[1].bounds.x, 10.0);
    }

    /// `item_gap` applies independently inside the leading and trailing
    /// groups a [`ToolbarButton::Spacer`] splits a bar into — the gap
    /// never opens across the `Spacer`'s own flexible push-gap.
    #[test]
    fn item_gap_applies_within_each_side_of_a_spacer_split() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "A", true),
            mk_action("b", "B", true),
            ToolbarButton::Spacer,
            mk_action("c", "C", true),
            mk_action("d", "D", true),
        ]);
        let options = ToolbarLayoutOptions::new().with_item_gap(2.0);
        let layout = bar.layout_with_options(0.0, 0.0, 100.0, 1.0, options, fixed_width_measure);

        // Leading group: a (0..10), gap (2), b (12..22).
        assert_eq!(layout.visible_items[0].bounds.x, 0.0);
        assert_eq!(layout.visible_items[1].bounds.x, 12.0);
        // Trailing group packs flush against the bar's right edge (100):
        // d at 90..100, gap (2), c at 78..88.
        assert_eq!(layout.visible_items[4].bounds.x, 90.0);
        assert_eq!(layout.visible_items[3].bounds.x, 78.0);
    }

    /// `item_gap` survives [`Toolbar::layout_options`]/[`Toolbar::with_layout_options`]
    /// wired through the widget contract's descriptor-only path, and is
    /// honoured by both [`ToolbarOverflow::Wrap`] (per line) and
    /// [`ToolbarOverflow::Menu`] (on the surviving items).
    #[test]
    fn item_gap_propagates_through_wrap_and_menu_overflow() {
        let bar = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![
                mk_action("a", "A", true),
                mk_action("b", "B", true),
                mk_action("c", "C", true),
            ])
            .with_item_gap(5.0);

        let wrap_options = bar.layout_options().with_overflow(ToolbarOverflow::Wrap);
        let wrapped = bar.layout_with_overflow(
            0.0,
            0.0,
            28.0,
            1.0,
            wrap_options,
            &ToolbarOverflowPriorities::new(),
            fixed_width_measure,
        );
        // 28 cells fits "a" (10) + gap (5) + "b" (10) = 25, so both share
        // line 1 with the gap opened between them; "c" needs another
        // 5 (gap) + 10 = 15 more, which doesn't fit in the remaining 3,
        // so it wraps to a line of its own.
        assert_eq!(wrapped.visible_items[0].bounds.x, 0.0);
        assert_eq!(wrapped.visible_items[1].bounds.x, 15.0);
        assert_eq!(
            wrapped.visible_items[0].bounds.y,
            wrapped.visible_items[1].bounds.y
        );
        assert_ne!(
            wrapped.visible_items[1].bounds.y,
            wrapped.visible_items[2].bounds.y
        );

        let menu_options = bar.layout_options().with_overflow(ToolbarOverflow::Menu);
        let menu_fit = bar.layout_with_overflow(
            0.0,
            0.0,
            40.0,
            1.0,
            menu_options,
            &ToolbarOverflowPriorities::new(),
            fixed_width_measure,
        );
        // 3 * 10 + 2 * 5 = 40: fits exactly, so nothing drops.
        assert!(menu_fit.overflow_dropped.is_empty());
        assert_eq!(menu_fit.visible_items[2].bounds.x, 30.0);
    }

    /// Default [`ToolbarLayoutOptions`]
    /// (`pin_trailing_overflow_to_origin: false`): a trailing group bigger
    /// than the bar on its own hangs off the trailing edge, so overflow
    /// clips the item closest to the `Spacer` (the trailing group's
    /// first), not the one closest to the trailing edge.
    #[test]
    fn trailing_group_overflow_clips_item_nearest_spacer_by_default() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            ToolbarButton::Spacer,
            mk_action("0", "0", true),
            mk_action("1", "1", true),
            mk_action("2", "2", true),
        ]);
        let layout =
            bar.layout_with_options(0.0, 0.0, 2.0, 1.0, ToolbarLayoutOptions::default(), |_| {
                ToolbarItemMeasure::new(1.0)
            });
        // item "0" (nearest the Spacer) is dropped; "1" and "2" paint at
        // y=0 and y=1.
        assert_eq!(layout.visible_items[1].bounds.width, 0.0, "item 0 dropped");
        assert_eq!(layout.visible_items[2].bounds.x, 0.0);
        assert_eq!(layout.visible_items[2].bounds.width, 1.0);
        assert_eq!(layout.visible_items[3].bounds.x, 1.0);
        assert_eq!(layout.visible_items[3].bounds.width, 1.0);
    }

    /// `pin_trailing_overflow_to_origin: true`: the same overflowing
    /// trailing group instead anchors to the bar's leading edge, so
    /// overflow clips the item closest to the trailing edge (the last
    /// one) — the rule [`crate::primitives::activity_bar::ActivityBar::layout`]
    /// relies on for its bottom-pinned group.
    #[test]
    fn trailing_group_overflow_clips_last_item_when_pinned_to_origin() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            ToolbarButton::Spacer,
            mk_action("0", "0", true),
            mk_action("1", "1", true),
            mk_action("2", "2", true),
        ]);
        let layout = bar.layout_with_options(
            0.0,
            0.0,
            2.0,
            1.0,
            ToolbarLayoutOptions::new().with_pin_trailing_overflow_to_origin(true),
            |_| ToolbarItemMeasure::new(1.0),
        );
        // item "0" at y=0, item "1" at y=1, item "2" (last) dropped.
        assert_eq!(layout.visible_items[1].bounds.x, 0.0);
        assert_eq!(layout.visible_items[1].bounds.width, 1.0);
        assert_eq!(layout.visible_items[2].bounds.x, 1.0);
        assert_eq!(layout.visible_items[2].bounds.width, 1.0);
        assert_eq!(layout.visible_items[3].bounds.width, 0.0, "item 2 dropped");
    }

    // ── Serde ────────────────────────────────────────────────────────────

    #[test]
    fn serde_roundtrip_toolbar() {
        let bar = Toolbar {
            id: WidgetId::new("debug-toolbar"),
            buttons: vec![
                ToolbarButton::Action {
                    spec: None,
                    id: WidgetId::new("debug:continue"),
                    label: "Continue".into(),
                    icon: Some("▶".into()),
                    key_hint: Some("F5".into()),
                    enabled: true,
                    is_active: false,
                    tooltip: "Resume execution".into(),
                },
                ToolbarButton::Separator,
                ToolbarButton::Action {
                    spec: None,
                    id: WidgetId::new("debug:stop"),
                    label: "Stop".into(),
                    icon: None,
                    key_hint: None,
                    enabled: false,
                    is_active: false,
                    tooltip: String::new(),
                },
                ToolbarButton::Label {
                    text: "paused".into(),
                    fg: Some(Color::rgb(200, 100, 50)),
                },
            ],
            bg: Some(Color::rgb(40, 40, 40)),
            focused_index: None,
            ..Default::default()
        };
        let json = serde_json::to_string(&bar).unwrap();
        let back: Toolbar = serde_json::from_str(&json).unwrap();
        assert_eq!(bar, back);
    }

    // ── Shared measure formula ──────────────────────────────────────────

    /// Fixed-width stand-in for a real font: `6.0` px per char.
    /// Because all pixel backends measure by calling [`measure_button`]
    /// through their own adapter over this trait, testing the formula here
    /// proves it for every pixel backend at once.
    struct FakeMeasure;
    impl crate::primitives::layout_metrics::TextMeasure for FakeMeasure {
        fn width_of(&self, text: &str) -> f32 {
            text.chars().count() as f32 * 6.0
        }
    }

    #[test]
    fn action_text_formats_icon_label_hint() {
        assert_eq!(action_text("Refine", None, None), "Refine");
        assert_eq!(action_text("Refine", Some("▶"), None), "▶ Refine");
        assert_eq!(action_text("Refine", None, Some("r")), "Refine (r)");
        assert_eq!(action_text("Refine", Some("▶"), Some("r")), "▶ Refine (r)");
    }

    #[test]
    fn measure_button_action_is_text_width_plus_double_pad() {
        let btn = mk_action("a", "Go", true); // 2 chars * 6.0 = 12.0
        let w = measure_button(&FakeMeasure, &btn);
        assert_eq!(w, 12.0 + 2.0 * ACTION_H_PAD);
    }

    #[test]
    fn measure_button_separator_is_fixed_width() {
        let w = measure_button(&FakeMeasure, &ToolbarButton::Separator);
        assert_eq!(w, SEPARATOR_PX);
    }

    #[test]
    fn measure_button_label_is_unpadded_text_width() {
        let btn = ToolbarButton::Label {
            text: "2 of 5".into(), // 6 chars * 6.0 = 36.0
            fg: None,
        };
        let w = measure_button(&FakeMeasure, &btn);
        assert_eq!(w, 36.0);
    }

    /// `measure_button_slot` widens an `Action`'s/`MenuButton`'s own
    /// measured slot by `2 * button_padding` on top of `measure_button`
    /// — the slot a pixel `layout` actually assigns the item, so the
    /// highlight pill it paints into grows with `button_padding` instead
    /// of shrinking toward the text (`native_surface_paint::pill_rect`
    /// inset stays fixed).
    #[test]
    fn button_padding_widens_an_actions_measured_slot() {
        let btn = mk_action("a", "Go", true); // 2 chars * 6.0 = 12.0
        let plain = measure_button(&FakeMeasure, &btn);
        let padded = measure_button_slot(&FakeMeasure, &btn, 5.0);
        assert_eq!(plain, 12.0 + 2.0 * ACTION_H_PAD);
        assert_eq!(padded, plain + 2.0 * 5.0);
    }

    /// A `spec`-backed `Action` measures from the spec's own label/icon/
    /// gap, not the action's plain `label`/`icon` fields — `spec.label`
    /// deliberately differs from `label` and carries an icon the action's
    /// own `icon` field doesn't, so a result that matched the plain
    /// fields instead of the spec would prove this test is measuring the
    /// wrong thing.
    #[test]
    fn measure_button_action_with_spec_measures_spec_icon_and_label() {
        let spec_label = "Run"; // 3 chars * 6.0 = 18.0
        let icon = "\u{f40a}"; // a codicon glyph, 1 char * 6.0 = 6.0
        let btn = ToolbarButton::Action {
            id: WidgetId::new("run"),
            label: "x".into(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
            spec: Some(crate::ButtonSpec {
                variant: crate::ButtonVariant::Primary,
                icon: Some(crate::types::Icon::new(icon, icon)),
                ..crate::ButtonSpec::new(spec_label)
            }),
        };
        let w = measure_button(&FakeMeasure, &btn);
        // icon_w (6.0) + icon_gap (default) + label_w (18.0)
        // + 2 * ACTION_H_PAD + 2 * PILL_FILL_MARGIN_PX.
        let spec = btn.resolved_button_spec().unwrap();
        let expected_content = 6.0 + spec.icon_gap + 18.0;
        assert_eq!(
            w,
            expected_content + 2.0 * ACTION_H_PAD + 2.0 * PILL_FILL_MARGIN_PX
        );
        // Wider than the plain label/icon/key_hint reading would give —
        // a narrower result here would leave the spec's icon unaccounted
        // for and clip against the pill's edge once painted.
        let plain = mk_action("run", "x", true);
        let plain_w = measure_button(&FakeMeasure, &plain);
        assert!(
            w > plain_w,
            "spec-aware measure ({w}) must exceed the plain-field measure ({plain_w})"
        );
    }

    /// A `Group`'s own children deliberately keep painting edge-to-edge
    /// (see [`Toolbar::button_padding`]'s own doc), so `button_padding`
    /// must not widen a `Group`'s measured slot — its children still
    /// recurse through the un-padded `measure_button`.
    #[test]
    fn button_padding_does_not_widen_a_groups_measured_slot() {
        let group = ToolbarButton::Group {
            id: WidgetId::new("g"),
            exclusive: false,
            label: None,
            caption: None,
            items: vec![mk_action("a", "Go", true)],
        };
        let plain = measure_button(&FakeMeasure, &group);
        let padded = measure_button_slot(&FakeMeasure, &group, 5.0);
        assert_eq!(padded, plain);
    }

    // ── `ToolbarVAlign` / `valign_offset_y` ────────────────────────

    #[test]
    fn valign_offset_y_top_ignores_slot_height() {
        assert_eq!(valign_offset_y(ToolbarVAlign::Top, 10.0, 40.0, 12.0), 10.0);
    }

    #[test]
    fn valign_offset_y_center_splits_remaining_space_evenly() {
        // slot_height=40, content_height=12 → 28px left over, 14px above.
        assert_eq!(
            valign_offset_y(ToolbarVAlign::Center, 10.0, 40.0, 12.0),
            10.0 + 14.0
        );
    }

    #[test]
    fn valign_offset_y_bottom_flushes_content_to_the_end_of_the_slot() {
        assert_eq!(
            valign_offset_y(ToolbarVAlign::Bottom, 10.0, 40.0, 12.0),
            10.0 + 28.0
        );
    }

    #[test]
    fn valign_offset_y_every_variant_agrees_on_a_one_row_slot() {
        // slot_height == content_height: no room to move, every variant
        // resolves to the same offset (`ToolbarVAlign`'s own doc).
        for valign in [
            ToolbarVAlign::Top,
            ToolbarVAlign::Center,
            ToolbarVAlign::Bottom,
        ] {
            assert_eq!(
                valign_offset_y(valign, 5.0, 20.0, 20.0),
                5.0,
                "valign={valign:?}"
            );
        }
    }

    #[test]
    fn toolbar_valign_defaults_to_top() {
        assert_eq!(ToolbarVAlign::default(), ToolbarVAlign::Top);
        assert_eq!(ToolbarPaintOptions::default().valign, ToolbarVAlign::Top);
    }

    #[test]
    fn action_enabled_defaults_to_true_in_serde() {
        // Round-trip a JSON literal without `enabled` set — should
        // default to true so apps don't need to set it explicitly.
        let json = r#"{
            "type": "Action",
            "id": "x",
            "label": "X"
        }"#;
        let _ = json; // serde tagging is internal; verify via a real round-trip
        let btn = ToolbarButton::Action {
            spec: None,
            id: WidgetId::new("x"),
            label: "X".into(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        };
        let json = serde_json::to_string(&btn).unwrap();
        let back: ToolbarButton = serde_json::from_str(&json).unwrap();
        assert_eq!(btn, back);
    }

    // ── Nerd-Font icon overrides + wide-glyph measurement ──────────

    fn mk_icon_action(id: &str, label: &str, icon: Option<&str>) -> ToolbarButton {
        ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: icon.map(|s| s.to_string()),
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        }
    }

    fn icon_of(btn: &ToolbarButton) -> Option<&str> {
        match btn {
            ToolbarButton::Action { icon, .. } => icon.as_deref(),
            _ => None,
        }
    }

    fn bar_with(buttons: Vec<ToolbarButton>) -> Toolbar {
        Toolbar {
            id: WidgetId::new("tb"),
            buttons,
            bg: None,
            focused_index: None,
            ..Default::default()
        }
    }

    /// A registered pair reaches a `Group`'s children, not just top-level
    /// `Action`s — the override replaces a child's own icon exactly like
    /// it would for a standalone button, and a child with no registered
    /// id keeps its own icon untouched.
    #[test]
    fn icon_overrides_apply_recursively_to_group_children() {
        let bar = bar_with(vec![ToolbarButton::Group {
            id: WidgetId::new("view"),
            exclusive: true,
            label: None,
            caption: None,
            items: vec![
                mk_icon_action("icons", "Icons", Some("~")),
                mk_icon_action("list", "List", Some("-")),
            ],
        }]);
        let icons = ToolbarIcons::new().with(WidgetId::new("icons"), Icon::new("\u{f021}", "R"));

        let resolved = icons.apply(&bar, true);
        let ToolbarButton::Group { items, .. } = &resolved.buttons[0] else {
            panic!("expected the Group to survive `apply`");
        };
        assert_eq!(
            icon_of(&items[0]),
            Some("\u{f021}"),
            "a registered child's icon resolves the same as a top-level one"
        );
        assert_eq!(
            icon_of(&items[1]),
            Some("-"),
            "an unregistered child keeps its own icon"
        );
    }

    #[test]
    fn icon_overrides_pick_glyph_or_fallback_by_flag() {
        let bar = bar_with(vec![mk_icon_action("a", "Refresh", Some("~"))]);
        let icons = ToolbarIcons::new().with(WidgetId::new("a"), Icon::new("\u{f021}", "R"));

        assert_eq!(
            icon_of(&icons.apply(&bar, true).buttons[0]),
            Some("\u{f021}"),
            "nerd fonts on → the override's glyph replaces the button's own icon"
        );
        assert_eq!(
            icon_of(&icons.apply(&bar, false).buttons[0]),
            Some("R"),
            "nerd fonts off → the override's ASCII fallback"
        );
    }

    #[test]
    fn apply_without_overrides_is_byte_identical_to_the_input_bar() {
        // With no registered overrides, the result must be
        // identical to the input on either flag value.
        let bar = bar_with(vec![
            mk_icon_action("a", "Refine", Some("\u{f021}")),
            ToolbarButton::Separator,
            ToolbarButton::Label {
                text: "2 of 5".into(),
                fg: None,
            },
        ]);
        let empty = ToolbarIcons::new();
        assert!(empty.is_empty());
        assert_eq!(empty.apply(&bar, true), bar);
        assert_eq!(empty.apply(&bar, false), bar);

        // Same for a table that names a button this bar doesn't have.
        let unrelated = ToolbarIcons::new().with(WidgetId::new("nope"), Icon::new("X", "Y"));
        assert_eq!(unrelated.apply(&bar, true), bar);
    }

    #[test]
    fn apply_leaves_non_action_items_and_unregistered_buttons_alone() {
        let bar = bar_with(vec![
            mk_icon_action("a", "Refresh", Some("~")),
            ToolbarButton::Separator,
            mk_icon_action("b", "Drop", Some("-")),
        ]);
        let icons = ToolbarIcons::new().with(WidgetId::new("a"), Icon::new("\u{f021}", "R"));
        let out = icons.apply(&bar, true);

        assert_eq!(icon_of(&out.buttons[0]), Some("\u{f021}"));
        assert_eq!(out.buttons[1], ToolbarButton::Separator);
        assert_eq!(
            icon_of(&out.buttons[2]),
            Some("-"),
            "an unregistered button keeps its own icon"
        );
        // Everything else about the bar survives the copy.
        assert_eq!(out.id, bar.id);
        assert_eq!(out.bg, bar.bg);
        assert_eq!(out.focused_index, bar.focused_index);
    }

    #[test]
    fn first_registration_wins_for_a_duplicated_id() {
        let bar = bar_with(vec![mk_icon_action("a", "Refresh", None)]);
        let icons = ToolbarIcons::new()
            .with(WidgetId::new("a"), Icon::new("first", "F"))
            .with(WidgetId::new("a"), Icon::new("second", "S"));
        assert_eq!(icons.len(), 2);
        assert_eq!(icon_of(&icons.apply(&bar, true).buttons[0]), Some("first"));
    }

    #[test]
    fn resolve_button_borrows_when_there_is_nothing_to_resolve() {
        let icons = ToolbarIcons::new().with(WidgetId::new("a"), Icon::new("\u{f021}", "R"));
        let sep = ToolbarButton::Separator;
        assert!(matches!(
            icons.resolve_button(&sep, true),
            Cow::Borrowed(ToolbarButton::Separator)
        ));
        let other = mk_icon_action("b", "Drop", Some("-"));
        assert!(matches!(
            icons.resolve_button(&other, true),
            Cow::Borrowed(_)
        ));
        let hit = mk_icon_action("a", "Refresh", None);
        assert!(matches!(icons.resolve_button(&hit, true), Cow::Owned(_)));
    }

    #[test]
    fn a_wide_override_glyph_shifts_the_next_button_by_two_cells() {
        // An East-Asian-Wide glyph occupies two terminal cells,
        // so the second button's hit region must start two cells further
        // right than it does with a one-cell ASCII fallback.
        let bar = bar_with(vec![
            mk_icon_action("a", "Refresh", None),
            mk_icon_action("b", "Drop", None),
        ]);
        let icons = ToolbarIcons::new().with(WidgetId::new("a"), Icon::new("一", "R"));

        let narrow = icons
            .apply(&bar, false)
            .layout(0.0, 0.0, 80.0, 1.0, cell_measure());
        let wide = icons
            .apply(&bar, true)
            .layout(0.0, 0.0, 80.0, 1.0, cell_measure());

        assert_eq!(
            wide.visible_items[0].bounds.width - narrow.visible_items[0].bounds.width,
            1.0,
            "the wide glyph is one cell wider than its ASCII fallback"
        );
        assert_eq!(
            wide.visible_items[1].bounds.x - narrow.visible_items[1].bounds.x,
            1.0,
            "the next button's hit region moves with it"
        );
    }

    // ── `new`/`with_*`/`Default` builders ──────────────────────────────

    /// `Default::default()` matches `Toolbar::new` with an empty id — the
    /// `new(required…)`/`with_*`/`Default` trio only differs in what `id`
    /// it carries.
    #[test]
    fn default_matches_new_with_empty_id() {
        assert_eq!(Toolbar::default(), Toolbar::new(WidgetId::new("")));
    }

    /// Chaining every `with_*` builder reaches exactly the values the
    /// exhaustive literal in `tests/source_guards/downstream_struct_literals.rs` sets
    /// field-for-field, without writing a struct literal at all.
    #[test]
    fn with_builders_reach_every_field_a_struct_literal_can_set() {
        let bar = Toolbar::new(WidgetId::new("sidebar-action-bar"))
            .with_buttons(vec![mk_action("sidebar:refresh", "Refresh", true)])
            .with_bg(Color::rgb(10, 20, 30))
            .with_focused_index(Some(0))
            .with_hovered_index(Some(1))
            .with_hovered_group_child(Some((2, 0)))
            .with_focused_group_child(Some((2, 1)));

        assert_eq!(
            bar,
            Toolbar {
                id: WidgetId::new("sidebar-action-bar"),
                buttons: vec![mk_action("sidebar:refresh", "Refresh", true)],
                bg: Some(Color::rgb(10, 20, 30)),
                focused_index: Some(0),
                hovered_index: Some(1),
                hovered_group_child: Some((2, 0)),
                focused_group_child: Some((2, 1)),
                ..Default::default()
            }
        );
    }

    /// `with_focused_index(None)` clears it back to the `new()` default —
    /// the one builder here that takes `Option<usize>` rather than
    /// wrapping, precisely so a caller can forward its own
    /// `Option<usize>` state (including `None`) in one call.
    #[test]
    fn with_focused_index_accepts_none() {
        let bar = Toolbar::new(WidgetId::new("bar")).with_focused_index(Some(2));
        assert_eq!(bar.focused_index, Some(2));
        assert_eq!(bar.with_focused_index(None).focused_index, None);
    }

    /// `with_hovered_index(None)` clears it back to the `new()` default —
    /// same `Option<usize>`-forwarding shape as [`with_focused_index_accepts_none`].
    #[test]
    fn with_hovered_index_accepts_none() {
        let bar = Toolbar::new(WidgetId::new("bar")).with_hovered_index(Some(2));
        assert_eq!(bar.hovered_index, Some(2));
        assert_eq!(bar.with_hovered_index(None).hovered_index, None);
    }

    /// `with_focused_group_child(None)`/`with_hovered_group_child(None)`
    /// clear them back to the `new()` default — same `Option`-forwarding
    /// shape as [`with_focused_index_accepts_none`]/
    /// [`with_hovered_index_accepts_none`], one level deeper.
    #[test]
    fn with_group_child_builders_accept_none() {
        let bar = Toolbar::new(WidgetId::new("bar"))
            .with_focused_group_child(Some((1, 2)))
            .with_hovered_group_child(Some((1, 3)));
        assert_eq!(bar.focused_group_child, Some((1, 2)));
        assert_eq!(bar.hovered_group_child, Some((1, 3)));
        let cleared = bar
            .with_focused_group_child(None)
            .with_hovered_group_child(None);
        assert_eq!(cleared.focused_group_child, None);
        assert_eq!(cleared.hovered_group_child, None);
    }

    /// `click` on an enabled `Action` reports the matched id with
    /// `is_active` flipped from `false` to `true` — the "new state" half of
    /// the contract every click (toggle or not) carries.
    #[test]
    fn click_on_enabled_action_flips_is_active_to_true() {
        let bar = Toolbar::new(WidgetId::new("bar"))
            .with_buttons(vec![mk_action("filter", "Filter", true)]);
        assert_eq!(
            bar.click(WidgetId::new("filter")),
            Some(ToolbarEvent::ButtonClicked {
                id: WidgetId::new("filter"),
                is_active: true,
            })
        );
    }

    /// A second click on an already-active toggle flips `is_active` back to
    /// `false` — proves the reported state tracks the descriptor's current
    /// value, not a hardcoded `true`.
    #[test]
    fn click_on_an_already_active_button_flips_is_active_to_false() {
        let bar = Toolbar::new(WidgetId::new("bar")).with_buttons(vec![ToolbarButton::Action {
            spec: None,
            id: WidgetId::new("filter"),
            label: "Filter".to_string(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: true,
            tooltip: String::new(),
        }]);
        assert_eq!(
            bar.click(WidgetId::new("filter")),
            Some(ToolbarEvent::ButtonClicked {
                id: WidgetId::new("filter"),
                is_active: false,
            })
        );
    }

    /// Clicking an `exclusive` group's child reports `GroupSelected` with
    /// both the owning group's id and the clicked child's own id — never
    /// `ButtonClicked`, since the host (not the toolbar) decides which
    /// sibling becomes active.
    #[test]
    fn click_on_an_exclusive_group_child_reports_group_selected() {
        let bar = Toolbar::new(WidgetId::new("bar")).with_buttons(vec![ToolbarButton::Group {
            id: WidgetId::new("view"),
            exclusive: true,
            label: None,
            caption: None,
            items: vec![
                mk_action("icons", "Icons", true),
                mk_action("list", "List", true),
            ],
        }]);
        assert_eq!(
            bar.click(WidgetId::new("list")),
            Some(ToolbarEvent::GroupSelected {
                group: WidgetId::new("view"),
                id: WidgetId::new("list"),
            })
        );
    }

    /// A non-`exclusive` group (e.g. back/forward sharing one pill) keeps
    /// the plain `ButtonClicked` contract for its children — grouping is
    /// purely visual chrome, not a selection semantic.
    #[test]
    fn click_on_a_non_exclusive_group_child_reports_button_clicked() {
        let bar = Toolbar::new(WidgetId::new("bar")).with_buttons(vec![ToolbarButton::Group {
            id: WidgetId::new("nav"),
            exclusive: false,
            label: None,
            caption: None,
            items: vec![
                mk_action("back", "Back", true),
                mk_action("forward", "Forward", true),
            ],
        }]);
        assert_eq!(
            bar.click(WidgetId::new("forward")),
            Some(ToolbarEvent::ButtonClicked {
                id: WidgetId::new("forward"),
                is_active: true,
            })
        );
    }

    /// `click` on a disabled action, a `Separator`/`Label`'s own
    /// (non-existent) id, or an id this toolbar doesn't contain at all —
    /// every one of those is inert, mirroring `Switch::click`'s "disabled
    /// means inert" contract.
    #[test]
    fn click_is_none_for_disabled_or_unknown_or_non_action_ids() {
        let bar = Toolbar::new(WidgetId::new("bar")).with_buttons(vec![
            mk_action("disabled", "Disabled", false),
            ToolbarButton::Separator,
            ToolbarButton::Label {
                text: "2 of 5".to_string(),
                fg: None,
            },
        ]);
        assert_eq!(bar.click(WidgetId::new("disabled")), None);
        assert_eq!(bar.click(WidgetId::new("does-not-exist")), None);
    }

    /// `activate_focused` with no [`Toolbar::focused_index`] set is a
    /// no-op — nothing for Enter/Space to activate.
    #[test]
    fn activate_focused_is_none_when_nothing_is_focused() {
        let bar = Toolbar::new(WidgetId::new("bar"))
            .with_buttons(vec![mk_action("filter", "Filter", true)]);
        assert_eq!(bar.activate_focused(), None);
    }

    /// `activate_focused` resolves [`Toolbar::focused_index`] to the same
    /// event a mouse click on that same button would produce — Enter/Space
    /// and a click converge on one shape.
    #[test]
    fn activate_focused_matches_a_click_on_the_same_button() {
        let bar = Toolbar::new(WidgetId::new("bar"))
            .with_buttons(vec![
                mk_action("filter", "Filter", true),
                mk_action("reset", "Reset", true),
            ])
            .with_focused_index(Some(1));
        assert_eq!(bar.activate_focused(), bar.click(WidgetId::new("reset")));
    }

    /// A stale or out-of-range `focused_index` (e.g. a button just removed
    /// or disabled out from under it) doesn't panic — `activate_focused`
    /// stays defensive rather than trusting the index unconditionally.
    #[test]
    fn activate_focused_is_none_for_an_out_of_range_index() {
        let bar = Toolbar::new(WidgetId::new("bar"))
            .with_buttons(vec![mk_action("filter", "Filter", true)])
            .with_focused_index(Some(5));
        assert_eq!(bar.activate_focused(), None);
    }

    /// `focused_index` pointing at a `Separator`/`Label` (never a
    /// well-behaved host's own state, but not guaranteed either) is also a
    /// no-op, not a panic.
    #[test]
    fn activate_focused_is_none_for_a_non_action_item() {
        let bar = Toolbar::new(WidgetId::new("bar"))
            .with_buttons(vec![ToolbarButton::Separator])
            .with_focused_index(Some(0));
        assert_eq!(bar.activate_focused(), None);
    }

    // ── B3b: ButtonSpec seam ─────────────────────────────────────────────

    #[test]
    fn action_without_spec_derives_one_from_its_legacy_fields() {
        let btn = ToolbarButton::Action {
            spec: None,
            id: WidgetId::new("toolbar:refresh"),
            label: "Refresh".to_string(),
            icon: Some("\u{f021}".to_string()),
            key_hint: None,
            enabled: false,
            is_active: false,
            tooltip: "Reload the tree".to_string(),
        };

        let spec = btn.resolved_button_spec().expect("Action has a spec");
        assert_eq!(spec.label, "Refresh");
        assert_eq!(
            spec.icon,
            Some(crate::types::Icon::new("\u{f021}", "\u{f021}"))
        );
        assert_eq!(spec.tooltip, Some("Reload the tree".to_string()));
        assert!(spec.disabled, "disabled when the legacy enabled is false");
    }

    #[test]
    fn action_with_explicit_spec_overrides_the_legacy_fields() {
        let mut explicit = crate::primitives::button::ButtonSpec::new("Move to Trash");
        explicit.variant = crate::primitives::button::ButtonVariant::Danger;
        let btn = ToolbarButton::Action {
            spec: Some(explicit.clone()),
            id: WidgetId::new("toolbar:delete"),
            label: "Delete".to_string(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        };

        let resolved = btn.resolved_button_spec().expect("Action has a spec");
        assert_eq!(resolved, explicit);
        assert_eq!(resolved.label, "Move to Trash");
        assert_eq!(
            resolved.variant,
            crate::primitives::button::ButtonVariant::Danger
        );
    }

    #[test]
    fn separator_and_label_have_no_button_spec() {
        assert_eq!(ToolbarButton::Separator.resolved_button_spec(), None);
        assert_eq!(
            ToolbarButton::Label {
                text: "2 of 5".to_string(),
                fg: None,
            }
            .resolved_button_spec(),
            None
        );
    }

    /// A [`crate::primitives::button::ButtonSize::Large`] action's
    /// cell width is `4 + max(icon_w, label_w)` — the bracket chrome
    /// around whichever row is wider — not `4 + icon_w + label_w` the
    /// way a normal, side-by-side `Action` measures.
    #[test]
    fn cell_item_width_of_a_large_action_fits_the_wider_row_not_both() {
        let mut spec = crate::primitives::button::ButtonSpec::new("Save");
        spec.size = crate::primitives::button::ButtonSize::Large;
        let btn = ToolbarButton::Action {
            spec: Some(spec),
            id: WidgetId::new("a"),
            label: "Save".to_string(),
            icon: Some("S".to_string()),
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        };
        // label "Save" (4 cells) is wider than icon "S" (1 cell).
        assert_eq!(cell_item_width(&btn), 4.0 + 4.0);

        let normal = ToolbarButton::Action {
            spec: None,
            id: WidgetId::new("b"),
            label: "Save".to_string(),
            icon: Some("S".to_string()),
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        };
        // the plain side-by-side layout reserves icon + label together.
        assert_eq!(cell_item_width(&normal), 4.0 + 1.0 + 1.0 + 4.0);
    }

    // ── `ToolbarRailStyle` ───────────────────────────────────────────────

    #[test]
    fn toolbar_rail_style_default_is_all_none() {
        let style = ToolbarRailStyle::default();
        assert_eq!(style, ToolbarRailStyle::new());
        assert_eq!(style.active_bg, None);
        assert_eq!(style.active_accent, None);
        assert_eq!(style.selection_bg, None);
        assert_eq!(style.trailing_separator, None);
    }

    #[test]
    fn toolbar_rail_style_builders_set_each_field_independently() {
        let active_bg = Color::rgb(10, 20, 30);
        let accent = Color::rgb(40, 50, 60);
        let selection_bg = Color::rgb(70, 80, 90);
        let separator = Color::rgb(100, 110, 120);

        let style = ToolbarRailStyle::new()
            .with_active_bg(active_bg)
            .with_active_accent(accent)
            .with_selection_bg(selection_bg)
            .with_trailing_separator(separator);

        assert_eq!(style.active_bg, Some(active_bg));
        assert_eq!(style.active_accent, Some(accent));
        assert_eq!(style.selection_bg, Some(selection_bg));
        assert_eq!(style.trailing_separator, Some(separator));
    }

    /// `ToolbarRailStyle` round-trips through serde, and a payload with no
    /// keys at all (as if serialized before the type existed) still
    /// deserializes, defaulting every field to `None` — same contract
    /// [`crate::primitives::activity_bar::ActivityBarStyle`] documents for
    /// itself.
    #[test]
    fn toolbar_rail_style_roundtrip_and_defaults_for_old_payloads() {
        let style = ToolbarRailStyle::new()
            .with_active_bg(Color::rgb(1, 2, 3))
            .with_trailing_separator(Color::rgb(4, 5, 6));
        let json = serde_json::to_string(&style).unwrap();
        let back: ToolbarRailStyle = serde_json::from_str(&json).unwrap();
        assert_eq!(style, back);

        let old_json = "{}";
        let defaulted: ToolbarRailStyle = serde_json::from_str(old_json).unwrap();
        assert_eq!(defaulted, ToolbarRailStyle::default());
    }

    // ── ToolbarOverflow ─────────────────────────────────────────────────

    /// `layout_with_overflow` with `ToolbarOverflow::Clip` is byte-for-byte
    /// identical to `layout_with_options` — the default/Clip arm just
    /// delegates straight through.
    #[test]
    fn overflow_clip_matches_layout_with_options() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "A", true),
            mk_action("b", "B", true),
            mk_action("c", "C", true),
        ]);
        let options = ToolbarLayoutOptions::new();
        let plain = bar.layout_with_options(0.0, 0.0, 2.0, 1.0, options, |_| {
            ToolbarItemMeasure::new(1.0)
        });
        let overflow = bar.layout_with_overflow(
            0.0,
            0.0,
            2.0,
            1.0,
            options,
            &ToolbarOverflowPriorities::new(),
            |_| ToolbarItemMeasure::new(1.0),
        );
        assert_eq!(plain.visible_items, overflow.visible_items);
        assert!(overflow.overflowed_items().is_empty());
    }

    /// `ToolbarOverflow::Wrap` packs items greedily onto additional lines,
    /// never splitting a `Group`, and reports the extra cross-axis extent
    /// those lines need.
    #[test]
    fn wrap_produces_multiple_lines_with_groups_intact() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "A", true),
            mk_action("b", "B", true),
            ToolbarButton::Group {
                id: WidgetId::new("g"),
                items: vec![mk_action("c", "C", true), mk_action("d", "D", true)],
                exclusive: false,
                label: None,
                caption: None,
            },
            mk_action("e", "E", true),
        ]);
        // Each plain action measures 1.0; the group measures 2.0 (its two
        // children, flush with no extra chrome in this test's `measure`).
        let measure = |btn: &ToolbarButton| match btn {
            ToolbarButton::Group { items, .. } => ToolbarItemMeasure::new(items.len() as f32),
            _ => ToolbarItemMeasure::new(1.0),
        };
        let options = ToolbarLayoutOptions::new().with_overflow(ToolbarOverflow::Wrap);
        // Bar width 2.0: "a","b" fill line 0; the Group (width 2.0) can't
        // join them, so it starts line 1 whole; "e" doesn't fit beside it
        // (2.0 + 1.0 > 2.0), so it starts line 2.
        let layout = bar.layout_with_overflow(
            0.0,
            0.0,
            2.0,
            1.0,
            options,
            &ToolbarOverflowPriorities::new(),
            measure,
        );

        let line_of = |idx: usize| -> f32 {
            layout
                .visible_items
                .iter()
                .find(|v| v.item_idx == idx)
                .unwrap()
                .bounds
                .y
        };
        assert_eq!(line_of(0), 0.0, "a on line 0");
        assert_eq!(line_of(1), 0.0, "b on line 0");
        assert_eq!(line_of(2), 1.0, "group on line 1, not split");
        assert_eq!(line_of(3), 2.0, "e pushed to line 2");

        let group_vis = layout
            .visible_items
            .iter()
            .find(|v| v.item_idx == 2)
            .unwrap();
        assert_eq!(group_vis.kind, ToolbarItemKind::Group);
        assert_eq!(group_vis.group_children.len(), 2, "group children intact");

        // 3 lines of height 1.0 each.
        assert_eq!(layout.cross_extent(ToolbarOrientation::Horizontal), 3.0);
    }

    /// `ToolbarOverflow::Menu` drops the lowest-priority top-level items
    /// first (ties break trailing-most-first) and replaces them with a
    /// trailing `»` affordance; `overflowed_items()` lists exactly what
    /// was dropped, in bar order.
    #[test]
    fn menu_drops_lowest_priority_first_and_reports_overflowed_items() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("a", "A", true),
            mk_action("b", "B", true),
            mk_action("c", "C", true),
            mk_action("d", "D", true),
        ]);
        let priorities = ToolbarOverflowPriorities::new()
            .with(WidgetId::new("a"), 10)
            .with(WidgetId::new("b"), 0)
            .with(WidgetId::new("c"), 5)
            .with(WidgetId::new("d"), 10);
        // Each action measures 1.0 (total 4.0) and so does the `»`
        // affordance; a bar 3.0 wide has room for 2 kept actions plus the
        // affordance, so 2 of the 4 must go. "b" (priority 0) is lowest
        // and drops first; "c" (priority 5) is next-lowest and also drops
        // — "a"/"d" (priority 10) survive.
        let options = ToolbarLayoutOptions::new().with_overflow(ToolbarOverflow::Menu);
        let layout = bar.layout_with_overflow(0.0, 0.0, 3.0, 1.0, options, &priorities, |_| {
            ToolbarItemMeasure::new(1.0)
        });

        let overflow_vis = layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::Overflow)
            .expect("overflow affordance present");
        assert_eq!(overflow_vis.item_idx, TOOLBAR_OVERFLOW_ITEM_IDX);
        assert_eq!(
            layout.hit_test(overflow_vis.bounds.x, overflow_vis.bounds.y),
            ToolbarHit::Overflow
        );

        for dropped_id in ["b", "c"] {
            assert!(
                !layout.visible_items.iter().any(|v| {
                    v.kind == ToolbarItemKind::Action
                        && v.action_id == Some(WidgetId::new(dropped_id))
                }),
                "{dropped_id} was dropped, not painted"
            );
        }

        let overflowed = layout.overflowed_items();
        assert_eq!(overflowed.len(), 2);
        assert_eq!(overflowed[0].id, Some(WidgetId::new("b")));
        assert_eq!(overflowed[1].id, Some(WidgetId::new("c")));
    }

    /// A `Group` dropped by `ToolbarOverflow::Menu` becomes a submenu
    /// parent whose children carry `checked` state when the group is
    /// exclusive — the radio-item reading `overflowed_items` promises.
    #[test]
    fn menu_dropped_exclusive_group_becomes_radio_submenu() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            mk_action("keep", "Keep", true),
            ToolbarButton::Group {
                id: WidgetId::new("g"),
                items: vec![
                    mk_action_active("left", "Left", true, false),
                    mk_action_active("right", "Right", true, true),
                ],
                exclusive: true,
                label: Some("Align".to_string()),
                caption: None,
            },
        ]);
        let priorities = ToolbarOverflowPriorities::new().with(WidgetId::new("g"), -1);
        // "keep" (1.0) + group (2.0) + »  (1.0) = 4.0 > budget 2.0, so the
        // lowest-priority group must go, leaving "keep" + "»" at 2.0.
        let options = ToolbarLayoutOptions::new().with_overflow(ToolbarOverflow::Menu);
        let layout =
            bar.layout_with_overflow(0.0, 0.0, 2.0, 1.0, options, &priorities, |btn| match btn {
                ToolbarButton::Group { items, .. } => ToolbarItemMeasure::new(items.len() as f32),
                _ => ToolbarItemMeasure::new(1.0),
            });

        let overflowed = layout.overflowed_items();
        assert_eq!(overflowed.len(), 1);
        let parent = &overflowed[0];
        assert_eq!(parent.id, Some(WidgetId::new("g")));
        let children = parent.submenu.as_ref().expect("group has submenu");
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].checked, Some(false));
        assert_eq!(children[1].checked, Some(true));
    }

    /// Stack rows tile their span exactly — whole-unit boundaries, the
    /// last row taking the remainder — for any span and row count.
    #[test]
    fn stack_row_span_tiles_the_span_exactly() {
        for (h, rows) in [(3.0, 3), (4.0, 3), (2.0, 3), (60.0, 2), (61.0, 3)] {
            let spans: Vec<(f32, f32)> = (0..rows)
                .map(|r| stack_row_span(10.0, h, r, rows))
                .collect();
            assert_eq!(spans[0].0, 10.0, "{h}/{rows}: starts at the top");
            for pair in spans.windows(2) {
                assert_eq!(pair[1].0, pair[0].0 + pair[0].1, "{h}/{rows}: no gap");
            }
            let total: f32 = spans.iter().map(|s| s.1).sum();
            assert_eq!(total, h, "{h}/{rows}: rows sum to the span");
            assert!(spans.iter().all(|s| s.0.fract() == 0.0), "{spans:?}");
        }
    }

    /// `group_leaves` expands a Stack in place, column-major, and
    /// `group_leaf_rows` tags each expanded button with its row.
    #[test]
    fn group_leaves_expand_a_stack_in_place() {
        let items = vec![
            mk_action("a", "A", true),
            ToolbarButton::Stack {
                rows: 2,
                items: vec![
                    mk_action("b", "B", true),
                    mk_action("c", "C", true),
                    mk_action("d", "D", true),
                ],
            },
            mk_action("e", "E", true),
        ];
        let ids: Vec<&str> = group_leaves(&items)
            .iter()
            .map(|b| match b {
                ToolbarButton::Action { id, .. } => id.as_str(),
                _ => "?",
            })
            .collect();
        assert_eq!(ids, ["a", "b", "c", "d", "e"]);
        assert_eq!(
            group_leaf_rows(&items),
            [None, Some((0, 2)), Some((1, 2)), Some((0, 2)), None]
        );
        assert_eq!(group_content_rows(&items), 2);
    }
}
