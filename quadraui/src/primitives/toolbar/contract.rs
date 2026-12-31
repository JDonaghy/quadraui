//! [`Toolbar`]'s widget contract: [`Primitive`] (one layout, one pixel
//! paint, one cell paint) plus [`Interactive`] (hover, press, click and
//! keyboard navigation), so a toolbar reaches every backend through
//! [`crate::backend::DrawsPrimitives::draw_primitive`]/`draw_dyn` and
//! sits in a [`crate::frame_tree::FrameTree`] as a
//! [`crate::frame::Surface::Widget`] without a `Backend` method pair of
//! its own.
//!
//! ## One layout, overflow included
//!
//! [`Primitive::layout`] branches on [`crate::primitive::Units`]: a cell
//! grid resolves through [`super::cell_layout`] (the exact resolver the
//! TUI rasteriser paints from), a pixel surface through
//! [`super::measure_button`] fed by the calling backend's own
//! [`crate::Backend::measure_text`]. Neither arm takes a per-call
//! options argument: overflow, orientation, the trailing-group clip
//! anchor and the vertical text alignment are all descriptor fields
//! ([`Toolbar::layout_options`], [`Toolbar::overflow_priorities`],
//! [`Toolbar::valign`]), so one `layout` call covers what the legacy
//! `_with_options`/`_with_overflow` entry-point family covers between
//! them. Both produce the same
//! [`ToolbarLayout`], in the widget's **own local space** (origin at the
//! painted rect) — the space [`Interactive::sub_regions`] and
//! [`crate::interactive::RoutedEvent::Pointer`]'s `local` both use, so
//! hit-testing needs no translation. [`Primitive::paint`] translates it
//! back by [`ToolbarPrimitiveLayout::area`]'s origin for the pixel
//! painter, which paints in surface-absolute coordinates.
//!
//! ## Interaction state
//!
//! [`ToolbarState`] is the live counterpart of the `hovered_id` /
//! `pressed_id` pair every `draw_toolbar*` entry point takes from its
//! host, and of [`Toolbar::focused_index`] for the keyboard cursor. It
//! implements [`crate::primitive::PaintState`], so the index half of
//! that state reaches a painter through the shared trait rather than a
//! per-widget sidecar.

use crate::a11y::A11yAction;
use crate::behaviour::nav::{FlatNav, NavKey};
use crate::event::{Key, MouseButton, NamedKey, Rect};
use crate::interactive::{
    EventCx, FocusSpec, Interactive, KeyEvent, PointerKind, RoutedEvent, SubTarget, WidgetAction,
};
use crate::primitive::{LayoutCtx, PaintState, Primitive, Size, Units};
use crate::types::WidgetId;
use crate::Handled;

use super::{
    Toolbar, ToolbarButton, ToolbarEvent, ToolbarHit, ToolbarItemKind, ToolbarItemMeasure,
    ToolbarLayout, ToolbarSplitPart, ToolbarVAlign, MENU_BUTTON_CARET_PX,
};

/// Cell-unit width of a [`ToolbarButton::MenuButton`]'s trailing `▾`
/// affordance — the two cells `super::cell_item_width`'s own
/// `MenuButton` arm reserves (`" ▾"`), the cell-grid counterpart of
/// [`MENU_BUTTON_CARET_PX`].
// Read by the cell-grid `Primitive::layout` branch, so a build with no
// terminal backend compiled in has no caller for it.
#[cfg_attr(not(feature = "tui"), allow(dead_code))]
const MENU_BUTTON_CARET_CELLS: f32 = 2.0;

/// [`Primitive::Layout`] for [`Toolbar`]: the resolved
/// [`ToolbarLayout`], the area it was resolved for, and the two
/// unit-dependent facts a hit-test or a paint needs afterwards.
///
/// `#[non_exhaustive]`: a future field add here is additive, the same
/// convention [`ToolbarLayout`] itself follows.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarPrimitiveLayout {
    /// Absolute area [`Primitive::layout`] was called with.
    pub area: Rect,
    /// The bar-relative layout itself — every `bounds` in it has its
    /// origin at `area`'s own origin, not at the surface origin.
    pub layout: ToolbarLayout,
    /// Where button/label text paints within a slot taller than one text
    /// row — the resolving descriptor's own [`Toolbar::valign`], carried
    /// here so [`Primitive::paint`]/[`Primitive::paint_cells`] need no
    /// options argument of their own.
    pub valign: ToolbarVAlign,
    /// Main-axis extent of a [`ToolbarButton::MenuButton`]'s trailing
    /// `▾` affordance in the unit this layout was resolved in —
    /// [`MENU_BUTTON_CARET_PX`] on a pixel surface,
    /// [`MENU_BUTTON_CARET_CELLS`] on a cell grid. Carving the dropdown
    /// arrow's own sub-region out of a menu button's slot needs it, and
    /// the resolved layout is otherwise unit-agnostic.
    pub caret_extent: f32,
    /// The button list `layout`'s own `item_idx`s address, when it
    /// differs from [`Toolbar::buttons`] — a bar narrow enough that a
    /// top-level [`ToolbarButton::Group`] degraded (see `GroupDegradeTier`)
    /// resolves against this tiered list instead, on either a cell grid or
    /// a pixel surface's plain `Clip`/`Horizontal` shape. `None` when
    /// nothing degraded, or on a shape the degrade ladder doesn't reach
    /// (`Wrap`/`Menu` overflow, a vertical rail), meaning `layout`'s
    /// indices already address [`Toolbar::buttons`] directly.
    pub(crate) effective_buttons: Option<Vec<ToolbarButton>>,
    /// The unit this layout was resolved in: a cell grid paints a button's
    /// label on one text row of its slot, a pixel surface paints the
    /// slot's pill (`super::pill_rect`).
    pub(crate) units: Units,
    /// One text row in the unit this layout was resolved in — `1.0` on a
    /// cell grid, [`LayoutCtx::line_height`] on a pixel surface. The row
    /// pitch a [`ToolbarButton::Combo`]'s popup list resolves at.
    pub(crate) row_height: f32,
}

impl ToolbarPrimitiveLayout {
    /// Which part of the toolbar sits under widget-local `(x, y)` — the
    /// descriptor's own [`ToolbarLayout::hit_test`], named here so a
    /// caller holding this layout doesn't have to reach through the
    /// `layout` field for it.
    pub fn hit_test(&self, x: f32, y: f32) -> ToolbarHit {
        self.layout.hit_test(x, y)
    }

    /// Translate a bar-relative `rect` — one of `self.layout`'s own
    /// bounds — into surface-absolute space, by `self.area`'s own
    /// origin. The anchor space [`ToolbarEvent::MenuRequested`]/
    /// [`ToolbarEvent::OverflowRequested`] report their own `rect` in,
    /// matching every other `*MenuRequested`/`ContextMenuRequested`
    /// event's `position`.
    fn absolute(&self, rect: Rect) -> Rect {
        Rect::new(
            self.area.x + rect.x,
            self.area.y + rect.y,
            rect.width,
            rect.height,
        )
    }
}

// ── Primitive ───────────────────────────────────────────────────────

/// Translate every rect in `layout` by `(dx, dy)` — the bar-relative
/// layout [`Primitive::layout`] resolves, moved into the
/// surface-absolute space [`super::native_surface_paint::paint`] paints
/// in.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
fn translate_toolbar_layout(mut layout: ToolbarLayout, dx: f32, dy: f32) -> ToolbarLayout {
    let shift = |r: &mut Rect| {
        r.x += dx;
        r.y += dy;
    };
    shift(&mut layout.bar_bounds);
    for vis in &mut layout.visible_items {
        shift(&mut vis.bounds);
        for child in &mut vis.group_children {
            shift(&mut child.bounds);
        }
    }
    layout
}

/// `rect`'s size as a zero-origin cell area, through the same
/// [`crate::tui::backend::q_rect_to_ratatui`] rounding
/// [`Primitive::paint_cells`] converts the absolute rect with — so the
/// layout a hit test reads and the cells a paint writes can't disagree
/// about the bar's width by a rounding step on a fractional rect.
#[cfg(feature = "tui")]
fn cell_area(rect: Rect) -> ratatui::layout::Rect {
    let absolute = crate::tui::backend::q_rect_to_ratatui(rect);
    ratatui::layout::Rect {
        x: 0,
        y: 0,
        width: absolute.width,
        height: absolute.height,
    }
}

/// `env`'s own [`crate::PaintEnv::theme`], with
/// [`crate::theme::Theme::header_bg`]/[`crate::theme::Theme::foreground`]
/// overridden by `env`'s cascading [`crate::style::StyleContext::surface`]/
/// [`crate::style::StyleContext::fg`], when set. `bar_bg`/`fg` throughout
/// [`super::native_surface_paint`] and [`super::cell_paint`] are both
/// derived from one `theme: &Theme` argument via `bar.bg.unwrap_or(theme
/// .header_bg)`/`theme.foreground` — overriding the two fields once here,
/// before either painter runs, reaches every one of their call sites
/// without threading the context through each signature. An env carrying
/// the empty context (every call site that never sets one) returns
/// `*env.theme()` unchanged, so a bar with no ancestor context paints
/// exactly as before this function existed; a bar with its own explicit
/// [`Toolbar::bg`] still wins outright, since that field is read from
/// `bar.bg` first and only falls through to `theme.header_bg` — the
/// context-overridden copy included — when `bar.bg` is `None`.
fn theme_for_context(env: &crate::PaintEnv) -> crate::theme::Theme {
    let mut theme = *env.theme();
    if let Some(surface) = env.style_context.surface {
        theme.header_bg = surface;
    }
    if let Some(fg) = env.style_context.fg {
        theme.foreground = fg;
    }
    theme
}

impl Primitive for Toolbar {
    type Layout = ToolbarPrimitiveLayout;
    type Event = ToolbarEvent;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// Round-trips through [`crate::frame::OwnedContent::Toolbar`],
    /// which replays through
    /// [`crate::backend::DrawsPrimitives::draw_primitive`] — this same
    /// layout and painter, descriptor options included — and reports
    /// [`crate::frame::FrameZone::Widget`].
    fn capture(&self) -> crate::frame::OwnedContent {
        crate::frame::OwnedContent::Toolbar(self.clone())
    }

    /// The bar's own intrinsic main-axis extent: the summed width of
    /// every item, clamped to `avail`, with one text row on the cross
    /// axis — two, when any top-level [`ToolbarButton::Group`] carries a
    /// `caption` (see [`super::cell_paint::draw_group_horizontal`]'s own
    /// caption row on a cell grid, [`super::native_surface_paint::paint_group`]'s
    /// on a pixel surface), or holds a
    /// [`crate::primitives::button::ButtonSize::Large`] child (see that
    /// same function's own stacked-content row on a cell grid,
    /// `native_surface_paint::paint_large_action` on a pixel surface); three,
    /// when a single `Group` both carries a `caption` and holds a `Large`
    /// child, since the caption then needs its own row *below* the
    /// stacked icon+label pair (see [`super::cell_layout::group_caption_row`]).
    /// A [`ToolbarButton::Stack`] child needs one row per stacked button
    /// ([`super::group_content_rows`]), plus the caption's own row; the
    /// tallest group sets the bar's height.
    /// A container that stretches its children ignores this; one that
    /// sizes a toolbar to its content gets a strip exactly as wide (and
    /// as tall) as the buttons it holds need.
    fn measure(&self, ctx: &LayoutCtx, avail: Size) -> crate::NaturalSize {
        // Both arms are unit-agnostic code in the widget module: the
        // cell measurer is `cell_item_width` (which needs no terminal
        // backend compiled in), the pixel one `measure_button_slot`'s
        // `button_padding`-widened formula every GUI wrapper shares.
        let total: f32 = match ctx.units() {
            Units::Cells => self.buttons.iter().map(super::cell_item_width).sum(),
            Units::Pixels => {
                let measure = crate::primitives::layout_metrics::LayoutCtxMeasure {
                    ctx,
                    role: crate::FontRole::Chrome,
                };
                self.buttons
                    .iter()
                    .map(|btn| super::measure_button_slot(&measure, btn, self.button_padding))
                    .sum()
            }
        };
        // Shared by both arms, in whichever unit a line is counted in:
        // each `Group` needs its content rows (`group_content_rows` — 2
        // for a `Large` child's icon over label, a `Stack`'s own `rows`)
        // plus one more for a caption, which never shares a content row
        // (see `cell_layout::group_caption_row`). The tallest group sets
        // the bar's height.
        let lines = self
            .buttons
            .iter()
            .map(|btn| match btn {
                ToolbarButton::Group { items, caption, .. } => {
                    super::group_content_rows(items) + usize::from(caption.is_some())
                }
                _ => 1,
            })
            .max()
            .unwrap_or(1) as f32;
        let row = match ctx.units() {
            Units::Cells => lines,
            Units::Pixels => {
                let base = ctx.line_height * lines;
                // `button_padding`/`button_height` grow the bar's own
                // natural height so a host that doesn't explicitly size
                // the bar still gets the breathing room they ask for —
                // see [`Toolbar::button_padding`]'s own doc. Pixel-only,
                // same as the paint-time pill geometry they drive.
                (base + 2.0 * self.button_padding).max(self.button_height.unwrap_or(0.0))
            }
        };
        crate::NaturalSize::new(Some(total.min(avail.width)), Some(row))
    }

    /// Resolve the bar-relative layout for `rect`, in whichever unit the
    /// caller measures in — see this module's own doc.
    ///
    /// Overflow, orientation and the trailing-group clip anchor all come
    /// off the descriptor ([`Toolbar::layout_options`] plus
    /// [`Toolbar::overflow_priorities`]), so this is the only layout a
    /// bar needs: a [`super::ToolbarOverflow::Wrap`] descriptor wraps
    /// here, a [`super::ToolbarOverflow::Menu`] one grows the trailing
    /// `»` affordance, and a [`super::ToolbarOrientation::Vertical`] one
    /// stacks — with no per-call options argument and no second entry
    /// point. A default descriptor resolves byte-identically to the
    /// plain `Clip`/`Horizontal` path, which both overflow resolvers
    /// delegate to for [`super::ToolbarOverflow::Clip`].
    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> Self::Layout {
        let options = self.layout_options();
        // `ctx.units()` is a reliable *runtime* discriminator between a
        // TUI caller and a pixel-backend one even when both features are
        // compiled into the same binary — see `LayoutCtx::units`'s own
        // doc.
        #[cfg(feature = "tui")]
        {
            if matches!(ctx.units(), Units::Cells) {
                // The same resolver the cell rasteriser paints from
                // (group degrade tiers included, wrapped rows past the
                // bar's own height demoted to un-clickable), fed a
                // zero-origin area so the result is already
                // bar-relative.
                let area = cell_area(rect);
                let (effective, layout) =
                    super::cell_layout::tui_toolbar_effective_layout_with_overflow(
                        self,
                        area,
                        options,
                        &self.overflow_priorities,
                        self.valign,
                    );
                return ToolbarPrimitiveLayout {
                    area: rect,
                    layout,
                    valign: self.valign,
                    caret_extent: MENU_BUTTON_CARET_CELLS,
                    effective_buttons: Some(effective.buttons),
                    units: Units::Cells,
                    row_height: 1.0,
                };
            }
        }
        // Button labels, inline labels and key hints are chrome —
        // painted in the backend's UI font by `native_surface_paint`
        // — so this measures them through the calling backend's own
        // `Backend::measure_text` for `FontRole::Chrome`, the exact
        // formula `measure_button_slot` shares with every pixel wrapper,
        // widened by `button_padding` on an `Action`/`MenuButton` slot.
        // Without a measurer in reach (`LayoutCtx::new`) it degrades to
        // the `ctx.char_width` approximation.
        let measure = crate::primitives::layout_metrics::LayoutCtxMeasure {
            ctx,
            role: crate::FontRole::Chrome,
        };
        let pixel_item_width =
            |btn: &ToolbarButton| super::measure_button_slot(&measure, btn, self.button_padding);

        // Group degrade tiers only reach the plain `Clip`/`Horizontal`
        // shape — the same scope the cell-grid resolver already keeps
        // (see `cell_layout::tui_toolbar_effective_layout_with_overflow`'s
        // own doc): `Wrap`, `Menu` and a vertical rail have no
        // `GroupDegradeTier` of their own. A `Group` too wide for `rect`
        // here degrades through `super::toolbar_effective` fed this
        // backend's own glyph widths, the exact ladder a terminal session
        // already walks in cells — so a GTK/macOS/Win-GUI ribbon drops a
        // group to icon-only (then flat) under the same relative overflow
        // a TUI toolbar would, instead of just clipping it.
        if options.overflow == super::ToolbarOverflow::Clip
            && options.orientation == super::ToolbarOrientation::Horizontal
        {
            let effective = super::toolbar_effective(self, rect.width, pixel_item_width);
            let mut layout =
                effective.layout_with_options(0.0, 0.0, rect.width, rect.height, options, |btn| {
                    ToolbarItemMeasure::new(pixel_item_width(btn))
                });
            exclude_group_caption_from_children(
                &mut layout,
                &effective,
                rect.height,
                ctx.line_height,
            );
            return ToolbarPrimitiveLayout {
                area: rect,
                layout,
                valign: self.valign,
                caret_extent: MENU_BUTTON_CARET_PX,
                effective_buttons: Some(effective.buttons),
                units: Units::Pixels,
                row_height: ctx.line_height,
            };
        }

        // A `Wrap` bar measures each line at one text row; the other two
        // keep the whole rect as the single line's height — the same
        // split every pixel wrapper's own `*_layout_with_overflow` makes.
        let line_height = if options.overflow == super::ToolbarOverflow::Wrap {
            ctx.line_height
        } else {
            rect.height
        };
        let mut layout = self.layout_with_overflow(
            0.0,
            0.0,
            rect.width,
            line_height,
            options,
            &self.overflow_priorities,
            |btn| ToolbarItemMeasure::new(pixel_item_width(btn)),
        );
        // Rows a `Wrap` layout placed past the requested height are kept
        // in `visible_items` (so a host can read `cross_extent` and grow
        // its rect) but marked un-clickable, matching what `paint`'s own
        // clip actually puts on screen.
        layout.demote_lines_past(options, rect.height);
        // Captions only paint on a horizontal `Group` (see
        // [`super::native_surface_paint::paint_group`]'s own doc); a
        // vertical rail stacks each item at its own main-axis size, so
        // there is no shared cross-axis slot height to carve a caption
        // strip out of.
        if options.orientation == super::ToolbarOrientation::Horizontal {
            exclude_group_caption_from_children(&mut layout, self, line_height, ctx.line_height);
        }
        ToolbarPrimitiveLayout {
            area: rect,
            layout,
            valign: self.valign,
            caret_extent: MENU_BUTTON_CARET_PX,
            effective_buttons: None,
            units: Units::Pixels,
            row_height: ctx.line_height,
        }
    }

    /// Runs the shared pixel painter every GUI wrapper already paints
    /// through, at the already-resolved layout translated into surface
    /// coordinates, tinting the button `env` reports hovered or pressed.
    fn paint(
        &self,
        layout: &Self::Layout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        let theme = theme_for_context(env);
        let theme = &theme;
        let style = env.style();
        #[cfg(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        {
            // The descriptor's own `focused_index` is the one piece of
            // paint state that is not pointer-derived, and the painter
            // reads it off `self` — or, once a `Group` has degraded (see
            // `Primitive::layout`'s `effective_buttons`), off the same
            // tiered/remapped bar `layout`'s own `item_idx`s address.
            // Recomputed here rather than carried on `layout` itself —
            // same split `super::cell_paint`'s own entry points already
            // keep between a layout call and a paint call — through the
            // real `surface` text measurer, so the tier this picks can
            // never drift from whichever one `Primitive::layout` already
            // committed to for the same bar and the same width.
            struct SurfaceMeasure<'a>(&'a dyn crate::paint_surface::PaintSurface);
            impl crate::primitives::layout_metrics::TextMeasure for SurfaceMeasure<'_> {
                fn width_of(&self, text: &str) -> f32 {
                    self.0.surface_measure_text(text).0
                }
            }
            let effective = layout.effective_buttons.as_ref().map(|_| {
                let measure = SurfaceMeasure(&*surface);
                super::toolbar_effective(self, layout.area.width, |btn| {
                    super::measure_button_slot(&measure, btn, self.button_padding)
                })
            });
            let bar: &Toolbar = effective.as_ref().unwrap_or(self);

            let (hovered, pressed) = self.interaction_ids(layout, env);
            let translated =
                translate_toolbar_layout(layout.layout.clone(), layout.area.x, layout.area.y);
            super::native_surface_paint::paint(
                bar,
                &translated,
                surface,
                theme,
                style,
                hovered.as_ref(),
                pressed.as_ref(),
                super::ToolbarPaintOptions {
                    valign: layout.valign,
                },
            );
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

    /// Delegates to the `super::cell_paint` entry point the descriptor
    /// asks for, tinting the button `env` reports hovered or pressed. A plain `Clip`/`Horizontal` bar goes through
    /// [`super::cell_paint::draw_toolbar_with_options`], the only cell
    /// painter that honours [`Toolbar::valign`]; a wrapping, menu-overflow
    /// or vertical bar goes through
    /// [`super::cell_paint::draw_toolbar_with_overflow`], where every
    /// line is one row tall and `valign` has nothing to resolve.
    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &Self::Layout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        let theme = theme_for_context(env);
        let theme = &theme;
        let area = crate::tui::backend::q_rect_to_ratatui(layout.area);
        let options = self.layout_options();
        let (hovered, pressed) = self.interaction_ids(layout, env);
        let (hovered, pressed) = (hovered.as_ref(), pressed.as_ref());
        if options.overflow == super::ToolbarOverflow::Clip
            && options.orientation == super::ToolbarOrientation::Horizontal
        {
            let _ = super::cell_paint::draw_toolbar_with_options(
                cells,
                area,
                self,
                theme,
                hovered,
                pressed,
                super::ToolbarPaintOptions {
                    valign: layout.valign,
                },
            );
        } else {
            let _ = super::cell_paint::draw_toolbar_with_overflow(
                cells,
                area,
                self,
                theme,
                hovered,
                pressed,
                options,
                &self.overflow_priorities,
            );
        }
    }
}

// ── Pixel group-caption layout ───────────────────────────────────────

/// Shrink every captioned top-level [`ToolbarButton::Group`]'s own
/// children down to whichever side of its slot has room for a one-line
/// caption strip, on a pixel surface — the continuous-px/DIPs
/// counterpart of [`super::cell_layout`]'s own row-carving (see that
/// module's `group_caption_row`/`trim_caption_row`). `slot_height` is
/// the uniform cross-axis extent every top-level item shares
/// ([`Primitive::layout`]'s own `line_height`); `line_h` is one text
/// line's height (`ctx.line_height`) — the caption's own strip.
///
/// A slot shorter than two lines has no spare line to carve into, so
/// the children keep their full slot height and the caption silently
/// doesn't paint, the same graceful degrade a single-row TUI bar falls
/// back to. [`super::native_surface_paint::paint_group`] derives "is
/// there a caption strip" by comparing a child's own (possibly carved)
/// bounds against the group's own full slot, so this is the only place
/// that decision gets made — paint never re-derives it.
///
/// [`Toolbar::valign`] picks which side: `Bottom` puts the caption above
/// the content (content flush to the slot's own bottom edge, matching
/// where `Bottom` already paints every other item's text); every other
/// value puts it below, under the content.
///
/// The group's own [`VisibleToolbarItem::bounds`] is left untouched —
/// a `Group` slot is never itself clickable (only its children are, via
/// [`ToolbarLayout::hit_test`]), so there is nothing to carve there, and
/// [`super::native_surface_paint::paint_group`] needs the full slot to
/// stroke its shared border around.
pub(super) fn exclude_group_caption_from_children(
    layout: &mut ToolbarLayout,
    bar: &Toolbar,
    slot_height: f32,
    line_h: f32,
) {
    if line_h <= 0.0 || slot_height < line_h * 2.0 {
        return;
    }
    let content_height = slot_height - line_h;
    for vis in &mut layout.visible_items {
        if vis.kind != ToolbarItemKind::Group || vis.group_children.is_empty() {
            continue;
        }
        let Some(ToolbarButton::Group {
            caption: Some(_),
            items,
            ..
        }) = bar.buttons.get(vis.item_idx)
        else {
            continue;
        };
        let top = vis.bounds.y + (slot_height - content_height);
        for child in &mut vis.group_children {
            child.bounds.height = content_height;
            if bar.valign == ToolbarVAlign::Bottom {
                child.bounds.y = top;
            }
        }
        let content_y = if bar.valign == ToolbarVAlign::Bottom {
            top
        } else {
            vis.bounds.y
        };
        super::restack_group_children(&mut vis.group_children, items, content_y, content_height);
    }
}

// ── Sub-parts ───────────────────────────────────────────────────────

/// One addressable part of a painted [`Toolbar`] — what
/// [`Interactive::sub_regions`] names, so a driver can target "the
/// dropdown arrow of item 3" and a binding layer can turn a hit back
/// into a part it can name.
///
/// Every index addresses the button list the layout that produced it
/// was resolved against (a `Group` child additionally carries its own
/// index within that group's `items`): [`Toolbar::buttons`] on a pixel
/// surface, or on a cell grid wide enough that nothing degraded; a TUI
/// cell grid narrow enough to flatten a [`ToolbarButton::Group`]
/// addresses [`ToolbarPrimitiveLayout::effective_buttons`]'s tiered list
/// instead — see [`Toolbar::part_id`].
///
/// Round-trips through [`Self::sub_target`]/[`Self::from_sub_target`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolbarSubPart {
    /// A clickable item's slot — an [`ToolbarButton::Action`], a
    /// [`ToolbarButton::Field`], or a [`ToolbarButton::MenuButton`]'s
    /// body.
    Button(usize),
    /// One [`ToolbarButton::Group`] child's own slot inside the group's
    /// shared bracket.
    GroupChild {
        /// The owning `Group`'s index in [`Toolbar::buttons`].
        item: usize,
        /// The child's index in that `Group`'s [`super::group_leaves`] —
        /// its own `items`, with a [`ToolbarButton::Stack`]'s buttons
        /// expanded in place.
        child: usize,
    },
    /// A [`ToolbarButton::MenuButton`]'s trailing `▾` affordance.
    DropdownArrow(usize),
    /// The trailing `»` affordance a
    /// [`super::ToolbarOverflow::Menu`] layout paints when it dropped
    /// items.
    OverflowChevron,
}

impl ToolbarSubPart {
    /// This part's [`SubTarget`] tag: a kind in the high bits, the item
    /// index in the middle, a `Group` child index in the low bits — the
    /// same pack-into-one-`u64` convention
    /// [`crate::interactive::FocusStop`]'s own cell-packing example
    /// uses.
    pub fn sub_target(self) -> SubTarget {
        const MASK: u64 = 0xff_ffff;
        let (kind, item, child) = match self {
            Self::Button(i) => (1u64, i as u64, 0),
            Self::GroupChild { item, child } => (2, item as u64, child as u64),
            Self::DropdownArrow(i) => (3, i as u64, 0),
            Self::OverflowChevron => (4, 0, 0),
        };
        SubTarget((kind << 48) | ((item & MASK) << 24) | (child & MASK))
    }

    /// Decode a [`Self::sub_target`] tag back into a part, or `None` for
    /// a tag this widget never produced (another widget's sub-target).
    pub fn from_sub_target(sub: SubTarget) -> Option<Self> {
        const MASK: u64 = 0xff_ffff;
        let item = ((sub.0 >> 24) & MASK) as usize;
        let child = (sub.0 & MASK) as usize;
        match sub.0 >> 48 {
            1 => Some(Self::Button(item)),
            2 => Some(Self::GroupChild { item, child }),
            3 => Some(Self::DropdownArrow(item)),
            4 => Some(Self::OverflowChevron),
            _ => None,
        }
    }
}

/// The absolute centre of one toolbar sub-part in the bar `bar` — the
/// point a click must land on to hit it, resolved against the frame's
/// painted-layout record ([`crate::primitive::PaintedWidgets`]), which
/// every bar painted through
/// [`crate::backend::DrawsPrimitives::draw_dyn`] registers itself in.
///
/// `None` when `bar` didn't paint this frame, or when the named part
/// isn't on screen (an item clipped against the bar's trailing edge, a
/// dropdown arrow on a bar with no menu button, an absent `»`).
pub fn toolbar_part_center(bar: &WidgetId, part: ToolbarSubPart) -> Option<(f32, f32)> {
    crate::primitive::painted_sub_center(bar, part.sub_target())
}

/// Every addressable sub-part of a resolved toolbar layout, paired with
/// the [`SubTarget`] that names it, in the layout's own bar-relative
/// space.
///
/// Most-specific first: a menu button's dropdown arrow before the button
/// body that contains it, and a `Group`'s children before nothing at all
/// (the group slot itself is never clickable — see
/// [`ToolbarLayout::hit_test`]), so the first rect containing a point is
/// the right answer.
fn toolbar_sub_regions(layout: &ToolbarPrimitiveLayout) -> Vec<(Rect, SubTarget)> {
    let mut out = Vec::new();
    for vis in &layout.layout.visible_items {
        if vis.bounds.width <= 0.0 || vis.bounds.height <= 0.0 {
            continue;
        }
        match vis.kind {
            ToolbarItemKind::Group => {
                for child in &vis.group_children {
                    if child.bounds.width <= 0.0 || !child.clickable {
                        continue;
                    }
                    out.push((
                        child.bounds,
                        ToolbarSubPart::GroupChild {
                            item: vis.item_idx,
                            child: child.item_idx,
                        }
                        .sub_target(),
                    ));
                }
            }
            ToolbarItemKind::Combo if !vis.clickable => {}
            ToolbarItemKind::MenuButton | ToolbarItemKind::Combo => {
                let caret = layout.caret_extent.min(vis.bounds.width);
                if caret > 0.0 {
                    out.push((
                        Rect::new(
                            vis.bounds.x + vis.bounds.width - caret,
                            vis.bounds.y,
                            caret,
                            vis.bounds.height,
                        ),
                        ToolbarSubPart::DropdownArrow(vis.item_idx).sub_target(),
                    ));
                }
                out.push((
                    vis.bounds,
                    ToolbarSubPart::Button(vis.item_idx).sub_target(),
                ));
            }
            // Both halves of a split button name the same id (one shared
            // hover/pressed look); the chevron's own region comes first
            // so a point on it resolves to `DropdownArrow`.
            ToolbarItemKind::SplitButton if vis.clickable => {
                let chevron = vis
                    .action_id
                    .as_ref()
                    .and_then(|id| layout.layout.split_menu_rect(id, vis.bounds));
                if let Some(chevron) = chevron {
                    out.push((
                        chevron,
                        ToolbarSubPart::DropdownArrow(vis.item_idx).sub_target(),
                    ));
                }
                out.push((
                    vis.bounds,
                    ToolbarSubPart::Button(vis.item_idx).sub_target(),
                ));
            }
            ToolbarItemKind::Overflow => {
                out.push((vis.bounds, ToolbarSubPart::OverflowChevron.sub_target()));
            }
            ToolbarItemKind::Action | ToolbarItemKind::Field if vis.clickable => {
                out.push((
                    vis.bounds,
                    ToolbarSubPart::Button(vis.item_idx).sub_target(),
                ));
            }
            // A separator, an inline label and a spacer address nothing:
            // none of them is clickable or focusable.
            _ => {}
        }
    }
    out
}

// ── Interactive ─────────────────────────────────────────────────────

/// The combo box a [`ToolbarButton::Combo`]'s list is built from: `combo`
/// itself once the user has typed (its `text` differs from `committed`),
/// otherwise a copy with no filter text, so an untouched combo lists
/// every option rather than only those matching its current value.
/// Every list index — a highlight, a picked row — addresses this list.
pub(crate) fn combo_list(combo: &crate::ComboBox) -> crate::ComboBox {
    let mut list = combo.clone();
    if list.text == list.committed {
        list.text.clear();
    }
    list
}

impl WidgetAction for ToolbarEvent {
    fn into_ui_event(self, id: WidgetId) -> crate::UiEvent {
        crate::UiEvent::Toolbar(id, self)
    }
}

/// [`Interactive::State`] for [`Toolbar`] — the live counterpart of the
/// `hovered_id` / `pressed_id` pair every `draw_toolbar*` entry point
/// takes from its host (what `compose::ToolbarHoverTracker` tracks for a
/// host that drives the legacy `Backend` path), plus the keyboard cursor
/// [`Toolbar::focused_index`] paints.
///
/// Both pointer fields are stored twice over, as an index *and* as an
/// id, because the two consumers want different keys: the painters
/// highlight by [`WidgetId`] (a `Group` child has its own id and no
/// top-level index of its own), while
/// [`crate::primitive::PaintState`]'s shared hover/press channel is
/// index-addressed.
///
/// `#[non_exhaustive]`: a future field add here is additive.
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolbarState {
    /// [`Toolbar::buttons`] index of the slot under the pointer, or
    /// `None` when the pointer is off every item.
    pub hovered_item: Option<usize>,
    /// Id of the button under the pointer — a `Group` child's own id
    /// when the hovered slot is a group, `None` over a separator, label,
    /// spacer or the `»` affordance (which has no id a host could hand
    /// back).
    pub hovered_id: Option<WidgetId>,
    /// [`Toolbar::buttons`] index of the slot the pointer is holding
    /// down.
    pub pressed_item: Option<usize>,
    /// Id of the button the pointer is holding down.
    pub pressed_id: Option<WidgetId>,
    /// The item Left/Right (or Up/Down) has moved the keyboard cursor
    /// to. `None` until the first arrow press. A host threads this back
    /// onto the next frame's [`Toolbar::focused_index`] to paint the
    /// focus highlight.
    pub cursor: Option<usize>,
}

/// Index-addressed hover/press only: the `*_id` halves have no
/// counterpart on this trait, so a painter that highlights by
/// [`WidgetId`] reads [`ToolbarState::hovered_id`] /
/// [`ToolbarState::pressed_id`] directly.
impl PaintState for ToolbarState {
    fn hovered_idx(&self) -> Option<usize> {
        self.hovered_item
    }

    fn pressed_idx(&self) -> Option<usize> {
        self.pressed_item
    }
}

impl ToolbarState {
    /// The hovered button's id, as the painters want it — `None` unless
    /// it still names a button in `bar` (a stale id from a previous
    /// frame's longer button list highlights nothing).
    pub fn hovered_id<'a>(&'a self, bar: &Toolbar) -> Option<&'a WidgetId> {
        self.hovered_id.as_ref().filter(|id| bar.contains_id(id))
    }

    /// The pressed button's id, as the painters want it — same
    /// staleness filter as [`Self::hovered_id`].
    pub fn pressed_id<'a>(&'a self, bar: &Toolbar) -> Option<&'a WidgetId> {
        self.pressed_id.as_ref().filter(|id| bar.contains_id(id))
    }
}

impl Interactive for Toolbar {
    type State = ToolbarState;
    type Action = ToolbarEvent;

    /// One focus stop as a whole: the bar's own arrow keys move its
    /// internal cursor, so tab order sees one stop, not one per button.
    /// [`FocusSpec::None`] for a bar with nothing activatable on it.
    fn focus(&self) -> FocusSpec {
        if self.enabled_item_indices().is_empty() {
            FocusSpec::None
        } else {
            FocusSpec::Stop
        }
    }

    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, SubTarget)> {
        toolbar_sub_regions(layout)
    }

    /// The id of the button (or `Group` child, or `»` affordance) `sub`
    /// addresses — the same id the painters highlight for it.
    fn sub_region_id(&self, layout: &Self::Layout, sub: SubTarget) -> Option<WidgetId> {
        let buttons = layout.effective_buttons.as_deref().unwrap_or(&self.buttons);
        Self::part_id(buttons, ToolbarSubPart::from_sub_target(sub)?)
    }

    /// An [`ToolbarButton::Action`]'s tooltip — top-level or a `Group`
    /// child — preferring its `spec`'s own tooltip when set.
    fn sub_region_tooltip(&self, layout: &Self::Layout, sub: SubTarget) -> Option<String> {
        let buttons = layout.effective_buttons.as_deref().unwrap_or(&self.buttons);
        Self::part_tooltip(buttons, ToolbarSubPart::from_sub_target(sub)?)
    }

    /// What a top-level button (or its dropdown arrow) actually paints
    /// inside `region`, its slot: the label's one text row on a cell grid,
    /// the hover/press pill on a pixel surface — so a tooltip sits right
    /// under the visible button even when the bar is taller than it (a
    /// toolbar filling a title band). A `Group` child or the `»`
    /// affordance anchors to its slot unchanged.
    fn sub_region_anchor(&self, layout: &Self::Layout, sub: SubTarget, region: Rect) -> Rect {
        match ToolbarSubPart::from_sub_target(sub) {
            Some(ToolbarSubPart::Button(_) | ToolbarSubPart::DropdownArrow(_)) => {
                match layout.units {
                    Units::Cells => {
                        let rows = region.height.max(1.0);
                        let row = match layout.valign {
                            ToolbarVAlign::Top => 0.0,
                            ToolbarVAlign::Center => ((rows - 1.0) / 2.0).floor(),
                            ToolbarVAlign::Bottom => rows - 1.0,
                        };
                        Rect::new(
                            region.x,
                            region.y + row,
                            region.width,
                            region.height.min(1.0),
                        )
                    }
                    Units::Pixels => {
                        super::pill_rect(self, region, super::PILL_FILL_MARGIN_PX, layout.valign)
                    }
                }
            }
            _ => region,
        }
    }

    fn handle(
        &self,
        state: &mut ToolbarState,
        event: &RoutedEvent,
        layout: &Self::Layout,
        cx: &mut EventCx,
    ) -> Handled<ToolbarEvent> {
        match event {
            // Both kinds carry a live `local` position, and both mean
            // "the button under the cursor may have changed": a
            // `Move` while this bar holds the pointer capture, an
            // `Enter` when the cursor crosses into the strip (the only
            // within-bar position the routing engine delivers to an
            // uncaptured widget — see `runtime::route_widget_hover`).
            RoutedEvent::Pointer {
                kind: PointerKind::Move | PointerKind::Enter,
                local,
                ..
            } => {
                let hit = layout.hit_test(local.x, local.y);
                let item = self.item_index_for_hit(&hit, &layout.layout);
                let id = super::hover_target(&hit);
                if state.hovered_item == item && state.hovered_id == id {
                    return Handled::Ignored;
                }
                state.hovered_item = item;
                state.hovered_id = id;
                Handled::Consumed
            }
            RoutedEvent::Pointer {
                kind: PointerKind::Leave,
                ..
            } => {
                if state.hovered_item.is_none()
                    && state.hovered_id.is_none()
                    && state.pressed_id.is_none()
                {
                    return Handled::Ignored;
                }
                state.hovered_item = None;
                state.hovered_id = None;
                state.pressed_item = None;
                state.pressed_id = None;
                Handled::Consumed
            }
            RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Left),
                local,
                ..
            } => {
                let hit = layout.hit_test(local.x, local.y);
                let item = self.item_index_for_hit(&hit, &layout.layout);
                state.pressed_item = item;
                state.pressed_id = super::hover_target(&hit);
                match hit {
                    ToolbarHit::Button(id) => {
                        // A click parks the keyboard cursor on what it
                        // activated, so a following Enter repeats it —
                        // the same click-then-keyboard continuity
                        // `TabBar`'s own contract has.
                        cx.request_focus(None);
                        if let Some(idx) = item {
                            state.cursor = Some(idx);
                        }
                        match self.click(id) {
                            Some(event) => Handled::Event(event),
                            None => Handled::Consumed,
                        }
                    }
                    // A field click is a focus request: the host owns
                    // the embedded `TextField`'s own `has_focus`, and
                    // the field's keystrokes are routed to it rather
                    // than through this bar — see
                    // `ToolbarButton::Field`'s own doc.
                    ToolbarHit::Field(id) => {
                        let sub = item
                            .map(|idx| ToolbarSubPart::Button(idx).sub_target())
                            .or_else(|| {
                                self.index_of(&id)
                                    .map(|idx| ToolbarSubPart::Button(idx).sub_target())
                            });
                        cx.request_focus(sub);
                        Handled::Consumed
                    }
                    // A click on a combo toggles its list.
                    ToolbarHit::Combo(id) => {
                        cx.request_focus(None);
                        if let Some(idx) = item {
                            state.cursor = Some(idx);
                        }
                        match self.combo(&id) {
                            Some((_, combo, _)) if combo.open => {
                                Handled::Event(ToolbarEvent::ComboCancelled { id })
                            }
                            Some(_) => Handled::Event(ToolbarEvent::ComboOpened { id }),
                            None => Handled::Consumed,
                        }
                    }
                    ToolbarHit::MenuButton(id) => {
                        cx.request_focus(None);
                        if let Some(idx) = item {
                            state.cursor = Some(idx);
                        }
                        let rect = layout
                            .absolute(layout.layout.menu_button_bounds(&id).unwrap_or_default());
                        Handled::Event(ToolbarEvent::MenuRequested { id, rect })
                    }
                    ToolbarHit::SplitButton { id, part } => {
                        cx.request_focus(None);
                        if let Some(idx) = item {
                            state.cursor = Some(idx);
                        }
                        match part {
                            ToolbarSplitPart::Primary => match self.click(id) {
                                Some(event) => Handled::Event(event),
                                None => Handled::Consumed,
                            },
                            ToolbarSplitPart::Menu => {
                                Handled::Event(self.split_menu_event(id, layout))
                            }
                        }
                    }
                    ToolbarHit::Overflow => {
                        cx.request_focus(None);
                        let rect =
                            layout.absolute(layout.layout.overflow_bounds().unwrap_or_default());
                        Handled::Event(ToolbarEvent::OverflowRequested {
                            id: super::toolbar_overflow_widget_id(),
                            rect,
                            hidden: layout.layout.overflowed_ids(),
                        })
                    }
                    // A separator, an inline label, a spacer, a disabled
                    // action: inside the bar but not actionable, so the
                    // click still bubbles to whatever is behind it.
                    ToolbarHit::Empty => Handled::Ignored,
                }
            }
            RoutedEvent::Pointer {
                kind: PointerKind::Up(MouseButton::Left),
                ..
            } => {
                if state.pressed_item.is_none() && state.pressed_id.is_none() {
                    return Handled::Ignored;
                }
                state.pressed_item = None;
                state.pressed_id = None;
                Handled::Consumed
            }
            RoutedEvent::PopupEvent { popup, event } => self.handle_combo_popup(*popup, event),
            RoutedEvent::PopupDismissed { popup, .. } => match self.combo_at_popup(*popup) {
                Some((id, combo, _)) if combo.open => {
                    Handled::Event(ToolbarEvent::ComboCancelled { id: *id })
                }
                _ => Handled::Ignored,
            },
            RoutedEvent::Key(KeyEvent { key, modifiers, .. }) => {
                if let Some(handled) = self.handle_combo_key(state, key, modifiers) {
                    return handled;
                }
                self.handle_key_routed(state, key, modifiers.alt, layout)
            }
            // The assistive-technology default action activates whatever
            // the keyboard cursor already names, falling back to the
            // first enabled item — the same "describe what a real
            // keyboard gesture would do" contract
            // `a11y::action::route_action` states.
            RoutedEvent::Action(A11yAction::Click) => match self.activatable_cursor(state.cursor) {
                Some(idx) => self.activate_index(idx, layout),
                None => Handled::Ignored,
            },
            _ => Handled::Ignored,
        }
    }

    /// Every open [`ToolbarButton::Combo`]'s list, anchored under its own
    /// slot — the held [`crate::ComboBox`]'s own dropdown popup, keyed by
    /// the combo's [`Toolbar::buttons`] index. Until the user types, the
    /// list shows every option; see [`ToolbarButton::Combo`]'s doc.
    fn popups(&self, _state: &ToolbarState, layout: &Self::Layout) -> Vec<crate::popup::Popup> {
        let buttons = layout.effective_buttons.as_deref().unwrap_or(&self.buttons);
        layout
            .layout
            .visible_items
            .iter()
            .filter(|vis| vis.kind == ToolbarItemKind::Combo && vis.clickable)
            .filter_map(|vis| match buttons.get(vis.item_idx)? {
                ToolbarButton::Combo { id, combo, .. } if combo.open => {
                    // `vis.item_idx` addresses `buttons`, which is the
                    // *tiered* list once a degraded `Group` has spliced its
                    // children into the bar — not `Self::buttons`, the
                    // space `combo_at_popup` resolves a key in. Re-index
                    // through the combo's own id so a `Group` flattening
                    // before this combo can't shift the key out of step.
                    let idx = self.index_of(id)?;
                    Some(combo_list(combo).dropdown_popup(
                        crate::popup::PopupKey(idx as u64),
                        vis.bounds,
                        layout.row_height,
                    ))
                }
                _ => None,
            })
            .collect()
    }

    const OPENS_POPUPS: bool = true;

    /// `Click` whenever anything on the bar can be activated — the
    /// gesture [`Self::handle`]'s own [`A11yAction::Click`] arm serves.
    fn a11y_actions(&self, state: &ToolbarState) -> Vec<A11yAction> {
        match self.activatable_cursor(state.cursor) {
            Some(_) => vec![A11yAction::Click],
            None => Vec::new(),
        }
    }
}

impl Toolbar {
    /// The ids of the buttons `env` reports hovered and pressed — each
    /// [`SubTarget`] decoded through [`ToolbarSubPart::from_sub_target`]
    /// and [`Self::part_id`], resolved against `layout`'s own button list
    /// ([`ToolbarPrimitiveLayout::effective_buttons`] when `layout`
    /// degraded a `Group`, [`Self::buttons`] otherwise) — the same list
    /// [`toolbar_sub_regions`] encoded the `SubTarget`'s index from, so a
    /// TUI bar narrow enough to flatten a `Group` still resolves to the
    /// right button.
    #[cfg_attr(
        not(any(
            feature = "tui",
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        )),
        allow(dead_code)
    )]
    pub(crate) fn interaction_ids(
        &self,
        layout: &ToolbarPrimitiveLayout,
        env: &crate::PaintEnv,
    ) -> (Option<WidgetId>, Option<WidgetId>) {
        let buttons = layout.effective_buttons.as_deref().unwrap_or(&self.buttons);
        let id =
            |sub: Option<SubTarget>| Self::part_id(buttons, ToolbarSubPart::from_sub_target(sub?)?);
        (id(env.hovered_sub(&self.id)), id(env.pressed_sub(&self.id)))
    }

    /// The id the painters highlight for `part`, resolved against
    /// `buttons`: the button a slot or a dropdown arrow belongs to, a
    /// `Group` child's own id, or the `»` affordance's
    /// [`super::toolbar_overflow_widget_id`]. `None` for a part that
    /// names no button in `buttons`.
    ///
    /// `buttons` is whatever list `part`'s own index addresses — see
    /// [`ToolbarSubPart`]'s doc — not necessarily [`Self::buttons`]
    /// itself.
    fn part_id(buttons: &[ToolbarButton], part: ToolbarSubPart) -> Option<WidgetId> {
        if part == ToolbarSubPart::OverflowChevron {
            return Some(super::toolbar_overflow_widget_id());
        }
        match Self::part_button(buttons, part)? {
            ToolbarButton::Action { id, .. }
            | ToolbarButton::Field { id, .. }
            | ToolbarButton::Combo { id, .. }
            | ToolbarButton::MenuButton { id, .. }
            | ToolbarButton::SplitButton { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// The button `part` addresses in `buttons` (see [`Self::part_id`] for
    /// which list that is): an `Action`, `Field` or `MenuButton` slot, a
    /// `MenuButton` for its dropdown arrow, or a `Group`'s `Action` child.
    /// `None` for the `»` affordance and for a part naming nothing.
    fn part_button(buttons: &[ToolbarButton], part: ToolbarSubPart) -> Option<&ToolbarButton> {
        match part {
            ToolbarSubPart::Button(i) => buttons.get(i).filter(|b| {
                matches!(
                    b,
                    ToolbarButton::Action { .. }
                        | ToolbarButton::Field { .. }
                        | ToolbarButton::Combo { .. }
                        | ToolbarButton::MenuButton { .. }
                        | ToolbarButton::SplitButton { .. }
                )
            }),
            ToolbarSubPart::DropdownArrow(i) => buttons.get(i).filter(|b| {
                matches!(
                    b,
                    ToolbarButton::MenuButton { .. }
                        | ToolbarButton::SplitButton { .. }
                        | ToolbarButton::Combo { .. }
                )
            }),
            ToolbarSubPart::GroupChild { item, child } => match buttons.get(item)? {
                ToolbarButton::Group { items, .. } => {
                    super::group_leaves(items).get(child).copied().filter(|b| {
                        matches!(
                            b,
                            ToolbarButton::Action { .. }
                                | ToolbarButton::MenuButton { .. }
                                | ToolbarButton::SplitButton { .. }
                        )
                    })
                }
                _ => None,
            },
            ToolbarSubPart::OverflowChevron => None,
        }
    }

    /// The hover tooltip of the button `part` addresses in `buttons`: an
    /// `Action`'s [`crate::ButtonSpec::tooltip`] when its `spec` sets one,
    /// else its own non-empty `tooltip`. `None` for every other part.
    fn part_tooltip(buttons: &[ToolbarButton], part: ToolbarSubPart) -> Option<String> {
        match Self::part_button(buttons, part)? {
            ToolbarButton::Action { tooltip, spec, .. }
            | ToolbarButton::SplitButton { tooltip, spec, .. } => spec
                .as_ref()
                .and_then(|spec| spec.tooltip.clone())
                .filter(|text| !text.is_empty())
                .or_else(|| (!tooltip.is_empty()).then(|| tooltip.clone())),
            _ => None,
        }
    }

    /// Indices into [`Self::buttons`] the keyboard cursor may land on:
    /// every enabled [`ToolbarButton::Action`], [`ToolbarButton::Field`]
    /// and [`ToolbarButton::MenuButton`], skipping separators, inline
    /// labels, spacers and disabled actions.
    ///
    /// A [`ToolbarButton::Group`] is not a stop of its own (it is never
    /// directly clickable — see [`ToolbarLayout::hit_test`]); its
    /// enabled children are not stops either, since
    /// [`Self::focused_index`] addresses top-level slots only.
    fn enabled_item_indices(&self) -> Vec<usize> {
        self.buttons
            .iter()
            .enumerate()
            .filter(|(_, btn)| {
                matches!(
                    btn,
                    ToolbarButton::Action { enabled: true, .. }
                        | ToolbarButton::SplitButton { enabled: true, .. }
                        | ToolbarButton::Field { .. }
                        | ToolbarButton::MenuButton { .. }
                ) || matches!(btn, ToolbarButton::Combo { combo, .. } if !combo.disabled)
            })
            .map(|(idx, _)| idx)
            .collect()
    }

    /// `true` when `id` names an [`ToolbarButton::Action`],
    /// [`ToolbarButton::Field`] or [`ToolbarButton::MenuButton`] in this
    /// bar — including a [`ToolbarButton::Group`] child.
    fn contains_id(&self, id: &WidgetId) -> bool {
        self.buttons.iter().any(|btn| match btn {
            ToolbarButton::Action { id: btn_id, .. }
            | ToolbarButton::Field { id: btn_id, .. }
            | ToolbarButton::Combo { id: btn_id, .. }
            | ToolbarButton::MenuButton { id: btn_id, .. }
            | ToolbarButton::SplitButton { id: btn_id, .. } => btn_id == id,
            ToolbarButton::Group { items, .. } => {
                super::group_leaves(items).into_iter().any(|child| {
                    matches!(
                        child,
                        ToolbarButton::Action { id: child_id, .. }
                            | ToolbarButton::MenuButton { id: child_id, .. }
                            | ToolbarButton::SplitButton { id: child_id, .. }
                            if child_id == id
                    )
                })
            }
            _ => false,
        })
    }

    /// The top-level [`Self::buttons`] index `id` sits at, or the index
    /// of the [`ToolbarButton::Group`] that holds it. `None` for an id
    /// this bar doesn't carry.
    fn index_of(&self, id: &WidgetId) -> Option<usize> {
        self.buttons.iter().position(|btn| match btn {
            ToolbarButton::Action { id: btn_id, .. }
            | ToolbarButton::Field { id: btn_id, .. }
            | ToolbarButton::Combo { id: btn_id, .. }
            | ToolbarButton::MenuButton { id: btn_id, .. }
            | ToolbarButton::SplitButton { id: btn_id, .. } => btn_id == id,
            ToolbarButton::Group { items, .. } => {
                super::group_leaves(items).into_iter().any(|child| {
                    matches!(
                        child,
                        ToolbarButton::Action { id: child_id, .. }
                            | ToolbarButton::MenuButton { id: child_id, .. }
                            | ToolbarButton::SplitButton { id: child_id, .. }
                            if child_id == id
                    )
                })
            }
            _ => false,
        })
    }

    /// Which [`Self::buttons`] slot `hit` landed in: the `»`
    /// affordance's own layout entry carries
    /// [`super::TOOLBAR_OVERFLOW_ITEM_IDX`] rather than a real index, so
    /// that one resolves to `None`.
    fn item_index_for_hit(&self, hit: &ToolbarHit, layout: &ToolbarLayout) -> Option<usize> {
        match hit {
            ToolbarHit::Button(id)
            | ToolbarHit::Field(id)
            | ToolbarHit::Combo(id)
            | ToolbarHit::MenuButton(id)
            | ToolbarHit::SplitButton { id, .. } => self.index_of(id),
            ToolbarHit::Overflow => {
                let _ = layout;
                None
            }
            ToolbarHit::Empty => None,
        }
    }

    /// The cursor index to activate on Enter/Space or an a11y `Click`:
    /// `cursor` when it still names an activatable slot, otherwise the
    /// first one on the bar.
    fn activatable_cursor(&self, cursor: Option<usize>) -> Option<usize> {
        let stops = self.enabled_item_indices();
        match cursor {
            Some(idx) if stops.contains(&idx) => Some(idx),
            _ => stops.first().copied(),
        }
    }

    /// The event activating the slot at `idx` stands for — an `Action`'s
    /// own [`Self::click`] event, a `MenuButton`'s
    /// [`ToolbarEvent::MenuRequested`], a `Field`'s
    /// [`ToolbarEvent::FieldCommitted`].
    fn activate_index(&self, idx: usize, layout: &ToolbarPrimitiveLayout) -> Handled<ToolbarEvent> {
        match self.buttons.get(idx) {
            Some(ToolbarButton::Action { id, .. } | ToolbarButton::SplitButton { id, .. }) => {
                match self.click(*id) {
                    Some(event) => Handled::Event(event),
                    None => Handled::Ignored,
                }
            }
            Some(ToolbarButton::MenuButton { id, .. }) => {
                let rect =
                    layout.absolute(layout.layout.menu_button_bounds(id).unwrap_or_default());
                Handled::Event(ToolbarEvent::MenuRequested { id: *id, rect })
            }
            Some(ToolbarButton::Field { id, field, .. }) => {
                Handled::Event(ToolbarEvent::FieldCommitted {
                    id: *id,
                    value: field.value.clone(),
                })
            }
            Some(ToolbarButton::Combo { id, combo, .. }) => Handled::Event(if combo.open {
                ToolbarEvent::ComboCancelled { id: *id }
            } else {
                ToolbarEvent::ComboOpened { id: *id }
            }),
            _ => Handled::Ignored,
        }
    }

    /// The top-level [`ToolbarButton::Combo`] `id` names: its id, held
    /// combo box and `editable` flag.
    fn combo(&self, id: &WidgetId) -> Option<(&WidgetId, &crate::ComboBox, bool)> {
        self.buttons.iter().find_map(|btn| match btn {
            ToolbarButton::Combo {
                id: btn_id,
                combo,
                editable,
                ..
            } if btn_id == id => Some((btn_id, combo, *editable)),
            _ => None,
        })
    }

    /// The [`ToolbarButton::Combo`] at [`Self::buttons`] index `idx`.
    fn combo_at(&self, idx: usize) -> Option<(&WidgetId, &crate::ComboBox, bool)> {
        match self.buttons.get(idx)? {
            ToolbarButton::Combo {
                id,
                combo,
                editable,
                ..
            } => Some((id, combo, *editable)),
            _ => None,
        }
    }

    /// The [`ToolbarButton::Combo`] whose list `popup` keys — see
    /// [`Interactive::popups`].
    fn combo_at_popup(
        &self,
        popup: crate::popup::PopupKey,
    ) -> Option<(&WidgetId, &crate::ComboBox, bool)> {
        self.combo_at(usize::try_from(popup.0).ok()?)
    }

    /// An event over an open combo list: a left press (or the double
    /// click a quick second press folds into) on a row commits that row;
    /// anything else over the list is swallowed.
    fn handle_combo_popup(
        &self,
        popup: crate::popup::PopupKey,
        event: &RoutedEvent,
    ) -> Handled<ToolbarEvent> {
        let Some((id, combo, _)) = self.combo_at_popup(popup) else {
            return Handled::Ignored;
        };
        match event {
            RoutedEvent::Pointer {
                kind:
                    PointerKind::Down(MouseButton::Left) | PointerKind::DoubleClick(MouseButton::Left),
                sub: Some(SubTarget(index)),
                ..
            } => match combo_list(combo).pick(*index as usize) {
                Some(crate::ComboBoxEvent::Committed { value, .. }) => {
                    Handled::Event(ToolbarEvent::ComboCommitted { id: *id, value })
                }
                _ => Handled::Consumed,
            },
            _ => Handled::Consumed,
        }
    }

    /// A keystroke while the keyboard cursor sits on a
    /// [`ToolbarButton::Combo`], or `None` to let the bar's own
    /// navigation have it.
    ///
    /// Over an open list, Up/Down move its highlight, Enter commits the
    /// highlighted row (else an editable combo's typed text) and Escape
    /// cancels. On an editable combo, printable keys and Backspace edit
    /// its text whether or not the list is open. On a closed combo,
    /// Alt+Down and Enter open the list (Space too, on a non-editable
    /// one); Left/Right still walk the bar.
    fn handle_combo_key(
        &self,
        state: &ToolbarState,
        key: &Key,
        modifiers: &crate::types::Modifiers,
    ) -> Option<Handled<ToolbarEvent>> {
        let idx = state
            .cursor
            .filter(|idx| self.enabled_item_indices().contains(idx))?;
        let (id, combo, editable) = self.combo_at(idx)?;
        let id = *id;
        let mut focused = combo.clone();
        focused.focused = true;
        if editable && matches!(key, Key::Char(_) | Key::Named(NamedKey::Backspace)) {
            return Some(match focused.handle_key(key, modifiers) {
                Some(crate::ComboBoxEvent::TextChanged { text, .. }) => {
                    Handled::Event(ToolbarEvent::ComboChanged { id, value: text })
                }
                _ => Handled::Consumed,
            });
        }
        if combo.open {
            let event = match key {
                Key::Named(NamedKey::Up | NamedKey::Down) => {
                    let mut list = combo_list(combo);
                    list.focused = true;
                    match list.handle_key(key, modifiers) {
                        Some(crate::ComboBoxEvent::HighlightChanged { index, .. }) => {
                            ToolbarEvent::ComboHighlighted { id, index }
                        }
                        _ => return Some(Handled::Consumed),
                    }
                }
                Key::Named(NamedKey::Enter) => {
                    let picked = combo
                        .highlighted
                        .and_then(|index| combo_list(combo).pick(index));
                    let value = match picked {
                        Some(crate::ComboBoxEvent::Committed { value, .. }) => value,
                        _ => combo.text.clone(),
                    };
                    ToolbarEvent::ComboCommitted { id, value }
                }
                Key::Named(NamedKey::Escape) => ToolbarEvent::ComboCancelled { id },
                _ => return None,
            };
            return Some(Handled::Event(event));
        }
        let opens = match key {
            Key::Named(NamedKey::Down) => modifiers.alt,
            Key::Named(NamedKey::Enter) => true,
            Key::Char(' ') => !editable,
            _ => false,
        };
        opens.then_some(Handled::Event(ToolbarEvent::ComboOpened { id }))
    }

    /// The [`ToolbarEvent::MenuRequested`] a split button's menu half
    /// stands for, anchored at the whole button's absolute bounds.
    fn split_menu_event(&self, id: WidgetId, layout: &ToolbarPrimitiveLayout) -> ToolbarEvent {
        let rect = layout.absolute(layout.layout.menu_button_bounds(&id).unwrap_or_default());
        ToolbarEvent::MenuRequested { id, rect }
    }

    /// Dispatch one keystroke against live [`ToolbarState`].
    ///
    /// Left/Up move the cursor to the previous enabled item and
    /// Right/Down to the next (both axes, since the same descriptor
    /// paints a horizontal strip and a vertical rail), Home/End jump to
    /// the first/last, and Enter/Space activate the cursor's item. Every
    /// move runs through [`FlatNav`] over
    /// [`Self::enabled_item_indices`], so separators, inline labels,
    /// spacers and disabled actions are skipped rather than landed on.
    /// Any other key stays [`Handled::Ignored`] so an app's own hotkeys
    /// still see it.
    fn handle_key_routed(
        &self,
        state: &mut ToolbarState,
        key: &Key,
        alt: bool,
        layout: &ToolbarPrimitiveLayout,
    ) -> Handled<ToolbarEvent> {
        let stops = self.enabled_item_indices();
        if stops.is_empty() {
            return Handled::Ignored;
        }
        // Alt+Down on a split button opens its menu half — the keyboard
        // twin of a click on the chevron, while Enter/Space below runs
        // the primary half.
        if alt && *key == Key::Named(NamedKey::Down) {
            if let Some(idx) = self.activatable_cursor(state.cursor) {
                if let Some(ToolbarButton::SplitButton { id, .. }) = self.buttons.get(idx) {
                    state.cursor = Some(idx);
                    return Handled::Event(self.split_menu_event(*id, layout));
                }
            }
        }
        let nav = match key {
            Key::Named(NamedKey::Left) | Key::Named(NamedKey::Up) => NavKey::Up,
            Key::Named(NamedKey::Right) | Key::Named(NamedKey::Down) => NavKey::Down,
            Key::Named(NamedKey::Home) => NavKey::Home,
            Key::Named(NamedKey::End) => NavKey::End,
            Key::Named(NamedKey::Enter) | Key::Char(' ') => {
                return match self.activatable_cursor(state.cursor) {
                    Some(idx) => {
                        state.cursor = Some(idx);
                        self.activate_index(idx, layout)
                    }
                    None => Handled::Ignored,
                };
            }
            _ => return Handled::Ignored,
        };
        let moved = FlatNav::mv(self.buttons.len(), state.cursor, nav, false, |idx| {
            stops.contains(&idx)
        });
        match moved {
            Some(idx) if Some(idx) != state.cursor => {
                state.cursor = Some(idx);
                Handled::Consumed
            }
            // Already parked on the end of the run the key moves toward:
            // the bar still owns the key (it is navigating itself), it
            // just has nowhere further to go.
            Some(_) => Handled::Consumed,
            None => Handled::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Point;
    use crate::interactive::EventHost;
    use crate::types::Modifiers;
    use crate::PointerShape;

    /// Minimal [`EventHost`] mock — the same shape
    /// `crate::primitives::tab_bar`'s own module tests use.
    #[derive(Debug)]
    struct MockHost {
        focus_requests: Vec<Option<SubTarget>>,
        emitted: Vec<crate::UiEvent>,
        units: Units,
    }

    impl MockHost {
        fn new(units: Units) -> Self {
            Self {
                focus_requests: Vec::new(),
                emitted: Vec::new(),
                units,
            }
        }
    }

    impl EventHost for MockHost {
        fn is_focused(&self, _id: &WidgetId, _sub: Option<SubTarget>) -> bool {
            false
        }
        fn request_focus(&mut self, _id: &WidgetId, sub: Option<SubTarget>) {
            self.focus_requests.push(sub);
        }
        fn capture_pointer(&mut self, _id: &WidgetId) {}
        fn release_pointer(&mut self) {}
        fn set_cursor(&mut self, _cursor: PointerShape) {}
        fn request_redraw(&mut self) {}
        fn emit(&mut self, event: crate::UiEvent) {
            self.emitted.push(event);
        }
        fn units(&self) -> Units {
            self.units
        }
    }

    fn action(id: &str, label: &str, enabled: bool) -> ToolbarButton {
        ToolbarButton::Action {
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            key_hint: None,
            enabled,
            is_active: false,
            tooltip: String::new(),
            spec: None,
        }
    }

    /// A [`crate::primitives::button::ButtonSize::Large`] action —
    /// [`action`] plus a `spec` naming that size.
    #[cfg(feature = "tui")]
    fn large_action(id: &str, label: &str) -> ToolbarButton {
        let mut spec = crate::primitives::button::ButtonSpec::new(label);
        spec.size = crate::primitives::button::ButtonSize::Large;
        ToolbarButton::Action {
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
            spec: Some(spec),
        }
    }

    fn menu_button(id: &str, label: &str) -> ToolbarButton {
        ToolbarButton::MenuButton {
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            menu: vec![],
        }
    }

    /// `[ A ]` `│` `[ B ]` (B disabled) `[ More ▾ ]` — one of every
    /// keyboard-relevant shape, in bar order.
    fn bar() -> Toolbar {
        Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:a", "A", true),
            ToolbarButton::Separator,
            action("tb:b", "B", false),
            menu_button("tb:more", "More"),
        ])
    }

    /// Whole-cell metrics plus a 40x1 strip: [`LayoutCtx::units`] reports
    /// [`Units::Cells`], so [`Primitive::layout`] takes its TUI branch.
    #[cfg(feature = "tui")]
    fn cell_layout_of(bar: &Toolbar) -> ToolbarPrimitiveLayout {
        Primitive::layout(
            bar,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(3.0, 2.0, 40.0, 1.0),
        )
    }

    /// Pixel metrics plus a 400x24 strip — the regime every pixel
    /// backend lays out in.
    fn pixel_layout_of(bar: &Toolbar) -> ToolbarPrimitiveLayout {
        Primitive::layout(
            bar,
            &LayoutCtx::new(24.0, 8.0, false),
            Rect::new(10.0, 5.0, 400.0, 24.0),
        )
    }

    /// Both unit regimes this build can resolve — the pixel one always,
    /// the cell one when `tui` is compiled in.
    fn layouts(bar: &Toolbar) -> Vec<ToolbarPrimitiveLayout> {
        #[allow(unused_mut)] // `mut` is only needed with `tui` compiled in
        let mut out = vec![pixel_layout_of(bar)];
        #[cfg(feature = "tui")]
        out.push(cell_layout_of(bar));
        out
    }

    /// [`Primitive::measure`]'s `Units::Cells` arm reports a 2-row
    /// natural height once any top-level [`ToolbarButton::Group`] carries
    /// a `caption`, and the plain 1-row height otherwise — the "extra
    /// row" accounting [`super::cell_paint::draw_group_horizontal`]'s own
    /// caption row needs a caller to actually reserve.
    #[cfg(feature = "tui")]
    #[test]
    fn measure_grows_one_row_for_a_captioned_group_on_a_cell_grid() {
        let plain = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:a", "A", true),
            ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![action("tb:g0", "G0", true)],
                exclusive: false,
                label: None,
                caption: None,
            },
        ]);
        let captioned = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:a", "A", true),
            ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![action("tb:g0", "G0", true)],
                exclusive: false,
                label: None,
                caption: Some("Caption".to_string()),
            },
        ]);
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let avail = Size::new(1000.0, 1000.0);
        assert_eq!(
            Primitive::measure(&plain, &ctx, avail).height,
            Some(1.0),
            "no captioned group: plain 1-row height"
        );
        assert_eq!(
            Primitive::measure(&captioned, &ctx, avail).height,
            Some(2.0),
            "a captioned group reserves the extra caption row"
        );
    }

    /// [`Primitive::measure`]'s `Units::Cells` arm reports a 2-row
    /// natural height once any top-level [`ToolbarButton::Group`] holds a
    /// [`crate::primitives::button::ButtonSize::Large`] child — the
    /// "extra row" accounting [`super::cell_paint::draw_group_horizontal`]'s
    /// own stacked-content row needs a caller to actually reserve, the
    /// same growth a captioned `Group` already gets above. The
    /// `Units::Pixels` arm grows by one text line the same way, for
    /// `native_surface_paint::paint_large_action`'s stacked label row.
    #[cfg(feature = "tui")]
    #[test]
    fn measure_grows_one_row_for_a_group_with_a_large_child_on_a_cell_grid() {
        let plain = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:a", "A", true),
            ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![action("tb:g0", "G0", true)],
                exclusive: false,
                label: None,
                caption: None,
            },
        ]);
        let with_large_child = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:a", "A", true),
            ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![large_action("tb:g0", "G0")],
                exclusive: false,
                label: None,
                caption: None,
            },
        ]);
        let cells_ctx = LayoutCtx::new(1.0, 1.0, false);
        let pixel_ctx = LayoutCtx::new(24.0, 8.0, false);
        let avail = Size::new(1000.0, 1000.0);
        assert_eq!(
            Primitive::measure(&plain, &cells_ctx, avail).height,
            Some(1.0),
            "no Large group child: plain 1-row height"
        );
        assert_eq!(
            Primitive::measure(&with_large_child, &cells_ctx, avail).height,
            Some(2.0),
            "a Large group child reserves the extra stacked-content row"
        );
        assert_eq!(
            Primitive::measure(&with_large_child, &pixel_ctx, avail).height,
            Some(pixel_ctx.line_height * 2.0),
            "Units::Pixels grows one line for a Large group child"
        );
    }

    /// [`Primitive::measure`]'s `Units::Pixels` arm reserves three text
    /// lines for a `Group` that both carries a `caption` and holds a
    /// [`crate::primitives::button::ButtonSize::Large`] child — the
    /// stacked icon, the stacked label, and the caption below them.
    #[test]
    fn pixel_measure_grows_three_lines_for_a_captioned_group_with_a_large_child() {
        let mut spec = crate::primitives::button::ButtonSpec::new("G0");
        spec.size = crate::primitives::button::ButtonSize::Large;
        let mut child = action("tb:g0", "G0", true);
        if let ToolbarButton::Action { spec: s, .. } = &mut child {
            *s = Some(spec);
        }
        let both = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
            id: WidgetId::new("tb:g"),
            items: vec![child],
            exclusive: false,
            label: None,
            caption: Some("Caption".to_string()),
        }]);
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        assert_eq!(
            Primitive::measure(&both, &ctx, Size::new(1000.0, 1000.0)).height,
            Some(72.0)
        );
    }

    /// [`Primitive::measure`]'s `Units::Cells` arm reports a 3-row
    /// natural height when a single top-level [`ToolbarButton::Group`]
    /// both carries a `caption` *and* holds a
    /// [`crate::primitives::button::ButtonSize::Large`] child — one row
    /// each for the stacked icon, the stacked label, and the caption
    /// below them (see [`super::cell_layout::group_caption_row`]). Two
    /// *separate* groups, one captioned and one with a `Large` child,
    /// still only need 2 rows between them — the extra row is only for a
    /// caption and a `Large` child sharing the same group.
    #[cfg(feature = "tui")]
    #[test]
    fn measure_grows_three_rows_for_a_group_with_both_a_caption_and_a_large_child() {
        let both = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
            id: WidgetId::new("tb:g"),
            items: vec![large_action("tb:g0", "G0")],
            exclusive: false,
            label: None,
            caption: Some("Caption".to_string()),
        }]);
        let separate = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            ToolbarButton::Group {
                id: WidgetId::new("tb:g1"),
                items: vec![action("tb:g1a", "G1", true)],
                exclusive: false,
                label: None,
                caption: Some("Caption".to_string()),
            },
            ToolbarButton::Group {
                id: WidgetId::new("tb:g2"),
                items: vec![large_action("tb:g2a", "G2")],
                exclusive: false,
                label: None,
                caption: None,
            },
        ]);
        let cells_ctx = LayoutCtx::new(1.0, 1.0, false);
        let avail = Size::new(1000.0, 1000.0);
        assert_eq!(
            Primitive::measure(&both, &cells_ctx, avail).height,
            Some(3.0),
            "caption + Large child in one group needs 3 rows"
        );
        assert_eq!(
            Primitive::measure(&separate, &cells_ctx, avail).height,
            Some(2.0),
            "a caption and a Large child in different groups still only need 2 rows"
        );
    }

    /// [`Primitive::measure`]'s `Units::Pixels` arm reports a 2-line
    /// natural height once any top-level [`ToolbarButton::Group`] carries
    /// a `caption`, the exact pixel counterpart of the `Units::Cells`
    /// arm's own 2-row growth above — the "extra line" accounting
    /// [`super::native_surface_paint::paint_group`]'s own caption strip
    /// needs a caller to actually reserve.
    #[test]
    fn measure_grows_one_line_for_a_captioned_group_on_a_pixel_surface() {
        let plain = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
            id: WidgetId::new("tb:g"),
            items: vec![action("tb:g0", "G0", true)],
            exclusive: false,
            label: None,
            caption: None,
        }]);
        let captioned =
            Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![action("tb:g0", "G0", true)],
                exclusive: false,
                label: None,
                caption: Some("Caption".to_string()),
            }]);
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        let avail = Size::new(1000.0, 1000.0);
        assert_eq!(
            Primitive::measure(&plain, &ctx, avail).height,
            Some(ctx.line_height),
            "no captioned group: plain 1-line height"
        );
        assert_eq!(
            Primitive::measure(&captioned, &ctx, avail).height,
            Some(ctx.line_height * 2.0),
            "a captioned group reserves the extra caption line"
        );
    }

    /// `button_padding`/`button_height` grow a pixel bar's own natural
    /// height beyond one text row, so a host that never explicitly sizes
    /// the bar still gets the breathing room they ask for.
    #[test]
    fn measure_grows_pixel_height_for_button_padding_and_button_height() {
        let plain = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![action("tb:a", "A", true)]);
        let padded = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![action("tb:a", "A", true)])
            .with_button_padding(5.0);
        let fixed_height = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![action("tb:a", "A", true)])
            .with_button_height(Some(40.0));
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        let avail = Size::new(1000.0, 1000.0);

        assert_eq!(
            Primitive::measure(&plain, &ctx, avail).height,
            Some(ctx.line_height),
            "no button_padding/button_height: plain 1-line height"
        );
        assert_eq!(
            Primitive::measure(&padded, &ctx, avail).height,
            Some(ctx.line_height + 10.0),
            "button_padding grows the natural height on both edges"
        );
        assert_eq!(
            Primitive::measure(&fixed_height, &ctx, avail).height,
            Some(40.0),
            "button_height floors the natural height when taller than one row"
        );
    }

    /// `button_padding` widens an `Action`'s own resolved slot on a
    /// pixel surface — the actual bounds `layout` hands to `paint`'s
    /// `pill_rect` — not just the bar's natural size. It leaves a
    /// `Group`'s own slot alone (its children keep painting
    /// edge-to-edge; see [`Toolbar::button_padding`]'s own doc).
    #[test]
    fn layout_widens_an_actions_slot_for_button_padding_but_not_a_groups() {
        let plain_action =
            Toolbar::new(WidgetId::new("tb")).with_buttons(vec![action("tb:a", "Refresh", true)]);
        let padded_action = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![action("tb:a", "Refresh", true)])
            .with_button_padding(5.0);
        let plain_group =
            Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![action("tb:g0", "G0", true)],
                exclusive: false,
                label: None,
                caption: None,
            }]);
        let padded_group = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![action("tb:g0", "G0", true)],
                exclusive: false,
                label: None,
                caption: None,
            }])
            .with_button_padding(5.0);
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        let rect = Rect::new(0.0, 0.0, 1000.0, 24.0);

        let plain_width = Primitive::layout(&plain_action, &ctx, rect)
            .layout
            .visible_items[0]
            .bounds
            .width;
        let padded_width = Primitive::layout(&padded_action, &ctx, rect)
            .layout
            .visible_items[0]
            .bounds
            .width;
        assert_eq!(
            padded_width,
            plain_width + 2.0 * 5.0,
            "button_padding must widen the Action's own slot by 2x itself, not \
             shrink the pill painted inside an unchanged slot"
        );

        let plain_group_width = Primitive::layout(&plain_group, &ctx, rect)
            .layout
            .visible_items[0]
            .bounds
            .width;
        let padded_group_width = Primitive::layout(&padded_group, &ctx, rect)
            .layout
            .visible_items[0]
            .bounds
            .width;
        assert_eq!(
            padded_group_width, plain_group_width,
            "button_padding must not widen a Group's own slot"
        );
    }

    /// Neither field grows a *cell-grid* bar's own natural row count —
    /// they're pixel-only (see [`Toolbar::button_padding`]'s own doc); a
    /// terminal row is already the coarsest unit a host controls directly.
    #[test]
    fn measure_leaves_cell_grid_row_count_unaffected_by_button_padding_and_height() {
        let bar = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![action("tb:a", "A", true)])
            .with_button_padding(5.0)
            .with_button_height(Some(40.0));
        let ctx = LayoutCtx::new(1.0, 1.0, true);
        let avail = Size::new(1000.0, 1000.0);
        assert_eq!(Primitive::measure(&bar, &ctx, avail).height, Some(1.0));
    }

    /// On a pixel surface with two full text lines of room, a captioned
    /// top-level [`ToolbarButton::Group`]'s own children are carved down
    /// to the top line, leaving the bottom line free for
    /// [`super::native_surface_paint::paint_group`]'s caption strip —
    /// the pixel counterpart of `cell_layout`'s own row-carving. A bar
    /// given only one line of room keeps every child at the group's own
    /// full height — there's no spare line to carve into, so the
    /// caption silently doesn't paint.
    #[test]
    fn pixel_layout_carves_a_caption_strip_out_of_a_captioned_groups_children() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
            id: WidgetId::new("tb:g"),
            items: vec![action("tb:g0", "G0", true)],
            exclusive: false,
            label: None,
            caption: Some("Caption".to_string()),
        }]);
        let ctx = LayoutCtx::new(24.0, 8.0, false);

        let tall = Primitive::layout(&bar, &ctx, Rect::new(0.0, 0.0, 200.0, 48.0));
        let group = tall
            .layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::Group)
            .expect("the group lays out");
        assert_eq!(
            group.bounds.height, 48.0,
            "the group's own slot keeps its full height"
        );
        let child = group.group_children.first().expect("the child lays out");
        assert_eq!(
            child.bounds.height, 24.0,
            "the child is carved down to the content line"
        );

        let cramped = Primitive::layout(&bar, &ctx, Rect::new(0.0, 0.0, 200.0, 24.0));
        let group = cramped
            .layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::Group)
            .expect("the group lays out");
        let child = group.group_children.first().expect("the child lays out");
        assert_eq!(
            child.bounds.height, 24.0,
            "no spare line: the child keeps the group's full height"
        );
    }

    fn pointer(kind: PointerKind, x: f32, y: f32) -> RoutedEvent {
        RoutedEvent::Pointer {
            kind,
            sub: None,
            local: Point { x, y },
            mods: Modifiers::default(),
        }
    }

    fn key(named: NamedKey) -> RoutedEvent {
        RoutedEvent::Key(KeyEvent {
            key: Key::Named(named),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    #[test]
    fn layout_is_bar_relative_in_every_unit_regime() {
        let bar = bar();
        for layout in layouts(&bar) {
            let first = layout
                .layout
                .visible_items
                .first()
                .expect("the first action lays out");
            assert_eq!(
                (first.bounds.x, first.bounds.y),
                (0.0, 0.0),
                "bounds start at the widget's own origin, not {:?}",
                layout.area,
            );
            // The absolute area is still recorded, for `paint` to
            // translate by.
            assert!(layout.area.x > 0.0 && layout.area.y > 0.0);
        }
    }

    #[test]
    fn hit_test_resolves_the_first_action_in_every_unit_regime() {
        let bar = bar();
        for layout in layouts(&bar) {
            assert_eq!(
                layout.hit_test(1.0, 0.0),
                ToolbarHit::Button(WidgetId::new("tb:a")),
            );
        }
    }

    #[test]
    fn sub_regions_put_the_dropdown_arrow_before_the_button_body() {
        let bar = bar();
        for layout in layouts(&bar) {
            let regions = Interactive::sub_regions(&bar, &layout);
            let parts: Vec<ToolbarSubPart> = regions
                .iter()
                .filter_map(|(_, sub)| ToolbarSubPart::from_sub_target(*sub))
                .collect();
            let arrow = parts
                .iter()
                .position(|p| matches!(p, ToolbarSubPart::DropdownArrow(3)))
                .expect("the menu button's arrow is addressable");
            let body = parts
                .iter()
                .position(|p| matches!(p, ToolbarSubPart::Button(3)))
                .expect("the menu button's body is addressable");
            assert!(arrow < body, "most-specific first: {parts:?}");
            // A separator and a disabled action address nothing.
            assert!(!parts.contains(&ToolbarSubPart::Button(1)));
            assert!(!parts.contains(&ToolbarSubPart::Button(2)));
        }
    }

    /// A button's tooltip anchor is what the bar paints for it inside
    /// its slot, not the slot: on a pixel surface the pill
    /// ([`super::super::pill_rect`]) — `button_height` tall and centred
    /// per `valign` in a taller bar — and on a cell grid the label's one
    /// text row.
    #[test]
    fn a_button_anchors_to_its_painted_pill_or_label_row_not_its_slot() {
        let tall_bar = |valign| {
            Toolbar::new(WidgetId::new("tb"))
                .with_buttons(vec![action("tb:a", "A", true)])
                .with_valign(valign)
                .with_button_height(Some(20.0))
        };
        let anchor_of = |bar: &Toolbar, layout: &ToolbarPrimitiveLayout| {
            let (region, sub) = Interactive::sub_regions(bar, layout)
                .into_iter()
                .find(|(_, sub)| {
                    Interactive::sub_region_id(bar, layout, *sub) == Some(WidgetId::new("tb:a"))
                })
                .expect("the action is addressable");
            (
                region,
                Interactive::sub_region_anchor(bar, layout, sub, region),
            )
        };

        let bar = tall_bar(ToolbarVAlign::Center);
        let layout = Primitive::layout(
            &bar,
            &LayoutCtx::new(24.0, 8.0, false),
            Rect::new(10.0, 5.0, 400.0, 52.0),
        );
        let (slot, anchor) = anchor_of(&bar, &layout);
        assert_eq!(slot.height, 52.0, "the slot spans the whole bar");
        assert_eq!(
            anchor,
            super::super::pill_rect(
                &bar,
                slot,
                super::super::PILL_FILL_MARGIN_PX,
                ToolbarVAlign::Center
            ),
        );
        assert_eq!(anchor.height, 20.0);
        assert_eq!(anchor.y, slot.y + 16.0, "centred: (52 - 20) / 2");

        #[cfg(feature = "tui")]
        for (valign, row) in [
            (ToolbarVAlign::Top, 0.0),
            (ToolbarVAlign::Center, 2.0),
            (ToolbarVAlign::Bottom, 4.0),
        ] {
            let bar = tall_bar(valign);
            let layout = Primitive::layout(
                &bar,
                &LayoutCtx::new(1.0, 1.0, false),
                Rect::new(3.0, 2.0, 40.0, 5.0),
            );
            let (slot, anchor) = anchor_of(&bar, &layout);
            assert_eq!(
                anchor,
                Rect::new(slot.x, slot.y + row, slot.width, 1.0),
                "{valign:?}: the label's own row"
            );
        }
    }

    /// Every addressable part names its button, and an `Action` part —
    /// top-level or a `Group` child — answers its tooltip, a `spec`
    /// tooltip winning over the legacy field.
    #[test]
    fn sub_regions_name_their_button_and_its_tooltip() {
        let with_tooltip = |id: &str, label: &str, tip: &str| {
            let mut button = action(id, label, true);
            if let ToolbarButton::Action { tooltip, .. } = &mut button {
                *tooltip = tip.to_string();
            }
            button
        };
        let mut spec_action = with_tooltip("tb:spec", "S", "legacy");
        if let ToolbarButton::Action { spec, .. } = &mut spec_action {
            let mut button_spec = crate::primitives::button::ButtonSpec::new("S");
            button_spec.tooltip = Some("from spec".to_string());
            *spec = Some(button_spec);
        }
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            with_tooltip("tb:a", "A", "as List"),
            ToolbarButton::Group {
                id: WidgetId::new("tb:g"),
                items: vec![
                    with_tooltip("tb:g1", "G1", "first"),
                    action("tb:g2", "G2", true),
                ],
                exclusive: true,
                label: None,
                caption: None,
            },
            spec_action,
            menu_button("tb:more", "More"),
        ]);
        for layout in layouts(&bar) {
            let answers: Vec<(Option<WidgetId>, Option<String>)> =
                Interactive::sub_regions(&bar, &layout)
                    .into_iter()
                    .map(|(_, sub)| {
                        (
                            Interactive::sub_region_id(&bar, &layout, sub),
                            Interactive::sub_region_tooltip(&bar, &layout, sub),
                        )
                    })
                    .collect();
            let tip = |id: &str| {
                answers
                    .iter()
                    .find(|(part, _)| *part == Some(WidgetId::new(id)))
                    .unwrap_or_else(|| panic!("{id} is addressable: {answers:?}"))
                    .1
                    .clone()
            };
            assert_eq!(tip("tb:a"), Some("as List".to_string()));
            assert_eq!(tip("tb:g1"), Some("first".to_string()));
            assert_eq!(tip("tb:g2"), None, "an empty tooltip is no tooltip");
            assert_eq!(tip("tb:spec"), Some("from spec".to_string()));
            assert_eq!(tip("tb:more"), None);
        }
    }

    #[test]
    fn sub_parts_round_trip_through_sub_target() {
        for part in [
            ToolbarSubPart::Button(7),
            ToolbarSubPart::GroupChild { item: 2, child: 5 },
            ToolbarSubPart::DropdownArrow(3),
            ToolbarSubPart::OverflowChevron,
        ] {
            assert_eq!(
                ToolbarSubPart::from_sub_target(part.sub_target()),
                Some(part),
            );
        }
        // Another widget's tag decodes to nothing.
        assert_eq!(ToolbarSubPart::from_sub_target(SubTarget(0)), None);
    }

    /// Both position-carrying pointer kinds track hover: a `Move` while
    /// the bar holds the capture, an `Enter` when the cursor crosses
    /// into the strip.
    #[test]
    fn a_positioned_pointer_tracks_the_hovered_button_and_leave_clears_it() {
        for kind in [PointerKind::Move, PointerKind::Enter] {
            pointer_hover_round_trip(kind);
        }
    }

    fn pointer_hover_round_trip(kind: PointerKind) {
        let bar = bar();
        let layout = pixel_layout_of(&bar);
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();

        let mut cx = EventCx::new(bar.id, &mut host);
        let out = Interactive::handle(&bar, &mut state, &pointer(kind, 2.0, 2.0), &layout, &mut cx);
        assert!(out.is_consumed(), "{kind:?} tracks hover");
        assert_eq!(state.hovered_item, Some(0));
        assert_eq!(state.hovered_id, Some(WidgetId::new("tb:a")));
        assert_eq!(state.hovered_idx(), Some(0), "PaintState reads the index");
        assert_eq!(state.hovered_id(&bar), Some(&WidgetId::new("tb:a")));

        // A second position inside the same button changes nothing.
        let mut cx = EventCx::new(bar.id, &mut host);
        assert!(
            Interactive::handle(&bar, &mut state, &pointer(kind, 3.0, 2.0), &layout, &mut cx)
                .is_ignored()
        );

        let mut cx = EventCx::new(bar.id, &mut host);
        assert!(Interactive::handle(
            &bar,
            &mut state,
            &pointer(PointerKind::Leave, 0.0, 0.0),
            &layout,
            &mut cx
        )
        .is_consumed());
        assert_eq!(state.hovered_id, None);
        assert_eq!(state.hovered_idx(), None);
    }

    #[test]
    fn a_click_activates_the_button_parks_the_cursor_and_presses_it() {
        let bar = bar();
        let layout = pixel_layout_of(&bar);
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();

        let mut cx = EventCx::new(bar.id, &mut host);
        let out = Interactive::handle(
            &bar,
            &mut state,
            &pointer(PointerKind::Down(MouseButton::Left), 2.0, 2.0),
            &layout,
            &mut cx,
        );
        assert_eq!(
            out,
            Handled::Event(ToolbarEvent::ButtonClicked {
                id: WidgetId::new("tb:a"),
                is_active: true,
            }),
        );
        assert_eq!(state.cursor, Some(0), "a click parks the keyboard cursor");
        assert_eq!(state.pressed_idx(), Some(0));
        assert_eq!(host.focus_requests, vec![None]);

        let mut cx = EventCx::new(bar.id, &mut host);
        assert!(Interactive::handle(
            &bar,
            &mut state,
            &pointer(PointerKind::Up(MouseButton::Left), 2.0, 2.0),
            &layout,
            &mut cx,
        )
        .is_consumed());
        assert_eq!(state.pressed_idx(), None);
    }

    #[test]
    fn a_click_on_a_menu_button_requests_its_dropdown() {
        let bar = bar();
        let layout = pixel_layout_of(&bar);
        let more = layout
            .layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::MenuButton)
            .expect("the menu button lays out");
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();
        let mut cx = EventCx::new(bar.id, &mut host);
        let out = Interactive::handle(
            &bar,
            &mut state,
            &pointer(
                PointerKind::Down(MouseButton::Left),
                more.bounds.x + 1.0,
                more.bounds.y + 1.0,
            ),
            &layout,
            &mut cx,
        );
        assert_eq!(
            out,
            Handled::Event(ToolbarEvent::MenuRequested {
                id: WidgetId::new("tb:more"),
                rect: Rect::new(
                    layout.area.x + more.bounds.x,
                    layout.area.y + more.bounds.y,
                    more.bounds.width,
                    more.bounds.height,
                ),
            }),
        );
    }

    #[test]
    fn a_click_on_dead_space_still_bubbles() {
        let bar = bar();
        let layout = pixel_layout_of(&bar);
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();
        let mut cx = EventCx::new(bar.id, &mut host);
        assert!(Interactive::handle(
            &bar,
            &mut state,
            &pointer(PointerKind::Down(MouseButton::Left), 399.0, 2.0),
            &layout,
            &mut cx,
        )
        .is_ignored());
    }

    #[test]
    fn arrow_keys_walk_enabled_items_and_skip_separators_and_disabled_actions() {
        let bar = bar();
        let layout = pixel_layout_of(&bar);
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();

        // Right from nothing seeds the first enabled item.
        let mut cx = EventCx::new(bar.id, &mut host);
        assert!(
            Interactive::handle(&bar, &mut state, &key(NamedKey::Right), &layout, &mut cx)
                .is_consumed()
        );
        assert_eq!(state.cursor, Some(0));

        // Every navigation step claims the key, and the separator (1)
        // and the disabled action (2) are skipped rather than landed on.
        for (named, expected) in [
            (NamedKey::Right, 3),
            // Clamped at the end, not wrapped — the bar still owns the
            // key, it just has nowhere further to go.
            (NamedKey::Right, 3),
            (NamedKey::Left, 0),
            (NamedKey::End, 3),
            (NamedKey::Home, 0),
        ] {
            let mut cx = EventCx::new(bar.id, &mut host);
            assert!(
                Interactive::handle(&bar, &mut state, &key(named), &layout, &mut cx).is_consumed(),
                "{named:?} is the bar's own navigation key",
            );
            assert_eq!(state.cursor, Some(expected), "after {named:?}");
        }
    }

    #[test]
    fn enter_activates_the_cursor_and_an_unbound_key_bubbles() {
        let bar = bar();
        let layout = pixel_layout_of(&bar);
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState {
            cursor: Some(3),
            ..Default::default()
        };

        let more = layout
            .layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::MenuButton)
            .expect("the menu button lays out");
        let expected_rect = Rect::new(
            layout.area.x + more.bounds.x,
            layout.area.y + more.bounds.y,
            more.bounds.width,
            more.bounds.height,
        );

        let mut cx = EventCx::new(bar.id, &mut host);
        assert_eq!(
            Interactive::handle(&bar, &mut state, &key(NamedKey::Enter), &layout, &mut cx),
            Handled::Event(ToolbarEvent::MenuRequested {
                id: WidgetId::new("tb:more"),
                rect: expected_rect,
            }),
        );

        let mut cx = EventCx::new(bar.id, &mut host);
        assert!(Interactive::handle(
            &bar,
            &mut state,
            &RoutedEvent::Key(KeyEvent {
                key: Key::Char('x'),
                modifiers: Modifiers::default(),
                repeat: false,
            }),
            &layout,
            &mut cx,
        )
        .is_ignored());
    }

    #[test]
    fn the_a11y_click_action_activates_what_the_cursor_names() {
        let bar = bar();
        let layout = pixel_layout_of(&bar);
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();
        assert_eq!(
            Interactive::a11y_actions(&bar, &state),
            vec![A11yAction::Click]
        );

        let mut cx = EventCx::new(bar.id, &mut host);
        assert_eq!(
            Interactive::handle(
                &bar,
                &mut state,
                &RoutedEvent::Action(A11yAction::Click),
                &layout,
                &mut cx,
            ),
            Handled::Event(ToolbarEvent::ButtonClicked {
                id: WidgetId::new("tb:a"),
                is_active: true,
            }),
        );
    }

    #[test]
    fn a_bar_with_nothing_activatable_is_no_focus_stop() {
        let inert = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            ToolbarButton::Separator,
            action("tb:off", "Off", false),
            ToolbarButton::Label {
                text: "2 of 5".into(),
                fg: None,
            },
        ]);
        assert_eq!(Interactive::focus(&inert), FocusSpec::None);
        assert!(Interactive::a11y_actions(&inert, &ToolbarState::default()).is_empty());
        assert_eq!(Interactive::focus(&bar()), FocusSpec::Stop);
    }

    /// Every sub-part decodes to the id the painters highlight: a slot
    /// and a dropdown arrow to their button, a `Group` child to its own
    /// id, and the `»` affordance or a non-button slot to nothing.
    #[test]
    fn each_sub_part_decodes_to_the_id_its_painter_highlights() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:a", "A", true),
            ToolbarButton::Separator,
            menu_button("tb:more", "More"),
            ToolbarButton::Group {
                id: WidgetId::new("tb:grp"),
                items: vec![action("tb:g0", "G0", true), action("tb:g1", "G1", true)],
                exclusive: false,
                label: None,
                caption: None,
            },
        ]);
        let id = |part| Toolbar::part_id(&bar.buttons, part);
        assert_eq!(id(ToolbarSubPart::Button(0)), Some(WidgetId::new("tb:a")));
        assert_eq!(id(ToolbarSubPart::Button(1)), None);
        assert_eq!(
            id(ToolbarSubPart::DropdownArrow(2)),
            Some(WidgetId::new("tb:more"))
        );
        assert_eq!(id(ToolbarSubPart::DropdownArrow(0)), None);
        assert_eq!(
            id(ToolbarSubPart::GroupChild { item: 3, child: 1 }),
            Some(WidgetId::new("tb:g1"))
        );
        assert_eq!(id(ToolbarSubPart::GroupChild { item: 3, child: 2 }), None);
        assert_eq!(id(ToolbarSubPart::Button(9)), None);
        assert_eq!(
            id(ToolbarSubPart::OverflowChevron),
            Some(super::super::toolbar_overflow_widget_id())
        );
    }

    /// [`Toolbar::interaction_ids`] reads this bar's own address out of
    /// the env, and a press counts only while the pointer is still on it.
    #[test]
    fn interaction_ids_read_this_bars_hover_and_press_from_the_env() {
        let bar = bar();
        let theme = crate::Theme::default();
        let style = crate::Style::default();
        let a = Some((bar.id, Some(ToolbarSubPart::Button(0).sub_target())));
        let more = Some((bar.id, Some(ToolbarSubPart::DropdownArrow(3).sub_target())));
        let layout = pixel_layout_of(&bar);
        let ids = |interaction: crate::InteractionState| {
            bar.interaction_ids(
                &layout,
                &crate::PaintEnv::new(&theme, &style).with_interaction(&interaction),
            )
        };
        assert_eq!(
            ids(crate::InteractionState::from_targets(a, a)),
            (Some(WidgetId::new("tb:a")), Some(WidgetId::new("tb:a")))
        );
        assert_eq!(
            ids(crate::InteractionState::from_targets(more, a)),
            (Some(WidgetId::new("tb:more")), None)
        );
        let other = Some((
            WidgetId::new("elsewhere"),
            Some(ToolbarSubPart::Button(0).sub_target()),
        ));
        assert_eq!(
            ids(crate::InteractionState::from_targets(other, other)),
            (None, None)
        );
    }

    /// [`Toolbar::interaction_ids`] still resolves a `Group` child's own
    /// id once a narrow TUI cell grid flattens the group
    /// (`GroupDegradeTier::Flat`) — the `SubTarget` a hover/press carries
    /// addresses the flattened list `Primitive::layout` produced, not
    /// [`Toolbar::buttons`].
    #[cfg(feature = "tui")]
    #[test]
    fn interaction_ids_resolve_a_flattened_groups_child_on_a_narrow_tui_bar() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:x", "X", true),
            ToolbarButton::Group {
                id: WidgetId::new("tb:grp"),
                items: vec![
                    action("tb:g0", "G0", true),
                    action("tb:g1", "G1", true),
                    action("tb:g2", "G2", true),
                ],
                exclusive: false,
                label: None,
                caption: None,
            },
        ]);
        // Full: "X" (5) + the group's own bracket (6*3 + 1 = 19) = 24,
        // wider than this 20-cell strip; icons are absent so `IconOnly`
        // shrinks nothing — `Flat` is the tier that actually fits
        // (5 + 3*5 = 20).
        let layout: ToolbarPrimitiveLayout = Primitive::layout(
            &bar,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 20.0, 1.0),
        );
        assert_eq!(
            layout.effective_buttons.as_ref().map(Vec::len),
            Some(4),
            "the group's 3 children spliced in alongside X"
        );
        let theme = crate::Theme::default();
        let style = crate::Style::default();
        // `G0` is `Toolbar::buttons[1]`'s first child, but once flattened
        // it paints as plain top-level item 1 — the `SubTarget`
        // `toolbar_sub_regions` encodes for it, and the one a real hover
        // would carry back through `PaintEnv`.
        let g0 = Some((bar.id, Some(ToolbarSubPart::Button(1).sub_target())));
        let hovered_g0 = crate::InteractionState::from_targets(g0, None);
        assert_eq!(
            bar.interaction_ids(
                &layout,
                &crate::PaintEnv::new(&theme, &style).with_interaction(&hovered_g0),
            ),
            (Some(WidgetId::new("tb:g0")), None)
        );
    }

    /// [`Primitive::paint_cells`] paints the button its env hovers or
    /// presses exactly as the cell painter does when handed that id.
    #[cfg(feature = "tui")]
    #[test]
    fn paint_cells_tints_the_button_its_env_names() {
        use ratatui::buffer::Buffer;

        let bar = bar();
        let theme = crate::Theme::default();
        let style = crate::Style::default();
        let layout = cell_layout_of(&bar);
        let area = crate::tui::backend::q_rect_to_ratatui(layout.area);
        let blank = || Buffer::empty(ratatui::layout::Rect::new(0, 0, 50, 4));
        let via_env = |interaction: crate::InteractionState| {
            let mut buf = blank();
            Primitive::paint_cells(
                &bar,
                &layout,
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                &crate::PaintEnv::new(&theme, &style).with_interaction(&interaction),
            );
            buf
        };
        let direct = |hovered: Option<&WidgetId>, pressed: Option<&WidgetId>| {
            let mut buf = blank();
            let _ = super::super::cell_paint::draw_toolbar_with_options(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &bar,
                &theme,
                hovered,
                pressed,
                super::super::ToolbarPaintOptions {
                    valign: layout.valign,
                },
            );
            buf
        };
        let a_id = WidgetId::new("tb:a");
        let a = Some((bar.id, Some(ToolbarSubPart::Button(0).sub_target())));

        let at_rest = via_env(crate::InteractionState::new());
        assert_eq!(at_rest, direct(None, None));
        let hovered = via_env(crate::InteractionState::from_targets(a, None));
        assert_ne!(hovered, at_rest, "env hover must tint the button");
        assert_eq!(hovered, direct(Some(&a_id), None));
        let pressed = via_env(crate::InteractionState::from_targets(a, a));
        assert_ne!(pressed, hovered, "a press must paint over the hover tint");
        assert_eq!(pressed, direct(Some(&a_id), Some(&a_id)));
    }

    #[test]
    fn a_stale_hover_id_highlights_nothing() {
        let bar = bar();
        let state = ToolbarState {
            hovered_id: Some(WidgetId::new("tb:gone")),
            ..Default::default()
        };
        assert_eq!(state.hovered_id(&bar), None);
    }

    /// The overflow chevron is the one layout entry with no
    /// `Toolbar::buttons` index of its own, and it answers
    /// `OverflowRequested` rather than a per-button event. The layout
    /// comes from `Primitive::layout` reading
    /// `Toolbar::overflow`/`Toolbar::overflow_priorities` off the
    /// descriptor, which is the only input a host gives it.
    #[test]
    fn the_overflow_chevron_requests_the_overflow_menu() {
        let crowded = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![
                action("tb:a", "Alpha", true),
                action("tb:b", "Bravo", true),
                action("tb:c", "Charlie", true),
            ])
            .with_overflow(super::super::ToolbarOverflow::Menu);
        // Whole-cell metrics: 24 cells is too narrow for the three
        // bracketed labels in either unit regime, so the `Menu` ladder
        // drops trailing buttons and grows the affordance.
        let primitive_layout = Primitive::layout(
            &crowded,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 24.0, 1.0),
        );
        let chevron = primitive_layout
            .layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::Overflow)
            .expect("a `Menu` overflow layout that dropped items paints the chevron")
            .clone();
        let regions = Interactive::sub_regions(&crowded, &primitive_layout);
        assert!(regions
            .iter()
            .any(|(_, sub)| *sub == ToolbarSubPart::OverflowChevron.sub_target()));

        let mut host = MockHost::new(Units::Cells);
        let mut state = ToolbarState::default();
        let mut cx = EventCx::new(crowded.id, &mut host);
        assert_eq!(
            Interactive::handle(
                &crowded,
                &mut state,
                &pointer(
                    PointerKind::Down(MouseButton::Left),
                    chevron.bounds.x + 1.0,
                    0.0,
                ),
                &primitive_layout,
                &mut cx,
            ),
            Handled::Event(ToolbarEvent::OverflowRequested {
                id: super::super::toolbar_overflow_widget_id(),
                rect: Rect::new(
                    primitive_layout.area.x + chevron.bounds.x,
                    primitive_layout.area.y + chevron.bounds.y,
                    chevron.bounds.width,
                    chevron.bounds.height,
                ),
                hidden: primitive_layout.layout.overflowed_ids(),
            }),
        );
        // How many buttons drop depends on the text-measurement regime
        // (one in whole cells, more under pixel metrics), but the default
        // tie-break always drops from the trailing end, so `hidden` is a
        // non-empty suffix of the bar, in original order.
        let bar = [
            WidgetId::new("tb:a"),
            WidgetId::new("tb:b"),
            WidgetId::new("tb:c"),
        ];
        let hidden = primitive_layout.layout.overflowed_ids();
        assert!(
            !hidden.is_empty() && hidden.len() <= bar.len(),
            "a crowded `Menu` bar names at least one dropped button: {hidden:?}"
        );
        assert_eq!(
            hidden.as_slice(),
            &bar[bar.len() - hidden.len()..],
            "the trailing-most buttons (closest to the affordance) are the ones \
             the default tie-break drops, and `OverflowRequested::hidden` names \
             them in original bar order"
        );
    }

    /// An env hovering a `Menu` bar's `»` affordance paints its cells in
    /// `theme.hover_bg`, where the same bar at rest does not.
    #[cfg(feature = "tui")]
    #[test]
    fn paint_cells_tints_a_hovered_overflow_chevron() {
        use ratatui::buffer::Buffer;

        let crowded = crowded_bar().with_overflow(super::super::ToolbarOverflow::Menu);
        let layout = Primitive::layout(
            &crowded,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 24.0, 1.0),
        );
        let chevron = layout
            .layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::Overflow)
            .expect("a crowded `Menu` bar lays out the chevron")
            .bounds;
        let theme = crate::Theme::default();
        let style = crate::Style::default();
        let paint_with = |interaction: crate::InteractionState| {
            let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, 24, 1));
            Primitive::paint_cells(
                &crowded,
                &layout,
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                &crate::PaintEnv::new(&theme, &style).with_interaction(&interaction),
            );
            buf
        };
        let hover_bg = crate::tui::ratatui_color(theme.hover_bg);
        let x = chevron.x.round() as u16;
        let chevron_bg = |buf: &Buffer| buf[(x, 0)].bg;

        assert_ne!(
            chevron_bg(&paint_with(crate::InteractionState::new())),
            hover_bg
        );
        let over_chevron = Some((
            crowded.id.clone(),
            Some(ToolbarSubPart::OverflowChevron.sub_target()),
        ));
        assert_eq!(
            chevron_bg(&paint_with(crate::InteractionState::from_targets(
                over_chevron,
                None
            ))),
            hover_bg,
        );
    }

    /// Three bracketed labels too wide for the strip, so an overflow
    /// knob on the descriptor has something to do.
    fn crowded_bar() -> Toolbar {
        Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            action("tb:a", "Alpha", true),
            action("tb:b", "Bravo", true),
            action("tb:c", "Charlie", true),
        ])
    }

    /// `Toolbar::overflow` is honoured by `Primitive::layout`: a `Wrap`
    /// descriptor reports more cross-axis room than the default `Clip`
    /// one, because the items that don't fit went onto a second line
    /// instead of being dropped. Whole-cell metrics plus a strip too
    /// narrow for the three labels, so both unit regimes overflow.
    #[test]
    fn a_wrap_descriptor_lays_out_a_second_line() {
        let horizontal = super::super::ToolbarOrientation::Horizontal;
        let ctx = LayoutCtx::new(1.0, 1.0, false);
        let narrow = Rect::new(0.0, 0.0, 24.0, 1.0);
        let clipped = Primitive::layout(&crowded_bar(), &ctx, narrow);
        let wrapped = Primitive::layout(
            &crowded_bar().with_overflow(super::super::ToolbarOverflow::Wrap),
            &ctx,
            narrow,
        );
        assert!(
            wrapped.layout.cross_extent(horizontal) > clipped.layout.cross_extent(horizontal),
            "a wrapped bar reports more cross-axis room than a clipped one: {} vs {}",
            wrapped.layout.cross_extent(horizontal),
            clipped.layout.cross_extent(horizontal),
        );
    }

    /// `Toolbar::orientation` reaches `Primitive::layout` too: a vertical
    /// bar stacks its items along the cross axis instead of the main one.
    #[test]
    fn a_vertical_descriptor_stacks_items_through_the_contract() {
        let vertical = crowded_bar().with_orientation(super::super::ToolbarOrientation::Vertical);
        for layout in layouts(&vertical) {
            let ys: Vec<f32> = layout
                .layout
                .visible_items
                .iter()
                .map(|v| v.bounds.y)
                .collect();
            assert!(
                ys.windows(2).all(|w| w[1] > w[0]),
                "every item starts below the one before it: {ys:?}"
            );
        }
    }

    /// `Toolbar::valign` lands on the resolved layout, which is what both
    /// painters read it from.
    #[test]
    fn the_descriptor_valign_reaches_the_resolved_layout() {
        let bottom = bar().with_valign(ToolbarVAlign::Bottom);
        for layout in layouts(&bottom) {
            assert_eq!(layout.valign, ToolbarVAlign::Bottom);
        }
        for layout in layouts(&bar()) {
            assert_eq!(layout.valign, ToolbarVAlign::Top);
        }
    }

    /// The options a host used to pass per call round-trip through the
    /// descriptor, so a caller holding a `ToolbarLayoutOptions` can hand
    /// it over whole.
    #[test]
    fn layout_options_round_trip_through_the_descriptor() {
        let options = super::super::ToolbarLayoutOptions::new()
            .with_orientation(super::super::ToolbarOrientation::Vertical)
            .with_overflow(super::super::ToolbarOverflow::Menu)
            .with_pin_trailing_overflow_to_origin(true)
            .with_item_gap(3.0);
        assert_eq!(bar().with_layout_options(options).layout_options(), options);
    }

    /// Event parity's in-crate leg: an [`A11yAction::Click`] routed
    /// through [`crate::a11y::route_widget_action`] resolves to the same
    /// `UiEvent::Toolbar(.., ButtonClicked)` a pointer click on the first
    /// enabled button does. The pointer legs (TuiDriver and the binding
    /// host) assert the same event in
    /// `tests/tui_widgets_a/widget_contract_menus_event_parity.rs` and
    /// `quadraui-binding-core`'s engine tests.
    #[test]
    fn route_widget_action_click_matches_the_parity_event() {
        let bar = bar();
        let id = bar.id;
        let area = Rect::new(3.0, 2.0, 40.0, 1.0);
        let mut tree = crate::frame_tree::FrameTree::new();
        tree.push(id, area, Box::new(bar));
        let mut states = crate::widget_state::WidgetStateStore::new();
        let events = crate::a11y::route_widget_action(
            &tree,
            &mut states,
            &LayoutCtx::new(1.0, 1.0, false),
            id,
            A11yAction::Click,
        );
        assert_eq!(
            events,
            vec![crate::UiEvent::Toolbar(
                id,
                ToolbarEvent::ButtonClicked {
                    id: WidgetId::new("tb:a"),
                    is_active: true,
                },
            )]
        );
    }

    // ── Pixel-backend group degrade tiers ──────────────────────────────
    //
    // `Primitive::layout`'s `Units::Pixels` branch walks the same
    // `GroupDegradeTier` ladder `cell_layout`'s own tests already cover in
    // whole cells (`cell_layout::tests`), fed this backend's own glyph
    // widths instead — so a GTK/macOS/Win-GUI ribbon degrades a group
    // under relative overflow instead of only ever clipping it.

    fn action_with_icon(id: &str, label: &str, icon: &str) -> ToolbarButton {
        ToolbarButton::Action {
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: Some(icon.to_string()),
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
            spec: None,
        }
    }

    fn group(id: &str, items: Vec<ToolbarButton>) -> ToolbarButton {
        ToolbarButton::Group {
            id: WidgetId::new(id),
            exclusive: false,
            label: None,
            caption: None,
            items,
        }
    }

    /// A `Clip`/`Horizontal` bar holding one `Group` of two icon-bearing
    /// actions — 158px at `GroupDegradeTier::Full`
    /// (`measure_button`'s `Group` arm: `64 + 88` content plus `6`
    /// chrome), 70px at `IconOnly` (`32 + 32 + 6`) — laid out into a
    /// 100px rect: `Full` doesn't fit, `IconOnly` does, so this must stop
    /// there rather than flattening.
    #[test]
    fn pixel_group_degrades_to_icon_only_when_too_narrow() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![group(
            "g",
            vec![
                action_with_icon("g:back", "Back", "I"),
                action_with_icon("g:forward", "Forward", "I"),
            ],
        )]);
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        let layout = Primitive::layout(&bar, &ctx, Rect::new(0.0, 0.0, 100.0, 24.0));

        let effective = layout
            .effective_buttons
            .as_ref()
            .expect("a too-wide group must report an effective (degraded) button list");
        let ToolbarButton::Group { items, .. } = &effective[0] else {
            panic!("expected a group at index 0: {effective:?}");
        };
        assert!(
            items
                .iter()
                .all(|c| matches!(c, ToolbarButton::Action { label, .. } if label.is_empty())),
            "every child drops its label at IconOnly: {items:?}"
        );
        let group_width = layout.layout.visible_items[0].bounds.width;
        assert!(
            (group_width - 70.0).abs() < 0.01,
            "the degraded group must paint its IconOnly width, not Full's 158px: {group_width}"
        );
    }

    /// A `Group` whose children are both icon-less can't shrink at
    /// `IconOnly` (that tier is a no-op for it — nothing to drop) — a bar
    /// too narrow for it at `Full` (54px: `24 + 24` content plus `6`
    /// chrome) must skip straight to `Flat` (48px: the two children
    /// spliced in as standalone items, no shared chrome), the same
    /// skip-ahead `cell_layout::tests::mixed_tiers_remap_indices_and_group_child_pairs`
    /// already covers in cells.
    #[test]
    fn pixel_group_flattens_when_icon_only_buys_nothing() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![group(
            "g",
            vec![action("g:a", "A", true), action("g:b", "B", true)],
        )]);
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        let layout = Primitive::layout(&bar, &ctx, Rect::new(0.0, 0.0, 50.0, 24.0));

        let effective = layout
            .effective_buttons
            .as_ref()
            .expect("a too-wide group must report an effective (degraded) button list");
        assert_eq!(
            effective,
            &vec![action("g:a", "A", true), action("g:b", "B", true)],
            "the group itself disappears; its children splice in as top-level items: {effective:?}"
        );
    }

    /// The degrade ladder only reaches the plain `Clip`/`Horizontal`
    /// shape — a `Wrap`/`Menu` overflow or a vertical rail leaves
    /// `effective_buttons` at `None` even when the same over-wide `Group`
    /// from [`pixel_group_degrades_to_icon_only_when_too_narrow`] would
    /// have degraded on `Clip`/`Horizontal`. Matches the scope
    /// `cell_layout::tui_toolbar_effective_layout_with_overflow`'s own
    /// doc already keeps for the cell-grid resolver.
    #[test]
    fn pixel_overflow_outside_clip_horizontal_never_degrades_a_group() {
        let buttons = vec![group(
            "g",
            vec![
                action_with_icon("g:back", "Back", "I"),
                action_with_icon("g:forward", "Forward", "I"),
            ],
        )];
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        let cases = [
            (
                super::super::ToolbarOverflow::Wrap,
                super::super::ToolbarOrientation::Horizontal,
            ),
            (
                super::super::ToolbarOverflow::Menu,
                super::super::ToolbarOrientation::Horizontal,
            ),
            (
                super::super::ToolbarOverflow::Clip,
                super::super::ToolbarOrientation::Vertical,
            ),
        ];
        for (overflow, orientation) in cases {
            let bar = Toolbar::new(WidgetId::new("tb"))
                .with_buttons(buttons.clone())
                .with_layout_options(
                    super::super::ToolbarLayoutOptions::new()
                        .with_overflow(overflow)
                        .with_orientation(orientation),
                );
            let layout = Primitive::layout(&bar, &ctx, Rect::new(0.0, 0.0, 100.0, 100.0));
            assert_eq!(
                layout.effective_buttons, None,
                "{overflow:?}/{orientation:?} must not run the group degrade ladder"
            );
        }
    }

    /// `Primitive::paint` actually paints the degraded group — not just
    /// `Primitive::layout` reporting it — through the same shared pixel
    /// painter every GTK/macOS/Win-GUI backend calls: once a `Group` too
    /// wide for its bar drops to `IconOnly`, its children's labels must
    /// never reach the surface, only their icon glyphs. `#[cfg(feature =
    /// "gtk")]` picks the one pixel-paint backend this host can build and
    /// run; the code under test lives in `super::toolbar_effective` and
    /// `native_surface_paint::paint`, shared verbatim by GTK, macOS and
    /// Win-GUI, so this is the seam test for all three (see `CLAUDE.md`'s
    /// "One backend per issue").
    #[cfg(feature = "gtk")]
    #[test]
    fn pixel_paint_degrades_the_same_group_layout_already_picked() {
        use crate::backend::ImagePaintResult;
        use crate::event::{Point, Viewport};
        use crate::paint_surface::PaintSurface;
        use crate::types::Color;

        /// Records every text run painted — enough to tell an icon-only
        /// child's glyph-only run apart from a `Full` child's
        /// icon-plus-label run, with no Cairo/CoreGraphics/Direct2D host.
        /// `surface_measure_text` mirrors the `LayoutCtx::new(24.0, 8.0,
        /// false)` fallback below (`char_width` per character, no real
        /// measurer attached) so `Primitive::paint`'s own re-measure picks
        /// the exact tier `Primitive::layout` already did.
        #[derive(Default)]
        struct RecordingSurface {
            text_runs: Vec<(Rect, String, Color)>,
        }
        impl PaintSurface for RecordingSurface {
            fn surface_begin_frame(&mut self, _viewport: Viewport) {}
            fn surface_end_frame(&mut self) {}
            fn surface_viewport(&self) -> Viewport {
                Viewport::new(300.0, 100.0, 1.0)
            }
            fn surface_line_height(&self) -> f32 {
                24.0
            }
            fn surface_char_width(&self) -> f32 {
                8.0
            }
            fn surface_measure_text(&self, text: &str) -> (f32, f32) {
                (text.chars().count() as f32 * 8.0, 16.0)
            }
            fn surface_fill_rect(&mut self, _rect: Rect, _color: Color) {}
            fn surface_fill_rounded_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {}
            fn surface_stroke_rect(&mut self, _rect: Rect, _color: Color, _stroke_width: f32) {}
            fn surface_draw_text_run(&mut self, rect: Rect, text: &str, color: Color) {
                self.text_runs.push((rect, text.to_string(), color));
            }
            fn surface_draw_line(&mut self, _from: Point, _to: Point, _color: Color, _sw: f32) {}
            fn surface_push_clip(&mut self, _rect: Rect) {}
            fn surface_pop_clip(&mut self) {}
            fn surface_draw_image(
                &mut self,
                _rect: Rect,
                _image: &crate::Image,
            ) -> ImagePaintResult {
                ImagePaintResult::Unsupported
            }
        }

        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![group(
            "g",
            vec![
                action_with_icon("g:back", "Back", "I"),
                action_with_icon("g:forward", "Forward", "I"),
            ],
        )]);
        let ctx = LayoutCtx::new(24.0, 8.0, false);
        let layout = Primitive::layout(&bar, &ctx, Rect::new(0.0, 0.0, 100.0, 24.0));
        assert!(
            layout.effective_buttons.is_some(),
            "sanity: the group must have degraded at this width"
        );

        let theme = crate::Theme::default();
        let style = crate::Style::default();
        let env = crate::PaintEnv::new(&theme, &style);
        let mut surface = RecordingSurface::default();
        Primitive::paint(&bar, &layout, &mut surface, &env);

        assert!(
            surface.text_runs.iter().any(|(_, t, _)| t.trim() == "I"),
            "the icon-only child's glyph must still paint: {:?}",
            surface.text_runs
        );
        assert!(
            !surface
                .text_runs
                .iter()
                .any(|(_, t, _)| t.contains("Back") || t.contains("Forward")),
            "a degraded child's label must never reach the surface: {:?}",
            surface.text_runs
        );
    }

    fn split_button(id: &str, label: &str) -> ToolbarButton {
        ToolbarButton::SplitButton {
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            menu: vec![],
            enabled: true,
            is_active: false,
            tooltip: "Paste from the clipboard".to_string(),
            spec: None,
        }
    }

    /// A top-level split, then a `Group` holding a split and a menu
    /// button — every placement a split/menu half can hit-test from.
    fn split_bar() -> Toolbar {
        Toolbar::new(WidgetId::new("tb")).with_buttons(vec![
            split_button("tb:paste", "Paste"),
            ToolbarButton::Group {
                id: WidgetId::new("tb:grp"),
                items: vec![
                    split_button("tb:sum", "Sum"),
                    menu_button("tb:fmt", "Format"),
                ],
                exclusive: false,
                label: None,
                caption: None,
            },
        ])
    }

    /// Bar-relative bounds of the button `id`, top-level or a group child.
    fn bounds_of(layout: &ToolbarPrimitiveLayout, id: &str) -> Rect {
        let id = WidgetId::new(id);
        layout
            .layout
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

    fn press(
        bar: &Toolbar,
        layout: &ToolbarPrimitiveLayout,
        x: f32,
        y: f32,
    ) -> Handled<ToolbarEvent> {
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();
        let mut cx = EventCx::new(bar.id, &mut host);
        Interactive::handle(
            bar,
            &mut state,
            &pointer(PointerKind::Down(MouseButton::Left), x, y),
            layout,
            &mut cx,
        )
    }

    #[test]
    fn a_split_buttons_body_runs_its_action_and_its_chevron_opens_its_menu() {
        let bar = split_bar();
        for layout in layouts(&bar) {
            for id in ["tb:paste", "tb:sum"] {
                let b = bounds_of(&layout, id);
                let wid = WidgetId::new(id);
                assert_eq!(
                    layout.hit_test(b.x, b.y),
                    ToolbarHit::SplitButton {
                        id: wid,
                        part: ToolbarSplitPart::Primary
                    }
                );
                assert_eq!(
                    press(&bar, &layout, b.x, b.y),
                    Handled::Event(ToolbarEvent::ButtonClicked {
                        id: wid,
                        is_active: true
                    }),
                    "{id} body in {:?}",
                    layout.caret_extent
                );
                let chevron_x = b.x + b.width - 0.5;
                assert_eq!(
                    layout.hit_test(chevron_x, b.y),
                    ToolbarHit::SplitButton {
                        id: wid,
                        part: ToolbarSplitPart::Menu
                    }
                );
                assert_eq!(
                    press(&bar, &layout, chevron_x, b.y),
                    Handled::Event(ToolbarEvent::MenuRequested {
                        id: wid,
                        rect: Rect::new(
                            layout.area.x + b.x,
                            layout.area.y + b.y,
                            b.width,
                            b.height
                        ),
                    }),
                );
            }
        }
    }

    #[test]
    fn a_menu_button_inside_a_group_requests_its_dropdown() {
        let bar = split_bar();
        for layout in layouts(&bar) {
            let b = bounds_of(&layout, "tb:fmt");
            assert_eq!(
                press(&bar, &layout, b.x + 0.5, b.y),
                Handled::Event(ToolbarEvent::MenuRequested {
                    id: WidgetId::new("tb:fmt"),
                    rect: Rect::new(layout.area.x + b.x, layout.area.y + b.y, b.width, b.height),
                }),
            );
        }
    }

    #[test]
    fn both_halves_of_a_split_name_one_id_and_tooltip() {
        let bar = split_bar();
        for layout in layouts(&bar) {
            let regions = Interactive::sub_regions(&bar, &layout);
            let b = bounds_of(&layout, "tb:paste");
            let body = (b.x + 0.5, b.y + 0.5);
            let chevron = (b.x + b.width - 0.5, b.y + 0.5);
            let sub_at = |(x, y): (f32, f32)| {
                regions
                    .iter()
                    .find(|(r, _)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
                    .map(|(_, sub)| *sub)
                    .expect("a region covers the point")
            };
            let (body_sub, chevron_sub) = (sub_at(body), sub_at(chevron));
            assert_eq!(
                ToolbarSubPart::from_sub_target(chevron_sub),
                Some(ToolbarSubPart::DropdownArrow(0))
            );
            assert_eq!(
                ToolbarSubPart::from_sub_target(body_sub),
                Some(ToolbarSubPart::Button(0))
            );
            for sub in [body_sub, chevron_sub] {
                assert_eq!(
                    Interactive::sub_region_id(&bar, &layout, sub),
                    Some(WidgetId::new("tb:paste"))
                );
                assert_eq!(
                    Interactive::sub_region_tooltip(&bar, &layout, sub).as_deref(),
                    Some("Paste from the clipboard")
                );
            }
        }
    }

    #[test]
    fn enter_runs_a_focused_split_and_alt_down_opens_its_menu() {
        let bar = split_bar();
        let layout = pixel_layout_of(&bar);
        let mut host = MockHost::new(Units::Pixels);
        let mut state = ToolbarState::default();
        let mut cx = EventCx::new(bar.id, &mut host);
        assert_eq!(
            Interactive::handle(&bar, &mut state, &key(NamedKey::Enter), &layout, &mut cx),
            Handled::Event(ToolbarEvent::ButtonClicked {
                id: WidgetId::new("tb:paste"),
                is_active: true
            })
        );
        let alt_down = RoutedEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Down),
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            repeat: false,
        });
        let b = bounds_of(&layout, "tb:paste");
        assert_eq!(
            Interactive::handle(&bar, &mut state, &alt_down, &layout, &mut cx),
            Handled::Event(ToolbarEvent::MenuRequested {
                id: WidgetId::new("tb:paste"),
                rect: Rect::new(layout.area.x + b.x, layout.area.y + b.y, b.width, b.height),
            })
        );
    }

    #[test]
    fn a_disabled_split_is_inert_and_no_focus_stop() {
        let mut split = split_button("tb:paste", "Paste");
        if let ToolbarButton::SplitButton { enabled, .. } = &mut split {
            *enabled = false;
        }
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![split]);
        assert_eq!(Interactive::focus(&bar), FocusSpec::None);
        for layout in layouts(&bar) {
            let b = bounds_of(&layout, "tb:paste");
            assert_eq!(layout.hit_test(b.x, b.y), ToolbarHit::Empty);
            assert_eq!(layout.hit_test(b.x + b.width - 0.5, b.y), ToolbarHit::Empty);
        }
    }

    /// A `Large` split's menu half is its lower (label-and-chevron) row.
    #[cfg(feature = "tui")]
    #[test]
    fn a_large_splits_lower_row_is_its_menu_half() {
        let mut spec = crate::primitives::button::ButtonSpec::new("Paste");
        spec.size = crate::primitives::button::ButtonSize::Large;
        let mut split = split_button("tb:paste", "Paste");
        if let ToolbarButton::SplitButton { spec: s, icon, .. } = &mut split {
            *s = Some(spec);
            *icon = Some("P".to_string());
        }
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![split]);
        let layout = Primitive::layout(
            &bar,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 40.0, 2.0),
        );
        let b = bounds_of(&layout, "tb:paste");
        let id = WidgetId::new("tb:paste");
        assert_eq!(
            layout.hit_test(b.x + b.width - 0.5, b.y),
            ToolbarHit::SplitButton {
                id,
                part: ToolbarSplitPart::Primary
            }
        );
        assert_eq!(
            layout.hit_test(b.x, b.y + 1.0),
            ToolbarHit::SplitButton {
                id,
                part: ToolbarSplitPart::Menu
            }
        );
    }

    /// [`split_button`] with an icon and
    /// [`crate::primitives::button::ButtonSize::Large`] set — the same
    /// shape [`a_large_splits_lower_row_is_its_menu_half`] builds by
    /// hand, factored out for the single-row fallback tests below.
    #[cfg(feature = "tui")]
    fn large_split(id: &str, label: &str, icon: &str) -> ToolbarButton {
        let mut spec = crate::primitives::button::ButtonSpec::new(label);
        spec.size = crate::primitives::button::ButtonSize::Large;
        let mut split = split_button(id, label);
        if let ToolbarButton::SplitButton {
            spec: s, icon: i, ..
        } = &mut split
        {
            *s = Some(spec);
            *i = Some(icon.to_string());
        }
        split
    }

    /// A top-level `Large` split on a bar only 1 row tall has no spare
    /// row to stack its icon over its label into, so
    /// [`super::cell_paint::draw_toolbar_item`] falls back to the same
    /// single-row `[ icon label ▾ ]` [`draw_stacked_action_fallback_row`]
    /// paints for a plain `Large` action — the body must still hit-test
    /// as [`ToolbarSplitPart::Primary`], with only the trailing chevron
    /// strip as [`ToolbarSplitPart::Menu`].
    #[cfg(feature = "tui")]
    #[test]
    fn a_large_splits_1row_fallback_still_has_a_primary_half() {
        let bar = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![large_split("tb:paste", "Paste", "P")]);
        let layout = Primitive::layout(
            &bar,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 40.0, 1.0),
        );
        let b = bounds_of(&layout, "tb:paste");
        let id = WidgetId::new("tb:paste");
        assert_eq!(
            layout.hit_test(b.x, b.y),
            ToolbarHit::SplitButton {
                id,
                part: ToolbarSplitPart::Primary
            },
            "a 1-row Large split's own body must stay clickable"
        );
        assert_eq!(
            layout.hit_test(b.x + b.width - 0.5, b.y),
            ToolbarHit::SplitButton {
                id,
                part: ToolbarSplitPart::Menu
            }
        );
    }

    /// The same single-row fallback, with the `Large` split nested in a
    /// `Group` — [`super::cell_paint::draw_group_horizontal`]'s own
    /// fallback (no second content row to stack into) must agree with
    /// [`ToolbarLayout::split_menu_rect`] the same way.
    #[cfg(feature = "tui")]
    #[test]
    fn a_large_splits_group_child_1row_fallback_still_has_a_primary_half() {
        let bar = Toolbar::new(WidgetId::new("tb")).with_buttons(vec![ToolbarButton::Group {
            id: WidgetId::new("tb:grp"),
            items: vec![large_split("tb:paste", "Paste", "P")],
            exclusive: false,
            label: None,
            caption: None,
        }]);
        let layout = Primitive::layout(
            &bar,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 40.0, 1.0),
        );
        let b = bounds_of(&layout, "tb:paste");
        let id = WidgetId::new("tb:paste");
        assert_eq!(
            layout.hit_test(b.x, b.y),
            ToolbarHit::SplitButton {
                id,
                part: ToolbarSplitPart::Primary
            },
            "a 1-row Large split's body must stay clickable inside a Group too"
        );
        assert_eq!(
            layout.hit_test(b.x + b.width - 0.5, b.y),
            ToolbarHit::SplitButton {
                id,
                part: ToolbarSplitPart::Menu
            }
        );
    }

    /// A vertical rail never has a second row to stack into (every item
    /// is exactly one row — see [`super::cell_paint::draw_toolbar_oriented`]'s
    /// own doc), so a `Large` split there always paints the single-row
    /// fallback shape, never the two-row stack.
    ///
    /// Unlike the other two single-row fallbacks above, this doesn't also
    /// check a trailing `Menu` point: [`super::cell_layout::tui_toolbar_effective_layout_with_overflow`]'s
    /// `Vertical` arm measures every item at a fixed 1-row-tall slot (by
    /// design — a rail's row height never varies with content), which
    /// feeds [`ToolbarLayout::split_chevron_extent`] a `0` delta
    /// regardless of split size. That is pre-existing for a non-`Large`
    /// split on a rail too, so fixing it is a seam of its own rather
    /// than part of this `Large`-specific fallback.
    #[cfg(feature = "tui")]
    #[test]
    fn a_large_split_on_a_vertical_rail_still_has_a_primary_half() {
        let bar = Toolbar::new(WidgetId::new("tb"))
            .with_buttons(vec![large_split("tb:paste", "Paste", "P")])
            .with_orientation(super::super::ToolbarOrientation::Vertical);
        let layout = Primitive::layout(
            &bar,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 12.0, 5.0),
        );
        let b = bounds_of(&layout, "tb:paste");
        let id = WidgetId::new("tb:paste");
        assert_eq!(
            layout.hit_test(b.x, b.y),
            ToolbarHit::SplitButton {
                id,
                part: ToolbarSplitPart::Primary
            },
            "a vertical rail's Large split body must stay clickable"
        );
    }
}
