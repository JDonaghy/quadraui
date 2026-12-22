//! `IconGrid` primitive: a wrapping grid of large icons with a label
//! under each — Finder's "Icons" view / Explorer's "Large icons".
//!
//! Distinct from [`crate::ListView`] (one item per row, no wrapping) and
//! [`crate::primitives::board::BoardModel`] (kanban columns, not a
//! uniform tile grid). `IconGrid` is the right primitive for "folder of
//! files/apps shown as big icons": a file manager's icon view, an app
//! launcher grid, a sticker/emoji picker.
//!
//! # Backend contract
//!
//! **Purely declarative**, same as every other row-family primitive in
//! this crate: `IconGrid::layout` resolves `items[scroll_offset..]`
//! (row-quantised — a "row" here is one horizontal band of tiles, not
//! one item) wrapped into as many columns as fit the viewport, clipping
//! the last partially-visible row the same way
//! [`crate::ListView::layout`] clips its last row. The app owns
//! `scroll_offset` / `has_focus` and may set `selected_idx`; the grid's
//! `Interactive` impl moves the selection itself (arrow keys through
//! [`icon_grid_move_selection`], clicks through
//! [`IconGridLayout::hit_test`]), scrolls a keyboard/click-moved
//! selection back into view, does the same for a selection the app moves
//! instead (`Interactive::settle`), moves `scroll_offset` on its own for
//! a mouse wheel or a scrollbar drag/track click, keeps every such move
//! until the app sends a changed `selected_idx`/`scroll_offset`, and
//! reports it as either an
//! [`IconGridEvent`] wrapped in [`crate::UiEvent::IconGrid`] or, for a
//! scroll, a [`crate::UiEvent::ScrollOffsetChanged`] — the same generic
//! scroll event [`crate::ListView`] reports.
//!
//! # Selection model
//!
//! Single selection only (`selected_idx: usize`), matching
//! [`crate::ListView`] today. [`IconGridEvent::SelectionSet`] carries a
//! `Vec<usize>` (rather than a bare `idx`) for the same reason
//! [`crate::primitives::list::ListViewEvent::SelectionSet`] does: a
//! future multi-select extension widens the set this event already
//! reports without changing its shape — not implemented here.
//!
//! # TUI story
//!
//! Tiles are fixed-size cells: the icon glyph (Nerd Font or ASCII
//! fallback, centred) on the tile's first row, the label — truncated
//! with `…` — on its second. A tile only one cell tall (`tile_height <=
//! 1.0`, e.g. a viewport too short for even one 2-row tile) falls back
//! to a single-row `ls -l`-style `<glyph> <name>` layout instead of
//! dropping the label; see [`Primitive::paint_cells`]'s impl below.
//! Thumbnails ([`IconGridItem::image`]) are GUI-only and dropped on TUI
//! entirely — there is no ASCII-art fallback for a raster image here,
//! unlike [`crate::primitives::image::Image::fallback_text`]'s own
//! dedicated field for that case, because an `IconGrid` tile's icon
//! glyph already serves that role.

use crate::event::Rect;
use crate::primitives::image::Image;
use crate::primitives::row_stack;
use crate::types::{Decoration, Icon, StyledText, WidgetId};
use serde::{Deserialize, Serialize};

/// Declarative description of an `IconGrid` widget.
///
/// # Examples
///
/// ```
/// use quadraui::{Icon, IconGrid, IconGridHit, IconGridItem, StyledText, WidgetId};
///
/// let grid = IconGrid {
///     id: WidgetId::new("icon_grid:files"),
///     items: vec![IconGridItem {
///         id: WidgetId::new("file:readme"),
///         icon: Icon::new("\u{f15b}", "F"),
///         image: None,
///         label: StyledText::plain("README.md"),
///         detail: None,
///         decoration: Default::default(),
///     }],
///     selected_idx: 0,
///     has_focus: true,
///     scroll_offset: 0,
///     tile_size: None,
/// };
///
/// let layout = grid.layout(100.0, 100.0, 40.0, 30.0);
/// assert_eq!(layout.hit_test(5.0, 5.0), IconGridHit::Item(0));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct IconGrid {
    pub id: WidgetId,
    pub items: Vec<IconGridItem>,
    #[serde(default)]
    pub selected_idx: usize,
    /// Whether this grid currently holds keyboard focus. Gates the
    /// selected tile's highlight, same convention as
    /// [`crate::ListView::has_focus`] — see that field's doc for why
    /// this is deliberately not tied to a focus ring.
    #[serde(default)]
    pub has_focus: bool,
    /// Scroll offset in whole tile-rows (not items) — a "row" here is
    /// one horizontal band of tiles. The caller increments/decrements
    /// this in response to [`IconGridNav::PageUp`]/[`IconGridNav::PageDown`]
    /// or the layout's own selection-visible correction.
    #[serde(default)]
    pub scroll_offset: usize,
    /// Optional caller-supplied tile size hint, in the layout caller's
    /// native units (cells on TUI, pixels on GUI — same convention as
    /// [`crate::primitives::list::ListItemMeasure::height`]). `None`
    /// means "use the default this backend derives from its own chrome
    /// metrics" — see [`Primitive::layout`](crate::primitive::Primitive::layout)'s
    /// impl below for the exact default.
    #[serde(default)]
    pub tile_size: Option<(f32, f32)>,
}

/// One tile in an `IconGrid`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct IconGridItem {
    pub id: WidgetId,
    pub icon: Icon,
    /// Optional thumbnail, painted in place of [`Self::icon`] on a GUI
    /// backend (TUI always paints `icon`, never this — see the module
    /// doc's "TUI story"). `None` paints `icon` on every backend.
    #[serde(default)]
    pub image: Option<Image>,
    /// Label shown under the icon/thumbnail, truncated with `…` if it
    /// overflows the tile.
    pub label: StyledText,
    #[serde(default)]
    pub detail: Option<StyledText>,
    #[serde(default)]
    pub decoration: Decoration,
}

/// Resolved position of one visible tile after layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibleIconGridTile {
    /// Index into the original `IconGrid.items` Vec.
    pub item_idx: usize,
    pub bounds: Rect,
}

/// Classification of a hit-test result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconGridHit {
    /// Click landed on a tile. Carries the item's index into
    /// `IconGrid.items`.
    Item(usize),
    /// Click landed on the viewport's empty tail (an incomplete last
    /// row, or below the last row entirely).
    Empty,
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
use crate::primitives::scrollbar::{PressZone, Scrollbar, ThumbDrag};

/// A named part of an [`IconGrid`], carried in a
/// [`crate::interactive::SubTarget`] so the runtime reports hover and
/// press per tile — the same addressing [`crate::primitives::list::ListViewSubPart`]
/// gives `ListView`.
///
/// Round-trips through [`Self::sub_target`]/[`Self::from_sub_target`].
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconGridSubPart {
    /// A tile. Index is into `IconGrid.items`.
    Item(usize),
    /// The vertical scrollbar.
    Scrollbar,
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl IconGridSubPart {
    /// This part's [`crate::interactive::SubTarget`]: the kind in the
    /// high 32 bits, the item index in the low 32.
    pub fn sub_target(self) -> crate::interactive::SubTarget {
        let (kind, idx) = match self {
            Self::Item(i) => (1u64, i as u64),
            Self::Scrollbar => (2, 0),
        };
        crate::interactive::SubTarget((kind << 32) | (idx & 0xffff_ffff))
    }

    /// The part `sub` names, or `None` for a target this widget never
    /// produces.
    pub fn from_sub_target(sub: crate::interactive::SubTarget) -> Option<Self> {
        let idx = (sub.0 & 0xffff_ffff) as usize;
        match sub.0 >> 32 {
            1 => Some(Self::Item(idx)),
            2 => Some(Self::Scrollbar),
            _ => None,
        }
    }

    /// The item this part belongs to, if any.
    pub fn item(self) -> Option<usize> {
        match self {
            Self::Item(i) => Some(i),
            Self::Scrollbar => None,
        }
    }
}

/// Fully-resolved icon-grid layout.
///
/// `#[non_exhaustive]`: a backend-returned value, never constructed by a
/// consumer via struct literal, same convention as
/// [`crate::ListViewLayout`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct IconGridLayout {
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// `floor(viewport_width / tile_width)`, clamped to at least `1` so
    /// a viewport narrower than one tile still lays out a single
    /// column rather than dividing by zero rows.
    pub columns: usize,
    pub tile_width: f32,
    pub tile_height: f32,
    /// Tiles that are at least partially visible, top to bottom, left
    /// to right within each row.
    pub visible_tiles: Vec<VisibleIconGridTile>,
    /// Ordered hit-region list, tiles only — no title/empty-tail entry
    /// (unlike [`crate::ListViewLayout::hit_regions`]'s title row,
    /// `IconGrid` has no header of its own).
    pub hit_regions: Vec<(Rect, IconGridHit)>,
    /// Scroll offset actually used, in whole tile-rows. Clamped to
    /// `[0, total_rows)` (or `0` when `items` is empty) — this layout
    /// function never moves the viewport to follow
    /// `IconGrid::selected_idx`; a selection move scrolled out of view
    /// is the `Interactive` impl's job (see
    /// [`crate::behaviour::scroll::ensure_visible`]'s call site in this
    /// module), the same split [`crate::primitives::list::ListView`]'s
    /// own pure `layout` keeps from its `Interactive::handle`.
    pub resolved_scroll_offset: usize,
    /// Sub-row pixel remainder when a non-`None` `scroll_px` (see
    /// [`IconGrid::layout_with_scroll_px`]) is in effect — see
    /// [`crate::primitives::scrollbar::resolve_scroll_px`]. `0.0` from
    /// plain [`IconGrid::layout`].
    pub scroll_sub_px: f32,
}

impl IconGridLayout {
    /// Test which tile (if any) contains `(x, y)`, relative to the
    /// rect this layout was computed for.
    pub fn hit_test(&self, x: f32, y: f32) -> IconGridHit {
        for (rect, hit) in &self.hit_regions {
            if x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height {
                return *hit;
            }
        }
        IconGridHit::Empty
    }

    /// How many whole tile-rows the viewport shows at once:
    /// `floor(viewport_height / tile_height)`. Feeds
    /// [`icon_grid_move_selection`]'s `page_rows` and the scrollbar's
    /// wheel/page/track-click arithmetic.
    pub fn viewport_rows(&self) -> usize {
        if self.tile_height > 0.0 {
            (self.viewport_height / self.tile_height).floor() as usize
        } else {
            0
        }
    }
}

impl IconGrid {
    /// Compute the full rendering + hit-test layout for this grid.
    ///
    /// - `viewport_width`, `viewport_height` — available area in the
    ///   caller's unit.
    /// - `tile_width`, `tile_height` — uniform tile size in the same
    ///   unit. Columns are `floor(viewport_width / tile_width)`
    ///   (minimum `1`); rows stack vertically via the same
    ///   [`row_stack::layout_row_stack`] arithmetic every other
    ///   row-stacking primitive in this crate uses, with the last
    ///   visible row clipped to the viewport.
    pub fn layout(
        &self,
        viewport_width: f32,
        viewport_height: f32,
        tile_width: f32,
        tile_height: f32,
    ) -> IconGridLayout {
        self.layout_with_scroll_px(
            viewport_width,
            viewport_height,
            tile_width,
            tile_height,
            None,
        )
    }

    /// Like [`Self::layout`], but with an explicit pixel-precise scroll
    /// position (`scroll_px`) a GUI painter has accumulated, instead of
    /// only [`IconGrid::scroll_offset`]'s whole-row value. `scroll_px`
    /// wins over `scroll_offset` when it is `Some` and usable — see
    /// [`crate::primitives::scrollbar::resolve_scroll_px`].
    pub fn layout_with_scroll_px(
        &self,
        viewport_width: f32,
        viewport_height: f32,
        tile_width: f32,
        tile_height: f32,
        scroll_px: Option<f32>,
    ) -> IconGridLayout {
        let columns = if tile_width > 0.0 {
            ((viewport_width / tile_width).floor() as usize).max(1)
        } else {
            1
        };

        if self.items.is_empty() {
            return IconGridLayout {
                viewport_width,
                viewport_height,
                columns,
                tile_width,
                tile_height,
                visible_tiles: Vec::new(),
                hit_regions: Vec::new(),
                resolved_scroll_offset: 0,
                scroll_sub_px: 0.0,
            };
        }

        let total_rows = self.items.len().div_ceil(columns);

        let stack = row_stack::layout_row_stack(
            self.scroll_offset,
            scroll_px,
            total_rows,
            0.0,
            0.0,
            viewport_height,
            viewport_width,
            |_row| (tile_height, ()),
        );

        let mut visible_tiles = Vec::new();
        let mut hit_regions = Vec::new();
        for row in &stack.visible {
            let row_start = row.idx * columns;
            for col in 0..columns {
                let item_idx = row_start + col;
                if item_idx >= self.items.len() {
                    break;
                }
                let x = col as f32 * tile_width;
                let w = tile_width.min((viewport_width - x).max(0.0));
                let bounds = Rect::new(x, row.bounds.y, w, row.bounds.height);
                visible_tiles.push(VisibleIconGridTile { item_idx, bounds });
                hit_regions.push((bounds, IconGridHit::Item(item_idx)));
            }
        }

        IconGridLayout {
            viewport_width,
            viewport_height,
            columns,
            tile_width,
            tile_height,
            visible_tiles,
            hit_regions,
            resolved_scroll_offset: stack.resolved_scroll_offset,
            scroll_sub_px: stack.scroll_sub_px,
        }
    }
}

/// A 2-D navigation key for [`icon_grid_move_selection`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconGridNav {
    /// Previous item in flat order — wraps from a row's first column to
    /// the previous row's last column (a plain `idx - 1`, clamped at
    /// `0`).
    Left,
    /// Next item in flat order — wraps from a row's last column to the
    /// next row's first column (a plain `idx + 1`, clamped at `len - 1`).
    Right,
    /// Same column, one row up. Clamped at the top row rather than
    /// wrapping to the bottom.
    Up,
    /// Same column, one row down. Clamped at the last item rather than
    /// wrapping to the top.
    Down,
    /// First item.
    Home,
    /// Last item.
    End,
    /// Same column, `page_rows` rows up.
    PageUp,
    /// Same column, `page_rows` rows down.
    PageDown,
}

/// Resolve `nav` against a grid of `total` items laid out in `columns`
/// columns, returning the new selected index. `page_rows` is how many
/// tile-rows [`IconGridNav::PageUp`]/[`IconGridNav::PageDown`] move by —
/// typically [`IconGridLayout::viewport_height`] divided by
/// [`IconGridLayout::tile_height`], floored to at least `1`.
///
/// Pure arithmetic over `(current, total, columns)`, independent of any
/// particular [`IconGrid`] value, so a host's keyboard handler (and this
/// module's own tests) can call it without laying out a real grid
/// first — the same shape as [`crate::types::apply_selection_gesture`].
///
/// `total == 0` or `columns == 0` returns `current` unchanged — there is
/// nothing to navigate to. `current` is clamped into `[0, total)`
/// before `nav` is applied, so a stale out-of-range index never panics.
pub fn icon_grid_move_selection(
    current: usize,
    total: usize,
    columns: usize,
    page_rows: usize,
    nav: IconGridNav,
) -> usize {
    if total == 0 || columns == 0 {
        return current;
    }
    let idx = current.min(total - 1);
    let page = columns * page_rows.max(1);
    match nav {
        IconGridNav::Left => idx.saturating_sub(1),
        IconGridNav::Right => (idx + 1).min(total - 1),
        // Clamped, not wrapped: an `Up` at the top row keeps the same
        // column (`idx % columns`) rather than jumping to the bottom —
        // mirrors a plain grid widget's convention, not `Left`/`Right`'s
        // documented wrap.
        IconGridNav::Up => idx.checked_sub(columns).unwrap_or(idx % columns),
        IconGridNav::Down => (idx + columns).min(total - 1),
        IconGridNav::Home => 0,
        IconGridNav::End => total - 1,
        IconGridNav::PageUp => idx.checked_sub(page).unwrap_or(idx % columns),
        IconGridNav::PageDown => (idx + page).min(total - 1),
    }
}

/// Events an `IconGrid` emits back to the app. Not produced by
/// [`IconGrid::layout`] itself — the grid's
/// [`Interactive`](crate::interactive::Interactive) impl resolves them
/// from routed input via [`IconGridLayout::hit_test`] /
/// [`icon_grid_move_selection`] and they reach the app as
/// [`crate::UiEvent::IconGrid`], the same convention every other
/// row-family primitive's `*Event` enum follows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum IconGridEvent {
    /// Keyboard/mouse moved selection to a different tile.
    SelectionChanged { idx: usize },
    /// Enter (keyboard) or double-click (mouse) activated a tile.
    ItemActivated { idx: usize },
    /// The user asked for tile `idx`'s context menu — a right-click on
    /// it, or the Menu key / Shift+F10 on the selected tile. `position`
    /// is where to open the menu, in the coordinates the grid was laid
    /// out in: the pointer for a right-click, the selected tile's centre
    /// for a key.
    ContextMenuRequested {
        idx: usize,
        position: crate::event::Point,
    },
    /// The full selection, as a de-duplicated, sorted set of indices.
    /// Always exactly one entry today (single-selection only — see the
    /// module doc's "Selection model") — carries a `Vec` rather than a
    /// bare `idx` so a future multi-select extension widens what this
    /// already reports without changing its shape.
    SelectionSet { indices: Vec<usize> },
}

// ── Accessibility ────────────────────────────────────────────────────
//
// `IconGrid`'s `A11yPrimitive` impl lives here rather than in
// `crate::a11y::tree` (where `ListView`/`TreeView`'s impls live) — the
// same "new primitive owns its own a11y impl" precedent
// `TreeTable::a11y_info`'s doc describes. `A11yRole` has no dedicated
// grid/grid-cell variant yet, so this reports the closest existing
// role pair (`List`/`ListItem`), same as `ListView`.

impl crate::a11y::A11yPrimitive for IconGrid {
    fn a11y_info(&self) -> crate::a11y::A11yInfo {
        crate::a11y::A11yInfo::new()
            .with_role(crate::a11y::A11yRole::List)
            .with_set_size(self.items.len() as u32)
    }

    fn a11y_children(&self) -> Vec<crate::a11y::A11yChild> {
        let set_size = self.items.len() as u32;
        self.items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let mut info = crate::a11y::A11yInfo::new()
                    .with_role(crate::a11y::A11yRole::ListItem)
                    .with_selected(idx == self.selected_idx)
                    .with_position_in_set(idx as u32 + 1)
                    .with_set_size(set_size);
                let label: String = item.label.spans.iter().map(|s| s.text.as_str()).collect();
                if !label.trim().is_empty() {
                    info = info.with_label(label);
                }
                if let Some(detail) = item.detail.as_ref() {
                    let text: String = detail.spans.iter().map(|s| s.text.as_str()).collect();
                    if !text.trim().is_empty() {
                        info = info.with_value(text);
                    }
                }
                crate::a11y::A11yChild::new(format!("item.{idx}"), info)
            })
            .collect()
    }

    fn a11y_focus_key(&self) -> Option<String> {
        if self.selected_idx < self.items.len() {
            Some(format!("item.{}", self.selected_idx))
        } else {
            None
        }
    }
}

// ── GUI paint: centred icon + label tile ────────────────────────────

/// Default tile size derived from a [`crate::primitive::LayoutCtx`] when
/// [`IconGrid::tile_size`] is `None`. TUI (`ctx.units() ==`
/// [`crate::primitive::Units::Cells`]) gets a cell-quantised size; every
/// pixel backend gets a size scaled off its own chrome metrics.
///
/// Gated on the same feature set as the
/// [`crate::primitive::Primitive`] impl below, its only caller: a
/// zero-backend build compiles the descriptor and its layout/nav math
/// but has no renderer to resolve a default tile size for.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
fn default_tile_size(ctx: &crate::primitive::LayoutCtx) -> (f32, f32) {
    if ctx.units() == crate::primitive::Units::Cells {
        // TUI: 12 cells wide (enough for a short filename plus margin),
        // 2 cells tall (icon row + label row) — `Primitive::paint_cells`
        // falls back to a 1-row tile when the rect itself is too short
        // for even one 2-row tile, but the *default* tile height stays
        // `2.0` here regardless, since that decision depends on the
        // viewport, not the tile hint.
        (12.0, 2.0)
    } else {
        // `row_content_paint::paint_tile_icon_label` reserves its label
        // band as up to two lines (capped at half the tile), so the
        // tile needs to clear roughly 4x a *measured* label line height
        // before a 2-line wrap can ever engage, and a backend's actual
        // font metrics can run up to ~20% taller than this
        // `ctx.line_height` chrome metric — 5x keeps that margin on
        // both sides of the threshold.
        (ctx.char_width * 12.0, ctx.line_height * 5.0)
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) mod native_surface_paint {
    use super::{IconGrid, IconGridLayout};
    use crate::paint_surface::PaintSurface;
    use crate::primitives::row_stack::row_content_paint;
    use crate::style::Style;
    use crate::theme::Theme;
    use crate::Rect;

    /// Paint an [`IconGrid`]'s visible tiles — background, each tile's
    /// centred icon/thumbnail/label (rounded selection highlight, hover
    /// tint, and focus ring, via
    /// [`row_content_paint::paint_tile_icon_label`]) — onto `surface` at
    /// `area`.
    ///
    /// `grid_layout` must be the same [`IconGridLayout`] the caller uses
    /// for hit-testing, so paint and hit-test can never disagree —
    /// mirrors [`crate::primitives::list::native_surface_paint::paint`]'s
    /// own layout contract.
    ///
    /// `hovered_idx` — index into `grid.items` to tint via
    /// [`Theme::list_hover_bg`], mirroring
    /// [`crate::primitives::list::native_surface_paint::paint`]'s own
    /// `hovered_idx` parameter: always `None` from [`Primitive::paint`]'s
    /// call site below, sourced from a bare [`IconGridPaintState::default`]
    /// (`IconGrid` has no dedicated `Backend::draw_icon_grid` method with
    /// its own mouse-hover tracking to populate that state with — see
    /// this module's own doc, "No new Backend methods"), reserved for a
    /// future caller that does.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint(
        grid: &IconGrid,
        area: Rect,
        grid_layout: &IconGridLayout,
        nerd_fonts_enabled: bool,
        surface: &mut dyn PaintSurface,
        theme: &Theme,
        style: &Style,
        hovered_idx: Option<usize>,
    ) {
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }
        surface.surface_push_clip(area);
        surface.surface_fill_rect(area, theme.background);

        for tile in &grid_layout.visible_tiles {
            let item = &grid.items[tile.item_idx];
            let tile_area = Rect::new(
                area.x + tile.bounds.x,
                area.y + tile.bounds.y,
                tile.bounds.width,
                tile.bounds.height,
            );
            let selected = tile.item_idx == grid.selected_idx && grid.has_focus;
            let hovered = !selected && Some(tile.item_idx) == hovered_idx;
            let label: String = item.label.spans.iter().map(|s| s.text.as_str()).collect();
            row_content_paint::paint_tile_icon_label(
                surface,
                tile_area,
                Some(&item.icon),
                item.image.as_ref(),
                nerd_fonts_enabled,
                &label,
                theme.surface_fg,
                row_content_paint::TileHighlight {
                    selected,
                    hovered,
                    focused: grid.has_focus,
                    selected_bg: theme.selected_bg,
                    hover_bg: theme.list_hover_bg(theme.background),
                    focus_ring_color: theme.focus_ring_color(),
                    radius: style.corner_radius,
                    ring_width: style.focus_ring_width,
                },
            );
        }

        // ── Vertical scrollbar ──────────────────────────────────────
        // Track width is `Style::scrollbar_width`, independent of tile
        // pitch, overlaid on the content rather than reserving a column
        // (the module doc's "TUI story" reserves one; a pixel surface
        // does not).
        if let Some(vsb) = grid.vscrollbar(
            area,
            grid_layout.columns,
            grid_layout.tile_height,
            style.scrollbar_width,
        ) {
            crate::primitives::scrollbar::native_surface_paint::paint(&vsb, surface, theme);
        }

        surface.surface_pop_clip();
    }
}

// ── `crate::primitive::Primitive` impl ──────────────────────────────

/// Per-frame paint-time state for an [`IconGrid`] — hover tile tracking,
/// the same concept [`crate::primitives::list::ListPaintState`]/
/// [`crate::primitives::tree::TreePaintState`]/
/// [`crate::primitives::data_table::DataTablePaintState`] name for their
/// own row index, applied to a flat tile index instead. Field-identical
/// to those three, so it is another alias of the shared
/// [`crate::primitives::row_stack::RowPaintState`] rather than a new
/// type — see that type's doc for the full rationale.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) type IconGridPaintState = crate::primitives::row_stack::RowPaintState;

/// [`crate::primitive::Primitive::Layout`] for [`IconGrid`] — the
/// grid-local [`IconGridLayout`] paired with the absolute area it was
/// laid out into, mirroring [`crate::primitives::list::ListViewPrimitiveLayout`]'s
/// shape.
///
/// `#[non_exhaustive]`: backend-returned, never constructed by a
/// consumer via struct literal, same convention as [`IconGridLayout`]
/// itself.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct IconGridPrimitiveLayout {
    /// Absolute area [`IconGrid::layout`] was called with —
    /// [`Self::hit_test`] subtracts this rect's origin before
    /// delegating to [`IconGridLayout::hit_test`], whose `hit_regions`
    /// are grid-local.
    pub area: Rect,
    /// Nerd-Font toggle resolved from the
    /// [`crate::primitive::LayoutCtx`]
    /// [`Primitive::layout`](crate::primitive::Primitive::layout) was
    /// called with.
    pub nerd_fonts_enabled: bool,
    /// The grid-local layout itself.
    pub layout: IconGridLayout,
    /// The selected tile this layout was resolved for: the grid's own
    /// [`IconGridState`] selection while the descriptor still says what
    /// it said when the grid last moved, else [`IconGrid::selected_idx`].
    /// Paint highlights this tile.
    pub selected_idx: usize,
    /// The vertical scrollbar, in absolute coordinates, exactly where the
    /// painter draws it: the rightmost cell column on a cell grid, an
    /// overlay track [`crate::Style::scrollbar_width`] wide on a pixel
    /// surface. `None` when every row fits.
    pub vscrollbar: Option<Scrollbar>,
    /// [`Self::vscrollbar`]'s own resolved [`Primitive`] layout.
    ///
    /// [`Primitive`]: crate::primitive::Primitive
    pub vscrollbar_layout: Option<crate::primitives::scrollbar::ScrollbarLayout>,
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl IconGridPrimitiveLayout {
    /// Hit-test at an absolute `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32) -> IconGridHit {
        self.layout.hit_test(x - self.area.x, y - self.area.y)
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl IconGrid {
    /// The vertical scrollbar for this grid's current tile rows, or
    /// `None` when every row already fits `area` (or `columns`/
    /// `tile_height`/`track_width` can't produce a usable track).
    /// `columns` is the caller's already-resolved column count,
    /// independent of `area.width` — the same "pass it explicitly rather
    /// than re-derive it" contract
    /// [`crate::primitives::tree::TreeView::vscrollbar_with_track_width`]'s
    /// own doc describes, needed here because reducing `area`'s width to
    /// make room for the track can itself change how many columns fit.
    fn vscrollbar(
        &self,
        area: Rect,
        columns: usize,
        tile_height: f32,
        track_width: f32,
    ) -> Option<Scrollbar> {
        if columns == 0 || tile_height <= 0.0 || track_width <= 0.0 || self.items.is_empty() {
            return None;
        }
        let total_rows = self.items.len().div_ceil(columns);
        let visible = (area.height / tile_height).floor();
        if total_rows as f32 <= visible {
            return None;
        }
        let track = Rect::new(
            area.x + area.width - track_width,
            area.y,
            track_width,
            area.height,
        );
        Some(row_stack::vscrollbar_thumb(
            self.id,
            track,
            self.scroll_offset,
            None,
            total_rows,
            tile_height,
            visible,
        ))
    }

    /// [`crate::primitive::Primitive::layout`] for this descriptor as
    /// given, with no [`IconGridState`] applied.
    fn layout_resolved(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        rect: Rect,
    ) -> IconGridPrimitiveLayout {
        let (default_w, default_h) = default_tile_size(ctx);
        let (mut tile_w, mut tile_h) = self.tile_size.unwrap_or((default_w, default_h));
        if tile_w <= 0.0 {
            tile_w = default_w;
        }
        if tile_h <= 0.0 {
            tile_h = default_h;
        }
        let pixels = ctx.units() != crate::primitive::Units::Cells;
        let track_width = if pixels {
            ctx.style().scrollbar_width
        } else {
            1.0
        };

        #[cfg(feature = "tui")]
        if ctx.units() == crate::primitive::Units::Cells {
            // Same "fall back to a 1-row tile" rule
            // `Self::paint_cells` applies when painting — kept here too
            // so layout and paint never disagree on tile height. See
            // the module doc's "TUI story".
            if rect.height < 2.0 && tile_h > 1.0 {
                tile_h = 1.0;
            }
            // A cell grid reserves a column for the scrollbar when the
            // full-width layout would need one — mirrors
            // `ListView::resolve_layout`'s own cell-grid reservation.
            // Reducing the width can only ever grow the row count (fewer
            // columns fit the same items), so a scrollbar the probe
            // finds necessary stays necessary after the reservation.
            let probe_columns = self.layout(rect.width, rect.height, tile_w, tile_h).columns;
            let needs_vsb = self
                .vscrollbar(rect, probe_columns, tile_h, track_width)
                .is_some();
            let content_w = if needs_vsb {
                (rect.width - track_width).max(0.0)
            } else {
                rect.width
            };
            let layout = self.layout(content_w, rect.height, tile_w, tile_h);
            let vscrollbar = self.vscrollbar(rect, layout.columns, tile_h, track_width);
            let vscrollbar_layout = vscrollbar
                .as_ref()
                .map(|sb| crate::primitive::Primitive::layout(sb, ctx, sb.track));
            return IconGridPrimitiveLayout {
                area: rect,
                nerd_fonts_enabled: ctx.nerd_fonts_enabled,
                layout,
                selected_idx: self.selected_idx,
                vscrollbar,
                vscrollbar_layout,
            };
        }

        // A pixel surface overlays the scrollbar on the content instead
        // of reserving a column for it — tiles keep the full width.
        let layout = self.layout(rect.width, rect.height, tile_w, tile_h);
        let vscrollbar = self.vscrollbar(rect, layout.columns, tile_h, track_width);
        let vscrollbar_layout = vscrollbar
            .as_ref()
            .map(|sb| crate::primitive::Primitive::layout(sb, ctx, sb.track));
        IconGridPrimitiveLayout {
            area: rect,
            nerd_fonts_enabled: ctx.nerd_fonts_enabled,
            layout,
            selected_idx: self.selected_idx,
            vscrollbar,
            vscrollbar_layout,
        }
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl crate::primitive::Primitive for IconGrid {
    type Layout = IconGridPrimitiveLayout;
    type Event = IconGridEvent;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// The grid resolves its selection through its own
    /// [`IconGridState`] first ([`IconGrid::live`]), so a keyboard move
    /// the app has not echoed yet still highlights and scrolls to the
    /// tile it landed on.
    fn layout(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> Self::Layout {
        let resolved = crate::widget_state::with_widget_state_ref(Some(&self.id), |state| {
            state
                .and_then(|s| s.downcast_ref::<IconGridState>())
                .map(|s| self.resolved(s))
        });
        let live = self.live_at(resolved);
        let mut out = live.layout_resolved(ctx, rect);
        out.selected_idx = live.selected_idx;
        out
    }

    fn paint(
        &self,
        layout: &Self::Layout,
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
            // No per-call interaction-state channel reaches this far —
            // `Primitive::paint`'s fixed signature carries none (see
            // that trait's own doc) — so `native_surface_paint::paint`
            // is handed the "no such state" default every `PaintState`
            // method already falls back to, read through the trait
            // instead of an inline `None` literal.
            use crate::primitive::PaintState;
            let paint_state = IconGridPaintState::default();
            native_surface_paint::paint(
                &self.live_at(Some((
                    layout.selected_idx,
                    layout.layout.resolved_scroll_offset,
                ))),
                layout.area,
                &layout.layout,
                layout.nerd_fonts_enabled,
                surface,
                theme,
                style,
                paint_state.hovered_idx(),
            );
        }
        // A `tui`-only build has no `PaintSurface` to paint into at all
        // — `self` reaching the screen on TUI goes through
        // `Self::paint_cells` instead, which `DrawsPrimitives::
        // draw_primitive`'s default body calls in place of this method
        // whenever `Backend::cell_surface` answers `Some`.
        #[cfg(not(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        )))]
        {
            let _ = (layout, surface, theme, style);
        }
    }

    /// Paints directly onto the TUI cell buffer — there is no separate
    /// `crate::tui::draw_icon_grid` module to delegate to, unlike
    /// [`crate::ListView`]/[`crate::TreeView`]'s own TUI rasterisers;
    /// this is `IconGrid`'s one and only TUI rasteriser.
    ///
    /// Each tile paints its icon glyph (Nerd Font vs. ASCII fallback per
    /// `nerd_fonts_enabled`) centred on the tile's first row and its
    /// label — truncated with `…` via
    /// [`crate::text_util::fit_chars_to_cells`] — centred on the second,
    /// unless [`IconGridLayout::tile_height`] is `<= 1.0` (the rect was
    /// too short for even one 2-row tile), in which case it falls back
    /// to a single `ls`-style `<glyph> <name>` row. The selected tile
    /// (when [`IconGrid::has_focus`]) paints with
    /// [`crate::theme::Theme::selected_bg`] behind it.
    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &Self::Layout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        let theme = env.theme();
        use crate::cell_surface::solid_style;
        use crate::text_util::{char_cell_width, display_width, fit_chars_to_cells};

        let area = crate::tui::backend::q_rect_to_ratatui(layout.area);
        if area.width == 0 || area.height == 0 {
            return;
        }

        let fg = theme.surface_fg;
        let bg = theme.background;
        let sel_bg = theme.selected_bg;
        let one_row = layout.layout.tile_height <= 1.0;

        for tile in &layout.layout.visible_tiles {
            let item = &self.items[tile.item_idx];
            let tx = area.x + tile.bounds.x.round() as u16;
            let ty = area.y + tile.bounds.y.round() as u16;
            let tw = tile.bounds.width.round() as u16;
            if tw == 0 {
                continue;
            }
            let selected = tile.item_idx == layout.selected_idx && self.has_focus;
            let row_bg = if selected { sel_bg } else { bg };

            let glyph = if layout.nerd_fonts_enabled {
                item.icon.glyph.as_str()
            } else {
                item.icon.fallback.as_str()
            };
            let label: String = item.label.spans.iter().map(|s| s.text.as_str()).collect();

            if one_row {
                // Fall back to a single-row `<glyph> <name>` tile — the
                // module doc's "TUI story".
                for col in 0..tw {
                    cells.put_char(tx + col, ty, ' ', solid_style(fg, row_bg));
                }
                let mut col: u16 = 0;
                for ch in glyph.chars() {
                    let w = char_cell_width(ch);
                    if col + w > tw {
                        break;
                    }
                    if w == 2 {
                        cells.put_wide(tx + col, ty, ch, solid_style(fg, row_bg));
                    } else {
                        cells.put_char(tx + col, ty, ch, solid_style(fg, row_bg));
                    }
                    col += w;
                }
                if col < tw {
                    col += 1; // one cell of gap between glyph and name
                }
                let budget = tw.saturating_sub(col);
                let (fit_chars, ellipsis, _fit_w) = fit_chars_to_cells(&label, budget);
                let mut vcol = col;
                for (i, ch) in label.chars().enumerate() {
                    if i as u16 >= fit_chars {
                        break;
                    }
                    let w = char_cell_width(ch);
                    if w == 2 {
                        cells.put_wide(tx + vcol, ty, ch, solid_style(fg, row_bg));
                    } else {
                        cells.put_char(tx + vcol, ty, ch, solid_style(fg, row_bg));
                    }
                    vcol += w;
                }
                if ellipsis && vcol < tw {
                    cells.put_char(tx + vcol, ty, '…', solid_style(fg, row_bg));
                }
                continue;
            }

            let th = tile.bounds.height.round() as u16;
            for row in 0..th {
                for col in 0..tw {
                    cells.put_char(tx + col, ty + row, ' ', solid_style(fg, row_bg));
                }
            }

            // Icon glyph, centred on the tile's first row.
            let glyph_w = display_width(glyph) as u16;
            if glyph_w <= tw {
                let gx = tx + (tw - glyph_w) / 2;
                let mut col = gx;
                for ch in glyph.chars() {
                    let w = char_cell_width(ch);
                    if w == 2 {
                        cells.put_wide(col, ty, ch, solid_style(fg, row_bg));
                    } else {
                        cells.put_char(col, ty, ch, solid_style(fg, row_bg));
                    }
                    col += w;
                }
            }

            // Label, truncated with an ellipsis, centred on the second
            // row (every row after the first is blank filler on a
            // taller-than-2 tile).
            if th >= 2 {
                let (fit_chars, ellipsis, fit_w) = fit_chars_to_cells(&label, tw);
                let lx = tx + (tw.saturating_sub(fit_w)) / 2;
                let mut col = lx;
                for (i, ch) in label.chars().enumerate() {
                    if i as u16 >= fit_chars {
                        break;
                    }
                    let w = char_cell_width(ch);
                    if w == 2 {
                        cells.put_wide(col, ty + 1, ch, solid_style(fg, row_bg));
                    } else {
                        cells.put_char(col, ty + 1, ch, solid_style(fg, row_bg));
                    }
                    col += w;
                }
                if ellipsis {
                    cells.put_char(col, ty + 1, '…', solid_style(fg, row_bg));
                }
            }
        }

        if let Some(sb_layout) = &layout.vscrollbar_layout {
            crate::primitives::scrollbar::cell_paint::paint(sb_layout, cells, theme, bg);
        }
    }
}

// ── `crate::interactive::Interactive` impl ──────────────────────────
//
// Arrow keys, Home/End and Page Up/Down move the selection through
// `icon_grid_move_selection`; Enter (and the assistive-technology default
// action) activates the selected tile; a left press selects the tile under
// the pointer, a double-click activates it; a right press — or the Menu
// key / Shift+F10 on the selected tile — asks for its context menu. Every
// move is latched in `IconGridState` until the app echoes it or sets a
// selection of its own, per `behaviour::row_window::HostLatch`.

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl crate::interactive::WidgetAction for IconGridEvent {
    fn into_ui_event(self, id: WidgetId) -> crate::UiEvent {
        crate::UiEvent::IconGrid(id, self)
    }
}

/// [`crate::interactive::Interactive::State`] for [`IconGrid`]: the
/// selection the grid's own keyboard/mouse moves landed on, held against
/// the descriptor's [`IconGrid::selected_idx`].
///
/// `#[non_exhaustive]`: a future field add here is additive.
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IconGridState {
    /// The selected tile the last move landed on, against the descriptor
    /// `selected_idx` it was made under — see
    /// [`crate::behaviour::row_window::HostLatch`].
    pub selected: crate::behaviour::row_window::HostLatch<usize>,
    /// The scroll row the last wheel/scrollbar/keyboard move landed on,
    /// against the descriptor `scroll_offset` it was made under.
    pub scroll: crate::behaviour::row_window::HostLatch<usize>,
    /// The in-progress scrollbar thumb drag, if any — `Some` from the
    /// press that starts it (`PressZone::Thumb`) until the matching
    /// pointer-up.
    pub thumb: Option<ThumbDrag>,
    /// The descriptor `selected_idx` the last [`Interactive::settle`]
    /// saw: a new one is the app moving the selection, which scrolls its
    /// row into view.
    ///
    /// [`Interactive::settle`]: crate::interactive::Interactive::settle
    pub followed_selection: Option<usize>,
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl IconGrid {
    /// The selected tile and scroll row `state` resolves this descriptor
    /// to: the grid's own last move while the descriptor still says what
    /// it said when that move was made, else [`Self::selected_idx`] /
    /// [`Self::scroll_offset`]. The selected index is clamped into
    /// [`Self::items`] (`0` when empty).
    fn resolved(&self, state: &IconGridState) -> (usize, usize) {
        let last = self.items.len().saturating_sub(1);
        let selected = state.selected.get(&self.selected_idx).min(last);
        let scroll = state.scroll.get(&self.scroll_offset);
        (selected, scroll)
    }

    /// This grid with `state`'s resolved selection and scroll applied —
    /// the descriptor it lays out and paints as.
    pub fn live(&self, state: Option<&IconGridState>) -> std::borrow::Cow<'_, Self> {
        self.live_at(state.map(|s| self.resolved(s)))
    }

    fn live_at(&self, resolved: Option<(usize, usize)>) -> std::borrow::Cow<'_, Self> {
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

    /// Move the selection to `target`, reporting
    /// [`IconGridEvent::SelectionChanged`] when it actually moved, and
    /// scrolling its row into view if the move landed it outside the
    /// current viewport — the `Interactive`-level half of the split
    /// [`IconGrid::layout_with_scroll_px`]'s own doc describes. A mouse
    /// click's `target` is already visible (it came from a hit-test), so
    /// the scroll adjustment is a no-op for that caller.
    fn select(
        &self,
        state: &mut IconGridState,
        layout: &IconGridPrimitiveLayout,
        current: usize,
        target: usize,
    ) -> crate::Handled<IconGridEvent> {
        if target == current {
            return crate::Handled::Consumed;
        }
        state.selected.set(&self.selected_idx, target);
        let columns = layout.layout.columns.max(1);
        let scroll = layout.layout.resolved_scroll_offset;
        let visible = crate::behaviour::scroll::ensure_visible(
            scroll,
            layout.layout.viewport_rows().max(1),
            target / columns,
        );
        if visible != scroll {
            state.scroll.set(&self.scroll_offset, visible);
        }
        crate::Handled::Event(IconGridEvent::SelectionChanged { idx: target })
    }

    /// The largest reachable scroll row for `layout`'s current column
    /// count: the last row whose top can still sit at the viewport's top
    /// without leaving blank rows below the last tile.
    fn max_scroll_row(&self, layout: &IconGridPrimitiveLayout) -> usize {
        let total_rows = self.items.len().div_ceil(layout.layout.columns.max(1));
        total_rows.saturating_sub(layout.layout.viewport_rows())
    }

    /// Latch a scroll to `target` (clamped to the last row that keeps the
    /// viewport full) and report it as
    /// [`crate::UiEvent::ScrollOffsetChanged`] — the same generic scroll
    /// event [`crate::primitives::list::ListView`]'s own `scroll_to`
    /// reports, so a host need not special-case `IconGrid` to track it.
    fn scroll_to(
        &self,
        state: &mut IconGridState,
        layout: &IconGridPrimitiveLayout,
        target: usize,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<IconGridEvent> {
        let target = target.min(self.max_scroll_row(layout));
        if target != layout.layout.resolved_scroll_offset {
            // The selection this scroll moves away from was on screen
            // when the user scrolled, so it is already followed: without
            // this, a state first created by this scroll (a host keeps no
            // state for a widget whose first `settle` changed nothing)
            // would read the descriptor selection as app-moved on the
            // next paint and `settle` would scroll straight back to it.
            state.followed_selection = Some(self.selected_idx);
            state.scroll.set(&self.scroll_offset, target);
            cx.emit(crate::UiEvent::ScrollOffsetChanged {
                widget: self.id,
                new_offset: target,
            });
        }
        crate::Handled::Consumed
    }

    /// Left press on the vertical scrollbar: the thumb starts a captured
    /// drag, either side of it pages by one viewport.
    fn handle_scrollbar_press(
        &self,
        state: &mut IconGridState,
        sb: &Scrollbar,
        y: f32,
        layout: &IconGridPrimitiveLayout,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<IconGridEvent> {
        cx.request_focus(None);
        let scroll = layout.layout.resolved_scroll_offset;
        let page = layout.layout.viewport_rows().max(1);
        let max = self.max_scroll_row(layout);
        match sb.press_zone(y) {
            PressZone::Thumb => {
                state.thumb = Some(ThumbDrag::begin(y, scroll as f32, sb.travel(), max as f32));
                cx.capture_pointer();
                crate::Handled::Consumed
            }
            PressZone::Before => self.scroll_to(state, layout, scroll.saturating_sub(page), cx),
            PressZone::After => self.scroll_to(state, layout, scroll + page, cx),
        }
    }

    /// Where a keyboard-requested context menu opens: the centre of the
    /// selected tile when it is on screen, else the grid's top-left.
    fn keyboard_menu_anchor(layout: &IconGridPrimitiveLayout, idx: usize) -> crate::event::Point {
        let area = layout.area;
        match layout
            .layout
            .visible_tiles
            .iter()
            .find(|t| t.item_idx == idx)
        {
            Some(tile) => crate::event::Point::new(
                area.x + tile.bounds.x + tile.bounds.width / 2.0,
                area.y + tile.bounds.y + tile.bounds.height / 2.0,
            ),
            None => crate::event::Point::new(area.x, area.y),
        }
    }

    fn handle_key(
        &self,
        state: &mut IconGridState,
        key: &crate::event::Key,
        modifiers: &crate::types::Modifiers,
        layout: &IconGridPrimitiveLayout,
    ) -> crate::Handled<IconGridEvent> {
        use crate::event::{Key, NamedKey};
        let total = self.items.len();
        if total == 0 {
            return crate::Handled::Ignored;
        }
        let current = layout.selected_idx.min(total - 1);
        let accel = modifiers.ctrl || modifiers.alt || modifiers.cmd;
        let nav = match key {
            Key::Named(NamedKey::Left) => Some(IconGridNav::Left),
            Key::Named(NamedKey::Right) => Some(IconGridNav::Right),
            Key::Named(NamedKey::Up) => Some(IconGridNav::Up),
            Key::Named(NamedKey::Down) => Some(IconGridNav::Down),
            Key::Named(NamedKey::Home) => Some(IconGridNav::Home),
            Key::Named(NamedKey::End) => Some(IconGridNav::End),
            Key::Named(NamedKey::PageUp) => Some(IconGridNav::PageUp),
            Key::Named(NamedKey::PageDown) => Some(IconGridNav::PageDown),
            _ => None,
        };
        if let Some(nav) = nav.filter(|_| !accel) {
            let grid = &layout.layout;
            let page_rows = grid.viewport_rows().max(1);
            let target = icon_grid_move_selection(current, total, grid.columns, page_rows, nav);
            return self.select(state, layout, current, target);
        }
        match key {
            Key::Named(NamedKey::Enter) if !accel => {
                crate::Handled::Event(IconGridEvent::ItemActivated { idx: current })
            }
            Key::Named(NamedKey::Menu) => {
                crate::Handled::Event(IconGridEvent::ContextMenuRequested {
                    idx: current,
                    position: Self::keyboard_menu_anchor(layout, current),
                })
            }
            Key::Named(NamedKey::F(10)) if modifiers.shift && !accel => {
                crate::Handled::Event(IconGridEvent::ContextMenuRequested {
                    idx: current,
                    position: Self::keyboard_menu_anchor(layout, current),
                })
            }
            _ => crate::Handled::Ignored,
        }
    }
}

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
impl crate::interactive::Interactive for IconGrid {
    type State = IconGridState;
    type Action = IconGridEvent;

    /// One focus stop as a whole — the grid navigates between tiles with
    /// its own arrow keys. `FocusSpec::None` when there is no tile for a
    /// selection to land on.
    fn focus(&self) -> crate::interactive::FocusSpec {
        if self.items.is_empty() {
            crate::interactive::FocusSpec::None
        } else {
            crate::interactive::FocusSpec::Stop
        }
    }

    fn handle(
        &self,
        state: &mut Self::State,
        event: &crate::interactive::RoutedEvent,
        layout: &Self::Layout,
        cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<Self::Action> {
        use crate::event::{MouseButton, Point};
        use crate::interactive::{KeyEvent, PointerKind, RoutedEvent};
        match event {
            RoutedEvent::Pointer {
                kind: PointerKind::Down(button),
                local,
                ..
            } => {
                let position = Point::new(layout.area.x + local.x, layout.area.y + local.y);
                if let Some(sb) = layout
                    .vscrollbar
                    .as_ref()
                    .filter(|sb| sb.track.contains(position))
                {
                    if *button != MouseButton::Left {
                        return crate::Handled::Ignored;
                    }
                    return self.handle_scrollbar_press(state, sb, position.y, layout, cx);
                }
                let hit = layout.layout.hit_test(local.x, local.y);
                match (button, hit) {
                    (MouseButton::Left, IconGridHit::Item(idx)) => {
                        cx.request_focus(None);
                        self.select(state, layout, layout.selected_idx, idx)
                    }
                    (MouseButton::Left, IconGridHit::Empty) => {
                        cx.request_focus(None);
                        crate::Handled::Consumed
                    }
                    (MouseButton::Right, IconGridHit::Item(idx)) => {
                        crate::Handled::Event(IconGridEvent::ContextMenuRequested { idx, position })
                    }
                    _ => crate::Handled::Ignored,
                }
            }
            RoutedEvent::Pointer {
                kind: PointerKind::Move,
                local,
                ..
            } if state.thumb.is_some() => {
                let y = layout.area.y + local.y;
                match state.thumb.and_then(|drag| drag.offset_at(y)) {
                    Some(offset) => self.scroll_to(state, layout, offset.round() as usize, cx),
                    None => crate::Handled::Consumed,
                }
            }
            RoutedEvent::Pointer {
                kind: PointerKind::Up(MouseButton::Left),
                ..
            } if state.thumb.is_some() => {
                state.thumb = None;
                cx.release_pointer();
                crate::Handled::Consumed
            }
            RoutedEvent::Pointer {
                kind: PointerKind::DoubleClick(MouseButton::Left),
                local,
                ..
            } => match layout.layout.hit_test(local.x, local.y) {
                IconGridHit::Item(idx) => {
                    crate::Handled::Event(IconGridEvent::ItemActivated { idx })
                }
                IconGridHit::Empty => crate::Handled::Ignored,
            },
            RoutedEvent::Wheel { dy, .. } => {
                match crate::primitives::scrollbar::wheel_row_delta(*dy, 1.0) {
                    0 => crate::Handled::Ignored,
                    rows => {
                        let scroll = layout.layout.resolved_scroll_offset;
                        let max = self.max_scroll_row(layout);
                        // A wheel that cannot move the grid in its own
                        // direction bubbles to an enclosing scroller. The
                        // edge is decided by direction: `scroll` may sit
                        // past `max` (the app pinned a large
                        // `scroll_offset`, or the viewport grew), where a
                        // forward notch must not pull the view back up
                        // but a backward notch always can.
                        if rows < 0 {
                            if scroll == 0 {
                                crate::Handled::Ignored
                            } else {
                                let target = scroll.saturating_sub(rows.unsigned_abs());
                                self.scroll_to(state, layout, target, cx)
                            }
                        } else if scroll >= max {
                            crate::Handled::Ignored
                        } else {
                            let target = scroll.saturating_add(rows as usize);
                            self.scroll_to(state, layout, target, cx)
                        }
                    }
                }
            }
            RoutedEvent::Key(KeyEvent { key, modifiers, .. }) => {
                self.handle_key(state, key, modifiers, layout)
            }
            RoutedEvent::Action(crate::a11y::A11yAction::Click) if !self.items.is_empty() => {
                crate::Handled::Event(IconGridEvent::ItemActivated {
                    idx: layout.selected_idx.min(self.items.len() - 1),
                })
            }
            _ => crate::Handled::Ignored,
        }
    }

    const SCROLLS_OWN_ROWS: bool = true;

    fn state_summary(&self, state: &Self::State) -> crate::interactive::StateSummary {
        let (selected, scroll) = self.resolved(state);
        crate::interactive::StateSummary::scroll(scroll).with_selected_idx(Some(selected))
    }

    fn scrolled_to_row(&self, row: usize) -> Option<Self> {
        Some(Self {
            scroll_offset: row,
            ..self.clone()
        })
    }

    /// A selection the app moved (a new descriptor `selected_idx`) that
    /// lies outside the viewport scrolls its row into view, the way a
    /// selection the grid's own keys/clicks moved does through
    /// [`Self::select`] — the same split
    /// [`crate::primitives::list::ListView::settle`]'s own doc describes:
    /// `select` handles a move this grid made itself, `settle` catches
    /// one the app made.
    fn settle(&self, state: &mut IconGridState, layout: &IconGridPrimitiveLayout) -> bool {
        if state.followed_selection == Some(self.selected_idx) {
            return false;
        }
        state.followed_selection = Some(self.selected_idx);
        let (selected, _) = self.resolved(state);
        if selected != self.selected_idx || selected >= self.items.len() {
            return false;
        }
        let columns = layout.layout.columns.max(1);
        state.scroll.follow_selection(
            self.scroll_offset,
            layout.layout.viewport_rows(),
            selected / columns,
        )
    }

    /// The scrollbar, if any, then every visible tile as
    /// [`IconGridSubPart::Item`], widget-local, so the runtime's hover and
    /// press name the tile under the pointer — built straight from
    /// [`IconGridLayout::hit_regions`], which is already in that space
    /// (see [`IconGridPrimitiveLayout::hit_test`]). The scrollbar comes
    /// first so a hover lookup that takes the first matching region
    /// agrees with press handling, which also checks the scrollbar
    /// before any tile underneath it.
    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, crate::interactive::SubTarget)> {
        let mut out: Vec<(Rect, crate::interactive::SubTarget)> = Vec::new();
        if let Some(sb) = &layout.vscrollbar {
            out.push((
                Rect::new(
                    sb.track.x - layout.area.x,
                    sb.track.y - layout.area.y,
                    sb.track.width,
                    sb.track.height,
                ),
                IconGridSubPart::Scrollbar.sub_target(),
            ));
        }
        out.extend(
            layout
                .layout
                .hit_regions
                .iter()
                .filter_map(|(rect, hit)| match hit {
                    IconGridHit::Item(idx) => {
                        Some((*rect, IconGridSubPart::Item(*idx).sub_target()))
                    }
                    IconGridHit::Empty => None,
                }),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon() -> Icon {
        Icon::new("\u{f15b}", "F")
    }

    fn item(name: &str) -> IconGridItem {
        IconGridItem {
            id: WidgetId::new(format!("file:{name}")),
            icon: icon(),
            image: None,
            label: StyledText::plain(name),
            detail: None,
            decoration: Decoration::Normal,
        }
    }

    fn grid(n: usize) -> IconGrid {
        IconGrid {
            id: WidgetId::new("icon_grid:test"),
            items: (0..n).map(|i| item(&format!("item-{i}"))).collect(),
            selected_idx: 0,
            has_focus: true,
            scroll_offset: 0,
            tile_size: None,
        }
    }

    // ── layout ───────────────────────────────────────────────────────

    #[test]
    fn layout_computes_expected_column_count() {
        // 20 items, 40-col rect, 10-wide tiles: floor(40 / 10) = 4 columns.
        let g = grid(20);
        let layout = g.layout(40.0, 100.0, 10.0, 10.0);
        assert_eq!(layout.columns, 4);
    }

    #[test]
    fn layout_wraps_items_into_rows_left_to_right() {
        let g = grid(10);
        let layout = g.layout(40.0, 100.0, 10.0, 10.0);
        // 4 columns: row 0 = items 0..4, row 1 = items 4..8.
        let row0: Vec<usize> = layout
            .visible_tiles
            .iter()
            .filter(|t| t.bounds.y == 0.0)
            .map(|t| t.item_idx)
            .collect();
        assert_eq!(row0, vec![0, 1, 2, 3]);
        let row1: Vec<usize> = layout
            .visible_tiles
            .iter()
            .filter(|t| t.bounds.y == 10.0)
            .map(|t| t.item_idx)
            .collect();
        assert_eq!(row1, vec![4, 5, 6, 7]);
    }

    #[test]
    fn layout_reflows_on_resize() {
        let g = grid(20);
        let wide = g.layout(40.0, 100.0, 10.0, 10.0);
        assert_eq!(wide.columns, 4);
        let narrow = g.layout(20.0, 100.0, 10.0, 10.0);
        assert_eq!(narrow.columns, 2);
        // Item 3 is on row 0 at 4 columns, but row 1 at 2 columns.
        let wide_row = wide
            .visible_tiles
            .iter()
            .find(|t| t.item_idx == 3)
            .unwrap()
            .bounds
            .y;
        let narrow_row = narrow
            .visible_tiles
            .iter()
            .find(|t| t.item_idx == 3)
            .unwrap()
            .bounds
            .y;
        assert_eq!(wide_row, 0.0);
        assert_eq!(narrow_row, 10.0);
    }

    #[test]
    fn layout_clips_the_last_row_to_the_viewport() {
        let g = grid(8); // 4 cols -> 2 rows at 10-tall tiles.
        let layout = g.layout(40.0, 15.0, 10.0, 10.0);
        let last = layout
            .visible_tiles
            .iter()
            .find(|t| t.item_idx == 4)
            .unwrap();
        assert_eq!(last.bounds.height, 5.0);
    }

    #[test]
    fn layout_on_empty_items_has_no_tiles() {
        let g = grid(0);
        let layout = g.layout(40.0, 100.0, 10.0, 10.0);
        assert!(layout.visible_tiles.is_empty());
        assert_eq!(layout.resolved_scroll_offset, 0);
    }

    #[test]
    fn layout_never_moves_the_viewport_to_follow_selection() {
        // The pure layout function never pulls `scroll_offset` towards
        // `selected_idx` — see `IconGridLayout::resolved_scroll_offset`'s
        // own doc. That correction is `Interactive::handle`'s job alone
        // (`widget_contract_icon_grid.rs`'s
        // `arrow_keys_scroll_an_off_screen_selection_into_view`), so a
        // selection outside the caller's chosen `scroll_offset` just
        // paints nothing visible instead of silently overriding it.
        let mut g = grid(20); // 4 cols -> 5 rows at 10-tall tiles.
        g.selected_idx = 16; // row 4
        g.scroll_offset = 0;
        let layout = g.layout(40.0, 20.0, 10.0, 10.0); // 2 visible rows.
        assert_eq!(layout.resolved_scroll_offset, 0);
        assert!(!layout
            .visible_tiles
            .iter()
            .any(|t| t.item_idx == g.selected_idx));
    }

    // ── hit_test ─────────────────────────────────────────────────────

    #[test]
    fn hit_test_resolves_to_the_right_item() {
        let g = grid(20);
        let layout = g.layout(40.0, 100.0, 10.0, 10.0);
        // Column 2, row 1 -> item 4*1 + 2 = 6.
        assert_eq!(layout.hit_test(25.0, 15.0), IconGridHit::Item(6));
    }

    #[test]
    fn hit_test_outside_any_tile_is_empty() {
        let g = grid(3);
        let layout = g.layout(40.0, 100.0, 10.0, 10.0);
        assert_eq!(layout.hit_test(5.0, 50.0), IconGridHit::Empty);
    }

    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn primitive_layout_hit_test_is_area_relative() {
        let g = grid(20);
        let ctx = crate::primitive::LayoutCtx::new(16.0, 8.0, false);
        let area = Rect::new(100.0, 50.0, 400.0, 400.0);
        let layout = crate::primitive::Primitive::layout(&g, &ctx, area);
        let tile0 = layout
            .layout
            .visible_tiles
            .iter()
            .find(|t| t.item_idx == 0)
            .unwrap()
            .bounds;
        assert_eq!(
            layout.hit_test(area.x + tile0.x + 1.0, area.y + tile0.y + 1.0),
            IconGridHit::Item(0)
        );
    }

    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn primitive_id_recovers_the_grids_own_id() {
        use crate::primitive::Primitive;
        let g = grid(3);
        assert_eq!(
            Primitive::id(&g).map(|id| id.as_str()),
            Some("icon_grid:test")
        );
    }

    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn interactive_focus_is_a_tab_stop() {
        use crate::interactive::{FocusSpec, Interactive};
        let g = grid(3);
        assert_eq!(Interactive::focus(&g), FocusSpec::Stop);
    }

    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn sub_regions_address_every_visible_tile() {
        use crate::interactive::Interactive;
        let g = grid(20);
        let ctx = crate::primitive::LayoutCtx::new(16.0, 8.0, false);
        let layout = crate::primitive::Primitive::layout(&g, &ctx, Rect::new(0.0, 0.0, 40.0, 20.0));
        let regions = Interactive::sub_regions(&g, &layout);
        let extra = if layout.vscrollbar.is_some() { 1 } else { 0 };
        assert_eq!(regions.len(), layout.layout.visible_tiles.len() + extra);
        for tile in &layout.layout.visible_tiles {
            assert!(regions.iter().any(|(rect, sub)| *rect == tile.bounds
                && *sub == IconGridSubPart::Item(tile.item_idx).sub_target()));
        }
        if layout.vscrollbar.is_some() {
            assert!(regions
                .iter()
                .any(|(_, sub)| *sub == IconGridSubPart::Scrollbar.sub_target()));
        }
    }

    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    fn icon_grid_layout_for(g: &IconGrid, width: f32, height: f32) -> IconGridPrimitiveLayout {
        let ctx = crate::primitive::LayoutCtx::new(16.0, 8.0, false);
        crate::primitive::Primitive::layout(g, &ctx, Rect::new(0.0, 0.0, width, height))
    }

    /// A selection the app moves below the viewport scrolls into view
    /// through `settle`, once per new selection; a scroll the app pins
    /// on its first frame stands — the grid-equivalent of
    /// `list::settle_scrolls_a_selection_the_app_moved_into_view_once`.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn settle_scrolls_a_selection_the_app_moved_into_view_once() {
        use crate::interactive::Interactive;
        let mut g = grid(40);
        g.tile_size = Some((10.0, 10.0)); // 4 columns, 10 rows.
        g.selected_idx = 36; // row 9.
        let mut state = IconGridState::default();
        let layout = icon_grid_layout_for(&g, 40.0, 20.0); // 2 visible rows.
        assert!(Interactive::settle(&g, &mut state, &layout));
        let scroll = g.live(Some(&state)).scroll_offset;
        let rows = layout.layout.viewport_rows();
        assert!(scroll <= 9 && 9 < scroll + rows, "{scroll}");
        assert!(!Interactive::settle(&g, &mut state, &layout));

        let mut pinned = g.clone();
        pinned.scroll_offset = 1;
        let mut state = IconGridState::default();
        let layout = icon_grid_layout_for(&pinned, 40.0, 20.0);
        assert!(!Interactive::settle(&pinned, &mut state, &layout));
        assert_eq!(pinned.live(Some(&state)).scroll_offset, 1);
    }

    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn sub_regions_round_trip_through_sub_target() {
        let target = IconGridSubPart::Item(7).sub_target();
        assert_eq!(
            IconGridSubPart::from_sub_target(target),
            Some(IconGridSubPart::Item(7))
        );
        assert_eq!(IconGridSubPart::Item(7).item(), Some(7));
    }

    // ── icon_grid_move_selection ─────────────────────────────────────

    #[test]
    fn left_right_wrap_across_rows() {
        // 4 columns: item 4 is row 1 col 0; Left from it lands on item 3
        // (row 0 col 3) — a plain decrement, which is the "wrap" the
        // issue describes.
        assert_eq!(icon_grid_move_selection(4, 20, 4, 1, IconGridNav::Left), 3);
        assert_eq!(icon_grid_move_selection(3, 20, 4, 1, IconGridNav::Right), 4);
    }

    #[test]
    fn left_at_zero_is_clamped() {
        assert_eq!(icon_grid_move_selection(0, 20, 4, 1, IconGridNav::Left), 0);
    }

    #[test]
    fn right_at_last_item_is_clamped() {
        assert_eq!(
            icon_grid_move_selection(19, 20, 4, 1, IconGridNav::Right),
            19
        );
    }

    #[test]
    fn up_down_move_by_one_column_count() {
        assert_eq!(icon_grid_move_selection(6, 20, 4, 1, IconGridNav::Up), 2);
        assert_eq!(icon_grid_move_selection(6, 20, 4, 1, IconGridNav::Down), 10);
    }

    #[test]
    fn up_at_top_row_keeps_the_column() {
        assert_eq!(icon_grid_move_selection(2, 20, 4, 1, IconGridNav::Up), 2);
    }

    #[test]
    fn down_past_the_end_clamps_to_the_last_item() {
        // 20 items, 4 cols -> last row is items 16..20. Down from item
        // 18 (row 4 col 2) would land on item 22, past the end.
        assert_eq!(
            icon_grid_move_selection(18, 20, 4, 1, IconGridNav::Down),
            19
        );
    }

    #[test]
    fn home_and_end() {
        assert_eq!(icon_grid_move_selection(10, 20, 4, 1, IconGridNav::Home), 0);
        assert_eq!(icon_grid_move_selection(10, 20, 4, 1, IconGridNav::End), 19);
    }

    #[test]
    fn page_up_and_page_down_move_by_page_rows_rows() {
        assert_eq!(
            icon_grid_move_selection(18, 30, 4, 2, IconGridNav::PageDown),
            26
        );
        assert_eq!(
            icon_grid_move_selection(18, 30, 4, 2, IconGridNav::PageUp),
            10
        );
    }

    #[test]
    fn move_selection_on_empty_grid_is_unchanged() {
        assert_eq!(icon_grid_move_selection(0, 0, 4, 1, IconGridNav::Right), 0);
    }

    // ── serde ────────────────────────────────────────────────────────

    #[test]
    fn icon_grid_roundtrip_serde() {
        let g = grid(3);
        let json = serde_json::to_string(&g).unwrap();
        let back: IconGrid = serde_json::from_str(&json).unwrap();
        assert_eq!(g, back);
    }

    #[test]
    fn icon_grid_item_without_optional_fields_deserializes() {
        let json = serde_json::json!({
            "id": "file:a",
            "icon": {"glyph": "f", "fallback": "F"},
            "label": {"spans": [{"text": "a.txt", "fg": null, "bg": null, "bold": false, "italic": false, "underline": false}]}
        });
        let item: IconGridItem = serde_json::from_value(json).unwrap();
        assert!(item.image.is_none());
        assert!(item.detail.is_none());
        assert_eq!(item.decoration, Decoration::Normal);
    }

    // ── a11y ─────────────────────────────────────────────────────────

    #[test]
    fn a11y_children_mark_the_selected_tile() {
        use crate::a11y::A11yPrimitive;
        let mut g = grid(3);
        g.selected_idx = 1;
        let children = g.a11y_children();
        assert_eq!(children.len(), 3);
        assert_eq!(children[1].info.selected, Some(true));
        assert_eq!(children[0].info.selected, Some(false));
    }

    #[test]
    fn a11y_focus_key_tracks_selected_idx() {
        use crate::a11y::A11yPrimitive;
        let mut g = grid(3);
        g.selected_idx = 2;
        assert_eq!(g.a11y_focus_key(), Some("item.2".to_string()));
    }

    // ── `Primitive` TUI paint_cells parity ───────────────────────────

    #[cfg(feature = "tui")]
    mod tui_paint {
        use super::*;
        use crate::primitive::{LayoutCtx, Primitive};
        use crate::theme::Theme;
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        fn render(g: &IconGrid, area: Rect) -> ratatui::buffer::Buffer {
            let ctx = LayoutCtx::new(1.0, 1.0, false);
            let layout = Primitive::layout(g, &ctx, area);
            let mut terminal =
                Terminal::new(TestBackend::new(area.width as u16, area.height as u16))
                    .expect("test terminal");
            terminal
                .draw(|frame| {
                    Primitive::paint_cells(
                        g,
                        &layout,
                        &mut crate::tui::BufferCellSurface::new(frame.buffer_mut()),
                        &crate::PaintEnv::new(&Theme::default(), &crate::Style::default()),
                    );
                })
                .expect("draw");
            terminal.backend().buffer().clone()
        }

        #[test]
        fn two_row_tile_paints_glyph_then_label() {
            let g = grid(1);
            let area = Rect::new(0.0, 0.0, 12.0, 4.0);
            let buf = render(&g, area);
            let row1: String = (0..12)
                .map(|x| buf.cell((x, 1)).unwrap().symbol().chars().next().unwrap())
                .collect();
            assert!(
                row1.contains("item-0"),
                "label row must contain the item's name, got {row1:?}"
            );
        }

        #[test]
        fn short_rect_falls_back_to_one_row_tile() {
            let g = grid(1);
            let area = Rect::new(0.0, 0.0, 20.0, 1.0);
            let buf = render(&g, area);
            let row0: String = (0..20)
                .map(|x| buf.cell((x, 0)).unwrap().symbol().chars().next().unwrap())
                .collect();
            assert!(
                row0.contains("item-0"),
                "one-row fallback must still show the name on the only row, got {row0:?}"
            );
        }

        #[test]
        fn short_rect_one_row_fallback_truncates_in_the_right_tile() {
            // Two 10-wide tiles side by side (tx = 0 and tx = 10). The
            // second tile's label is long enough to need truncation —
            // the `…` must land inside that tile's own 10-cell span,
            // not bleed into the first tile's.
            let mut g = grid(2);
            g.tile_size = Some((10.0, 2.0));
            g.items[1].label = StyledText::plain("a-very-long-file-name");
            let area = Rect::new(0.0, 0.0, 20.0, 1.0);
            let buf = render(&g, area);
            let row0: Vec<char> = (0..20)
                .map(|x| buf.cell((x, 0)).unwrap().symbol().chars().next().unwrap())
                .collect();
            let first_tile = &row0[0..10];
            let second_tile = &row0[10..20];
            assert!(
                !first_tile.contains(&'…'),
                "ellipsis must not bleed into the first tile, got {row0:?}"
            );
            assert!(
                second_tile.contains(&'…'),
                "ellipsis must land inside the truncating (second) tile, got {row0:?}"
            );
        }

        #[test]
        fn selected_tile_paints_with_the_selection_background() {
            let mut g = grid(1);
            g.has_focus = true;
            g.selected_idx = 0;
            let area = Rect::new(0.0, 0.0, 12.0, 4.0);
            let buf = render(&g, area);
            let theme = Theme::default();
            let sel_bg = crate::tui::ratatui_color(theme.selected_bg);
            assert_eq!(buf.cell((0, 0)).unwrap().bg, sel_bg);
        }
    }

    /// The tile painter, two-row tiles and the one-row fallback, with
    /// and without Nerd Font glyphs, cell-for-cell against the golden.
    #[cfg(feature = "tui")]
    #[test]
    fn cell_paint_matches_the_golden() {
        use crate::primitive::{LayoutCtx, Primitive};
        use crate::tui::cell_surface::oracle;

        let theme = crate::Theme::default();
        let style = crate::Style::default();
        let mut g = grid(7);
        g.items[1].label = StyledText::plain("a-much-longer-name.txt");
        g.items[2].icon = Icon::new("\u{4e2d}", "\u{6587}");
        g.items[3].label = StyledText::plain("\u{4e2d}\u{6587}\u{540d}\u{5b57}\u{957f}");
        g.selected_idx = 1;
        let paint = |g: &IconGrid, rect: Rect, nerd: bool, w: u16, h: u16| {
            let layout = Primitive::layout(g, &LayoutCtx::new(1.0, 1.0, nerd), rect);
            oracle::paint(w, h, |s| {
                Primitive::paint_cells(g, &layout, s, &crate::PaintEnv::new(&theme, &style));
            })
        };
        let tiles = paint(&g, Rect::new(1.0, 1.0, 40.0, 9.0), true, 42, 11);
        let fallback = paint(&g, Rect::new(0.0, 0.0, 40.0, 9.0), false, 40, 9);
        let one_row = paint(&g, Rect::new(0.0, 0.0, 30.0, 1.0), true, 30, 1);
        let mut unfocused = g.clone();
        unfocused.has_focus = false;
        let unfocused = paint(&unfocused, Rect::new(0.0, 0.0, 30.0, 1.0), false, 30, 1);
        oracle::assert_golden(
            "icon_grid",
            &[
                ("tiles", &tiles),
                ("fallback", &fallback),
                ("one_row", &one_row),
                ("unfocused", &unfocused),
            ],
        );
    }
}
