//! `DataTable` primitive: a flat, scrollable multi-column table with
//! sortable headers and row selection.
//!
//! Distinct from `TreeTable` (hierarchical rows with expand/collapse).
//! Column-sizing helpers are shared via `quadraui::internal::columns` (not public).
//!
//! # Backend contract
//!
//! Render column headers (with sort indicators when `sort_column` is
//! set), then `rows[scroll_offset..]` until the viewport fills. Each
//! cell is a `StyledText` positioned within its column bounds.
//! Click on header → `DataTableEvent::HeaderClicked { col }`; right-click
//! on header → `DataTableEvent::HeaderContextMenuRequested { col, position }`.
//! A single click on a row → `DataTableEvent::RowSelected { idx }` (select);
//! a double-click → the distinct `DataTableEvent::RowDoubleClicked { idx }`
//! (open), so an app can tell "select" from "open" apart — see
//! `RowActivated`'s own doc. Up/Down move the selection the same way
//! `RowSelected` does; Enter activates the current selection as
//! `RowActivated`, mirroring the mouse's double-click rather than its
//! single click. An app that wants "open this row" from mouse and
//! keyboard alike listens for both `RowActivated` and `RowDoubleClicked`.
//! The app updates `selected_idx`, `scroll_offset`, and sort state for the
//! next frame.
//!
//! When `footer` is `Some`, render it pinned below the (possibly
//! shorter) visible body — laid out against the same resolved
//! columns, separated by a divider rule. The footer never scrolls,
//! is excluded from `visible_rows` / scrollbar math (reserved via
//! `DataTableLayout::footer_height`, which is `row_height * 2.0` — a
//! divider row plus the content row), and is not hit-testable as a
//! row (`DataTableHit::Footer`, not `Row`).
//!
//! # Coordinate spaces (`h_scroll`)
//!
//! [`ResolvedColumn::x`] lives in **content space**: it always starts at
//! `0.0` for the first column and runs to `content_width`, which may be
//! wider than the viewport when `min_total_width` is set. Every painter
//! (the cell-grid one in [`paint_cells`] and the pixel one in
//! `native_surface_paint`) paints a column at `rc.x - h_scroll`, so
//! **viewport space** — the space every
//! click arrives in — is content space shifted left by `h_scroll`.
//!
//! Everything on [`DataTableLayout`] that takes an `x` from a pointer
//! ([`DataTableLayout::hit_test`], [`DataTableLayout::column_hit`],
//! [`DataTableLayout::drag_divider`]) therefore takes it in **viewport
//! space** and adds [`DataTableLayout::h_scroll`] back before comparing
//! against `columns`. At `h_scroll == 0.0` the two spaces coincide and
//! the conversion is a no-op.
//!
//! ## `h_scroll` must already agree with what was painted
//!
//! Pointer positions are **raw pixel/cell coordinates** — for the TUI
//! backend, `Point::new(event.column as f32, event.row as f32)`
//! (`tui::events`), an integer cell index, *not* a cell-centre `+ 0.5`.
//! `DataTableLayout::h_scroll` therefore has to be exactly the value the
//! renderer subtracted when it painted, not merely "close" to it — any
//! rounding a backend applies at paint time must already be baked into
//! the `h_scroll` carried on the layout `hit_test` runs against, because
//! `hit_test` does no rounding of its own.
//!
//! Pixel backends paint at the exact fractional `h_scroll`, so the
//! layout's `h_scroll` — copied verbatim from `DataTable::h_scroll` in
//! [`DataTable::layout`] — already matches.
//!
//! A cell grid paints at `h_scroll.round()`, so the cell-grid layout
//! overwrites the returned layout's `h_scroll` with that same rounded
//! value. It does that in one place — `paint_cells::cell_data_table_layout`
//! — which both the cell paint and the `Primitive::layout` a hit-test
//! reads route through, so the layout-on-demand hit-test path (no
//! repaint) agrees with the paint bit-for-bit. A cell-grid caller that
//! calls [`DataTable::layout`] directly would reopen that mismatch; go
//! through `Primitive::layout` instead. The same applies to any caller that hand-builds a
//! `DataTableLayout` for a cell-granular surface: it must apply the
//! rounding itself.
//!
//! One residual, pre-existing: the TUI paint loop rounds each column's
//! `rc.x` and the scroll offset independently (`rc.x.round() - h_off`),
//! while `hit_test` compares against the continuous `rc.x`. For columns
//! whose resolved boundaries aren't integers (`Flex`/`Content` widths that
//! don't divide evenly) the two can disagree by up to one cell.

// Only the `Primitive` impl and its `Layout` type name `Rect` at module
// scope; the paint helpers below import it inside their own backend-gated
// modules. Gated to the same backend set those items are.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
use crate::event::Rect;
use crate::primitives::cell_grid::CellEditState;
use crate::primitives::layout_metrics;
use crate::types::{Decoration, Icon, Modifiers, SelectionMode, StyledText, WidgetId};
use serde::{Deserialize, Serialize};

/// Column definition for a `DataTable`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Column {
    pub title: String,
    /// A second, muted part painted after `title` with a space between —
    /// a column's type or unit ("id INTEGER", with "INTEGER" dimmed).
    /// `None` paints `title` alone.
    /// Measured alongside `title` for [`ColumnWidth::Content`]; when the
    /// column is too narrow to show both in full, `detail` is truncated
    /// before `title` ever is.
    #[serde(default)]
    pub detail: Option<String>,
    /// Sizing strategy for this column.
    #[serde(default)]
    pub width: ColumnWidth,
    /// Horizontal text alignment within the column.
    #[serde(default)]
    pub align: ColumnAlign,
}

/// Column width strategy.
///
/// `#[non_exhaustive]` so a future unit variant (or anything else) can land
/// without breaking an external exhaustive `match` — see
/// `CLAUDE.md`'s *Downstream consumers* section.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum ColumnWidth {
    /// Fixed width in the backend's **native unit**: exactly `n` cells on
    /// TUI and exactly `n` pixels/DIPs on GTK/macOS/Win. Deliberately
    /// unit-ambiguous across backend families, for a layout tuned per
    /// backend; [`ColumnWidth::FixedCells`] and [`ColumnWidth::FixedPx`]
    /// instead keep one meaning everywhere by converting to the other
    /// family's unit. Not affected by flex distribution.
    Native(f32),
    /// Fixed width in **cells**: exactly `n` cells on TUI, and `n` times
    /// the pixel backend's own average glyph width on GTK/macOS/Win — so
    /// the same declared width reads as roughly the same number of
    /// average-width characters on every backend. Not affected by flex
    /// distribution.
    FixedCells(f32),
    /// Fixed width in **pixels**: exactly `n` pixels/DIPs on a pixel
    /// backend (GTK/macOS/Win), and `n` divided by a nominal 8px terminal
    /// cell on TUI — so a pixel-tuned width degrades to a proportionate
    /// cell count on a terminal rather than being read as cells outright.
    /// Not affected by flex distribution.
    FixedPx(f32),
    /// Flex weight — columns share remaining space proportionally.
    /// `Flex(1.0)` and `Flex(2.0)` in the same table give a 1:2 split.
    Flex(f32),
    /// Size to content with optional min/max clamps. The measurer
    /// determines the header's natural width, and the column's own cells
    /// (the rows the table currently holds) are measured the same way —
    /// the column sizes to whichever is widest, then the layout clamps to
    /// `[min, max]`.
    Content { min: f32, max: f32 },
}

impl Default for ColumnWidth {
    fn default() -> Self {
        ColumnWidth::Flex(1.0)
    }
}

/// Horizontal text alignment within a column cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ColumnAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// One row in a `DataTable`. `cells` must have the same length as the
/// table's `columns`. Missing cells are treated as empty; extra cells
/// are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DataRow {
    pub cells: Vec<StyledText>,
    #[serde(default)]
    pub decoration: Decoration,
}

/// Sort direction indicator for column headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// Optional app-supplied override for the sort-direction glyphs
/// `native_surface_paint` appends to a sorted column's header title.
///
/// A separate, `#[non_exhaustive]` type carried by
/// [`DataTable::glyphs`], so a glyph slot can be added here without
/// touching the descriptor. `None` (the default) renders the codicon sort
/// arrows on pixel backends and `▲`/`▼` on TUI.
///
/// Each slot is an [`Icon`] — `glyph` for when
/// [`crate::Backend::nerd_fonts_enabled`] is set, `fallback` otherwise
/// — rather than a bare string. A bare `&str`/`String` still works via
/// `Icon`'s blanket `From` impls.
///
/// Unlike [`crate::primitives::context_menu::ContextMenuGlyphs`] and
/// [`crate::primitives::tab_bar::TabBarGlyphs`] — both of which paint a
/// single terminal cell and so take only the resolved string's first
/// `char` — the TUI rasteriser splices this override's whole resolved
/// `&str` into the column-header title, so a multi-character glyph is
/// not truncated here. `Icon::color` is resolved but not painted on
/// TUI either way: the header always uses the theme's header
/// foreground colour.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct DataTableGlyphs {
    #[serde(default)]
    sort_ascending: Option<Icon>,
    #[serde(default)]
    sort_descending: Option<Icon>,
}

impl DataTableGlyphs {
    /// An empty override set — painting with `Some(&Self::new())` is
    /// byte-identical to painting with `None`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Override the ascending-sort glyph (default: the codicon
    /// sort-ascending glyph on GUI).
    #[must_use]
    pub fn with_sort_ascending_glyph(mut self, glyph: impl Into<Icon>) -> Self {
        self.sort_ascending = Some(glyph.into());
        self
    }

    /// Override the descending-sort glyph (default: the codicon
    /// sort-descending glyph on GUI).
    #[must_use]
    pub fn with_sort_descending_glyph(mut self, glyph: impl Into<Icon>) -> Self {
        self.sort_descending = Some(glyph.into());
        self
    }

    /// The overridden ascending-sort glyph, if set.
    #[must_use]
    pub fn sort_ascending_glyph(&self) -> Option<&Icon> {
        self.sort_ascending.as_ref()
    }

    /// The overridden descending-sort glyph, if set.
    #[must_use]
    pub fn sort_descending_glyph(&self) -> Option<&Icon> {
        self.sort_descending.as_ref()
    }
}

/// Declarative description of a `DataTable` widget.
///
/// # Examples
///
/// ```
/// use quadraui::{Column, ColumnMeasure, DataRow, DataTable, DataTableHit, StyledText, WidgetId};
///
/// let table = DataTable {
///     selection_mode: Default::default(),
///     selected_indices: Vec::new(),
///     id: WidgetId::new("table:results"),
///     columns: vec![Column {
///         title: "Name".to_string(),
///         detail: None,
///         width: Default::default(),
///         align: Default::default(),
///     }],
///     rows: vec![DataRow {
///         cells: vec![StyledText::plain("main.rs")],
///         decoration: Default::default(),
///     }],
///     selected_idx: None,
///     scroll_offset: 0,
///     items_window: None,
///     scroll_px: None,
///     sort: None,
///     has_focus: true,
///     show_scrollbar: false,
///     min_total_width: None,
///     h_scroll: 0.0,
///     column_overrides: vec![],
///     footer: None,
///     bordered: false,
///     striped: false,
///     glyphs: None,
///     row_height: None,
///     cell_padding_x: None,
///     editing: None,
/// };
///
/// let layout = table.layout(80.0, 10.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(20.0));
/// assert_eq!(layout.hit_test(0.0, 1.0, 0, table.rows.len()), DataTableHit::Row { idx: 0 });
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DataTable {
    pub id: WidgetId,
    pub columns: Vec<Column>,
    pub rows: Vec<DataRow>,
    /// The cursor row, and the anchor a Shift range grows from.
    #[serde(default)]
    pub selected_idx: Option<usize>,
    /// [`SelectionMode::Multi`] lets Ctrl/Cmd and Shift clicks, Shift+arrow
    /// keys, Ctrl/Cmd+A and Ctrl+Space/Insert grow a multi-selection,
    /// reported as [`DataTableEvent::SelectionSet`]. Default `Single`.
    #[serde(default)]
    pub selection_mode: SelectionMode,
    /// The multi-selection to paint (row indices), usually the last
    /// [`DataTableEvent::SelectionSet`]'s `indices` echoed back. Painted
    /// with the selection colour alongside `selected_idx`; empty paints
    /// `selected_idx` alone.
    #[serde(default)]
    pub selected_indices: Vec<usize>,
    #[serde(default)]
    pub scroll_offset: usize,
    /// Where the loaded rows sit in the real collection: when set, the
    /// payload holds rows `start..` of `total`, and `scroll_offset`, the selection and
    /// every row index in this widget's events are absolute indices into
    /// those `total` rows.
    ///
    /// `None`: the payload is the whole collection. A windowed widget asks
    /// for rows it scrolls to with [`crate::UiEvent::RowsRequested`], after
    /// input only, so the app sends the rows its first viewport shows (and
    /// any a larger viewport shows after a resize) without being asked;
    /// unloaded rows paint as placeholders. See
    /// [`crate::behaviour::row_window`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_window: Option<crate::behaviour::row_window::ItemsWindow>,
    /// Scroll position finer than a whole row, in the surface's native
    /// units — pixels on GTK, macOS and Windows, rows on TUI (where 1.0 is
    /// one row); when set it wins over `scroll_offset`.
    ///
    /// A caller's [`crate::primitive::PaintState::scroll_px`] wins over
    /// this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_px: Option<f32>,
    /// Which column is sorted, and in which direction. `None` = no
    /// sort indicator shown.
    #[serde(default)]
    pub sort: Option<(usize, SortDirection)>,
    #[serde(default)]
    pub has_focus: bool,
    /// Show a vertical scrollbar when rows exceed the viewport.
    #[serde(default)]
    pub show_scrollbar: bool,
    /// Minimum total width for all columns. When the viewport is
    /// narrower, columns are laid out at this width and a horizontal
    /// scrollbar appears. `None` = columns squeeze to fit.
    #[serde(default)]
    pub min_total_width: Option<f32>,
    /// Horizontal scroll offset in surface-native units (pixels for
    /// GTK, cells for TUI). Only meaningful when `min_total_width`
    /// causes the content to be wider than the viewport.
    #[serde(default)]
    pub h_scroll: f32,
    /// Per-column width overrides from user drag. When set, an override
    /// replaces the column's `ColumnWidth` strategy with a literal
    /// native-unit width, honored as-is with no unit conversion.
    /// `None` entries mean the column uses its original strategy.
    /// Must be the same length as `columns` or empty.
    #[serde(default)]
    pub column_overrides: Vec<Option<f32>>,
    /// Optional pinned summary/totals row, laid out against the same
    /// resolved columns as the body. Rendered below the visible body
    /// rows regardless of `scroll_offset`; excluded from selection,
    /// sort, and row hit-testing. `None` (the default) renders
    /// byte-for-byte identical to a table with no footer.
    #[serde(default)]
    pub footer: Option<DataRow>,
    /// Reserve a 1-cell/pixel margin on every edge of the table's
    /// viewport for a decorative frame, mirroring
    /// [`crate::primitives::list::ListView::bordered`] and
    /// [`crate::types::TreeStyle::bordered`].
    ///
    /// [`DataTable::layout`] insets the header, body rows, footer and
    /// scrollbars by this margin when set, so row 0's first column and
    /// the header row never share a cell with whatever chrome a host
    /// paints around the widget — most notably the generic focus-ring
    /// convention (`crate::tui::draw_focus_ring` and its GTK/macOS/Win
    /// counterparts), which overlays the widget's full tab-stop rect and
    /// would otherwise overwrite the table's own header, first column
    /// and last row. Set this when the table can receive that ring.
    ///
    /// **Currently only the cell-grid painter paints the reserved margin
    /// as a border** — same opt-in-per-backend
    /// precedent as `TreeStyle::bordered`. GTK/macOS/Win rasterisers don't
    /// yet draw a frame in the reserved space, but [`DataTable::layout`]
    /// applies the inset unconditionally, so on those backends setting
    /// this both shrinks the content area *and* shifts `hit_test`/
    /// `column_hit`/`drag_divider` by the same margin their own paint
    /// code doesn't move — a 1-unit click/paint mismatch until each
    /// backend's rasteriser grows a border to match.
    #[serde(default)]
    pub bordered: bool,
    /// Tint every other body row with
    /// [`crate::theme::Theme::row_alt_bg`] ("zebra striping"), keyed on
    /// the absolute row index so a row keeps its shade while scrolling.
    /// A caller's [`crate::primitive::PaintState::striped`] also turns it
    /// on; `false` (the default) paints no stripe.
    #[serde(default)]
    pub striped: bool,
    /// Sort-direction glyph overrides for the header — see
    /// [`DataTableGlyphs`]. `None` keeps each backend's default arrows.
    #[serde(default)]
    pub glyphs: Option<DataTableGlyphs>,
    /// Row (and header) pitch override, in surface-native units — pixels
    /// on GTK/macOS/Win, matching the same `row_height` [`DataTable::layout`]
    /// already takes as a parameter. `None` (the default) uses the
    /// backend's own chrome line height, unchanged from before this field
    /// existed; `Some` lets one table paint denser or more generously than
    /// the app's ambient font without touching [`crate::style::Style`],
    /// which only floors every widget's row pitch app-wide and never
    /// shrinks it (see [`crate::primitive::LayoutCtx::resolve_row_height`]).
    /// The header height scales with it (`row_height * 1.2`, same ratio as
    /// the unscaled default).
    ///
    /// **No effect on TUI.** A terminal cell is the smallest unit a
    /// rasteriser can address — [`crate::primitives::data_table::paint_cells`]
    /// paints exactly one cell per row regardless of this field, the same
    /// "cell-grid has nothing to refine" story every [`crate::style::Style`]
    /// chrome-height token already documents.
    #[serde(default)]
    pub row_height: Option<f32>,
    /// Horizontal padding inside every header, body and footer cell, in
    /// surface-native units — pixels on GTK/macOS/Win, terminal cells on
    /// TUI (rounded to the nearest whole cell). Applied on both sides of a
    /// cell's content: the text budget shrinks by `2.0 * cell_padding_x`
    /// and a left-aligned (header: also centred/right) run starts
    /// `cell_padding_x` in from the column edge, so an over-full cell
    /// still ellipsis-truncates inside the padded box rather than under
    /// it. `None`/`0.0` (the default) keeps text flush with the column
    /// edge, the behavior before this field existed.
    #[serde(default)]
    pub cell_padding_x: Option<f32>,
    /// Active inline edit of the keyboard column cursor's cell, if any —
    /// F2 requests it ([`DataTableEvent::CellEditRequested`]), typing
    /// edits it through [`DataTableEvent::CellEditChanged`], Enter/Tab
    /// commit ([`DataTableEvent::CellEditCommitted`]), Escape cancels
    /// ([`DataTableEvent::CellEditCancelled`]). Mirrors
    /// [`crate::primitives::cell_grid::CellGrid::editing`]:
    /// [`crate::interactive::Interactive::handle`] owns this state, a host
    /// never sets it directly except to answer a `CellEditRequested` with a
    /// fresh [`CellEditState`] seeded with that cell's current text, the
    /// same request/seed dance `CellGrid`'s own `editing` follows. The
    /// edited cell is `(selected_idx, col)`, `col` the keyboard's column
    /// cursor at the time the edit started — see
    /// [`DataTableEvent::ColumnFocused`]. Boxed so the common `None` case
    /// keeps [`Self`] no bigger than before this field existed — unboxed,
    /// `CellEditState`'s `String` and two `Option<usize>`s would make
    /// `DataTable` the largest variant of
    /// [`crate::primitives::multi_section_view::SectionBody`] by enough
    /// to trip `clippy::large_enum_variant`.
    #[serde(default)]
    pub editing: Option<Box<CellEditState>>,
}

/// Events a `DataTable` emits back to the app.
///
/// `#[non_exhaustive]` so a future variant can land without breaking an
/// external exhaustive `match` — see `CLAUDE.md`'s *Downstream consumers*
/// section (same convention as [`CellGridEvent`][crate::CellGridEvent]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum DataTableEvent {
    /// User clicked a column header — app should toggle sort.
    HeaderClicked { col: usize },
    /// User pressed Enter while the table had focus and a row was selected
    /// — the keyboard equivalent of [`Self::RowDoubleClicked`]'s mouse
    /// gesture. An app wiring up "open this row" listens for both this and
    /// `RowDoubleClicked`, since a single click or arrow-key move never
    /// emits either — only `RowSelected`.
    RowActivated { idx: usize },
    /// User selected a row — arrow-key navigation or a plain single click.
    RowSelected { idx: usize },
    /// User double-clicked a row — distinct from `RowSelected` (a plain
    /// click) so an app can tell "select" apart from "open" without both
    /// folding into `RowActivated`. See `RowActivated`'s own doc for the
    /// keyboard/screen-reader side of the same "open" meaning.
    RowDoubleClicked { idx: usize },
    /// User scrolled the table.
    Scroll { delta: i32, modifiers: Modifiers },
    /// User dragged a column divider to resize. `col` is the column to
    /// the left of the dragged divider; `overrides` is the complete
    /// `column_overrides`-shaped result of
    /// [`DataTableLayout::drag_divider`] for this drag — `col` and the
    /// table's rightmost column have traded space (reciprocal resize),
    /// and every other column is pinned to its currently-resolved width
    /// so it doesn't reshuffle. App should replace `column_overrides`
    /// with `overrides` wholesale, not just `overrides[col]`.
    ColumnResized {
        col: usize,
        overrides: Vec<Option<f32>>,
    },
    /// The full multi-selection changed (`SelectionMode::Multi`): Ctrl/Cmd
    /// click toggled a row, Shift click/extend selected a range, or a
    /// keyboard extension grew the set. `indices` is the complete,
    /// sorted, de-duplicated selection, not just the row that changed —
    /// see [`crate::types::apply_selection_gesture`].
    SelectionSet { indices: Vec<usize> },
    /// The widget scrolled — a wheel, a scrollbar gesture, or a cursor
    /// move brought its row into view. The app stores `scroll_offset` as
    /// [`DataTable::scroll_offset`].
    ScrollChanged { scroll_offset: usize },
    /// Left/Right moved the keyboard's column cursor to `col`.
    ColumnFocused { col: usize },
    /// The user asked for row `idx`'s context menu (right-click);
    /// `col` is the column under the pointer ([`DataTableLayout::column_hit`]),
    /// `None` when the press landed outside every column (a bordered
    /// table's reserved margin, or past the last column on a table with no
    /// `min_total_width`); `position` is where, in the same coordinates
    /// the table was laid out in.
    ContextMenuRequested {
        idx: usize,
        col: Option<usize>,
        position: crate::event::Point,
    },
    /// The user right-clicked the header strip itself rather than a row —
    /// `col` is the header cell under the pointer, `position` is where, in
    /// the same coordinates the table was laid out in. Distinct from
    /// [`Self::ContextMenuRequested`] (a row's context menu) and
    /// [`Self::HeaderClicked`] (a left click, which asks for a sort).
    HeaderContextMenuRequested {
        col: usize,
        position: crate::event::Point,
    },
    /// Row `idx` was pressed with a button other than the primary and
    /// secondary ones — middle (open in a new tab), `X1`/`X2` (back /
    /// forward) or a backend-specific button. A left press selects
    /// ([`Self::RowSelected`] / [`Self::SelectionSet`]); a right press asks
    /// for the context menu ([`Self::ContextMenuRequested`]). `col` is the
    /// column under the pointer, `None` under the same conditions as
    /// [`Self::ContextMenuRequested`]'s own `col`.
    RowClicked {
        idx: usize,
        col: Option<usize>,
        button: crate::event::MouseButton,
        modifiers: Modifiers,
    },
    /// A key was pressed while the table had focus. Reported whether or
    /// not the table also claimed the key itself — an unmodified
    /// printable char that fed the typeahead jump is reported here too,
    /// alongside whatever event the jump itself resolves to — so an app
    /// with its own shortcut on the same key (a filter box's `/`, a
    /// rename session's letters) always sees it. Mirrors
    /// [`crate::TreeEvent::KeyPressed`].
    KeyPressed { key: String, modifiers: Modifiers },
    /// F2 at the keyboard cursor `(row, col)` with no edit already active.
    /// The host responds by setting [`DataTable::editing`] to a fresh
    /// [`CellEditState`] seeded with that cell's current text — the same
    /// request/seed dance [`crate::CellGridEvent::CellEditRequested`]
    /// follows for F2 (unlike a mouse gesture that already knows the
    /// clicked position, nothing here tells the host where in the text a
    /// caret should land, so the host picks that too).
    CellEditRequested { row: usize, col: usize },
    /// An inline edit began at `(row, col)`, self-seeded with that cell's
    /// own current text — a mouse gesture that already knows which cell
    /// and needs no [`Self::CellEditRequested`] round trip, the way
    /// [`crate::CellGrid`]'s own click-to-edit works. `edit` is what the
    /// host sets [`DataTable::editing`] to.
    CellEditStarted {
        row: usize,
        col: usize,
        edit: CellEditState,
    },
    /// The in-progress edit's text buffer changed (insert/delete/select) —
    /// `edit` is what the host sets [`DataTable::editing`] to.
    CellEditChanged {
        row: usize,
        col: usize,
        edit: CellEditState,
    },
    /// The user confirmed the in-progress edit — Enter or Tab. The host
    /// hands `text` to its data for `(row, col)` and clears
    /// [`DataTable::editing`].
    CellEditCommitted {
        row: usize,
        col: usize,
        text: String,
    },
    /// The user cancelled the in-progress edit (Escape) — the cell's value
    /// is unchanged; the host clears [`DataTable::editing`].
    CellEditCancelled { row: usize, col: usize },
}

impl DataTableEvent {
    /// The event a press on row `idx`, resolved by
    /// [`crate::SelectionCore::press`], reports. `position` is the press
    /// point in the coordinates the table was laid out in; `col` is the
    /// column under that point ([`DataTableLayout::column_hit`]), carried
    /// onto [`Self::ContextMenuRequested`]/[`Self::RowClicked`] only — a
    /// plain select/multi-select move has no use for it.
    pub fn from_row_press(
        press: crate::RowPress,
        idx: usize,
        col: Option<usize>,
        modifiers: Modifiers,
        position: crate::event::Point,
    ) -> Self {
        use crate::RowPress;
        match press {
            RowPress::Select => Self::RowSelected { idx },
            RowPress::Set(indices) => Self::SelectionSet { indices },
            RowPress::ContextMenu => Self::ContextMenuRequested { idx, col, position },
            RowPress::Click(button) => Self::RowClicked {
                idx,
                col,
                button,
                modifiers,
            },
        }
    }
}

// ── Layout ──────────────────────────────────────────────────────────────

/// Measure result for a single column — returned by the measurer
/// callback in [`DataTable::layout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnMeasure {
    pub content_width: f32,
}

impl ColumnMeasure {
    pub fn new(content_width: f32) -> Self {
        Self { content_width }
    }
}

/// Resolved column position after layout.
///
/// `x` is in **content space** — measured from the left edge of the
/// first column, *not* from the left edge of the viewport. When
/// `h_scroll` is non-zero the two differ; see the module header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedColumn {
    pub x: f32,
    pub width: f32,
}

/// Hit-test result for a `DataTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataTableHit {
    /// Click on a column header.
    Header { col: usize },
    /// Click on a column header divider — start a resize drag.
    /// The column index is the column to the LEFT of the divider.
    HeaderDivider { col: usize },
    /// Click on a body row.
    Row { idx: usize },
    /// Click on the pinned footer/summary row.
    Footer,
    /// Click on the vertical scrollbar's track
    /// ([`DataTableLayout::v_scrollbar_track`]).
    Scrollbar,
    /// Click on empty space below the last row.
    Empty,
}

/// Fully-resolved DataTable layout.
///
/// `#[non_exhaustive]`: per PRIMITIVE_RULES rule 8, this keeps future
/// field additions non-breaking regardless of what downstream ends up
/// doing with the struct. Today no downstream crate constructs or
/// pattern-matches this type directly — both `coord-tui` and `vimcode`
/// only ever receive it from `.layout()` — but there's no reason to
/// leave that door open for free.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DataTableLayout {
    pub header_height: f32,
    pub row_height: f32,
    pub columns: Vec<ResolvedColumn>,
    /// Number of rows that fit in the viewport (excluding header).
    pub visible_rows: usize,
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// Width reserved for the vertical scrollbar (0 when hidden).
    pub scrollbar_width: f32,
    /// Total content width after column layout. When this exceeds
    /// `viewport_width`, horizontal scrolling is active.
    pub content_width: f32,
    /// Height reserved for the horizontal scrollbar (0 when not
    /// scrolling horizontally).
    pub h_scrollbar_height: f32,
    /// Height reserved for the pinned footer (0 when `footer` is
    /// `None`). Always `row_height * 2.0` when present — one row for
    /// the divider rule, one for the summary content — so the divider
    /// never overwrites the last body row in cell-granular backends
    /// (TUI) and stays visually breathing-room'd in pixel backends.
    pub footer_height: f32,
    /// The horizontal scroll offset this layout was **painted** at — not
    /// necessarily a bit-for-bit copy of [`DataTable::h_scroll`], carried
    /// here so hit-testing can undo the same shift the renderer applied.
    ///
    /// Backends paint column `i` at `columns[i].x - h_scroll`, so a
    /// pointer `x` in viewport space maps to `x + h_scroll` in the
    /// content space `columns` is expressed in. `0.0` (the overwhelmingly
    /// common case) makes every conversion an identity.
    ///
    /// For pixel backends this is exactly `DataTable::h_scroll`. For
    /// cell-granular backends (TUI) it is `DataTable::h_scroll.round()`
    /// — the same rounding the renderer applies before subtracting it
    /// from each column's `x` — because `hit_test`/`column_hit` add this
    /// field back with no rounding of their own; a mismatch here
    /// misroutes clicks whenever `DataTable::h_scroll`'s fractional part
    /// crosses 0.5. The cell-grid layout `Primitive::layout` returns
    /// applies it, so the paint and every hit-test agree.
    pub h_scroll: f32,
    /// Margin reserved on the left/right edges when [`DataTable::bordered`]
    /// is set — `1.0` in surface-native units (1 cell on TUI), `0.0`
    /// otherwise. [`Self::hit_test`] and [`Self::column_hit`] treat `x`
    /// inside `[0, inset_x)` and `[viewport_width - inset_x,
    /// viewport_width)` as the border frame itself — never a column —
    /// and [`Self::content_x`] subtracts this before adding `h_scroll`
    /// back, so a caller always passes the same raw, un-translated
    /// pointer position regardless of `bordered`.
    pub inset_x: f32,
    /// Margin reserved on the top/bottom edges when [`DataTable::bordered`]
    /// is set — `1.0` in surface-native units (1 cell on TUI), `0.0`
    /// otherwise. Mirrors [`Self::inset_x`] for `y`: `header_height`,
    /// `visible_rows` and `footer_height` are already resolved against
    /// the margin-reduced interior, so [`Self::hit_test`] only needs to
    /// shift an incoming `y` down by this amount before comparing
    /// against them.
    pub inset_y: f32,
    /// The vertical scrollbar's track, relative to the table's own
    /// origin: the rightmost [`Self::scrollbar_width`] of the interior,
    /// from below the header to above the footer. `Some` only when
    /// [`DataTable::show_scrollbar`] is set and the rows overflow. Every
    /// painter draws the track here and [`Self::hit_test`] resolves it to
    /// [`DataTableHit::Scrollbar`], so the two never disagree.
    pub v_scrollbar_track: Option<crate::event::Rect>,
    /// How far the first visible row is shifted up past the header, in
    /// the same units as [`Self::row_height`] — the sub-row remainder of a
    /// pixel-precise scroll ([`DataTable::scroll_sub_row_px`]). `0.0` from
    /// [`DataTable::layout`]; the widget's `Primitive::layout` sets it
    /// from its paint state's `scroll_px`, as does a painter that scrolls
    /// by a fraction of a row on the layout it returns, so
    /// [`Self::hit_test`] resolves rows at the offset they were painted
    /// at.
    pub scroll_sub_px: f32,
}

/// Grab zone half-width for column divider detection, on a pixel backend
/// (surface units) — generous enough for a mouse to land on a hairline
/// divider. [`DataTableLayout::in_divider_grab_zone`] uses a much
/// narrower zone on a cell-granular backend, where this constant would
/// otherwise swallow most of a short column's own header label.
const DIVIDER_GRAB_PX: f32 = 3.0;

impl DataTableLayout {
    /// Is content-space `cx` inside the divider grab zone at `right_edge`
    /// (a column's own right edge, [`ResolvedColumn::x`] `+`
    /// [`ResolvedColumn::width`])?
    ///
    /// On a pixel backend ([`Self::row_height`] `> 1.5`, mirroring
    /// [`resolve_columns`]'s own cell-grid threshold) this is the flat
    /// symmetric [`DIVIDER_GRAB_PX`] window the header always used — a
    /// mouse pointer needs several pixels of slack to land on a
    /// hairline. On a cell-granular backend (TUI) a pointer can only ever
    /// land on a whole cell, and the `│` separator glyph
    /// [`crate::primitives::data_table::paint_cells::draw_band`] paints
    /// is always the column's own *last* cell (its right edge rounded to
    /// the cell grid, minus one) — so the grab zone there is exactly that
    /// one cell, never reaching into the next column's
    /// first (painted-label) cell the way a multi-cell pixel-sized window
    /// would once `DIVIDER_GRAB_PX` is read as whole cells instead of
    /// pixels.
    fn in_divider_grab_zone(&self, cx: f32, right_edge: f32) -> bool {
        if self.row_height > 1.5 {
            (cx - right_edge).abs() <= DIVIDER_GRAB_PX
        } else {
            let edge = right_edge.round();
            cx >= edge - 1.0 && cx < edge
        }
    }

    /// Which column owns content-space `cx`, with no clamping.
    ///
    /// On a pixel backend (see [`Self::in_divider_grab_zone`] for the
    /// threshold) membership is the raw `[x, x + width)` range. On a
    /// cell-granular backend the painter
    /// ([`crate::primitives::data_table::paint_cells`]) draws each column
    /// from `x.round()` to `(x + width).round()`, so membership uses those
    /// same rounded edges: a `Flex` column whose resolved `x` is
    /// fractional owns exactly the cells painted as its own, including
    /// the first character of its label.
    fn column_at_content_x(&self, cx: f32) -> Option<usize> {
        if self.row_height > 1.5 {
            self.columns
                .iter()
                .position(|c| cx >= c.x && cx < c.x + c.width)
        } else {
            self.columns
                .iter()
                .position(|c| cx >= c.x.round() && cx < (c.x + c.width).round())
        }
    }

    /// Convert a pointer `x` in **viewport space** into the **content
    /// space** [`ResolvedColumn::x`] is expressed in, undoing the same
    /// `- h_scroll` shift the renderer applies when painting.
    ///
    /// Identity when `h_scroll == 0.0`.
    ///
    /// This performs no rounding of its own — it trusts `self.h_scroll`
    /// to already be exactly the value the renderer subtracted at paint
    /// time (see the module-level "`h_scroll` must already agree with
    /// what was painted" section). Pointer coordinates are raw pixel/cell
    /// positions, not cell-centres, so there is no `+ 0.5` to lean on:
    /// a cell-granular backend that fed this an un-rounded `h_scroll`
    /// while painting at a rounded offset would misroute clicks whenever
    /// `h_scroll`'s fractional part crosses 0.5.
    ///
    /// Also undoes [`Self::inset_x`]'s left-margin shift first — `0.0`
    /// when the table isn't [`DataTable::bordered`], so this is an
    /// identity add-on to the pre-existing behaviour.
    ///
    /// Public so every caller converting a pointer into column space —
    /// [`crate::primitives::tree_table::TreeTableLayout::hit_test`]'s
    /// chevron test, a host's own divider drag — reuses this formula
    /// rather than re-deriving it.
    #[inline]
    pub fn content_x(&self, x: f32) -> f32 {
        (x - self.inset_x) + self.h_scroll
    }

    /// Is viewport-space `x` inside the vertical scrollbar's track, on a
    /// table whose columns only reach there *because* of `h_scroll`?
    ///
    /// The strip is the rightmost `scrollbar_width` of the viewport —
    /// painted over by the scrollbar itself, so nothing under it is
    /// clickable column geometry. Adding `h_scroll` back would otherwise
    /// slide a real column beneath the track and let a track click sort
    /// the wrong header.
    ///
    /// Deliberately inert at `h_scroll == 0.0`. A `min_total_width`
    /// table's columns already extend past the strip's left edge at zero
    /// scroll, so an unconditional exclusion would change what such a
    /// table's *unscrolled* clicks resolve to. Pre-existing strip-fall-through
    /// at zero scroll is the callers' to intercept; this mechanism's job is
    /// only to avoid introducing a new one.
    #[inline]
    fn in_v_scrollbar_strip(&self, x: f32) -> bool {
        self.h_scroll != 0.0
            && self.scrollbar_width > 0.0
            && x >= (self.viewport_width - self.inset_x - self.scrollbar_width).max(0.0)
    }

    /// Resolve a click to a header / divider / row / footer.
    ///
    /// `x` and `y` are **viewport-relative**: `x` is measured from the
    /// table's left edge, *before* `h_scroll` is added back, so callers
    /// pass the raw pointer position. Unaffected by [`DataTable::bordered`]:
    /// a caller always passes the same raw position regardless of
    /// `inset_x`/`inset_y`, which this method accounts for internally —
    /// a click landing in the reserved border margin resolves to
    /// [`DataTableHit::Empty`], never a header/row/footer.
    pub fn hit_test(
        &self,
        x: f32,
        y: f32,
        scroll_offset: usize,
        total_rows: usize,
    ) -> DataTableHit {
        if x < self.inset_x
            || y < self.inset_y
            || x >= self.viewport_width - self.inset_x
            || y >= self.viewport_height - self.inset_y
        {
            return DataTableHit::Empty;
        }
        if let Some(track) = self.v_scrollbar_track {
            if x >= track.x
                && x < track.x + track.width
                && y >= track.y
                && y < track.y + track.height
            {
                return DataTableHit::Scrollbar;
            }
        }
        let y = y - self.inset_y;
        if y < self.header_height {
            // The vertical scrollbar owns its strip outright — never let
            // horizontally-scrolled column geometry leak underneath it.
            if self.in_v_scrollbar_strip(x) {
                return DataTableHit::Empty;
            }
            let cx = self.content_x(x);
            // Check dividers first (higher priority than header body).
            for (i, rc) in self.columns.iter().enumerate() {
                let right_edge = rc.x + rc.width;
                if i + 1 < self.columns.len() && self.in_divider_grab_zone(cx, right_edge) {
                    return DataTableHit::HeaderDivider { col: i };
                }
            }
            // No clamping: a `cx` before the first column's left edge or
            // past the last column's right edge is genuinely *no* column,
            // not column 0 and not the last column.
            return match self.column_at_content_x(cx) {
                Some(col) => DataTableHit::Header { col },
                None => DataTableHit::Empty,
            };
        }
        // Rows resolve through the inverse of the painters' own row walk,
        // so a sub-row scroll hit-tests the row painted under `y`.
        let body_bottom = self.header_height + self.visible_rows as f32 * self.row_height;
        if y < body_bottom {
            return match crate::primitives::row_stack::row_index_at(
                y,
                self.header_height,
                self.row_height,
                scroll_offset,
                self.scroll_sub_px,
            ) {
                Some(idx) if idx < total_rows => DataTableHit::Row { idx },
                _ => DataTableHit::Empty,
            };
        }
        if self.footer_height > 0.0 && y < body_bottom + self.footer_height {
            return DataTableHit::Footer;
        }
        DataTableHit::Empty
    }

    /// Which column is painted under viewport-space `x`, if any.
    ///
    /// This is the cell-resolution counterpart to [`Self::hit_test`]
    /// (which reports rows, not cells) and takes `x` in the same
    /// **viewport space**: `h_scroll` is added back before the lookup,
    /// and the vertical scrollbar strip resolves to `None`. An `x`
    /// landing in [`Self::inset_x`]'s reserved border margin also
    /// resolves to `None` — gated on `inset_x > 0.0` (i.e. only when
    /// [`DataTable::bordered`] is set) so a non-bordered table keeps the
    /// pre-existing, deliberately unclamped behaviour: an `x` past
    /// `viewport_width` can still resolve to a column whose content
    /// legitimately overflows the viewport (a `min_total_width` table).
    pub fn column_hit(&self, x: f32) -> Option<usize> {
        if self.inset_x > 0.0 && (x < self.inset_x || x >= self.viewport_width - self.inset_x) {
            return None;
        }
        if self.in_v_scrollbar_strip(x) {
            return None;
        }
        self.column_at_content_x(self.content_x(x))
    }

    /// Compute the `column_overrides` for a divider drag.
    ///
    /// `col` is the column to the LEFT of the dragged divider, as
    /// returned by [`DataTableHit::HeaderDivider`]. `pointer_x` is the
    /// drag pointer's current position in **viewport space** — the same
    /// space [`Self::hit_test`] took to produce `col`, so a caller keeps
    /// forwarding the raw pointer `x` and this converts once, internally.
    /// `min_width` is the floor both the dragged column and the
    /// last column are clamped to.
    ///
    /// **The rightmost column absorbs the slack.** Widening `col`
    /// shrinks the *last* column (`self.columns.len() - 1`), not `col + 1` —
    /// every column strictly between `col` and the last one keeps
    /// its currently-resolved width bit-for-bit (only its `x` origin
    /// shifts, which is unavoidable). This means dragging an early column
    /// wider eats the one the grid already treats as flexible — the
    /// rightmost. When `col + 1` *is* the last column this matches the
    /// original pair-resize behaviour exactly.
    ///
    /// **Once the last column bottoms out at `min_width`, the table is
    /// allowed to overflow** instead of refusing the drag: the dragged
    /// column keeps growing, total content width grows past the
    /// viewport, and [`DataTable::layout`] derives `content_width` from
    /// the resolved columns and flips `h_scrolling` on its own. Dragging
    /// back the other way reclaims that overflow into the last column
    /// first and shrinks the total back down to fit, before the dragged
    /// column itself narrows.
    ///
    /// No cascade to the second-from-last column, or any other column
    /// beyond the last, is ever recruited. A cascade would be lossy in one
    /// direction — dragging back would not return the columns it pushed to
    /// their original widths because which column absorbed what depends on
    /// drag history. The rule here is instead a pure function of the
    /// pointer position (`target`/`last_width` below), which makes it
    /// reversible by construction: drag out and back to the same pointer
    /// position and every column — including the last one — returns to
    /// exactly its starting value.
    ///
    /// A fixed-width last column still absorbs: `drag_divider` already
    /// pins every column as a numeric override regardless of its declared
    /// [`ColumnWidth`], so this falls out of the existing model rather than
    /// being a new special case.
    ///
    /// "Rightmost" means the last column in the table (`self.columns.len()` - 1),
    /// not the last one currently visible.
    ///
    /// `overrides` is the `column_overrides` in effect *before* this call
    /// (typically the in-progress drag's current state, or the table's
    /// existing overrides at drag start). Any column that does not already
    /// have an override is frozen here at its *currently resolved* width
    /// before `col` and the last column are adjusted — this must happen
    /// unconditionally, not just for `Flex` columns, because leaving an
    /// unrelated `Flex` column unresolved would let pass 2's redistribution
    /// reshuffle it the moment the touched columns' weights are pulled out
    /// of `total_flex`. Freezing every column up front makes the result
    /// independent of drag history: whatever the table's current resolved
    /// widths are, that's what gets pinned, regardless of which dividers
    /// produced them.
    pub fn drag_divider(
        &self,
        overrides: &[Option<f32>],
        col: usize,
        pointer_x: f32,
        min_width: f32,
    ) -> Vec<Option<f32>> {
        let mut next: Vec<Option<f32>> = if overrides.len() == self.columns.len() {
            overrides.to_vec()
        } else {
            vec![None; self.columns.len()]
        };
        if col + 1 >= self.columns.len() {
            return next;
        }
        for (i, rc) in self.columns.iter().enumerate() {
            if next[i].is_none() {
                next[i] = Some(rc.width);
            }
        }
        let last = self.columns.len() - 1;
        let min_width = min_width.max(0.0);
        // Pure function of the pointer position: `target` is where `col`
        // wants to land (floored at `min_width`, otherwise unbounded —
        // that's what lets the table overflow instead of refusing the
        // drag), and `last_width` is whatever's left of the pair after
        // that, floored at `min_width` so the last column stops shrinking
        // rather than going negative. No accumulated transfer, so this is
        // exactly reversible by construction (see doc comment above).
        let pair = self.columns[col].width + self.columns[last].width;
        let col_x = self.columns[col].x;
        let target = (self.content_x(pointer_x) - col_x).max(min_width);
        let last_width = (pair - target).max(min_width);
        next[col] = Some(target);
        next[last] = Some(last_width);
        next
    }
}

impl DataTable {
    /// Whether row `idx` paints as selected: the cursor row
    /// (`selected_idx`) or a member of `selected_indices`.
    pub fn is_row_selected(&self, idx: usize) -> bool {
        self.selected_idx == Some(idx) || self.selected_indices.contains(&idx)
    }

    /// [`Self::cell_padding_x`], clamped to `0.0` — the inset every
    /// column's content shrinks by on both sides, on every backend.
    pub(crate) fn padding_x(&self) -> f32 {
        self.cell_padding_x.unwrap_or(0.0).max(0.0)
    }

    /// [`Self::padding_x`] rounded to the nearest whole terminal cell —
    /// the unit [`crate::primitives::data_table::paint_cells`] insets by.
    #[cfg(feature = "tui")]
    pub(crate) fn padding_cells(&self) -> u16 {
        self.padding_x().round() as u16
    }

    /// Compute layout from viewport dimensions and a column measurer.
    ///
    /// `row_height` is the backend's row height (1.0 for TUI, line_height
    /// for GTK). `header_height` is typically `row_height` or
    /// `row_height * 1.2`.
    ///
    /// The measurer receives each `Column` and returns a `ColumnMeasure`
    /// with the content width. Used for `ColumnWidth::Content` columns —
    /// which also measure their own cells this way, each cell's text
    /// stood in as a `Column::title` — and for `ColumnWidth::FixedCells`
    /// on a pixel backend (to measure an average glyph width) — `Fixed`,
    /// `FixedPx` and `Flex` columns ignore the measure, and `FixedCells`
    /// ignores it too on a cell-grid backend.
    pub fn layout<F>(
        &self,
        viewport_width: f32,
        viewport_height: f32,
        row_height: f32,
        header_height: f32,
        scrollbar_width: f32,
        measure: F,
    ) -> DataTableLayout
    where
        F: Fn(&Column) -> ColumnMeasure,
    {
        // Border insets: 1 unit on every edge when `self.bordered` is
        // set, reserving room for a decorative frame (e.g. a focus ring)
        // so it never overwrites the header, a row, or the footer —
        // mirrors `TreeView::layout_with_scroll_px`'s `style.bordered`
        // handling. Everything below sizes against the inset-reduced
        // interior; `inset_x`/`inset_y` on the returned layout carry the
        // margin itself for `hit_test`/`column_hit` to translate back.
        let (inset_x, inset_y) = if self.bordered {
            (1.0, 1.0)
        } else {
            (0.0, 0.0)
        };
        let inner_width = (viewport_width - 2.0 * inset_x).max(0.0);
        let inner_height = (viewport_height - 2.0 * inset_y).max(0.0);

        let sb_w = if self.show_scrollbar {
            scrollbar_width
        } else {
            0.0
        };
        let visible_col_area = (inner_width - sb_w).max(0.0);
        let layout_width = match self.min_total_width {
            Some(min) if min > visible_col_area => min,
            _ => visible_col_area,
        };
        let resolved = resolve_columns(
            &self.columns,
            &self.rows,
            layout_width,
            row_height,
            &measure,
            &self.column_overrides,
            self.padding_x(),
        );
        let content_width = resolved.last().map(|c| c.x + c.width).unwrap_or(0.0);
        let h_scrolling = content_width > visible_col_area + 0.5;
        let h_sb_h = if h_scrolling {
            if row_height > 1.5 {
                (row_height * 0.5).round()
            } else {
                row_height
            }
        } else {
            0.0
        };
        let footer_height = if self.footer.is_some() {
            row_height * 2.0
        } else {
            0.0
        };
        let body_height = (inner_height - header_height - h_sb_h - footer_height).max(0.0);
        let visible_rows = if row_height > 0.0 {
            (body_height / row_height).floor() as usize
        } else {
            0
        };
        let v_scrollbar_track = (sb_w > 0.0 && self.rows.len() > visible_rows).then(|| {
            crate::event::Rect::new(
                viewport_width - inset_x - sb_w,
                inset_y + header_height,
                sb_w,
                (inner_height - header_height - footer_height).max(0.0),
            )
        });
        DataTableLayout {
            header_height,
            row_height,
            columns: resolved,
            visible_rows,
            viewport_width,
            viewport_height,
            scrollbar_width: sb_w,
            content_width,
            h_scrollbar_height: h_sb_h,
            footer_height,
            h_scroll: self.h_scroll,
            inset_x,
            inset_y,
            v_scrollbar_track,
            scroll_sub_px: 0.0,
        }
    }

    /// How many rows the real collection has: the window's total when
    /// [`Self::items_window`] is set, else [`Self::rows`]' length.
    pub fn row_count(&self) -> usize {
        match self.items_window {
            Some(w) => w.row_count(self.rows.len()),
            None => self.rows.len(),
        }
    }

    /// [`Self::selection_mode`] as input applies it: `Single` over a
    /// windowed table, whose selection set could span the whole
    /// (unbounded) collection.
    pub fn live_selection_mode(&self) -> SelectionMode {
        match self.items_window {
            Some(_) => SelectionMode::Single,
            None => self.selection_mode,
        }
    }

    /// Resolve `scroll_offset` against an optional pixel-precise
    /// [`DataTablePaintState::scroll_px`] into the whole starting row
    /// index a caller slices `self.rows[..]` from and passes to
    /// [`DataTableLayout::hit_test`] — `scroll_px` wins when `Some` and
    /// usable. `row_height` is [`DataTableLayout::row_height`] from the
    /// same `layout()` call.
    ///
    /// See [`crate::primitives::scrollbar::resolve_scroll_px`] for the
    /// underlying arithmetic and [`Self::scroll_sub_row_px`] for the
    /// paired sub-row remainder a GUI painter uses to clip the first
    /// visible row. `scroll_px: None` resolves to exactly the
    /// pre-existing whole-row behaviour of reading `self.scroll_offset`
    /// directly.
    pub fn effective_scroll_offset(&self, row_height: f32, scroll_px: Option<f32>) -> usize {
        match scroll_px {
            // `scroll_px: None` reads `self.scroll_offset` raw, unclamped
            // — bit-for-bit the pre-existing behaviour a stale
            // out-of-range offset relied on (an empty visible window
            // rather than snapping to the last row). Only the `Some`
            // path goes through `resolve_scroll_px`'s clamp, since
            // that's the new behaviour this type introduces.
            None => self.scroll_offset,
            Some(_) => {
                crate::primitives::scrollbar::resolve_scroll_px(
                    self.scroll_offset,
                    scroll_px,
                    self.rows.len(),
                    row_height,
                )
                .0
            }
        }
    }

    /// Sub-row pixel remainder paired with [`Self::effective_scroll_offset`]
    /// — `0.0` whenever `scroll_px` is `None`, so a TUI rasteriser that
    /// never reads this gets exactly the pre-existing whole-row
    /// behaviour.
    pub fn scroll_sub_row_px(&self, row_height: f32, scroll_px: Option<f32>) -> f32 {
        match scroll_px {
            None => 0.0,
            Some(_) => {
                crate::primitives::scrollbar::resolve_scroll_px(
                    self.scroll_offset,
                    scroll_px,
                    self.rows.len(),
                    row_height,
                )
                .1
            }
        }
    }
}

/// Per-frame paint-time state for a `DataTable` — hovered row tracking
/// plus a pixel-precise scroll position, neither of which lives on the
/// declarative [`DataTable`] descriptor itself (see
/// [`crate::primitives::list::ListPaintState`]'s doc for why — the same
/// rule applies here). Field-identical to
/// [`crate::primitives::list::ListPaintState`] and
/// [`crate::primitives::tree::TreePaintState`] (`DataTable` just never
/// reads `pressed_idx`), so all three are aliases of the shared
/// [`crate::primitives::row_stack::RowPaintState`] — see that type's doc
/// for the full rationale and the `scroll_px` resolution rule, and
/// [`DataTable::effective_scroll_offset`] / [`DataTable::scroll_sub_row_px`]
/// for how `scroll_px: Some(_)` resolves into a row index plus a sub-row
/// remainder.
pub type DataTablePaintState = crate::primitives::row_stack::RowPaintState;

/// Cap on how many of a table's rows [`resolve_columns`] measures per
/// [`ColumnWidth::Content`] column — see that function's `rows` doc for the
/// cost rationale.
const CONTENT_MEASURE_SAMPLE_ROWS: usize = 200;

/// Resolve column widths from definitions + viewport width.
/// Shared logic that TreeTable will also use.
///
/// `row_height` is the same backend-native row height [`DataTable::layout`]
/// takes — `> 1.5` on a pixel backend (GTK/macOS/Win), `<= 1.5` on a
/// cell-grid one (TUI; architecturally always exactly `1.0`), matching the
/// threshold [`DataTable::layout`] already uses to pick `h_sb_h`'s unit.
/// Used only to resolve [`ColumnWidth::FixedCells`]/[`ColumnWidth::FixedPx`]
/// into the *other* backend family's native unit.
///
/// `padding_x` is [`DataTable::padding_x`] — added to a [`ColumnWidth::Content`]
/// column's clamped measurement (`2.0 * padding_x`, both sides) so a table
/// that starts setting [`DataTable::cell_padding_x`] doesn't regress an
/// auto-sized column straight into ellipsis; every other strategy is a
/// caller-declared width padding simply insets into at paint time, with no
/// compensation here.
///
/// `rows` is the table's own [`DataTable::rows`] — for a
/// [`ColumnWidth::Content`] column, its cells are measured through `measure`
/// alongside the header, so the column sizes to whichever is widest (see
/// the `Content` arm below). For a windowed table, [`DataTable::layout`]
/// already passes the materialised viewport band, not the whole unbounded
/// collection, so this naturally re-measures "the rows currently held" on
/// every layout and the resolved width can grow or shrink as the window's
/// rows change.
fn resolve_columns<F>(
    columns: &[Column],
    rows: &[DataRow],
    viewport_width: f32,
    row_height: f32,
    measure: &F,
    overrides: &[Option<f32>],
    padding_x: f32,
) -> Vec<ResolvedColumn>
where
    F: Fn(&Column) -> ColumnMeasure,
{
    if columns.is_empty() {
        return Vec::new();
    }

    let is_cell_grid = row_height <= 1.5;
    // Lazily measured average glyph width, in native (pixel) units, for a
    // `FixedCells` column on a pixel backend — computed at most once per
    // call by measuring `pixel::TAB_CELL_WIDTH_SAMPLE` (the same sample
    // string `pixel_tab_bar_layout` already measures for an analogous
    // "average glyph advance" estimate) through the caller's own `measure`
    // closure, so it uses whatever real font metrics that backend has
    // rather than a nominal constant. `None` until first needed so a table
    // with no `FixedCells` column never pays for the extra `measure` call.
    let mut avg_char_width_px: Option<f32> = None;

    let mut widths: Vec<f32> = Vec::with_capacity(columns.len());
    let mut remaining = viewport_width;
    let mut total_flex = 0.0_f32;

    // Pass 1: resolve Native/FixedCells/FixedPx and Content columns,
    // accumulate flex weight. Column overrides replace the original
    // strategy with a literal native-unit width.
    //
    // Overrides are honored at face value — NOT clamped to `remaining`.
    // Native/FixedCells/FixedPx/Content columns are still clamped: they
    // come from the table's own declared shape, which is expected to fit
    // the budget it was resolved against. An override, by contrast, is a deliberate
    // divider-drag request that may legitimately ask for more than
    // `viewport_width` has to give — that's exactly how the "rightmost
    // column absorbs the slack, then the table overflows and h-scrolls"
    // behaviour falls out: once every column's override sum exceeds
    // `viewport_width`, `remaining` goes negative (harmless — it only gates
    // pass 2's flex distribution below) and the resolved `x + width` of the
    // last column comes out bigger than `viewport_width`, which
    // `DataTable::layout` already reads as `content_width` and compares
    // against `visible_col_area` to flip `h_scrolling`. Clamping here would
    // silently truncate that overflow away instead of letting it scroll.
    for (i, col) in columns.iter().enumerate() {
        if let Some(Some(ow)) = overrides.get(i) {
            let w = ow.max(0.0);
            widths.push(w);
            remaining -= w;
            continue;
        }
        match col.width {
            ColumnWidth::Native(w) => {
                let w = w.min(remaining).max(0.0);
                widths.push(w);
                remaining -= w;
            }
            ColumnWidth::FixedCells(n) => {
                let w = if is_cell_grid {
                    n
                } else {
                    let cw = *avg_char_width_px.get_or_insert_with(|| {
                        let sample = Column {
                            title: layout_metrics::pixel::TAB_CELL_WIDTH_SAMPLE.to_string(),
                            detail: None,
                            width: ColumnWidth::default(),
                            align: ColumnAlign::default(),
                        };
                        let measured = measure(&sample).content_width;
                        let len = layout_metrics::pixel::TAB_CELL_WIDTH_SAMPLE
                            .chars()
                            .count()
                            .max(1) as f32;
                        (measured / len).max(0.0)
                    });
                    n * cw
                };
                let w = w.min(remaining).max(0.0);
                widths.push(w);
                remaining -= w;
            }
            ColumnWidth::FixedPx(n) => {
                let w = if is_cell_grid {
                    n / layout_metrics::pixel::NOMINAL_CELL_PX_WIDTH
                } else {
                    n
                };
                let w = w.min(remaining).max(0.0);
                widths.push(w);
                remaining -= w;
            }
            ColumnWidth::Content { min, max } => {
                let mut content_width = measure(col).content_width;
                // Measure this column's own cells too, through the same
                // `measure` closure the header used above — each cell's
                // concatenated span text stands in for a `Column::title`
                // (the same stand-in `FixedCells`' average-glyph probe
                // uses below), so a pixel backend measures real glyph
                // widths and a cell-grid one counts display cells exactly
                // as it would for a header title. Capped to the first
                // `CONTENT_MEASURE_SAMPLE_ROWS` rows: an unwindowed table
                // can hold thousands of rows, and measuring every cell of
                // every column on every layout would make layout cost
                // scale with row count instead of column count. A
                // windowed table's `rows` is already just the
                // materialised viewport band (see
                // `DataTable::windowed_layout`), so the cap is rarely the
                // limiting factor there — the whole visible band is
                // measured, and it is re-measured, so the resolved width
                // tracks whatever band is currently loaded.
                for row in rows.iter().take(CONTENT_MEASURE_SAMPLE_ROWS) {
                    let Some(cell) = row.cells.get(i).filter(|c| !c.spans.is_empty()) else {
                        continue;
                    };
                    let text: String = cell.spans.iter().map(|s| s.text.as_str()).collect();
                    let sample = Column {
                        title: text,
                        detail: None,
                        width: ColumnWidth::default(),
                        align: ColumnAlign::default(),
                    };
                    content_width = content_width.max(measure(&sample).content_width);
                }
                let w = (content_width + 2.0 * padding_x)
                    .clamp(min, max)
                    .min(remaining)
                    .max(0.0);
                widths.push(w);
                remaining -= w;
            }
            ColumnWidth::Flex(weight) => {
                widths.push(0.0); // placeholder
                total_flex += weight.max(0.0);
            }
        }
    }

    // Pass 2: distribute remaining space among Flex columns.
    //
    // Must skip any column with an active override: pass 1 already resolved
    // that column's width from the override and folded its contribution
    // *out* of `total_flex` (the `continue` above skips the `Flex` arm for
    // overridden columns). But `col.width` here is still the column's
    // *original* declared strategy — overriding a column never rewrites it,
    // only layers a width on top — so a dragged column whose original
    // strategy is `Flex` matches this `if let` too. Without this guard its
    // pass-1 width gets clobbered by a flex share computed from a
    // `total_flex` that already excludes its own weight, which can land
    // smaller than its *original* pre-drag width — the column visibly
    // *shrinks* while being dragged wider. This occurs whenever the divider
    // before a Flex-declared column is dragged wider, but a trailing pair
    // of Flex text columns (the common server-data-driven layout) puts it
    // right where the last divider lives.
    if total_flex > 0.0 && remaining > 0.0 {
        for (i, col) in columns.iter().enumerate() {
            if matches!(overrides.get(i), Some(Some(_))) {
                continue;
            }
            if let ColumnWidth::Flex(weight) = col.width {
                widths[i] = (weight.max(0.0) / total_flex) * remaining;
            }
        }
    }

    // Pass 3: compute x positions.
    let mut x = 0.0_f32;
    let mut resolved: Vec<ResolvedColumn> = widths
        .iter()
        .map(|&w| {
            let rc = ResolvedColumn { x, width: w };
            x += w;
            rc
        })
        .collect();

    // Pass 4: fill any leftover space into the last column. Pass 2 is gated
    // on `total_flex > 0.0`: once every `Flex` column has an active override,
    // `total_flex` is `0` (pass 1's `continue` for overridden columns never
    // contributes to it), so pass 2 is skipped entirely and whatever space
    // `remaining` still held goes unclaimed — the resolved widths sum to
    // less than `viewport_width` and the table visibly stops filling its
    // area. One-directional (only ever *grows* the last column to reach
    // `viewport_width`, never shrinks it): when columns legitimately exceed
    // the viewport (e.g. `min_total_width`, or an overridden column whose
    // requested width pass 1 above now honors uncapped), `x + width` here is
    // already `>= viewport_width` and this is a no-op, so h-scroll is
    // untouched.
    if let Some(last) = resolved.last_mut() {
        let shortfall = viewport_width - (last.x + last.width);
        if shortfall > 0.0 {
            last.width += shortfall;
        }
    }

    resolved
}

/// Cell-grid rasteriser behind [`DataTable`]'s `Primitive::paint_cells`
/// and its cell-grid layout, shared with a `TreeTable`'s body rows.
#[cfg(feature = "tui")]
pub(crate) mod paint_cells;

// The pixel painter every pixel backend reaches through `Primitive::paint`,
// painting a cell's spans with a per-span `surface_draw_text_run` loop.
// [`crate::primitives::tree_table::native_surface_paint`] builds on
// [`paint_with_layout`]/[`paint_row`]/[`paint_cell`] for `TreeTable` too.
// The contract every backend reaching this module holds to for a plain
// `DataTable`:
//
// * Selection/hover row tints alpha-blend via `surface_fill_rect_alpha`, so
//   they composite over whatever is already painted underneath.
// * Both scrollbars paint via `scrollbar::native_surface_paint::paint` — a
//   translucent, hover/drag-aware track and thumb — and the vertical track is
//   `rect.height - header_height - footer_height` whether or not the
//   horizontal bar is showing.
// * Header and footer separators sit at `sep_x - 0.5` (half-pixel antialiasing
//   inset); footer text paints flush with the top of its band, in each span's
//   own `fg` (else `theme.foreground`), bold via `surface_draw_text_run_styled`
//   — honoured by `D2dSurface`, dropped by `CgSurface`. Body cells never bold.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[allow(dead_code)]
pub(crate) mod native_surface_paint {
    use super::{
        CellEditState, ColumnAlign, DataRow, DataTable, DataTableGlyphs, DataTableLayout,
        DataTablePaintState, ResolvedColumn, SortDirection,
    };
    use crate::event::Rect;
    use crate::paint_surface::PaintSurface;
    use crate::primitives::layout_metrics::{pixel_data_table_layout, TextMeasure};
    use crate::primitives::row_stack::stack_rows_from;
    use crate::primitives::scrollbar::Scrollbar;
    use crate::style::Style;
    use crate::theme::Theme;
    use crate::types::{Decoration, StyledText};

    /// Hover tint alpha for a non-selected hovered row — `gtk::data_table`'s own.
    const HOVER_ALPHA: f32 = 0.5;

    /// Adapts a live `&dyn PaintSurface`'s plain (non-bold) text
    /// measurement into the [`TextMeasure`] `pixel_data_table_layout`
    /// needs for `ColumnWidth::Content` sizing — the same plain-metric
    /// shape `mac_data_table_layout`/`win_data_table_layout` pass
    /// (`&CTFont` / `&DWrite`). Only the paint-time header/footer
    /// alignment measurement needs bold-aware widths; layout does not.
    pub(crate) struct SurfaceTextMeasure<'a>(pub(crate) &'a dyn PaintSurface);

    impl TextMeasure for SurfaceTextMeasure<'_> {
        fn width_of(&self, text: &str) -> f32 {
            self.0.surface_measure_text(text).0
        }
    }

    /// Fit a header's bold `title` and optional muted `detail` into
    /// `max_width`: `detail` shrinks (and, once empty, drops) before
    /// `title` ever does. Returns the (possibly truncated) title with its
    /// width, and — when something of `detail` still fits — its own
    /// (possibly truncated) text, width and the space width reserved
    /// between the two.
    #[allow(clippy::type_complexity)]
    fn fit_header_parts(
        surface: &dyn PaintSurface,
        title: &str,
        detail: Option<&str>,
        max_width: f32,
    ) -> (String, f32, Option<(String, f32)>, f32) {
        let (title_w, _) = surface.surface_measure_text_styled(title, true);
        let fit_title_only = |surface: &dyn PaintSurface| -> (String, f32) {
            if title_w <= max_width {
                (title.to_string(), title_w)
            } else {
                crate::paint_surface::fit_text_prefix(surface, title, true, max_width)
            }
        };
        let Some(detail) = detail else {
            let (t, tw) = fit_title_only(surface);
            return (t, tw, None, 0.0);
        };
        let (space_w, _) = surface.surface_measure_text_styled(" ", false);
        let (detail_w, _) = surface.surface_measure_text_styled(detail, false);
        if title_w + space_w + detail_w <= max_width {
            return (
                title.to_string(),
                title_w,
                Some((detail.to_string(), detail_w)),
                space_w,
            );
        }
        let budget = (max_width - title_w - space_w).max(0.0);
        let (d, dw) = crate::paint_surface::fit_text_prefix(surface, detail, false, budget);
        if !d.is_empty() {
            return (title.to_string(), title_w, Some((d, dw)), space_w);
        }
        let (t, tw) = fit_title_only(surface);
        (t, tw, None, 0.0)
    }

    fn align_text_x(col_x: f32, col_w: f32, text_w: f32, align: ColumnAlign) -> f32 {
        match align {
            ColumnAlign::Left => col_x,
            ColumnAlign::Center => col_x + (col_w - text_w) / 2.0,
            ColumnAlign::Right => col_x + col_w - text_w,
        }
    }

    /// Shared paint context for [`paint_header`], [`paint_row`] and the
    /// footer band: the table, its resolved layout, the theme, the style,
    /// the rect this frame paints into and its body row height. Every
    /// column position derives from these, `h_scroll` shift included.
    #[derive(Clone, Copy)]
    pub(crate) struct TablePaintCtx<'a> {
        pub table: &'a DataTable,
        pub layout: &'a DataTableLayout,
        pub theme: &'a Theme,
        pub style: &'a Style,
        pub rect: Rect,
        pub line_height: f32,
    }

    impl TablePaintCtx<'_> {
        /// `rc`'s on-screen rect at `y`, shifted left by `h_scroll`.
        fn column_rect(&self, rc: &ResolvedColumn, y: f32, height: f32) -> Rect {
            let x = self.rect.x + rc.x - self.table.h_scroll;
            Rect::new(x, y, rc.width, height)
        }

        /// [`Self::column_rect`] inset on both sides by
        /// [`DataTable::padding_x`] — the box a cell's text positions,
        /// measures and clips within. Background fills and separators use
        /// the unpadded [`Self::column_rect`] directly; only text ever
        /// reads this.
        fn content_rect(&self, rc: &ResolvedColumn, y: f32, height: f32) -> Rect {
            let cell = self.column_rect(rc, y, height);
            let pad = self.table.padding_x();
            let width = (cell.width - 2.0 * pad).max(0.0);
            Rect::new(cell.x + pad, cell.y, width, cell.height)
        }

        /// Narrows an already-resolved column rect — [`Self::column_rect`]
        /// or a `cell_hook`'s own narrower sub-rect — to exclude the 1px
        /// separator rule on the right edge of every column but the last.
        /// The rect a uniform cell-span `bg` fills: padding included,
        /// separator excluded, matching the TUI cell painter's rule.
        pub(crate) fn exclude_separator(&self, col_idx: usize, rect: Rect) -> Rect {
            let last = self.layout.columns.len().saturating_sub(1);
            if col_idx >= last {
                rect
            } else {
                Rect::new(rect.x, rect.y, (rect.width - 1.0).max(0.0), rect.height)
            }
        }

        /// A half-pixel-inset 1-unit divider rule on the right edge of
        /// every column but the last, filling `y..y + h`. `skip_empty`
        /// drops the rule for a zero-width column: body rows do, the
        /// header does not.
        fn paint_separators(&self, s: &mut dyn PaintSurface, y: f32, h: f32, skip_empty: bool) {
            let last = self.layout.columns.len().saturating_sub(1);
            for (col_idx, rc) in self.layout.columns.iter().enumerate() {
                if col_idx >= last || (skip_empty && rc.width <= 0.0) {
                    continue;
                }
                let col = self.column_rect(rc, y, h);
                let rule = Rect::new(col.x + col.width - 0.5, y, 1.0, h);
                s.surface_fill_rect(rule, self.theme.separator);
            }
        }
    }

    /// Header row: background fill, title + sort glyph per column, then
    /// the column-divider separators.
    pub(crate) fn paint_header(
        surface: &mut dyn PaintSurface,
        ctx: &TablePaintCtx<'_>,
        glyphs: Option<&DataTableGlyphs>,
        nerd_fonts_enabled: bool,
    ) {
        let (table, theme, style, rect) = (ctx.table, ctx.theme, ctx.style, ctx.rect);
        let header_height = ctx.layout.header_height;
        surface.surface_fill_rect(
            Rect::new(rect.x, rect.y, rect.width, header_height),
            theme.tab_bar_bg,
        );

        // The app-supplied override for `dir`, else the codicon default.
        let sort_glyph = |dir: &SortDirection| -> String {
            let (override_icon, default) = match dir {
                SortDirection::Ascending => (
                    glyphs.and_then(DataTableGlyphs::sort_ascending_glyph),
                    crate::codicon::SORT_ASCENDING,
                ),
                SortDirection::Descending => (
                    glyphs.and_then(DataTableGlyphs::sort_descending_glyph),
                    crate::codicon::SORT_DESCENDING,
                ),
            };
            override_icon
                .map(|icon| icon.resolve(nerd_fonts_enabled).to_string())
                .unwrap_or_else(|| default.to_string())
        };

        for (col_idx, rc) in ctx.layout.columns.iter().enumerate() {
            let Some(col) = table.columns.get(col_idx) else {
                break;
            };
            if rc.width <= 0.0 {
                continue;
            }
            // `style.text_transform` applied to the already-resolved
            // title, before the sort glyph (not app text) is appended —
            // the same already-resolved-text transform `Button`'s paint
            // applies to its own label.
            let title = style.text_transform.apply(&col.title);
            let title = match &table.sort {
                Some((si, dir)) if *si == col_idx => {
                    format!("{} {}", title, sort_glyph(dir))
                }
                _ => title.into_owned(),
            };
            let cell = ctx.content_rect(rc, rect.y, header_height);

            surface.surface_push_clip(cell);
            // An overflowing column header is ellipsis-truncated via the
            // shared `fit_text_prefix` rather than clipped mid-glyph;
            // `detail` is truncated (and, once empty, dropped) before
            // `title` ever is.
            let detail = col.detail.as_deref().map(|d| style.text_transform.apply(d));
            let (title, tw, detail, space_w) =
                fit_header_parts(surface, &title, detail.as_deref(), cell.width);
            let total_w = tw + detail.as_ref().map_or(0.0, |(_, dw)| space_w + dw);
            let (_, th) = surface.surface_measure_text_styled(&title, true);
            let text_x = align_text_x(cell.x, cell.width, total_w, col.align);
            // Centred within `header_height`, which on a pixel backend is
            // sized off `Style::row_height` and so can be much taller
            // than the title's own measured height.
            let text_y = rect.y + (header_height - th).max(0.0) / 2.0;
            surface.surface_draw_text_run_styled(
                Rect::new(text_x, text_y, tw.max(1.0), th.max(1.0)),
                &title,
                theme.foreground,
                true,
                false,
                false,
                1.0,
            );
            if let Some((detail, dw)) = detail {
                let detail_x = text_x + tw + space_w;
                surface.surface_draw_text_run(
                    Rect::new(detail_x, text_y, dw.max(1.0), th.max(1.0)),
                    &detail,
                    theme.muted_fg,
                );
            }
            surface.surface_pop_clip();
        }

        ctx.paint_separators(surface, rect.y, header_height, false);
    }

    /// Default body-cell text painter — ellipsis-truncated, muted or
    /// per-span coloured — [`paint_row`]'s `cell_hook` stands in for.
    /// Clips to `cell_rect`, so an overflowing cell never bleeds into
    /// its neighbour.
    ///
    /// `fill_rect` is the cell's whole unclipped rect (padding included,
    /// separator excluded) a uniform span `bg` fills before any text
    /// paints over it. A `highlighted` (selected or hovered) row keeps
    /// its own row `bg` instead — the same precedence the TUI cell
    /// painter applies.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_cell(
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        cell: Option<&StyledText>,
        fill_rect: Rect,
        cell_rect: Rect,
        align: ColumnAlign,
        is_muted: bool,
        highlighted: bool,
    ) {
        let Some(styled) = cell.filter(|c| !c.spans.is_empty()) else {
            return;
        };
        if cell_rect.width <= 0.0 {
            return;
        }
        // `style.text_transform` mapped over each span's own text before
        // any measuring/painting below ever sees it — the same per-span
        // mapping `TreeView`'s row-text painter applies, since a cell is
        // a `StyledText` rather than a plain `String`.
        let styled = style.text_transform.apply_to_styled_text(styled);
        let styled = &*styled;

        // A cell whose spans all share one `bg` tints its whole rect;
        // mixed `bg`s tint only their own glyphs below.
        let uniform_bg = (!highlighted)
            .then(|| styled.spans.first().and_then(|s| s.bg))
            .flatten()
            .filter(|bg| styled.spans.iter().all(|s| s.bg == Some(*bg)));
        if let Some(bg) = uniform_bg {
            surface.surface_fill_rect(fill_rect, bg);
        }

        let (col_x, col_w) = (cell_rect.x, cell_rect.width);
        surface.surface_push_clip(cell_rect);

        let full_text: String = styled.spans.iter().map(|s| s.text.as_str()).collect();
        let (raw_tw, th) = surface.surface_measure_text(&full_text);
        // An over-long cell is ellipsis-truncated to its own column width
        // via the shared `fit_text_prefix` rather than clipped mid-glyph,
        // always left-aligned from `col_x`: an overflowing cell has no
        // good right/centre anchor for its ellipsis.
        let needs_ellipsis = raw_tw > col_w;
        let text_x = if needs_ellipsis {
            col_x
        } else {
            align_text_x(col_x, col_w, raw_tw, align)
        };
        let text_y = cell_rect.y + (cell_rect.height - th) / 2.0;
        let budget = if needs_ellipsis { col_w } else { raw_tw };

        if is_muted {
            let (paint_text, paint_w) = if needs_ellipsis {
                crate::paint_surface::fit_text_prefix(surface, &full_text, false, col_w)
            } else {
                (full_text, raw_tw)
            };
            surface.surface_draw_text_run(
                Rect::new(text_x, text_y, paint_w.max(1.0), th.max(1.0)),
                &paint_text,
                theme.muted_fg,
            );
        } else {
            let mut run_x = text_x;
            let mut remaining = budget;
            for span in &styled.spans {
                if remaining <= 0.0 {
                    break;
                }
                let (sw, sh) = surface.surface_measure_text(&span.text);
                let span_fg = span.fg.unwrap_or(theme.foreground);
                let (paint_text, paint_w, truncated) = if sw <= remaining {
                    (span.text.clone(), sw, false)
                } else {
                    let (t, w) = crate::paint_surface::fit_text_prefix(
                        surface, &span.text, false, remaining,
                    );
                    (t, w, true)
                };
                if paint_w <= 0.0 {
                    break;
                }
                // A mixed cell (no single `bg` shared by every span,
                // handled above) still tints each span's own run.
                if let Some(bg) = span.bg.filter(|_| !highlighted && uniform_bg.is_none()) {
                    surface.surface_fill_rect(
                        Rect::new(run_x, cell_rect.y, paint_w.max(1.0), cell_rect.height),
                        bg,
                    );
                }
                surface.surface_draw_text_run(
                    Rect::new(run_x, text_y, paint_w.max(1.0), sh.max(1.0)),
                    &paint_text,
                    span_fg,
                );
                run_x += paint_w;
                remaining -= paint_w;
                if truncated {
                    break;
                }
            }
        }
        surface.surface_pop_clip();
    }

    /// Given a column index + cell rect, paint it and return `true`, or
    /// decline (`false`) to fall through to [`paint_cell`]. `TreeTable`
    /// uses this to paint column 0 while every other column renders as
    /// [`paint_cell`] always has.
    ///
    /// The rect spans the column's full width, unclipped — it can reach
    /// past the table's own `rect` when `h_scroll` is non-zero — and no
    /// clip is pushed around the hook, so a hook needing one must push
    /// its own. The default [`paint_cell`] does.
    pub(crate) type CellPaintHook<'a> = dyn FnMut(&mut dyn PaintSurface, usize, Rect) -> bool + 'a;

    /// Body row: zebra stripe, selection/hover tint, every column's cell
    /// (via `cell_hook` when present, else [`paint_cell`]), separators.
    pub(crate) fn paint_row(
        surface: &mut dyn PaintSurface,
        ctx: &TablePaintCtx<'_>,
        row_y: f32,
        abs_idx: usize,
        hovered_idx: Option<usize>,
        striped: bool,
        mut cell_hook: Option<&mut CellPaintHook<'_>>,
    ) {
        let (table, theme, rect) = (ctx.table, ctx.theme, ctx.rect);
        let line_height = ctx.line_height;
        let band = Rect::new(rect.x, row_y, rect.width, line_height);
        let row = &table.rows[abs_idx];
        let is_selected = table.is_row_selected(abs_idx);
        let is_hovered = hovered_idx == Some(abs_idx) && !is_selected;

        // Zebra stripe: a solid fill painted first, so the selection and
        // hover tints below (both alpha blends) composite on top of it
        // rather than replace it. Striped on the absolute row index, not
        // the on-screen position, so a row keeps its stripe as the table
        // scrolls — the convention Finder/Explorer use.
        if striped && abs_idx % 2 == 1 {
            surface.surface_fill_rect(band, theme.row_alt_bg(theme.background));
        }
        if is_selected {
            surface.surface_fill_rect_alpha(band, theme.selection_bg, theme.selection_alpha);
        } else if is_hovered {
            surface.surface_fill_rect_alpha(band, theme.tab_bar_bg, HOVER_ALPHA);
        }

        let is_muted = row.decoration == Decoration::Muted;

        for (col_idx, rc) in ctx.layout.columns.iter().enumerate() {
            if rc.width <= 0.0 {
                continue;
            }
            let cell_rect = ctx.column_rect(rc, row_y, line_height);
            if let Some(hook) = cell_hook.as_mut() {
                if hook(surface, col_idx, cell_rect) {
                    continue;
                }
            }
            let align = table
                .columns
                .get(col_idx)
                .map(|c| c.align)
                .unwrap_or(ColumnAlign::Left);
            paint_cell(
                surface,
                theme,
                ctx.style,
                row.cells.get(col_idx),
                ctx.exclude_separator(col_idx, cell_rect),
                ctx.content_rect(rc, row_y, line_height),
                align,
                is_muted,
                is_selected || is_hovered,
            );
        }

        ctx.paint_separators(surface, row_y, line_height, true);
    }

    /// Pinned footer band: its top rule, background fill, then every
    /// column's bold summary cell.
    ///
    /// Content sits on the band's bottom-most row. The band reserves two
    /// rows via `footer_height == row_height * 2.0` (see
    /// `DataTable::layout`), so no body row ever paints over it.
    fn paint_footer(surface: &mut dyn PaintSurface, ctx: &TablePaintCtx<'_>, footer: &DataRow) {
        let (table, theme, rect) = (ctx.table, ctx.theme, ctx.rect);
        let (line_height, footer_h) = (ctx.line_height, ctx.layout.footer_height);
        let band_top = rect.y + rect.height - footer_h;
        let footer_y = rect.y + rect.height - line_height;

        surface.surface_fill_rect(
            Rect::new(rect.x, band_top - 0.5, rect.width, 1.0),
            theme.separator,
        );
        surface.surface_fill_rect(
            Rect::new(rect.x, band_top, rect.width, footer_h),
            theme.tab_bar_bg,
        );

        for (col_idx, rc) in ctx.layout.columns.iter().enumerate() {
            let Some(styled) = footer.cells.get(col_idx).filter(|c| !c.spans.is_empty()) else {
                continue;
            };
            if rc.width <= 0.0 {
                continue;
            }
            let cell = ctx.content_rect(rc, footer_y, line_height);
            surface.surface_push_clip(cell);

            let full_text: String = styled.spans.iter().map(|s| s.text.as_str()).collect();
            let (tw, _th) = surface.surface_measure_text_styled(&full_text, true);
            let align = table
                .columns
                .get(col_idx)
                .map(|c| c.align)
                .unwrap_or(ColumnAlign::Left);
            let mut run_x = align_text_x(cell.x, cell.width, tw, align);
            for span in &styled.spans {
                let (sw, sh) = surface.surface_measure_text_styled(&span.text, true);
                surface.surface_draw_text_run_styled(
                    Rect::new(run_x, footer_y, sw.max(1.0), sh.max(1.0)),
                    &span.text,
                    span.fg.unwrap_or(theme.foreground),
                    true,
                    false,
                    false,
                    1.0,
                );
                run_x += sw;
            }
            surface.surface_pop_clip();
        }
    }

    /// Paint a [`DataTable`] into `rect` on `surface` and return the
    /// resolved [`DataTableLayout`] — the one entry point every
    /// `PaintSurface`-backed backend's `Primitive::paint` goes through. A
    /// non-positive `rect.width`/`rect.height` short-circuits to the
    /// no-paint layout without touching `surface` at all.
    ///
    /// `glyphs` optionally overrides the sort-direction glyphs, with
    /// `nerd_fonts_enabled` (see [`crate::Backend::nerd_fonts_enabled`])
    /// picking each override [`Icon`]'s `glyph` vs. `fallback` form;
    /// `None` renders the codicon defaults.
    ///
    /// `state.scroll_px: Some(_)` is a pixel-precise scroll position
    /// resolved via [`DataTable::effective_scroll_offset`] /
    /// [`DataTable::scroll_sub_row_px`], tracked by both the body rows
    /// (shifted up by the sub-row remainder, clipped to the band below
    /// the fixed header) and the scrollbar thumb; `None` paints from
    /// [`DataTable::scroll_offset`]'s whole-row value alone.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_with_state(
        table: &DataTable,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        rect: Rect,
        line_height: f32,
        state: &DataTablePaintState,
        glyphs: Option<&DataTableGlyphs>,
        nerd_fonts_enabled: bool,
    ) -> DataTableLayout {
        let line_height = table.effective_row_height(line_height);
        let layout = {
            let measure = SurfaceTextMeasure(&*surface);
            pixel_data_table_layout(table, rect.width, rect.height, line_height, &measure)
        };
        paint_with_layout(
            table,
            surface,
            theme,
            style,
            rect,
            line_height,
            state,
            glyphs,
            nerd_fonts_enabled,
            layout,
            |surface, ctx, row_y, idx, hovered, striped| {
                paint_row(surface, ctx, row_y, idx, hovered, striped, None)
            },
        )
    }

    /// Paint `table` at an already-resolved `layout` with the default
    /// body row — [`paint_with_state`] minus its own layout pass, for a
    /// caller (the widget's `Primitive::paint`) that hit-tests against the
    /// same `layout` it paints.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_laid_out(
        table: &DataTable,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        rect: Rect,
        line_height: f32,
        state: &DataTablePaintState,
        nerd_fonts_enabled: bool,
        layout: DataTableLayout,
    ) -> DataTableLayout {
        let line_height = table.effective_row_height(line_height);
        paint_with_layout(
            table,
            surface,
            theme,
            style,
            rect,
            line_height,
            state,
            None,
            nerd_fonts_enabled,
            layout,
            |surface, ctx, row_y, idx, hovered, striped| {
                paint_row(surface, ctx, row_y, idx, hovered, striped, None)
            },
        )
    }

    /// [`paint_laid_out`], with `editing`'s `(row, col)` cell painting its
    /// edit buffer and caret — through
    /// [`crate::primitives::cell_grid::native_surface_paint::paint_edit_cell`],
    /// the same pixel overlay [`crate::CellGrid::editing`] paints over its
    /// own cursor cell — in place of its plain text. Every other row and
    /// column paints exactly as [`paint_laid_out`] would. The TUI twin of
    /// this is [`super::paint_cells::draw_data_table_inner_editing`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_laid_out_editing(
        table: &DataTable,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        rect: Rect,
        line_height: f32,
        state: &DataTablePaintState,
        nerd_fonts_enabled: bool,
        layout: DataTableLayout,
        editing: (usize, usize, &CellEditState),
    ) -> DataTableLayout {
        let (edit_row, edit_col, edit) = editing;
        let line_height = table.effective_row_height(line_height);
        paint_with_layout(
            table,
            surface,
            theme,
            style,
            rect,
            line_height,
            state,
            None,
            nerd_fonts_enabled,
            layout,
            |surface, ctx, row_y, idx, hovered, striped| {
                if idx != edit_row {
                    paint_row(surface, ctx, row_y, idx, hovered, striped, None);
                    return;
                }
                let mut hook =
                    |surface: &mut dyn PaintSurface, col_idx: usize, _rect: Rect| -> bool {
                        if col_idx != edit_col {
                            return false;
                        }
                        let Some(rc) = ctx.layout.columns.get(col_idx) else {
                            return false;
                        };
                        let content_rect = ctx.content_rect(rc, row_y, ctx.line_height);
                        crate::primitives::cell_grid::native_surface_paint::paint_edit_cell(
                            surface,
                            content_rect,
                            &edit.text,
                            edit.placeholder.as_deref().unwrap_or(""),
                            edit.cursor,
                            edit.selection_anchor,
                            theme.foreground,
                            theme.muted_fg,
                            theme.selection_bg,
                            theme.accent_fg,
                        );
                        true
                    };
                paint_row(surface, ctx, row_y, idx, hovered, striped, Some(&mut hook));
            },
        )
    }

    /// [`paint_with_state`]'s header/body/scrollbar/footer skeleton,
    /// generalised over how a body row paints (`body_row(surface, ctx,
    /// row_y, abs_idx, hovered_idx, striped)` stands in for [`paint_row`]'s
    /// own default call) and taking `layout` already resolved rather than
    /// computing it from `table` — so [`crate::primitives::tree_table`]'s
    /// `native_surface_paint` can paint column 0 as a tree cell while
    /// reusing every other line of this function unchanged, and never
    /// resolves the layout twice when it also needs it for chevron bounds.
    /// Mirrors [`crate::tui::data_table::draw_data_table_body`]'s identical
    /// split between TUI and this pixel path.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_with_layout(
        table: &DataTable,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        rect: Rect,
        line_height: f32,
        state: &DataTablePaintState,
        glyphs: Option<&DataTableGlyphs>,
        nerd_fonts_enabled: bool,
        mut layout: DataTableLayout,
        mut body_row: impl FnMut(
            &mut dyn PaintSurface,
            &TablePaintCtx<'_>,
            f32,
            usize,
            Option<usize>,
            bool,
        ),
    ) -> DataTableLayout {
        layout.scroll_sub_px = table.scroll_sub_row_px(line_height, state.scroll_px);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return layout;
        }

        let (header_height, footer_h) = (layout.header_height, layout.footer_height);
        let ctx = TablePaintCtx {
            table,
            layout: &layout,
            theme,
            style,
            rect,
            line_height,
        };
        surface.surface_push_clip(rect);
        let glyphs = glyphs.or(table.glyphs.as_ref());
        let striped = state.striped || table.striped;

        // ── Header ───────────────────────────────────────────────────────
        paint_header(surface, &ctx, glyphs, nerd_fonts_enabled);

        // ── Body ─────────────────────────────────────────────────────────
        // `scroll_px` wins over `scroll_offset` when set (see
        // `DataTable::effective_scroll_offset`); `None` resolves `sub_px`
        // to `0.0`, collapsing the walk below back to the whole-row
        // positions. `row_stack::stack_rows_from` rather than
        // `layout_row_stack` — that function's doc carries why DataTable
        // needs the count-bounded, unclamped, unclipped walk.
        let scroll_offset = table.effective_scroll_offset(line_height, state.scroll_px);
        let sub_px = layout.scroll_sub_px;
        let body_h = (rect.height - header_height - footer_h - layout.h_scrollbar_height).max(0.0);
        let visible = (layout.visible_rows + usize::from(sub_px > 0.0))
            .min(table.rows.len().saturating_sub(scroll_offset));

        // Clip body rows to the band below the fixed header: `sub_px` can
        // shift the first row's top above `header_height`, and without
        // this clip its background would paint over the header's bottom
        // edge instead of scrolling in from underneath it. Gated on
        // `sub_px > 0.0` because every row is exactly `line_height` tall
        // and `visible` keeps the last one inside the band, so on the
        // whole-row path the clip would be a no-op.
        let body_clip = sub_px > 0.0;
        if body_clip {
            let band = Rect::new(rect.x, rect.y + header_height, rect.width, body_h);
            surface.surface_push_clip(band);
        }

        let body_y = rect.y + header_height;
        let rows = stack_rows_from(
            scroll_offset,
            sub_px,
            visible,
            rect.x,
            body_y,
            rect.width,
            |_| (line_height, ()),
        );
        for r in rows {
            body_row(surface, &ctx, r.bounds.y, r.idx, state.hovered_idx, striped);
        }

        if body_clip {
            surface.surface_pop_clip();
        }

        // ── Scrollbars ───────────────────────────────────────────────────
        if let Some(local) = layout.v_scrollbar_track {
            let track = Rect::new(
                rect.x + local.x,
                rect.y + local.y,
                local.width,
                local.height,
            );
            // `vscrollbar_thumb` re-resolves `scroll_offset`/`scroll_px`
            // itself, matching `TreeView`/`ListView`. `Scrollbar`'s own
            // ratio clamp keeps the thumb identical to using
            // `scroll_offset`/`sub_px` directly, stale offset included.
            let sb = crate::primitives::row_stack::vscrollbar_thumb(
                table.id,
                track,
                table.scroll_offset,
                state.scroll_px,
                table.rows.len(),
                line_height,
                layout.visible_rows as f32,
            );
            crate::primitives::scrollbar::native_surface_paint::paint(&sb, surface, theme);
        }
        if layout.h_scrollbar_height > 0.0 && layout.content_width > 0.0 {
            let hsb_y = rect.y + rect.height - footer_h - layout.h_scrollbar_height;
            let track_w = (rect.width - layout.scrollbar_width).max(1.0);
            let track = Rect::new(rect.x, hsb_y, track_w, layout.h_scrollbar_height);
            let sb = Scrollbar::horizontal(
                table.id,
                track,
                table.h_scroll,
                layout.content_width,
                track_w,
                line_height,
            );
            crate::primitives::scrollbar::native_surface_paint::paint(&sb, surface, theme);
        }

        // ── Footer ───────────────────────────────────────────────────────
        if let Some(footer) = table.footer.as_ref().filter(|_| footer_h > 0.0) {
            paint_footer(surface, &ctx, footer);
        }

        surface.surface_pop_clip();
        layout
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::backend::ImagePaintResult;
        use crate::primitives::data_table::{Column, ColumnWidth, DataRow};
        use crate::theme::Theme;
        use crate::types::{Color, StyledSpan, StyledText, WidgetId};
        use crate::Image;

        /// Paint state carrying only a hovered row — the whole-row
        /// scroll, unstriped default most assertions below want.
        fn hover(idx: Option<usize>) -> DataTablePaintState {
            DataTablePaintState::default().with_hovered_idx(idx)
        }

        /// Records every surface verb this primitive's paint uses —
        /// mirrors `primitives::command_line`'s identical test double, so
        /// this test runs on any host without Core Graphics/Direct2D.
        #[derive(Default)]
        struct RecordingSurface {
            fills: Vec<(Rect, Color)>,
            fills_alpha: Vec<(Rect, Color, f32)>,
            text_runs: Vec<(Rect, String, Color)>,
            styled_runs: Vec<(Rect, String, Color, bool)>,
            clip_pushes: Vec<Rect>,
            clip_pops: usize,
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
            fn surface_measure_text_styled(&self, text: &str, _bold: bool) -> (f32, f32) {
                self.surface_measure_text(text)
            }
            fn surface_fill_rect(&mut self, rect: Rect, color: Color) {
                self.fills.push((rect, color));
            }
            fn surface_fill_rounded_rect(&mut self, rect: Rect, _radius: f32, color: Color) {
                self.fills.push((rect, color));
            }
            fn surface_fill_rect_alpha(&mut self, rect: Rect, color: Color, alpha: f32) {
                self.fills_alpha.push((rect, color, alpha));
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
            #[allow(clippy::too_many_arguments)]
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
                self.styled_runs.push((rect, text.to_string(), color, bold));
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

        fn two_col_table() -> DataTable {
            DataTable {
                selection_mode: Default::default(),
                selected_indices: Vec::new(),
                id: WidgetId::new("dt"),
                columns: vec![
                    Column {
                        detail: None,
                        title: "Name".into(),
                        width: ColumnWidth::Flex(2.0),
                        align: ColumnAlign::Left,
                    },
                    Column {
                        detail: None,
                        title: "Value".into(),
                        width: ColumnWidth::Flex(1.0),
                        align: ColumnAlign::Right,
                    },
                ],
                rows: vec![
                    DataRow {
                        cells: vec![StyledText::plain("alpha"), StyledText::plain("1")],
                        decoration: Decoration::Normal,
                    },
                    DataRow {
                        cells: vec![StyledText::plain("beta"), StyledText::plain("2")],
                        decoration: Decoration::Normal,
                    },
                ],
                selected_idx: None,
                scroll_offset: 0,
                items_window: None,
                scroll_px: None,
                sort: None,
                has_focus: false,
                show_scrollbar: false,
                min_total_width: None,
                h_scroll: 0.0,
                column_overrides: Vec::new(),
                footer: None,
                bordered: false,
                striped: false,
                glyphs: None,
                row_height: None,
                cell_padding_x: None,
                editing: None,
            }
        }

        #[test]
        fn header_bg_then_body_paint_in_order() {
            let table = two_col_table();
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );

            assert_eq!(surface.fills[0].1, theme.tab_bar_bg);
            // Header text painted bold.
            assert!(surface.styled_runs.iter().any(|r| r.1 == "Name" && r.3));
            assert!(surface.styled_runs.iter().any(|r| r.1 == "Value" && r.3));
            // Body cell text via plain (non-bold) runs.
            assert!(surface.text_runs.iter().any(|r| r.1 == "alpha"));
            assert!(surface.text_runs.iter().any(|r| r.1 == "beta"));
        }

        /// `cell_padding_x` shifts both the header title's and a body
        /// cell's text-run rect right by exactly the padding amount, on
        /// the pixel paint path — the same cells `TablePaintCtx::content_rect`
        /// insets for every band.
        #[test]
        fn cell_padding_x_shifts_header_and_body_runs_right() {
            let theme = Theme::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);

            let unpadded = two_col_table();
            let mut surface = RecordingSurface::default();
            paint_with_state(
                &unpadded,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );
            let header_x = surface
                .styled_runs
                .iter()
                .find(|r| r.1 == "Name")
                .expect("unpadded header run")
                .0
                .x;
            let body_x = surface
                .text_runs
                .iter()
                .find(|r| r.1 == "alpha")
                .expect("unpadded body run")
                .0
                .x;

            let mut padded = two_col_table();
            padded.cell_padding_x = Some(5.0);
            let mut surface = RecordingSurface::default();
            paint_with_state(
                &padded,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );
            let padded_header_x = surface
                .styled_runs
                .iter()
                .find(|r| r.1 == "Name")
                .expect("padded header run")
                .0
                .x;
            let padded_body_x = surface
                .text_runs
                .iter()
                .find(|r| r.1 == "alpha")
                .expect("padded body run")
                .0
                .x;
            assert!((padded_header_x - (header_x + 5.0)).abs() < 0.01);
            assert!((padded_body_x - (body_x + 5.0)).abs() < 0.01);
        }

        /// `row_height` overrides the row/header pitch
        /// [`paint_with_state`] resolves and returns, matching
        /// [`DataTable::layout`]'s own `row_height * 1.2` header ratio.
        #[test]
        fn row_height_override_resizes_the_resolved_layout() {
            let theme = Theme::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            let mut table = two_col_table();
            table.row_height = Some(40.0);
            let mut surface = RecordingSurface::default();
            let layout = paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );
            assert_eq!(layout.row_height, 40.0);
            assert!((layout.header_height - 48.0).abs() < 0.01);
        }

        /// Cross-backend parity: the sorted column's title
        /// carries the same codicon glyph `gtk::data_table` paints, not
        /// the plain `▲`/`▼` text this shared path baked in before —
        /// macOS and Win-GUI both go through this one derivation, so a
        /// future glyph change can't drift between the three GUI
        /// backends again.
        #[test]
        fn sorted_column_title_carries_the_codicon_sort_glyph_not_a_plain_triangle() {
            let theme = Theme::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);

            let mut ascending = two_col_table();
            ascending.sort = Some((0, SortDirection::Ascending));
            let mut surface = RecordingSurface::default();
            paint_with_state(
                &ascending,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );
            let expected_asc = format!("Name {}", crate::codicon::SORT_ASCENDING);
            assert!(
                surface.styled_runs.iter().any(|r| r.1 == expected_asc),
                "expected a header run {:?}, got {:?}",
                expected_asc,
                surface.styled_runs
            );
            assert!(!surface.styled_runs.iter().any(|r| r.1.contains('\u{25B2}')));

            let mut descending = two_col_table();
            descending.sort = Some((0, SortDirection::Descending));
            let mut surface = RecordingSurface::default();
            paint_with_state(
                &descending,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );
            let expected_desc = format!("Name {}", crate::codicon::SORT_DESCENDING);
            assert!(surface.styled_runs.iter().any(|r| r.1 == expected_desc));
            assert!(!surface.styled_runs.iter().any(|r| r.1.contains('\u{25BC}')));
        }

        /// An app-supplied [`DataTableGlyphs`] override swaps the
        /// sort-direction glyphs for the app's own icons; with no
        /// override, [`paint_with_glyphs`] (what [`paint`] always calls)
        /// renders the same codicon glyphs as today's default.
        #[test]
        fn data_table_glyphs_override_swaps_sort_glyphs_default_keeps_codicon() {
            let theme = Theme::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);

            let mut ascending = two_col_table();
            ascending.sort = Some((0, SortDirection::Ascending));

            // Override: the app's own glyph replaces the codicon default.
            let glyphs = DataTableGlyphs::new().with_sort_ascending_glyph("^");
            let mut surface = RecordingSurface::default();
            paint_with_state(
                &ascending,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                Some(&glyphs),
                true,
            );
            assert!(
                surface.styled_runs.iter().any(|r| r.1 == "Name ^"),
                "expected the overridden glyph among header runs, got {:?}",
                surface.styled_runs
            );
            assert!(!surface
                .styled_runs
                .iter()
                .any(|r| r.1.contains(crate::codicon::SORT_ASCENDING)));

            // No override — byte-for-byte the same as `paint`'s default.
            let mut default_surface = RecordingSurface::default();
            paint_with_state(
                &ascending,
                &mut default_surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );
            let expected_default = format!("Name {}", crate::codicon::SORT_ASCENDING);
            assert!(default_surface
                .styled_runs
                .iter()
                .any(|r| r.1 == expected_default));
        }

        /// The selected row's background is now alpha-blended rather than
        /// fully opaque, allowing the tint to composite over what is already
        /// painted underneath.
        #[test]
        fn selected_row_uses_alpha_blended_fill_not_opaque() {
            let mut table = two_col_table();
            table.selected_idx = Some(0);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );

            assert_eq!(surface.fills_alpha.len(), 1);
            assert_eq!(surface.fills_alpha[0].1, theme.selection_bg);
            assert_eq!(surface.fills_alpha[0].2, theme.selection_alpha);
            // The selection tint must never appear as an *opaque* fill —
            // only via `surface_fill_rect_alpha` above.
            assert!(
                surface.fills.iter().all(|(_, c)| *c != theme.selection_bg),
                "selection colour must only be painted through the alpha-blended fill"
            );
        }

        #[test]
        fn hovered_non_selected_row_uses_alpha_blended_tab_bar_bg() {
            let table = two_col_table();
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(Some(1)),
                None,
                false,
            );

            assert_eq!(surface.fills_alpha.len(), 1);
            assert_eq!(surface.fills_alpha[0].1, theme.tab_bar_bg);
            assert_eq!(surface.fills_alpha[0].2, HOVER_ALPHA);
        }

        #[test]
        fn selected_row_takes_priority_over_hover() {
            let mut table = two_col_table();
            table.selected_idx = Some(0);
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            // Row 0 is both selected and hovered — selection wins, no
            // double tint.
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(Some(0)),
                None,
                false,
            );
            assert_eq!(surface.fills_alpha.len(), 1);
            assert_eq!(surface.fills_alpha[0].1, theme.selection_bg);
        }

        /// The footer now honours each span's own `fg` override, rather than
        /// painting the entire cell as one run in `theme.foreground`.
        #[test]
        fn footer_honours_per_span_fg_override() {
            let mut table = two_col_table();
            table.footer = Some(DataRow {
                cells: vec![
                    StyledText {
                        spans: vec![StyledSpan {
                            text: "Total".into(),
                            fg: Some(Color::rgb(255, 0, 0)),
                            bg: None,
                            bold: false,
                            italic: false,
                            underline: false,
                        }],
                    },
                    StyledText::plain("3"),
                ],
                decoration: Decoration::Normal,
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );

            let total_run = surface
                .styled_runs
                .iter()
                .find(|r| r.1 == "Total")
                .expect("footer 'Total' span should paint as its own styled run");
            assert_eq!(total_run.2, Color::rgb(255, 0, 0));
            assert!(total_run.3, "footer text paints bold");
        }

        #[test]
        fn muted_row_ignores_per_span_fg_and_uses_muted_fg() {
            let mut table = two_col_table();
            table.rows[0] = DataRow {
                cells: vec![
                    StyledText {
                        spans: vec![StyledSpan {
                            text: "alpha".into(),
                            fg: Some(Color::rgb(255, 0, 0)),
                            bg: None,
                            bold: false,
                            italic: false,
                            underline: false,
                        }],
                    },
                    StyledText::plain("1"),
                ],
                decoration: Decoration::Muted,
            };
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );

            let alpha_run = surface
                .text_runs
                .iter()
                .find(|r| r.1 == "alpha")
                .expect("muted row should still paint its text");
            assert_eq!(alpha_run.2, theme.muted_fg);
        }

        /// A body cell too wide for its own column is ellipsis-truncated
        /// via the shared `fit_text_prefix` rather than clipped
        /// mid-glyph.
        #[test]
        fn overlong_body_cell_ellipsizes_instead_of_clipping_mid_glyph() {
            let mut table = two_col_table();
            table.rows[0].cells[0] = StyledText::plain("x".repeat(80));
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );

            let cell_text = surface
                .text_runs
                .iter()
                .find(|r| r.1.starts_with('x'))
                .map(|r| r.1.clone())
                .expect("overlong cell text must still paint");
            assert!(
                cell_text.ends_with('…') && cell_text.len() < 80,
                "overlong body cell must end in an ellipsis, got {cell_text:?}"
            );
        }

        #[test]
        fn zero_size_rect_paints_nothing() {
            let table = two_col_table();
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                Rect::new(0.0, 0.0, 0.0, 100.0),
                16.0,
                &hover(None),
                None,
                false,
            );
            assert!(surface.fills.is_empty());
            assert!(surface.text_runs.is_empty());
            assert!(surface.styled_runs.is_empty());
            assert_eq!(surface.clip_pops, 0);
        }

        #[test]
        fn body_and_header_separators_share_the_half_pixel_inset() {
            let table = two_col_table();
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            let layout = paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );

            let expected_sep_x = layout.columns[0].x + layout.columns[0].width - 0.5;
            let sep_fills: Vec<_> = surface
                .fills
                .iter()
                .filter(|(r, c)| *c == theme.separator && (r.x - expected_sep_x).abs() < 0.01)
                .collect();
            // One in the header band, one per visible body row (2 rows).
            assert_eq!(sep_fills.len(), 3);
        }

        /// Header, footer, sort, selection, hover, and `h_scroll` all in
        /// one paint — `paint_inner`'s loop over `paint_header`/`paint_row`
        /// composes every optional feature exactly like a plainer table
        /// does one at a time in the tests above.
        #[test]
        fn header_footer_sort_selection_hover_and_h_scroll_all_paint_together() {
            let mut table = two_col_table();
            table.sort = Some((0, SortDirection::Ascending));
            table.selected_idx = Some(0);
            table.h_scroll = 5.0;
            table.footer = Some(DataRow {
                cells: vec![StyledText::plain("Total"), StyledText::plain("3")],
                decoration: Decoration::Normal,
            });
            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            // Row 1 hovered while row 0 is selected — exercises both
            // tints in the same paint.
            let layout = paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(Some(1)),
                None,
                false,
            );

            let expected_sort = format!("Name {}", crate::codicon::SORT_ASCENDING);
            assert!(surface.styled_runs.iter().any(|r| r.1 == expected_sort));

            assert_eq!(surface.fills_alpha.len(), 2);
            assert!(surface
                .fills_alpha
                .iter()
                .any(|(_, c, _)| *c == theme.selection_bg));
            assert!(surface
                .fills_alpha
                .iter()
                .any(|(_, c, _)| *c == theme.tab_bar_bg));

            assert!(surface.styled_runs.iter().any(|r| r.1 == "Total"));

            let expected_sep_x =
                layout.columns[0].x + layout.columns[0].width - layout.h_scroll - 0.5;
            assert!(surface
                .fills
                .iter()
                .any(|(r, c)| *c == theme.separator && (r.x - expected_sep_x).abs() < 0.01));
            assert_eq!(layout.h_scroll, 5.0);
        }

        /// A cell whose spans all share one `bg` fills its own column's
        /// rect (padding included, separator excluded) with that colour
        /// before any text paints over it; a mixed-`bg` cell only tints
        /// each span's own glyphs; a selected row keeps its own
        /// selection colour instead of either.
        #[test]
        fn pixel_uniform_span_bg_fills_cell_mixed_tints_glyphs_selection_wins() {
            let tint = Color::rgb(20, 180, 20);
            let span_a_bg = Color::rgb(220, 40, 40);
            let mut table = two_col_table();
            // Row 0 (selected): a uniform tint that the selection colour
            // must win over.
            for cell in &mut table.rows[0].cells {
                for span in &mut cell.spans {
                    span.bg = Some(tint);
                }
            }
            // Row 1 (unselected): column 0 mixed (only its first span
            // tinted), column 1 uniformly tinted.
            table.rows[1].cells[0] = StyledText {
                spans: vec![
                    StyledSpan {
                        bg: Some(span_a_bg),
                        ..StyledSpan::plain("ab")
                    },
                    StyledSpan::plain("cd"),
                ],
            };
            for span in &mut table.rows[1].cells[1].spans {
                span.bg = Some(tint);
            }
            table.selected_idx = Some(0);

            let theme = Theme::default();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            let layout = paint_with_state(
                &table,
                &mut surface,
                &theme,
                &Style::default(),
                rect,
                16.0,
                &hover(None),
                None,
                false,
            );

            // Row 0 is selected: the selection tint (already asserted via
            // `fills_alpha` above) wins, so no opaque `tint` fill for its
            // own cells reaches `surface.fills` at its row's y.
            let row0_y = rect.y + layout.header_height;
            assert!(
                !surface
                    .fills
                    .iter()
                    .any(|(r, c)| *c == tint && (r.y - row0_y).abs() < 0.5),
                "a selected row's cell bg must not win over the selection colour"
            );

            // Row 1, column 1 is uniformly tinted (unselected): the whole
            // column rect, minus the separator, gets the tint fill.
            let row1_y = rect.y + layout.header_height + 16.0;
            let col1_x = rect.x + layout.columns[1].x;
            assert!(
                surface.fills.iter().any(|(r, c)| *c == tint
                    && (r.y - row1_y).abs() < 0.5
                    && (r.x - col1_x).abs() < 0.5
                    && (r.width - layout.columns[1].width).abs() < 0.5),
                "row 1's uniformly tinted column must fill its own whole rect: {:?}",
                surface.fills
            );

            // Row 1, column 0 is a mixed cell: no whole-column fill, but
            // its first span still carries its own `bg` behind its own
            // run.
            assert!(
                !surface
                    .fills
                    .iter()
                    .any(|(r, c)| *c == span_a_bg && r.width > 20.0),
                "a mixed cell must not get a whole-column fill: {:?}",
                surface.fills
            );
            assert!(
                surface.fills.iter().any(|(_, c)| *c == span_a_bg),
                "the mixed cell's own-bg span must still tint its own run"
            );
        }

        /// [`paint_row`]'s `cell_hook` is tried for every column before the
        /// default [`paint_cell`] text painter: declining (`false`) for a
        /// column falls through to the default, so a consumer (e.g.
        /// `TreeTable`) can override only column 0 while every other
        /// column still renders exactly as [`paint_cell`] always has.
        #[test]
        fn paint_row_hook_paints_column_0_default_paints_the_rest() {
            let table = two_col_table();
            let theme = Theme::default();
            let surface_for_measure = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            let layout = {
                let measure = SurfaceTextMeasure(&surface_for_measure);
                pixel_data_table_layout(&table, rect.width, rect.height, 16.0, &measure)
            };

            let mut surface = RecordingSurface::default();
            let mut hook_calls: Vec<usize> = Vec::new();
            let hook_color = Color::rgb(9, 9, 9);
            let mut hook =
                |surface: &mut dyn PaintSurface, col_idx: usize, cell_rect: Rect| -> bool {
                    hook_calls.push(col_idx);
                    if col_idx == 0 {
                        surface.surface_fill_rect(cell_rect, hook_color);
                        true
                    } else {
                        false
                    }
                };
            let style = Style::default();
            let ctx = TablePaintCtx {
                table: &table,
                layout: &layout,
                theme: &theme,
                style: &style,
                rect,
                line_height: 16.0,
            };
            paint_row(
                &mut surface,
                &ctx,
                rect.y + layout.header_height,
                0,
                None,
                false,
                Some(&mut hook),
            );

            assert_eq!(hook_calls, vec![0, 1]);
            // Column 0 ("alpha") was painted by the hook's own fill, not
            // the default text painter.
            assert!(surface.fills.iter().any(|(_, c)| *c == hook_color));
            assert!(!surface.text_runs.iter().any(|r| r.1 == "alpha"));
            // Column 1 ("1") declined by the hook, so it fell through to
            // the default `paint_cell` text painter.
            assert!(surface.text_runs.iter().any(|r| r.1 == "1"));
        }
    }
}

// ── `crate::primitive::Primitive` impl ──────────────────────────────
//
// Mirrors `crate::primitives::list::ListView`'s pilot impl (see that
// type's own "Primitive pilot" section): `paint`'s pixel-backend branch
// needs `native_surface_paint`; `paint_cells` needs [`paint_cells`] and
// `ratatui` — gated to whichever of those a build actually has, same as
// those modules themselves.

/// [`crate::primitive::Primitive::Layout`] for [`DataTable`] — the
/// resolved [`DataTableLayout`] paired with the absolute area it was
/// laid out into plus the row count/scroll offset
/// [`DataTableLayout::hit_test`]'s fixed signature needs but doesn't
/// itself carry (see that method's own `scroll_offset`/`total_rows`
/// parameters).
///
/// `#[non_exhaustive]`: backend-returned, never constructed by a
/// consumer via struct literal, same convention as [`DataTableLayout`]
/// itself.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DataTablePrimitiveLayout {
    /// Absolute area [`DataTable::layout`] was (indirectly) called
    /// with — [`Self::hit_test`] subtracts this rect's origin before
    /// delegating to [`DataTableLayout::hit_test`], whose own `x`/`y`
    /// are relative to it.
    pub area: Rect,
    /// Row height resolved from the [`crate::primitive::LayoutCtx`]
    /// [`Primitive::layout`](crate::primitive::Primitive::layout) was
    /// called with.
    pub line_height: f32,
    /// Nerd-Font toggle resolved the same way.
    pub nerd_fonts_enabled: bool,
    /// The table-local layout itself.
    pub layout: DataTableLayout,
    /// The first painted row: [`DataTable::effective_scroll_offset`] for
    /// the paint state's `scroll_px` at the time [`Primitive::layout`]
    /// was called — [`Self::hit_test`] needs this to resolve a `y` into
    /// an absolute row index, since [`DataTableLayout`] itself carries
    /// no row count or scroll position.
    pub scroll_offset: usize,
    /// `self.rows.len()` at the same time, for the same reason — the real
    /// extent for a windowed table.
    pub total_rows: usize,
    /// The band a windowed table ([`DataTable::items_window`]) was laid
    /// out through, `None` for an unwindowed one. [`Self::scroll_offset`]
    /// and [`Self::total_rows`] are absolute either way, so a hit resolves
    /// to an absolute row.
    pub window: Option<Box<crate::behaviour::row_window::WindowedLayout<DataTable>>>,
    /// A windowed table's vertical scrollbar, sized from the real extent
    /// and painted over the band's own; `None` for an unwindowed table.
    pub vscrollbar: Option<crate::primitives::scrollbar::Scrollbar>,
    /// [`Self::vscrollbar`]'s own resolved layout.
    pub vscrollbar_layout: Option<crate::primitives::scrollbar::ScrollbarLayout>,
    /// [`crate::primitive::LayoutCtx::char_width`] at the time
    /// [`Primitive::layout`](crate::primitive::Primitive::layout) was
    /// called — one logical unit per character on TUI's cell grid, a real
    /// measured glyph advance on a pixel backend. A double-click that
    /// self-seeds [`DataTableEvent::CellEditStarted`] converts its click
    /// `x` into a caret byte offset through this, the same way
    /// [`crate::CellGrid`]'s own `char_width` does for its click-to-edit.
    pub char_width: f32,
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl DataTablePrimitiveLayout {
    /// Hit-test at an absolute `(x, y)` — subtracts [`Self::area`]'s
    /// origin before delegating to [`DataTableLayout::hit_test`].
    pub fn hit_test(&self, x: f32, y: f32) -> DataTableHit {
        self.layout.hit_test(
            x - self.area.x,
            y - self.area.y,
            self.scroll_offset,
            self.total_rows,
        )
    }
}

/// One addressable part of a laid-out [`DataTable`], packed into a
/// [`crate::interactive::SubTarget`] for hover/press routing and the
/// frame's sub-region zones.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataTableSubPart {
    /// Column `col`'s header cell.
    Header(usize),
    /// The divider to the right of column `col`'s header.
    HeaderDivider(usize),
    /// Body row `idx` (absolute, into [`DataTable::rows`]).
    Row(usize),
    /// The vertical scrollbar track.
    Scrollbar,
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl DataTableSubPart {
    /// This part as a [`crate::interactive::SubTarget`].
    pub fn sub_target(self) -> crate::interactive::SubTarget {
        let (kind, idx) = match self {
            Self::Header(i) => (1u64, i as u64),
            Self::HeaderDivider(i) => (2, i as u64),
            Self::Row(i) => (3, i as u64),
            Self::Scrollbar => (4, 0),
        };
        crate::interactive::SubTarget((kind << 32) | (idx & 0xffff_ffff))
    }

    /// The part `sub` names, or `None` for a target this widget never
    /// produces.
    pub fn from_sub_target(sub: crate::interactive::SubTarget) -> Option<Self> {
        let idx = (sub.0 & 0xffff_ffff) as usize;
        match sub.0 >> 32 {
            1 => Some(Self::Header(idx)),
            2 => Some(Self::HeaderDivider(idx)),
            3 => Some(Self::Row(idx)),
            4 => Some(Self::Scrollbar),
            _ => None,
        }
    }

    /// The body row this part is, if it is one.
    pub fn row(self) -> Option<usize> {
        match self {
            Self::Row(i) => Some(i),
            _ => None,
        }
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl DataTable {
    /// The row paint state for one paint: hover from the runtime's
    /// pointer state for this table (falling back to the caller's own
    /// [`crate::primitive::PaintState`]), and the caller's pixel-precise
    /// scroll, press and stripe.
    pub(crate) fn row_paint_state(&self, env: &crate::PaintEnv) -> DataTablePaintState {
        self.row_paint_state_at(env, 0, env.state.scroll_px().or(self.scroll_px))
    }

    /// [`Self::row_paint_state`] for a band whose row `0` is absolute row
    /// `band_start`, painted at sub-row `scroll_px`.
    fn row_paint_state_at(
        &self,
        env: &crate::PaintEnv,
        band_start: usize,
        scroll_px: Option<f32>,
    ) -> DataTablePaintState {
        let in_range = |i: usize| {
            i.checked_sub(band_start)
                .filter(|rel| *rel < self.rows.len())
        };
        let row_of = |sub: Option<crate::interactive::SubTarget>| {
            sub.and_then(DataTableSubPart::from_sub_target)
                .and_then(DataTableSubPart::row)
                .and_then(in_range)
        };
        DataTablePaintState::default()
            .with_hovered_idx(row_of(env.hovered_sub(&self.id)).or(env.state.hovered_idx()))
            .with_pressed_idx(row_of(env.pressed_sub(&self.id)).or(env.state.pressed_idx()))
            .with_scroll_px(scroll_px)
            .with_striped(self.striped || env.state.striped())
    }
}

impl DataTable {
    /// [`Self::row_height`] resolved against the backend's own row height:
    /// the override when set and positive, else `backend` unchanged. Every
    /// layout/paint/measure entry point calls this once on the raw
    /// `ctx.line_height` it would otherwise use directly, so an override
    /// reaches geometry, scrolling and hit-testing identically everywhere.
    ///
    /// `backend <= 1.0` is passed through unchanged regardless of
    /// `self.row_height` — TUI's cell-grid convention ([`Self::row_height`]
    /// has no effect there, same reasoning as
    /// [`crate::primitive::LayoutCtx::resolve_row_height`]'s identical
    /// guard), so a call site never has to branch on backend first.
    fn effective_row_height(&self, backend: f32) -> f32 {
        if backend <= 1.0 {
            return backend;
        }
        self.row_height.filter(|h| *h > 0.0).unwrap_or(backend)
    }

    /// The content height [`Primitive::measure`] and a container sizing
    /// this table to its content both need: the header row, every row of
    /// the real collection ([`Self::row_count`], not
    /// [`Self::rows`]`.len()`, so a windowed table counts its full
    /// collection rather than only its loaded band), the footer (when set)
    /// and the border frame (when [`Self::bordered`]), all at `row_height`
    /// resolved through [`Self::effective_row_height`].
    ///
    /// `cells` selects the header multiplier: one row height on a cell
    /// grid, `1.2 ×` on a pixel surface — mirrors
    /// `layout_metrics::pixel_data_table_layout_with_header`'s
    /// `header_height` and the literal `1.0`
    /// `paint_cells::cell_data_table_layout` passes on a cell-grid one.
    ///
    /// [`Primitive::measure`]: crate::primitive::Primitive::measure
    pub(crate) fn measured_height(&self, row_height: f32, cells: bool) -> f32 {
        let row_height = self.effective_row_height(row_height).max(1.0);
        let header_height = if cells {
            row_height
        } else {
            (row_height * 1.2).round()
        };
        let footer_height = if self.footer.is_some() {
            row_height * 2.0
        } else {
            0.0
        };
        let border_height = if self.bordered { 2.0 } else { 0.0 };
        header_height + self.row_count() as f32 * row_height + footer_height + border_height
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl DataTable {
    /// The unwindowed layout at an explicit sub-row `scroll_px`.
    fn layout_at(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        rect: Rect,
        scroll_px: Option<f32>,
    ) -> DataTablePrimitiveLayout {
        // `ctx.units()` separates TUI's whole-cell `line_height`
        // convention from a real pixel font metric, even when both
        // features are compiled into the same binary.
        #[cfg(feature = "tui")]
        if ctx.units() == crate::primitive::Units::Cells {
            let scroll_offset = self.effective_scroll_offset(ctx.line_height, scroll_px);
            let area = crate::tui::backend::q_rect_to_ratatui(rect);
            let layout = paint_cells::cell_data_table_layout(area, self);
            return DataTablePrimitiveLayout {
                area: rect,
                line_height: ctx.line_height,
                nerd_fonts_enabled: ctx.nerd_fonts_enabled,
                scroll_offset,
                total_rows: self.rows.len(),
                layout,
                window: None,
                vscrollbar: None,
                vscrollbar_layout: None,
                char_width: ctx.char_width,
            };
        }
        // `self.row_height`, when set, wins over the backend's own chrome
        // line height from here on — layout, scroll resolution and the
        // returned `line_height` (which `Primitive::paint` hands straight
        // back to the painter) all derive from the same resolved value.
        let line_height = self.effective_row_height(ctx.line_height);
        let scroll_offset = self.effective_scroll_offset(line_height, scroll_px);
        // Content columns measure their titles through the backend's own
        // text measurer in the bold chrome font the header paints them
        // in, so a title that sized its column paints in full and the
        // column a click resolves to is the column painted there.
        let measure = layout_metrics::LayoutCtxMeasure {
            ctx,
            role: crate::FontRole::Chrome,
        };
        let header_measure = layout_metrics::LayoutCtxMeasure {
            ctx,
            role: crate::FontRole::ChromeBold,
        };
        let mut layout = layout_metrics::pixel_data_table_layout_with_header(
            self,
            rect.width,
            rect.height,
            line_height,
            &measure,
            &header_measure,
        );
        layout.scroll_sub_px = self.scroll_sub_row_px(line_height, scroll_px);
        DataTablePrimitiveLayout {
            area: rect,
            line_height,
            nerd_fonts_enabled: ctx.nerd_fonts_enabled,
            scroll_offset,
            total_rows: self.rows.len(),
            layout,
            window: None,
            vscrollbar: None,
            vscrollbar_layout: None,
            char_width: ctx.char_width,
        }
    }

    /// The layout of a windowed table: only the band of rows the viewport
    /// shows is materialised (empty rows outside the loaded slice), laid
    /// out at offset `0`; the hit geometry and the scrollbar use the
    /// absolute offset and the real extent.
    fn windowed_layout(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        rect: Rect,
        scroll_px: Option<f32>,
        window: crate::behaviour::row_window::ItemsWindow,
    ) -> DataTablePrimitiveLayout {
        use crate::behaviour::row_window;
        let cells = ctx.units() == crate::primitive::Units::Cells;
        let row_h = if cells {
            1.0
        } else {
            self.effective_row_height(ctx.line_height)
        };
        let (scroll, rem) = row_window::split_scroll_px(self.scroll_offset, scroll_px, row_h);
        let rem = if cells { None } else { rem };
        let loaded = self.rows.len();
        let total = window.row_count(loaded);
        let band_rows = row_window::band_rows_for(rect.height, row_h);
        let band = row_window::band(window, loaded, scroll, band_rows);
        let mut rows = row_window::materialise(&self.rows, window, band, |_| DataRow {
            cells: Vec::new(),
            decoration: Decoration::default(),
        });
        // A band near the end of an overflowing table is padded past the
        // last row, so the band still overflows its viewport and reserves
        // the scrollbar strip the real extent needs; the padding never
        // hit-tests, since rows resolve against the real total.
        if total > band_rows - row_window::BAND_PAD_ROWS {
            rows.resize(
                band_rows,
                DataRow {
                    cells: Vec::new(),
                    decoration: Decoration::default(),
                },
            );
        }
        let band_table = DataTable {
            rows,
            scroll_offset: 0,
            selected_idx: row_window::band_relative(self.selected_idx, band),
            selected_indices: (self.selected_indices.iter())
                .filter_map(|&i| row_window::band_relative(Some(i), band))
                .collect(),
            items_window: None,
            scroll_px: None,
            ..self.clone()
        };
        let mut layout = band_table.layout_at(ctx, rect, rem);
        layout.scroll_offset = band.start;
        layout.total_rows = total;
        let viewport_rows = layout.layout.visible_rows;
        layout.vscrollbar = layout.layout.v_scrollbar_track.and_then(|track| {
            row_window::extent_scrollbar(
                self.id,
                Rect::new(
                    rect.x + track.x,
                    rect.y + track.y,
                    track.width,
                    track.height,
                ),
                total,
                band.start,
                rem,
                viewport_rows,
                layout.layout.row_height,
            )
        });
        layout.vscrollbar_layout = layout
            .vscrollbar
            .as_ref()
            .map(|sb| crate::primitive::Primitive::layout(sb, ctx, sb.track));
        layout.window = Some(Box::new(row_window::WindowedLayout {
            band,
            total,
            loaded: (window.start, loaded),
            scroll: band.start,
            viewport_rows,
            scroll_px: rem,
            live: Box::new(band_table),
        }));
        layout
    }

    /// What this table paints for `layout`: a windowed table's band, or
    /// `live`; with the row paint state rebased onto it.
    fn paint_target<'a>(
        live: &'a DataTable,
        layout: &'a DataTablePrimitiveLayout,
        env: &crate::PaintEnv,
    ) -> (&'a DataTable, DataTablePaintState) {
        match &layout.window {
            Some(w) => (
                w.live.as_ref(),
                w.live.row_paint_state_at(env, w.band.start, w.scroll_px),
            ),
            None => (live, live.row_paint_state(env)),
        }
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl crate::primitive::Primitive for DataTable {
    type Layout = DataTablePrimitiveLayout;
    type Event = DataTableEvent;

    fn capture(&self) -> crate::frame::OwnedContent {
        crate::frame::OwnedContent::DataTable(self.clone())
    }

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// The header row, every row of the real collection, the footer (when
    /// set) and the border frame (when [`Self::bordered`]) — the same rows
    /// [`Self::layout_at`] reserves, so a container sizing this table to
    /// its content gives it exactly the height its own layout then needs.
    /// No intrinsic width.
    fn measure(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        avail: crate::primitive::Size,
    ) -> crate::NaturalSize {
        let _ = avail;
        let cells = ctx.units() == crate::primitive::Units::Cells;
        let height = self.measured_height(ctx.line_height, cells);
        crate::NaturalSize::new(None, Some(height))
    }

    /// The table resolves through its own state first
    /// ([`DataTable::live`]), and a windowed one
    /// ([`DataTable::items_window`]) lays out only the band its viewport
    /// shows — see [`crate::behaviour::row_window`].
    fn layout(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> Self::Layout {
        let resolved = crate::widget_state::with_widget_state_ref(Some(&self.id), |state| {
            state
                .and_then(|s| s.downcast_ref::<DataTableState>())
                .map(|s| self.resolved(s))
        });
        let live = self.live_at(resolved);
        // The paint state's `scroll_px` resolves the starting row and its
        // sub-row shift exactly as the painters resolve them, so a point
        // hit-tests the row painted under it; it wins over the
        // descriptor's own.
        let scroll_px = ctx.paint_state().scroll_px().or(live.scroll_px);
        match live.items_window {
            None => live.layout_at(ctx, rect, scroll_px),
            Some(window) => live.windowed_layout(ctx, rect, scroll_px, window),
        }
    }

    fn paint(
        &self,
        layout: &Self::Layout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        #[cfg(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        {
            let live = self.live(env.widget_state_as::<DataTableState>());
            let (painted, state) = Self::paint_target(&live, layout, env);
            // `painted.editing` is `self.editing` unchanged (`paint_target`'s
            // windowed band rebases `selected_idx` but spreads every other
            // field via `..self.clone()`), and `painted.selected_idx` is
            // already live- and band-resolved, so the edit target's row
            // needs no further lookup through `DataTableState` the way
            // `col` does — the same resolution `paint_cells` applies.
            let editing = self.editing.as_deref().and_then(|edit| {
                let row = painted.selected_idx?;
                let col = env.widget_state_as::<DataTableState>()?.cursor_col?;
                Some((row, col, edit))
            });
            match editing {
                Some(editing) => native_surface_paint::paint_laid_out_editing(
                    painted,
                    surface,
                    env.theme(),
                    env.style(),
                    layout.area,
                    layout.line_height,
                    &state,
                    layout.nerd_fonts_enabled,
                    layout.layout.clone(),
                    editing,
                ),
                None => native_surface_paint::paint_laid_out(
                    painted,
                    surface,
                    env.theme(),
                    env.style(),
                    layout.area,
                    layout.line_height,
                    &state,
                    layout.nerd_fonts_enabled,
                    layout.layout.clone(),
                ),
            };
            if let (Some(sb), Some(sb_layout)) = (&layout.vscrollbar, &layout.vscrollbar_layout) {
                crate::primitive::Primitive::paint(sb, sb_layout, surface, env);
            }
        }
        // A `tui`-only build has no `PaintSurface` to paint into at all;
        // TUI paints through `Self::paint_cells`.
        #[cfg(not(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        )))]
        {
            let _ = (layout, surface, env);
        }
    }

    /// Paints through the cell-grid rasteriser, with this paint's row
    /// state and the descriptor's glyphs.
    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &Self::Layout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        let live = self.live(env.widget_state_as::<DataTableState>());
        let (painted, state) = Self::paint_target(&live, layout, env);
        let area = crate::tui::backend::q_rect_to_ratatui(layout.area);
        // `painted.editing` is `self.editing` unchanged (`paint_target`'s
        // windowed band rebases `selected_idx` but spreads every other
        // field via `..self.clone()`), and `painted.selected_idx` is
        // already live- and band-resolved, so the edit target's row needs
        // no further lookup through `DataTableState` the way `col` does.
        let editing = self.editing.as_deref().and_then(|edit| {
            let row = painted.selected_idx?;
            let col = env.widget_state_as::<DataTableState>()?.cursor_col?;
            Some((row, col, edit))
        });
        match editing {
            Some(editing) => paint_cells::draw_data_table_inner_editing(
                cells,
                area,
                painted,
                env.theme(),
                env.style(),
                &state,
                layout.nerd_fonts_enabled,
                editing,
            ),
            None => paint_cells::draw_data_table_inner(
                cells,
                area,
                painted,
                env.theme(),
                env.style(),
                &state,
                None,
                layout.nerd_fonts_enabled,
            ),
        };
        if let (Some(sb), Some(sb_layout)) = (&layout.vscrollbar, &layout.vscrollbar_layout) {
            crate::primitive::Primitive::paint_cells(sb, sb_layout, cells, env);
        }
    }
}

// ── Interactive: keyboard nav, typeahead, selection, resize, wheel ────
//
// Controlled mode: `selected_idx`, `scroll_offset` and `column_overrides`
// stay descriptor fields the app owns. `handle` computes the next value
// from the descriptor and reports it as a `DataTableEvent`; the app
// applies it before the next frame. `DataTableState` holds only gesture
// data.

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl crate::interactive::WidgetAction for DataTableEvent {
    fn into_ui_event(self, id: WidgetId) -> crate::UiEvent {
        crate::UiEvent::DataTable(id, self)
    }
}

/// An in-progress header divider drag: the column left of the divider and
/// the layout the drag started from, so every move resolves against the
/// widths the user grabbed rather than the ones it has since produced.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[derive(Debug, Clone)]
pub struct ColumnResizeDrag {
    /// The column to the left of the dragged divider.
    pub col: usize,
    /// The table-local layout at the press.
    pub base: DataTableLayout,
    /// The table's `column_overrides` in effect at the press — the
    /// baseline [`DataTableLayout::drag_divider`] layers every move's
    /// result on top of, so a column an earlier drag already pinned
    /// stays pinned rather than snapping back to its declared strategy.
    pub overrides: Vec<Option<f32>>,
}

/// [`crate::interactive::Interactive::State`] for [`DataTable`]: gesture
/// data only — the multi-selection a Ctrl/Cmd or Shift gesture grew, the
/// typeahead buffer, the keyboard's column cursor and an in-progress
/// column resize or scrollbar thumb drag.
///
/// `#[non_exhaustive]`: a future gesture field is additive.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[non_exhaustive]
#[derive(Debug, Default)]
pub struct DataTableState {
    /// The multi-selection set and its range anchor.
    pub selection: crate::types::SelectionCore,
    /// The debounced "type to jump" buffer, matched on column 0's text.
    pub typeahead: crate::behaviour::typeahead::Typeahead,
    /// The column Left/Right last moved to.
    pub cursor_col: Option<usize>,
    /// The row the last keyboard move or click landed on — the moving end
    /// of a Shift extension, which `DataTable::selected_idx` alone cannot
    /// carry. It counts only while the descriptor's `selected_idx` lies
    /// inside [`Self::selection`]'s set; once the app selects elsewhere,
    /// the descriptor wins.
    pub cursor: Option<usize>,
    /// A header divider drag in progress.
    pub resize: Option<ColumnResizeDrag>,
    /// A scrollbar thumb drag in progress.
    pub thumb: Option<crate::primitives::scrollbar::ThumbDrag>,
    /// The selection the last move landed on, against the descriptor's
    /// `selected_idx` — see [`crate::behaviour::row_window::HostLatch`].
    pub selected: crate::behaviour::row_window::HostLatch<Option<usize>>,
    /// The scroll row the last move or scroll landed on, against the
    /// descriptor's `scroll_offset`.
    pub scroll: crate::behaviour::row_window::HostLatch<usize>,
    /// Repeat suppression for a windowed table's
    /// [`crate::UiEvent::RowsRequested`].
    pub rows_requested: crate::behaviour::row_window::RowsRequestLatch,
    /// The descriptor `selected_idx` the last [`Interactive::settle`]
    /// saw: a new one is the app moving the selection, which scrolls it
    /// into view.
    ///
    /// [`Interactive::settle`]: crate::interactive::Interactive::settle
    pub followed_selection: Option<Option<usize>>,
}

/// Narrowest width a divider drag shrinks a column to, in the table's
/// native unit.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
const MIN_RESIZE_WIDTH: f32 = 4.0;

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl DataTable {
    /// Rows that fit the body, at least one.
    fn page_rows(layout: &DataTablePrimitiveLayout) -> usize {
        layout.layout.visible_rows.max(1)
    }

    /// The largest whole-row scroll offset.
    fn max_scroll(&self, layout: &DataTablePrimitiveLayout) -> usize {
        self.row_count().saturating_sub(layout.layout.visible_rows)
    }

    /// The `(selected_idx, scroll_offset)` `state` resolves this
    /// descriptor to — see [`crate::behaviour::row_window::HostLatch`].
    fn resolved(&self, state: &DataTableState) -> (Option<usize>, usize) {
        (
            state.selected.get(&self.selected_idx),
            state.scroll.get(&self.scroll_offset),
        )
    }

    /// This table with `state`'s resolved selection and scroll applied —
    /// the descriptor it lays out and paints as.
    pub fn live(&self, state: Option<&DataTableState>) -> std::borrow::Cow<'_, Self> {
        self.live_at(state.map(|s| self.resolved(s)))
    }

    fn live_at(&self, resolved: Option<(Option<usize>, usize)>) -> std::borrow::Cow<'_, Self> {
        match resolved {
            Some((selected_idx, scroll_offset))
                if (selected_idx, scroll_offset) != (self.selected_idx, self.scroll_offset) =>
            {
                std::borrow::Cow::Owned(Self {
                    selected_idx,
                    scroll_offset,
                    ..self.clone()
                })
            }
            _ => std::borrow::Cow::Borrowed(self),
        }
    }

    /// The keyboard cursor row: [`DataTableState::cursor`] while the
    /// resolved selection still lies in the widget's own selection set,
    /// otherwise the resolved selection.
    fn current_idx(&self, state: &DataTableState) -> Option<usize> {
        let selected = self.resolved(state).0;
        let in_set = selected.is_some_and(|idx| state.selection.selected.contains(&idx));
        match state.cursor {
            Some(cursor) if in_set && cursor < self.row_count() => Some(cursor),
            _ => selected,
        }
    }

    /// Latch a scroll to `scroll_offset` and report it, or just consume
    /// when it did not move.
    fn scroll_to(
        &self,
        state: &mut DataTableState,
        layout: &DataTablePrimitiveLayout,
        scroll_offset: usize,
    ) -> crate::Handled<DataTableEvent> {
        if scroll_offset == layout.scroll_offset {
            crate::Handled::Consumed
        } else {
            state.scroll.set(&self.scroll_offset, scroll_offset);
            crate::Handled::Event(DataTableEvent::ScrollChanged { scroll_offset })
        }
    }

    /// Move the cursor row to `target`, scroll it into view, and report
    /// the move — a Shift-extended move grows the multi-selection instead
    /// of collapsing it.
    fn move_cursor(
        &self,
        state: &mut DataTableState,
        target: usize,
        extend: bool,
        layout: &DataTablePrimitiveLayout,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<DataTableEvent> {
        use crate::interactive::WidgetAction;
        use crate::types::SelectionGesture;
        use crate::Handled;
        let scroll_offset = crate::behaviour::scroll::ensure_visible(
            layout.scroll_offset,
            layout.layout.visible_rows,
            target,
        );
        if scroll_offset != layout.scroll_offset {
            state.scroll.set(&self.scroll_offset, scroll_offset);
            cx.emit(DataTableEvent::ScrollChanged { scroll_offset }.into_ui_event(self.id));
        }
        let current = self.current_idx(state);
        let selected = self.resolved(state).0;
        state.cursor = Some(target);
        state.selected.set(&self.selected_idx, Some(target));
        // A windowed table's selection set could span the whole
        // collection, so an extending move over one moves only the cursor.
        if extend && self.items_window.is_none() {
            let indices = state
                .selection
                .on_gesture(current, target, SelectionGesture::Range);
            return Handled::Event(DataTableEvent::SelectionSet { indices });
        }
        let was_single = state.selection.selected.len() <= 1;
        state
            .selection
            .on_gesture(Some(target), target, SelectionGesture::Replace);
        if selected == Some(target) && was_single {
            return Handled::Consumed;
        }
        Handled::Event(DataTableEvent::RowSelected { idx: target })
    }

    /// One keystroke while the table has focus.
    fn handle_key(
        &self,
        state: &mut DataTableState,
        event: &crate::interactive::KeyEvent,
        layout: &DataTablePrimitiveLayout,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<DataTableEvent> {
        use crate::behaviour::nav::{FlatNav, NavKey};
        use crate::event::{Key, NamedKey};
        use crate::interactive::WidgetAction;
        use crate::Handled;

        if let Some(edit) = self.editing.clone() {
            return self.handle_key_editing(state, &edit, event, cx);
        }

        let mods = event.modifiers;
        let no_accel = !(mods.ctrl || mods.alt || mods.cmd);
        if let Some(nav) = NavKey::from_key(event) {
            let page = Self::page_rows(layout);
            let nav = match nav {
                NavKey::PageUp(_) => NavKey::PageUp(page),
                NavKey::PageDown(_) => NavKey::PageDown(page),
                other => other,
            };
            let current = self.current_idx(state);
            let extend = mods.shift && self.live_selection_mode() == SelectionMode::Multi;
            return match FlatNav::mv_all(self.row_count(), current, nav, false) {
                Some(target) => self.move_cursor(state, target, extend, layout, cx),
                None => Handled::Ignored,
            };
        }
        let cursor = self.current_idx(state);
        state.selection.sync_painted(&self.selected_indices);
        if let Some(indices) = state.selection.key(
            self.live_selection_mode(),
            &event.key,
            mods,
            cursor,
            self.rows.len(),
        ) {
            return Handled::Event(DataTableEvent::SelectionSet { indices });
        }
        match &event.key {
            Key::Named(dir @ (NamedKey::Left | NamedKey::Right)) => {
                if self.columns.is_empty() {
                    return Handled::Ignored;
                }
                let last = self.columns.len() - 1;
                let col = match (state.cursor_col, dir) {
                    (None, _) => 0,
                    (Some(c), NamedKey::Left) => c.saturating_sub(1),
                    (Some(c), _) => (c + 1).min(last),
                };
                if state.cursor_col == Some(col) {
                    return Handled::Consumed;
                }
                state.cursor_col = Some(col);
                Handled::Event(DataTableEvent::ColumnFocused { col })
            }
            Key::Named(NamedKey::Enter) => match self.resolved(state).0 {
                Some(idx) if idx < self.row_count() => {
                    Handled::Event(DataTableEvent::RowActivated { idx })
                }
                _ => Handled::Ignored,
            },
            // Enter already means "activate this row" (above), the mouse's
            // double-click equivalent, so F2 is the dedicated "edit this
            // cell" key here — the same key `CellGrid::request_edit` binds
            // it to.
            Key::Named(NamedKey::F(2)) => self.request_edit(state),
            // Typeahead matches the loaded rows only, which a windowed
            // table's absolute cursor does not index. Reported via
            // `KeyPressed` too, alongside whatever the jump itself
            // resolves to, so an app with its own shortcut on the same
            // key (a filter box's `/`, a rename session's letters) still
            // sees it.
            Key::Char(c) if no_accel && !c.is_control() && self.items_window.is_none() => {
                cx.emit(
                    DataTableEvent::KeyPressed {
                        key: c.to_string(),
                        modifiers: event.modifiers,
                    }
                    .into_ui_event(cx.id),
                );
                let labels: Vec<String> = self
                    .rows
                    .iter()
                    .map(|r| {
                        r.cells
                            .first()
                            .map(|cell| cell.spans.iter().map(|s| s.text.as_str()).collect())
                            .unwrap_or_default()
                    })
                    .collect();
                let from = self.current_idx(state).unwrap_or(0);
                match state
                    .typeahead
                    .push_now(*c, |i| labels[i].as_str(), labels.len(), from)
                {
                    Some(idx) => self.move_cursor(state, idx, false, layout, cx),
                    None => Handled::Consumed,
                }
            }
            key => {
                cx.emit(
                    DataTableEvent::KeyPressed {
                        key: crate::primitives::list::key_to_event_string(key),
                        modifiers: event.modifiers,
                    }
                    .into_ui_event(cx.id),
                );
                Handled::Ignored
            }
        }
    }

    /// F2 with no active edit: only reports the request, the same
    /// request/seed split F2 follows on [`crate::CellGrid`] — see
    /// [`DataTableEvent::CellEditRequested`]'s own doc. Ignored with no
    /// row selected or no column cursor yet (Left/Right, or a row press,
    /// must have run first).
    fn request_edit(&self, state: &DataTableState) -> crate::Handled<DataTableEvent> {
        let (Some(row), Some(col)) = (self.current_idx(state), state.cursor_col) else {
            return crate::Handled::Ignored;
        };
        if row >= self.row_count() || col >= self.columns.len() {
            return crate::Handled::Ignored;
        }
        crate::Handled::Event(DataTableEvent::CellEditRequested { row, col })
    }

    /// The plain text of the loaded cell at absolute `(row, col)` —
    /// flattening every [`StyledText`] span the same way
    /// [`Self::handle_key`]'s typeahead jump already does for column 0.
    /// `row` is rebased onto [`Self::rows`]' own loaded slice through
    /// [`crate::behaviour::row_window::ItemsWindow::loaded_index`] when
    /// [`Self::items_window`] is set; `""` when `row`/`col` isn't loaded
    /// there — a double-click can only land on a painted, therefore
    /// loaded, cell, so this is a defensive default, not a path real
    /// input reaches.
    fn cell_text_at(&self, row: usize, col: usize) -> String {
        let local = match self.items_window {
            Some(window) => window.loaded_index(self.rows.len(), row),
            None => Some(row),
        };
        local
            .and_then(|r| self.rows.get(r))
            .and_then(|r| r.cells.get(col))
            .map(|styled| styled.spans.iter().map(|s| s.text.as_str()).collect())
            .unwrap_or_default()
    }

    /// The x inset, in layout units, between a column's edge and its
    /// painted text for a table whose [`Self::padding_x`] is `pad_x`:
    /// whole cells (`pad_x` rounded, as
    /// `paint_cells::padded_usable` insets) on a cell grid
    /// (`char_width <= 1.0`), `pad_x` itself on a pixel backend, as
    /// `TablePaintCtx::content_rect` insets.
    fn click_pad(pad_x: f32, char_width: f32) -> f32 {
        if char_width <= 1.0 {
            pad_x.round()
        } else {
            pad_x
        }
    }

    /// The byte offset into `text` under viewport-space `x` within
    /// resolved column `col` — the double-click counterpart to
    /// [`crate::CellGrid`]'s own click-to-edit caret placement, using
    /// [`DataTableLayout::content_x`] and
    /// [`DataTablePrimitiveLayout::char_width`] the same way
    /// `CellGrid::text_click_offset` uses its own `char_width`. Subtracts
    /// the cell's text inset ([`Self::click_pad`]) before dividing, so the
    /// caret lands under the glyph the pointer is on. `text.len()` when
    /// `col` has no resolved column (defensive only — the caller already
    /// resolved `col` from the same layout via
    /// [`DataTableLayout::column_hit`]).
    fn click_offset(
        &self,
        layout: &DataTablePrimitiveLayout,
        col: usize,
        x: f32,
        text: &str,
    ) -> usize {
        let Some(rc) = layout.layout.columns.get(col) else {
            return text.len();
        };
        let cx = layout.layout.content_x(x);
        let pad = Self::click_pad(self.padding_x(), layout.char_width);
        let chars = ((cx - rc.x - pad) / layout.char_width.max(f32::EPSILON))
            .floor()
            .max(0.0) as usize;
        crate::behaviour::text_edit::col_to_byte(text, chars)
    }

    /// Double-click on row `row` at viewport-space `x`, column `col` (from
    /// [`DataTableLayout::column_hit`]): self-seeds
    /// [`DataTableEvent::CellEditStarted`] with that cell's own current
    /// text and the caret where the click landed — the mouse already
    /// knows both, so there's no [`DataTableEvent::CellEditRequested`]
    /// round trip, the way [`crate::CellGrid`]'s own double-click starts
    /// an edit regardless of its `edit_on_click` flag. Emitted alongside
    /// the caller's own [`DataTableEvent::RowDoubleClicked`] — the two
    /// are independent, not alternatives, the same way
    /// [`Self::handle_row_press`] emits `ColumnFocused` alongside its own
    /// row event. A no-op when the
    /// double-click landed outside every column (`col: None`) or outside
    /// the row range.
    ///
    /// Latches `state.cursor`/`state.selected` to `row` first, the same
    /// book-keeping [`Self::handle_row_press`]'s left-button branch
    /// already did for the single press
    /// [`crate::dispatch::DoubleClickDetector`] folded this double-click
    /// out of — so [`Self::current_idx`] resolves `row` for the Enter/Tab
    /// commit and Escape cancel that follow, even when a caller (a test
    /// driver that synthesises the fold directly) never ran that first
    /// press at all.
    fn start_click_edit(
        &self,
        state: &mut DataTableState,
        row: usize,
        col: Option<usize>,
        x: f32,
        layout: &DataTablePrimitiveLayout,
        cx: &mut crate::interactive::EventCx,
    ) {
        use crate::interactive::WidgetAction;
        let Some(col) = col else {
            return;
        };
        if row >= self.row_count() || col >= self.columns.len() {
            return;
        }
        state.cursor = Some(row);
        state.selected.set(&self.selected_idx, Some(row));
        let text = self.cell_text_at(row, col);
        let cursor = self.click_offset(layout, col, x, &text);
        cx.emit(
            DataTableEvent::CellEditStarted {
                row,
                col,
                edit: CellEditState {
                    text,
                    cursor,
                    selection_anchor: None,
                    placeholder: None,
                },
            }
            .into_ui_event(self.id),
        );
    }

    /// Dispatch one key while [`Self::editing`] is active, targeting the
    /// cell at `(`[`Self::current_idx`]`, `[`DataTableState::cursor_col`]`)`
    /// — Escape cancels, Enter/Tab commit, everything else edits
    /// `edit`'s buffer through [`Self::edit_changed`]. Ignored (rather than
    /// a panic) when either half of that pair is missing — a host that
    /// sets [`Self::editing`] without first answering a
    /// [`DataTableEvent::CellEditRequested`] gets no crash, just no-ops.
    fn handle_key_editing(
        &self,
        state: &mut DataTableState,
        edit: &CellEditState,
        event: &crate::interactive::KeyEvent,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<DataTableEvent> {
        use crate::event::{Key, NamedKey};
        use crate::Handled;

        let (Some(row), Some(col)) = (self.current_idx(state), state.cursor_col) else {
            return Handled::Ignored;
        };
        match &event.key {
            Key::Named(NamedKey::Escape) => {
                Handled::Event(DataTableEvent::CellEditCancelled { row, col })
            }
            Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Tab) => {
                Handled::Event(DataTableEvent::CellEditCommitted {
                    row,
                    col,
                    text: edit.text.clone(),
                })
            }
            _ => self.edit_changed(edit, event, row, col, cx),
        }
    }

    /// Route one editing key — a key [`Self::handle_key_editing`] did not
    /// claim itself — to `edit`'s buffer through the shared flat-value
    /// editing handler ([`crate::behaviour::text_edit::handle_flat_edit_event`],
    /// the one [`crate::CellGrid`], [`crate::TextField`] and `Form`'s text
    /// row use), reporting a changed buffer, caret or selection as
    /// [`DataTableEvent::CellEditChanged`]. No pointer support: a pointer
    /// gesture is inert while an edit is already open ([`Self::handle`]'s
    /// own doc), and [`Self::start_click_edit`]'s own caret placement
    /// runs before this session starts, not from inside it — so
    /// `offset_at` always answers `None`.
    fn edit_changed(
        &self,
        edit: &CellEditState,
        event: &crate::interactive::KeyEvent,
        row: usize,
        col: usize,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<DataTableEvent> {
        use crate::behaviour::text_edit::{handle_flat_edit_event, FlatEditOutcome, FlatEditState};
        use crate::interactive::RoutedEvent;
        use crate::Handled;

        let cursor = edit.cursor.min(edit.text.len());
        let mut flat = FlatEditState {
            cursor: Some(cursor),
            anchor: edit.selection_anchor,
            ..Default::default()
        };
        let before = flat.clone();
        let routed = RoutedEvent::Key(event.clone());
        let outcome = handle_flat_edit_event(
            &edit.text,
            Some(edit.cursor),
            edit.selection_anchor,
            &mut flat,
            &routed,
            &|_point| None,
            cx,
        );
        let text = match outcome {
            FlatEditOutcome::Changed(text) => text,
            FlatEditOutcome::Consumed if flat != before => edit.text.clone(),
            FlatEditOutcome::Consumed => return Handled::Consumed,
            FlatEditOutcome::Ignored => return Handled::Ignored,
        };
        Handled::Event(DataTableEvent::CellEditChanged {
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

    /// Move the keyboard's column cursor to `col` and report it via
    /// [`DataTableEvent::ColumnFocused`] before the caller's own row event
    /// — the same trail Left/Right already leaves — so a pointer press on
    /// a cell is resolved from the same [`DataTableLayout`] paint uses,
    /// and an app already listening for the focused column (to drive a
    /// per-cell action) hears it without the row event itself carrying
    /// `col`. A no-op when the press landed outside every column
    /// ([`DataTableLayout::column_hit`] returned `None`) or already
    /// matches the live cursor.
    fn focus_column(
        &self,
        state: &mut DataTableState,
        col: Option<usize>,
        cx: &mut crate::interactive::EventCx,
    ) {
        use crate::interactive::WidgetAction;
        if let Some(col) = col {
            if state.cursor_col != Some(col) {
                state.cursor_col = Some(col);
                cx.emit(DataTableEvent::ColumnFocused { col }.into_ui_event(self.id));
            }
        }
    }

    /// A press of `button` on body row `idx`, resolved by
    /// [`crate::SelectionCore::press`]: a left press selects (or, in
    /// [`SelectionMode::Multi`], grows the set with Ctrl/Cmd or Shift), a
    /// right press asks for the context menu, any other button reports
    /// [`DataTableEvent::RowClicked`].
    #[allow(clippy::too_many_arguments)]
    fn handle_row_press(
        &self,
        state: &mut DataTableState,
        idx: usize,
        col: Option<usize>,
        button: crate::event::MouseButton,
        mods: Modifiers,
        position: crate::event::Point,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<DataTableEvent> {
        let current = self.current_idx(state);
        state.selection.sync_painted(&self.selected_indices);
        let press = state
            .selection
            .press(self.live_selection_mode(), current, idx, button, mods);
        if button == crate::event::MouseButton::Left {
            state.cursor = Some(idx);
            state.selected.set(&self.selected_idx, Some(idx));
        }
        self.focus_column(state, col, cx);
        crate::Handled::Event(DataTableEvent::from_row_press(
            press, idx, col, mods, position,
        ))
    }

    /// Left press on the scrollbar track: the thumb starts a captured
    /// drag, either side of it pages.
    fn handle_scrollbar_press(
        &self,
        state: &mut DataTableState,
        local: crate::event::Point,
        layout: &DataTablePrimitiveLayout,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<DataTableEvent> {
        use crate::primitives::scrollbar::{PressZone, ThumbDrag};
        let Some(track) = layout.layout.v_scrollbar_track else {
            return crate::Handled::Consumed;
        };
        let visible = layout.layout.visible_rows;
        let max = self.max_scroll(layout);
        let scroll = layout.scroll_offset;
        let sb = crate::primitives::row_stack::vscrollbar_thumb(
            self.id,
            track,
            scroll,
            None,
            self.row_count(),
            layout.layout.row_height,
            visible as f32,
        );
        match sb.press_zone(local.y) {
            PressZone::Thumb => {
                state.thumb = Some(ThumbDrag::begin(
                    local.y,
                    scroll as f32,
                    sb.travel(),
                    max as f32,
                ));
                cx.capture_pointer();
                crate::Handled::Consumed
            }
            PressZone::Before => self.scroll_to(state, layout, scroll.saturating_sub(visible)),
            PressZone::After => self.scroll_to(state, layout, (scroll + visible).min(max)),
        }
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl crate::interactive::Interactive for DataTable {
    type State = DataTableState;
    type Action = DataTableEvent;

    const SCROLLS_OWN_ROWS: bool = true;

    /// One focus stop as a whole — rows and columns are navigated inside
    /// [`Self::handle`].
    fn focus(&self) -> crate::interactive::FocusSpec {
        crate::interactive::FocusSpec::Stop
    }

    /// Every visible header cell, header divider and body row, then the
    /// scrollbar track — in widget-local coordinates, resolved the same
    /// way [`DataTableLayout::hit_test`] resolves a point.
    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, crate::interactive::SubTarget)> {
        let l = &layout.layout;
        let x0 = l.inset_x;
        let x1 = (l.viewport_width - l.inset_x - l.scrollbar_width).max(x0);
        let clip = |x: f32, w: f32| {
            let a = x.max(x0);
            let b = (x + w).min(x1);
            (b > a).then_some((a, b - a))
        };
        let mut out = Vec::new();
        for (i, col) in l.columns.iter().enumerate() {
            let vx = x0 + col.x - l.h_scroll;
            if let Some((x, w)) = clip(vx, col.width) {
                out.push((
                    Rect::new(x, l.inset_y, w, l.header_height),
                    DataTableSubPart::Header(i).sub_target(),
                ));
            }
        }
        let body_y = l.inset_y + l.header_height;
        let body_bottom = body_y + l.visible_rows as f32 * l.row_height;
        let visible = (l.visible_rows + usize::from(l.scroll_sub_px > 0.0))
            .min(layout.total_rows.saturating_sub(layout.scroll_offset));
        for r in crate::primitives::row_stack::stack_rows_from(
            layout.scroll_offset,
            l.scroll_sub_px,
            visible,
            x0,
            body_y,
            x1 - x0,
            |_| (l.row_height, ()),
        ) {
            let top = r.bounds.y.max(body_y);
            let h = (r.bounds.y + r.bounds.height).min(body_bottom) - top;
            if h > 0.0 {
                out.push((
                    Rect::new(r.bounds.x, top, r.bounds.width, h),
                    DataTableSubPart::Row(r.idx).sub_target(),
                ));
            }
        }
        if let Some(track) = l.v_scrollbar_track {
            out.push((track, DataTableSubPart::Scrollbar.sub_target()));
        }
        out
    }

    /// [`Self::bordered`] already reserves a margin for the default
    /// [`crate::interactive::FocusIndicator::Bounds`] ring to land in, so
    /// a bordered table keeps it unchanged. An unbordered one narrows the
    /// ring to the selected row's own bounds instead — framing the whole
    /// rect would otherwise put border glyphs directly on the header and
    /// first column, since no margin was reserved for them. A body row
    /// is exactly one unit tall on a cell grid, so
    /// [`crate::tui::draw_focus_ring`] underlines it rather than boxing
    /// it, leaving every glyph — including the header — alone.
    ///
    /// [`crate::interactive::FocusIndicator::Own`] — no host ring — when
    /// nothing is selected or the selection has scrolled out of view,
    /// rather than falling back to `Bounds` and reintroducing the same
    /// overwrite.
    fn focus_ring(&self, layout: &Self::Layout) -> crate::interactive::FocusIndicator {
        if self.bordered {
            return crate::interactive::FocusIndicator::Bounds;
        }
        let live = crate::widget_state::with_widget_state_ref(Some(&self.id), |state| {
            let state = state.and_then(|s| s.downcast_ref::<DataTableState>());
            match self.live(state) {
                std::borrow::Cow::Owned(live) => Some(live),
                std::borrow::Cow::Borrowed(_) => None,
            }
        });
        let live = live.as_ref().unwrap_or(self);
        live.selected_idx
            .and_then(|idx| {
                self.sub_regions(layout)
                    .into_iter()
                    .find(|(_, sub)| *sub == DataTableSubPart::Row(idx).sub_target())
            })
            .map(|(rect, _)| crate::interactive::FocusIndicator::At(rect))
            .unwrap_or(crate::interactive::FocusIndicator::Own)
    }

    fn handle(
        &self,
        state: &mut DataTableState,
        event: &crate::interactive::RoutedEvent,
        layout: &Self::Layout,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<DataTableEvent> {
        use crate::a11y::A11yAction;
        use crate::event::MouseButton;
        use crate::interactive::{PointerKind, RoutedEvent};
        use crate::Handled;

        // An in-progress edit is anchored to `self.current_idx`/
        // `state.cursor_col` (see `Self::handle_key_editing`'s own doc) —
        // a pointer gesture that moved either one out from under it
        // without first committing or cancelling would leave the painted
        // editor and the edit buffer describing different cells. Unlike
        // `CellGrid`, this edit session has no pointer-based caret
        // placement of its own (`Self::edit_changed`'s doc), so every
        // pointer/wheel/assistive-action gesture is simply inert while
        // editing; only the key that reaches `Self::handle_key_editing`
        // through `Self::handle_key` below can move, commit or cancel it.
        if self.editing.is_some() {
            return match event {
                RoutedEvent::Key(key_event) => self.handle_key(state, key_event, layout, cx),
                RoutedEvent::Pointer { .. }
                | RoutedEvent::Wheel { .. }
                | RoutedEvent::Action(_) => Handled::Consumed,
                _ => Handled::Ignored,
            };
        }

        let total = layout.total_rows;
        let hit = |local: &crate::event::Point| {
            layout
                .layout
                .hit_test(local.x, local.y, layout.scroll_offset, total)
        };
        let abs = |local: &crate::event::Point| {
            crate::event::Point::new(local.x + layout.area.x, local.y + layout.area.y)
        };
        match event {
            RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Left),
                local,
                mods,
                ..
            } => {
                cx.request_focus(None);
                match hit(local) {
                    DataTableHit::Scrollbar => {
                        self.handle_scrollbar_press(state, *local, layout, cx)
                    }
                    DataTableHit::HeaderDivider { col } => {
                        state.resize = Some(ColumnResizeDrag {
                            col,
                            base: layout.layout.clone(),
                            overrides: self.column_overrides.clone(),
                        });
                        cx.capture_pointer();
                        Handled::Consumed
                    }
                    DataTableHit::Header { col } => {
                        Handled::Event(DataTableEvent::HeaderClicked { col })
                    }
                    DataTableHit::Row { idx } => self.handle_row_press(
                        state,
                        idx,
                        layout.layout.column_hit(local.x),
                        MouseButton::Left,
                        *mods,
                        abs(local),
                        cx,
                    ),
                    DataTableHit::Footer | DataTableHit::Empty => Handled::Consumed,
                }
            }
            RoutedEvent::Pointer {
                kind: PointerKind::DoubleClick(MouseButton::Left),
                local,
                ..
            } => match hit(local) {
                DataTableHit::Row { idx } => {
                    // The single press `DoubleClickDetector` folds this
                    // `DoubleClick` out of already requested focus through
                    // this same table's `Down(Left)` arm above — a no-op
                    // here in that case. A caller that synthesises
                    // `DoubleClick` directly with no preceding press (a
                    // test driver, a backend with no detector of its own)
                    // still needs it: without focus, the Enter/Tab/Escape
                    // that follow `start_click_edit`'s own seeded edit
                    // below never reach this widget's `handle` at all.
                    cx.request_focus(None);
                    let col = layout.layout.column_hit(local.x);
                    self.focus_column(state, col, cx);
                    self.start_click_edit(state, idx, col, local.x, layout, cx);
                    Handled::Event(DataTableEvent::RowDoubleClicked { idx })
                }
                _ => Handled::Ignored,
            },
            RoutedEvent::Pointer {
                kind: PointerKind::Down(button),
                local,
                mods,
                ..
            } => match hit(local) {
                DataTableHit::Row { idx } => self.handle_row_press(
                    state,
                    idx,
                    layout.layout.column_hit(local.x),
                    *button,
                    *mods,
                    abs(local),
                    cx,
                ),
                DataTableHit::Header { col } if *button == MouseButton::Right => {
                    Handled::Event(DataTableEvent::HeaderContextMenuRequested {
                        col,
                        position: abs(local),
                    })
                }
                _ => Handled::Ignored,
            },
            RoutedEvent::Pointer {
                kind: PointerKind::Move,
                local,
                ..
            } if state.resize.is_some() || state.thumb.is_some() => {
                if let Some(drag) = &state.resize {
                    let overrides = drag.base.drag_divider(
                        &drag.overrides,
                        drag.col,
                        local.x,
                        MIN_RESIZE_WIDTH,
                    );
                    return Handled::Event(DataTableEvent::ColumnResized {
                        col: drag.col,
                        overrides,
                    });
                }
                match state.thumb.as_ref().and_then(|t| t.offset_at(local.y)) {
                    Some(offset) => self.scroll_to(state, layout, offset.round() as usize),
                    None => Handled::Consumed,
                }
            }
            RoutedEvent::Pointer {
                kind: PointerKind::Up(MouseButton::Left),
                ..
            } if state.resize.is_some() || state.thumb.is_some() => {
                state.resize = None;
                state.thumb = None;
                cx.release_pointer();
                Handled::Consumed
            }
            RoutedEvent::Wheel { dy, .. } => {
                let rows = crate::primitives::scrollbar::wheel_row_delta(*dy, 1.0);
                let target = crate::primitives::scrollbar::scroll_by_clamped(
                    layout.scroll_offset.min(self.max_scroll(layout)),
                    rows,
                    self.max_scroll(layout),
                );
                self.scroll_to(state, layout, target)
            }
            RoutedEvent::Key(key_event) => self.handle_key(state, key_event, layout, cx),
            RoutedEvent::Action(A11yAction::Click) => match self.resolved(state).0 {
                Some(idx) if idx < total => Handled::Event(DataTableEvent::RowActivated { idx }),
                _ => Handled::Ignored,
            },
            _ => Handled::Ignored,
        }
    }

    /// A selection the app moved (a new descriptor `selected_idx`) that
    /// lies outside the viewport scrolls into view, the way a selection
    /// the table's own keys moved does — so an app that owns the
    /// selection but leaves the scroll to the table keeps its selection
    /// visible.
    fn settle(&self, state: &mut DataTableState, layout: &DataTablePrimitiveLayout) -> bool {
        if state.followed_selection == Some(self.selected_idx) {
            return false;
        }
        state.followed_selection = Some(self.selected_idx);
        let Some(row) = self.selected_idx else {
            return false;
        };
        if state.selected.get(&self.selected_idx) != Some(row) || row >= self.row_count() {
            return false;
        }
        state
            .scroll
            .follow_selection(self.scroll_offset, Self::page_rows(layout), row)
    }

    /// A windowed table asks for the rows around its viewport once it
    /// scrolls outside the loaded slice — see
    /// [`crate::behaviour::row_window::RowsRequestLatch`].
    fn data_requested(
        &self,
        state: &mut DataTableState,
        layout: &DataTablePrimitiveLayout,
    ) -> Option<crate::UiEvent> {
        let window = layout.window.as_ref()?;
        state.rows_requested.request(
            self.id,
            window.window(),
            window.loaded.1,
            window.scroll,
            window.viewport_rows,
        )
    }

    /// This widget scrolled so `row` is its first visible row.
    fn scrolled_to_row(&self, row: usize) -> Option<Self> {
        Some(Self {
            scroll_offset: row,
            ..self.clone()
        })
    }

    fn state_summary(&self, state: &DataTableState) -> crate::interactive::StateSummary {
        let (selected, scroll) = self.resolved(state);
        crate::interactive::StateSummary::scroll(scroll).with_selected_idx(selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::StyledText;

    /// A selection the app moves below the viewport scrolls into view
    /// through `settle`, once per new selection.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn settle_scrolls_a_selection_the_app_moved_into_view_once() {
        use crate::interactive::Interactive;
        use crate::primitive::{LayoutCtx, Primitive};
        let mut table = make_table(2, 100);
        table.selected_idx = Some(70);
        let mut state = DataTableState::default();
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let layout = Primitive::layout(&table, &ctx, Rect::new(0.0, 0.0, 30.0, 10.0));
        assert!(Interactive::settle(&table, &mut state, &layout));
        let scroll = table.live(Some(&state)).scroll_offset;
        let rows = layout.layout.visible_rows.max(1);
        assert!(scroll <= 70 && 70 < scroll + rows, "{scroll}");
        assert!(!Interactive::settle(&table, &mut state, &layout));
    }

    /// On a pixel layout (`char_width` 8) a `cell_padding_x` of 8 insets
    /// text by 8 layout units, as `TablePaintCtx::content_rect` paints
    /// it, so a click three glyphs past the text start lands at caret 3.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn click_offset_subtracts_pixel_padding_in_layout_units() {
        use crate::primitive::{LayoutCtx, Primitive};
        let mut table = make_table(1, 3);
        table.cell_padding_x = Some(8.0);
        let ctx = LayoutCtx::new(16.0, 8.0, false);
        let layout = Primitive::layout(&table, &ctx, Rect::new(0.0, 0.0, 400.0, 100.0));
        let col_x = layout.layout.columns[0].x + layout.layout.inset_x;
        let text = "abcdefgh";
        let x = col_x + 8.0 + 3.0 * 8.0 + 1.0;
        assert_eq!(table.click_offset(&layout, 0, x, text), 3);
        assert_eq!(table.click_offset(&layout, 0, col_x + 2.0, text), 0);
    }

    /// `row_height` overrides the pixel-backend row/header pitch — the
    /// header height scales with it (`* 1.2`, the same ratio the
    /// unscaled default uses) — and has no effect at all on a cell-grid
    /// (TUI) `LayoutCtx`, where every row is architecturally one cell.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn row_height_overrides_pixel_pitch_and_is_a_tui_no_op() {
        use crate::primitive::{LayoutCtx, Primitive};
        let mut table = make_table(1, 5);
        let rect = Rect::new(0.0, 0.0, 30.0, 100.0);

        let pixel_ctx = LayoutCtx::new(16.0, 8.0, false);
        let default_layout = Primitive::layout(&table, &pixel_ctx, rect);
        table.row_height = Some(40.0);
        let overridden_layout = Primitive::layout(&table, &pixel_ctx, rect);
        assert_eq!(overridden_layout.layout.row_height, 40.0);
        assert!((overridden_layout.layout.header_height - 48.0).abs() < 0.01);
        assert_ne!(
            overridden_layout.layout.row_height,
            default_layout.layout.row_height
        );

        #[cfg(feature = "tui")]
        {
            let cell_ctx = LayoutCtx::new(1.0, 1.0, false);
            let cell_default = Primitive::layout(&table, &cell_ctx, rect);
            table.row_height = None;
            let cell_no_override = Primitive::layout(&table, &cell_ctx, rect);
            assert_eq!(
                cell_default.layout.row_height, cell_no_override.layout.row_height,
                "row_height must not affect a cell-grid LayoutCtx"
            );
        }
    }

    /// `Primitive::measure`'s content height reserves the header row plus
    /// every data row, on both a cell-grid and a pixel `LayoutCtx` — not
    /// just `row_count()` rows, which is one row short of what
    /// `Primitive::layout` then actually lays out (the header eats one of
    /// the rows `measure` advertised, clipping the last data row).
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn measure_reserves_header_plus_every_data_row() {
        use crate::primitive::{LayoutCtx, Primitive, Size};
        let table = make_table(1, 2);
        let avail = Size::new(30.0, 0.0);

        #[cfg(feature = "tui")]
        {
            let cell_ctx = LayoutCtx::new(1.0, 1.0, false);
            let natural = Primitive::measure(&table, &cell_ctx, avail);
            // 1 header row + 2 data rows, one cell each.
            assert_eq!(natural.height, Some(3.0));

            // A container that sizes the table to exactly this height must
            // then lay out both data rows, not just the first.
            let rect = Rect::new(0.0, 0.0, 30.0, natural.height.unwrap());
            let layout = Primitive::layout(&table, &cell_ctx, rect);
            assert!(
                layout.layout.visible_rows >= 2,
                "content-sized height must fit every data row, got visible_rows={}",
                layout.layout.visible_rows
            );
        }

        let pixel_ctx = LayoutCtx::new(16.0, 8.0, false);
        let natural = Primitive::measure(&table, &pixel_ctx, avail);
        let header_height = (16.0_f32 * 1.2).round();
        assert_eq!(natural.height, Some(header_height + 2.0 * 16.0));
    }

    fn make_table(ncols: usize, nrows: usize) -> DataTable {
        let columns: Vec<Column> = (0..ncols)
            .map(|i| Column {
                detail: None,
                title: format!("Col{i}"),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            })
            .collect();
        let rows: Vec<DataRow> = (0..nrows)
            .map(|r| DataRow {
                cells: (0..ncols)
                    .map(|c| StyledText::plain(format!("r{r}c{c}")))
                    .collect(),
                decoration: Decoration::Normal,
            })
            .collect();
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("test"),
            columns,
            rows,
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    #[test]
    fn effective_scroll_offset_falls_back_to_scroll_offset_when_scroll_px_is_none() {
        let mut table = make_table(2, 50);
        table.scroll_offset = 7;
        assert_eq!(table.effective_scroll_offset(22.0, None), 7);
        assert_eq!(table.scroll_sub_row_px(22.0, None), 0.0);
    }

    #[test]
    fn effective_scroll_offset_prefers_scroll_px_and_exposes_the_sub_row_remainder() {
        let mut table = make_table(2, 50);
        table.scroll_offset = 7; // stale, overridden by scroll_px
        let scroll_px = Some(33.0); // 1.5 rows deep at a 22px row height
        assert_eq!(table.effective_scroll_offset(22.0, scroll_px), 1);
        assert!((table.scroll_sub_row_px(22.0, scroll_px) - 11.0).abs() < 0.001);
    }

    #[test]
    fn effective_scroll_offset_quantises_to_whole_rows_on_a_cell_grid() {
        // TUI's row_height is 1.0 cell: a fractional scroll_px still
        // resolves to a whole row, with no sub-row remainder read.
        let table = make_table(2, 50);
        assert_eq!(table.effective_scroll_offset(1.0, Some(3.7)), 3);
    }

    #[test]
    fn flex_columns_share_space_equally() {
        let table = make_table(4, 0);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(10.0));
        assert_eq!(layout.columns.len(), 4);
        for rc in &layout.columns {
            assert!(
                (rc.width - 20.0).abs() < 0.01,
                "expected 20.0, got {}",
                rc.width
            );
        }
        assert!((layout.columns[0].x - 0.0).abs() < 0.01);
        assert!((layout.columns[1].x - 20.0).abs() < 0.01);
        assert!((layout.columns[2].x - 40.0).abs() < 0.01);
        assert!((layout.columns[3].x - 60.0).abs() < 0.01);
    }

    #[test]
    fn fixed_column_takes_exact_width() {
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::FixedCells(10.0);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!((layout.columns[0].width - 10.0).abs() < 0.01);
        // Remaining 70 split between 2 flex columns
        assert!((layout.columns[1].width - 35.0).abs() < 0.01);
        assert!((layout.columns[2].width - 35.0).abs() < 0.01);
    }

    #[test]
    fn native_width_is_the_number_in_each_backends_own_unit() {
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::Native(12.0);
        let cells = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(80.0));
        assert_eq!(cells.columns[0].width, 12.0);
        let px = table.layout(800.0, 400.0, 16.0, 19.0, 0.0, |_| ColumnMeasure::new(80.0));
        assert_eq!(px.columns[0].width, 12.0);
    }

    /// `FixedCells(10.0)` on a cell-grid backend (`row_height <= 1.5`) is
    /// exactly 10 native units — unaffected by the measurer, which a
    /// cell-grid backend always drives with a character-count closure
    /// anyway (see `paint_cells::cell_data_table_layout`). Column 0 is not
    /// the last column, so pass 4's "stretch the last column to fill the
    /// viewport" never masks its declared width with the leftover space.
    #[test]
    fn fixed_cells_resolves_to_exact_cell_count_on_a_cell_grid_backend() {
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::FixedCells(10.0);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!((layout.columns[0].width - 10.0).abs() < 0.01);
    }

    /// `FixedCells(10.0)` on a pixel backend (`row_height > 1.5`) scales up
    /// by the measurer's own average glyph width — measured once via the
    /// `TAB_CELL_WIDTH_SAMPLE` sample string — instead of being read as 10
    /// raw pixels. Here every glyph measures 4.0 wide, so the column comes
    /// out to 40.0: the same ~10-glyph-wide column a cell-grid backend
    /// paints at `FixedCells(10.0) == 10.0` native units, not a 10-pixel
    /// sliver.
    #[test]
    fn fixed_cells_scales_by_measured_glyph_width_on_a_pixel_backend() {
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::FixedCells(10.0);
        let layout = table.layout(800.0, 20.0, 18.0, 18.0, 0.0, |col| {
            ColumnMeasure::new(col.title.chars().count() as f32 * 4.0)
        });
        assert!(
            (layout.columns[0].width - 40.0).abs() < 0.01,
            "expected 40.0 (10 cells * 4.0 px/glyph), got {}",
            layout.columns[0].width
        );
    }

    /// `FixedPx(80.0)` on a pixel backend is exactly 80.0 native units
    /// (already pixels) — the measurer is never consulted.
    #[test]
    fn fixed_px_passes_through_unchanged_on_a_pixel_backend() {
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::FixedPx(80.0);
        let layout = table.layout(800.0, 20.0, 18.0, 18.0, 0.0, |_| {
            panic!("FixedPx must never consult the measurer")
        });
        assert!((layout.columns[0].width - 80.0).abs() < 0.01);
    }

    /// `FixedPx(80.0)` on a cell-grid backend degrades to cells via the
    /// nominal 8px-per-cell estimate: `80.0 / 8.0 == 10.0` cells — the same
    /// nominal cell count [`fixed_cells_resolves_to_exact_cell_count_on_a_cell_grid_backend`]
    /// declares directly.
    #[test]
    fn fixed_px_degrades_to_nominal_cells_on_a_cell_grid_backend() {
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::FixedPx(80.0);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| {
            panic!("FixedPx must never consult the measurer")
        });
        assert!((layout.columns[0].width - 10.0).abs() < 0.01);
    }

    #[test]
    fn content_column_clamps_to_min_max() {
        let mut table = make_table(2, 0);
        table.columns[0].width = ColumnWidth::Content {
            min: 5.0,
            max: 15.0,
        };
        // Measure returns 3.0, which is below min → clamped to 5.0
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(3.0));
        assert!((layout.columns[0].width - 5.0).abs() < 0.01);

        // Measure returns 20.0, which is above max → clamped to 15.0
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(20.0));
        assert!((layout.columns[0].width - 15.0).abs() < 0.01);
    }

    /// A `Content` column whose cells are wider than its header title
    /// resolves to the widest cell's measured width, not the title's.
    // These three tests use a two-column table and assert on column 0, not
    // column 1 — resolve_columns's own "pass 4" always grows the *last*
    // column to fill any leftover viewport width (see its doc comment), so
    // asserting on a sole/last `Content` column would be measuring that
    // fill behaviour instead of `Content`'s own sizing.

    #[test]
    fn content_column_measures_its_widest_cell_not_just_the_header() {
        let mut table = make_table(2, 0);
        table.columns[0].title = "ID".to_string();
        table.rows = vec![
            DataRow {
                cells: vec![StyledText::plain("x")],
                decoration: Decoration::Normal,
            },
            DataRow {
                cells: vec![StyledText::plain("a-much-longer-value")],
                decoration: Decoration::Normal,
            },
        ];
        table.columns[0].width = ColumnWidth::Content {
            min: 0.0,
            max: 100.0,
        };
        // A char-counting measurer, applied identically to the header
        // title and to each sampled cell's text.
        let layout = table.layout(200.0, 20.0, 1.0, 1.0, 0.0, |col| {
            ColumnMeasure::new(col.title.chars().count() as f32)
        });
        assert!(
            (layout.columns[0].width - "a-much-longer-value".len() as f32).abs() < 0.01,
            "{:?}",
            layout.columns[0]
        );
    }

    /// A `Content` column whose title is the widest thing it has — every
    /// cell shorter than it — still sizes to the title, exactly like
    /// before cells were measured at all.
    #[test]
    fn content_column_sizes_to_its_header_when_the_header_is_widest() {
        let mut table = make_table(2, 0);
        table.columns[0].title = "A Fairly Long Header".to_string();
        table.rows = vec![DataRow {
            cells: vec![StyledText::plain("x")],
            decoration: Decoration::Normal,
        }];
        table.columns[0].width = ColumnWidth::Content {
            min: 0.0,
            max: 100.0,
        };
        let layout = table.layout(200.0, 20.0, 1.0, 1.0, 0.0, |col| {
            ColumnMeasure::new(col.title.chars().count() as f32)
        });
        assert!(
            (layout.columns[0].width - "A Fairly Long Header".len() as f32).abs() < 0.01,
            "{:?}",
            layout.columns[0]
        );
    }

    /// A `Content` column with a header `detail` resolves to the width
    /// of `title` + a space + `detail` — the same combined text
    /// `native_surface_paint::paint_header`/`paint_cells::draw_header`
    /// paint — not `title` alone. Mirrors the measurer every real
    /// backend supplies (`layout_metrics::header_width`,
    /// `paint_cells::header_cell_width`): a char-counting one applied to
    /// `title` and, when present, `detail`.
    #[test]
    fn content_column_with_detail_measures_title_plus_space_plus_detail() {
        let mut table = make_table(2, 0);
        table.columns[0].title = "id".to_string();
        table.columns[0].detail = Some("INTEGER".to_string());
        table.columns[0].width = ColumnWidth::Content {
            min: 0.0,
            max: 100.0,
        };
        let measure = |col: &Column| {
            let title_w = col.title.chars().count() as f32;
            ColumnMeasure::new(match &col.detail {
                Some(detail) => title_w + 1.0 + detail.chars().count() as f32,
                None => title_w,
            })
        };
        let layout = table.layout(200.0, 20.0, 1.0, 1.0, 0.0, measure);
        // "id" (2) + " " (1) + "INTEGER" (7) == 10.
        assert!(
            (layout.columns[0].width - 10.0).abs() < 0.01,
            "{:?}",
            layout.columns[0]
        );
    }

    /// `min`/`max` still clamp a `Content` column once its cells are
    /// measured too — a cell far wider than `max` is clamped down, same
    /// as an over-wide header already was.
    #[test]
    fn content_column_with_cells_still_clamps_to_min_max() {
        let mut table = make_table(2, 0);
        table.columns[0].title = "ID".to_string();
        table.rows = vec![DataRow {
            cells: vec![StyledText::plain("a-value-much-wider-than-max")],
            decoration: Decoration::Normal,
        }];
        table.columns[0].width = ColumnWidth::Content { min: 0.0, max: 6.0 };
        let layout = table.layout(200.0, 20.0, 1.0, 1.0, 0.0, |col| {
            ColumnMeasure::new(col.title.chars().count() as f32)
        });
        assert!(
            (layout.columns[0].width - 6.0).abs() < 0.01,
            "{:?}",
            layout.columns[0]
        );
    }

    /// `cell_padding_x` grows a `Content` column's resolved width by
    /// `2.0 * padding` so a table that starts padding its cells doesn't
    /// regress an auto-sized column into ellipsis for text that used to
    /// fit it exactly.
    #[test]
    fn cell_padding_x_grows_a_content_columns_resolved_width() {
        let mut table = make_table(2, 0);
        table.columns[0].width = ColumnWidth::Content {
            min: 0.0,
            max: 100.0,
        };
        let unpadded = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(10.0));
        table.cell_padding_x = Some(3.0);
        let padded = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(10.0));
        assert!(
            (padded.columns[0].width - (unpadded.columns[0].width + 6.0)).abs() < 0.01,
            "padded={:?} unpadded={:?}",
            padded.columns[0],
            unpadded.columns[0]
        );
    }

    /// A negative `cell_padding_x` is clamped to `0.0`, matching
    /// `min_total_width`/every other geometry field's "garbage in, inert
    /// out" convention rather than growing a column or inverting text.
    #[test]
    fn cell_padding_x_negative_is_clamped_to_zero() {
        let mut table = make_table(1, 0);
        table.cell_padding_x = Some(-5.0);
        assert_eq!(table.padding_x(), 0.0);
    }

    #[test]
    fn visible_rows_computed_from_body_height() {
        let table = make_table(2, 100);
        let layout = table.layout(80.0, 25.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // Body = 25 - 1 = 24 rows
        assert_eq!(layout.visible_rows, 24);
    }

    #[test]
    fn hit_test_header() {
        let table = make_table(3, 10);
        let layout = table.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // Columns are 30px each. Click in header row at x=45 → col 1
        assert_eq!(
            layout.hit_test(45.0, 0.5, 0, 10),
            DataTableHit::Header { col: 1 }
        );
    }

    #[test]
    fn hit_test_row() {
        let table = make_table(3, 10);
        let layout = table.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // Click in body at y=3.5 (row 2 after 1.0 header), scroll_offset=0 → row 2
        assert_eq!(
            layout.hit_test(10.0, 3.5, 0, 10),
            DataTableHit::Row { idx: 2 }
        );
        // With scroll_offset=5 → row 7
        assert_eq!(
            layout.hit_test(10.0, 3.5, 5, 10),
            DataTableHit::Row { idx: 7 }
        );
    }

    #[test]
    fn hit_test_empty_below_rows() {
        let table = make_table(2, 3);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // 3 rows + 1 header = 4 rows of content. Click at y=10 → empty
        assert_eq!(layout.hit_test(10.0, 10.0, 0, 3), DataTableHit::Empty);
    }

    #[test]
    fn hit_test_outside_viewport() {
        let table = make_table(2, 10);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert_eq!(layout.hit_test(-1.0, 5.0, 0, 10), DataTableHit::Empty);
        assert_eq!(layout.hit_test(5.0, -1.0, 0, 10), DataTableHit::Empty);
        assert_eq!(layout.hit_test(80.0, 5.0, 0, 10), DataTableHit::Empty);
        assert_eq!(layout.hit_test(5.0, 20.0, 0, 10), DataTableHit::Empty);
    }

    #[test]
    fn weighted_flex_distributes_proportionally() {
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::Flex(1.0);
        table.columns[1].width = ColumnWidth::Flex(2.0);
        table.columns[2].width = ColumnWidth::Flex(1.0);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!((layout.columns[0].width - 20.0).abs() < 0.01);
        assert!((layout.columns[1].width - 40.0).abs() < 0.01);
        assert!((layout.columns[2].width - 20.0).abs() < 0.01);
    }

    // ── Divider drag: a column override on a Flex-declared column ──────

    /// A column override on a `Flex`-declared column must win outright —
    /// pass 2's flex redistribution must not re-derive (and clobber) a
    /// width pass 1 already resolved from the override. This is the
    /// direct regression test for the root cause: before the fix, pass 2
    /// matched on `col.width` (the column's original declared strategy)
    /// with no check for an active override, so an overridden `Flex`
    /// column's width was silently overwritten by a bogus share.
    #[test]
    fn override_on_flex_column_is_not_clobbered_by_flex_redistribution() {
        // Three equal-weight Flex columns, matching the pattern of a
        // trailing pair of text columns with one more before them —
        // dragging the divider before the last column overrides the
        // *second* column (index 1).
        let table = make_table(3, 0);
        let mut overrides = vec![None; 3];
        overrides[1] = Some(45.0_f32);
        let layout = table.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!(
            (layout.columns[1].width - 30.0).abs() < 0.01,
            "sanity: unoverridden layout gives each Flex(1.0) column an equal 30.0 share"
        );

        let mut table = table;
        table.column_overrides = overrides;
        let layout = table.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!(
            (layout.columns[1].width - 45.0).abs() < 0.01,
            "override should win outright, not get re-derived by flex redistribution: \
             expected 45.0, got {}",
            layout.columns[1].width
        );
    }

    /// The literal reported symptom: dragging the divider immediately
    /// before the last column must widen that column when the override
    /// grows and narrow it when the override shrinks — the same
    /// direction as every other divider, never inverted.
    #[test]
    fn divider_before_last_column_resizes_in_drag_direction() {
        let table = make_table(3, 0);
        let baseline = table.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        let baseline_w = baseline.columns[1].width;

        let mut widen = table.clone();
        widen.column_overrides = vec![None, Some(baseline_w + 20.0), None];
        let widen_layout = widen.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let mut narrow = table.clone();
        narrow.column_overrides = vec![None, Some((baseline_w - 20.0).max(1.0)), None];
        let narrow_layout = narrow.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        assert!(
            widen_layout.columns[1].width > baseline_w,
            "dragging the divider right (larger override) must widen the column: \
             baseline={baseline_w}, widened={}",
            widen_layout.columns[1].width
        );
        assert!(
            narrow_layout.columns[1].width < baseline_w,
            "dragging the divider left (smaller override) must narrow the column: \
             baseline={baseline_w}, narrowed={}",
            narrow_layout.columns[1].width
        );
    }

    // ── Divider drag: the rightmost column absorbs slack, then overflow ──

    /// Builds a table with 3 `Flex` columns (weights 3.0, 1.5, 0.5) then one
    /// `FixedCells(10.0)` — the shape used in divider-drag tests below.
    fn make_sample_shaped_table() -> DataTable {
        let mut table = make_table(4, 0);
        table.columns[0].width = ColumnWidth::Flex(3.0);
        table.columns[1].width = ColumnWidth::Flex(1.5);
        table.columns[2].width = ColumnWidth::Flex(0.5);
        table.columns[3].width = ColumnWidth::FixedCells(10.0);
        table
    }

    #[test]
    fn drag_divider_moves_only_the_two_columns_it_separates() {
        let table = make_sample_shaped_table();
        let baseline = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        // Grab the divider between col 2 and col 3 and drag it right by 5
        // units — comfortably within col 3's room above its floor, so this
        // stays in the pair-resize regime.
        let pointer_x = baseline.columns[2].x + baseline.columns[2].width + 5.0;
        let overrides = baseline.drag_divider(&[], 2, pointer_x, 4.0);

        let mut dragged = table.clone();
        dragged.column_overrides = overrides;
        let after = dragged.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        // Columns 0 and 1 (Name, Status) are untouched by a divider that
        // doesn't border them: byte-identical x *and* width.
        assert_eq!(
            baseline.columns[0], after.columns[0],
            "column 0 must be untouched"
        );
        assert_eq!(
            baseline.columns[1], after.columns[1],
            "column 1 must be untouched"
        );

        // The dragged column's own left edge doesn't move — only the
        // grabbed boundary (its right edge) does.
        assert_eq!(
            baseline.columns[2].x, after.columns[2].x,
            "dragged column's left edge must not move"
        );
        assert!(
            after.columns[2].width > baseline.columns[2].width,
            "dragging the divider right must widen the column to its left"
        );

        // The pair's combined width is conserved — the drag redistributes
        // width between col 2 and col 3, it doesn't change the total.
        let baseline_pair = baseline.columns[2].width + baseline.columns[3].width;
        let after_pair = after.columns[2].width + after.columns[3].width;
        assert!(
            (baseline_pair - after_pair).abs() < 0.01,
            "pair's combined width must be conserved: before={baseline_pair}, after={after_pair}"
        );
    }

    #[test]
    fn drag_divider_result_is_independent_of_prior_drag_history() {
        let table = make_sample_shaped_table();
        let fresh = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        // Scenario A: drag divider 2 (Age | Restarts) by +15 from a
        // never-touched table.
        let a_pointer = fresh.columns[2].x + fresh.columns[2].width + 15.0;
        let a_overrides = fresh.drag_divider(&[], 2, a_pointer, 4.0);
        let mut a_table = table.clone();
        a_table.column_overrides = a_overrides;
        let a_after = a_table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        let a_delta = a_after.columns[2].width - fresh.columns[2].width;

        // Scenario B: first drag divider 0 (Name | Status) by some
        // unrelated amount, *then* drag divider 2 by the same +15.
        let b_pointer0 = fresh.columns[0].x + fresh.columns[0].width - 8.0;
        let b_overrides0 = fresh.drag_divider(&[], 0, b_pointer0, 4.0);
        let mut b_table0 = table.clone();
        b_table0.column_overrides = b_overrides0;
        let b_mid = b_table0.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let b_pointer2 = b_mid.columns[2].x + b_mid.columns[2].width + 15.0;
        let b_overrides2 = b_mid.drag_divider(&b_table0.column_overrides, 2, b_pointer2, 4.0);
        let mut b_table2 = table.clone();
        b_table2.column_overrides = b_overrides2;
        let b_after = b_table2.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        let b_delta = b_after.columns[2].width - b_mid.columns[2].width;

        assert!(
            (a_delta - b_delta).abs() < 0.01,
            "the same +15 divider-2 drag must produce the same width delta \
             regardless of whether divider 0 was dragged first: \
             a_delta={a_delta}, b_delta={b_delta}"
        );
    }

    /// Since every divider now shares the same last-column dance partner,
    /// dragging divider X, then a different divider Y, then X again
    /// (re-settling X back to its own target) must land on the same final
    /// layout as simply dragging Y then X once each in that order. Each
    /// drag targets a fixed *resolved width*, re-deriving its pointer_x from
    /// wherever that divider's current `x` happens to be (since dragging X
    /// shifts every column after it) — exactly how a real screen-relative
    /// drag behaves.
    #[test]
    fn drag_divider_redundant_replay_matches_the_equivalent_clean_order() {
        let table = make_sample_shaped_table();
        let fresh = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        // Comfortably inside col 3's 6.0 units of room even combined, so
        // neither drag below ever hits the floor and this stays a clean
        // linear-regime comparison.
        let target_x_width = fresh.columns[0].width + 1.0;
        let target_y_width = fresh.columns[1].width + 1.0;

        // drag_to: drag divider `col` (against the layout `on`'s current
        // state) until its resolved width becomes `target_width`.
        fn drag_to(
            on: &DataTableLayout,
            overrides: &[Option<f32>],
            col: usize,
            target_width: f32,
        ) -> Vec<Option<f32>> {
            let pointer_x = on.columns[col].x + target_width;
            on.drag_divider(overrides, col, pointer_x, 4.0)
        }

        // Sequence 1: X, then Y, then X again (the redundant replay).
        let mut seq1 = table.clone();
        let ov = drag_to(&fresh, &[], 0, target_x_width);
        seq1.column_overrides = ov;
        let after_x = seq1.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let ov = drag_to(&after_x, &seq1.column_overrides, 1, target_y_width);
        seq1.column_overrides = ov;
        let after_y = seq1.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let ov = drag_to(&after_y, &seq1.column_overrides, 0, target_x_width);
        seq1.column_overrides = ov;
        let seq1_final = seq1.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        // Sequence 2: Y, then X — the equivalent clean order, no replay.
        let mut seq2 = table.clone();
        let ov = drag_to(&fresh, &[], 1, target_y_width);
        seq2.column_overrides = ov;
        let after_y2 = seq2.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let ov = drag_to(&after_y2, &seq2.column_overrides, 0, target_x_width);
        seq2.column_overrides = ov;
        let seq2_final = seq2.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        for i in 0..seq1_final.columns.len() {
            assert!(
                (seq1_final.columns[i].width - seq2_final.columns[i].width).abs() < 0.01,
                "column {i} must match between [X, Y, X-again] and [Y, X]: \
                 seq1={}, seq2={}",
                seq1_final.columns[i].width,
                seq2_final.columns[i].width
            );
        }
    }

    #[test]
    fn drag_divider_stops_at_minimum_without_displacing_other_columns() {
        let table = make_sample_shaped_table();
        let baseline = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        // Drag divider 2 far left — an enormous negative pointer offset —
        // trying to shrink col 2 to nothing and hand everything to col 3.
        let overrides = baseline.drag_divider(&[], 2, -1000.0, 4.0);
        let mut dragged = table.clone();
        dragged.column_overrides = overrides;
        let after = dragged.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        assert!(
            (after.columns[2].width - 4.0).abs() < 0.01,
            "col 2 should stop at its 4.0 minimum, got {}",
            after.columns[2].width
        );
        // The freed space all goes to col 3 (the other half of the
        // pair) — never to unrelated columns.
        assert_eq!(baseline.columns[0], after.columns[0]);
        assert_eq!(baseline.columns[1], after.columns[1]);
        let pair_total = baseline.columns[2].width + baseline.columns[3].width;
        assert!((after.columns[3].width - (pair_total - 4.0)).abs() < 0.01);
    }

    // ── Divider drag: rightmost column absorbs the slack ───────────────

    #[test]
    fn drag_divider_widen_takes_slack_from_the_last_column_not_the_neighbour() {
        // Drag the *first* divider (col 0 | col 1) — its right-hand
        // neighbour (col 1) has plenty of room, so a pair-resize model
        // would have eaten it. The implementation says the slack instead
        // comes from the *last* column (col 3), leaving col 1 and col 2
        // unchanged in width.
        let table = make_sample_shaped_table();
        let baseline = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        // col 3 starts at 10.0 with a 4.0 floor: 6.0 units of room.
        // Widen by 4.0 — comfortably inside that room, no overflow.
        let pointer_x = baseline.columns[0].x + baseline.columns[0].width + 4.0;
        let overrides = baseline.drag_divider(&[], 0, pointer_x, 4.0);

        let mut dragged = table.clone();
        dragged.column_overrides = overrides;
        let after = dragged.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        assert!(
            (after.columns[0].width - (baseline.columns[0].width + 4.0)).abs() < 0.01,
            "col 0 should widen by exactly 4.0, got {}",
            after.columns[0].width
        );
        assert!(
            (after.columns[3].width - (baseline.columns[3].width - 4.0)).abs() < 0.01,
            "col 3 (the last column) should absorb the 4.0, got {}",
            after.columns[3].width
        );
        assert!(
            (after.columns[1].width - baseline.columns[1].width).abs() < 0.01,
            "col 1 sits strictly between the dragged column and the last one — untouched"
        );
        assert!(
            (after.columns[2].width - baseline.columns[2].width).abs() < 0.01,
            "col 2 sits strictly between the dragged column and the last one — untouched"
        );
        let baseline_total: f32 = baseline.columns.iter().map(|c| c.width).sum();
        let after_total: f32 = after.columns.iter().map(|c| c.width).sum();
        assert!(
            (baseline_total - after_total).abs() < 0.01,
            "total content width must stay constant while the last column has room: \
             before={baseline_total}, after={after_total}"
        );
        assert!(
            after.h_scrollbar_height == 0.0 && after.content_width <= after.viewport_width + 0.5,
            "no overflow yet — the last column still had room"
        );
    }

    #[test]
    fn drag_divider_shrink_returns_slack_to_the_last_column_not_the_neighbour() {
        // The mirror of the widen case above: shrinking col 0 gives its
        // freed width straight to col 3, not col 1.
        let table = make_sample_shaped_table();
        let baseline = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let pointer_x = baseline.columns[0].x + baseline.columns[0].width - 4.0;
        let overrides = baseline.drag_divider(&[], 0, pointer_x, 4.0);

        let mut dragged = table.clone();
        dragged.column_overrides = overrides;
        let after = dragged.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        assert!(
            (after.columns[0].width - (baseline.columns[0].width - 4.0)).abs() < 0.01,
            "col 0 should narrow by exactly 4.0, got {}",
            after.columns[0].width
        );
        assert!(
            (after.columns[3].width - (baseline.columns[3].width + 4.0)).abs() < 0.01,
            "col 3 (the last column) should grow by the freed 4.0, got {}",
            after.columns[3].width
        );
        assert!(
            (after.columns[1].width - baseline.columns[1].width).abs() < 0.01,
            "col 1 sits strictly between the dragged column and the last one — untouched"
        );
        assert!(
            (after.columns[2].width - baseline.columns[2].width).abs() < 0.01,
            "col 2 sits strictly between the dragged column and the last one — untouched"
        );
        let baseline_total: f32 = baseline.columns.iter().map(|c| c.width).sum();
        let after_total: f32 = after.columns.iter().map(|c| c.width).sum();
        assert!(
            (baseline_total - after_total).abs() < 0.01,
            "total content width must stay constant: before={baseline_total}, after={after_total}"
        );
    }

    #[test]
    fn drag_divider_overflows_once_the_last_column_bottoms_out() {
        // col 3 only has 6.0 units of room (10.0 down to the 4.0 floor).
        // Ask col 0 to widen by 20.0 — far past that — and the table must
        // overflow rather than refuse the drag: col 3 stops at its floor,
        // the excess (20.0 - 6.0 = 14.0) shows up as *extra* content
        // width, and `h_scrolling` flips on. The second-from-last column
        // (col 2) must not be recruited to make up any more of the
        // difference — only col 3 ever absorbs.
        let table = make_sample_shaped_table();
        let baseline = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let pointer_x = baseline.columns[0].x + baseline.columns[0].width + 20.0;
        let overrides = baseline.drag_divider(&[], 0, pointer_x, 4.0);

        let mut dragged = table.clone();
        dragged.column_overrides = overrides;
        let after = dragged.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        assert!(
            (after.columns[0].width - (baseline.columns[0].width + 20.0)).abs() < 0.01,
            "col 0 gets everything it asked for — it's the table that overflows, not the drag \
             that's refused: got {}",
            after.columns[0].width
        );
        assert!(
            (after.columns[3].width - 4.0).abs() < 0.01,
            "col 3 (the last column) stops dead at its 4.0 floor, got {}",
            after.columns[3].width
        );
        assert!(
            (after.columns[1].width - baseline.columns[1].width).abs() < 0.01,
            "col 1 must still be untouched even while the table overflows"
        );
        assert!(
            (after.columns[2].width - baseline.columns[2].width).abs() < 0.01,
            "col 2 (second-from-last) must NOT be recruited to absorb the overflow — only the \
             last column ever does"
        );
        let baseline_total: f32 = baseline.columns.iter().map(|c| c.width).sum();
        let after_total: f32 = after.columns.iter().map(|c| c.width).sum();
        assert!(
            (after_total - (baseline_total + 14.0)).abs() < 0.01,
            "content width should grow by exactly the 14.0 excess: before={baseline_total}, \
             after={after_total}"
        );
        assert!(
            after.content_width > after.viewport_width,
            "content_width must exceed the viewport once overflowed: content_width={}, \
             viewport_width={}",
            after.content_width,
            after.viewport_width
        );
        assert!(
            after.h_scrollbar_height > 0.0,
            "the horizontal scrollbar must appear once the table overflows"
        );
    }

    #[test]
    fn drag_divider_overflow_is_reversible_back_to_the_original_pointer_position() {
        // Drag out past the point col 3 bottoms out, then drag back to
        // the *exact* pointer position the gesture started from: every
        // column — including col 3 and `h_scrolling` — must land back on
        // its original value, with no residue from having overflowed in
        // between.
        //
        // Both calls are made against `baseline` (the layout from
        // *before* this divider's drag began), not a layout re-derived
        // from the first call's own overflowed output — matching the
        // pattern `data_table_app.rs`'s `resize_base` uses for a real,
        // continuous mouse drag. `drag_divider`'s `pair` is read off
        // `self.columns[col]`/`self.columns[last]`, so re-deriving `self`
        // from a state that already reflects this divider's own overflow
        // would feed the *already-floored* last-column width back in as
        // if it were the true pre-drag pair, permanently losing how far
        // past the floor the drag actually went — see `drag_divider`'s
        // doc comment.
        let table = make_sample_shaped_table();
        let baseline = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        let original_pointer_x = baseline.columns[0].x + baseline.columns[0].width;

        let overflow_pointer_x = original_pointer_x + 20.0;
        let out_overrides = baseline.drag_divider(&[], 0, overflow_pointer_x, 4.0);
        // Sanity: this step really did overflow.
        let mut out_table = table.clone();
        out_table.column_overrides = out_overrides.clone();
        let out_layout = out_table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!(
            out_layout.h_scrollbar_height > 0.0,
            "test precondition: the outward drag must overflow"
        );

        let back_overrides = baseline.drag_divider(&out_overrides, 0, original_pointer_x, 4.0);
        let mut back_table = table.clone();
        back_table.column_overrides = back_overrides;
        let back_layout =
            back_table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        for i in 0..baseline.columns.len() {
            assert!(
                (back_layout.columns[i].width - baseline.columns[i].width).abs() < 0.01,
                "column {i} must return to its baseline width: baseline={}, after round-trip={}",
                baseline.columns[i].width,
                back_layout.columns[i].width
            );
        }
        assert_eq!(
            back_layout.h_scrollbar_height, 0.0,
            "h_scrolling must turn back off once the drag returns to its starting position"
        );
        assert!(
            (back_layout.content_width - baseline.content_width).abs() < 0.01,
            "content_width must return to its baseline value: baseline={}, after round-trip={}",
            baseline.content_width,
            back_layout.content_width
        );
    }

    // ── Divider drag: fully-overridden table still fills viewport ───────

    #[test]
    fn overriding_every_flex_column_still_fills_the_viewport() {
        let mut table = make_sample_shaped_table();
        // Override all 3 Flex columns (0, 1, 2) — zeroing `total_flex`
        // and, before the fix, skipping pass 2 entirely and stranding
        // whatever space these overrides didn't claim.
        table.column_overrides = vec![Some(20.0), Some(15.0), Some(8.0), None];
        let layout = table.layout(100.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));

        let total_width: f32 = layout.columns.iter().map(|c| c.width).sum();
        assert!(
            (total_width - 100.0).abs() < 0.01,
            "resolved widths must still sum to the viewport width, got {total_width}"
        );
        let last = layout.columns.last().unwrap();
        assert!(
            (last.x + last.width - 100.0).abs() < 0.01,
            "the rightmost column's right edge must be flush with the viewport's right edge"
        );
    }

    #[test]
    fn fill_never_shrinks_content_that_legitimately_overflows_the_viewport() {
        // All columns FixedCells and their sum (150) exceeds the visible
        // area (40) — the `min_total_width` h-scroll case (see
        // `DataTable::layout`: when `min_total_width` exceeds the
        // visible column area, columns are laid out at
        // `min_total_width` and a horizontal scrollbar appears, rather
        // than being squeezed to fit). The fill must be one-directional:
        // it only ever grows the *last* column to reach the width it's
        // laid out against, never shrinks it back down to the smaller
        // visible area.
        let mut table = make_table(3, 0);
        table.columns[0].width = ColumnWidth::FixedCells(50.0);
        table.columns[1].width = ColumnWidth::FixedCells(50.0);
        table.columns[2].width = ColumnWidth::FixedCells(50.0);
        table.min_total_width = Some(150.0);
        let layout = table.layout(40.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!(
            (layout.columns[2].width - 50.0).abs() < 0.01,
            "fixed columns legitimately exceeding the viewport must not be squeezed by the \
             fill: got {}",
            layout.columns[2].width
        );
        assert!(
            layout.content_width > layout.viewport_width,
            "content legitimately exceeding the viewport must still be reported as overflowing \
             (h-scroll), not squeezed to fit: content_width={}, viewport_width={}",
            layout.content_width,
            layout.viewport_width
        );
    }

    #[test]
    fn empty_table_layout_is_valid() {
        let table = make_table(0, 0);
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert!(layout.columns.is_empty());
        assert_eq!(layout.visible_rows, 19);
    }

    #[test]
    fn serde_round_trip() {
        let table = make_table(2, 3);
        let json = serde_json::to_string(&table).unwrap();
        let back: DataTable = serde_json::from_str(&json).unwrap();
        assert_eq!(table, back);
    }

    fn footer_row(ncols: usize) -> DataRow {
        DataRow {
            cells: (0..ncols)
                .map(|c| StyledText::plain(format!("total{c}")))
                .collect(),
            decoration: Decoration::Normal,
        }
    }

    #[test]
    fn none_footer_is_byte_identical_to_pre_change_layout() {
        // A table with `footer: None` must lay out exactly as it did
        // before the footer feature existed.
        let table = make_table(2, 100);
        let layout = table.layout(80.0, 25.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        assert_eq!(layout.footer_height, 0.0);
        assert_eq!(layout.visible_rows, 24);
    }

    #[test]
    fn footer_reserves_height_and_shrinks_visible_rows() {
        let mut table = make_table(2, 100);
        table.footer = Some(footer_row(2));
        let layout = table.layout(80.0, 25.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // Same viewport as `visible_rows_computed_from_body_height`
        // (24 rows with no footer) — the footer eats two rows (a
        // divider row + the content row).
        assert_eq!(layout.footer_height, 2.0);
        assert_eq!(layout.visible_rows, 22);
    }

    #[test]
    fn footer_columns_align_with_body_columns() {
        // The footer is laid out against the *same* resolved columns as
        // the body, so a right-aligned numeric column's total lands
        // directly under it.
        let mut table = make_table(3, 10);
        table.footer = Some(footer_row(3));
        let layout = table.layout(90.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // `make_table` uses Flex(1.0) for every column — 30px each,
        // identical resolved bounds regardless of body vs. footer.
        assert_eq!(layout.columns.len(), 3);
        assert!((layout.columns[0].x - 0.0).abs() < 0.01);
        assert!((layout.columns[1].x - 30.0).abs() < 0.01);
        assert!((layout.columns[2].x - 60.0).abs() < 0.01);
    }

    #[test]
    fn hit_test_footer_is_pinned_regardless_of_scroll_offset() {
        let mut table = make_table(2, 100);
        table.footer = Some(footer_row(2));
        let layout = table.layout(80.0, 25.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // Footer band: header(1) + visible_rows(22) .. +footer_height(2)
        // == y in [23, 25). Same regardless of `scroll_offset`.
        for scroll_offset in [0, 5, 50, 76] {
            assert_eq!(
                layout.hit_test(10.0, 24.0, scroll_offset, 100),
                DataTableHit::Footer,
                "footer hit should be stable at scroll_offset={scroll_offset}"
            );
        }
    }

    #[test]
    fn hit_test_footer_is_not_a_row() {
        // A click in the footer band is never a `Row` hit, even though
        // `total_rows` exceeds what's visible.
        let mut table = make_table(2, 3);
        table.footer = Some(footer_row(2));
        let layout = table.layout(80.0, 20.0, 1.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        // Body has only 3 rows; visible_rows is far larger, so the
        // footer sits right after the header + visible-row band.
        let body_bottom = layout.header_height + layout.visible_rows as f32 * layout.row_height;
        let hit = layout.hit_test(10.0, body_bottom + 0.5, 0, table.rows.len());
        assert_eq!(hit, DataTableHit::Footer);
    }

    #[test]
    fn hit_test_same_band_is_empty_without_footer() {
        // Contrast case for `hit_test_footer_is_not_a_row`: with no
        // footer, the sliver between the last full visible row and the
        // viewport edge (a real gap here — row_height=3 doesn't evenly
        // divide the 19-unit body) is just empty space, not `Footer`.
        let table = make_table(2, 3);
        let layout = table.layout(80.0, 20.0, 3.0, 1.0, 0.0, |_| ColumnMeasure::new(0.0));
        let body_bottom = layout.header_height + layout.visible_rows as f32 * layout.row_height;
        assert!(
            body_bottom + 0.5 < layout.viewport_height,
            "test setup should leave a real gap below the last visible row"
        );
        let hit = layout.hit_test(10.0, body_bottom + 0.5, 0, table.rows.len());
        assert_eq!(hit, DataTableHit::Empty);
    }

    #[test]
    fn footer_serde_round_trip() {
        let mut table = make_table(2, 3);
        table.footer = Some(footer_row(2));
        let json = serde_json::to_string(&table).unwrap();
        let back: DataTable = serde_json::from_str(&json).unwrap();
        assert_eq!(table, back);
    }

    // ── Hit-testing with horizontal scroll offset ──────────────────────
    //
    // Geometry: 4 × `FixedCells(30.0)` columns laid out at `min_total_width = 120`
    // inside a 60-wide viewport, so content space is exactly twice the
    // viewport and every column boundary lands on a round number.
    //
    //   content x:  0───30───60───90───120
    //   column:      c0 │ c1 │ c2 │ c3
    //
    // A backend paints column `i` at `columns[i].x - h_scroll`, so at
    // `h_scroll = 45` the operator sees c1's right half, all of c2, and
    // c3's left half — and c0 not at all.
    fn make_wide_table(nrows: usize) -> DataTable {
        let mut table = make_table(4, nrows);
        for c in &mut table.columns {
            c.width = ColumnWidth::FixedCells(30.0);
        }
        table.min_total_width = Some(120.0);
        table
    }

    fn wide_layout(h_scroll: f32, nrows: usize) -> DataTableLayout {
        let mut table = make_wide_table(nrows);
        table.h_scroll = h_scroll;
        table.layout(60.0, 20.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0))
    }

    /// The pre-scroll-offset-tracking algorithm, as the oracle for the
    /// "zero scroll offset is bit-identical" acceptance criterion.
    fn legacy_hit_test(
        l: &DataTableLayout,
        x: f32,
        y: f32,
        scroll_offset: usize,
        total_rows: usize,
    ) -> DataTableHit {
        if x < 0.0 || y < 0.0 || x >= l.viewport_width || y >= l.viewport_height {
            return DataTableHit::Empty;
        }
        if y < l.header_height {
            for (i, rc) in l.columns.iter().enumerate() {
                let right_edge = rc.x + rc.width;
                if i + 1 < l.columns.len() && l.in_divider_grab_zone(x, right_edge) {
                    return DataTableHit::HeaderDivider { col: i };
                }
            }
            return match l.column_at_content_x(x) {
                Some(col) => DataTableHit::Header { col },
                None => DataTableHit::Empty,
            };
        }
        let body_bottom = l.header_height + l.visible_rows as f32 * l.row_height;
        if y < body_bottom {
            let row_in_viewport = ((y - l.header_height) / l.row_height).floor() as usize;
            let abs_idx = scroll_offset + row_in_viewport;
            return if abs_idx < total_rows {
                DataTableHit::Row { idx: abs_idx }
            } else {
                DataTableHit::Empty
            };
        }
        if l.footer_height > 0.0 && y < body_bottom + l.footer_height {
            return DataTableHit::Footer;
        }
        DataTableHit::Empty
    }

    #[test]
    fn layout_carries_h_scroll_through_to_the_layout() {
        assert_eq!(wide_layout(0.0, 10).h_scroll, 0.0);
        assert_eq!(wide_layout(45.0, 10).h_scroll, 45.0);
    }

    #[test]
    fn hit_test_header_resolves_to_the_painted_column_at_every_h_scroll() {
        // For each offset, walk every viewport cell centre and check the
        // hit against the column the renderer paints there — derived
        // from the same `rc.x - h_scroll` the rasterisers use, not from
        // a hardcoded table.
        for h_scroll in [0.0_f32, 10.0, 30.0, 45.0, 62.0] {
            let layout = wide_layout(h_scroll, 10);
            for cell in 0..60u32 {
                let x = cell as f32 + 0.5;
                let content_x = x + h_scroll;
                // Skip the divider grab zones — they take priority and
                // are covered by their own test below.
                let near_divider = layout.columns[..layout.columns.len() - 1]
                    .iter()
                    .any(|rc| layout.in_divider_grab_zone(content_x, rc.x + rc.width));
                if near_divider {
                    continue;
                }
                let painted = layout
                    .columns
                    .iter()
                    .position(|rc| content_x >= rc.x && content_x < rc.x + rc.width);
                let expected = match painted {
                    Some(col) => DataTableHit::Header { col },
                    None => DataTableHit::Empty,
                };
                assert_eq!(
                    layout.hit_test(x, 0.5, 0, 10),
                    expected,
                    "h_scroll={h_scroll}, viewport x={x} (content x={content_x})"
                );
            }
        }
    }

    #[test]
    fn hit_test_header_at_scroll_that_pushes_the_first_column_off_screen() {
        // `h_scroll = 45` puts content x 45 at viewport x 0 — c0 (content
        // 0..30) is entirely off-screen to the left, so *nothing* in the
        // viewport may resolve to column 0 any more.
        let layout = wide_layout(45.0, 10);
        assert_eq!(
            layout.hit_test(5.0, 0.5, 0, 10),
            DataTableHit::Header { col: 1 },
            "viewport x=5 sits over c1's painted right half"
        );
        assert_eq!(
            layout.hit_test(25.0, 0.5, 0, 10),
            DataTableHit::Header { col: 2 }
        );
        assert_eq!(
            layout.hit_test(50.0, 0.5, 0, 10),
            DataTableHit::Header { col: 3 }
        );
        for cell in 0..60u32 {
            assert_ne!(
                layout.hit_test(cell as f32 + 0.5, 0.5, 0, 10),
                DataTableHit::Header { col: 0 },
                "column 0 is scrolled fully off-screen; no viewport x may resolve to it \
                 (viewport x={cell})"
            );
        }
    }

    #[test]
    fn hit_test_header_past_the_last_column_is_no_column() {
        // Over-scrolled to the very end: content x 90..120 fills the left
        // half of the viewport, and the right half is past the last
        // column's right edge — no column, not a clamp to the last one.
        let layout = wide_layout(90.0, 10);
        assert_eq!(
            layout.hit_test(10.0, 0.5, 0, 10),
            DataTableHit::Header { col: 3 }
        );
        assert_eq!(
            layout.hit_test(45.0, 0.5, 0, 10),
            DataTableHit::Empty,
            "content x=135 is past the 120-wide content — no column lives there"
        );
    }

    #[test]
    fn hit_test_header_divider_follows_h_scroll() {
        // Divider between c1 and c2 sits at content x 60, so on this
        // cell-granular layout its one-cell grab zone is content [59,60)
        // — viewport [14,15) once h_scroll (45) is added back; the one
        // between c2 and c3 (content 90) grabs viewport [44,45).
        let layout = wide_layout(45.0, 10);
        assert_eq!(
            layout.hit_test(14.0, 0.5, 0, 10),
            DataTableHit::HeaderDivider { col: 1 }
        );
        assert_eq!(
            layout.hit_test(15.0, 0.5, 0, 10),
            DataTableHit::Header { col: 2 },
            "viewport 15 is c2's own first cell, one past the divider's grab zone"
        );
        assert_eq!(
            layout.hit_test(44.0, 0.5, 0, 10),
            DataTableHit::HeaderDivider { col: 2 }
        );
        assert_eq!(
            layout.hit_test(45.0, 0.5, 0, 10),
            DataTableHit::Header { col: 3 },
            "viewport 45 is c3's own first cell, one past the divider's grab zone"
        );
        // The unscrolled positions of those dividers must no longer grab:
        // viewport 60 is off-viewport, and viewport 30 is now the middle of c2.
        assert_eq!(
            layout.hit_test(30.0, 0.5, 0, 10),
            DataTableHit::Header { col: 2 }
        );
    }

    #[test]
    fn column_hit_follows_h_scroll() {
        let unscrolled = wide_layout(0.0, 10);
        assert_eq!(unscrolled.column_hit(5.0), Some(0));
        assert_eq!(unscrolled.column_hit(35.0), Some(1));

        let scrolled = wide_layout(45.0, 10);
        assert_eq!(scrolled.column_hit(5.0), Some(1));
        assert_eq!(scrolled.column_hit(25.0), Some(2));
        assert_eq!(scrolled.column_hit(50.0), Some(3));
    }

    #[test]
    fn hit_test_row_index_is_unaffected_by_h_scroll() {
        // Vertical routing is orthogonal — the same body click resolves
        // to the same absolute row at every horizontal offset.
        for h_scroll in [0.0_f32, 30.0, 45.0, 90.0] {
            let layout = wide_layout(h_scroll, 40);
            assert_eq!(
                layout.hit_test(10.0, 3.5, 5, 40),
                DataTableHit::Row { idx: 7 },
                "h_scroll={h_scroll} must not shift row resolution"
            );
        }
    }

    #[test]
    fn scrollbar_strips_keep_priority_when_horizontally_scrolled() {
        let mut table = make_wide_table(200);
        table.show_scrollbar = true;
        table.h_scroll = 45.0;
        let layout = table.layout(60.0, 20.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));
        assert!(layout.scrollbar_width > 0.0);
        assert!(layout.h_scrollbar_height > 0.0);

        // Vertical track: the rightmost `scrollbar_width` columns. Under
        // h_scroll a naive offset would land this on a real column and
        // sort it — the track must stay inert instead.
        let sb_x = layout.viewport_width - layout.scrollbar_width;
        assert_eq!(
            layout.hit_test(sb_x + 0.5, 0.5, 0, 200),
            DataTableHit::Empty,
            "a vertical-scrollbar track click must not fall through to a header"
        );
        assert_eq!(layout.column_hit(sb_x + 0.5), None);

        // Horizontal track: the band below the last body row. It is not
        // a header and not a row.
        let body_bottom = layout.header_height + layout.visible_rows as f32 * layout.row_height;
        let hit = layout.hit_test(10.0, body_bottom + 0.5, 0, 200);
        assert!(
            !matches!(hit, DataTableHit::Row { .. } | DataTableHit::Header { .. }),
            "a horizontal-scrollbar track click must not fall through to a header or a row, \
             got {hit:?}"
        );
    }

    #[test]
    fn v_scrollbar_track_click_resolves_to_the_scrollbar_not_a_row() {
        let mut table = make_wide_table(200);
        table.show_scrollbar = true;
        table.h_scroll = 45.0;
        let layout = table.layout(60.0, 20.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));
        let track = layout
            .v_scrollbar_track
            .expect("an overflowing table with show_scrollbar has a track");
        assert_eq!(track.x, layout.viewport_width - layout.scrollbar_width);
        assert_eq!(track.y, layout.header_height);
        let y_in_body = layout.header_height + 0.5;
        assert_eq!(
            layout.hit_test(track.x + 0.5, y_in_body, 0, 200),
            DataTableHit::Scrollbar
        );
        assert_eq!(
            layout.hit_test(track.x - 0.5, y_in_body, 0, 200),
            DataTableHit::Row { idx: 0 }
        );
    }

    #[test]
    fn v_scrollbar_track_is_absent_when_the_rows_fit() {
        let mut table = make_table(3, 2);
        table.show_scrollbar = true;
        let layout = table.layout(60.0, 20.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));
        assert_eq!(layout.v_scrollbar_track, None);
    }

    #[test]
    fn hit_test_resolves_the_row_painted_under_a_sub_row_scroll() {
        // Rows 16 tall under a 19-tall header, scrolled 6px into row 3:
        // row 3 is painted from y = 13 to 29, row 4 from 29 to 45.
        let table = make_table(2, 40);
        let mut layout = table.layout(200.0, 200.0, 16.0, 19.0, 0.0, |_| ColumnMeasure::new(0.0));
        layout.scroll_sub_px = 6.0;
        assert_eq!(
            layout.hit_test(5.0, 28.0, 3, 40),
            DataTableHit::Row { idx: 3 }
        );
        assert_eq!(
            layout.hit_test(5.0, 30.0, 3, 40),
            DataTableHit::Row { idx: 4 }
        );
    }

    #[test]
    fn drag_divider_reads_pointer_x_in_viewport_space() {
        // A divider drag started from a `HeaderDivider` hit keeps passing
        // the raw viewport pointer x, so the resolved widths must come
        // out the same whether or not the table is scrolled.
        let unscrolled = wide_layout(0.0, 10);
        let baseline = unscrolled.drag_divider(&[], 1, 70.0, 4.0);

        let scrolled = wide_layout(45.0, 10);
        // Same content-space pointer (70), expressed in viewport space.
        let dragged = scrolled.drag_divider(&[], 1, 70.0 - 45.0, 4.0);
        assert_eq!(
            baseline, dragged,
            "the same physical divider position must resize identically at any h_scroll"
        );
        assert_eq!(dragged[1], Some(40.0), "c1 grows from 30 to 70 - 30 = 40");
        assert_eq!(
            dragged[2],
            Some(30.0),
            "c2 sits strictly between the dragged column and the last column, so #1031's \
             last-absorbs rule leaves it untouched (col 1's divider does not border it)"
        );
        assert_eq!(
            dragged[3],
            Some(20.0),
            "c3 (the last column) absorbs the slack instead of c2: 30 - (40 - 30) = 20"
        );
    }

    #[test]
    fn h_scroll_zero_hit_testing_is_bit_identical_to_the_pre_change_algorithm() {
        // Acceptance bullet 3. Swept exhaustively over half-cell
        // positions across the whole viewport for four table shapes —
        // with and without a vertical scrollbar, with and without a
        // footer, narrow and `min_total_width`-wide.
        let mut shapes: Vec<DataTable> = Vec::new();
        shapes.push(make_table(4, 40));
        let mut with_sb = make_table(4, 40);
        with_sb.show_scrollbar = true;
        shapes.push(with_sb);
        let mut with_footer = make_table(3, 40);
        with_footer.show_scrollbar = true;
        with_footer.footer = Some(footer_row(3));
        shapes.push(with_footer);
        let mut wide = make_wide_table(40);
        wide.show_scrollbar = true;
        shapes.push(wide);

        for (i, table) in shapes.iter().enumerate() {
            assert_eq!(table.h_scroll, 0.0, "shape {i} must pin h_scroll at zero");
            let layout = table.layout(60.0, 20.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));
            for cell_x in 0..62u32 {
                for cell_y in 0..22u32 {
                    let x = cell_x as f32 + 0.5;
                    let y = cell_y as f32 + 0.5;
                    let on_track = layout.v_scrollbar_track.is_some_and(|t| {
                        x >= t.x && x < t.x + t.width && y >= t.y && y < t.y + t.height
                    });
                    for scroll_offset in [0usize, 7] {
                        let expected = if on_track {
                            DataTableHit::Scrollbar
                        } else {
                            legacy_hit_test(&layout, x, y, scroll_offset, 40)
                        };
                        assert_eq!(
                            layout.hit_test(x, y, scroll_offset, 40),
                            expected,
                            "shape {i}: hit_test({x}, {y}, {scroll_offset}, 40) must match the \
                             pre-#550 algorithm exactly"
                        );
                    }
                    assert_eq!(
                        layout.column_hit(x),
                        layout.column_at_content_x(x),
                        "shape {i}: column_hit({x}) must match the pre-#550 algorithm exactly"
                    );
                }
            }
        }
    }

    #[test]
    fn footer_defaults_to_none_when_omitted_from_json() {
        // Older payloads with no `footer` key deserialize to `None` due to
        // `#[serde(default)]`.
        let table = make_table(2, 3);
        let mut json: serde_json::Value = serde_json::to_value(&table).unwrap();
        json.as_object_mut().unwrap().remove("footer");
        let back: DataTable = serde_json::from_value(json).unwrap();
        assert_eq!(back.footer, None);
    }

    // ── `DataTable::bordered` inset ─────────────────────────────────────

    #[test]
    fn bordered_defaults_to_false_when_omitted_from_json() {
        let table = make_table(2, 3);
        let mut json: serde_json::Value = serde_json::to_value(&table).unwrap();
        json.as_object_mut().unwrap().remove("bordered");
        let back: DataTable = serde_json::from_value(json).unwrap();
        assert!(!back.bordered);
    }

    #[test]
    fn bordered_reports_a_one_unit_inset_and_shrinks_the_interior() {
        let mut table = make_table(2, 10);
        table.bordered = true;
        let layout = table.layout(40.0, 10.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));
        assert_eq!(layout.inset_x, 1.0);
        assert_eq!(layout.inset_y, 1.0);
        // `viewport_width`/`viewport_height` stay the full outer size —
        // only the interior math (visible_rows, column widths) shrinks.
        assert_eq!(layout.viewport_width, 40.0);
        assert_eq!(layout.viewport_height, 10.0);
        // The 2-unit top+bottom margin (1 cell each side) costs exactly
        // 2 fewer visible rows than a non-bordered table of the same
        // outer size.
        let flat = DataTable {
            bordered: false,
            striped: false,
            glyphs: None,
            ..table.clone()
        };
        let flat_layout = flat.layout(40.0, 10.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));
        assert_eq!(flat_layout.inset_x, 0.0);
        assert_eq!(flat_layout.inset_y, 0.0);
        assert_eq!(layout.visible_rows, flat_layout.visible_rows - 2);
    }

    #[test]
    fn bordered_hit_test_treats_the_margin_as_empty_and_insets_header_and_rows() {
        let mut table = make_table(2, 10);
        table.bordered = true;
        let layout = table.layout(40.0, 10.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));

        // The border frame itself (every edge of the outer viewport) is
        // never a header/row/footer hit.
        assert_eq!(layout.hit_test(0.0, 1.0, 0, 10), DataTableHit::Empty);
        assert_eq!(layout.hit_test(2.0, 0.0, 0, 10), DataTableHit::Empty);
        assert_eq!(layout.hit_test(39.0, 1.0, 0, 10), DataTableHit::Empty);
        assert_eq!(layout.hit_test(2.0, 9.0, 0, 10), DataTableHit::Empty);
        // Just inside the margin, local y=1 is the (inset) header row.
        assert_eq!(
            layout.hit_test(2.0, 1.0, 0, 10),
            DataTableHit::Header { col: 0 }
        );
        // Local y=2 is row 0, inset the same 1 unit.
        assert_eq!(
            layout.hit_test(2.0, 2.0, 0, 10),
            DataTableHit::Row { idx: 0 }
        );
    }

    #[test]
    fn bordered_column_hit_excludes_the_left_right_margin() {
        let mut table = make_table(2, 10);
        table.bordered = true;
        let layout = table.layout(40.0, 10.0, 1.0, 1.0, 1.0, |_| ColumnMeasure::new(0.0));

        assert_eq!(
            layout.column_hit(0.0),
            None,
            "left border column is not col 0"
        );
        assert_eq!(
            layout.column_hit(1.0),
            Some(0),
            "col 0 starts right past the inset"
        );
        assert_eq!(
            layout.column_hit(39.0),
            None,
            "right border column is not the last column"
        );
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[cfg(test)]
mod primitive_parity_tests {
    use super::*;
    use crate::backend::ImagePaintResult;
    use crate::event::{Point, Viewport};
    use crate::primitive::{LayoutCtx, Primitive};
    use crate::style::Style;
    use crate::theme::Theme;
    use crate::types::Color;
    use crate::Image;
    use crate::PaintSurface;

    /// Records every verb call as a formatted line, in call order — a
    /// byte-for-byte equal log from two different call paths is strong
    /// evidence they painted the same thing. Mirrors
    /// `crate::primitives::list::primitive_parity_tests::LogSurface`.
    #[derive(Default)]
    struct LogSurface {
        calls: Vec<String>,
    }

    impl PaintSurface for LogSurface {
        fn surface_begin_frame(&mut self, _viewport: Viewport) {}
        fn surface_end_frame(&mut self) {}
        fn surface_viewport(&self) -> Viewport {
            Viewport::new(300.0, 200.0, 1.0)
        }
        fn surface_line_height(&self) -> f32 {
            16.0
        }
        fn surface_char_width(&self) -> f32 {
            8.0
        }
        fn surface_measure_text(&self, text: &str) -> (f32, f32) {
            (text.chars().count() as f32 * 8.0, 14.0)
        }
        fn surface_fill_rect(&mut self, rect: Rect, color: Color) {
            self.calls.push(format!("fill_rect {rect:?} {color:?}"));
        }
        fn surface_fill_rounded_rect(&mut self, rect: Rect, radius: f32, color: Color) {
            self.calls
                .push(format!("fill_rounded_rect {rect:?} {radius} {color:?}"));
        }
        fn surface_stroke_rect(&mut self, rect: Rect, color: Color, stroke_width: f32) {
            self.calls
                .push(format!("stroke_rect {rect:?} {color:?} {stroke_width}"));
        }
        fn surface_draw_text_run(&mut self, rect: Rect, text: &str, color: Color) {
            self.calls
                .push(format!("draw_text_run {rect:?} {text:?} {color:?}"));
        }
        fn surface_draw_line(&mut self, from: Point, to: Point, color: Color, stroke_width: f32) {
            self.calls.push(format!(
                "draw_line {from:?} {to:?} {color:?} {stroke_width}"
            ));
        }
        fn surface_push_clip(&mut self, rect: Rect) {
            self.calls.push(format!("push_clip {rect:?}"));
        }
        fn surface_pop_clip(&mut self) {
            self.calls.push("pop_clip".to_string());
        }
        fn surface_draw_image(&mut self, rect: Rect, _image: &Image) -> ImagePaintResult {
            self.calls.push(format!("surface_draw_image {rect:?}"));
            ImagePaintResult::Unsupported
        }
    }

    fn sample_table() -> DataTable {
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("pods"),
            columns: vec![
                Column {
                    detail: None,
                    title: "Name".to_string(),
                    width: ColumnWidth::Flex(2.0),
                    align: ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "Age".to_string(),
                    width: ColumnWidth::FixedCells(5.0),
                    align: ColumnAlign::Right,
                },
            ],
            rows: (0..5)
                .map(|i| DataRow {
                    cells: vec![
                        StyledText::plain(format!("pod-{i}")),
                        StyledText::plain("3d"),
                    ],
                    decoration: Decoration::default(),
                })
                .collect(),
            selected_idx: Some(2),
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: Some((0, SortDirection::Ascending)),
            has_focus: true,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: vec![],
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    /// The acceptance criterion: `DataTable`'s [`Primitive::layout`] +
    /// [`Primitive::paint`] must produce the exact same verb log as
    /// calling [`native_surface_paint::paint_with_state`] directly with
    /// the equivalent arguments.
    #[test]
    fn data_table_primitive_paint_matches_native_surface_paint() {
        let table = sample_table();
        let rect = Rect::new(10.0, 20.0, 200.0, 80.0);
        let ctx = LayoutCtx::new(16.0, 8.0, true);
        let theme = Theme::default();
        let style = Style::default();

        let via_primitive_layout = Primitive::layout(&table, &ctx, rect);
        let mut via_primitive_surface = LogSurface::default();
        Primitive::paint(
            &table,
            &via_primitive_layout,
            &mut via_primitive_surface,
            &crate::PaintEnv::new(&theme, &style),
        );

        let state = DataTablePaintState::default();
        let mut direct_surface = LogSurface::default();
        native_surface_paint::paint_with_state(
            &table,
            &mut direct_surface,
            &theme,
            &style,
            rect,
            ctx.line_height,
            &state,
            None,
            ctx.nerd_fonts_enabled,
        );

        assert!(
            !via_primitive_surface.calls.is_empty(),
            "the table must paint something for this comparison to be meaningful"
        );
        assert_eq!(via_primitive_surface.calls, direct_surface.calls);

        // Not just the same paint verbs: the exact geometry `Primitive::layout`
        // resolved (and handed to a caller to hit-test against) must equal
        // what the shared pixel resolver returns for this surface's own
        // metrics, so a glyph-width estimate that drifted from what `paint`
        // actually measured can't hide behind an unchanged paint-verb log.
        let resolver_layout = layout_metrics::pixel_data_table_layout(
            &table,
            rect.width,
            rect.height,
            ctx.line_height,
            &native_surface_paint::SurfaceTextMeasure(&LogSurface::default()),
        );
        assert_eq!(via_primitive_layout.layout, resolver_layout);
    }

    /// `Content` columns size through the backend's own text measurer
    /// (the metric the painter positions text with), not a nominal
    /// `char_width` per glyph.
    #[test]
    fn primitive_layout_sizes_content_columns_with_the_backends_measurer() {
        let mut table = sample_table();
        table.columns[0].width = ColumnWidth::Content {
            min: 0.0,
            max: 500.0,
        };
        let rect = Rect::new(0.0, 0.0, 400.0, 80.0);
        let measure = |text: &str, _role: crate::FontRole| text.chars().count() as f32 * 3.0;
        let ctx = LayoutCtx::new(16.0, 8.0, true).with_measurer(&measure);
        let layout = Primitive::layout(&table, &ctx, rect);
        // The column sizes to its widest measured text — header or cell.
        let widest = std::iter::once(table.columns[0].title.chars().count())
            .chain(table.rows.iter().map(|r| {
                r.cells[0]
                    .spans
                    .iter()
                    .map(|s| s.text.chars().count())
                    .sum()
            }))
            .max()
            .unwrap() as f32;
        assert!(widest > table.columns[0].title.chars().count() as f32);
        assert_eq!(layout.layout.columns[0].width, widest * 3.0);
    }

    /// The pixel paint reads its row state from the env: a caller's
    /// `striped` paints the alternate-row tint, and the descriptor's own
    /// `striped` does the same with no caller state at all.
    #[test]
    fn primitive_paint_stripes_from_the_env_state_or_the_descriptor() {
        let mut table = sample_table();
        let rect = Rect::new(0.0, 0.0, 200.0, 80.0);
        let ctx = LayoutCtx::new(16.0, 8.0, true);
        let theme = Theme::default();
        let style = Style::default();
        let alt = format!("{:?}", theme.row_alt_bg(theme.background));
        let paint = |table: &DataTable, state: &DataTablePaintState| {
            let layout = Primitive::layout(table, &ctx, rect);
            let mut surface = LogSurface::default();
            let env = crate::PaintEnv::new(&theme, &style).with_state(state);
            Primitive::paint(table, &layout, &mut surface, &env);
            surface.calls.iter().any(|c| c.contains(&alt))
        };
        assert!(!paint(&table, &DataTablePaintState::default()));
        assert!(paint(
            &table,
            &DataTablePaintState::default().with_striped(true)
        ));
        table.striped = true;
        assert!(paint(&table, &DataTablePaintState::default()));
    }

    /// [`DataTablePrimitiveLayout::hit_test`] subtracts the area's
    /// origin before delegating — a click at the layout's absolute
    /// origin must resolve to the same hit as `(0, 0)` on the
    /// table-local [`DataTableLayout::hit_test`].
    #[test]
    fn primitive_layout_hit_test_is_relative_to_area_origin() {
        let table = sample_table();
        let rect = Rect::new(10.0, 20.0, 200.0, 80.0);
        let ctx = LayoutCtx::new(16.0, 8.0, true);

        let layout = Primitive::layout(&table, &ctx, rect);
        let local = layout.layout.hit_test(0.0, 0.0, 0, table.rows.len());
        let absolute = layout.hit_test(rect.x, rect.y);
        assert_eq!(local, absolute);
    }
}
