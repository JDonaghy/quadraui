//! `Markdown` primitive: a scrollable, read-only markdown viewer, on the
//! widget contract (`Primitive` + `Interactive`).
//!
//! `source` is raw markdown. The widget renders it through the shared
//! markdown adapter ([`render_markdown_to_styled`]) into a
//! [`TextDisplay`] and composes that display: layout, paint, scrolling
//! and scrollbar dragging are the display's own, and its scroll event
//! reaches the host unchanged as `UiEvent::TextDisplay(id, Scrolled { .. })`.
//! `scroll_offset` is app-owned, the same controlled contract as
//! [`TextDisplay::scroll_offset`].
//!
//! Each visible line carrying a link is a sub-region; a left press on one
//! reports `UiEvent::RichTextLinkClicked(id, url)`, the event a
//! `RichTextPopup` link already uses. Hit resolution is line-grained —
//! the first link on a line wins — matching the display's own line hits.
//!
//! **On a cell grid (TUI), the document is pre-wrapped to the widget's
//! own width** through [`crate::compose::markdown::wrap_rendered_markdown`]
//! before it ever reaches [`TextDisplay`]: each row [`Self::display_at`]
//! hands the display already fits the available columns, so
//! `TextDisplay`'s own generic wrap (which would otherwise prefix a
//! continuation row with its downward-arrow marker — the right call for a
//! log tail, wrong for prose) never triggers. Headings stay a single bold
//! row; lists and blockquotes keep their marker/bar on every wrapped
//! continuation row because the renderer itself re-applies it. The wrap
//! width is re-derived from `rect` on every [`Primitive::layout`] call, so
//! a resize re-wraps for free.
//!
//! **On a pixel grid (GTK and, through the same shared painter, macOS
//! and Win), the widget composes [`MessageList`] instead of
//! [`TextDisplay`]**: one [`MessageRow`] per rendered markdown line,
//! carrying that line's [`RenderedMarkdown::line_scales`] factor and
//! [`crate::FontRole::Editor`] for a fenced-code-block
//! ([`RenderedMarkdown::code_blocks`]) or pipe-table
//! ([`RenderedMarkdown::tables`]) line, [`crate::FontRole::Chrome`]
//! (the widget's own default — see [`Primitive::font_role`] below) for
//! everything else. A table paints in the editor font specifically so
//! its character-padded columns and box-drawing rules — sized for a
//! monospace grid — line up on a proportional-font pixel surface too,
//! the same reuse-over-reimplementation this widget's table rendering
//! already gets from [`crate::compose::markdown`]: a second,
//! measured-column pixel table layout is not built for this.
//! [`MessageList::layout_scaled`] stacks a heading row at
//! `line_scales[i]` times the base row height instead of centring its
//! enlarged glyphs into a body-sized row, and paints each row at the box
//! that layout produced through `message_list::native_surface_paint`'s
//! shared pixel painter — the same one [`crate::compose::Chat`]'s
//! transcript paints through, not a second copy. A markdown heading is
//! visibly taller than a body row, in the proportional UI font; a
//! fenced block or table reads in the editor font. A fixed padding
//! insets the rect the rows stack into from the widget's own edge.
//!
//! The document word-wraps to that padded width on a pixel grid too,
//! through [`crate::compose::markdown::wrap_rendered_markdown_px`] —
//! the same wrap algorithm [`tui_wrap_width`]'s cell-grid caller uses,
//! generalised from a display-cell budget to real font-measured pixels.
//! [`Primitive::layout`] and [`Primitive::paint`] each build the wrap
//! independently (through [`markdown_pixel_rows`]), one from
//! [`crate::primitive::LayoutCtx::text_width`], the other from the live
//! [`crate::paint_surface::PaintSurface::surface_measure_text`] — the
//! same font metrics reached through the two measurement seams every
//! other pixel-layout primitive in this crate already trusts to agree
//! (see `quadraui::primitives::data_table`'s own layout/paint split).
//! A fenced code block and a table are never wrapped, same as the
//! cell-grid story; a heading wraps at its own, larger scale, and every
//! row it wraps into keeps that scale too; a wrapped list item or
//! blockquote keeps its own indent/bar on every continuation row. Every
//! heading and `**bold**` run measures [`BOLD_WIDTH_ALLOWANCE`] wider
//! than its regular weight, in both `width_of` closures, so a bold run
//! wraps before it would otherwise overflow the padded width.

use serde::{Deserialize, Serialize};

use crate::compose::markdown::{
    render_markdown_to_styled, wrap_rendered_markdown, RenderedMarkdown,
};
use crate::event::Rect;
use crate::interactive::{Interactive, SubTarget};
use crate::primitive::{cell_grid_rect, Primitive, Units};
use crate::primitives::message_list::{
    MessageList, MessageListEvent, MessageListLayout, MessageRow,
};
use crate::primitives::text_display::{
    TextDisplay, TextDisplayEvent, TextDisplayLine, TextDisplayPrimitiveLayout, TextDisplayState,
};
use crate::theme::Theme;
use crate::types::{Decoration, WidgetId};
use crate::{FontRole, Handled};

/// A scrollable, read-only markdown viewer.
///
/// # Examples
///
/// ```
/// use quadraui::{Markdown, WidgetId};
///
/// let md = Markdown::new(WidgetId::new("readme"), "# Title\n\nSee [docs](https://example.com).");
/// assert_eq!(md.scroll_offset, 0);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Markdown {
    pub id: WidgetId,
    /// Raw markdown text.
    pub source: String,
    /// Lines scrolled off the top. The app owns it and applies the
    /// display's `Scrolled` event back onto it.
    #[serde(default)]
    pub scroll_offset: usize,
}

impl Markdown {
    /// A viewer over `source`, scrolled to the top.
    pub fn new(id: WidgetId, source: impl Into<String>) -> Self {
        Self {
            id,
            source: source.into(),
            scroll_offset: 0,
        }
    }

    /// `source` rendered with `theme`'s colours, as the [`TextDisplay`]
    /// this widget composes plus the link table the render found.
    ///
    /// Unwrapped — the pixel-backend (GTK) story. Equivalent to
    /// `self.display_at(theme, None)`.
    pub fn display(&self, theme: &Theme) -> (TextDisplay, RenderedMarkdown) {
        self.display_at(theme, None)
    }

    /// `source` rendered with `theme`'s colours and, when `wrap_width` is
    /// `Some`, word-wrapped to that many display cells through
    /// [`wrap_rendered_markdown`] before becoming the [`TextDisplay`] this
    /// widget composes. `wrap_width` of `None` (or `Some(0)`) leaves the
    /// render unwrapped.
    ///
    /// Every caller that builds a [`TextDisplay`] from this widget's
    /// source — [`Primitive::layout`], [`Primitive::paint_cells`] and
    /// [`Interactive::handle`] — goes through this one function with the
    /// same `wrap_width`, so the row count (and therefore every row
    /// index, link hit and scroll bound) agrees across layout, paint and
    /// routing.
    pub fn display_at(
        &self,
        theme: &Theme,
        wrap_width: Option<usize>,
    ) -> (TextDisplay, RenderedMarkdown) {
        let parsed = render_markdown_to_styled(&self.source, theme);
        let rendered = match wrap_width {
            Some(width) if width > 0 => wrap_rendered_markdown(&parsed, theme, width),
            _ => parsed,
        };
        let lines = rendered
            .lines
            .iter()
            .cloned()
            .map(|text| TextDisplayLine {
                spans: text.spans,
                decoration: Decoration::default(),
                timestamp: None,
            })
            .collect();
        let display = TextDisplay {
            id: self.id,
            lines,
            scroll_offset: self.scroll_offset,
            items_window: None,
            auto_scroll: false,
            max_lines: 0,
            has_focus: false,
            title: None,
            show_scrollbar: false,
        };
        (display, rendered)
    }
}

/// The word-wrap column budget for a cell-grid (TUI) layout of this
/// widget at `rect`, or `None` on a pixel grid (GTK), where wrapping is a
/// separate widget change. Matches the column budget
/// [`crate::primitives::text_display::cell_layout`] resolves for the same
/// `rect` (title-less, scrollbar-less `TextDisplay`, so its body is the
/// whole of [`cell_grid_rect`]), so a row [`Markdown::display_at`] already
/// wrapped to this width never triggers `TextDisplay`'s own generic wrap.
fn tui_wrap_width(ctx: &crate::primitive::LayoutCtx, rect: Rect) -> Option<usize> {
    match ctx.units() {
        Units::Cells => Some(cell_grid_rect(rect).width.max(0.0) as usize),
        Units::Pixels => None,
    }
}

/// A bold run's width allowance over its regular-weight measurement, for
/// [`markdown_pixel_rows`]'s `width_of` on both the layout and paint
/// call sites.
///
/// [`crate::primitive::LayoutCtx::text_width`] has no bold-aware
/// measurer (it takes a [`FontRole`], not a weight), so a wrap pass
/// built on it alone under-measures every heading and `**bold**` run —
/// a bold proportional glyph is reliably wider than its regular-weight
/// twin. Rather than measuring paint's bold runs through the live,
/// backend-real [`crate::paint_surface::PaintSurface::surface_measure_text_styled`]
/// while layout keeps guessing, both call sites apply this same fixed
/// allowance, so they keep agreeing on where a row breaks — see this
/// widget's own module doc on why layout and paint must always wrap to
/// the same rows. `1.13` sits at the wide end of a regular/bold pair's
/// typical width difference in a proportional UI font, so a bold run
/// wraps a little early rather than ever overflowing the padded width.
const BOLD_WIDTH_ALLOWANCE: f32 = 1.13;

/// How far a pixel-backend layout insets `rect` before stacking rows
/// into it — the "leave some padding between the widget's edge and its
/// text" requirement. A fraction of the base row height rather than a
/// fixed pixel count, so the gutter scales with the UI font the same
/// way the rows themselves do.
fn markdown_pixel_padding(base_line_height: f32) -> f32 {
    (base_line_height * 0.5).max(4.0)
}

/// `rect` inset on every side by [`markdown_pixel_padding`] — never
/// negative; a `rect` too small for the padding on one axis collapses
/// that axis to zero width/height rather than flipping sign.
fn markdown_padded_rect(rect: Rect, base_line_height: f32) -> Rect {
    let pad = markdown_pixel_padding(base_line_height);
    let width = (rect.width - 2.0 * pad).max(0.0);
    let height = (rect.height - 2.0 * pad).max(0.0);
    let x = rect.x + (rect.width - width) / 2.0;
    let y = rect.y + pad.min(rect.height / 2.0).max(0.0);
    Rect::new(x, y, width, height)
}

/// Every line index covered by one of `rendered`'s fenced code blocks —
/// the opening/closing fence rows plus every content row between them —
/// so [`markdown_rows_from_rendered`] can mark each as
/// [`crate::FontRole::Editor`].
fn markdown_code_line_set(rendered: &RenderedMarkdown) -> std::collections::HashSet<usize> {
    let mut set = std::collections::HashSet::new();
    let last = rendered.lines.len().saturating_sub(1);
    for block in &rendered.code_blocks {
        let end = block.fence_close.unwrap_or(last);
        for i in block.fence_open..=end.max(block.fence_open) {
            set.insert(i);
        }
    }
    set
}

/// Every line index covered by one of `rendered`'s pipe tables — header,
/// separator and every body row — so [`markdown_rows_from_rendered`] can
/// mark each as [`crate::FontRole::Editor`] the same way it already does
/// for a fenced code block's own lines.
fn markdown_table_line_set(rendered: &RenderedMarkdown) -> std::collections::HashSet<usize> {
    let mut set = std::collections::HashSet::new();
    for table in &rendered.tables {
        set.extend(table.clone());
    }
    set
}

/// `rendered`'s lines as the [`MessageRow`]s a pixel-backend
/// [`MessageList`] paints: one row per rendered line, in source order,
/// carrying that line's scale and, for a fenced-code-block or pipe-table
/// line, the editor font role — see this module's own doc for why a
/// table reads in the editor font rather than getting its own
/// measured-column pixel layout.
fn markdown_rows_from_rendered(rendered: &RenderedMarkdown, theme: &Theme) -> Vec<MessageRow> {
    let code_lines = markdown_code_line_set(rendered);
    let table_lines = markdown_table_line_set(rendered);
    rendered
        .lines
        .iter()
        .zip(rendered.line_scales.iter())
        .enumerate()
        .map(|(i, (text, &scale))| {
            let font_role = if code_lines.contains(&i) || table_lines.contains(&i) {
                FontRole::Editor
            } else {
                FontRole::Chrome
            };
            MessageRow {
                font_role,
                ..MessageRow::styled(text.clone(), theme.surface_fg, 0.0, scale)
            }
        })
        .collect()
}

/// Pixel-grid rows for `rendered`, word-wrapped to `rect`'s own padded
/// width (see [`markdown_padded_rect`]) through
/// [`crate::compose::markdown::wrap_rendered_markdown_px`] and
/// `width_of` — the one path [`Primitive::layout`] and
/// [`Primitive::paint`] both build their [`MessageList`] from, so a
/// resize (layout, measured through [`crate::primitive::LayoutCtx`]) and
/// a repaint in the live theme (paint, measured through the live
/// [`crate::paint_surface::PaintSurface`]) always wrap to the same rows.
fn markdown_pixel_rows(
    id: WidgetId,
    rendered: &RenderedMarkdown,
    theme: &Theme,
    rect: Rect,
    base_line_height: f32,
    scroll_offset: usize,
    width_of: &dyn Fn(char, bool) -> f32,
) -> (MessageList, MessageListLayout, Vec<MarkdownLink>) {
    let padded = markdown_padded_rect(rect, base_line_height);
    let wrapped = crate::compose::markdown::wrap_rendered_markdown_px(
        rendered,
        theme,
        padded.width,
        width_of,
    );
    let list = MessageList {
        id,
        rows: markdown_rows_from_rendered(&wrapped, theme),
        scroll_top: scroll_offset,
    };
    let rows_layout = list.layout_scaled(padded, base_line_height);
    let links = markdown_links_from_rows(&wrapped, &rows_layout);
    (list, rows_layout, links)
}

/// The [`MarkdownLink`]s visible in `rows_layout`, matching `rendered`'s
/// link table the same way [`Primitive::layout`]'s cell-grid branch
/// matches it against `TextDisplay`'s visible lines: unwrapped pixel
/// rendering is one row per rendered line, so a row's
/// [`crate::primitives::message_list::VisibleMessageRow::idx`] is
/// directly a `rendered.links` line index.
fn markdown_links_from_rows(
    rendered: &RenderedMarkdown,
    rows_layout: &MessageListLayout,
) -> Vec<MarkdownLink> {
    rows_layout
        .visible_rows
        .iter()
        .filter_map(|visible| {
            let (_, _, url) = rendered
                .links
                .iter()
                .find(|(line_idx, _, _)| *line_idx == visible.idx)?;
            Some(MarkdownLink {
                bounds: visible.bounds,
                url: url.clone(),
            })
        })
        .collect()
}

/// One visible link: the absolute rect of the line it sits on, and its
/// URL.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownLink {
    /// The link's line, in absolute coordinates.
    pub bounds: Rect,
    /// Where the link points.
    pub url: String,
}

/// A pixel-backend-only companion to [`MarkdownLayout::rows`]: the
/// [`MessageList`] the rendered markdown lines became, and the
/// [`MessageListLayout`] it resolved against the widget's (padded)
/// rect via [`MessageList::layout_scaled`].
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownRows {
    pub list: MessageList,
    pub layout: MessageListLayout,
}

/// [`Primitive::Layout`] for [`Markdown`]: the composed display's layout
/// and the visible links.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownLayout {
    /// The composed [`TextDisplay`]'s own layout. Populated on every
    /// backend — a cell grid paints through it directly; a pixel grid
    /// still uses its `area`/`body` for this widget's own geometry (sub
    /// regions, hit-test fallbacks) even though [`Self::rows`] is what
    /// actually paints there.
    pub display: TextDisplayPrimitiveLayout,
    /// One entry per visible line carrying a link, top to bottom.
    pub links: Vec<MarkdownLink>,
    /// `Some` on a pixel grid (GTK and, through the same shared
    /// painter, macOS and Win), `None` on a cell grid — see this
    /// widget's own module doc.
    pub rows: Option<MarkdownRows>,
}

impl MarkdownLayout {
    /// The link whose line contains the absolute point `(x, y)`.
    pub fn link_at(&self, x: f32, y: f32) -> Option<&MarkdownLink> {
        self.links
            .iter()
            .find(|link| link.bounds.contains(crate::event::Point::new(x, y)))
    }
}

/// What a [`Markdown`]'s [`crate::interactive::Interactive::handle`]
/// resolves one gesture to.
#[derive(Debug, Clone, PartialEq)]
pub enum MarkdownAction {
    /// A press landed on a link.
    LinkClicked(String),
    /// The composed display reported a scroll (or a key it declined).
    Display(TextDisplayEvent),
}

impl crate::interactive::WidgetAction for MarkdownAction {
    fn into_ui_event(self, id: WidgetId) -> crate::UiEvent {
        match self {
            MarkdownAction::LinkClicked(url) => crate::UiEvent::RichTextLinkClicked(id, url),
            MarkdownAction::Display(event) => crate::UiEvent::TextDisplay(id, event),
        }
    }
}

impl Primitive for Markdown {
    type Layout = MarkdownLayout;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// [`crate::FontRole::Chrome`] — a markdown document is prose, not
    /// code, by default. A pixel-backend fenced-code-block row opts
    /// into [`crate::FontRole::Editor`] on its own, per row
    /// ([`markdown_rows_from_rendered`]); a cell grid has one font and
    /// is unaffected either way (see [`crate::WithFontRole`]'s own doc).
    fn font_role(&self) -> crate::FontRole {
        crate::FontRole::Chrome
    }

    fn measure(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        avail: crate::primitive::Size,
    ) -> crate::NaturalSize {
        let wrap_width = match ctx.units() {
            Units::Cells if avail.width.is_finite() && avail.width > 0.0 => {
                Some(avail.width.round() as usize)
            }
            _ => None,
        };
        let display = crate::WithFontRole::new(
            self.display_at(&Theme::default(), wrap_width).0,
            self.font_role(),
        );
        Primitive::measure(&display, ctx, avail)
    }

    /// The display's own layout over the rendered lines, plus a link rect
    /// for every visible line that carries one. Which lines exist and
    /// where their links sit never depends on colour, so the default
    /// theme renders them here; paint re-renders with the real one.
    ///
    /// The display lays out in this widget's own [`Primitive::font_role`]
    /// rather than the plain display's chrome default, so its rows sit on
    /// the pitch of the font they paint in. On a pixel grid this is also
    /// where [`MarkdownLayout::rows`] gets built — see this widget's own
    /// module doc — with links re-derived from that row layout instead
    /// of from the display's, so link hits always agree with what pixel
    /// paint actually painted.
    fn layout(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> MarkdownLayout {
        let wrap_width = tui_wrap_width(ctx, rect);
        let (display, rendered) = self.display_at(&Theme::default(), wrap_width);
        let display = crate::WithFontRole::new(display, self.font_role());
        let display_layout = Primitive::layout(&display, ctx, rect);

        if matches!(ctx.units(), Units::Pixels) {
            let base_line_height = ctx.line_height.max(1.0);
            let role = self.font_role();
            let width_of = |c: char, bold: bool| -> f32 {
                let mut buf = [0u8; 4];
                let w = ctx.text_width(c.encode_utf8(&mut buf), role);
                if bold {
                    w * BOLD_WIDTH_ALLOWANCE
                } else {
                    w
                }
            };
            let (list, rows_layout, links) = markdown_pixel_rows(
                self.id,
                &rendered,
                &Theme::default(),
                rect,
                base_line_height,
                self.scroll_offset,
                &width_of,
            );
            return MarkdownLayout {
                display: display_layout,
                links,
                rows: Some(MarkdownRows {
                    list,
                    layout: rows_layout,
                }),
            };
        }

        let body = display_layout.body;
        let links = display_layout
            .layout
            .visible_lines
            .iter()
            .filter_map(|visible| {
                let (_, _, url) = rendered
                    .links
                    .iter()
                    .find(|(line_idx, _, _)| *line_idx == visible.line_idx)?;
                Some(MarkdownLink {
                    bounds: Rect::new(
                        body.x + visible.bounds.x,
                        body.y + visible.bounds.y,
                        visible.bounds.width,
                        visible.bounds.height,
                    ),
                    url: url.clone(),
                })
            })
            .collect();
        MarkdownLayout {
            display: display_layout,
            links,
            rows: None,
        }
    }

    fn paint(
        &self,
        layout: &MarkdownLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        #[cfg(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        if layout.rows.is_some() {
            // Re-render with `env`'s real theme (layout built its rows
            // against `Theme::default()`, same as the cell-grid branch
            // below re-renders `display`) and re-wrap through the same
            // `markdown_pixel_rows` path, measured here through the live
            // surface instead of `layout`'s `LayoutCtx` — both reach the
            // same backend's real font metrics for this role, so the
            // row count/order it produces matches what `layout`
            // already resolved `rows.layout`'s geometry from. `rect` and
            // `base_line_height` are `layout`'s own: `layout.display.area`
            // is `Primitive::layout`'s `rect` parameter verbatim (the
            // composed `TextDisplay` has no title/scrollbar to inset it),
            // and `env.row_height` is the same `ctx.line_height` that
            // call built its own `LayoutCtx` from.
            let rendered = render_markdown_to_styled(&self.source, env.theme());
            let rect = layout.display.area;
            let base_line_height = env.row_height.max(1.0);
            let surface_ref: &dyn crate::paint_surface::PaintSurface = &*surface;
            // Deliberately not `surface_measure_text_styled`: that would
            // measure a bold run at this backend's own real bold metric
            // while `layout`'s `width_of` above (no bold-aware
            // `LayoutCtx` measurer to call) only applies
            // `BOLD_WIDTH_ALLOWANCE`. Two different bold rules could wrap
            // a heading to a different row count here than `layout`
            // already resolved `rows.layout`'s geometry from, so paint
            // applies the exact same allowance instead.
            let width_of = |c: char, bold: bool| -> f32 {
                let mut buf = [0u8; 4];
                let w = surface_ref.surface_measure_text(c.encode_utf8(&mut buf)).0;
                if bold {
                    w * BOLD_WIDTH_ALLOWANCE
                } else {
                    w
                }
            };
            let (repainted, repainted_layout, _links) = markdown_pixel_rows(
                self.id,
                &rendered,
                env.theme(),
                rect,
                base_line_height,
                self.scroll_offset,
                &width_of,
            );
            crate::primitives::message_list::native_surface_paint::paint(
                &repainted,
                surface,
                &repainted_layout,
            );
            return;
        }
        let (display, _) = self.display(env.theme());
        Primitive::paint(&display, &layout.display, surface, env);
    }

    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &MarkdownLayout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        // `layout.display.area` is the exact rect `Primitive::layout` laid
        // this out at, so re-deriving the wrap width from it (rather than
        // from a rect threaded separately into `paint_cells`) always
        // matches what `layout` wrapped to.
        let wrap_width = Some(layout.display.area.width.max(0.0) as usize);
        let (display, _) = self.display_at(env.theme(), wrap_width);
        Primitive::paint_cells(&display, &layout.display, cells, env);
    }
}

impl Interactive for Markdown {
    type State = TextDisplayState;
    type Action = MarkdownAction;

    /// Links are reached by pointer, so the viewer is no focus stop of
    /// its own.
    fn focus(&self) -> crate::interactive::FocusSpec {
        crate::interactive::FocusSpec::None
    }

    /// One region per visible link line, `SubTarget(i)` for the `i`-th,
    /// in widget-local space.
    fn sub_regions(&self, layout: &MarkdownLayout) -> Vec<(Rect, SubTarget)> {
        let (ox, oy) = (layout.display.area.x, layout.display.area.y);
        layout
            .links
            .iter()
            .enumerate()
            .map(|(i, link)| {
                (
                    Rect::new(
                        link.bounds.x - ox,
                        link.bounds.y - oy,
                        link.bounds.width,
                        link.bounds.height,
                    ),
                    SubTarget(i as u64),
                )
            })
            .collect()
    }

    /// A left press on a link line reports the link; every other event
    /// (the wheel, the scrollbar, keys) is the composed display's.
    fn handle(
        &self,
        state: &mut TextDisplayState,
        event: &crate::interactive::RoutedEvent,
        layout: &MarkdownLayout,
        cx: &mut crate::interactive::EventCx,
    ) -> Handled<MarkdownAction> {
        use crate::interactive::{PointerKind, RoutedEvent};

        if let RoutedEvent::Pointer {
            kind: PointerKind::Down(crate::event::MouseButton::Left),
            local,
            ..
        } = event
        {
            let area = layout.display.area;
            if let Some(link) = layout.link_at(area.x + local.x, area.y + local.y) {
                return Handled::Event(MarkdownAction::LinkClicked(link.url.clone()));
            }
        }

        if let Some(rows) = &layout.rows {
            // Pixel grid: route through the composed `MessageList`'s own
            // wheel math against `rows.layout` — the variable-row-height
            // stack pixel paint actually painted — rather than
            // `TextDisplay`'s unwrapped, uniform-height one, so a wheel
            // notch scrolls by exactly the rows paint agrees it scrolled
            // by. `MarkdownAction::Display` keeps the same wire shape
            // either way: `MessageListEvent::Scrolled::scroll_top` is the
            // same row index `TextDisplayEvent::Scrolled::new_offset` is.
            return match rows.list.handle(&mut (), event, &rows.layout, cx) {
                Handled::Event(MessageListEvent::Scrolled { scroll_top, .. }) => {
                    Handled::Event(MarkdownAction::Display(TextDisplayEvent::Scrolled {
                        new_offset: scroll_top,
                    }))
                }
                Handled::Consumed => Handled::Consumed,
                Handled::Ignored => Handled::Ignored,
            };
        }

        // `layout.display.area` is the rect `Primitive::layout` resolved
        // this widget's wrap width from; re-deriving it here from the
        // same area (rather than from `cx.units()` alone) keeps the
        // `TextDisplay` routing scroll/key events the same row count the
        // one that was actually painted.
        let wrap_width = Some(layout.display.area.width.max(0.0) as usize);
        let (display, _) = self.display_at(&Theme::default(), wrap_width);
        match display.handle(state, event, &layout.display, cx) {
            Handled::Event(event) => Handled::Event(MarkdownAction::Display(event)),
            Handled::Consumed => Handled::Consumed,
            Handled::Ignored => Handled::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interactive::{PointerKind, RoutedEvent};
    use crate::primitive::LayoutCtx;
    use crate::{MouseButton, Point};

    fn md() -> Markdown {
        Markdown::new(
            WidgetId::new("md"),
            "# Title\n\nplain line\n\nsee [docs](https://example.com/docs)\n",
        )
    }

    fn run(md: &Markdown, layout: &MarkdownLayout, event: RoutedEvent) -> Handled<MarkdownAction> {
        run_in(md, layout, event, Units::Cells)
    }

    fn run_in(
        md: &Markdown,
        layout: &MarkdownLayout,
        event: RoutedEvent,
        units: Units,
    ) -> Handled<MarkdownAction> {
        let mut state = TextDisplayState::default();
        crate::compose::widget_host::with_cx(md.id, units, |cx| {
            md.handle(&mut state, &event, layout, cx)
        })
        .0
    }

    /// A pixel-grid `LayoutCtx` — `line_height > 1.0` is what
    /// [`crate::primitive::LayoutCtx::units`] reads as [`Units::Pixels`].
    fn pixel_ctx() -> LayoutCtx<'static> {
        LayoutCtx::new(16.0, 8.0, false)
    }

    #[test]
    fn a_press_on_a_link_line_reports_its_url_and_elsewhere_does_not() {
        let md = md();
        let layout = Primitive::layout(
            &md,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 40.0, 10.0),
        );
        assert_eq!(layout.links.len(), 1);
        let link = layout.links[0].bounds;
        let press = |y: f32| RoutedEvent::Pointer {
            kind: PointerKind::Down(MouseButton::Left),
            sub: None,
            local: Point::new(link.x + 1.0, y),
            mods: Default::default(),
        };
        assert_eq!(
            run(&md, &layout, press(link.y)),
            Handled::Event(MarkdownAction::LinkClicked(
                "https://example.com/docs".into()
            ))
        );
        assert!(!matches!(
            run(&md, &layout, press(0.0)),
            Handled::Event(MarkdownAction::LinkClicked(_))
        ));
        assert_eq!(md.sub_regions(&layout).len(), 1);
    }

    #[test]
    fn the_wheel_scrolls_through_the_composed_display() {
        let mut md = md();
        md.source = (0..40).map(|i| format!("line {i}\n\n")).collect();
        let layout = Primitive::layout(
            &md,
            &LayoutCtx::new(1.0, 1.0, false),
            Rect::new(0.0, 0.0, 40.0, 5.0),
        );
        let wheel = RoutedEvent::Wheel {
            dx: 0.0,
            dy: -1.0,
            local: Point::new(1.0, 1.0),
            mods: Default::default(),
        };
        assert_eq!(
            run(&md, &layout, wheel),
            Handled::Event(MarkdownAction::Display(TextDisplayEvent::Scrolled {
                new_offset: 1
            }))
        );
    }

    #[test]
    fn pixel_layout_gives_a_heading_row_a_taller_box_than_a_body_row() {
        let md = md();
        let layout = Primitive::layout(&md, &pixel_ctx(), Rect::new(0.0, 0.0, 400.0, 400.0));
        let rows = layout.rows.expect("a pixel-grid layout carries rows");
        // Row 0 is the `# Title` heading (scale 2.0); row 2 is `plain
        // line` (scale 1.0, body) — see `md()`'s source.
        let heading = rows
            .layout
            .visible_rows
            .iter()
            .find(|r| r.idx == 0)
            .unwrap();
        let body = rows
            .layout
            .visible_rows
            .iter()
            .find(|r| r.idx == 2)
            .unwrap();
        assert!(
            heading.bounds.height > body.bounds.height,
            "heading {} vs body {}",
            heading.bounds.height,
            body.bounds.height
        );
    }

    #[test]
    fn pixel_a_press_on_a_link_below_several_headings_hits_where_it_painted() {
        let md = Markdown::new(
            WidgetId::new("md"),
            "# H1\n\n## H2\n\n### H3\n\nsee [docs](https://example.com/docs)\n",
        );
        let layout = Primitive::layout(&md, &pixel_ctx(), Rect::new(0.0, 0.0, 400.0, 400.0));
        assert_eq!(layout.links.len(), 1);
        let link = layout.links[0].bounds;
        let press = |y: f32| RoutedEvent::Pointer {
            kind: PointerKind::Down(MouseButton::Left),
            sub: None,
            local: Point::new(link.x + 1.0, y),
            mods: Default::default(),
        };
        assert_eq!(
            run_in(&md, &layout, press(link.y), Units::Pixels),
            Handled::Event(MarkdownAction::LinkClicked(
                "https://example.com/docs".into()
            ))
        );
        assert!(!matches!(
            run_in(&md, &layout, press(0.0), Units::Pixels),
            Handled::Event(MarkdownAction::LinkClicked(_))
        ));
    }

    #[test]
    fn pixel_fenced_code_block_rows_use_the_editor_font_role_body_text_does_not() {
        let md = Markdown::new(
            WidgetId::new("md"),
            "body line\n\n```rust\nfn main() {}\n```\n",
        );
        let layout = Primitive::layout(&md, &pixel_ctx(), Rect::new(0.0, 0.0, 400.0, 400.0));
        let rows = layout.rows.expect("a pixel-grid layout carries rows");
        assert_eq!(rows.list.rows[0].font_role, FontRole::Chrome, "body line");
        assert!(
            rows.list
                .rows
                .iter()
                .skip(1)
                .any(|r| r.font_role == FontRole::Editor),
            "the fenced block's own lines must be editor-font rows"
        );
    }

    #[test]
    fn pixel_wheel_scrolls_through_the_composed_message_list() {
        let mut md = md();
        md.source = (0..40).map(|i| format!("line {i}\n\n")).collect();
        let layout = Primitive::layout(&md, &pixel_ctx(), Rect::new(0.0, 0.0, 400.0, 80.0));
        let wheel = RoutedEvent::Wheel {
            dx: 0.0,
            dy: -1.0,
            local: Point::new(1.0, 1.0),
            mods: Default::default(),
        };
        // `MessageList`'s own wheel notch is 3 rows (unlike
        // `TextDisplay`'s 1-row notch the cell-grid test above exercises
        // through `md().handle`) — this is the composed-`MessageList`
        // row-stack math, not a re-derivation of `TextDisplay`'s.
        assert_eq!(
            run_in(&md, &layout, wheel, Units::Pixels),
            Handled::Event(MarkdownAction::Display(TextDisplayEvent::Scrolled {
                new_offset: 3
            }))
        );
    }

    /// Regression test: wheeling all the way down a heading-bearing
    /// document in a viewport short enough that the final screenful
    /// (a heading plus the lines after it) is taller than the viewport
    /// must still reach the last line, painted at its full height — not
    /// clipped short or dropped outright by
    /// `row_stack::layout_row_stack` because the scroll clamp assumed
    /// every row was the same height as the base body row.
    #[test]
    fn pixel_wheel_reaches_the_last_line_past_a_trailing_heading() {
        let mut md = Markdown::new(WidgetId::new("md"), "# A\n\nb1\n\nb2\n\nb3\n\n# C\n\nend\n");
        // Base line height 16, padding 8 on every side (`pixel_ctx`'s
        // `line_height`): a 64-tall rect gives a 48-tall (3 base rows)
        // padded viewport, short enough that `# C` (32px) plus the
        // blank line and `end` after it (16px each) overflow it.
        let rect = Rect::new(0.0, 0.0, 400.0, 64.0);
        let mut state = TextDisplayState::default();

        loop {
            let layout = Primitive::layout(&md, &pixel_ctx(), rect);
            let wheel = RoutedEvent::Wheel {
                dx: 0.0,
                dy: -1.0,
                local: Point::new(1.0, 1.0),
                mods: Default::default(),
            };
            let (handled, _) = crate::compose::widget_host::with_cx(md.id, Units::Pixels, |cx| {
                md.handle(&mut state, &wheel, &layout, cx)
            });
            match handled {
                Handled::Event(MarkdownAction::Display(TextDisplayEvent::Scrolled {
                    new_offset,
                })) => md.scroll_offset = new_offset,
                _ => break,
            }
        }

        let layout = Primitive::layout(&md, &pixel_ctx(), rect);
        let rows = layout.rows.expect("a pixel-grid layout carries rows");
        let last_idx = rows.list.rows.len() - 1;
        let last = rows
            .layout
            .visible_rows
            .iter()
            .find(|r| r.idx == last_idx)
            .expect("wheeling to the end must leave the last row visible");
        assert_eq!(rows.list.rows[last_idx].text, "end");
        assert_eq!(
            last.bounds.height, 16.0,
            "the last row paints at its full, unclipped height"
        );
    }

    /// `pixel_ctx()` carries no measurer, so every char measures at its
    /// `char_width` (8.0) fallback — a long paragraph must still wrap
    /// into several rows, each within the widget's own padded width.
    #[test]
    fn pixel_layout_wraps_a_long_paragraph_into_several_rows_within_the_widgets_width() {
        let md = Markdown::new(
            WidgetId::new("md"),
            "one two three four five six seven eight nine ten eleven twelve \
             thirteen fourteen fifteen sixteen seventeen eighteen nineteen",
        );
        let rect = Rect::new(0.0, 0.0, 400.0, 400.0);
        let layout = Primitive::layout(&md, &pixel_ctx(), rect);
        let rows = layout.rows.expect("a pixel-grid layout carries rows");
        assert!(
            rows.list.rows.len() > 1,
            "a paragraph this long must wrap into multiple rows"
        );
        // Padded width: 400 - 2 * max(16 * 0.5, 4) = 384px, 48 chars at
        // the 8px fallback.
        for row in &rows.list.rows {
            assert!(
                row.text.chars().count() * 8 <= 384,
                "row {:?} overflows the widget's padded width",
                row.text
            );
            assert!(
                !row.text.starts_with(' '),
                "row {:?} must not start with a stray space",
                row.text
            );
        }
    }

    #[test]
    fn pixel_layout_narrowing_the_rect_adds_wrapped_rows() {
        let md = Markdown::new(
            WidgetId::new("md"),
            "one two three four five six seven eight nine ten eleven twelve \
             thirteen fourteen fifteen sixteen seventeen eighteen nineteen",
        );
        let wide = Primitive::layout(&md, &pixel_ctx(), Rect::new(0.0, 0.0, 400.0, 400.0));
        let narrow = Primitive::layout(&md, &pixel_ctx(), Rect::new(0.0, 0.0, 120.0, 400.0));
        let wide_rows = wide.rows.expect("a pixel-grid layout carries rows");
        let narrow_rows = narrow.rows.expect("a pixel-grid layout carries rows");
        assert!(
            narrow_rows.list.rows.len() > wide_rows.list.rows.len(),
            "narrowing the widget must add wrapped rows: wide={} narrow={}",
            wide_rows.list.rows.len(),
            narrow_rows.list.rows.len(),
        );
    }

    #[test]
    fn pixel_layout_table_rows_use_the_editor_font_role() {
        let md = Markdown::new(
            WidgetId::new("md"),
            "body line\n\n| Column | Value |\n|---|---|\n| alpha | 1 |\n",
        );
        let layout = Primitive::layout(&md, &pixel_ctx(), Rect::new(0.0, 0.0, 400.0, 400.0));
        let rows = layout.rows.expect("a pixel-grid layout carries rows");
        assert_eq!(rows.list.rows[0].font_role, FontRole::Chrome, "body line");
        // Row 1 is the blank separator line between the body paragraph
        // and the table; rows 2..=4 are the table's header, rule and
        // single body row.
        assert_eq!(rows.list.rows[1].font_role, FontRole::Chrome, "blank line");
        assert!(
            rows.list.rows[2..=4]
                .iter()
                .all(|r| r.font_role == FontRole::Editor),
            "every table row (header, rule, body) must be editor-font so its \
             character-padded columns line up on a proportional surface: {:?}",
            &rows.list.rows[2..=4],
        );
    }
}
