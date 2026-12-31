//! `CellGrid` primitive: a spreadsheet-style grid of cells with letter
//! column headers, numbered row headers, frozen leading rows/columns, and
//! a rectangular cell selection — descriptor, layout, hit-testing, plus
//! the [`crate::primitive::Primitive`] impl near the bottom of this
//! module that wires it through [`crate::backend::DrawsPrimitives::draw_primitive`]:
//! TUI paints real content via [`crate::primitive::Primitive::paint_cells`]
//! → this module's own `paint_cells`, and GTK/macOS/Win paint through
//! [`crate::primitive::Primitive::paint`] → this module's own
//! `native_surface_paint`, reusing
//! [`crate::primitives::data_table::DataTable`]'s own alignment/ellipsis
//! text helpers rather than forking them — the same "extend, don't fork"
//! rule [`crate::primitives::tree_table::TreeTable`] already follows for
//! its own cell text.
//!
//! # The grid only presents
//!
//! Cell text arrives already formatted from the app or the engine behind
//! it (e.g. `"$1,200.50"`) — [`CellGrid`] never parses or computes a
//! value. It owns geometry, the cursor, selection and (once a backend
//! paints it) editing UI, and reports what the user did; formatting and
//! computation stay the app's job.
//!
//! # Edit modes
//!
//! An in-cell edit runs in one of two keyboard modes, which the host
//! picks with [`CellGrid::edit_mode`] when it seeds
//! [`CellGrid::editing`]. In [`CellEditMode::Enter`] — the default, how
//! a spreadsheet behaves when the user simply types over a cell — every
//! arrow key commits the edit and moves the grid cursor. In
//! [`CellEditMode::Edit`] — what F2, a double-click or a formula-bar
//! click starts — Left and Right move the caret inside the text instead
//! (Shift extends the text selection), while Up, Down, Enter, Tab and
//! Escape still commit or cancel exactly as they do in `Enter` mode.
//! Home and End move the caret in both modes. F2 pressed *during* an
//! edit is never consumed: the grid answers [`crate::Handled::Ignored`]
//! so it bubbles to the host, whose own key handling is what switches
//! `edit_mode` between the two.
//!
//! # `cells` is a viewport-sized window, not the whole sheet
//!
//! [`CellGrid::row_count`]/[`CellGrid::col_count`] describe the full
//! sheet — they drive row-number/column-letter headers and the
//! scrollbar's content extent — but [`CellGrid::cells`] only ever holds
//! the cells a caller actually needs to paint this frame: the frozen
//! rows/columns plus whatever the current scroll position brings into
//! view. A caller first resolves [`crate::Primitive::layout`] (which needs none
//! of `cells`' contents, only the row/column counts and sizes) to learn
//! exactly which absolute rows and columns are visible — [`CellGridLayout::rows`]
//! and [`CellGridLayout::cols`], in the same frozen-then-scrolled order
//! `cells` is indexed in — and then fills `cells[r][c]` from
//! `rows[r]`/`cols[c]`'s absolute indices. This mirrors
//! [`crate::primitives::tree_table::TreeTable::tree`] being parallel to
//! (rather than a copy of) its row data, just windowed instead of
//! flattened.
//!
//! # Two-axis virtualisation: `cells_window` + `CellsRequested`
//!
//! A list, tree, table or text display windows its rows the same way
//! under other names — see [`crate::behaviour::row_window`] for the
//! mapping between `loaded_row_start`/`row_count`/`CellsRequested` and
//! `items_window`/[`crate::UiEvent::RowsRequested`].
//!
//! [`CellGrid::cells_window`] reports exactly what absolute block of the
//! sheet the scrolled (non-frozen) portion of [`CellGrid::cells`]
//! currently covers, as a [`CellsWindow`] — computed from
//! [`CellGrid::frozen_rows`]/[`CellGrid::frozen_cols`]/
//! [`CellGrid::loaded_row_start`]/[`CellGrid::loaded_col_start`] plus
//! `cells`' own shape. `loaded_row_start`/`loaded_col_start` are set by
//! whichever caller filled `cells` and are deliberately **independent**
//! of [`CellGrid::row_scroll`]/[`CellGrid::col_scroll`]: they record
//! where the supplied payload came from, not where the viewport
//! currently is, so a scroll that outruns what's loaded is still
//! detectable (see [`CellGrid::cells_requested`]'s doc for why collapsing
//! the two into one scroll-derived quantity defeats the whole check).
//! [`CellGrid::cells_requested`] compares that window against a resolved
//! [`CellGridLayout`]'s own visible rows/columns and, when the loaded
//! window doesn't cover what the viewport needs (a fresh scroll, a jump,
//! or a resize that grew the viewport), returns a
//! [`CellGridEvent::CellsRequested`] naming the exact absolute block —
//! `row_start`/`col_start`/`rows`/`cols` — the app should supply next.
//! [`CellGrid::row_count`]/[`CellGrid::col_count`] (the sheet totals)
//! never change size with the loaded block, so the header strips and any
//! scrollbar built from [`crate::Primitive::layout`] stay anchored to the real
//! sheet extent regardless of how small a window the app currently has
//! loaded.

use crate::event::{Key, MouseButton, NamedKey, Point, Rect, UiEvent};
use crate::interactive::{
    EventCx, FocusSpec, Interactive, KeyEvent, PointerKind, RoutedEvent, WidgetAction,
};
use crate::primitives::data_table::ColumnAlign;
use crate::types::{Color, Modifiers, WidgetId};
use crate::Handled;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[cfg(feature = "tui")]
pub(crate) mod paint_cells;

pub(crate) mod keymap_edit;
pub use keymap_edit::{CellEditKeymap, KeymapEditSlot};

fn default_true() -> bool {
    true
}

/// [`CellGrid::default_row_height`]'s wire default when omitted — matches
/// [`CellGrid::new`], and is never actually read by a descriptor that sets
/// [`CellGrid::row_height`] instead (see that field's doc).
fn default_row_height_native() -> f32 {
    1.0
}

/// [`CellGrid::default_col_width`]'s wire default when omitted — see
/// [`default_row_height_native`].
fn default_col_width_native() -> f32 {
    8.0
}

/// Horizontal alignment for one cell's text.
///
/// `#[non_exhaustive]` so a future variant can land without breaking an
/// external exhaustive `match` — see `CLAUDE.md`'s *Downstream consumers*
/// section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum CellAlign {
    Left,
    Center,
    Right,
    /// Right-align text that [`looks_numeric`] — the spreadsheet default
    /// for an unstyled cell. See [`CellAlign::resolve`].
    #[default]
    General,
}

impl CellAlign {
    /// Resolve to a concrete [`ColumnAlign`] (reused rather than forked —
    /// it already has exactly the three concrete alignments a painter
    /// needs) given this cell's own text. `Left`/`Center`/`Right` pass
    /// straight through; `General` right-aligns when [`looks_numeric`]
    /// and left-aligns otherwise.
    #[must_use]
    pub fn resolve(self, text: &str) -> ColumnAlign {
        match self {
            CellAlign::Left => ColumnAlign::Left,
            CellAlign::Center => ColumnAlign::Center,
            CellAlign::Right => ColumnAlign::Right,
            CellAlign::General => {
                if looks_numeric(text) {
                    ColumnAlign::Right
                } else {
                    ColumnAlign::Left
                }
            }
        }
    }
}

/// Loose "does this already-formatted text read as a number" heuristic
/// for [`CellAlign::General`] — not a parser: the grid never computes a
/// value from `text`, it only decides which way to lean the glyphs.
/// Strips a single optional currency symbol, thousands separators, a
/// trailing `%`, and `(...)` accounting-negative parens, then requires
/// what's left to be digits with at most one decimal point and an
/// optional leading `-`.
#[must_use]
fn looks_numeric(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let t = t.strip_prefix(['$', '€', '£', '¥']).unwrap_or(t);
    let t = t.strip_suffix('%').unwrap_or(t);
    let t = t
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(t);
    let t = t.strip_prefix('-').unwrap_or(t);
    let t = t.replace(',', "");
    !t.is_empty()
        && t.matches('.').count() <= 1
        && t.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Optional visual overrides for one [`Cell`]. Every field defaults to
/// "inherit the theme/column default" when `None`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CellStyle {
    #[serde(default)]
    pub bold: Option<bool>,
    #[serde(default)]
    pub italic: Option<bool>,
    #[serde(default)]
    pub underline: Option<bool>,
    #[serde(default)]
    pub fg: Option<Color>,
    #[serde(default)]
    pub bg: Option<Color>,
    /// `None` behaves exactly like `Some(CellAlign::General)` — see
    /// [`CellAlign::resolve`].
    #[serde(default)]
    pub align: Option<CellAlign>,
}

impl CellStyle {
    /// This style's effective alignment for `text` — `align`'s own
    /// [`CellAlign::resolve`] when set, [`CellAlign::General`]'s when not.
    #[must_use]
    pub fn effective_align(&self, text: &str) -> ColumnAlign {
        self.align.unwrap_or_default().resolve(text)
    }
}

/// What a [`Cell`] behaves and paints as — see [`Cell::kind`].
///
/// `#[non_exhaustive]` so a future variant can land without breaking an
/// external exhaustive `match` — see `CLAUDE.md`'s *Downstream
/// consumers* section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum CellKind {
    /// Plain already-formatted text — [`Cell::text`] painted as-is. The
    /// default.
    #[default]
    Text,
    /// A boolean toggle — Bruno's/VS Code's checkbox column. Paints a
    /// real checkbox on a pixel backend and `[x]`/`[ ]` on TUI, through
    /// the same per-kind control painter a label-less [`crate::Checkbox`]
    /// uses (`crate::primitives::form::paint_bare_field_pixels`/
    /// `cell_paint::paint_bare_field` with [`crate::primitives::form::FieldKind::Toggle`]),
    /// so the two can't drift apart. A click or Space flips `checked` and
    /// reports [`CellGridEvent::CellToggled`] instead of starting an edit
    /// — [`CellGrid::edit_on_click`] has no effect on a checkbox cell.
    Checkbox { checked: bool },
}

/// One cell's already-formatted display text plus its optional style and
/// kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Cell {
    /// Already-formatted display text. Ignored for a [`CellKind::Checkbox`]
    /// cell, which paints its own glyph instead.
    pub text: String,
    #[serde(default)]
    pub style: CellStyle,
    /// What this cell behaves and paints as — see [`CellKind`].
    #[serde(default)]
    pub kind: CellKind,
}

impl Cell {
    /// A plain text cell with default style.
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: CellStyle::default(),
            kind: CellKind::Text,
        }
    }

    /// A [`CellKind::Checkbox`] cell at `checked`. Its `text` stays
    /// empty — a checkbox paints its own glyph, never a text run.
    #[must_use]
    pub fn checkbox(checked: bool) -> Self {
        Self {
            text: String::new(),
            style: CellStyle::default(),
            kind: CellKind::Checkbox { checked },
        }
    }
}

/// One column's width in [`CellGrid::col_sizes`] — a fixed portable size,
/// or a proportional share of the pane's leftover width, the CSS Grid
/// `fr` track convention (`Fr(1.0)` is `"1fr"`): a Name/Value/Description
/// table gives its last two columns `Fr(1.0)` each to split whatever
/// width is left over evenly, the way Bruno or VS Code's own property
/// grids stretch to the pane instead of truncating at a fixed pixel
/// count.
///
/// `#[non_exhaustive]` so a future variant can land without breaking an
/// external exhaustive `match` — see `CLAUDE.md`'s *Downstream
/// consumers* section.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum CellColumnWidth {
    /// Fixed width in portable units — `1.0` is one character's advance
    /// on every backend, the same convention [`CellGrid::col_width`]
    /// uses.
    Fixed(f32),
    /// A share of the width left over once every [`CellColumnWidth::Fixed`]
    /// column (plus every column with no [`CellGrid::col_sizes`] entry,
    /// at its own resolved default/override width) and the row-header/
    /// scrollbar chrome are subtracted. Every `Fr` column in
    /// [`CellGrid::col_sizes`] splits that remainder by weight —
    /// `Fr(1.0)` and `Fr(1.0)` split it evenly, `Fr(2.0)` takes twice
    /// `Fr(1.0)`'s share. A weight `<= 0.0` gets no share at all (its
    /// column collapses to zero width rather than panicking on a
    /// division by a non-positive total).
    Fr(f32),
}

/// Spreadsheet-style column letters: `0` → `"A"`, `25` → `"Z"`, `26` →
/// `"AA"`, `27` → `"AB"` — the standard base-26 "bijective numeral"
/// scheme (no digit stands for zero, so `"Z"` is immediately followed by
/// `"AA"` rather than wrapping like an ordinary base-26 number would).
#[must_use]
pub fn column_letters(index: usize) -> String {
    let mut n = index;
    let mut bytes = Vec::new();
    loop {
        let rem = (n % 26) as u8;
        bytes.push(b'A' + rem);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    bytes.reverse();
    String::from_utf8(bytes).expect("ASCII A-Z bytes are always valid UTF-8")
}

/// Declarative description of a `CellGrid` widget.
///
/// # Examples
///
/// ```
/// use quadraui::{Cell, CellGrid, CellGridHit, LayoutCtx, Primitive, Rect, WidgetId};
///
/// let mut grid = CellGrid::new(WidgetId::new("grid:sheet1"));
/// grid.row_count = 100;
/// grid.col_count = 30;
/// grid.frozen_rows = 1;
/// grid.frozen_cols = 1;
/// grid.has_focus = true;
/// grid.cells = vec![vec![Cell::plain("A1")]];
///
/// let ctx = LayoutCtx::new(16.0, 8.0, false);
/// let layout = grid.layout(&ctx, Rect::new(0.0, 0.0, 640.0, 384.0));
/// assert_eq!(layout.hit_test(0.0, 0.0), CellGridHit::Corner);
/// ```
///
/// `#[non_exhaustive]` so a future field can land without breaking an
/// external struct-literal construction — see `CLAUDE.md`'s *Downstream
/// consumers* section. [`Self::new`] is the one way to construct a
/// `CellGrid` from outside this crate; every field past `id` is `pub` so
/// a caller still sets them directly afterward, the same way
/// [`crate::TextInput::new`] works.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct CellGrid {
    pub id: WidgetId,
    /// Total rows in the sheet — drives row-number headers and the
    /// vertical scrollbar's content extent. Usually far larger than
    /// `cells`' own row count; see the module doc.
    pub row_count: usize,
    /// Total columns in the sheet — drives column-letter headers and the
    /// horizontal scrollbar's content extent.
    pub col_count: usize,
    /// Leading rows that never scroll, clamped to `row_count` by
    /// [`Self::layout`].
    #[serde(default)]
    pub frozen_rows: usize,
    /// Leading columns that never scroll, clamped to `col_count`.
    #[serde(default)]
    pub frozen_cols: usize,
    /// How many rows after the frozen block are skipped before the body
    /// starts painting — the body's first visible row is
    /// `frozen_rows + row_scroll`, not `row_scroll` itself.
    #[serde(default)]
    pub row_scroll: usize,
    /// How many columns after the frozen block are skipped before the
    /// body starts painting — the body's first visible column is
    /// `frozen_cols + col_scroll`, not `col_scroll` itself.
    #[serde(default)]
    pub col_scroll: usize,
    /// Row height in **surface-native** units (cells on TUI, pixels on a
    /// pixel backend) for any row with no [`Self::row_heights`] entry.
    /// Prefer [`Self::row_height`] for a descriptor that must look right
    /// on every backend without its own TUI-vs-pixel branch; this field
    /// keeps its literal, unscaled meaning so a caller that already
    /// derives it from the backend's own metrics (e.g. quadracalc's
    /// `cell_size`) is unaffected. Defaults to `1.0` on the wire (the same
    /// as [`Self::new`]) when omitted — a descriptor that sets
    /// [`Self::row_height`] instead never has this field read at all, so
    /// the app layer's `CellGrid` builders (Node/Python) omit it rather
    /// than sending a value nothing consults.
    #[serde(default = "default_row_height_native")]
    pub default_row_height: f32,
    /// Column width in **surface-native** units for any column with no
    /// [`Self::col_widths`]/[`Self::col_sizes`] entry. See
    /// [`Self::default_row_height`]'s doc — prefer [`Self::col_width`]
    /// for new code. Defaults to `8.0` on the wire when omitted, for the
    /// same reason.
    #[serde(default = "default_col_width_native")]
    pub default_col_width: f32,
    /// Per-row height overrides, keyed by absolute row index, in
    /// surface-native units. Sparse — most rows use `default_row_height`.
    /// See [`Self::default_row_height`]'s doc — prefer [`Self::row_sizes`]
    /// for new code.
    #[serde(default)]
    pub row_heights: BTreeMap<usize, f32>,
    /// Per-column width overrides, keyed by absolute column index, in
    /// surface-native units. See [`Self::default_row_height`]'s doc —
    /// prefer [`Self::col_sizes`] for new code, which also supports a
    /// proportional fill share.
    #[serde(default)]
    pub col_widths: BTreeMap<usize, f32>,
    /// Row height in **portable units** — the same convention every other
    /// quadraui layout node sizes in: `1.0` is exactly one text line on
    /// every backend (one TUI cell, or [`crate::primitive::LayoutCtx::line_height`]
    /// pixels on a pixel backend). `None` (the default) leaves
    /// [`Self::default_row_height`] in its existing surface-native
    /// meaning, unscaled — so a caller that never sets this field sees no
    /// behavior change. `Some` overrides `default_row_height` entirely.
    #[serde(default)]
    pub row_height: Option<f32>,
    /// The default column width in **portable units** — `1.0` is one
    /// character's advance on every backend
    /// ([`crate::primitive::LayoutCtx::char_width`]). `None` (the
    /// default) leaves [`Self::default_col_width`] in its existing
    /// surface-native meaning, unscaled. `Some` overrides
    /// `default_col_width` entirely for any column with no
    /// [`Self::col_sizes`] entry.
    #[serde(default)]
    pub col_width: Option<f32>,
    /// Per-column width override, keyed by absolute column index, as a
    /// portable [`CellColumnWidth`] — a fixed size or a proportional fill
    /// share (`"1fr"`). Takes priority over [`Self::col_widths`]/
    /// [`Self::col_width`]/[`Self::default_col_width`] for any index
    /// present here. Sparse; a column with no entry falls back to those.
    #[serde(default)]
    pub col_sizes: BTreeMap<usize, CellColumnWidth>,
    /// Per-row height override, keyed by absolute row index, in
    /// **portable units** — the [`Self::row_height`] convention applied
    /// per row rather than to the whole sheet. Takes priority over
    /// [`Self::row_heights`] for any index present here; a row with no
    /// entry falls back to [`Self::row_height`]/[`Self::default_row_height`].
    /// Sparse — most callers only override the handful of rows that need
    /// to be taller/shorter than the rest.
    #[serde(default)]
    pub row_sizes: BTreeMap<usize, f32>,
    /// Paint the row-number header strip at all.
    #[serde(default = "default_true")]
    pub show_row_headers: bool,
    /// Paint the column-letter header strip at all.
    #[serde(default = "default_true")]
    pub show_col_headers: bool,
    /// Custom row header labels, keyed by absolute row index. A row with
    /// no entry falls back to its 1-based row number — see
    /// [`Self::row_label`].
    #[serde(default)]
    pub row_labels: BTreeMap<usize, String>,
    /// Custom column header labels, keyed by absolute column index. A
    /// column with no entry falls back to [`column_letters`] — see
    /// [`Self::col_label`].
    #[serde(default)]
    pub col_labels: BTreeMap<usize, String>,
    /// The active cell, as an absolute `(row, col)`.
    #[serde(default)]
    pub cursor: (usize, usize),
    /// The other corner of a rectangular selection, as an absolute
    /// `(row, col)`. `None` means no selection beyond the cursor cell
    /// itself. `Self::cursor` is always the selection's *active* corner
    /// — the one that moves under Shift+arrow.
    #[serde(default)]
    pub selection_anchor: Option<(usize, usize)>,
    /// The cells to paint this frame — see the module doc for how a
    /// `(row, col)` here maps to an absolute sheet position via
    /// [`CellGridLayout::rows`]/[`CellGridLayout::cols`].
    #[serde(default)]
    pub cells: Vec<Vec<Cell>>,
    /// Absolute row the scrolled (non-frozen) portion of [`Self::cells`]
    /// starts at — set by whichever caller filled `cells`, independent of
    /// [`Self::row_scroll`]. See the module doc's "Two-axis
    /// virtualisation" section: this is what lets [`Self::cells_requested`]
    /// notice that `row_scroll` moved on without a matching reload, which
    /// deriving the loaded window's origin from `row_scroll` itself can
    /// never detect.
    #[serde(default)]
    pub loaded_row_start: usize,
    /// Absolute column the scrolled (non-frozen) portion of
    /// [`Self::cells`] starts at — see [`Self::loaded_row_start`].
    #[serde(default)]
    pub loaded_col_start: usize,
    #[serde(default)]
    pub has_focus: bool,
    /// Reserve a strip on the right/bottom edges for vertical/horizontal
    /// scrollbars.
    #[serde(default)]
    pub show_scrollbar: bool,
    /// Active inline edit of [`Self::cursor`], if any. `Some` paints a
    /// single-line text editor over the cursor cell in place of its
    /// plain text — see the module doc, "owns geometry, the cursor,
    /// selection and ... editing UI". `None` paints the cursor cell like
    /// every other cell. [`Self::handle`][crate::interactive::Interactive::handle]
    /// owns this state; a host never sets it directly, only reads it back
    /// off the [`CellGridEvent::CellEditStarted`]/[`CellGridEvent::CellEditChanged`]
    /// events `handle` returns.
    #[serde(default)]
    pub editing: Option<CellEditState>,
    /// Which keyboard mode an active [`Self::editing`] edit runs in — see
    /// the module doc's "Edit modes" section. Unlike [`Self::editing`]
    /// itself this one *is* the host's to set: it picks the mode when it
    /// seeds `editing` (typed-over cell → [`CellEditMode::Enter`], F2 /
    /// double-click / formula-bar click → [`CellEditMode::Edit`]) and may
    /// change it mid-edit, e.g. when F2 bubbles back out of the grid as a
    /// plain key press. Ignored while `editing` is `None`.
    #[serde(default)]
    pub edit_mode: CellEditMode,
    /// Drives an active [`Self::editing`] edit through a
    /// `quadraui-editor` [`crate::primitives::cell_grid::CellEditKeymap`]
    /// (single line, no wrap) instead of the grid's own bespoke editor —
    /// see `keymap_edit`'s module doc. `None` (the default) is exactly
    /// today's editor, with no behaviour change. Ignored while `editing`
    /// is `None`.
    #[serde(default)]
    pub edit_keymap: Option<CellEditKeymap>,
    /// Paint a `theme.separator` column divider at every body/header
    /// column's right-edge cell on TUI — the same reservation
    /// [`crate::tui::data_table`]'s own `usable_width` makes for
    /// `DataTable`'s separator column, and the way [`Self`]'s own
    /// frozen-column boundary divider already does. `false` (the
    /// default) paints nothing extra. No effect on a pixel backend:
    /// `native_surface_paint::paint`'s gridlines already draw a rule
    /// between every column regardless of this flag.
    #[serde(default)]
    pub column_separators: bool,
    /// Tint every other non-frozen body row with
    /// [`crate::theme::Theme::row_alt_bg`] ("zebra striping"), on every
    /// backend. `false` (the default) paints no stripe. Stripes by
    /// *absolute* row index, so a row keeps its stripe across a scroll —
    /// the same convention [`crate::primitives::row_stack::RowPaintState::striped`]
    /// follows for `DataTable`/`ListView`. The cursor cell, any cell
    /// inside the current selection range, and a cell with an explicit
    /// [`CellStyle::bg`] all win over the stripe; frozen rows and the
    /// column/row header strips are never striped.
    #[serde(default)]
    pub striped: bool,
    /// A single left click on an editable (non-[`CellKind::Checkbox`])
    /// cell starts its inline edit there, caret placed at the clicked
    /// position — the Bruno/VS Code form-table convention, rather than
    /// this grid's own default spreadsheet convention of click-to-
    /// navigate-only. `false` (the default) leaves a plain click
    /// navigating only; a double-click always starts an edit at the
    /// clicked position regardless of this flag, the same as a real
    /// spreadsheet. Has no effect on a [`CellKind::Checkbox`] cell, which
    /// always toggles on click and never starts an edit.
    #[serde(default)]
    pub edit_on_click: bool,
}

/// Which spreadsheet keyboard mode an active [`CellGrid::editing`] edit
/// runs in — see the module doc's "Edit modes" section for what each one
/// does with Left/Right/Home/End.
///
/// `#[non_exhaustive]` so a future variant (a formula's point mode, say)
/// can land without breaking an external exhaustive `match` — see
/// `CLAUDE.md`'s *Downstream consumers* section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum CellEditMode {
    /// Typing over a cell: every arrow key commits the edit and moves
    /// the grid cursor. The default.
    #[default]
    Enter,
    /// F2, a double-click or a formula-bar click: Left and Right move
    /// the caret inside the text instead of committing, and Shift
    /// extends the text selection.
    Edit,
}

/// Single-line inline edit state for [`CellGrid::editing`] — the text
/// buffer, a byte-offset cursor into it, an optional byte-offset
/// selection anchor, and a placeholder shown when `text` is empty.
///
/// Shape mirrors [`crate::primitives::tree::TreeRowEditState`] (that
/// type's `path` has no equivalent here: a `CellGrid` edits exactly one
/// cell at a time, always [`CellGrid::cursor`], so there is nothing to
/// disambiguate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CellEditState {
    pub text: String,
    /// Byte offset into `text`.
    #[serde(default)]
    pub cursor: usize,
    /// Byte offset into `text`. When `Some` and different from `cursor`,
    /// the range between them paints with a selection highlight.
    #[serde(default)]
    pub selection_anchor: Option<usize>,
    /// Shown in muted style when `text` is empty.
    #[serde(default)]
    pub placeholder: Option<String>,
}

impl CellGrid {
    /// An empty sheet (`row_count`/`col_count` both `0`, no frozen panes,
    /// no selection, no in-progress edit) at `id` — the one way to build
    /// a `CellGrid` from outside this crate, since [`Self`] is
    /// `#[non_exhaustive]`. Every other field is `pub`, so a caller sets
    /// `row_count`/`col_count`/`cells`/etc. directly afterward, the same
    /// way [`crate::TextInput::new`] works.
    #[must_use]
    pub fn new(id: WidgetId) -> Self {
        Self {
            id,
            row_count: 0,
            col_count: 0,
            frozen_rows: 0,
            frozen_cols: 0,
            row_scroll: 0,
            col_scroll: 0,
            default_row_height: 1.0,
            default_col_width: 8.0,
            row_heights: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_height: None,
            col_width: None,
            col_sizes: BTreeMap::new(),
            row_sizes: BTreeMap::new(),
            show_row_headers: true,
            show_col_headers: true,
            row_labels: BTreeMap::new(),
            col_labels: BTreeMap::new(),
            cursor: (0, 0),
            selection_anchor: None,
            cells: Vec::new(),
            loaded_row_start: 0,
            loaded_col_start: 0,
            has_focus: false,
            show_scrollbar: false,
            editing: None,
            edit_mode: CellEditMode::Enter,
            edit_keymap: None,
            column_separators: false,
            striped: false,
            edit_on_click: false,
        }
    }

    /// Opt into [`Self::column_separators`] — builder form for a caller
    /// that chains construction rather than setting the field directly.
    #[must_use]
    pub fn with_column_separators(mut self, on: bool) -> Self {
        self.column_separators = on;
        self
    }

    /// Opt into [`Self::striped`] — builder form for a caller that
    /// chains construction rather than setting the field directly.
    #[must_use]
    pub fn with_striped(mut self, on: bool) -> Self {
        self.striped = on;
        self
    }

    /// Sets [`Self::edit_keymap`] — builder form for a caller that
    /// chains construction rather than setting the field directly.
    #[must_use]
    pub fn with_edit_keymap(mut self, keymap: Option<CellEditKeymap>) -> Self {
        self.edit_keymap = keymap;
        self
    }

    /// The zebra-stripe background a *plain* body cell on the row at
    /// `layout.rows[row_pos]` (absolute index `row_index`) paints under
    /// its text, or `None` when that row carries no stripe and the
    /// surface's own background shows through.
    ///
    /// Shared by every rasteriser so the stripe rule has one definition:
    /// [`Self::striped`] must be on, the row must be outside the frozen
    /// pane (`row_pos >= layout.frozen_rows`), and its *absolute* index
    /// must be odd — absolute, not on-screen position, so a row keeps
    /// its tint across a scroll, the convention
    /// [`crate::primitives::row_stack::RowPaintState::striped`] already
    /// follows for `DataTable`/`ListView`. A caller still lets an
    /// explicit [`CellStyle::bg`], the cursor cell and the current
    /// selection win over the value returned here; the header strips
    /// never consult it at all.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[must_use]
    pub(crate) fn row_stripe_bg(
        &self,
        layout: &CellGridLayout,
        row_pos: usize,
        row_index: usize,
        theme: &crate::theme::Theme,
    ) -> Option<Color> {
        (self.striped && row_pos >= layout.frozen_rows && row_index % 2 == 1)
            .then(|| theme.row_alt_bg(theme.background))
    }

    /// Whether the column at `layout.cols[col_idx]` carries a
    /// [`Self::column_separators`] divider in its own right-edge cell:
    /// the flag is on, the column is not the frozen-pane boundary (which
    /// paints its own divider in that same cell), and it has a following
    /// column *in the sheet* ([`Self::col_count`]) rather than merely in
    /// the currently loaded `layout.cols` — so the separator shows at
    /// every visible column boundary across a horizontal scroll, the way
    /// `DataTable`'s own separator column does for any column with a
    /// next entry in its full column list.
    ///
    /// Cell backends only: a pixel backend's gridlines
    /// (`native_surface_paint`) already rule every column boundary.
    #[cfg(feature = "tui")]
    #[must_use]
    pub(crate) fn paints_column_separator(&self, layout: &CellGridLayout, col_idx: usize) -> bool {
        self.column_separators
            && !layout.is_frozen_boundary_col(col_idx)
            && layout
                .cols
                .get(col_idx)
                .is_some_and(|c| c.index + 1 < self.col_count)
    }

    /// Width in cells the `col_w`-wide column at `layout.cols[col_idx]`
    /// may paint text into: one cell narrower when that column reserves
    /// its right edge for a `│` divider — either the frozen-pane
    /// boundary's own ([`CellGridLayout::is_frozen_boundary_col`]) or a
    /// [`Self::paints_column_separator`] separator, never both at once —
    /// so an exactly-filling or overflowing value keeps its last glyph
    /// (or its `…`) instead of losing it under the divider painted over
    /// it.
    #[cfg(feature = "tui")]
    #[must_use]
    pub(crate) fn col_text_cells(
        &self,
        layout: &CellGridLayout,
        col_idx: usize,
        col_w: u16,
    ) -> u16 {
        col_w.saturating_sub(u16::from(
            layout.is_frozen_boundary_col(col_idx) || self.paints_column_separator(layout, col_idx),
        ))
    }

    /// This row's header label: its [`Self::row_labels`] override if
    /// set, otherwise its 1-based row number.
    #[must_use]
    pub fn row_label(&self, row: usize) -> String {
        self.row_labels
            .get(&row)
            .cloned()
            .unwrap_or_else(|| (row + 1).to_string())
    }

    /// This column's header label: its [`Self::col_labels`] override if
    /// set, otherwise [`column_letters`].
    #[must_use]
    pub fn col_label(&self, col: usize) -> String {
        self.col_labels
            .get(&col)
            .cloned()
            .unwrap_or_else(|| column_letters(col))
    }

    /// The resolved rectangular selection as `(top, left, bottom, right)`
    /// — all inclusive — covering just [`Self::cursor`] when
    /// [`Self::selection_anchor`] is `None`.
    #[must_use]
    pub fn selection_bounds(&self) -> (usize, usize, usize, usize) {
        let (cr, cc) = self.cursor;
        let (ar, ac) = self.selection_anchor.unwrap_or(self.cursor);
        (cr.min(ar), cc.min(ac), cr.max(ar), cc.max(ac))
    }

    /// Compute layout from viewport dimensions, header strip sizes and
    /// scrollbar sizes, all in surface-native units — the arithmetic behind
    /// [`crate::Primitive::layout`], which derives these sizes from its
    /// [`crate::LayoutCtx`].
    ///
    /// `col_header_height`/`row_header_width` are ignored (treated as
    /// `0.0`) when [`Self::show_col_headers`]/[`Self::show_row_headers`]
    /// is `false`; likewise `scrollbar_width`/`scrollbar_height` when
    /// [`Self::show_scrollbar`] is `false`.
    pub(crate) fn resolve_layout(
        &self,
        viewport_width: f32,
        viewport_height: f32,
        col_header_height: f32,
        row_header_width: f32,
        scrollbar_width: f32,
        scrollbar_height: f32,
    ) -> CellGridLayout {
        let col_header_height = if self.show_col_headers {
            col_header_height.max(0.0)
        } else {
            0.0
        };
        let row_header_width = if self.show_row_headers {
            row_header_width.max(0.0)
        } else {
            0.0
        };
        let scrollbar_width = if self.show_scrollbar {
            scrollbar_width.max(0.0)
        } else {
            0.0
        };
        let scrollbar_height = if self.show_scrollbar {
            scrollbar_height.max(0.0)
        } else {
            0.0
        };

        let body_x_start = row_header_width;
        let body_y_start = col_header_height;
        let body_x_end = (viewport_width - scrollbar_width).max(body_x_start);
        let body_y_end = (viewport_height - scrollbar_height).max(body_y_start);

        let (rows, frozen_rows) = resolve_spans(
            self.frozen_rows,
            self.row_scroll,
            self.row_count,
            body_y_start,
            body_y_end,
            self.default_row_height,
            &self.row_heights,
        );
        let (cols, frozen_cols) = resolve_spans(
            self.frozen_cols,
            self.col_scroll,
            self.col_count,
            body_x_start,
            body_x_end,
            self.default_col_width,
            &self.col_widths,
        );

        CellGridLayout {
            viewport_width,
            viewport_height,
            col_header_height,
            row_header_width,
            scrollbar_width,
            scrollbar_height,
            rows,
            frozen_rows,
            cols,
            frozen_cols,
        }
    }

    /// [`Self::default_row_height`]/[`Self::default_col_width`] resolved
    /// to native units: [`Self::row_height`]/[`Self::col_width`] scaled by
    /// `line_height`/`char_width` when set, else the raw surface-native
    /// field unscaled — see those four fields' docs. Shared by
    /// [`Self::with_native_sizes`] and [`crate::primitive::Primitive::measure`]
    /// so both compute the same default from the same two fields.
    fn native_defaults(&self, char_width: f32, line_height: f32) -> (f32, f32) {
        let row = self
            .row_height
            .map(|v| v * line_height)
            .unwrap_or(self.default_row_height);
        let col = self
            .col_width
            .map(|v| v * char_width)
            .unwrap_or(self.default_col_width);
        (row, col)
    }

    /// Every [`Self::col_sizes`] entry resolved to a native-unit width,
    /// merged over [`Self::col_widths`] (already native, unscaled) — the
    /// full override map [`Self::resolve_layout`]'s column pass reads once
    /// [`Self::with_native_sizes`] substitutes it in. A [`CellColumnWidth::Fr`]
    /// entry's share comes out of `available` (the body viewport's width)
    /// after every other column in `0..`[`Self::col_count`] is accounted
    /// for at its own resolved width — bounded by `col_count`, so this is
    /// only ever walked in full when at least one `Fr` column exists,
    /// which implies a small, finite sheet (a virtualized million-column
    /// one has no reason to ask for a fill column at all).
    fn resolved_col_widths(
        &self,
        char_width: f32,
        available: f32,
        default_col: f32,
    ) -> BTreeMap<usize, f32> {
        let mut widths = self.col_widths.clone();
        let mut fr: Vec<(usize, f32)> = Vec::new();
        for (&idx, size) in &self.col_sizes {
            match *size {
                CellColumnWidth::Fixed(v) => {
                    widths.insert(idx, v * char_width);
                }
                CellColumnWidth::Fr(weight) => {
                    fr.push((idx, weight.max(0.0)));
                }
            }
        }
        if fr.is_empty() {
            return widths;
        }
        let mut used = 0.0f32;
        for i in 0..self.col_count {
            if fr.iter().any(|&(fi, _)| fi == i) {
                continue;
            }
            used += widths.get(&i).copied().unwrap_or(default_col).max(0.0);
        }
        let leftover = (available - used).max(0.0);
        let total_weight: f32 = fr.iter().map(|&(_, w)| w).sum();
        for (idx, weight) in fr {
            let share = if total_weight > 0.0 {
                leftover * weight / total_weight
            } else {
                0.0
            };
            widths.insert(idx, share);
        }
        widths
    }

    /// Every [`Self::row_sizes`] entry resolved to a native-unit height,
    /// merged over [`Self::row_heights`] (already native, unscaled) —
    /// [`Self::row_sizes`] wins for any index present in both, mirroring
    /// [`Self::resolved_col_widths`]'s priority. No `Fr` share to resolve
    /// (unlike a column, a row never stretches to fill leftover space),
    /// so this is a flat scale-and-merge with no `available`/`col_count`
    /// walk.
    fn resolved_row_heights(&self, line_height: f32) -> BTreeMap<usize, f32> {
        if self.row_sizes.is_empty() {
            return self.row_heights.clone();
        }
        let mut heights = self.row_heights.clone();
        for (&idx, &v) in &self.row_sizes {
            heights.insert(idx, v * line_height);
        }
        heights
    }

    /// This grid with [`Self::row_height`]/[`Self::col_width`]/
    /// [`Self::col_sizes`]/[`Self::row_sizes`] folded into native-unit
    /// [`Self::default_row_height`]/[`Self::default_col_width`]/
    /// [`Self::col_widths`]/[`Self::row_heights`] — the one place the
    /// portable fields are converted, so [`Self::resolve_layout`]'s own
    /// arithmetic never has to know the difference between a caller using
    /// the new fields and one still setting the raw ones directly. Borrows
    /// `self` unchanged (no clone, no behavior difference) when none of
    /// the four portable fields are set — the case for every existing
    /// caller.
    /// `body_width` is the column body's available width (after the
    /// row-header/scrollbar chrome; the same `body_x_end - body_x_start`
    /// [`Self::resolve_layout`] itself computes) — only consulted when
    /// [`Self::col_sizes`] holds a [`CellColumnWidth::Fr`] entry.
    pub(crate) fn with_native_sizes(
        &self,
        char_width: f32,
        line_height: f32,
        body_width: f32,
    ) -> std::borrow::Cow<'_, Self> {
        if self.row_height.is_none()
            && self.col_width.is_none()
            && self.col_sizes.is_empty()
            && self.row_sizes.is_empty()
        {
            return std::borrow::Cow::Borrowed(self);
        }
        let (row_h, col_w) = self.native_defaults(char_width, line_height);
        let col_widths = self.resolved_col_widths(char_width, body_width, col_w);
        let row_heights = self.resolved_row_heights(line_height);
        std::borrow::Cow::Owned(Self {
            default_row_height: row_h,
            default_col_width: col_w,
            col_widths,
            row_heights,
            ..self.clone()
        })
    }

    /// This grid's natural content height in native units: the
    /// column-header strip plus every row `0..`[`Self::row_count`] at its
    /// own resolved height (honouring [`Self::row_heights`]/
    /// [`Self::row_sizes`] overrides) — the value
    /// [`crate::Primitive::measure`] reports, which a host that wraps this
    /// grid in a `size: "content"` layout slot uses to give it exactly
    /// that much rect instead of the whole remaining pane. Intended for a
    /// small, fully-loaded table (quadrapost's Params view, not a
    /// virtualized spreadsheet) — summing is `O(row_count)` with no early
    /// exit, unlike [`resolve_spans`]'s own viewport-bounded walk.
    fn content_height(&self, char_width: f32, line_height: f32) -> f32 {
        let (row_h, _) = self.native_defaults(char_width, line_height);
        let row_heights = self.resolved_row_heights(line_height);
        let header = if self.show_col_headers {
            line_height
        } else {
            0.0
        };
        (0..self.row_count).fold(header, |acc, i| {
            acc + row_heights.get(&i).copied().unwrap_or(row_h).max(0.0)
        })
    }
}

/// One resolved row or column: its absolute index into the sheet, and
/// its position/size along the relevant axis (`y`/`height` for a row,
/// `x`/`width` for a column) in surface-native units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSpan {
    pub index: usize,
    pub start: f32,
    pub size: f32,
}

/// Stack `total` 0-based indices into spans of `overrides.get(i)` (falling
/// back to `default_size`), starting at `start` and stopping once a span
/// would start at or past `end` — first the leading `frozen` indices (each
/// included only while `pos` stays below `end`, so `frozen_count` can come
/// back smaller than the requested `frozen` once enough of them are
/// clipped), then, immediately following them, indices from
/// `frozen + scroll` up to `total` (the scrolled body). Shared by
/// [`CellGrid::resolve_layout`] for both the row (y) and column (x) axis, since the
/// arithmetic — a running position plus a per-index size lookup — is
/// identical either way.
///
/// A zero, negative or NaN size (an override or `default_size` of `0.0`,
/// say) advances `pos` by nothing, so it is skipped rather than pushed —
/// otherwise `pos >= end` would never trip and the full `0..total` range
/// would each get a `ResolvedSpan`, which for a real sheet (`total` in the
/// hundreds of thousands) means one zero-size allocation per row/column
/// instead of an empty viewport.
///
/// Returns the resolved spans in that frozen-then-scrolled paint order,
/// plus how many of the leading entries are the frozen ones.
fn resolve_spans(
    frozen: usize,
    scroll: usize,
    total: usize,
    start: f32,
    end: f32,
    default_size: f32,
    overrides: &BTreeMap<usize, f32>,
) -> (Vec<ResolvedSpan>, usize) {
    let frozen = frozen.min(total);
    let mut out = Vec::new();
    let mut pos = start;
    for i in 0..frozen {
        if pos >= end {
            break;
        }
        let size = overrides.get(&i).copied().unwrap_or(default_size).max(0.0);
        if size > 0.0 {
            out.push(ResolvedSpan {
                index: i,
                start: pos,
                size,
            });
        }
        pos += size;
    }
    let frozen_count = out.len();
    let scroll = scroll.min(total.saturating_sub(frozen));
    for i in (frozen + scroll)..total {
        if pos >= end {
            break;
        }
        let size = overrides.get(&i).copied().unwrap_or(default_size).max(0.0);
        if size > 0.0 {
            out.push(ResolvedSpan {
                index: i,
                start: pos,
                size,
            });
        }
        pos += size;
    }
    (out, frozen_count)
}

/// Hit-test result for a `CellGrid`.
///
/// `#[non_exhaustive]` so a future variant can land without breaking an
/// external exhaustive `match` — see `CLAUDE.md`'s *Downstream consumers*
/// section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CellGridHit {
    /// Click on the top-left box where the row and column header strips
    /// meet — conventionally "select everything".
    Corner,
    /// Click on a column header, by absolute column index.
    ColumnHeader(usize),
    /// Click on a row header, by absolute row index.
    RowHeader(usize),
    /// Click on a body cell, by absolute `(row, col)`.
    Cell(usize, usize),
    /// Click on the vertical scrollbar's strip.
    VScrollbar,
    /// Click on the horizontal scrollbar's strip.
    HScrollbar,
    /// Click outside every region above — empty space, or the
    /// bottom-right square where both scrollbars would otherwise meet.
    Empty,
}

/// Fully-resolved `CellGrid` layout.
///
/// `#[non_exhaustive]`: never constructed by a consumer via struct
/// literal, only ever received as [`CellGridPrimitiveLayout::layout`] — same
/// convention as [`crate::DataTableLayout`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CellGridLayout {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub col_header_height: f32,
    pub row_header_width: f32,
    pub scrollbar_width: f32,
    pub scrollbar_height: f32,
    /// Visible rows in paint order: `rows[..frozen_rows]` first, then the
    /// scrolled body rows that fit the remaining viewport height. Also
    /// the order [`CellGrid::cells`] is expected to be indexed in.
    pub rows: Vec<ResolvedSpan>,
    /// How many of `rows`' leading entries are frozen.
    pub frozen_rows: usize,
    /// Visible columns, in the same frozen-then-scrolled paint order.
    pub cols: Vec<ResolvedSpan>,
    /// How many of `cols`' leading entries are frozen.
    pub frozen_cols: usize,
}

impl CellGridLayout {
    /// Whether `self.cols[col_idx]` is the frozen-pane boundary column:
    /// the last of `self.frozen_cols`' entries, immediately before the
    /// scrolled region begins. On a cell backend that column reserves
    /// and paints its own full-height `│` divider, so
    /// [`CellGrid::paints_column_separator`] excludes it rather than
    /// stacking a second reservation on the same cell.
    #[cfg(feature = "tui")]
    #[must_use]
    pub(crate) fn is_frozen_boundary_col(&self, col_idx: usize) -> bool {
        self.frozen_cols > 0
            && self.frozen_cols < self.cols.len()
            && col_idx + 1 == self.frozen_cols
    }

    /// Resolve a click to a corner / header / cell / scrollbar strip.
    /// `x`/`y` are viewport-relative, as a caller's raw pointer position.
    pub fn hit_test(&self, x: f32, y: f32) -> CellGridHit {
        if x < 0.0 || y < 0.0 || x >= self.viewport_width || y >= self.viewport_height {
            return CellGridHit::Empty;
        }
        let body_right = self.viewport_width - self.scrollbar_width;
        let body_bottom = self.viewport_height - self.scrollbar_height;

        // The vertical scrollbar's strip runs the full height (including
        // alongside the column headers), except the bottom-right corner
        // square shared with the horizontal scrollbar.
        if self.scrollbar_width > 0.0 && x >= body_right {
            return if y < body_bottom {
                CellGridHit::VScrollbar
            } else {
                CellGridHit::Empty
            };
        }
        // Mirrors the vertical strip: full width, excluding the corner
        // square already handled above.
        if self.scrollbar_height > 0.0 && y >= body_bottom {
            return CellGridHit::HScrollbar;
        }

        let in_col_header = self.col_header_height > 0.0 && y < self.col_header_height;
        let in_row_header = self.row_header_width > 0.0 && x < self.row_header_width;
        if in_col_header && in_row_header {
            return CellGridHit::Corner;
        }
        if in_col_header {
            return match self
                .cols
                .iter()
                .find(|c| x >= c.start && x < c.start + c.size)
            {
                Some(c) => CellGridHit::ColumnHeader(c.index),
                None => CellGridHit::Empty,
            };
        }
        if in_row_header {
            return match self
                .rows
                .iter()
                .find(|r| y >= r.start && y < r.start + r.size)
            {
                Some(r) => CellGridHit::RowHeader(r.index),
                None => CellGridHit::Empty,
            };
        }
        let row = self
            .rows
            .iter()
            .find(|r| y >= r.start && y < r.start + r.size);
        let col = self
            .cols
            .iter()
            .find(|c| x >= c.start && x < c.start + c.size);
        match (row, col) {
            (Some(r), Some(c)) => CellGridHit::Cell(r.index, c.index),
            _ => CellGridHit::Empty,
        }
    }
}

/// Events a `CellGrid` emits back to the app.
///
/// [`Self::CursorMoved`] is not produced by [`crate::Primitive::layout`]/
/// [`CellGridLayout::hit_test`] themselves — a host derives it from
/// [`crate::UiEvent`] plus `CellGridPrimitiveLayout::hit_test`, the same
/// convention every other row-family primitive's `*Event` enum follows
/// (e.g. [`crate::primitives::icon_grid::IconGridEvent`]).
/// [`Self::CellsRequested`] is different: it has no input event to derive
/// from (no click or key fired it), so a host computes it directly via
/// [`CellGrid::cells_requested`] once per frame after resolving layout.
///
/// `#[non_exhaustive]` so a future variant can land without breaking an
/// external exhaustive `match` — see `CLAUDE.md`'s *Downstream consumers*
/// section (same convention as [`CellGridHit`]).
///
/// Not [`Copy`] — [`Self::CellEditStarted`]/[`Self::CellEditChanged`]
/// carry a [`CellEditState`], which owns a `String`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum CellGridEvent {
    /// The active cell moved to a new absolute `(row, col)`.
    CursorMoved { row: usize, col: usize },
    /// The viewport needs the absolute sheet block `[row_start, row_start
    /// + rows)` × `[col_start, col_start + cols)` painted this frame, and
    /// [`CellGrid::cells_window`] says it isn't loaded yet — see
    /// [`CellGrid::cells_requested`]. This block excludes the frozen
    /// leading rows/columns, which stay loaded unconditionally: `cells`
    /// is indexed positionally against
    /// [`CellGridLayout::rows`]/[`CellGridLayout::cols`] with the frozen
    /// entries listed first, so a host that fills [`CellGrid::cells`]
    /// from this event alone, without re-prepending the frozen prefix,
    /// shifts body data into the frozen slots. Set
    /// [`CellGrid::loaded_row_start`]/[`CellGrid::loaded_col_start`] to
    /// `row_start`/`col_start` once the requested block is supplied.
    CellsRequested {
        row_start: usize,
        col_start: usize,
        rows: usize,
        cols: usize,
    },
    /// [`CellGrid`]'s own [`crate::interactive::Interactive::handle`]
    /// moved the cursor and/or changed the selection/scroll — every value
    /// a host writes back onto its own [`CellGrid::cursor`]/
    /// [`CellGrid::selection_anchor`]/[`CellGrid::row_scroll`]/
    /// [`CellGrid::col_scroll`] fields before the next frame. `CellGrid`'s
    /// `Interactive::handle` only ever has `&self`, so every navigation
    /// outcome — a plain arrow, Tab, a header/corner click, a drag — is
    /// reported this way rather than mutated in place.
    ///
    /// Does not carry a focus signal of its own: [`CellGrid::has_focus`]
    /// still needs a host's own [`crate::UiEvent::FocusChanged`] wiring
    /// (the click-to-focus step already moved keyboard focus to this
    /// widget by the time `handle` ran; this event is only the
    /// cursor/selection half of that).
    Navigated {
        cursor: (usize, usize),
        selection_anchor: Option<(usize, usize)>,
        row_scroll: usize,
        col_scroll: usize,
    },
    /// F2 (or any other host-chosen "edit this cell" trigger) was
    /// pressed at `(row, col)` with no edit already active.
    /// [`CellGrid::editing`] has no cell content to seed itself with (see
    /// the module doc) — the host responds by setting
    /// [`CellGrid::editing`] to a fresh [`CellEditState`] seeded with
    /// that cell's current raw text.
    CellEditRequested { row: usize, col: usize },
    /// An inline edit began at `(row, col)` — either the host answered
    /// [`Self::CellEditRequested`], or a plain character typed at the
    /// cursor with no active edit started a fresh one seeded with just
    /// that character. `edit` is what the host sets [`CellGrid::editing`]
    /// to.
    CellEditStarted {
        row: usize,
        col: usize,
        edit: CellEditState,
    },
    /// The in-progress edit's text buffer changed (insert/delete/select)
    /// — `edit` is what the host sets [`CellGrid::editing`] to.
    CellEditChanged {
        row: usize,
        col: usize,
        edit: CellEditState,
    },
    /// The user confirmed the in-progress edit — Enter, Tab or an arrow
    /// key, the same commit-and-move convention a real spreadsheet
    /// follows. The host hands
    /// `text` to its engine for `(row, col)` and clears
    /// [`CellGrid::editing`]; the new cursor position arrives as a
    /// separate [`Self::Navigated`] event, emitted alongside this one via
    /// [`crate::interactive::EventCx::emit`] since one `handle` call can
    /// only return one event.
    CellEditCommitted {
        row: usize,
        col: usize,
        text: String,
    },
    /// The user cancelled the in-progress edit (Escape) — the cell's
    /// value is unchanged and the cursor hasn't moved; the host clears
    /// [`CellGrid::editing`].
    CellEditCancelled { row: usize, col: usize },
    /// A click or Space flipped the [`CellKind::Checkbox`] cell at
    /// `(row, col)` — `checked` is its new value. Starts no edit; a
    /// click also moves the cursor to `(row, col)`, reported as a
    /// separate [`Self::Navigated`] event alongside this one (the same
    /// "`handle` returns only the more specific of the two" convention
    /// [`Self::CellEditCommitted`]'s own doc describes). A Space on the
    /// cursor's own checkbox cell carries no such side event — the
    /// cursor was already there.
    CellToggled {
        row: usize,
        col: usize,
        checked: bool,
    },
    /// A mouse button clicked the cell at `(row, col)` — reported
    /// *alongside* whichever of [`Self::Navigated`]/[`Self::CellEditStarted`]/
    /// [`Self::CellToggled`] the same press already reports, via
    /// [`crate::interactive::EventCx::emit`], since this is never the
    /// more specific of the two [`Interactive::handle`] can return. A
    /// host's hook for attaching its own per-row action (e.g. a delete
    /// icon) without a dedicated button column.
    CellClicked {
        row: usize,
        col: usize,
        button: MouseButton,
    },
}

/// The absolute sheet block the scrolled (non-frozen) portion of
/// [`CellGrid::cells`] currently covers, reported by
/// [`CellGrid::cells_window`]. The leading frozen rows/columns are not
/// part of this window — they never scroll, so a caller is expected to
/// keep them loaded unconditionally (see the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellsWindow {
    /// Absolute row the loaded scrolled body starts at.
    pub row_start: usize,
    /// Absolute column the loaded scrolled body starts at.
    pub col_start: usize,
    /// How many scrolled-body rows are loaded, starting at `row_start`.
    pub rows: usize,
    /// How many scrolled-body columns are loaded, starting at
    /// `col_start`.
    pub cols: usize,
    /// [`CellGrid::row_count`] — the sheet's full row extent, independent
    /// of how much is actually loaded.
    pub total_rows: usize,
    /// [`CellGrid::col_count`] — the sheet's full column extent.
    pub total_cols: usize,
}

// ── Accessibility ────────────────────────────────────────────────────
//
// `CellGrid`'s `A11yPrimitive` impl lives here rather than in
// `crate::a11y::tree` (where `DataTable`/`TreeView`'s impls live) — the
// same "new primitive owns its own a11y impl" precedent
// `IconGrid::a11y_info`'s doc describes, since the private per-row a11y
// helpers in `crate::a11y::tree` aren't reachable from this module
// either. Unlike `IconGrid`, `A11yRole::Table`/`Row`/`Cell` already fit
// exactly, the same roles `crate::a11y::tree::data_table_row` reports
// for `DataTable`.
//
// Reported children only ever cover `Self::cells`' painted window (see
// the module doc's "`cells` is a viewport-sized window") — the full
// sheet behind `row_count`/`col_count` has no accessibility presence
// beyond that.

/// Absolute sheet index for windowed position `pos` along one axis —
/// the same frozen-then-scrolled order [`resolve_spans`] resolves a
/// pixel [`CellGridLayout`] in, but viewport-agnostic: unlike
/// [`CellGrid::resolve_layout`]'s caller, [`CellGrid::a11y_children`] has no
/// pixel rect to resolve a real layout from, only [`CellGrid::cells`]'
/// windowed shape plus the frozen/scroll counts that produced it. Never
/// clips past `total` the way [`resolve_spans`]'s own early-break does —
/// a caller is expected to pass a `pos` already within `cells`' bounds.
fn windowed_abs_index(frozen: usize, scroll: usize, total: usize, pos: usize) -> usize {
    let frozen = frozen.min(total);
    if pos < frozen {
        pos
    } else {
        frozen + scroll.min(total.saturating_sub(frozen)) + (pos - frozen)
    }
}

/// Inverse of [`windowed_abs_index`], but keyed on the loaded window's
/// own recorded origin (`loaded_start`, already clamped to
/// `[frozen, total]`) rather than `row_scroll`/`col_scroll` — the two can
/// diverge (see the module doc's "Two-axis virtualisation" section), and
/// `Self::cell_text_at` needs to know what [`CellGrid::cells`] actually
/// holds right now, not where the viewport is scrolled to. `None` when
/// `abs` falls in the gap between the frozen prefix and `loaded_start` —
/// not currently loaded.
fn windowed_pos_for_abs(frozen: usize, loaded_start: usize, abs: usize) -> Option<usize> {
    if abs < frozen {
        Some(abs)
    } else if abs >= loaded_start {
        Some(frozen + (abs - loaded_start))
    } else {
        None
    }
}

/// The absolute indices within the closed range `[lo, hi]` that are
/// actually loaded along one axis — the always-loaded frozen prefix
/// (`0..frozen`) plus the scrolled window (`start..start+len`), merged
/// and intersected with `[lo, hi]`. Used by [`CellGrid::range_as_tsv`]
/// to bound its own cost by the loaded window's size rather than by
/// `hi - lo`, which a caller like `select_all` can make sheet-sized.
/// Returns at most `frozen + len` indices no matter how large `[lo,
/// hi]` is, since each of the two source intervals is itself bounded.
fn loaded_indices_in(frozen: usize, start: usize, len: usize, lo: usize, hi: usize) -> Vec<usize> {
    let mut indices = Vec::new();
    if frozen > 0 && lo <= hi {
        let frozen_hi = (frozen - 1).min(hi);
        if lo <= frozen_hi {
            indices.extend(lo..=frozen_hi);
        }
    }
    if len > 0 {
        let window_lo = lo.max(start);
        let window_hi = hi.min(start + len - 1);
        if window_lo <= window_hi {
            indices.extend(window_lo..=window_hi);
        }
    }
    indices
}

impl CellGrid {
    /// The absolute row index [`Self::cells`]' windowed row `pos` maps
    /// onto — see [`windowed_abs_index`].
    #[must_use]
    fn windowed_row(&self, pos: usize) -> usize {
        windowed_abs_index(self.frozen_rows, self.row_scroll, self.row_count, pos)
    }

    /// The absolute column index [`Self::cells`]' windowed column `pos`
    /// maps onto — see [`windowed_abs_index`].
    #[must_use]
    fn windowed_col(&self, pos: usize) -> usize {
        windowed_abs_index(self.frozen_cols, self.col_scroll, self.col_count, pos)
    }

    /// The absolute sheet block the scrolled (non-frozen) portion of
    /// [`Self::cells`] currently covers — see [`CellsWindow`]'s own doc
    /// for why the frozen rows/columns are excluded. The block's origin
    /// comes from [`Self::loaded_row_start`]/[`Self::loaded_col_start`]
    /// (clamped into `[frozen_rows, row_count]`/`[frozen_cols,
    /// col_count]`), **not** from [`Self::row_scroll`]/[`Self::col_scroll`]
    /// — those two pairs must stay independent, or [`Self::cells_requested`]
    /// degenerates into "is `cells` big enough?" and can never notice that
    /// the scroll position moved on without a matching reload (see the
    /// module doc's "Two-axis virtualisation" section).
    ///
    /// `rows`/`cols` take the *minimum* loaded extent across every
    /// scrolled-body row rather than the first or the maximum — a jagged
    /// `cells` (one row shorter than the rest) must never read as fully
    /// covering a column that row doesn't actually have, which an
    /// optimistic max would.
    #[must_use]
    pub fn cells_window(&self) -> CellsWindow {
        let frozen_rows = self.frozen_rows.min(self.row_count);
        let frozen_cols = self.frozen_cols.min(self.col_count);
        let row_start = self.loaded_row_start.clamp(frozen_rows, self.row_count);
        let col_start = self.loaded_col_start.clamp(frozen_cols, self.col_count);
        let rows = self.cells.len().saturating_sub(frozen_rows);
        let cols = self
            .cells
            .iter()
            .skip(frozen_rows)
            .map(|row| row.len().saturating_sub(frozen_cols))
            .min()
            .unwrap_or(0);
        CellsWindow {
            row_start,
            col_start,
            rows,
            cols,
            total_rows: self.row_count,
            total_cols: self.col_count,
        }
    }

    /// Whether [`Self::cells_window`] already covers every row/column
    /// `layout` says is visible and, if not, the
    /// [`CellGridEvent::CellsRequested`] naming the exact absolute block
    /// the app should supply next — the frozen rows/columns are excluded
    /// from both sides of this check since they're expected to be loaded
    /// unconditionally (see the module doc).
    ///
    /// Returns `None` once the loaded window covers the visible range —
    /// a caller that already sent the right block gets no repeat
    /// request. There is no prefetch margin (unlike a row widget's
    /// [`crate::UiEvent::RowsRequested`]): the returned block is exactly the viewport's own visible
    /// scrolled-body rows/columns, since that's the acceptance contract
    /// this method exists to satisfy.
    #[must_use]
    pub fn cells_requested(&self, layout: &CellGridLayout) -> Option<CellGridEvent> {
        let body_rows = &layout.rows[layout.frozen_rows.min(layout.rows.len())..];
        let body_cols = &layout.cols[layout.frozen_cols.min(layout.cols.len())..];
        let (Some(first_row), Some(first_col)) = (body_rows.first(), body_cols.first()) else {
            return None;
        };
        let row_start = first_row.index;
        let col_start = first_col.index;
        let rows = body_rows.len();
        let cols = body_cols.len();

        let window = self.cells_window();
        // `cells` is indexed *positionally* against `layout.rows`/`layout.cols`
        // (see the module doc's "fills `cells[r][c]` from `rows[r]`/`cols[c]`'s
        // absolute indices"), so a loaded window whose origin merely *contains*
        // the viewport — but starts earlier — still paints the wrong rows/columns
        // under the viewport's headers. The only self-consistent check is exact
        // origin equality plus enough loaded extent.
        let covers = window.row_start == row_start
            && window.rows >= rows
            && window.col_start == col_start
            && window.cols >= cols;
        if covers {
            None
        } else {
            Some(CellGridEvent::CellsRequested {
                row_start,
                col_start,
                rows,
                cols,
            })
        }
    }

    /// The displayed text of every *loaded* cell in the absolute,
    /// inclusive range `[top, bottom] x [left, right]`, tab-joined
    /// within a row and newline-joined across rows — the TSV a host's own
    /// clipboard-copy handling writes for a selection resolved via
    /// [`Self::selection_bounds`].
    ///
    /// Rows and columns outside [`Self::cells_window`]'s currently
    /// loaded block (the frozen rows/columns are always "loaded") are
    /// dropped entirely rather than padded with an empty placeholder —
    /// the result can have fewer than `bottom - top + 1` rows or
    /// `right - left + 1` columns when the requested range reaches
    /// beyond what's loaded. This keeps the method's cost bounded by
    /// the *loaded* window's size, never the requested range's: Ctrl+A
    /// then Ctrl+C on a virtualised million-row sheet must not
    /// materialise the whole sheet, only whatever [`Self::cells`]
    /// actually holds this frame.
    #[must_use]
    pub fn range_as_tsv(&self, top: usize, left: usize, bottom: usize, right: usize) -> String {
        let frozen_rows = self.frozen_rows.min(self.row_count);
        let frozen_cols = self.frozen_cols.min(self.col_count);
        let window = self.cells_window();
        let rows = loaded_indices_in(frozen_rows, window.row_start, window.rows, top, bottom);
        let cols = loaded_indices_in(frozen_cols, window.col_start, window.cols, left, right);
        rows.iter()
            .map(|&r| {
                cols.iter()
                    .map(|&c| self.cell_text_at(r, c))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The loaded [`Cell`] at absolute `(row, col)`, or `None` when it
    /// falls outside [`Self::cells`]'s currently loaded window — see
    /// [`windowed_pos_for_abs`] for the inverse of [`Self::windowed_row`]/
    /// [`Self::windowed_col`] this relies on. Shared by
    /// [`Self::cell_text_at`] and [`Self::checkbox_at`] so the one
    /// windowed-lookup rule can't drift between them.
    fn cell_at(&self, row: usize, col: usize) -> Option<&Cell> {
        let frozen_rows = self.frozen_rows.min(self.row_count);
        let frozen_cols = self.frozen_cols.min(self.col_count);
        let row_start = self.loaded_row_start.clamp(frozen_rows, self.row_count);
        let col_start = self.loaded_col_start.clamp(frozen_cols, self.col_count);
        let wr = windowed_pos_for_abs(frozen_rows, row_start, row)?;
        let wc = windowed_pos_for_abs(frozen_cols, col_start, col)?;
        self.cells.get(wr)?.get(wc)
    }

    /// The displayed text at absolute `(row, col)`, or `""` when
    /// [`Self::cell_at`] has none loaded there.
    fn cell_text_at(&self, row: usize, col: usize) -> &str {
        self.cell_at(row, col).map_or("", |cell| cell.text.as_str())
    }

    /// `Some(checked)` when the loaded cell at absolute `(row, col)` is a
    /// [`CellKind::Checkbox`], `None` for a [`CellKind::Text`] cell or
    /// one outside the currently loaded window.
    fn checkbox_at(&self, row: usize, col: usize) -> Option<bool> {
        match self.cell_at(row, col)?.kind {
            CellKind::Checkbox { checked } => Some(checked),
            CellKind::Text => None,
        }
    }
}

impl crate::a11y::A11yPrimitive for CellGrid {
    fn a11y_info(&self) -> crate::a11y::A11yInfo {
        crate::a11y::A11yInfo::new()
            .with_role(crate::a11y::A11yRole::Table)
            .with_label("Cell grid")
            .with_set_size(self.row_count as u32)
    }

    fn a11y_children(&self) -> Vec<crate::a11y::A11yChild> {
        let col_count = self.cells.iter().map(|row| row.len()).max().unwrap_or(0);
        let mut children = Vec::new();
        if self.show_col_headers && col_count > 0 {
            children.push(cell_grid_header_row(self, col_count));
        }
        children.extend(
            self.cells
                .iter()
                .enumerate()
                .map(|(r_pos, row)| cell_grid_row(self, r_pos, row)),
        );
        children
    }

    fn a11y_focus_key(&self) -> Option<String> {
        Some(format!("cell.{}.{}", self.cursor.0, self.cursor.1))
    }
}

/// The column-letter header row: one [`crate::a11y::A11yRole::Cell`] per
/// visible column (`0..col_count` of [`CellGrid::cells`]), labelled with
/// [`CellGrid::col_label`] — the same `Row`-of-`Cell`s shape
/// [`crate::a11y::tree::data_table_header`] reports for [`crate::DataTable`].
fn cell_grid_header_row(grid: &CellGrid, col_count: usize) -> crate::a11y::A11yChild {
    let cells = (0..col_count)
        .map(|c_pos| {
            let col = grid.windowed_col(c_pos);
            let info = crate::a11y::A11yInfo::new()
                .with_role(crate::a11y::A11yRole::Cell)
                .with_label(grid.col_label(col));
            crate::a11y::A11yChild::new(format!("colheader.{col}"), info)
        })
        .collect();
    crate::a11y::A11yChild::new(
        "header".to_string(),
        crate::a11y::A11yInfo::new()
            .with_role(crate::a11y::A11yRole::Row)
            .with_label("Header"),
    )
    .with_children(cells)
}

/// One visible body row: an optional leading row-number header cell
/// (when [`CellGrid::show_row_headers`]), then one
/// [`crate::a11y::A11yRole::Cell`] per visible column, carrying its text
/// and `with_selected` whenever `(row, col)` falls inside
/// [`CellGrid::selection_bounds`]. The *focused* cell (the cursor) is
/// named separately via [`CellGrid::a11y_focus_key`] rather than a
/// per-cell flag — the same split [`crate::a11y::tree::data_table_row`]
/// draws between `Row`'s `with_selected` and `DataTable::a11y_focus_key`.
fn cell_grid_row(grid: &CellGrid, r_pos: usize, row: &[Cell]) -> crate::a11y::A11yChild {
    let abs_row = grid.windowed_row(r_pos);
    let (sr0, sc0, sr1, sc1) = grid.selection_bounds();
    let mut cells = Vec::new();
    if grid.show_row_headers {
        let info = crate::a11y::A11yInfo::new()
            .with_role(crate::a11y::A11yRole::Cell)
            .with_label(grid.row_label(abs_row));
        cells.push(crate::a11y::A11yChild::new(
            format!("rowheader.{abs_row}"),
            info,
        ));
    }
    for (c_pos, cell) in row.iter().enumerate() {
        let abs_col = grid.windowed_col(c_pos);
        let selected = (sr0..=sr1).contains(&abs_row) && (sc0..=sc1).contains(&abs_col);
        let mut info = crate::a11y::A11yInfo::new()
            .with_role(crate::a11y::A11yRole::Cell)
            .with_selected(selected);
        if !cell.text.is_empty() {
            info = info.with_label(cell.text.clone());
        }
        cells.push(crate::a11y::A11yChild::new(
            format!("cell.{abs_row}.{abs_col}"),
            info,
        ));
    }
    crate::a11y::A11yChild::new(
        format!("row.{abs_row}"),
        crate::a11y::A11yInfo::new().with_role(crate::a11y::A11yRole::Row),
    )
    .with_children(cells)
}

// ── GUI paint: headers, gridlines, cursor ring, selection, cell text ──
//
// `CellGrid` has no bespoke `Backend::draw_cell_grid` method — like
// [`crate::primitives::icon_grid::IconGrid`], it paints exclusively
// through [`crate::backend::DrawsPrimitives::draw_primitive`] (see
// [`Primitive::paint`][crate::primitive::Primitive::paint] below), so
// this module is the only pixel rasteriser it has.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) mod native_surface_paint {
    use super::{Cell, CellGrid, CellGridLayout, CellKind};
    use crate::event::Rect;
    use crate::paint_surface::{fit_text_prefix, PaintSurface};
    use crate::primitives::data_table::ColumnAlign;
    use crate::style::Style;
    use crate::theme::Theme;
    use crate::types::Color;

    /// `col_x`/`col_w`'s text origin for a `text_w`-wide run under
    /// `align` — the same three-way split
    /// [`crate::primitives::data_table::native_surface_paint`]'s own
    /// (private) `align_text_x` computes, duplicated here rather than
    /// exposed from there since it's a single `match` over an already
    /// shared [`ColumnAlign`].
    fn align_text_x(col_x: f32, col_w: f32, text_w: f32, align: ColumnAlign) -> f32 {
        match align {
            ColumnAlign::Left => col_x,
            ColumnAlign::Center => col_x + (col_w - text_w) / 2.0,
            ColumnAlign::Right => col_x + col_w - text_w,
        }
    }

    /// Paint one already-formatted header label, bold and centred in
    /// `rect` — the same bold convention
    /// [`crate::primitives::data_table::native_surface_paint::paint_header`]
    /// uses for column titles.
    fn paint_header_label(surface: &mut dyn PaintSurface, label: &str, rect: Rect, theme: &Theme) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        surface.surface_push_clip(rect);
        let (raw_w, _) = surface.surface_measure_text_styled(label, true);
        let (text, tw) = if raw_w <= rect.width {
            (label.to_string(), raw_w)
        } else {
            fit_text_prefix(surface, label, true, rect.width)
        };
        let (_, th) = surface.surface_measure_text_styled(&text, true);
        let x = rect.x + (rect.width - tw).max(0.0) / 2.0;
        let y = rect.y + (rect.height - th).max(0.0) / 2.0;
        surface.surface_draw_text_run_styled(
            Rect::new(x, y, tw.max(1.0), th.max(1.0)),
            &text,
            theme.foreground,
            true,
            false,
            false,
            1.0,
        );
        surface.surface_pop_clip();
    }

    /// Paint one already-formatted body cell's text, honouring its
    /// [`crate::CellStyle`] — bold/italic/underline plus an optional
    /// foreground override — via [`PaintSurface::surface_draw_text_run_styled`].
    /// Ellipsis-truncated via the same shared [`fit_text_prefix`]
    /// [`crate::primitives::data_table::native_surface_paint::paint_cell`]
    /// uses, since a per-cell style flag has no parallel in
    /// `DataTable`'s own plain [`crate::StyledText`] cells.
    fn paint_cell_text(surface: &mut dyn PaintSurface, cell: &Cell, rect: Rect, theme: &Theme) {
        if cell.text.is_empty() || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let bold = cell.style.bold.unwrap_or(false);
        surface.surface_push_clip(rect);
        let (raw_w, _) = surface.surface_measure_text_styled(&cell.text, bold);
        let (text, tw) = if raw_w <= rect.width {
            (cell.text.clone(), raw_w)
        } else {
            fit_text_prefix(surface, &cell.text, bold, rect.width)
        };
        let (_, th) = surface.surface_measure_text_styled(&text, bold);
        let align = cell.style.effective_align(&cell.text);
        let x = align_text_x(rect.x, rect.width, tw, align);
        let y = rect.y + (rect.height - th).max(0.0) / 2.0;
        let fg = cell.style.fg.unwrap_or(theme.foreground);
        surface.surface_draw_text_run_styled(
            Rect::new(x, y, tw.max(1.0), th.max(1.0)),
            &text,
            fg,
            bold,
            cell.style.italic.unwrap_or(false),
            cell.style.underline.unwrap_or(false),
            1.0,
        );
        surface.surface_pop_clip();
    }

    /// Paint one cell's live edit buffer and caret through the pixel
    /// text field's own run painter
    /// ([`crate::primitives::form::paint_text_run_with_caret`]) — a solid
    /// selection band and a thin caret bar, with `placeholder` dimmed
    /// when `text` is empty. Takes the edit's text, caret/selection and
    /// colors directly rather than a `&CellGrid`, so any grid-shaped
    /// widget with its own inline cell editor (e.g.
    /// [`crate::primitives::data_table::DataTable`]) can paint it
    /// through the same helper [`paint`] uses for [`CellGrid::editing`]
    /// — this module's pixel twin of
    /// [`crate::primitives::cell_grid::paint_cells::paint_edit_cell`].
    ///
    /// `rect` is the cell's own resolved bounds (the same rect its plain
    /// text would paint into when no edit is active); the run clips to
    /// it so a buffer wider than the cell never spills into its
    /// neighbours.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_edit_cell(
        surface: &mut dyn PaintSurface,
        rect: Rect,
        text: &str,
        placeholder: &str,
        cursor: usize,
        selection_anchor: Option<usize>,
        fg: Color,
        muted_fg: Color,
        sel_bg: Color,
        accent_fg: Color,
    ) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        surface.surface_push_clip(rect);
        crate::primitives::form::paint_text_run_with_caret(
            surface,
            rect,
            rect.x,
            rect.width,
            text,
            placeholder,
            Some(cursor),
            selection_anchor,
            fg,
            muted_fg,
            sel_bg,
            accent_fg,
            false,
            '\0',
        );
        surface.surface_pop_clip();
    }

    /// The bounding rect of the resolved rectangular selection
    /// `(top, left, bottom, right)` — all inclusive absolute indices,
    /// see [`CellGrid::selection_bounds`] — over whichever of `layout`'s
    /// visible rows/columns fall inside it, or `None` when none do
    /// (the whole selection has scrolled out of view).
    ///
    /// Takes the bounding box of the matching spans rather than summing
    /// only contiguous ones, so a selection straddling the
    /// frozen/scrolled boundary (two separate runs in `layout.rows`/
    /// `layout.cols`) paints as one solid rect spanning the gap between
    /// them — a deliberate simplification a future issue can tighten to
    /// per-run rects if that gap ever reads as visually wrong.
    fn selection_rect(
        area: Rect,
        layout: &CellGridLayout,
        top: usize,
        left: usize,
        bottom: usize,
        right: usize,
    ) -> Option<Rect> {
        let mut y_bounds: Option<(f32, f32)> = None;
        for row in &layout.rows {
            if row.index >= top && row.index <= bottom {
                let (y0, y1) = (row.start, row.start + row.size);
                y_bounds = Some(match y_bounds {
                    Some((lo, hi)) => (lo.min(y0), hi.max(y1)),
                    None => (y0, y1),
                });
            }
        }
        let mut x_bounds: Option<(f32, f32)> = None;
        for col in &layout.cols {
            if col.index >= left && col.index <= right {
                let (x0, x1) = (col.start, col.start + col.size);
                x_bounds = Some(match x_bounds {
                    Some((lo, hi)) => (lo.min(x0), hi.max(x1)),
                    None => (x0, x1),
                });
            }
        }
        match (y_bounds, x_bounds) {
            (Some((yt, yb)), Some((xl, xr))) if yb > yt && xr > xl => {
                Some(Rect::new(area.x + xl, area.y + yt, xr - xl, yb - yt))
            }
            _ => None,
        }
    }

    /// Paint `grid`'s visible headers, cell backgrounds/text, gridlines,
    /// frozen-pane dividers, selection fill and cursor ring into `area`
    /// on `surface` — the entry point every GUI backend's
    /// [`crate::primitive::Primitive::paint`] goes through (`CellGrid`
    /// has no bespoke `Backend::draw_cell_grid` method, so this is its
    /// only pixel paint path).
    ///
    /// No scrollbar thumb is painted even when
    /// [`CellGrid::show_scrollbar`] reserves a strip for one — a visual
    /// scrollbar thumb is a follow-up, not part of this issue's
    /// acceptance criteria (gridlines/headers/cursor/selection/text).
    pub(crate) fn paint(
        grid: &CellGrid,
        area: Rect,
        layout: &CellGridLayout,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
    ) {
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }
        surface.surface_push_clip(area);
        surface.surface_fill_rect(area, theme.background);

        let body_left = area.x + layout.row_header_width;
        let body_top = area.y + layout.col_header_height;
        let body_right = area.x + layout.viewport_width - layout.scrollbar_width;
        let body_bottom = area.y + layout.viewport_height - layout.scrollbar_height;

        // ── Headers ──────────────────────────────────────────────────
        if layout.col_header_height > 0.0 {
            surface.surface_fill_rect(
                Rect::new(
                    area.x,
                    area.y,
                    layout.viewport_width,
                    layout.col_header_height,
                ),
                theme.tab_bar_bg,
            );
            for col in &layout.cols {
                let x = area.x + col.start;
                if col.size <= 0.0 || x + col.size <= body_left || x >= body_right {
                    continue;
                }
                let rect = Rect::new(x, area.y, col.size, layout.col_header_height);
                paint_header_label(surface, &grid.col_label(col.index), rect, theme);
            }
        }
        if layout.row_header_width > 0.0 {
            surface.surface_fill_rect(
                Rect::new(
                    area.x,
                    area.y,
                    layout.row_header_width,
                    layout.viewport_height,
                ),
                theme.tab_bar_bg,
            );
            for row in &layout.rows {
                let y = area.y + row.start;
                if row.size <= 0.0 || y + row.size <= body_top || y >= body_bottom {
                    continue;
                }
                let rect = Rect::new(area.x, y, layout.row_header_width, row.size);
                paint_header_label(surface, &grid.row_label(row.index), rect, theme);
            }
        }

        // ── Selection fill ───────────────────────────────────────────
        // Painted *before* cell backgrounds/text, the same solid-fill-
        // first convention `DataTable::paint_row` uses for its own
        // selection/hover bands: a cell's own background (an opaque
        // `surface_fill_rect`) and its text then composite on top of
        // this alpha wash rather than the wash landing over already-
        // painted glyphs and half-washing them out.
        let (sr0, sc0, sr1, sc1) = grid.selection_bounds();
        if let Some(rect) = selection_rect(area, layout, sr0, sc0, sr1, sc1) {
            surface.surface_fill_rect_alpha(rect, theme.selection_bg, theme.selection_alpha);
        }

        // ── Cell backgrounds + text ──────────────────────────────────
        for (r_pos, row_span) in layout.rows.iter().enumerate() {
            if row_span.size <= 0.0 {
                continue;
            }
            let Some(row_cells) = grid.cells.get(r_pos) else {
                continue;
            };
            let y = area.y + row_span.start;
            for (c_pos, col_span) in layout.cols.iter().enumerate() {
                if col_span.size <= 0.0 {
                    continue;
                }
                let Some(cell) = row_cells.get(c_pos) else {
                    continue;
                };
                let rect = Rect::new(area.x + col_span.start, y, col_span.size, row_span.size);
                let is_cursor = grid.cursor == (row_span.index, col_span.index);
                if let Some(bg) = cell.style.bg {
                    surface.surface_fill_rect(rect, bg);
                } else if let Some(stripe) =
                    grid.row_stripe_bg(layout, r_pos, row_span.index, theme)
                {
                    // A cell inside the current selection (which always
                    // covers at least the cursor itself) keeps the
                    // selection fill painted over this band earlier,
                    // so the stripe only shows through outside it.
                    let selected = (sr0..=sr1).contains(&row_span.index)
                        && (sc0..=sc1).contains(&col_span.index);
                    if !selected {
                        surface.surface_fill_rect(rect, stripe);
                    }
                }
                if let CellKind::Checkbox { checked } = cell.kind {
                    // The same real checkbox a label-less `Checkbox`
                    // paints — never a fork of it.
                    let bare_layout = crate::primitives::form::BareFieldLayout {
                        area: rect,
                        ..Default::default()
                    };
                    crate::primitives::form::paint_bare_field_pixels(
                        surface,
                        &bare_layout,
                        &crate::primitives::form::FieldKind::Toggle { value: checked },
                        false,
                        false,
                        theme,
                    );
                } else if is_cursor && grid.editing.is_some() {
                    // The inline editor overlay below paints this span
                    // instead, over the background `surface_fill_rect`
                    // above already cleared it to.
                } else {
                    paint_cell_text(surface, cell, rect, theme);
                }
            }
        }

        // ── Inline cell editor overlay ───────────────────────────────
        // Painted after the body loop above, so it replaces the cursor
        // cell's plain text rather than racing it, and before the
        // frozen-pane dividers below, so a divider still draws on top of
        // it exactly as it would over any other cell's text.
        if let Some(edit) = &grid.editing {
            let cursor_rect = layout
                .rows
                .iter()
                .find(|r| r.index == grid.cursor.0)
                .zip(layout.cols.iter().find(|c| c.index == grid.cursor.1))
                .map(|(r, c)| Rect::new(area.x + c.start, area.y + r.start, c.size, r.size));
            if let Some(rect) = cursor_rect {
                paint_edit_cell(
                    surface,
                    rect,
                    &edit.text,
                    edit.placeholder.as_deref().unwrap_or(""),
                    edit.cursor,
                    edit.selection_anchor,
                    theme.foreground,
                    theme.muted_fg,
                    theme.selection_bg,
                    theme.accent_fg,
                );
            }
        }

        // ── Gridlines ────────────────────────────────────────────────
        let body_w = (body_right - body_left).max(0.0);
        let body_h = (body_bottom - body_top).max(0.0);
        for row in &layout.rows {
            let y = area.y + row.start + row.size;
            if y < body_top || y > body_bottom {
                continue;
            }
            surface.surface_fill_rect(Rect::new(body_left, y - 0.5, body_w, 1.0), theme.separator);
        }
        for col in &layout.cols {
            let x = area.x + col.start + col.size;
            if x < body_left || x > body_right {
                continue;
            }
            surface.surface_fill_rect(Rect::new(x - 0.5, body_top, 1.0, body_h), theme.separator);
        }

        // ── Frozen-pane dividers ─────────────────────────────────────
        // A thicker (2px) rule right after the last frozen row/column —
        // distinct from the 1px gridlines above so the frozen boundary
        // reads as structural, the same way a spreadsheet's own "freeze
        // panes" divider does.
        if layout.frozen_rows > 0 && layout.frozen_rows < layout.rows.len() {
            let last = &layout.rows[layout.frozen_rows - 1];
            let y = area.y + last.start + last.size;
            surface.surface_fill_rect(Rect::new(body_left, y - 1.0, body_w, 2.0), theme.separator);
        }
        if layout.frozen_cols > 0 && layout.frozen_cols < layout.cols.len() {
            let last = &layout.cols[layout.frozen_cols - 1];
            let x = area.x + last.start + last.size;
            surface.surface_fill_rect(Rect::new(x - 1.0, body_top, 2.0, body_h), theme.separator);
        }

        // ── Cursor ring ──────────────────────────────────────────────
        if grid.has_focus {
            let cursor_rect = layout
                .rows
                .iter()
                .find(|r| r.index == grid.cursor.0)
                .zip(layout.cols.iter().find(|c| c.index == grid.cursor.1))
                .map(|(r, c)| Rect::new(area.x + c.start, area.y + r.start, c.size, r.size));
            if let Some(rect) = cursor_rect {
                surface.surface_stroke_rect(
                    rect,
                    theme.focus_ring_color(),
                    style.focus_ring_width.max(1.0),
                );
            }
        }

        surface.surface_pop_clip();
    }
}

/// [`crate::primitive::Primitive::Layout`] for [`CellGrid`]: the
/// absolute `area` [`crate::Primitive::layout`] was resolved for, plus the
/// resolved [`CellGridLayout`] itself.
///
/// `#[non_exhaustive]`: backend-returned, never constructed by a
/// consumer via struct literal, same convention as [`CellGridLayout`]
/// itself.
///
/// Unlike [`crate::DataTable`]/[`crate::ListView`]/[`crate::IconGrid`]'s
/// own `Primitive::Layout` types, not feature-gated: `CellGrid` has no
/// bespoke `Backend::draw_cell_grid` method, so it paints through
/// [`crate::frame::Surface::Widget`] via
/// [`crate::backend::DrawsPrimitives::draw_dyn`], which `ScreenLayout::draw`
/// calls unconditionally — gating this type behind a backend feature would
/// make `frame.rs` fail to compile in a zero-backend build.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CellGridPrimitiveLayout {
    pub area: Rect,
    /// The grid-local layout itself.
    pub layout: CellGridLayout,
    /// One character's advance in the laying-out backend's units — where
    /// the inline editor's characters fall, for placing its caret under
    /// the pointer.
    pub char_width: f32,
}

impl CellGridPrimitiveLayout {
    /// Hit-test at an absolute `(x, y)` — subtracts [`Self::area`]'s
    /// origin before delegating to [`CellGridLayout::hit_test`], whose
    /// own coordinates are grid-local.
    pub fn hit_test(&self, x: f32, y: f32) -> CellGridHit {
        self.layout.hit_test(x - self.area.x, y - self.area.y)
    }
}

impl crate::primitive::Primitive for CellGrid {
    type Layout = CellGridPrimitiveLayout;
    type Event = CellGridEvent;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// Round-trips through [`crate::frame::OwnedContent::CellGrid`], the
    /// variant [`crate::frame::capture_surface`] produces for a
    /// `CellGrid` reached through [`crate::frame::Surface::Widget`] via
    /// [`crate::primitive::DynWidget::capture`].
    fn capture(&self) -> crate::frame::OwnedContent {
        crate::frame::OwnedContent::CellGrid(self.clone())
    }

    /// No cheap width measurement (a fill column stretches to whatever
    /// width a host gives it, so there is no "natural" width to report);
    /// the height is [`Self::content_height`] — this grid's header plus
    /// every row at its own resolved height — so a host that wraps it in
    /// a `size: "content"` layout slot gets exactly that much rect
    /// instead of the whole remaining pane, with no extra opt-in flag on
    /// `self` needed.
    fn measure(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        avail: crate::primitive::Size,
    ) -> crate::NaturalSize {
        let _ = avail;
        crate::NaturalSize::new(
            None,
            Some(self.content_height(ctx.char_width, ctx.line_height)),
        )
    }

    /// The grid lays out at its resolved scroll ([`CellGrid::live`]).
    fn layout(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> Self::Layout {
        let scroll = crate::widget_state::with_widget_state_ref(Some(&self.id), |state| {
            state
                .and_then(|s| s.downcast_ref::<CellGridState>())
                .map(|s| s.navigated.get(&(self.row_scroll, self.col_scroll)))
        });
        self.live_at(scroll).layout_at(ctx, rect)
    }

    /// Paints through [`native_surface_paint::paint`] on every pixel
    /// backend (GTK/macOS/Win); a `tui`-only build has no
    /// [`crate::paint_surface::PaintSurface`] to paint into at all, so
    /// `self` reaching the screen there goes through [`Self::paint_cells`]
    /// below instead.
    fn paint(
        &self,
        layout: &Self::Layout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        self.live(env.widget_state_as::<CellGridState>())
            .paint_at(layout, surface, env);
    }

    /// The cell painter in [`paint_cells`], against the layout
    /// [`Self::layout`] resolved.
    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &Self::Layout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        let live = self.live(env.widget_state_as::<CellGridState>());
        paint_cells::paint(&live, layout.area, &layout.layout, cells, env.theme());
    }
}

impl CellGrid {
    /// This grid at `state`'s resolved scroll — the scroll its last
    /// [`CellGridEvent::Navigated`] moved to, while the descriptor still
    /// says what it said then (see
    /// [`crate::behaviour::row_window::HostLatch`]).
    pub fn live(&self, state: Option<&CellGridState>) -> std::borrow::Cow<'_, Self> {
        self.live_at(state.map(|s| s.navigated.get(&(self.row_scroll, self.col_scroll))))
    }

    fn live_at(&self, scroll: Option<(usize, usize)>) -> std::borrow::Cow<'_, Self> {
        match scroll {
            Some((row_scroll, col_scroll))
                if (row_scroll, col_scroll) != (self.row_scroll, self.col_scroll) =>
            {
                std::borrow::Cow::Owned(Self {
                    row_scroll,
                    col_scroll,
                    ..self.clone()
                })
            }
            _ => std::borrow::Cow::Borrowed(self),
        }
    }

    fn layout_at(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> CellGridPrimitiveLayout {
        // Same runtime discriminator `ListView`/`IconGrid`'s own
        // `Primitive::layout` use — see `LayoutCtx::units`'s own doc for
        // why `ctx.units()` (TUI's whole-cell `line_height` convention vs.
        // a real pixel font metric) is reliable even when both features
        // are compiled into the same binary.
        #[cfg(feature = "tui")]
        if ctx.units() == crate::primitive::Units::Cells {
            let layout = paint_cells::layout(self, rect);
            return CellGridPrimitiveLayout {
                area: rect,
                layout,
                char_width: ctx.char_width,
            };
        }

        // No live text measurer reaches `Primitive::layout` on a pixel
        // backend (its signature carries only `LayoutCtx`'s flat
        // `char_width`), so the row-header gutter's width is estimated
        // from the sheet's own digit count rather than any backend's
        // real glyph metrics — the same no-live-font fallback
        // [`crate::primitives::layout_metrics::pixel_tree_table_layout`]
        // already applies for a pixel backend with no live glyph
        // measurer reachable.
        let col_header_height = if self.show_col_headers {
            ctx.line_height
        } else {
            0.0
        };
        let row_header_width = if self.show_row_headers {
            let digits = if self.row_count == 0 {
                1
            } else {
                self.row_count.to_string().chars().count()
            };
            (digits as f32 + 1.0) * ctx.char_width
        } else {
            0.0
        };
        let (scrollbar_w, scrollbar_h) = if self.show_scrollbar {
            (ctx.char_width, ctx.line_height)
        } else {
            (0.0, 0.0)
        };
        let body_width = (rect.width - row_header_width - scrollbar_w).max(0.0);
        let resolved = self.with_native_sizes(ctx.char_width, ctx.line_height, body_width);
        let layout = resolved.resolve_layout(
            rect.width,
            rect.height,
            col_header_height,
            row_header_width,
            scrollbar_w,
            scrollbar_h,
        );
        CellGridPrimitiveLayout {
            area: rect,
            layout,
            char_width: ctx.char_width,
        }
    }

    /// Paints through [`native_surface_paint::paint`] on every pixel
    /// backend (GTK/macOS/Win); a `tui`-only build has no
    /// [`crate::paint_surface::PaintSurface`] to paint into at all, so
    /// `self` reaching the screen there goes through [`Self::paint_cells`]
    /// below instead, mirroring
    /// [`crate::primitives::icon_grid::IconGrid::paint`]'s identical
    /// split.
    ///
    /// Unlike `ListView`/`TreeView`/`DataTable`, there is no
    /// [`crate::primitive::PaintState`] to source here: those primitives
    /// layer a transient, backend-tracked hover/press index on top of an
    /// otherwise-static row layout, but `CellGrid`'s selection
    /// ([`CellGrid::selection_bounds`]), cursor ([`CellGrid::cursor`]) and
    /// focus ([`CellGrid::has_focus`]) are already persistent fields on
    /// `self` — [`native_surface_paint::paint`] reads them straight off
    /// `grid`, not off any per-frame state a caller threads in. There is
    /// nothing for a `PaintState` impl to add on top of that.
    fn paint_at(
        &self,
        layout: &CellGridPrimitiveLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        let theme = env.theme();
        let style = env.style();
        #[cfg(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        {
            native_surface_paint::paint(self, layout.area, &layout.layout, surface, theme, style);
        }
        #[cfg(not(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        )))]
        {
            let _ = (layout, surface, theme, style);
        }
    }
}

// ── Interactive: keyboard nav + mouse click/drag ────────────────────
//
// `CellGrid::cursor`/`selection_anchor`/`row_scroll`/`col_scroll`/
// `editing` are the per-frame descriptor fields a host rebuilds next
// frame (see the module doc) — not `Interactive::State`, since
// `Interactive::handle` only ever has `&self`. So every navigation
// method below computes the *new* values from `self`'s current ones
// and reports them via `CellGridEvent::Navigated`/`CellEdit*` rather
// than mutating anything in place; a host applies the event's fields
// onto its own `CellGrid` before painting the next frame, the same way
// it already applies `CellGridEvent::CellsRequested`.
//
// `CellGridState` holds only the interaction state with no `CellGrid`
// field of its own: the fixed corner of an in-progress mouse drag, and
// whether a drag-select inside the inline editor is in progress, both
// cleared on release.

impl WidgetAction for CellGridEvent {
    fn into_ui_event(self, id: WidgetId) -> UiEvent {
        UiEvent::CellGrid(id, self)
    }
}

/// [`Interactive::State`] for [`CellGrid`] — see this section's module
/// doc for why it carries only the in-progress drags.
///
/// `#[non_exhaustive]`: every consumer already builds this through
/// [`Default::default`] (there is no other way to get a [`crate::WidgetId`]-
/// keyed one started) rather than an exhaustive literal, so a future
/// field add here — like [`Self::keymap_edit`] — stays additive. See
/// `CLAUDE.md`'s *Downstream consumers* section.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct CellGridState {
    /// The selection's fixed corner for an in-progress mouse drag, set on
    /// a press and cleared on release — `None` whenever no drag is
    /// active.
    pub drag_anchor: Option<(usize, usize)>,
    /// The `(row_scroll, col_scroll)` the last
    /// [`CellGridEvent::Navigated`] moved to, against the descriptor's —
    /// the scroll the grid lays out at until the app answers, so
    /// [`Interactive::data_requested`] asks for the cells the move
    /// brings into view.
    pub navigated: crate::behaviour::row_window::HostLatch<(usize, usize)>,
    /// Whether a left press on the inline editor's text is still held,
    /// so pointer moves extend the edit's text selection.
    pub edit_drag: bool,
    /// Live [`keymap_edit::KeymapEditSession`] backing the active
    /// [`CellGrid::editing`] edit when [`CellGrid::edit_keymap`] is
    /// configured — see that module's doc. `None` whenever no such edit
    /// is in progress; rebuilt whenever the edit moves to a different
    /// cell.
    pub keymap_edit: KeymapEditSlot,
}

impl CellGrid {
    fn clamp_cell_abs(&self, cell: (usize, usize)) -> (usize, usize) {
        crate::cell_grid_nav::clamp_cell(self.row_count, self.col_count, cell)
    }

    /// Scroll offsets that bring `cursor` into view against `layout`'s
    /// already-resolved rows/columns, via
    /// [`crate::cell_grid_nav::ensure_visible_scroll`] — the viewport
    /// capacity comes from `layout`'s own row/column count at the
    /// *current* scroll position rather than a fresh zero-scroll probe
    /// (`Interactive::handle` has no `Backend`/`Rect` to resolve one
    /// with). For a sheet with uniform row/column sizing the
    /// two agree everywhere except right at the sheet's trailing edge,
    /// where this slightly undercounts capacity and so can scroll, at
    /// most, one page short of the controller's own result.
    fn ensure_visible_scroll(
        &self,
        layout: &CellGridLayout,
        cursor: (usize, usize),
    ) -> (usize, usize) {
        let body_rows = layout.rows.len().saturating_sub(layout.frozen_rows);
        let body_cols = layout.cols.len().saturating_sub(layout.frozen_cols);
        crate::cell_grid_nav::ensure_visible_scroll(
            self.row_count,
            self.col_count,
            self.frozen_rows,
            self.frozen_cols,
            body_rows,
            body_cols,
            self.row_scroll,
            self.col_scroll,
            cursor,
        )
    }

    /// Build the [`CellGridEvent::Navigated`] that moves the cursor to
    /// `cursor` (clamped into the sheet), with the selection anchor
    /// collapsed (`extend` false) or held/started at the current cursor
    /// (`extend` true), scrolled into view against `layout`.
    fn navigated(
        &self,
        cursor: (usize, usize),
        extend: bool,
        layout: &CellGridLayout,
    ) -> Handled<CellGridEvent> {
        if self.row_count == 0 || self.col_count == 0 {
            return Handled::Ignored;
        }
        let cursor = self.clamp_cell_abs(cursor);
        let selection_anchor = if extend {
            Some(self.selection_anchor.unwrap_or(self.cursor))
        } else {
            None
        };
        let (row_scroll, col_scroll) = self.ensure_visible_scroll(layout, cursor);
        Handled::Event(CellGridEvent::Navigated {
            cursor,
            selection_anchor,
            row_scroll,
            col_scroll,
        })
    }

    /// Move the cursor to `cell` (clamped into the sheet), collapse the
    /// selection, and scroll it into view against `layout` — the
    /// [`CellGridEvent::Navigated`] a host applies when it moves the cursor
    /// itself (a find jumping to its next match), the same event the
    /// grid's own keyboard and mouse navigation report. `layout` is the
    /// one this frame painted, from
    /// [`crate::DrawsPrimitives::layout_primitive`]'s
    /// [`CellGridPrimitiveLayout::layout`]. `None` for an empty sheet.
    pub fn navigate_to(
        &self,
        cell: (usize, usize),
        layout: &CellGridLayout,
    ) -> Option<CellGridEvent> {
        match self.navigated(cell, false, layout) {
            Handled::Event(event) => Some(event),
            _ => None,
        }
    }

    /// Scroll the body by `d_rows`/`d_cols` without moving the cursor or
    /// the selection, clamped so the last row and column can still reach
    /// the viewport — a wheel notch.
    fn scroll_by(
        &self,
        d_rows: isize,
        d_cols: isize,
        layout: &CellGridLayout,
    ) -> Handled<CellGridEvent> {
        let body_rows = layout.rows.len().saturating_sub(layout.frozen_rows);
        let body_cols = layout.cols.len().saturating_sub(layout.frozen_cols);
        // Once the sheet's last row (column) is on screen there is
        // nothing further to scroll to; until then the viewport's own
        // row (column) count is the capacity.
        let at_end = |spans: &[ResolvedSpan], total: usize| {
            spans.last().is_some_and(|span| span.index + 1 >= total)
        };
        let mut max_row = self
            .row_count
            .saturating_sub(self.frozen_rows)
            .saturating_sub(body_rows);
        if at_end(&layout.rows, self.row_count) {
            max_row = max_row.min(self.row_scroll);
        }
        let mut max_col = self
            .col_count
            .saturating_sub(self.frozen_cols)
            .saturating_sub(body_cols);
        if at_end(&layout.cols, self.col_count) {
            max_col = max_col.min(self.col_scroll);
        }
        let row_scroll = crate::primitives::scrollbar::scroll_by_clamped(
            self.row_scroll.min(max_row),
            d_rows,
            max_row,
        );
        let col_scroll = crate::primitives::scrollbar::scroll_by_clamped(
            self.col_scroll.min(max_col),
            d_cols,
            max_col,
        );
        if (row_scroll, col_scroll) == (self.row_scroll, self.col_scroll) {
            return Handled::Consumed;
        }
        Handled::Event(CellGridEvent::Navigated {
            cursor: self.cursor,
            selection_anchor: self.selection_anchor,
            row_scroll,
            col_scroll,
        })
    }

    fn navigate_by(
        &self,
        d_row: isize,
        d_col: isize,
        extend: bool,
        layout: &CellGridLayout,
    ) -> Handled<CellGridEvent> {
        let next = crate::cell_grid_nav::move_by(
            self.row_count,
            self.col_count,
            self.cursor,
            d_row,
            d_col,
        );
        self.navigated(next, extend, layout)
    }

    /// Tab (`forward`) / Shift+Tab: across the row, wrapping to the
    /// start of the next/previous row at a row boundary — never extends
    /// the selection, matching every spreadsheet's own Tab convention.
    fn navigate_tab(&self, forward: bool, layout: &CellGridLayout) -> Handled<CellGridEvent> {
        let next =
            crate::cell_grid_nav::move_tab(self.row_count, self.col_count, self.cursor, forward);
        self.navigated(next, false, layout)
    }

    /// Enter (`forward`) / Shift+Enter: down/up within the same column —
    /// never extends the selection.
    fn navigate_enter(&self, forward: bool, layout: &CellGridLayout) -> Handled<CellGridEvent> {
        let next = crate::cell_grid_nav::move_enter(self.row_count, self.cursor, forward);
        self.navigated(next, false, layout)
    }

    fn navigate_page(
        &self,
        forward: bool,
        extend: bool,
        layout: &CellGridLayout,
    ) -> Handled<CellGridEvent> {
        let body_rows = layout.rows.len().saturating_sub(layout.frozen_rows);
        let delta = crate::cell_grid_nav::page_delta(body_rows, forward);
        self.navigate_by(delta, 0, extend, layout)
    }

    fn navigate_select_all(&self, layout: &CellGridLayout) -> Handled<CellGridEvent> {
        let Some((cursor, anchor)) =
            crate::cell_grid_nav::select_all_bounds(self.row_count, self.col_count)
        else {
            return Handled::Ignored;
        };
        let (row_scroll, col_scroll) = self.ensure_visible_scroll(layout, cursor);
        Handled::Event(CellGridEvent::Navigated {
            cursor,
            selection_anchor: Some(anchor),
            row_scroll,
            col_scroll,
        })
    }

    fn navigate_select_row(&self, row: usize, layout: &CellGridLayout) -> Handled<CellGridEvent> {
        let Some((cursor, anchor)) =
            crate::cell_grid_nav::select_row_bounds(self.row_count, self.col_count, row)
        else {
            return Handled::Ignored;
        };
        let (row_scroll, col_scroll) = self.ensure_visible_scroll(layout, cursor);
        Handled::Event(CellGridEvent::Navigated {
            cursor,
            selection_anchor: Some(anchor),
            row_scroll,
            col_scroll,
        })
    }

    fn navigate_select_col(&self, col: usize, layout: &CellGridLayout) -> Handled<CellGridEvent> {
        let Some((cursor, anchor)) =
            crate::cell_grid_nav::select_col_bounds(self.row_count, self.col_count, col)
        else {
            return Handled::Ignored;
        };
        let (row_scroll, col_scroll) = self.ensure_visible_scroll(layout, cursor);
        Handled::Event(CellGridEvent::Navigated {
            cursor,
            selection_anchor: Some(anchor),
            row_scroll,
            col_scroll,
        })
    }

    /// A plain, unmodified character typed at the cursor with no active
    /// edit — starts a fresh one seeded with just that text, a
    /// spreadsheet's usual "typing replaces" convention.
    fn begin_typing(&self, text: impl Into<String>) -> Handled<CellGridEvent> {
        if self.row_count == 0 || self.col_count == 0 {
            return Handled::Ignored;
        }
        let text = text.into();
        let cursor = text.len();
        let (row, col) = self.cursor;
        Handled::Event(CellGridEvent::CellEditStarted {
            row,
            col,
            edit: CellEditState {
                text,
                cursor,
                selection_anchor: None,
                placeholder: None,
            },
        })
    }

    /// `CellGrid` has no cell content to seed the editor with (module
    /// doc), so F2 only reports the request — see
    /// [`CellGridEvent::CellEditRequested`]'s own doc.
    fn request_edit(&self) -> Handled<CellGridEvent> {
        if self.row_count == 0 || self.col_count == 0 {
            return Handled::Ignored;
        }
        let (row, col) = self.cursor;
        Handled::Event(CellGridEvent::CellEditRequested { row, col })
    }

    /// Space on the cursor's own [`CellKind::Checkbox`] cell: flips
    /// `checked`, with no [`CellGridEvent::Navigated`] side event — the
    /// cursor was already there, unlike a click that lands on a
    /// different cell (see [`Self::toggle_and_navigate`]).
    fn toggle_cursor_checkbox(&self, checked: bool) -> Handled<CellGridEvent> {
        let (row, col) = self.cursor;
        Handled::Event(CellGridEvent::CellToggled {
            row,
            col,
            checked: !checked,
        })
    }

    /// Dispatch one key with no active edit — arrows/Tab/Enter/
    /// PageUp/Down/Home/End (plain and Ctrl-jump), Ctrl+A, F2, Space on a
    /// checkbox cell, and plain typing.
    fn handle_key_idle(
        &self,
        key: &Key,
        modifiers: &Modifiers,
        layout: &CellGridLayout,
    ) -> Handled<CellGridEvent> {
        // Checked ahead of every other arm (including plain typing,
        // which would otherwise treat a bare space as the start of an
        // edit) — a checkbox cell's Space is always a toggle, regardless
        // of modifiers.
        if let (Key::Char(' '), Some(checked)) =
            (key, self.checkbox_at(self.cursor.0, self.cursor.1))
        {
            return self.toggle_cursor_checkbox(checked);
        }
        let extend = modifiers.shift;
        let jump = modifiers.ctrl || modifiers.cmd;
        match key {
            Key::Named(NamedKey::Up) if jump => self.navigated((0, self.cursor.1), extend, layout),
            Key::Named(NamedKey::Down) if jump => {
                let row = self.row_count.saturating_sub(1);
                self.navigated((row, self.cursor.1), extend, layout)
            }
            Key::Named(NamedKey::Left) if jump => {
                self.navigated((self.cursor.0, 0), extend, layout)
            }
            Key::Named(NamedKey::Right) if jump => {
                let col = self.col_count.saturating_sub(1);
                self.navigated((self.cursor.0, col), extend, layout)
            }
            Key::Named(NamedKey::Up) => self.navigate_by(-1, 0, extend, layout),
            Key::Named(NamedKey::Down) => self.navigate_by(1, 0, extend, layout),
            Key::Named(NamedKey::Left) => self.navigate_by(0, -1, extend, layout),
            Key::Named(NamedKey::Right) => self.navigate_by(0, 1, extend, layout),

            // A translating backend reports Shift+Tab as `BackTab`; a
            // raw `Tab` with the shift bit still set is handled the same
            // way so either convention works.
            Key::Named(NamedKey::Tab) if !modifiers.shift => self.navigate_tab(true, layout),
            Key::Named(NamedKey::Tab) | Key::Named(NamedKey::BackTab) => {
                self.navigate_tab(false, layout)
            }

            Key::Named(NamedKey::Enter) => self.navigate_enter(!modifiers.shift, layout),

            Key::Named(NamedKey::PageUp) => self.navigate_page(false, extend, layout),
            Key::Named(NamedKey::PageDown) => self.navigate_page(true, extend, layout),

            Key::Named(NamedKey::Home) if jump => self.navigated((0, 0), extend, layout),
            Key::Named(NamedKey::End) if jump => {
                let row = self.row_count.saturating_sub(1);
                let col = self.col_count.saturating_sub(1);
                self.navigated((row, col), extend, layout)
            }
            Key::Named(NamedKey::Home) => self.navigated((self.cursor.0, 0), extend, layout),
            Key::Named(NamedKey::End) => {
                let col = self.col_count.saturating_sub(1);
                self.navigated((self.cursor.0, col), extend, layout)
            }

            Key::Char('a') if jump => self.navigate_select_all(layout),

            // F2: no cell content to seed the editor with (module doc),
            // so only the request is reported.
            Key::Named(NamedKey::F(2)) => self.request_edit(),

            // Any other plain character starts a fresh edit seeded with
            // just that character, replacing whatever was there. Must
            // come after the `Key::Char('a') if jump` arm above so
            // Ctrl/Cmd+A still selects the whole sheet instead of
            // starting an edit.
            Key::Char(c) if !jump => self.begin_typing(c.to_string()),

            _ => Handled::Ignored,
        }
    }

    /// Route one editing event — a key the grid did not claim, or
    /// committed text — to `edit`'s buffer through the shared flat-value
    /// editing handler (the one [`crate::TextField`] and `Form`'s text
    /// row use), reporting a changed buffer, caret or selection as
    /// [`CellGridEvent::CellEditChanged`]. Ctrl/Cmd+C and Ctrl/Cmd+X copy
    /// the selection out through `cx`; with nothing selected they answer
    /// `Ignored`, so the chord bubbles to the app's accelerators. The
    /// editor keeps no undo history between events, so Ctrl/Cmd+Z and
    /// Ctrl/Cmd+Shift+Z always answer `Ignored` the same way.
    fn edit_event(
        &self,
        edit: &CellEditState,
        event: &RoutedEvent,
        offset_at: &dyn Fn(Point) -> Option<usize>,
        state: &mut CellGridState,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        use crate::behaviour::text_edit::{
            flat_selected_text, handle_flat_edit_event, EditIntent, FlatEditOutcome, FlatEditState,
        };
        let cursor = edit.cursor.min(edit.text.len());
        if let RoutedEvent::Key(key) = event {
            if matches!(
                EditIntent::from_key(&key.key, key.modifiers),
                Some(EditIntent::Copy | EditIntent::Cut)
            ) && flat_selected_text(&edit.text, cursor, edit.selection_anchor).is_none()
            {
                return Handled::Ignored;
            }
        }
        let mut flat = FlatEditState {
            cursor: Some(cursor),
            anchor: edit.selection_anchor,
            dragging: state.edit_drag,
            ..Default::default()
        };
        let before = flat.clone();
        let outcome = handle_flat_edit_event(
            &edit.text,
            Some(edit.cursor),
            edit.selection_anchor,
            &mut flat,
            event,
            offset_at,
            cx,
        );
        state.edit_drag = flat.dragging;
        let text = match outcome {
            FlatEditOutcome::Changed(text) => text,
            FlatEditOutcome::Consumed if flat != before => edit.text.clone(),
            FlatEditOutcome::Consumed => return Handled::Consumed,
            FlatEditOutcome::Ignored => return Handled::Ignored,
        };
        let (row, col) = self.cursor;
        Handled::Event(CellGridEvent::CellEditChanged {
            row,
            col,
            edit: CellEditState {
                text,
                cursor: flat.cursor.unwrap_or(0),
                selection_anchor: flat.anchor,
                placeholder: edit.placeholder.clone(),
            },
        })
    }

    /// Dispatch one key while [`Self::editing`] is active — Escape
    /// cancels; Enter/Tab/the arrow keys commit, the same Excel-matching
    /// convention `handle_key_idle` already applies when nothing is being
    /// edited, and, via `cx`, also [`EventCx::emit`] the resulting
    /// [`CellGridEvent::Navigated`] as a second, extra event —
    /// [`Interactive::handle`] can only return one [`Handled::Event`],
    /// and the commit itself is the more specific of the two; everything
    /// else edits the in-progress text.
    ///
    /// Which of Left/Right/Home/End commit and which move the caret
    /// depends on [`Self::edit_mode`] — see the module doc's "Edit modes"
    /// section. F2 always bubbles so the host can switch that mode.
    fn handle_key_editing(
        &self,
        edit: &CellEditState,
        key: &Key,
        modifiers: &Modifiers,
        layout: &CellGridLayout,
        state: &mut CellGridState,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        let (row, col) = self.cursor;
        // Only `Edit` opts the horizontal keys into caret motion, so a
        // mode added later to this `#[non_exhaustive]` enum keeps the
        // committing default until it says otherwise.
        let caret_moves_in_text = matches!(self.edit_mode, CellEditMode::Edit);
        let mut commit_and =
            |nav: Handled<CellGridEvent>, state: &mut CellGridState| -> Handled<CellGridEvent> {
                if let Handled::Event(navigated) = nav {
                    cx.emit(navigated.into_ui_event(cx.id));
                }
                // The commit ends this cell's edit, so the keymap session
                // backing it (if any) must not outlive it — otherwise a later
                // `F2` on the *same* cell would resume mid-chord or mid-mode
                // instead of starting fresh. See `keymap_session`'s own doc
                // for the second line of defence this takes if some other
                // commit/cancel path the grid doesn't own ends the edit
                // first.
                state.keymap_edit.0 = None;
                Handled::Event(CellGridEvent::CellEditCommitted {
                    row,
                    col,
                    text: edit.text.clone(),
                })
            };

        match key {
            // With `edit_keymap` configured and an active session not
            // already in its base mode (vim's Insert/Visual, say),
            // Escape goes to the keymap first so it can step back to
            // Normal — only a *second* Escape (the session now reports
            // `is_base_mode`) cancels. With no keymap, or a session
            // already at rest, Escape cancels immediately, exactly as it
            // always has.
            Key::Named(NamedKey::Escape)
                if self.edit_keymap.is_some()
                    && state
                        .keymap_edit
                        .0
                        .as_ref()
                        .is_some_and(|s| s.cell() == (row, col) && !s.is_base_mode()) =>
            {
                self.keymap_edit_event(edit, key, modifiers, state)
            }
            Key::Named(NamedKey::Escape) => {
                state.keymap_edit.0 = None;
                Handled::Event(CellGridEvent::CellEditCancelled { row, col })
            }
            Key::Named(NamedKey::Enter) => {
                commit_and(self.navigate_enter(!modifiers.shift, layout), state)
            }
            Key::Named(NamedKey::Tab) if !modifiers.shift => {
                commit_and(self.navigate_tab(true, layout), state)
            }
            Key::Named(NamedKey::Tab) | Key::Named(NamedKey::BackTab) => {
                commit_and(self.navigate_tab(false, layout), state)
            }
            Key::Named(NamedKey::Up) => commit_and(self.navigate_by(-1, 0, false, layout), state),
            Key::Named(NamedKey::Down) => commit_and(self.navigate_by(1, 0, false, layout), state),
            // Left/Right commit and move the grid cursor in
            // `CellEditMode::Enter`; in `CellEditMode::Edit` they fall
            // through to the text editor below instead, so the caret
            // moves inside the buffer and Shift extends the text
            // selection. Home/End reach that editor in both modes
            // already, having no arm of their own here.
            Key::Named(NamedKey::Left) if !caret_moves_in_text => {
                commit_and(self.navigate_by(0, -1, false, layout), state)
            }
            Key::Named(NamedKey::Right) if !caret_moves_in_text => {
                commit_and(self.navigate_by(0, 1, false, layout), state)
            }

            // Switching edit mode is the host's decision, not the grid's,
            // so F2 bubbles rather than dying as a key the text editor
            // does not interpret.
            Key::Named(NamedKey::F(2)) => Handled::Ignored,

            // An Alt chord (a menu accelerator) is not this widget's to
            // claim; AltGr arrives as Ctrl+Alt and still types.
            Key::Char(_) if modifiers.alt && !modifiers.ctrl => Handled::Ignored,
            _ => match if self.edit_keymap.is_some() {
                self.keymap_edit_event(edit, key, modifiers, state)
            } else {
                self.edit_event(
                    edit,
                    &RoutedEvent::Key(KeyEvent {
                        key: key.clone(),
                        modifiers: *modifiers,
                        repeat: false,
                    }),
                    &|_| None,
                    state,
                    cx,
                )
            } {
                // A key the editor does not interpret (F-keys, a bare
                // Ctrl/Cmd chord) bubbles when chorded so the app's
                // accelerators still see it; any other key stays inside
                // the edit.
                Handled::Ignored if !(modifiers.ctrl || modifiers.cmd) => Handled::Consumed,
                other => other,
            },
        }
    }

    /// The live [`keymap_edit::KeymapEditSession`] for the cell currently
    /// being edited, creating a fresh one seeded from `edit` if `state`
    /// doesn't already hold one for this exact cell — [`Self::edit_keymap`]
    /// must already be `Some`. A session is never reused across a
    /// different cell: the app may seed a *new* [`Self::editing`] at any
    /// time (an app-driven edit, not just this grid's own), and a stale
    /// session's engine state (mode, pending count, `.` register) has
    /// nothing to do with a different cell's text.
    ///
    /// A session for the *same* cell is also rebuilt, rather than reused,
    /// when its own [`keymap_edit::KeymapEditSession::text`]/
    /// [`keymap_edit::KeymapEditSession::cursor_and_anchor`] disagree with
    /// `edit`. `edit` is the app's own copy of [`Self::editing`], and the
    /// app owns it: it can end an edit (a commit or cancel it drove
    /// itself, a tab switch that dropped `editing` to `None` then seeded
    /// it again), reformat a just-committed value, or feed a paste/caret
    /// click through the grid's own bespoke editor rather than this
    /// session (see `handle_event`'s `RoutedEvent::Text`/`Pointer` arms
    /// while `editing` is active) — all without this widget's own commit
    /// arms (see `handle_key_editing`'s `commit_and`) running to clear the
    /// slot first. A mismatch here is exactly that kind of staleness;
    /// rebuilding from `edit` is the only way back in sync, even though
    /// it loses whatever mode/pending-count/`.` register state the stale
    /// session held, exactly as a brand-new edit on this cell would.
    fn keymap_session<'a>(
        &self,
        edit: &CellEditState,
        state: &'a mut CellGridState,
    ) -> &'a mut keymap_edit::KeymapEditSession {
        let cell = self.cursor;
        let stale = match &state.keymap_edit.0 {
            None => true,
            Some(s) if s.cell() != cell => true,
            Some(s) => {
                s.text() != edit.text
                    || s.cursor_and_anchor() != (edit.cursor, edit.selection_anchor)
            }
        };
        if stale {
            let kind = self
                .edit_keymap
                .expect("caller only calls this with edit_keymap set");
            state.keymap_edit.0 = Some(keymap_edit::KeymapEditSession::new(
                cell,
                &edit.text,
                edit.cursor,
                edit.selection_anchor,
                kind.build(),
            ));
        }
        state
            .keymap_edit
            .0
            .as_mut()
            .expect("just set to Some above")
    }

    /// Feeds one key to the [`Self::edit_keymap`]-driven session for the
    /// cell being edited (creating it first if needed — see
    /// [`Self::keymap_session`]), reporting the resulting buffer as
    /// [`CellGridEvent::CellEditChanged`]. A Ctrl/Cmd chord the keymap
    /// left the buffer and caret exactly as they were bubbles instead, the
    /// same convention [`Self::edit_event`] follows for its own editor.
    fn keymap_edit_event(
        &self,
        edit: &CellEditState,
        key: &Key,
        modifiers: &Modifiers,
        state: &mut CellGridState,
    ) -> Handled<CellGridEvent> {
        let (row, col) = self.cursor;
        let session = self.keymap_session(edit, state);
        let before = (session.text(), session.cursor_and_anchor());
        session.handle_key(key.clone(), *modifiers);
        let text = session.text();
        let (cursor, selection_anchor) = session.cursor_and_anchor();
        if (modifiers.ctrl || modifiers.cmd) && (text.clone(), (cursor, selection_anchor)) == before
        {
            return Handled::Ignored;
        }
        Handled::Event(CellGridEvent::CellEditChanged {
            row,
            col,
            edit: CellEditState {
                text,
                cursor,
                selection_anchor,
                placeholder: edit.placeholder.clone(),
            },
        })
    }

    /// Whether the [`Self::edit_keymap`]-driven session for `edit`'s
    /// cell is mid-chord or mid-count (vim's `d` waiting for its motion,
    /// a pending count) — see `keymap_edit`'s module doc, "Host
    /// key-intercept contract". A host that wants to act on the *next*
    /// key itself (skip giving it to this widget's own `handle` at all)
    /// must check this first and not do so while it answers `true`;
    /// `false` with no `edit_keymap` configured or no session yet, since
    /// there is nothing pending to disturb either way.
    #[must_use]
    pub fn edit_keymap_has_pending_input(&self, state: &CellGridState) -> bool {
        state
            .keymap_edit
            .0
            .as_ref()
            .is_some_and(|s| s.cell() == self.cursor && s.has_pending_normal_input())
    }

    /// A host's own edit into the active [`Self::edit_keymap`]-driven
    /// session, made *without* going through its `Keymap` at all — see
    /// `keymap_edit`'s module doc, "Host key-intercept contract". `text`
    /// replaces the session's active selection if any, else is inserted
    /// at its caret; the caret lands right after it.
    ///
    /// For a host driving this widget through [`Interactive::handle`]
    /// itself (the "hand-rolled dispatch" pattern — see
    /// `examples/common/cell_grid_demo.rs`) rather than the generic
    /// [`crate::frame_tree::FrameTree`] routing engine, which owns
    /// [`Self::State`] itself and so has no way to reach it between
    /// events.
    ///
    /// Returns the resulting buffer as [`CellGridEvent::CellEditChanged`]
    /// — apply it to [`Self::editing`] exactly as a normal `handle` call's
    /// result — or [`Handled::Ignored`] when [`Self::edit_keymap`] isn't
    /// configured.
    pub fn insert_bypassing_keymap(
        &self,
        edit: &CellEditState,
        text: &str,
        state: &mut CellGridState,
    ) -> Handled<CellGridEvent> {
        if self.edit_keymap.is_none() {
            return Handled::Ignored;
        }
        let session = self.keymap_session(edit, state);
        session.insert_at_cursor(text);
        self.keymap_edit_changed_event(session, edit)
    }

    /// A host's own replace of an explicit *byte* `range` of `edit.text`
    /// in the active [`Self::edit_keymap`]-driven session, made *without*
    /// going through its `Keymap` at all — see `keymap_edit`'s module
    /// doc, "Host key-intercept contract". Unlike
    /// [`Self::insert_bypassing_keymap`], which always acts on the
    /// session's current selection, `range` can name any span of
    /// `edit.text` — quadracalc's point mode extending a cell reference
    /// it inserted earlier, say, once the caret has moved past it. The
    /// caret lands right after the replacement, any selection collapsed.
    ///
    /// Returns the resulting buffer as [`CellGridEvent::CellEditChanged`]
    /// — apply it to [`Self::editing`] exactly as a normal `handle` call's
    /// result — or [`Handled::Ignored`] when [`Self::edit_keymap`] isn't
    /// configured.
    pub fn replace_range_bypassing_keymap(
        &self,
        edit: &CellEditState,
        range: std::ops::Range<usize>,
        text: &str,
        state: &mut CellGridState,
    ) -> Handled<CellGridEvent> {
        if self.edit_keymap.is_none() {
            return Handled::Ignored;
        }
        let session = self.keymap_session(edit, state);
        session.replace_range(range, text);
        self.keymap_edit_changed_event(session, edit)
    }

    /// The [`CellGridEvent::CellEditChanged`] for `edit`'s cell once a
    /// bypassing-keymap edit ([`Self::insert_bypassing_keymap`]/
    /// [`Self::replace_range_bypassing_keymap`]) has already been applied
    /// to `session` — shared so the two don't each re-derive the same
    /// event shape from the session's post-edit buffer and caret.
    fn keymap_edit_changed_event(
        &self,
        session: &keymap_edit::KeymapEditSession,
        edit: &CellEditState,
    ) -> Handled<CellGridEvent> {
        let (row, col) = self.cursor;
        let (cursor, selection_anchor) = session.cursor_and_anchor();
        Handled::Event(CellGridEvent::CellEditChanged {
            row,
            col,
            edit: CellEditState {
                text: session.text(),
                cursor,
                selection_anchor,
                placeholder: edit.placeholder.clone(),
            },
        })
    }

    /// The [`Self::edit_keymap`]-driven session's own mode name for
    /// `edit`'s cell — `""` with no `edit_keymap` configured, no session
    /// yet, or a non-modal keymap that hasn't reported one — e.g.
    /// quadracalc's formula bar showing "Insert"/"Normal" next to it
    /// while a vim-keymap edit is open. See
    /// [`keymap_edit::KeymapEditSession::mode_label`], which this exposes
    /// since that type itself is crate-private.
    #[must_use]
    pub fn edit_keymap_mode_label<'a>(&self, state: &'a CellGridState) -> &'a str {
        state
            .keymap_edit
            .0
            .as_ref()
            .filter(|s| s.cell() == self.cursor)
            .map(keymap_edit::KeymapEditSession::mode_label)
            .unwrap_or("")
    }

    /// The byte offset into `text` under screen x `p.x`, given the
    /// resolved column span it was painted in and one character's screen
    /// width — the nearest character boundary to `p.x` (clamped to the
    /// text), shared by [`Self::edit_offset_at`] (caret inside an
    /// already-active edit) and [`Self::start_click_edit`]
    /// ([`Self::edit_on_click`]'s own click-to-edit, which has no
    /// [`CellEditState`] yet to place a caret in).
    fn text_click_offset(text: &str, col: &ResolvedSpan, char_width: f32, p: Point) -> usize {
        let chars = ((p.x - col.start) / char_width.max(f32::EPSILON))
            .floor()
            .max(0.0) as usize;
        crate::behaviour::text_edit::col_to_byte(text, chars)
    }

    /// The byte offset into `edit`'s text under widget-local point `p` —
    /// see [`Self::text_click_offset`]. `None` when the cursor column is
    /// scrolled out of view.
    fn edit_offset_at(
        &self,
        edit: &CellEditState,
        layout: &CellGridPrimitiveLayout,
        p: Point,
    ) -> Option<usize> {
        let col = layout
            .layout
            .cols
            .iter()
            .find(|c| c.index == self.cursor.1)?;
        Some(Self::text_click_offset(
            &edit.text,
            col,
            layout.char_width,
            p,
        ))
    }

    /// A click or Space toggling the checkbox at `(row, col)` (`checked`
    /// is its *current* value): reports [`CellGridEvent::CellToggled`],
    /// plus — since a mouse click can land on a cell other than
    /// [`Self::cursor`] — the cursor-moving [`CellGridEvent::Navigated`]
    /// that move produces, emitted as a second event via [`EventCx::emit`]
    /// the same way [`Self::handle_key_editing`]'s `commit_and` does for
    /// a committed edit (`Interactive::handle` can only return the one
    /// more specific of the two).
    fn toggle_and_navigate(
        &self,
        row: usize,
        col: usize,
        checked: bool,
        extend: bool,
        layout: &CellGridLayout,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        if let Handled::Event(navigated) = self.navigated((row, col), extend, layout) {
            cx.request_focus(None);
            cx.emit(navigated.into_ui_event(cx.id));
        }
        Handled::Event(CellGridEvent::CellToggled {
            row,
            col,
            checked: !checked,
        })
    }

    /// [`Self::edit_on_click`]'s own click-to-edit, or any double-click
    /// on an editable cell regardless of that setting: moves the cursor
    /// to `(row, col)` (the same side [`CellGridEvent::Navigated`]
    /// [`Self::toggle_and_navigate`] emits), then starts an inline edit
    /// seeded with that cell's own current text, caret placed at the
    /// clicked column via [`Self::text_click_offset`] rather than at the
    /// end the way a plain typed character does in [`Self::begin_typing`].
    fn start_click_edit(
        &self,
        row: usize,
        col: usize,
        local: Point,
        layout: &CellGridPrimitiveLayout,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        if let Handled::Event(navigated) = self.navigated((row, col), false, &layout.layout) {
            cx.request_focus(None);
            cx.emit(navigated.into_ui_event(cx.id));
        }
        let text = self.cell_text_at(row, col).to_string();
        let cursor = layout
            .layout
            .cols
            .iter()
            .find(|c| c.index == col)
            .map(|span| Self::text_click_offset(&text, span, layout.char_width, local))
            .unwrap_or(text.len());
        Handled::Event(CellGridEvent::CellEditStarted {
            row,
            col,
            edit: CellEditState {
                text,
                cursor,
                selection_anchor: None,
                placeholder: None,
            },
        })
    }

    /// `PointerKind::Down(MouseButton::Left)` with no active edit —
    /// hit-tests `local` and navigates/selects/toggles/starts an edit
    /// accordingly, requesting focus and starting a drag. A press on a
    /// [`CellKind::Checkbox`] cell always toggles it
    /// ([`Self::toggle_and_navigate`]); otherwise, with
    /// [`Self::edit_on_click`] set and no Shift held, it starts an inline
    /// edit there instead of only navigating
    /// ([`Self::start_click_edit`]). Every press on a body cell also
    /// reports [`CellGridEvent::CellClicked`] alongside whichever of
    /// those becomes the primary event.
    fn handle_mouse_down(
        &self,
        state: &mut CellGridState,
        local: Point,
        modifiers: &Modifiers,
        layout: &CellGridPrimitiveLayout,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        // `local` is already relative to this widget's own area (see
        // `RoutedEvent::Pointer`'s own doc), the same frame
        // `CellGridLayout::hit_test` expects — unlike
        // `CellGridPrimitiveLayout::hit_test`, which subtracts
        // `layout.area`'s origin from an absolute position.
        let hit = layout.layout.hit_test(local.x, local.y);
        if let CellGridHit::Cell(r, c) = hit {
            cx.emit(
                CellGridEvent::CellClicked {
                    row: r,
                    col: c,
                    button: MouseButton::Left,
                }
                .into_ui_event(cx.id),
            );
            if let Some(checked) = self.checkbox_at(r, c) {
                return self.toggle_and_navigate(
                    r,
                    c,
                    checked,
                    modifiers.shift,
                    &layout.layout,
                    cx,
                );
            }
            if self.edit_on_click && !modifiers.shift {
                return self.start_click_edit(r, c, local, layout, cx);
            }
        }
        let result = match hit {
            CellGridHit::Cell(r, c) => self.navigated((r, c), modifiers.shift, &layout.layout),
            CellGridHit::ColumnHeader(c) => self.navigate_select_col(c, &layout.layout),
            CellGridHit::RowHeader(r) => self.navigate_select_row(r, &layout.layout),
            CellGridHit::Corner => self.navigate_select_all(&layout.layout),
            CellGridHit::VScrollbar | CellGridHit::HScrollbar | CellGridHit::Empty => {
                return Handled::Ignored;
            }
        };
        // The drag anchor is always the *fixed* corner of whatever
        // selection the press just produced — never the just-clicked
        // cell itself when that differs, so a drag that follows
        // continues extending from the same corner the click
        // established.
        if let Handled::Event(CellGridEvent::Navigated {
            cursor,
            selection_anchor,
            ..
        }) = &result
        {
            cx.request_focus(None);
            cx.capture_pointer();
            state.drag_anchor = Some(selection_anchor.unwrap_or(*cursor));
        }
        result
    }

    /// `PointerKind::DoubleClick(MouseButton::Left)` with no active edit
    /// — on a [`CellKind::Checkbox`] cell, the same toggle a single click
    /// already performs; on any other cell, [`Self::start_click_edit`]
    /// regardless of [`Self::edit_on_click`] (a real spreadsheet's own
    /// "double-click always opens the cell for editing" convention,
    /// layered on top of that flag's single-click opt-in). `Ignored` when
    /// the double-click lands outside the body.
    fn handle_double_click(
        &self,
        local: Point,
        modifiers: &Modifiers,
        layout: &CellGridPrimitiveLayout,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        let CellGridHit::Cell(r, c) = layout.layout.hit_test(local.x, local.y) else {
            return Handled::Ignored;
        };
        if let Some(checked) = self.checkbox_at(r, c) {
            return self.toggle_and_navigate(r, c, checked, modifiers.shift, &layout.layout, cx);
        }
        self.start_click_edit(r, c, local, layout, cx)
    }

    /// `PointerKind::Move` while a drag is active (the pointer is
    /// captured — see [`EventHost::capture_pointer`](crate::interactive::EventHost::capture_pointer)):
    /// extends the selection to whichever cell `local` lands on, or
    /// `Consumed` with no change for a move that lands outside the body
    /// (over a header, scrollbar or empty space).
    fn handle_mouse_move(
        &self,
        state: &CellGridState,
        local: Point,
        layout: &CellGridPrimitiveLayout,
    ) -> Handled<CellGridEvent> {
        let Some(anchor) = state.drag_anchor else {
            return Handled::Ignored;
        };
        let CellGridHit::Cell(r, c) = layout.layout.hit_test(local.x, local.y) else {
            return Handled::Consumed;
        };
        let cursor = self.clamp_cell_abs((r, c));
        let (row_scroll, col_scroll) = self.ensure_visible_scroll(&layout.layout, cursor);
        Handled::Event(CellGridEvent::Navigated {
            cursor,
            selection_anchor: Some(anchor),
            row_scroll,
            col_scroll,
        })
    }
}

impl Interactive for CellGrid {
    type State = CellGridState;
    type Action = CellGridEvent;

    /// One focus stop as a whole — `CellGrid` manages its own internal
    /// cursor/selection via [`Self::handle`]'s own key dispatch rather
    /// than declaring a [`FocusSpec::Children`] stop per cell (which
    /// would need a host's tab order to walk every cell in a
    /// million-row sheet). `FocusSpec::None` for an empty sheet — there
    /// is no cell for the cursor to land on.
    ///
    /// A non-empty sheet's `FocusSpec::Stop` is a deliberate keyboard
    /// trap, the same way a real spreadsheet's grid is: `Self::handle`'s
    /// idle path claims `Tab`/`Shift+Tab` for cell-to-cell movement
    /// (`Self::navigate_tab`), ahead of a host's own Tab-cycling step, so
    /// neither key ever moves focus off the grid. A host that wants an
    /// escape hatch needs its own key (Escape, Ctrl+Tab, …) routed
    /// before this widget sees the event.
    fn focus(&self) -> FocusSpec {
        if self.row_count == 0 || self.col_count == 0 {
            FocusSpec::None
        } else {
            FocusSpec::Stop
        }
    }

    /// Handles `event`, latching the scroll a
    /// [`CellGridEvent::Navigated`] moves to.
    fn handle(
        &self,
        state: &mut CellGridState,
        event: &RoutedEvent,
        layout: &Self::Layout,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        let out = self.handle_event(state, event, layout, cx);
        if let Handled::Event(CellGridEvent::Navigated {
            row_scroll,
            col_scroll,
            ..
        }) = &out
        {
            state.navigated.set(
                &(self.row_scroll, self.col_scroll),
                (*row_scroll, *col_scroll),
            );
        }
        out
    }

    /// The cells the visible range needs that the descriptor has not
    /// loaded — [`CellGrid::cells_requested`] against the layout at the
    /// grid's resolved scroll. No repeat suppression: a covered range
    /// answers `None`.
    fn data_requested(
        &self,
        state: &mut CellGridState,
        layout: &CellGridPrimitiveLayout,
    ) -> Option<UiEvent> {
        let _ = state;
        self.cells_requested(&layout.layout)
            .map(|event| UiEvent::CellGrid(self.id, event))
    }
}

impl CellGrid {
    fn handle_event(
        &self,
        state: &mut CellGridState,
        event: &RoutedEvent,
        layout: &CellGridPrimitiveLayout,
        cx: &mut EventCx,
    ) -> Handled<CellGridEvent> {
        if let Some(edit) = &self.editing {
            // An in-progress edit is always anchored to `self.cursor`
            // (see `CellEditState`'s own doc) — a mouse event that moved
            // the cursor out from under it without first committing or
            // cancelling would leave the painted editor and the edit
            // buffer describing different cells. So while editing, the
            // pointer only reaches the editor itself: a press on the
            // cursor cell places the caret, and a drag from there selects
            // text. A press anywhere else is inert.
            //
            // `Text` (committed IME input, and a pasted
            // `UiEvent::ClipboardPaste`) and the pointer arms below always
            // go through `edit_event` — the grid's own bespoke flat-value
            // editor — even with `Self::edit_keymap` configured: there is
            // no keymap concept of "insert this string at an arbitrary
            // caret" or "place the caret at this click point" to route it
            // through instead. The resulting `CellEditChanged` still
            // carries the right text/cursor; `keymap_session`'s own
            // mismatch check rebuilds the keymap session from it the next
            // time a key reaches the keymap, so neither path can leave
            // the other holding a stale buffer.
            let offset_at = |p: Point| self.edit_offset_at(edit, layout, p);
            return match event {
                RoutedEvent::Key(KeyEvent { key, modifiers, .. }) => {
                    self.handle_key_editing(edit, key, modifiers, &layout.layout, state, cx)
                }
                RoutedEvent::Text(text) if !text.is_empty() => {
                    self.edit_event(edit, event, &|_| None, state, cx)
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Down(MouseButton::Left),
                    local,
                    ..
                } if layout.layout.hit_test(local.x, local.y)
                    == CellGridHit::Cell(self.cursor.0, self.cursor.1) =>
                {
                    self.edit_event(edit, event, &offset_at, state, cx)
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Move | PointerKind::Up(MouseButton::Left),
                    ..
                } if state.edit_drag => self.edit_event(edit, event, &offset_at, state, cx),
                // A drag started before this edit began (press → type →
                // release, with no commit/cancel in between) still owns
                // the capture and `state.drag_anchor` — releasing both
                // here, even though the edit itself ignores the gesture,
                // is what keeps a capture from outliving its own drag.
                RoutedEvent::Pointer {
                    kind: PointerKind::Up(MouseButton::Left),
                    ..
                } => {
                    if state.drag_anchor.take().is_some() {
                        cx.release_pointer();
                    }
                    Handled::Consumed
                }
                RoutedEvent::Pointer { .. } => Handled::Consumed,
                _ => Handled::Ignored,
            };
        }

        match event {
            RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Left),
                local,
                mods,
                ..
            } => self.handle_mouse_down(state, *local, mods, layout, cx),

            RoutedEvent::Pointer {
                kind: PointerKind::DoubleClick(MouseButton::Left),
                local,
                mods,
                ..
            } => self.handle_double_click(*local, mods, layout, cx),

            RoutedEvent::Pointer {
                kind: PointerKind::Move,
                local,
                ..
            } => self.handle_mouse_move(state, *local, layout),

            RoutedEvent::Pointer {
                kind: PointerKind::Up(MouseButton::Left),
                ..
            } => {
                if state.drag_anchor.take().is_some() {
                    cx.release_pointer();
                    Handled::Consumed
                } else {
                    Handled::Ignored
                }
            }

            RoutedEvent::Key(KeyEvent { key, modifiers, .. }) => {
                self.handle_key_idle(key, modifiers, &layout.layout)
            }

            // Committed IME text with no active edit — treated as a
            // fresh edit seeded with the whole string, the `RoutedEvent`
            // counterpart of a plain `Key::Char` press above.
            RoutedEvent::Text(text) if !text.is_empty() => self.begin_typing(text.clone()),

            // A wheel notch scrolls the body a row (a horizontal one a
            // column) per notch, leaving the cursor and selection where
            // they are.
            RoutedEvent::Wheel { dx, dy, .. } => {
                let d_rows = crate::primitives::scrollbar::wheel_row_delta(*dy, 1.0);
                let d_cols = crate::primitives::scrollbar::wheel_row_delta(*dx, 1.0);
                if (d_rows, d_cols) == (0, 0) {
                    return Handled::Ignored;
                }
                self.scroll_by(d_rows, d_cols, &layout.layout)
            }

            _ => Handled::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> CellGrid {
        CellGrid {
            id: WidgetId::new("grid:test"),
            row_count: 1000,
            col_count: 1000,
            frozen_rows: 1,
            frozen_cols: 1,
            row_scroll: 0,
            col_scroll: 0,
            default_row_height: 1.0,
            default_col_width: 4.0,
            row_heights: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_height: None,
            col_width: None,
            col_sizes: BTreeMap::new(),
            row_sizes: BTreeMap::new(),
            show_row_headers: true,
            show_col_headers: true,
            row_labels: BTreeMap::new(),
            col_labels: BTreeMap::new(),
            cursor: (0, 0),
            selection_anchor: None,
            cells: vec![],
            loaded_row_start: 0,
            loaded_col_start: 0,
            has_focus: true,
            show_scrollbar: false,
            editing: None,
            edit_mode: CellEditMode::Enter,
            edit_keymap: None,
            column_separators: false,
            striped: false,
            edit_on_click: false,
        }
    }

    // ── column_letters ──────────────────────────────────────────────

    #[test]
    fn column_letters_goes_past_z_into_aa_ab() {
        assert_eq!(column_letters(0), "A");
        assert_eq!(column_letters(25), "Z");
        assert_eq!(column_letters(26), "AA");
        assert_eq!(column_letters(27), "AB");
        assert_eq!(column_letters(51), "AZ");
        assert_eq!(column_letters(52), "BA");
        // 26 + 26*26 = 702 is the first triple-letter column: "AAA".
        assert_eq!(column_letters(702), "AAA");
    }

    #[test]
    fn col_label_falls_back_to_letters_but_honours_an_override() {
        let mut g = grid();
        assert_eq!(g.col_label(26), "AA");
        g.col_labels.insert(26, "Total".to_string());
        assert_eq!(g.col_label(26), "Total");
        assert_eq!(g.col_label(0), "A");
    }

    #[test]
    fn row_label_is_one_based_but_honours_an_override() {
        let mut g = grid();
        assert_eq!(g.row_label(0), "1");
        assert_eq!(g.row_label(9), "10");
        g.row_labels.insert(0, "Header".to_string());
        assert_eq!(g.row_label(0), "Header");
    }

    // ── CellAlign::resolve / "general" numbers ──────────────────────

    #[test]
    fn general_alignment_right_aligns_numbers_and_left_aligns_text() {
        assert_eq!(CellAlign::General.resolve("1200.50"), ColumnAlign::Right);
        assert_eq!(CellAlign::General.resolve("$1,200.50"), ColumnAlign::Right);
        assert_eq!(CellAlign::General.resolve("-42"), ColumnAlign::Right);
        assert_eq!(CellAlign::General.resolve("(42)"), ColumnAlign::Right);
        assert_eq!(CellAlign::General.resolve("42%"), ColumnAlign::Right);
        assert_eq!(CellAlign::General.resolve("hello"), ColumnAlign::Left);
        assert_eq!(CellAlign::General.resolve(""), ColumnAlign::Left);
        assert_eq!(CellAlign::General.resolve("12.3.4"), ColumnAlign::Left);
    }

    #[test]
    fn explicit_alignment_is_never_overridden_by_the_general_heuristic() {
        assert_eq!(CellAlign::Left.resolve("1200.50"), ColumnAlign::Left);
        assert_eq!(CellAlign::Center.resolve("hello"), ColumnAlign::Center);
        assert_eq!(CellAlign::Right.resolve("hello"), ColumnAlign::Right);
    }

    #[test]
    fn cell_style_with_no_align_set_behaves_like_general() {
        let style = CellStyle::default();
        assert_eq!(style.effective_align("42"), ColumnAlign::Right);
        assert_eq!(style.effective_align("abc"), ColumnAlign::Left);
    }

    // ── portable units: row_height/col_width/col_sizes ──────────────

    #[test]
    fn untouched_portable_fields_leave_native_defaults_unscaled() {
        // No `row_height`/`col_width`/`col_sizes` set: `with_native_sizes`
        // must borrow `self` unchanged, so a caller like quadracalc that
        // already derives real pixel values for `default_row_height`/
        // `default_col_width` itself sees no behavior change at all, on
        // any backend — even a backend whose `char_width`/`line_height`
        // are nothing like `1.0`.
        let g = grid();
        let resolved = g.with_native_sizes(9.0, 20.0, 500.0);
        assert!(matches!(resolved, std::borrow::Cow::Borrowed(_)));
        assert_eq!(resolved.default_row_height, g.default_row_height);
        assert_eq!(resolved.default_col_width, g.default_col_width);
    }

    #[test]
    fn portable_row_height_and_col_width_scale_by_the_backends_own_metrics() {
        let mut g = grid();
        g.row_height = Some(1.0);
        g.col_width = Some(12.0);
        // TUI's own whole-cell convention: `char_width`/`line_height` are
        // both `1.0`, so a portable `1.0`/`12.0` resolves to the exact
        // same cell counts a caller setting `default_row_height`/
        // `default_col_width` directly would already get.
        let tui = g.with_native_sizes(1.0, 1.0, 500.0);
        assert_eq!(tui.default_row_height, 1.0);
        assert_eq!(tui.default_col_width, 12.0);
        // A pixel backend's real font metrics scale the same portable
        // value up, instead of painting a 1px row / 12px column.
        let pixel = g.with_native_sizes(9.0, 20.0, 500.0);
        assert_eq!(pixel.default_row_height, 20.0);
        assert_eq!(pixel.default_col_width, 108.0);
    }

    #[test]
    fn portable_row_sizes_override_scales_only_its_own_row() {
        let mut g = grid();
        g.row_count = 2;
        g.row_height = Some(1.0);
        // Absolute row 1 is twice as tall as the portable default, in
        // the same portable units `row_height` uses.
        g.row_sizes.insert(1, 2.0);
        g.show_col_headers = false;

        // TUI's whole-cell convention: both resolve to exact cell counts.
        let tui = g.with_native_sizes(1.0, 1.0, 500.0);
        assert_eq!(tui.default_row_height, 1.0);
        assert_eq!(tui.row_heights.get(&1), Some(&2.0));

        // A pixel backend scales both the default and the override by
        // its own `line_height` — never a literal 1px/2px row.
        let pixel = g.with_native_sizes(9.0, 20.0, 500.0);
        assert_eq!(pixel.default_row_height, 20.0);
        assert_eq!(pixel.row_heights.get(&1), Some(&40.0));
    }

    #[test]
    fn row_sizes_takes_priority_over_a_surface_native_row_heights_entry_at_the_same_index() {
        let mut g = grid();
        g.row_height = Some(1.0);
        g.row_heights.insert(0, 999.0);
        g.row_sizes.insert(0, 3.0);
        let resolved = g.with_native_sizes(1.0, 1.0, 500.0);
        assert_eq!(resolved.row_heights.get(&0), Some(&3.0));
    }

    #[test]
    fn content_height_honours_portable_row_sizes_overrides() {
        let mut g = grid();
        g.row_count = 2;
        g.row_height = Some(1.0);
        g.row_sizes.insert(1, 3.0);
        g.show_col_headers = false;
        // Pixel backend: row 0 at the portable default (1 * 16 = 16px),
        // row 1 at its override (3 * 16 = 48px).
        assert_eq!(g.content_height(8.0, 16.0), 16.0 + 48.0);
    }

    #[test]
    fn cross_backend_parity_same_descriptor_gives_the_same_column_proportions() {
        // The exact shape quadrapost's Params table hit: three columns,
        // the leading one pinned narrower via a portable `col_sizes`
        // override, the rest at the portable default.
        let mut g = grid();
        g.col_count = 3;
        g.row_count = 1;
        g.row_height = Some(1.0);
        g.col_width = Some(12.0);
        g.col_sizes.insert(0, CellColumnWidth::Fixed(5.0));
        g.show_row_headers = false;
        g.show_col_headers = false;

        let tui = g.with_native_sizes(1.0, 1.0, 1000.0);
        let tui_layout = tui.resolve_layout(1000.0, 50.0, 0.0, 0.0, 0.0, 0.0);
        let pixel = g.with_native_sizes(8.0, 16.0, 1000.0);
        let pixel_layout = pixel.resolve_layout(1000.0, 50.0, 0.0, 0.0, 0.0, 0.0);

        assert_eq!(tui_layout.cols.len(), 3);
        assert_eq!(pixel_layout.cols.len(), 3);
        // Same proportions on both: column 0 is 5/12 the width of columns
        // 1 and 2, on either backend.
        let ratio = |l: &CellGridLayout| l.cols[0].size / l.cols[1].size;
        assert!((ratio(&tui_layout) - ratio(&pixel_layout)).abs() < 1e-6);
        assert!((ratio(&tui_layout) - 5.0 / 12.0).abs() < 1e-6);
        // One text line per row on both — unaffected by the column fix.
        assert_eq!(tui_layout.rows[0].size, 1.0);
        assert_eq!(pixel_layout.rows[0].size, 16.0);
    }

    #[test]
    fn fr_columns_split_the_leftover_width_by_weight() {
        let mut g = grid();
        g.col_count = 3;
        g.col_width = Some(10.0);
        g.col_sizes.insert(1, CellColumnWidth::Fr(1.0));
        g.col_sizes.insert(2, CellColumnWidth::Fr(2.0));
        g.show_row_headers = false;
        g.show_col_headers = false;

        // 8px chars, 200px body: column 0 is the portable default (10
        // chars * 8px = 80px), leaving 120px split 1:2 between columns 1
        // and 2.
        let resolved = g.with_native_sizes(8.0, 16.0, 200.0);
        let layout = resolved.resolve_layout(200.0, 50.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(layout.cols[0].size, 80.0);
        assert_eq!(layout.cols[1].size, 40.0);
        assert_eq!(layout.cols[2].size, 80.0);
        // The three columns fill the body exactly, with no gap or
        // overflow.
        let total: f32 = layout.cols.iter().map(|c| c.size).sum();
        assert_eq!(total, 200.0);
    }

    #[test]
    fn a_fr_column_with_no_leftover_width_collapses_to_zero_rather_than_going_negative() {
        let mut g = grid();
        g.col_count = 2;
        g.col_width = Some(100.0);
        g.col_sizes.insert(1, CellColumnWidth::Fr(1.0));
        let resolved = g.with_native_sizes(1.0, 1.0, 50.0);
        let widths = resolved.resolved_col_widths(1.0, 50.0, 100.0);
        assert_eq!(widths.get(&1), Some(&0.0));
    }

    #[test]
    fn a_content_sized_grid_measures_header_plus_every_row_not_the_avail_it_was_given() {
        use crate::primitive::{LayoutCtx, Primitive, Size};

        let mut g = grid();
        g.row_count = 1;
        g.col_count = 1;
        g.row_height = Some(1.0);
        g.show_col_headers = true;
        let ctx = LayoutCtx::new(16.0, 8.0, false);
        let natural = g.measure(&ctx, Size::new(400.0, 2000.0));
        // One header line plus one body row, regardless of the much
        // taller `avail` a container handed in.
        assert_eq!(natural.height, Some(16.0 + 16.0));
        assert_eq!(natural.width, None, "fill columns have no natural width");
    }

    #[test]
    fn content_height_honours_row_height_overrides_not_just_the_default() {
        let mut g = grid();
        g.row_count = 2;
        g.default_row_height = 10.0;
        g.row_heights.insert(1, 30.0);
        g.show_col_headers = false;
        assert_eq!(g.content_height(1.0, 1.0), 40.0);
    }

    // ── frozen panes stay put while the body scrolls ────────────────

    #[test]
    fn frozen_row_and_column_stay_put_as_the_body_scrolls() {
        let mut g = grid();
        let unscrolled = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 1.0, 1.0);
        assert_eq!(unscrolled.rows[0].index, 0);
        assert_eq!(unscrolled.cols[0].index, 0);
        let frozen_row0_y = unscrolled.rows[0].start;
        let frozen_col0_x = unscrolled.cols[0].start;

        g.row_scroll = 20;
        g.col_scroll = 15;
        let scrolled = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 1.0, 1.0);

        // The frozen row/column are still the very first entries, at the
        // exact same position — scrolling never moves them.
        assert_eq!(scrolled.rows[0].index, 0);
        assert_eq!(scrolled.rows[0].start, frozen_row0_y);
        assert_eq!(scrolled.cols[0].index, 0);
        assert_eq!(scrolled.cols[0].start, frozen_col0_x);
        assert_eq!(scrolled.frozen_rows, 1);
        assert_eq!(scrolled.frozen_cols, 1);

        // But the body (second entry onward) now starts at the scrolled
        // absolute index, not row/col 1.
        assert_eq!(scrolled.rows[1].index, 1 + 20);
        assert_eq!(scrolled.cols[1].index, 1 + 15);
    }

    #[test]
    fn row_heights_and_col_widths_overrides_resize_only_their_own_absolute_index() {
        let mut g = grid();
        g.row_scroll = 10;
        // Absolute row 11 (the scrolled body's first row, per the
        // boundary test above) is 3 units tall instead of the default 1;
        // every other row keeps the default.
        g.row_heights.insert(11, 3.0);
        // Absolute column 0 (the frozen column) is 9 units wide instead
        // of the default 4.
        g.col_widths.insert(0, 9.0);
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 1.0, 1.0);

        assert_eq!(layout.rows[1].index, 11);
        assert_eq!(layout.rows[1].size, 3.0);
        // The next row after the overridden one starts 3 units later,
        // not 1 — the override shifted every following `pos`, not just
        // its own span.
        assert_eq!(layout.rows[2].index, 12);
        assert_eq!(layout.rows[2].start, layout.rows[1].start + 3.0);

        assert_eq!(layout.cols[0].index, 0);
        assert_eq!(layout.cols[0].size, 9.0);
        assert_eq!(layout.cols[1].start, layout.cols[0].start + 9.0);

        // A click inside the tall row's extra height (2 units into its
        // 3-unit band, past where the old 1-unit height would have ended)
        // still resolves to that row, not the one after it.
        assert_eq!(
            layout.hit_test(layout.cols[0].start, layout.rows[1].start + 2.5),
            CellGridHit::Cell(11, 0)
        );
    }

    // ── hit_test at frozen/scrolled boundaries ──────────────────────

    #[test]
    fn hit_test_resolves_corner_headers_and_cells() {
        let g = grid();
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 1.0, 1.0);

        assert_eq!(layout.hit_test(0.0, 0.0), CellGridHit::Corner);
        // Just right of the row-header strip, still in the header band:
        // a column header.
        assert_eq!(layout.hit_test(4.5, 0.0), CellGridHit::ColumnHeader(0));
        // Just below the column-header strip, still in the row-header
        // band: a row header.
        assert_eq!(layout.hit_test(0.0, 1.5), CellGridHit::RowHeader(0));
        // Inside the body: the frozen (row 0, col 0) cell.
        assert_eq!(layout.hit_test(5.0, 1.5), CellGridHit::Cell(0, 0));
    }

    #[test]
    fn hit_test_at_the_frozen_scrolled_boundary_lands_on_the_right_cell() {
        let mut g = grid();
        g.row_scroll = 10;
        g.col_scroll = 5;
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 1.0, 1.0);

        // Row entry 0 is frozen row 0 at y in [1.0, 2.0); row entry 1 is
        // the scrolled body's first row (absolute index 11) at
        // y in [2.0, 3.0). A click right at that boundary must land on
        // the scrolled row, not the frozen one.
        assert_eq!(layout.rows[1].index, 11);
        assert_eq!(layout.rows[1].start, 2.0);
        assert_eq!(
            layout.hit_test(5.0, 2.0),
            CellGridHit::Cell(11, layout.cols[0].index)
        );
        // One unit above the boundary is still the frozen row.
        assert_eq!(
            layout.hit_test(5.0, 1.99),
            CellGridHit::Cell(0, layout.cols[0].index)
        );

        // Same check along the column axis, at a `y` inside the frozen
        // row's own band (`[1.0, 2.0)`) so only the column boundary is
        // under test: col entry 0 is frozen col 0 at x in [4.0, 8.0);
        // col entry 1 is the scrolled body's first column (absolute
        // index 6) at x in [8.0, 12.0).
        assert_eq!(layout.cols[1].index, 6);
        assert_eq!(layout.cols[1].start, 8.0);
        assert_eq!(
            layout.hit_test(8.0, 1.5),
            CellGridHit::Cell(layout.rows[0].index, 6)
        );
        assert_eq!(
            layout.hit_test(7.99, 1.5),
            CellGridHit::Cell(layout.rows[0].index, 0)
        );
    }

    #[test]
    fn hit_test_resolves_scrollbar_strips_and_the_dead_corner() {
        let mut g = grid();
        g.show_scrollbar = true;
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 2.0, 2.0);

        assert_eq!(layout.hit_test(99.0, 10.0), CellGridHit::VScrollbar);
        assert_eq!(layout.hit_test(10.0, 49.0), CellGridHit::HScrollbar);
        // The bottom-right square where both strips would overlap is a
        // dead corner, not either scrollbar.
        assert_eq!(layout.hit_test(99.0, 49.0), CellGridHit::Empty);
    }

    #[test]
    fn hit_test_outside_the_viewport_is_empty() {
        let g = grid();
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 1.0, 1.0);
        assert_eq!(layout.hit_test(-1.0, 0.0), CellGridHit::Empty);
        assert_eq!(layout.hit_test(0.0, -1.0), CellGridHit::Empty);
        assert_eq!(layout.hit_test(100.0, 0.0), CellGridHit::Empty);
        assert_eq!(layout.hit_test(0.0, 50.0), CellGridHit::Empty);
    }

    #[test]
    fn hidden_headers_shrink_their_strip_to_zero() {
        let mut g = grid();
        g.show_row_headers = false;
        g.show_col_headers = false;
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 4.0, 1.0, 1.0);
        assert_eq!(layout.row_header_width, 0.0);
        assert_eq!(layout.col_header_height, 0.0);
        // With no header strips, a click at the origin lands directly on
        // the first cell rather than the corner.
        assert_eq!(layout.hit_test(0.0, 0.0), CellGridHit::Cell(0, 0));
    }

    // ── selection_bounds ─────────────────────────────────────────────

    #[test]
    fn selection_bounds_normalizes_cursor_and_anchor_either_direction() {
        let mut g = grid();
        g.cursor = (2, 1);
        g.selection_anchor = Some((5, 4));
        assert_eq!(g.selection_bounds(), (2, 1, 5, 4));

        // Dragging back past the anchor: cursor becomes the top-left
        // corner instead, and the bounds stay normalized.
        g.cursor = (0, 0);
        assert_eq!(g.selection_bounds(), (0, 0, 5, 4));

        // No anchor: the selection is just the cursor cell.
        g.selection_anchor = None;
        g.cursor = (3, 3);
        assert_eq!(g.selection_bounds(), (3, 3, 3, 3));
    }

    // ── cells_window / cells_requested — two-axis virtualisation ────

    /// A `row_count`×`col_count` sheet with no frozen rows/columns and
    /// nothing loaded into `cells` yet.
    fn virtual_grid(row_count: usize, col_count: usize) -> CellGrid {
        let mut g = grid();
        g.row_count = row_count;
        g.col_count = col_count;
        g.frozen_rows = 0;
        g.frozen_cols = 0;
        g.row_scroll = 0;
        g.col_scroll = 0;
        g.cells = vec![];
        g
    }

    /// Fill `g.cells` with a `rows`×`cols` block of blank cells, so
    /// `g.cells_window()` reports exactly that much loaded. Does **not**
    /// set `loaded_row_start`/`loaded_col_start` — callers that care where
    /// the block starts must set those explicitly, since (per the module
    /// doc) they are independent of `row_scroll`/`col_scroll`.
    fn load_cells(g: &mut CellGrid, rows: usize, cols: usize) {
        g.cells = (0..rows)
            .map(|_| (0..cols).map(|_| Cell::plain("")).collect())
            .collect();
    }

    /// [`load_cells`] plus setting `loaded_row_start`/`loaded_col_start` to
    /// `row_start`/`col_start` — simulates an app that filled `cells` for
    /// exactly the block [`CellGrid::cells_requested`] would name, the way
    /// a real caller reacts to [`CellGridEvent::CellsRequested`].
    fn load_cells_at(
        g: &mut CellGrid,
        row_start: usize,
        col_start: usize,
        rows: usize,
        cols: usize,
    ) {
        load_cells(g, rows, cols);
        g.loaded_row_start = row_start;
        g.loaded_col_start = col_start;
    }

    #[test]
    fn cells_window_excludes_the_frozen_leading_rows_and_columns() {
        let mut g = grid();
        // One frozen row/column plus 4 scrolled-body rows/columns: 5
        // total along each axis. `loaded_row_start`/`loaded_col_start`
        // name where the scrolled body starts — independent of
        // `row_scroll`/`col_scroll`, which only drive `layout`.
        let (row_start, col_start) = (g.frozen_rows + 50, g.frozen_cols + 20);
        load_cells_at(&mut g, row_start, col_start, 5, 5);
        let window = g.cells_window();
        assert_eq!(window.row_start, g.frozen_rows + 50);
        assert_eq!(window.col_start, g.frozen_cols + 20);
        assert_eq!(window.rows, 4);
        assert_eq!(window.cols, 4);
        assert_eq!(window.total_rows, 1000);
        assert_eq!(window.total_cols, 1000);
    }

    #[test]
    fn cells_window_reports_the_loaded_block_at_a_million_row_scale() {
        let mut g = virtual_grid(1_000_000, 16_384);
        load_cells_at(&mut g, 500_000, 8_000, 20, 30);
        let window = g.cells_window();
        assert_eq!(window.row_start, 500_000);
        assert_eq!(window.col_start, 8_000);
        assert_eq!(window.rows, 20);
        assert_eq!(window.cols, 30);
        assert_eq!(window.total_rows, 1_000_000);
        assert_eq!(window.total_cols, 16_384);
    }

    #[test]
    fn cells_window_is_independent_of_row_scroll_and_col_scroll() {
        // `loaded_row_start`/`loaded_col_start` name where `cells` was
        // filled from; `row_scroll`/`col_scroll` only drive `layout`.
        // Moving the scroll position must not move the reported window.
        let mut g = virtual_grid(1_000_000, 16_384);
        load_cells_at(&mut g, 10, 10, 20, 30);
        let before = g.cells_window();
        g.row_scroll = 999_000;
        g.col_scroll = 16_000;
        let after = g.cells_window();
        assert_eq!(before, after);
    }

    #[test]
    fn cells_requested_is_none_once_the_loaded_window_covers_the_viewport() {
        let mut g = virtual_grid(1_000_000, 16_384);
        g.row_scroll = 500_000;
        g.col_scroll = 8_000;
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 8.0, 0.0, 0.0);
        load_cells_at(
            &mut g,
            layout.rows[0].index,
            layout.cols[0].index,
            layout.rows.len(),
            layout.cols.len(),
        );
        assert_eq!(g.cells_requested(&layout), None);
    }

    #[test]
    fn cells_requested_fires_when_scrolling_past_an_already_loaded_window() {
        // Load exactly the viewport at one scroll position, then scroll
        // away *without* touching `cells` or `loaded_row_start`/
        // `loaded_col_start`. A loaded block that's still the right size
        // but now sits at the wrong place must still trigger a request —
        // this is the steady-state scroll the acceptance bar names: "a
        // 1,000,000 × 16,384 virtual grid scrolls with the app supplying
        // only the visible block".
        let mut g = virtual_grid(1_000_000, 16_384);
        g.row_scroll = 0;
        g.col_scroll = 0;
        let first = g.resolve_layout(100.0, 50.0, 1.0, 8.0, 0.0, 0.0);
        load_cells_at(
            &mut g,
            first.rows[0].index,
            first.cols[0].index,
            first.rows.len(),
            first.cols.len(),
        );
        assert_eq!(g.cells_requested(&first), None);

        g.row_scroll = 500_000;
        g.col_scroll = 8_000;
        let scrolled = g.resolve_layout(100.0, 50.0, 1.0, 8.0, 0.0, 0.0);
        // `cells`/`loaded_row_start`/`loaded_col_start` are unchanged —
        // only the viewport moved.
        assert_eq!(g.cells.len(), first.rows.len());

        let event = g
            .cells_requested(&scrolled)
            .expect("the loaded window is stale even though it's the right size");
        assert_eq!(
            event,
            CellGridEvent::CellsRequested {
                row_start: scrolled.rows[0].index,
                col_start: scrolled.cols[0].index,
                rows: scrolled.rows.len(),
                cols: scrolled.cols.len(),
            }
        );
    }

    #[test]
    fn cells_requested_fires_when_jumping_to_the_far_corner_with_a_stale_window() {
        let mut g = virtual_grid(1_000_000, 16_384);
        g.row_scroll = 0;
        g.col_scroll = 0;
        let first = g.resolve_layout(100.0, 50.0, 1.0, 8.0, 0.0, 0.0);
        load_cells_at(
            &mut g,
            first.rows[0].index,
            first.cols[0].index,
            first.rows.len(),
            first.cols.len(),
        );
        assert_eq!(g.cells_requested(&first), None);

        // Jump straight to the far corner without reloading `cells`.
        g.row_scroll = 1_000_000 - 5;
        g.col_scroll = 16_384 - 5;
        let far = g.resolve_layout(100.0, 50.0, 1.0, 8.0, 0.0, 0.0);
        let last_row = far.rows.last().expect("far corner must have a row").index;
        let last_col = far.cols.last().expect("far corner must have a col").index;
        assert_eq!(last_row, 1_000_000 - 1);
        assert_eq!(last_col, 16_384 - 1);

        let event = g
            .cells_requested(&far)
            .expect("jumping past a stale loaded window must request the new block");
        let CellGridEvent::CellsRequested {
            row_start,
            col_start,
            rows,
            cols,
        } = event
        else {
            panic!("expected CellsRequested, got {event:?}");
        };
        assert_eq!(row_start, far.rows[0].index);
        assert_eq!(col_start, far.cols[0].index);
        assert_eq!(row_start + rows - 1, last_row);
        assert_eq!(col_start + cols - 1, last_col);
    }

    #[test]
    fn cells_requested_names_the_visible_block_after_scrolling_with_nothing_loaded() {
        let mut g = virtual_grid(1_000_000, 16_384);
        g.row_scroll = 500_000;
        g.col_scroll = 8_000;
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 8.0, 0.0, 0.0);
        let expected_row_start = layout.rows[0].index;
        let expected_col_start = layout.cols[0].index;
        let expected_rows = layout.rows.len();
        let expected_cols = layout.cols.len();

        let event = g.cells_requested(&layout).expect("nothing loaded yet");
        assert_eq!(
            event,
            CellGridEvent::CellsRequested {
                row_start: expected_row_start,
                col_start: expected_col_start,
                rows: expected_rows,
                cols: expected_cols,
            }
        );
    }

    #[test]
    fn cells_requested_matches_the_viewport_at_the_far_corner() {
        let mut g = virtual_grid(1_000_000, 16_384);
        g.row_scroll = 1_000_000 - 5;
        g.col_scroll = 16_384 - 5;
        let layout = g.resolve_layout(100.0, 50.0, 1.0, 8.0, 0.0, 0.0);
        let last_row = layout
            .rows
            .last()
            .expect("far corner must still have a row")
            .index;
        let last_col = layout
            .cols
            .last()
            .expect("far corner must still have a col")
            .index;
        assert_eq!(last_row, 1_000_000 - 1);
        assert_eq!(last_col, 16_384 - 1);

        let event = g
            .cells_requested(&layout)
            .expect("nothing loaded at the far corner");
        let CellGridEvent::CellsRequested {
            row_start,
            col_start,
            rows,
            cols,
        } = event
        else {
            panic!("expected CellsRequested, got {event:?}");
        };
        assert_eq!(row_start, layout.rows[0].index);
        assert_eq!(col_start, layout.cols[0].index);
        assert_eq!(row_start + rows - 1, last_row);
        assert_eq!(col_start + cols - 1, last_col);
    }

    #[test]
    fn cells_requested_grows_with_a_larger_viewport_after_resizing() {
        let mut g = virtual_grid(1_000_000, 16_384);
        g.row_scroll = 100;
        g.col_scroll = 100;
        let small = g.resolve_layout(40.0, 20.0, 1.0, 8.0, 0.0, 0.0);
        load_cells_at(
            &mut g,
            small.rows[0].index,
            small.cols[0].index,
            small.rows.len(),
            small.cols.len(),
        );
        assert_eq!(g.cells_requested(&small), None);

        // Resize to a much larger viewport without reloading `cells` —
        // the loaded window does not cover every visible row/column, so
        // a fresh request names the bigger block the new viewport needs.
        let big = g.resolve_layout(400.0, 200.0, 1.0, 8.0, 0.0, 0.0);
        let event = g
            .cells_requested(&big)
            .expect("a grown viewport must request more cells");
        let CellGridEvent::CellsRequested { rows, cols, .. } = event else {
            panic!("expected CellsRequested, got {event:?}");
        };
        assert!(rows > small.rows.len());
        assert!(cols > small.cols.len());
    }

    #[test]
    fn cells_requested_fires_on_a_shrink_then_scroll_even_though_the_stale_window_contains_the_viewport(
    ) {
        // `cells` is indexed *positionally* against `layout.rows`/`layout.cols`
        // (see the module doc), so a loaded window merely *containing* the
        // viewport isn't enough — it must start at the same absolute row/col or
        // the body paints shifted. A viewport shrink alone must stay `None`
        // (the app legitimately kept its larger block and the origin still
        // matches), but scrolling inside that stale block afterwards must
        // fire a fresh request.
        let mut g = virtual_grid(1_000_000, 16_384);
        g.row_scroll = 500;
        let tall = g.resolve_layout(400.0, 50.0, 0.0, 0.0, 0.0, 0.0);
        load_cells_at(&mut g, 500, 0, tall.rows.len(), tall.cols.len());
        assert_eq!(g.cells_requested(&tall), None);

        // Viewport shrinks to 40 rows; the loaded 50-row block still starts
        // at the same origin, so no request fires and `cells` stays as-is.
        let short = g.resolve_layout(400.0, 40.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(g.cells_requested(&short), None);
        assert_eq!(g.cells.len(), tall.rows.len());

        // Scroll ten rows inside the stale (larger) loaded block. The old
        // containment check would call this covered (500 <= 510 && 550 >=
        // 550); the origin no longer matches the viewport's first row, so a
        // fresh request must fire naming the new block.
        g.row_scroll = 510;
        let after = g.resolve_layout(400.0, 40.0, 0.0, 0.0, 0.0, 0.0);
        let event = g
            .cells_requested(&after)
            .expect("a stale loaded window whose origin has drifted must be requested again");
        assert_eq!(
            event,
            CellGridEvent::CellsRequested {
                row_start: after.rows[0].index,
                col_start: after.cols[0].index,
                rows: after.rows.len(),
                cols: after.cols.len(),
            }
        );
    }
}

#[cfg(test)]
mod interactive_tests {
    use super::*;
    use crate::backend::PointerShape;
    use crate::event::NamedKey;
    use crate::interactive::{EventHost, SubTarget};
    use crate::primitive::Units;

    fn grid(row_count: usize, col_count: usize) -> CellGrid {
        CellGrid {
            id: WidgetId::new("grid:interactive"),
            row_count,
            col_count,
            frozen_rows: 0,
            frozen_cols: 0,
            row_scroll: 0,
            col_scroll: 0,
            default_row_height: 1.0,
            default_col_width: 4.0,
            row_heights: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_height: None,
            col_width: None,
            col_sizes: BTreeMap::new(),
            row_sizes: BTreeMap::new(),
            show_row_headers: false,
            show_col_headers: false,
            row_labels: BTreeMap::new(),
            col_labels: BTreeMap::new(),
            cursor: (0, 0),
            selection_anchor: None,
            cells: vec![],
            loaded_row_start: 0,
            loaded_col_start: 0,
            has_focus: true,
            show_scrollbar: false,
            editing: None,
            edit_mode: CellEditMode::Enter,
            edit_keymap: None,
            column_separators: false,
            striped: false,
            edit_on_click: false,
        }
    }

    /// `grid`'s own [`CellGridPrimitiveLayout`] over an 80×20 viewport —
    /// enough body rows/columns that none of the navigation tests below
    /// need to reason about clipping. `line_height` is deliberately > 1.0
    /// ([`crate::primitive::Units::Pixels`]) so [`Primitive::layout`]
    /// resolves through [`CellGrid::resolve_layout`]'s own plain
    /// row/column-size arithmetic (`default_row_height`/
    /// `default_col_width`) rather than TUI's own `tui_cell_grid_layout`
    /// resolver, whose cell-snapping would make the hand-computed
    /// expected `(row, col)`s below depend on *that* function's
    /// internals too.
    fn layout_for(grid: &CellGrid) -> CellGridPrimitiveLayout {
        use crate::primitive::{LayoutCtx, Primitive};
        let ctx = LayoutCtx::new(16.0, 8.0, false);
        Primitive::layout(grid, &ctx, Rect::new(0.0, 0.0, 80.0, 20.0))
    }

    /// Minimal [`EventHost`] mock recording every call — mirrors
    /// `crate::interactive`'s own private `MockHost` test fixture, which
    /// isn't reachable from this module.
    #[derive(Debug, Default)]
    struct MockHost {
        focus_requests: Vec<(WidgetId, Option<SubTarget>)>,
        captured: Vec<WidgetId>,
        released: usize,
        redraws: usize,
        emitted: Vec<UiEvent>,
    }

    impl EventHost for MockHost {
        fn is_focused(&self, _id: &WidgetId, _sub: Option<SubTarget>) -> bool {
            false
        }
        fn request_focus(&mut self, id: &WidgetId, sub: Option<SubTarget>) {
            self.focus_requests.push((*id, sub));
        }
        fn capture_pointer(&mut self, id: &WidgetId) {
            self.captured.push(*id);
        }
        fn release_pointer(&mut self) {
            self.released += 1;
        }
        fn set_cursor(&mut self, _cursor: PointerShape) {}
        fn request_redraw(&mut self) {
            self.redraws += 1;
        }
        fn emit(&mut self, event: UiEvent) {
            self.emitted.push(event);
        }
        fn units(&self) -> Units {
            Units::Cells
        }
    }

    fn key(named: NamedKey, modifiers: Modifiers) -> RoutedEvent {
        RoutedEvent::Key(KeyEvent {
            key: Key::Named(named),
            modifiers,
            repeat: false,
        })
    }

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Default::default()
        }
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Default::default()
        }
    }

    // ── Keyboard nav (idle) ──────────────────────────────────────────

    #[test]
    fn arrow_keys_navigate_and_report_the_new_cursor() {
        let g = grid(10, 10);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(NamedKey::Right, Modifiers::default()),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (0, 1),
                selection_anchor: None,
                row_scroll: 0,
                col_scroll: 0,
            })
        );
    }

    #[test]
    fn ctrl_arrow_jumps_to_the_sheet_edge() {
        let mut g = grid(20, 20);
        g.cursor = (5, 5);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(&mut state, &key(NamedKey::Right, ctrl()), &layout, &mut cx);
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (5, 19),
                selection_anchor: None,
                row_scroll: 0,
                col_scroll: 0,
            })
        );
    }

    #[test]
    fn shift_arrow_extends_the_selection_from_the_cursor() {
        let g = grid(10, 10);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(&mut state, &key(NamedKey::Down, shift()), &layout, &mut cx);
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (1, 0),
                selection_anchor: Some((0, 0)),
                row_scroll: 0,
                col_scroll: 0,
            })
        );
    }

    #[test]
    fn tab_moves_across_the_row_and_wraps_to_the_next_row() {
        let mut g = grid(3, 2);
        g.cursor = (0, 1);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(NamedKey::Tab, Modifiers::default()),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (1, 0),
                selection_anchor: None,
                row_scroll: 0,
                col_scroll: 0,
            })
        );
    }

    #[test]
    fn ctrl_a_selects_the_whole_sheet() {
        let g = grid(10, 10);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Key(KeyEvent {
                key: Key::Char('a'),
                modifiers: ctrl(),
                repeat: false,
            }),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (0, 0),
                selection_anchor: Some((9, 9)),
                row_scroll: 0,
                col_scroll: 0,
            })
        );
    }

    #[test]
    fn f2_reports_a_cell_edit_requested_with_no_cell_content_of_its_own() {
        let mut g = grid(5, 5);
        g.cursor = (2, 3);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(NamedKey::F(2), Modifiers::default()),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::CellEditRequested { row: 2, col: 3 })
        );
    }

    #[test]
    fn typing_a_plain_character_starts_an_edit_seeded_with_it() {
        let g = grid(5, 5);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Key(KeyEvent {
                key: Key::Char('q'),
                modifiers: Modifiers::default(),
                repeat: false,
            }),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::CellEditStarted {
                row: 0,
                col: 0,
                edit: CellEditState {
                    text: "q".to_string(),
                    cursor: 1,
                    selection_anchor: None,
                    placeholder: None,
                },
            })
        );
    }

    #[test]
    fn navigation_is_ignored_on_an_empty_sheet() {
        let g = grid(0, 0);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(NamedKey::Right, Modifiers::default()),
            &layout,
            &mut cx,
        );
        assert_eq!(outcome, Handled::Ignored);
    }

    // ── Mouse click / drag ───────────────────────────────────────────

    #[test]
    fn clicking_a_cell_navigates_requests_focus_and_captures_the_pointer() {
        let g = grid(10, 10);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Left),
                sub: None,
                local: Point::new(9.0, 1.5),
                mods: Modifiers::default(),
            },
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (1, 2),
                selection_anchor: None,
                row_scroll: 0,
                col_scroll: 0,
            })
        );
        assert_eq!(host.focus_requests, vec![(g.id, None)]);
        assert_eq!(host.captured, vec![g.id]);
        assert_eq!(state.drag_anchor, Some((1, 2)));
    }

    #[test]
    fn dragging_after_a_click_extends_the_selection_to_the_new_cell() {
        let g = grid(10, 10);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();

        {
            let mut cx = EventCx::new(g.id, &mut host);
            let _ = g.handle(
                &mut state,
                &RoutedEvent::Pointer {
                    kind: PointerKind::Down(MouseButton::Left),
                    sub: None,
                    local: Point::new(5.0, 1.5),
                    mods: Modifiers::default(),
                },
                &layout,
                &mut cx,
            );
        }
        assert_eq!(state.drag_anchor, Some((1, 1)));

        let mut cx = EventCx::new(g.id, &mut host);
        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Pointer {
                kind: PointerKind::Move,
                sub: None,
                local: Point::new(13.0, 3.5),
                mods: Modifiers::default(),
            },
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (3, 3),
                selection_anchor: Some((1, 1)),
                row_scroll: 0,
                col_scroll: 0,
            })
        );
    }

    #[test]
    fn mouse_up_releases_an_active_drag() {
        let g = grid(10, 10);
        let layout = layout_for(&g);
        let mut state = CellGridState {
            drag_anchor: Some((0, 0)),
            ..Default::default()
        };
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Pointer {
                kind: PointerKind::Up(MouseButton::Left),
                sub: None,
                local: Point::new(0.0, 0.0),
                mods: Modifiers::default(),
            },
            &layout,
            &mut cx,
        );
        assert_eq!(outcome, Handled::Consumed);
        assert_eq!(state.drag_anchor, None);
        assert_eq!(host.released, 1);
    }

    #[test]
    fn clicking_a_column_header_selects_the_whole_column() {
        let mut g = grid(10, 10);
        g.show_col_headers = true;
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Left),
                sub: None,
                local: Point::new(9.0, 0.0),
                mods: Modifiers::default(),
            },
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::Navigated {
                cursor: (0, 2),
                selection_anchor: Some((9, 2)),
                row_scroll: 0,
                col_scroll: 0,
            })
        );
    }

    // ── Inline editing ───────────────────────────────────────────────

    #[test]
    fn escape_cancels_an_active_edit() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "hi".to_string(),
            cursor: 2,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(NamedKey::Escape, Modifiers::default()),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::CellEditCancelled { row: 0, col: 0 })
        );
    }

    #[test]
    fn typing_while_editing_appends_to_the_buffer() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "h".to_string(),
            cursor: 1,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Key(KeyEvent {
                key: Key::Char('i'),
                modifiers: Modifiers::default(),
                repeat: false,
            }),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::CellEditChanged {
                row: 0,
                col: 0,
                edit: CellEditState {
                    text: "hi".to_string(),
                    cursor: 2,
                    selection_anchor: None,
                    placeholder: None,
                },
            })
        );
    }

    #[test]
    fn edit_mode_defaults_to_enter() {
        assert_eq!(CellEditMode::default(), CellEditMode::Enter);
        assert_eq!(
            CellGrid::new(WidgetId::new("g")).edit_mode,
            CellEditMode::Enter
        );
    }

    /// A descriptor serialised before `edit_mode` existed carries no such
    /// key, and must still decode as the committing `Enter` mode.
    #[test]
    fn a_grid_json_without_edit_mode_deserialises_to_enter() {
        let json = r#"{
            "id": "sheet",
            "row_count": 4,
            "col_count": 4,
            "default_row_height": 1.0,
            "default_col_width": 8.0
        }"#;
        let decoded: CellGrid = serde_json::from_str(json).expect("CellGrid decodes");
        assert_eq!(decoded.edit_mode, CellEditMode::Enter);
    }

    /// Switching modes is the host's call, so F2 during an edit bubbles
    /// instead of dying inside the text editor.
    #[test]
    fn f2_while_editing_bubbles_to_the_host() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "hi".to_string(),
            cursor: 2,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(NamedKey::F(2), Modifiers::default()),
            &layout,
            &mut cx,
        );
        assert_eq!(outcome, Handled::Ignored);
    }

    /// In `Edit` mode Shift+Left extends the *text* selection rather than
    /// committing and moving the grid cursor.
    #[test]
    fn edit_mode_shift_left_extends_the_text_selection() {
        let mut g = grid(5, 5);
        g.edit_mode = CellEditMode::Edit;
        g.editing = Some(CellEditState {
            text: "abcd".to_string(),
            cursor: 4,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(
                NamedKey::Left,
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
            ),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::CellEditChanged {
                row: 0,
                col: 0,
                edit: CellEditState {
                    text: "abcd".to_string(),
                    cursor: 3,
                    selection_anchor: Some(4),
                    placeholder: None,
                },
            })
        );
        assert!(host.emitted.is_empty(), "no navigation was emitted");
    }

    #[test]
    fn ctrl_c_while_editing_copies_the_selected_text() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "hello".to_string(),
            cursor: 4,
            selection_anchor: Some(1),
            placeholder: None,
        });
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);
        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Key(KeyEvent {
                key: Key::Char('c'),
                modifiers: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
                repeat: false,
            }),
            &layout,
            &mut cx,
        );
        assert_eq!(outcome, Handled::Consumed);
        assert_eq!(host.emitted, vec![crate::UiEvent::TextCopied("ell".into())]);
    }

    #[test]
    fn ctrl_or_cmd_or_alt_chord_bubbles_instead_of_inserting_the_letter_while_editing() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "h".to_string(),
            cursor: 1,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);

        for modifiers in [
            Modifiers {
                ctrl: true,
                ..Default::default()
            },
            Modifiers {
                cmd: true,
                ..Default::default()
            },
            Modifiers {
                alt: true,
                ..Default::default()
            },
        ] {
            let mut state = CellGridState::default();
            for letter in ['v', 'c', 'x'] {
                let mut host = MockHost::default();
                let mut cx = EventCx::new(g.id, &mut host);
                let outcome = g.handle(
                    &mut state,
                    &RoutedEvent::Key(KeyEvent {
                        key: Key::Char(letter),
                        modifiers,
                        repeat: false,
                    }),
                    &layout,
                    &mut cx,
                );
                // Must bubble (`Ignored`), not insert the literal letter
                // and claim the keypress — a claimed Ctrl/Cmd+V would never
                // reach `preprocess_event`'s later paste step, a Ctrl/Cmd+C
                // or +X with nothing selected would never reach the app's
                // own copy accelerator, and an Alt chord would never reach
                // a future Alt accelerator.
                assert_eq!(
                    outcome,
                    Handled::Ignored,
                    "letter = {letter:?}, modifiers = {modifiers:?}"
                );
                assert!(host.emitted.is_empty(), "letter = {letter:?}");
            }
        }
    }

    #[test]
    fn enter_while_editing_commits_and_emits_the_cursor_move_as_an_extra_event() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "42".to_string(),
            cursor: 2,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &key(NamedKey::Enter, Modifiers::default()),
            &layout,
            &mut cx,
        );
        assert_eq!(
            outcome,
            Handled::Event(CellGridEvent::CellEditCommitted {
                row: 0,
                col: 0,
                text: "42".to_string(),
            })
        );
        assert_eq!(
            host.emitted,
            vec![UiEvent::CellGrid(
                g.id,
                CellGridEvent::Navigated {
                    cursor: (1, 0),
                    selection_anchor: None,
                    row_scroll: 0,
                    col_scroll: 0,
                }
            )]
        );
    }

    #[test]
    fn mouse_input_is_inert_while_editing() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "hi".to_string(),
            cursor: 2,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Left),
                sub: None,
                local: Point::new(3.0, 3.0),
                mods: Modifiers::default(),
            },
            &layout,
            &mut cx,
        );
        assert_eq!(outcome, Handled::Consumed);
        assert_eq!(g.editing.as_ref().map(|e| e.text.as_str()), Some("hi"));
    }

    #[test]
    fn a_drag_started_before_an_edit_still_releases_its_capture_on_mouse_up() {
        let mut g = grid(5, 5);
        g.editing = Some(CellEditState {
            text: "hi".to_string(),
            cursor: 2,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        // A drag that started before typing began — e.g. a press whose
        // move/edit sequence is covered elsewhere; here it's injected
        // directly, the way `mouse_up_releases_an_active_drag` injects it
        // for the idle path.
        let mut state = CellGridState {
            drag_anchor: Some((1, 1)),
            ..Default::default()
        };
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let outcome = g.handle(
            &mut state,
            &RoutedEvent::Pointer {
                kind: PointerKind::Up(MouseButton::Left),
                sub: None,
                local: Point::new(3.0, 3.0),
                mods: Modifiers::default(),
            },
            &layout,
            &mut cx,
        );
        assert_eq!(outcome, Handled::Consumed);
        assert_eq!(state.drag_anchor, None);
        assert_eq!(host.released, 1);
        // The edit itself is untouched — only the stale drag bookkeeping
        // was cleaned up.
        assert_eq!(g.editing.as_ref().map(|e| e.text.as_str()), Some("hi"));
    }

    // ── Host-driven navigation and the wheel ─────────────────────────

    /// `navigate_to` moves the cursor, collapses the selection and scrolls
    /// the target into view, the same `Navigated` the grid's own
    /// navigation reports.
    #[test]
    fn navigate_to_scrolls_a_far_cell_into_view() {
        let mut g = grid(100, 5);
        g.selection_anchor = Some((0, 0));
        let layout = layout_for(&g);
        let Some(CellGridEvent::Navigated {
            cursor,
            selection_anchor,
            row_scroll,
            ..
        }) = g.navigate_to((60, 2), &layout.layout)
        else {
            panic!("navigate_to reports Navigated");
        };
        assert_eq!(cursor, (60, 2));
        assert_eq!(selection_anchor, None);
        assert!(row_scroll > 0 && row_scroll <= 60, "{row_scroll}");
        assert_eq!(grid(0, 0).navigate_to((1, 1), &layout.layout), None);
    }

    fn wheel(dx: f32, dy: f32) -> RoutedEvent {
        RoutedEvent::Wheel {
            dx,
            dy,
            local: Point::new(10.0, 10.0),
            mods: Modifiers::default(),
        }
    }

    /// A notch down scrolls one row, a horizontal notch one column; the
    /// cursor and selection stay put.
    #[test]
    fn the_wheel_scrolls_without_moving_the_cursor() {
        let mut g = grid(100, 100);
        g.cursor = (3, 4);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);
        assert_eq!(
            g.handle(&mut state, &wheel(0.0, -1.0), &layout, &mut cx),
            Handled::Event(CellGridEvent::Navigated {
                cursor: (3, 4),
                selection_anchor: None,
                row_scroll: 1,
                col_scroll: 0,
            })
        );
        assert_eq!(
            g.handle(&mut state, &wheel(-1.0, 0.0), &layout, &mut cx),
            Handled::Event(CellGridEvent::Navigated {
                cursor: (3, 4),
                selection_anchor: None,
                row_scroll: 0,
                col_scroll: 1,
            })
        );
        // Already at the top: nothing to scroll, but the notch is the
        // grid's.
        assert_eq!(
            g.handle(&mut state, &wheel(0.0, 1.0), &layout, &mut cx),
            Handled::Consumed
        );
    }

    /// Once the sheet's last row is on screen the wheel scrolls no further.
    #[test]
    fn the_wheel_stops_at_the_last_row() {
        let g = grid(3, 3);
        let layout = layout_for(&g);
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);
        assert_eq!(
            g.handle(&mut state, &wheel(0.0, -1.0), &layout, &mut cx),
            Handled::Consumed
        );
    }

    /// While editing, a press on the cursor cell places the caret under
    /// the pointer and a drag selects; the drag releases its capture.
    #[test]
    fn a_press_and_drag_on_the_edited_cell_place_the_caret_and_select() {
        let mut g = grid(5, 5);
        g.default_col_width = 80.0;
        g.editing = Some(CellEditState {
            text: "hello".to_string(),
            cursor: 5,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = layout_for(&g);
        // `layout_for` lays out 8-unit characters: x = 8.0 is on the `e`.
        let pointer = |kind, x: f32| RoutedEvent::Pointer {
            kind,
            sub: None,
            local: Point::new(x, 0.5),
            mods: Modifiers::default(),
        };
        let mut state = CellGridState::default();
        let mut host = MockHost::default();
        let mut cx = EventCx::new(g.id, &mut host);

        let down = g.handle(
            &mut state,
            &pointer(PointerKind::Down(MouseButton::Left), 8.0),
            &layout,
            &mut cx,
        );
        let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) = down else {
            panic!("the press moves the caret: {down:?}");
        };
        assert_eq!((edit.cursor, edit.selection_anchor), (1, None));
        assert!(state.edit_drag);
        g.editing = Some(edit);

        let moved = g.handle(
            &mut state,
            &pointer(PointerKind::Move, 24.0),
            &layout,
            &mut cx,
        );
        let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) = moved else {
            panic!("the drag extends the selection: {moved:?}");
        };
        assert_eq!((edit.cursor, edit.selection_anchor), (3, Some(1)));
        g.editing = Some(edit);

        let _ = g.handle(
            &mut state,
            &pointer(PointerKind::Up(MouseButton::Left), 24.0),
            &layout,
            &mut cx,
        );
        assert!(!state.edit_drag);
        drop(cx);
        assert_eq!(host.released, 1);
    }

    // ── Focus ────────────────────────────────────────────────────────

    #[test]
    fn focus_is_one_stop_unless_the_sheet_is_empty() {
        assert_eq!(grid(5, 5).focus(), FocusSpec::Stop);
        assert_eq!(grid(0, 0).focus(), FocusSpec::None);
    }

    // ── WidgetAction ─────────────────────────────────────────────────

    #[test]
    fn cell_grid_event_turns_into_a_ui_event_carrying_the_widget_id() {
        let id = WidgetId::new("grid:action");
        let event = CellGridEvent::CursorMoved { row: 1, col: 2 }.into_ui_event(id);
        assert_eq!(
            event,
            UiEvent::CellGrid(id, CellGridEvent::CursorMoved { row: 1, col: 2 })
        );
    }
}

#[cfg(test)]
mod a11y_tests {
    use super::*;
    use crate::a11y::{A11yInfo, A11yPrimitive, A11yRole};

    /// A 3×3 grid (no frozen panes, no scroll) with a 2×2 selection
    /// anchored at `(0, 0)` and cursor at `(1, 1)` — small enough that
    /// every windowed position's absolute index is just itself, so the
    /// assertions below can use plain `0`/`1`/`2` without first
    /// reasoning about `windowed_row`/`windowed_col`.
    fn grid_3x3_with_selection() -> CellGrid {
        let row = |label: &str| {
            (0..3)
                .map(|c| Cell::plain(format!("{label}{c}")))
                .collect::<Vec<_>>()
        };
        CellGrid {
            id: WidgetId::new("grid:a11y"),
            row_count: 3,
            col_count: 3,
            frozen_rows: 0,
            frozen_cols: 0,
            row_scroll: 0,
            col_scroll: 0,
            default_row_height: 1.0,
            default_col_width: 4.0,
            row_heights: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_height: None,
            col_width: None,
            col_sizes: BTreeMap::new(),
            row_sizes: BTreeMap::new(),
            show_row_headers: true,
            show_col_headers: true,
            row_labels: BTreeMap::new(),
            col_labels: BTreeMap::new(),
            cursor: (1, 1),
            selection_anchor: Some((0, 0)),
            cells: vec![row("r0"), row("r1"), row("r2")],
            loaded_row_start: 0,
            loaded_col_start: 0,
            has_focus: true,
            show_scrollbar: false,
            editing: None,
            edit_mode: CellEditMode::Enter,
            edit_keymap: None,
            column_separators: false,
            striped: false,
            edit_on_click: false,
        }
    }

    #[test]
    fn a11y_info_reports_a_table_role() {
        let grid = grid_3x3_with_selection();
        let info = grid.a11y_info();
        assert_eq!(
            info,
            A11yInfo::new()
                .with_role(A11yRole::Table)
                .with_label("Cell grid")
                .with_set_size(3)
        );
    }

    #[test]
    fn a11y_children_include_a_header_row_of_column_letters() {
        let grid = grid_3x3_with_selection();
        let children = grid.a11y_children();
        let header = children
            .iter()
            .find(|c| c.key == "header")
            .expect("a column-header row child");
        assert_eq!(
            header.info,
            A11yInfo::new()
                .with_role(A11yRole::Row)
                .with_label("Header")
        );
        let labels: Vec<_> = header
            .children
            .iter()
            .map(|c| c.info.a11y_label.clone().unwrap_or_default())
            .collect();
        assert_eq!(labels, vec!["A", "B", "C"]);
    }

    #[test]
    fn a11y_children_carry_row_header_and_cell_text_with_absolute_indices() {
        let grid = grid_3x3_with_selection();
        let children = grid.a11y_children();
        let row1 = children
            .iter()
            .find(|c| c.key == "row.1")
            .expect("row 1's child");
        assert_eq!(row1.info, A11yInfo::new().with_role(A11yRole::Row));

        let row_header = row1
            .children
            .iter()
            .find(|c| c.key == "rowheader.1")
            .expect("row 1's row-header cell");
        assert_eq!(row_header.info.a11y_label.as_deref(), Some("2"));

        let cell = row1
            .children
            .iter()
            .find(|c| c.key == "cell.1.1")
            .expect("absolute cell (1, 1)");
        assert_eq!(cell.info.a11y_label.as_deref(), Some("r11"));
    }

    #[test]
    fn a11y_children_mark_cells_inside_the_selection_rectangle_selected() {
        let grid = grid_3x3_with_selection();
        let children = grid.a11y_children();
        let cell_at = |row_key: &str, cell_key: &str| {
            children
                .iter()
                .find(|c| c.key == row_key)
                .and_then(|r| r.children.iter().find(|c| c.key == cell_key))
                .unwrap_or_else(|| panic!("missing {row_key}/{cell_key}"))
        };

        // Selection spans (0, 0)..=(1, 1) — every cell inside that
        // rectangle reads selected, and (2, 2), well outside it, does
        // not.
        assert_eq!(cell_at("row.0", "cell.0.0").info.selected, Some(true));
        assert_eq!(cell_at("row.1", "cell.1.1").info.selected, Some(true));
        assert_eq!(cell_at("row.2", "cell.2.2").info.selected, Some(false));
    }

    #[test]
    fn a11y_focus_key_names_the_cursor_cell() {
        let grid = grid_3x3_with_selection();
        assert_eq!(grid.a11y_focus_key(), Some("cell.1.1".to_string()));
    }

    #[test]
    fn windowed_index_passes_through_the_frozen_block_then_adds_scroll() {
        let mut g = grid_3x3_with_selection();
        g.frozen_rows = 1;
        g.row_scroll = 5;
        g.row_count = 20;
        // Position 0 is still the frozen row (absolute index 0);
        // position 1 is the scrolled body's first row, which is
        // `frozen_rows + row_scroll` (1 + 5 = 6), not `row_scroll` alone.
        assert_eq!(g.windowed_row(0), 0);
        assert_eq!(g.windowed_row(1), 6);
        assert_eq!(g.windowed_row(2), 7);
    }
}

#[cfg(test)]
mod range_as_tsv_tests {
    use super::*;

    /// A 3×3 grid, no frozen panes, no scroll, fully loaded — every
    /// absolute `(row, col)` is loaded at the same position in
    /// [`CellGrid::cells`], labelled `"r<row><col>"`.
    fn grid_3x3() -> CellGrid {
        let row = |label: &str| {
            (0..3)
                .map(|c| Cell::plain(format!("{label}{c}")))
                .collect::<Vec<_>>()
        };
        CellGrid {
            id: WidgetId::new("grid:tsv"),
            row_count: 3,
            col_count: 3,
            frozen_rows: 0,
            frozen_cols: 0,
            row_scroll: 0,
            col_scroll: 0,
            default_row_height: 1.0,
            default_col_width: 4.0,
            row_heights: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_height: None,
            col_width: None,
            col_sizes: BTreeMap::new(),
            row_sizes: BTreeMap::new(),
            show_row_headers: true,
            show_col_headers: true,
            row_labels: BTreeMap::new(),
            col_labels: BTreeMap::new(),
            cursor: (0, 0),
            selection_anchor: None,
            cells: vec![row("r0"), row("r1"), row("r2")],
            loaded_row_start: 0,
            loaded_col_start: 0,
            has_focus: true,
            show_scrollbar: false,
            editing: None,
            edit_mode: CellEditMode::Enter,
            edit_keymap: None,
            column_separators: false,
            striped: false,
            edit_on_click: false,
        }
    }

    #[test]
    fn a_2x3_range_joins_tabs_within_a_row_and_newlines_across_rows() {
        let grid = grid_3x3();
        assert_eq!(
            grid.range_as_tsv(0, 0, 1, 2),
            "r00\tr01\tr02\nr10\tr11\tr12"
        );
    }

    #[test]
    fn a_single_cell_range_has_no_separators() {
        let grid = grid_3x3();
        assert_eq!(grid.range_as_tsv(1, 1, 1, 1), "r11");
    }

    #[test]
    fn a_column_in_the_gap_before_the_loaded_window_is_dropped_not_padded() {
        let mut grid = grid_3x3();
        // Only column 2 onward is loaded (`cells` holds just that one
        // column); absolute column 1 — in range but in the unloaded gap
        // between the frozen prefix and `loaded_col_start` — must not
        // panic, pull in the wrong column, or inflate the result with
        // a placeholder field for a range that was never materialised.
        grid.cells = vec![vec![Cell::plain("r02")], vec![Cell::plain("r12")]];
        grid.loaded_col_start = 2;
        assert_eq!(grid.range_as_tsv(0, 1, 1, 2), "r02\nr12");
    }

    #[test]
    fn a_selection_far_beyond_the_loaded_window_still_returns_only_the_loaded_cells() {
        // Simulates Ctrl+A on a sheet that's far larger than what's
        // actually loaded this frame — the loaded block is a small
        // 2x2 window starting at (1_000, 1_000), but the "selection"
        // spans the whole million-row sheet. The method must bound its
        // own cost by the loaded window, not by the requested range.
        let mut grid = grid_3x3();
        grid.row_count = 1_000_000;
        grid.col_count = 1_000_000;
        grid.cells = vec![
            vec![Cell::plain("a"), Cell::plain("b")],
            vec![Cell::plain("c"), Cell::plain("d")],
        ];
        grid.loaded_row_start = 1_000;
        grid.loaded_col_start = 1_000;
        assert_eq!(grid.range_as_tsv(0, 0, 999_999, 999_999), "a\tb\nc\td");
    }

    #[test]
    fn frozen_pane_plus_scrolled_window_copies_the_right_absolute_cells() {
        // `frozen_rows = frozen_cols = 1`, `row_scroll = col_scroll = 5`
        // (a rank *past* the frozen prefix, see
        // `windowed_index_passes_through_the_frozen_block_then_adds_scroll`
        // above): absolute row/col 6 is the first scrolled position, so
        // `loaded_row_start`/`loaded_col_start` must be `frozen + scroll`
        // (= 6). `cells` is laid out positionally: row/col 0 is the
        // frozen row/column, rows/cols 1.. are the scrolled body
        // starting at absolute 6.
        let mut grid = grid_3x3();
        grid.frozen_rows = 1;
        grid.frozen_cols = 1;
        grid.row_count = 20;
        grid.col_count = 20;
        grid.row_scroll = 5;
        grid.col_scroll = 5;
        grid.cells = vec![
            vec![
                Cell::plain("frozen_corner"),
                Cell::plain("r0c6"),
                Cell::plain("r0c7"),
            ],
            vec![
                Cell::plain("r6_frozencol"),
                Cell::plain("r6c6"),
                Cell::plain("r6c7"),
            ],
            vec![
                Cell::plain("r7_frozencol"),
                Cell::plain("r7c6"),
                Cell::plain("r7c7"),
            ],
        ];
        grid.loaded_row_start = 6;
        grid.loaded_col_start = 6;
        assert_eq!(grid.range_as_tsv(6, 6, 7, 7), "r6c6\tr6c7\nr7c6\tr7c7");
        // The frozen corner cell is still reachable at its own
        // absolute index, independent of scroll.
        assert_eq!(grid.range_as_tsv(0, 0, 0, 0), "frozen_corner");
    }
}

#[cfg(all(
    test,
    any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    )
))]
mod native_surface_paint_tests {
    use super::native_surface_paint::paint;
    use super::*;
    use crate::backend::ImagePaintResult;
    use crate::paint_surface::PaintSurface;
    use crate::style::Style;
    use crate::theme::Theme;
    use crate::Image;

    /// Records every surface verb this module's paint uses — mirrors
    /// [`crate::primitives::tree_table::native_surface_paint`]'s own test
    /// double, so this test runs on any host without Core
    /// Graphics/Direct2D/Pango.
    #[derive(Default)]
    struct RecordingSurface {
        fills: Vec<(Rect, Color)>,
        fill_alphas: Vec<(Rect, Color, f32)>,
        strokes: Vec<(Rect, Color, f32)>,
        text_runs: Vec<(Rect, String, Color, bool)>,
        /// One tag per paint verb call, in call order, so a test can
        /// assert *ordering* across the otherwise-separate `fills`/
        /// `fill_alphas`/`text_runs` vecs above — in particular that the
        /// selection's `fill_alpha` precedes the cell `text_run`s it
        /// should composite underneath, not over.
        calls: Vec<&'static str>,
    }

    impl PaintSurface for RecordingSurface {
        fn surface_begin_frame(&mut self, _viewport: crate::Viewport) {}
        fn surface_end_frame(&mut self) {}
        fn surface_viewport(&self) -> crate::Viewport {
            crate::Viewport::new(300.0, 200.0, 1.0)
        }
        fn surface_line_height(&self) -> f32 {
            16.0
        }
        fn surface_char_width(&self) -> f32 {
            8.0
        }
        fn surface_measure_text(&self, text: &str) -> (f32, f32) {
            (text.chars().count() as f32 * 8.0, 16.0)
        }
        fn surface_fill_rect(&mut self, rect: Rect, color: Color) {
            self.fills.push((rect, color));
            self.calls.push("fill");
        }
        fn surface_fill_rounded_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {}
        fn surface_fill_rect_alpha(&mut self, rect: Rect, color: Color, alpha: f32) {
            self.fill_alphas.push((rect, color, alpha));
            self.calls.push("fill_alpha");
        }
        fn surface_stroke_rect(&mut self, rect: Rect, color: Color, stroke_width: f32) {
            self.strokes.push((rect, color, stroke_width));
            self.calls.push("stroke");
        }
        fn surface_draw_text_run(&mut self, rect: Rect, text: &str, color: Color) {
            self.text_runs.push((rect, text.to_string(), color, false));
            self.calls.push("text_run");
        }
        fn surface_draw_text_run_styled(
            &mut self,
            rect: Rect,
            text: &str,
            color: Color,
            bold: bool,
            _italic: bool,
            _underline: bool,
            _scale_x: f32,
        ) {
            self.text_runs.push((rect, text.to_string(), color, bold));
            self.calls.push("text_run");
        }
        fn surface_draw_line(
            &mut self,
            _from: crate::Point,
            _to: crate::Point,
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

    /// A 4×4 grid, one frozen leading row/column, with a 2×2 selection
    /// and a cursor at `(1, 1)` — small enough that every visible span's
    /// absolute index matches [`CellGridLayout::rows`]/`cols` directly.
    fn grid() -> CellGrid {
        let row = |label: &str| {
            (0..4)
                .map(|c| Cell::plain(format!("{label}{c}")))
                .collect::<Vec<_>>()
        };
        CellGrid {
            id: WidgetId::new("grid:paint"),
            row_count: 4,
            col_count: 4,
            frozen_rows: 1,
            frozen_cols: 1,
            row_scroll: 0,
            col_scroll: 0,
            default_row_height: 10.0,
            default_col_width: 40.0,
            row_heights: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_height: None,
            col_width: None,
            col_sizes: BTreeMap::new(),
            row_sizes: BTreeMap::new(),
            show_row_headers: true,
            show_col_headers: true,
            row_labels: BTreeMap::new(),
            col_labels: BTreeMap::new(),
            cursor: (1, 1),
            selection_anchor: Some((0, 0)),
            cells: vec![row("r0"), row("r1"), row("r2"), row("r3")],
            loaded_row_start: 0,
            loaded_col_start: 0,
            has_focus: true,
            show_scrollbar: false,
            editing: None,
            edit_mode: CellEditMode::Enter,
            edit_keymap: None,
            column_separators: false,
            striped: false,
            edit_on_click: false,
        }
    }

    #[test]
    fn column_and_row_headers_paint_their_labels_at_the_resolved_positions() {
        let grid = grid();
        let layout = grid.resolve_layout(200.0, 100.0, 10.0, 15.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);

        let col0 = layout.cols[0];
        let header = surface
            .text_runs
            .iter()
            .find(|(_, t, _, bold)| t == "A" && *bold)
            .expect("column header A must paint, bold");
        assert!(
            header.0.x >= col0.start && header.0.x < col0.start + col0.size,
            "column header A must paint within column 0's own span"
        );
        assert!(header.0.y < layout.col_header_height);

        let row0 = layout.rows[0];
        let row_header = surface
            .text_runs
            .iter()
            .find(|(_, t, _, bold)| t == "1" && *bold)
            .expect("row header 1 must paint, bold");
        assert!(
            row_header.0.y >= row0.start && row_header.0.y < row0.start + row0.size,
            "row header 1 must paint within row 0's own span"
        );
        assert!(row_header.0.x < layout.row_header_width);
    }

    #[test]
    fn cursor_ring_strokes_exactly_the_active_cells_resolved_rect() {
        let grid = grid();
        let layout = grid.resolve_layout(200.0, 100.0, 10.0, 15.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);

        let row = layout.rows.iter().find(|r| r.index == 1).unwrap();
        let col = layout.cols.iter().find(|c| c.index == 1).unwrap();
        let expected = Rect::new(col.start, row.start, col.size, row.size);
        assert_eq!(
            surface.strokes.len(),
            1,
            "exactly one cursor ring must be stroked"
        );
        assert_eq!(surface.strokes[0].0, expected);
    }

    #[test]
    fn no_cursor_ring_is_painted_when_the_grid_is_not_focused() {
        let mut grid = grid();
        grid.has_focus = false;
        let layout = grid.resolve_layout(200.0, 100.0, 10.0, 15.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);
        assert!(surface.strokes.is_empty());
    }

    #[test]
    fn selection_fill_covers_exactly_the_selected_rows_and_columns() {
        let grid = grid();
        let layout = grid.resolve_layout(200.0, 100.0, 10.0, 15.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);

        // Selection is (0, 0)..=(1, 1) — rows/cols 0 and 1.
        let r0 = layout.rows.iter().find(|r| r.index == 0).unwrap();
        let r1 = layout.rows.iter().find(|r| r.index == 1).unwrap();
        let c0 = layout.cols.iter().find(|c| c.index == 0).unwrap();
        let c1 = layout.cols.iter().find(|c| c.index == 1).unwrap();
        let expected = Rect::new(
            c0.start.min(c1.start),
            r0.start.min(r1.start),
            (c1.start + c1.size).max(c0.start + c0.size) - c0.start.min(c1.start),
            (r1.start + r1.size).max(r0.start + r0.size) - r0.start.min(r1.start),
        );
        assert_eq!(surface.fill_alphas.len(), 1);
        assert_eq!(surface.fill_alphas[0].0, expected);
        assert_eq!(surface.fill_alphas[0].1, theme.selection_bg);
        assert_eq!(surface.fill_alphas[0].2, theme.selection_alpha);

        // The selection wash must land *before* the selected cell's own
        // background/text, so it composites underneath them rather than
        // over already-painted glyphs — `DataTable::paint_row`'s own
        // solid-fill-first convention (`data_table.rs`). Pin this to
        // cell (0, 0)'s own text run specifically (not just the first
        // `text_run` of any kind), since the column/row headers paint
        // their own bold `text_run`s earlier still and would otherwise
        // make this assertion trivially pass regardless of ordering.
        let fill_alpha_pos = surface
            .calls
            .iter()
            .position(|c| *c == "fill_alpha")
            .expect("the selection fill must be recorded");
        let nth_text_run = surface
            .text_runs
            .iter()
            .position(|(_, t, _, _)| t == "r00")
            .expect("cell (0, 0)'s own text must have painted");
        let cell_text_pos = surface
            .calls
            .iter()
            .enumerate()
            .filter(|(_, c)| **c == "text_run")
            .nth(nth_text_run)
            .map(|(i, _)| i)
            .expect("as many text_run calls as text_runs entries");
        assert!(
            fill_alpha_pos < cell_text_pos,
            "selection fill (at {fill_alpha_pos}) must paint before the selected cell's own text (at {cell_text_pos})"
        );
    }

    #[test]
    fn cell_text_paints_with_its_own_style_fg_and_bold() {
        let mut grid = grid();
        grid.cells[2][2].style.fg = Some(Color::rgb(200, 10, 10));
        grid.cells[2][2].style.bold = Some(true);
        let layout = grid.resolve_layout(200.0, 100.0, 10.0, 15.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);

        let run = surface
            .text_runs
            .iter()
            .find(|(_, t, _, _)| t == "r22")
            .expect("cell (2, 2)'s text must paint");
        assert_eq!(run.2, Color::rgb(200, 10, 10));
        assert!(run.3, "the cell's own bold override must apply");
    }

    #[test]
    fn striping_off_by_default_paints_no_stripe_fill() {
        let grid = grid();
        let layout = grid.resolve_layout(200.0, 100.0, 10.0, 15.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);

        let stripe_color = theme.row_alt_bg(theme.background);
        assert!(
            !surface
                .fills
                .iter()
                .any(|(_, color)| *color == stripe_color),
            "`striped: false` (the default) must never paint the zebra-stripe colour"
        );
    }

    #[test]
    fn striped_tints_odd_absolute_rows_but_never_a_frozen_cursor_or_selected_cell() {
        let row = |label: &str| {
            (0..2)
                .map(|c| Cell::plain(format!("{label}{c}")))
                .collect::<Vec<_>>()
        };
        let mut grid = CellGrid::new(WidgetId::new("grid:striped"));
        grid.row_count = 5;
        grid.col_count = 2;
        grid.frozen_rows = 2;
        grid.default_row_height = 10.0;
        grid.default_col_width = 40.0;
        grid.show_row_headers = false;
        grid.show_col_headers = false;
        // Lands on an odd absolute row (3) — the cell this cursor sits on
        // must not stripe despite that, since the cursor always wins.
        grid.cursor = (3, 0);
        grid.cells = vec![row("r0"), row("r1"), row("r2"), row("r3"), row("r4")];
        grid.striped = true;
        let layout = grid.resolve_layout(200.0, 100.0, 0.0, 0.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);

        let stripe_color = theme.row_alt_bg(theme.background);
        let rect_for = |abs_row: usize, abs_col: usize| {
            let r = layout.rows.iter().find(|r| r.index == abs_row).unwrap();
            let c = layout.cols.iter().find(|c| c.index == abs_col).unwrap();
            Rect::new(c.start, r.start, c.size, r.size)
        };
        let is_striped = |abs_row: usize, abs_col: usize| {
            surface
                .fills
                .contains(&(rect_for(abs_row, abs_col), stripe_color))
        };

        // Row 1 is a frozen row with an odd absolute index — frozen rows
        // are never striped, odd or not.
        assert!(!is_striped(1, 0), "a frozen row must never stripe");
        // Row 2 is a scrolled (non-frozen) but even row — no stripe.
        assert!(!is_striped(2, 0), "an even absolute row must not stripe");
        // Row 3 is scrolled and odd; column 1 isn't the cursor — stripes.
        assert!(
            is_striped(3, 1),
            "a scrolled, odd absolute row must stripe outside the cursor cell"
        );
        // Row 3, column 0 is the cursor's own cell — the cursor wins.
        assert!(!is_striped(3, 0), "the cursor cell must never stripe");
        // Row 4 is scrolled and even — no stripe.
        assert!(!is_striped(4, 0), "an even absolute row must not stripe");
    }

    /// [`CellGrid::editing`] on the pixel path: the cursor cell's own
    /// plain text never paints while an edit is active, and the edit
    /// buffer paints instead through [`paint_edit_cell`] — the same
    /// pixel overlay [`crate::primitives::data_table::DataTable`]'s own
    /// `editing` paints through.
    #[test]
    fn editing_cell_paints_the_overlay_buffer_in_place_of_the_plain_text() {
        let mut grid = grid();
        grid.editing = Some(CellEditState {
            text: "hi".to_string(),
            cursor: 2,
            selection_anchor: None,
            placeholder: None,
        });
        let layout = grid.resolve_layout(200.0, 100.0, 10.0, 15.0, 0.0, 0.0);
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut surface = RecordingSurface::default();
        let theme = Theme::default();
        let style = Style::default();
        paint(&grid, area, &layout, &mut surface, &theme, &style);

        assert!(
            surface.text_runs.iter().any(|(_, t, _, _)| t == "hi"),
            "the edit buffer must paint over the cursor cell"
        );
        assert!(
            !surface.text_runs.iter().any(|(_, t, _, _)| t == "r11"),
            "the cursor cell's own plain text must not paint while editing"
        );

        let row = layout.rows.iter().find(|r| r.index == 1).unwrap();
        let col = layout.cols.iter().find(|c| c.index == 1).unwrap();
        let cell_rect = Rect::new(col.start, row.start, col.size, row.size);
        let (rect, _, _, _) = surface
            .text_runs
            .iter()
            .find(|(_, t, _, _)| t == "hi")
            .unwrap();
        assert!(
            rect.x >= cell_rect.x && rect.x + rect.width <= cell_rect.x + cell_rect.width,
            "the edit buffer must paint within the cursor cell's own rect: {rect:?} vs \
             {cell_rect:?}"
        );
    }
}
