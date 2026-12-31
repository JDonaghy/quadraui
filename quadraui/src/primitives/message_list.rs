//! `MessageList` primitive: a scrollable list of styled lines used by
//! chat-style panels (e.g. an AI assistant sidebar).
//!
//! Each row carries its own foreground colour and a small left-indent
//! offset so role labels (`You:` / `AI:`) line up flush-left while
//! content lines indent. The panel background is supplied by the
//! caller — message bodies share one fill. Per-message bg highlighting
//! could be added later as an optional `bg_override` field; the current
//! shape mirrors what both rasterisers emit today.
//!
//! Wrapping happens at the call site (a host's adapter splits message
//! content into wrap-width chunks before pushing rows) — the primitive
//! is data-only.
//!
//! # Styled rows
//!
//! Rows produced by the chat-controller's markdown path carry a non-empty
//! `spans` vector and a `scale` factor.  Backends that support rich text
//! (GTK via Pango attributes, TUI via ratatui modifiers) use those fields;
//! backends that don't fall back to `text` + `fg`.  The invariant is:
//!
//! * `spans.is_empty()` → render exactly as before (unchanged output on
//!   every backend).
//! * `spans` non-empty → render each span in its own fg / bold / italic;
//!   apply `scale` (pixel backends size the glyphs, TUI ignores it).

use crate::event::Rect;
use crate::primitives::row_stack;
use crate::types::{Color, StyledSpan, StyledText, WidgetId};
use serde::{Deserialize, Serialize};

#[cfg(feature = "tui")]
pub(crate) mod paint_cells;

/// A single row in a [`MessageList`].
///
/// `indent` is in surface units — TUI cells or GTK pixels — so the
/// caller picks the unit appropriate for its rasteriser.
///
/// When `spans` is **empty** the row is rendered with the flat `text` +
/// `fg` path — output is byte-for-byte identical to pre-styled-row
/// behaviour, preserving existing callers.  When `spans` is non-empty
/// the rasteriser applies per-span fg/bold/italic and the per-row `scale`
/// multiplier.
///
/// `#[non_exhaustive]`: construct via [`Self::new`]/[`Self::styled`] (or
/// one of those plus a field-update struct literal), so a future field
/// here is additive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct MessageRow {
    pub text: String,
    pub fg: Color,
    /// Left-indent offset in surface units (cells / pixels).
    #[serde(default)]
    pub indent: f32,
    /// Per-span rich styling.  Empty for flat rows (the `new` path).
    /// Non-empty for styled rows produced by the markdown transcript path.
    #[serde(default)]
    pub spans: Vec<StyledSpan>,
    /// Font-scale multiplier (`1.0` = body, `2.0`/`1.5`/`1.2` for H1/H2/H3).
    /// Pixel backends paint a styled row's glyphs at this multiple of the
    /// chrome font's size and stack this row at that multiple of the
    /// list's base row height ([`MessageList::layout_scaled`]); TUI
    /// ignores it (terminal cells have no variable character size).
    #[serde(default = "MessageRow::default_scale")]
    pub scale: f32,
    /// Which font this row's text paints in on a pixel backend —
    /// [`crate::FontRole::Chrome`] (the default) for prose,
    /// [`crate::FontRole::Editor`] for a row that is fenced-code-block
    /// content. TUI has one font and ignores this, same as `scale`.
    #[serde(default)]
    pub font_role: crate::FontRole,
}

impl MessageRow {
    /// Construct a flat row. `spans` is empty and `scale` is `1.0`.
    /// Output on every backend is **identical** to the pre-styled-row
    /// behaviour — this is the safe "no change" path for existing callers.
    pub fn new(text: impl Into<String>, fg: Color, indent: f32) -> Self {
        Self {
            text: text.into(),
            fg,
            indent,
            spans: Vec::new(),
            scale: 1.0,
            font_role: crate::FontRole::Chrome,
        }
    }

    /// Construct a styled row from a [`StyledText`].
    ///
    /// `text` is set to the concatenation of all span texts (the plain-text
    /// fallback used by backends that don't read `spans`).  `fg` is the
    /// fallback foreground applied to spans whose `fg` is `None`.
    pub fn styled(styled: StyledText, fg: Color, indent: f32, scale: f32) -> Self {
        let text: String = styled.spans.iter().map(|s| s.text.as_str()).collect();
        Self {
            text,
            fg,
            indent,
            spans: styled.spans,
            scale,
            font_role: crate::FontRole::Chrome,
        }
    }

    fn default_scale() -> f32 {
        1.0
    }
}

/// Declarative description of a scrollable styled-row list.
///
/// # Examples
///
/// ```
/// use quadraui::{Color, MessageList, MessageListHit, MessageListMeasure, MessageRow, Rect, WidgetId};
///
/// let list = MessageList {
///     id: WidgetId::new("messages:chat"),
///     rows: vec![
///         MessageRow::new("You: hello", Color::rgb(200, 200, 200), 0.0),
///         MessageRow::new("AI: hi there", Color::rgb(100, 200, 255), 0.0),
///     ],
///     scroll_top: 0,
/// };
///
/// let rect = Rect::new(0.0, 0.0, 80.0, 10.0);
/// // x = 5.0 anywhere in the row is uninteresting; y = 1.0 is what
/// // puts the hit in the second row.
/// let hit = list.hit_test(rect, MessageListMeasure::new(1.0), 5.0, 1.0);
/// assert_eq!(hit, MessageListHit::Row(1));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MessageList {
    pub id: WidgetId,
    pub rows: Vec<MessageRow>,
    /// Index of the first row to draw at the top of the visible area.
    /// Backends clamp this to `rows.len() - visible_rows` so overscroll
    /// at the end pins the last message instead of leaving blank space.
    #[serde(default)]
    pub scroll_top: usize,
}

/// Backend-supplied row-height measurement for [`MessageList::hit_test`].
/// Both painters (the cell grid's and the pixel one) paint every row at
/// a uniform `line_height`, so this mirrors the one number each already
/// threads through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MessageListMeasure {
    pub line_height: f32,
}

impl MessageListMeasure {
    pub fn new(line_height: f32) -> Self {
        Self { line_height }
    }

    /// Build from the backend's own [`crate::backend::Metrics`]
    /// (`backend.measure()`), matching the other `*Measure::from_metrics`
    /// constructors.
    pub fn from_metrics(m: &crate::backend::Metrics) -> Self {
        Self::new(m.line_height)
    }
}

/// Hit-test classification for a click against a [`MessageList`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageListHit {
    /// Click landed on a row. Index into [`MessageList::rows`].
    Row(usize),
    /// Click missed every row — outside `rect`, or in the blank tail
    /// below the last painted row.
    Empty,
}

/// Resolved position of one visible row after [`MessageList::layout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibleMessageRow {
    /// Index into [`MessageList::rows`].
    pub idx: usize,
    /// This row's painted bounds within the `rect` passed to
    /// [`MessageList::layout`], clipped to the viewport (the last visible
    /// row may be shorter than a full row when it doesn't wholly fit).
    pub bounds: Rect,
}

/// Fully-resolved [`MessageList`] layout — the rows that ended up at
/// least partially visible, plus the scroll offset actually used.
///
/// A [`row_stack`]-based layout both [`MessageList::hit_test`] and the
/// shared GTK/macOS/Win painter (`native_surface_paint::paint`, below)
/// walk — each visible row's [`VisibleMessageRow::bounds`] is what that
/// painter paints into, so a row stacked at a non-uniform height via
/// [`MessageList::layout_scaled`] paints exactly where it was laid out.
/// The TUI cell painter (`paint_cells`) still walks `rows.iter()` on its
/// own one-row-per-cell-line basis, independent of this type — a cell
/// grid has no row-height question for this layout to answer.
///
/// `#[non_exhaustive]`: a backend-returned value, never constructed by
/// a consumer via struct literal (same convention as
/// [`crate::primitives::list::ListViewLayout`]), so a future field add
/// here is additive.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct MessageListLayout {
    /// Visible rows, top to bottom.
    pub visible_rows: Vec<VisibleMessageRow>,
    /// [`MessageList::scroll_top`], clamped to `[0, rows.len())` (or `0`
    /// when `rows` is empty) via the same
    /// [`crate::primitives::row_stack::layout_row_stack`] rule
    /// `ListView`/`TreeView`/`Palette` already share — a `scroll_top`
    /// past the end pins the last row rather than showing a blank
    /// viewport. No rasteriser implements this clamp yet (see this
    /// struct's own doc); [`MessageList::hit_test`] guards the
    /// overscroll case itself instead of inheriting it, so it keeps
    /// agreeing with what is actually painted.
    pub resolved_scroll_offset: usize,
    /// The rect the rows were laid out in.
    pub bounds: Rect,
    /// The uniform row height the rows were laid out at ([`MessageList::layout`]),
    /// or the base row height variable-height rows are a multiple of
    /// ([`MessageList::layout_scaled`]).
    pub line_height: f32,
    /// The largest `scroll_top` that still shows the last row whole — the
    /// clamp [`MessageList::handle`]'s wheel routing scrolls against.
    ///
    /// [`MessageList::layout`] fills this from the uniform
    /// `rows.len() - floor(bounds.height / line_height)` arithmetic, same
    /// as before this field existed. [`MessageList::layout_scaled`] walks
    /// back from the last row instead, adding each row's real
    /// `line_height * row.scale.max(1.0)` height for as long as the
    /// running total still fits the viewport, so a heading row in the
    /// final screenful (taller than `line_height`) is accounted for —
    /// the uniform arithmetic would under-count how much height the tail
    /// rows need, letting `layout_row_stack` clip or drop the last row
    /// instead of ever scrolling far enough to show it whole.
    pub max_scroll_top: usize,
}

impl MessageList {
    /// Compute the rows that fit inside `rect`, uniformly
    /// `measure.line_height` tall, starting at [`Self::scroll_top`] —
    /// built on the same [`crate::primitives::row_stack::layout_row_stack`]
    /// arithmetic `ListView::layout` / `Palette::layout` use. See
    /// [`MessageListLayout`]'s doc for how this relates (and does not yet
    /// relate) to what the rasterisers paint.
    ///
    /// Coordinate frame: **ABSOLUTE** — `rect` positions rows directly in
    /// the caller's surface space, matching [`Self::hit_test`]'s
    /// convention.
    pub fn layout(&self, rect: Rect, measure: MessageListMeasure) -> MessageListLayout {
        let stacked = row_stack::layout_row_stack(
            self.scroll_top,
            None,
            self.rows.len(),
            rect.x,
            rect.y,
            rect.y + rect.height,
            rect.width,
            |_| (measure.line_height, ()),
        );
        let viewport_rows = if measure.line_height > 0.0 {
            (rect.height / measure.line_height).floor() as usize
        } else {
            0
        };
        MessageListLayout {
            visible_rows: stacked
                .visible
                .into_iter()
                .map(|row| VisibleMessageRow {
                    idx: row.idx,
                    bounds: row.bounds,
                })
                .collect(),
            resolved_scroll_offset: stacked.resolved_scroll_offset,
            bounds: rect,
            line_height: measure.line_height,
            max_scroll_top: self.rows.len().saturating_sub(viewport_rows),
        }
    }

    /// Hit-test a click at surface-native `(x, y)` against this list,
    /// walking [`Self::layout`]'s row stack.
    ///
    /// `scroll_top` past the end of `rows` is **not** pinned to the last
    /// row here, even though [`Self::layout`] itself clamps it (see
    /// [`MessageListLayout::resolved_scroll_offset`]'s doc): every
    /// rasteriser's own unclamped `rows.iter().skip(scroll_top)` walk
    /// paints nothing in that case, so this misses outright too, keeping
    /// paint and hit-test in agreement for the one case where they'd
    /// otherwise diverge.
    ///
    /// Coordinate frame: **ABSOLUTE** — `(x, y)` is compared directly
    /// against `rect`, matching `text_input_layout`'s convention.
    pub fn hit_test(
        &self,
        rect: Rect,
        measure: MessageListMeasure,
        x: f32,
        y: f32,
    ) -> MessageListHit {
        if measure.line_height <= 0.0 {
            return MessageListHit::Empty;
        }
        if x < rect.x || x >= rect.x + rect.width || y < rect.y || y >= rect.y + rect.height {
            return MessageListHit::Empty;
        }
        if self.scroll_top >= self.rows.len() {
            return MessageListHit::Empty;
        }
        let layout = self.layout(rect, measure);
        for row in &layout.visible_rows {
            if y >= row.bounds.y && y < row.bounds.y + row.bounds.height {
                return MessageListHit::Row(row.idx);
            }
        }
        MessageListHit::Empty
    }

    /// Like [`Self::layout`], but each row's height is
    /// `base_line_height` times `row.scale` (scale clamped to at least
    /// `1.0`, so a row never shrinks below the base) instead of a
    /// uniform `base_line_height` for every row.
    ///
    /// Pixel backends use this for content whose rows carry a real
    /// [`MessageRow::scale`] — a markdown heading row gets a box tall
    /// enough for its enlarged glyphs, rather than painting them
    /// squeezed into (and centred within) a body-sized row.  A cell grid
    /// has no notion of a taller row (every terminal cell is the same
    /// size), so nothing on that backend calls this.
    ///
    /// Coordinate frame: **ABSOLUTE**, matching [`Self::layout`].
    pub fn layout_scaled(&self, rect: Rect, base_line_height: f32) -> MessageListLayout {
        let stacked = row_stack::layout_row_stack(
            self.scroll_top,
            None,
            self.rows.len(),
            rect.x,
            rect.y,
            rect.y + rect.height,
            rect.width,
            |i| (base_line_height * self.rows[i].scale.max(1.0), ()),
        );
        MessageListLayout {
            visible_rows: stacked
                .visible
                .into_iter()
                .map(|row| VisibleMessageRow {
                    idx: row.idx,
                    bounds: row.bounds,
                })
                .collect(),
            resolved_scroll_offset: stacked.resolved_scroll_offset,
            bounds: rect,
            line_height: base_line_height,
            max_scroll_top: self.max_scroll_top_scaled(rect.height, base_line_height),
        }
    }

    /// The largest `scroll_top` that still fills a `viewport_height`-tall
    /// viewport without clipping or dropping its last row, when rows
    /// stack at their real, variable heights (see [`Self::layout_scaled`]).
    ///
    /// Walks back from the last row, adding each row's real
    /// `base_line_height * row.scale.max(1.0)` height to a running total
    /// only while doing so keeps that total at or under `viewport_height`
    /// — so the returned index is the smallest tail that still fits
    /// whole. Scrolling to it never asks [`row_stack::layout_row_stack`]
    /// to paint more row-height than the viewport has room for, so it
    /// never clips or drops the last row the way summing until the
    /// viewport merely looks full (then handing that, possibly
    /// overflowing, index straight to the row stack) would: a heading
    /// row's real height can overshoot `viewport_height` well before the
    /// uniform `rows.len() - floor(viewport_height / base_line_height)`
    /// clamp [`Self::layout`] uses would expect.
    fn max_scroll_top_scaled(&self, viewport_height: f32, base_line_height: f32) -> usize {
        let mut idx = self.rows.len();
        let mut filled = 0.0;
        while idx > 0 {
            let height = base_line_height * self.rows[idx - 1].scale.max(1.0);
            if filled + height > viewport_height {
                break;
            }
            idx -= 1;
            filled += height;
        }
        idx
    }
}

// ── Widget contract ─────────────────────────────────────────────────

/// Rows one wheel notch scrolls a [`MessageList`] by.
const MESSAGE_LIST_WHEEL_ROWS_PER_NOTCH: f32 = 3.0;

/// What a [`MessageList`] reports. `scroll_top` is the app's: it writes
/// it back onto the descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum MessageListEvent {
    /// A wheel notch scrolled the list to `scroll_top`, clamped so the
    /// last row stays on screen. `at_bottom` says whether that is the
    /// furthest the list scrolls — a host that follows the tail keeps
    /// following while it is set and stops once the user scrolls up.
    Scrolled { scroll_top: usize, at_bottom: bool },
}

impl crate::interactive::WidgetAction for MessageListEvent {
    fn into_ui_event(self, id: WidgetId) -> crate::UiEvent {
        crate::UiEvent::MessageList(id, self)
    }
}

impl crate::primitive::Primitive for MessageList {
    type Layout = MessageListLayout;
    type Event = MessageListEvent;

    fn capture(&self) -> crate::frame::OwnedContent {
        crate::frame::OwnedContent::MessageList(self.clone())
    }

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// [`MessageList::layout`] at one cell per row on a cell grid, and at
    /// the backend's line height on pixels.
    fn layout(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> MessageListLayout {
        let line_height = match ctx.units() {
            crate::primitive::Units::Cells => 1.0,
            _ => ctx.editor_line_height(),
        };
        self.layout(rect, MessageListMeasure::new(line_height))
    }

    /// The transcript as selectable text: the whole rows painted into
    /// `layout.bounds`, so row `i` of the region lines up with `lines[i]`.
    /// Each row is already one display row (the caller wraps).
    fn text_region(&self, layout: &MessageListLayout) -> Option<crate::dispatch::TextRegion> {
        let whole_rows = if layout.line_height > 0.0 {
            (layout.bounds.height / layout.line_height).floor() as usize
        } else {
            0
        };
        let lines = self
            .rows
            .iter()
            .skip(layout.resolved_scroll_offset)
            .take(whole_rows)
            .map(|row| row.text.clone())
            .collect();
        Some(crate::dispatch::TextRegion {
            id: self.id,
            bounds: layout.bounds,
            lines,
        })
    }

    fn paint(
        &self,
        layout: &MessageListLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        #[cfg(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        ))]
        native_surface_paint::paint(self, surface, layout);
        #[cfg(not(any(
            feature = "gtk",
            feature = "win",
            all(feature = "macos", target_os = "macos")
        )))]
        let _ = (layout, surface);
        let _ = env;
    }

    /// The cell painter, on the theme background.
    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &MessageListLayout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        paint_cells::paint(cells, layout.bounds, self, env.theme().background);
    }
}

impl crate::interactive::Interactive for MessageList {
    type State = ();
    type Action = MessageListEvent;

    /// Not a keyboard stop: its text is selected and copied with the
    /// pointer through the host's text-region selection, and it scrolls
    /// with the wheel.
    fn focus(&self) -> crate::interactive::FocusSpec {
        crate::interactive::FocusSpec::None
    }

    /// A wheel notch scrolls three rows and reports
    /// [`MessageListEvent::Scrolled`]; everything else bubbles, so a
    /// press-and-drag reaches the host's text selection.
    fn handle(
        &self,
        _state: &mut (),
        event: &crate::interactive::RoutedEvent,
        layout: &MessageListLayout,
        _cx: &mut crate::interactive::EventCx,
    ) -> crate::Handled<MessageListEvent> {
        use crate::Handled;

        let crate::interactive::RoutedEvent::Wheel { dy, .. } = event else {
            return Handled::Ignored;
        };
        let delta =
            crate::primitives::scrollbar::wheel_row_delta(*dy, MESSAGE_LIST_WHEEL_ROWS_PER_NOTCH);
        if delta == 0 {
            return Handled::Ignored;
        }
        let max = layout.max_scroll_top;
        let scroll_top =
            crate::primitives::scrollbar::scroll_by_clamped(self.scroll_top.min(max), delta, max);
        if scroll_top == self.scroll_top {
            return Handled::Consumed;
        }
        Handled::Event(MessageListEvent::Scrolled {
            scroll_top,
            at_bottom: scroll_top == max,
        })
    }
}

// ── PaintSurface paint ──────────────────────────────────────────────
//
// `paint` below is every pixel backend's `Primitive::paint` for a
// `MessageList`, and the one paint entry point a pixel-backend
// `Markdown` layout reuses by building its own `MessageList`/
// `MessageListLayout` pair and calling straight into it — see
// `primitives::markdown`'s pixel paint path. Each visible row paints at
// its own `VisibleMessageRow::bounds` (uniform from `MessageList::layout`,
// variable from `MessageList::layout_scaled`), its `spans` one run at a
// time with a manual x-advance, falling back to flat `row.text` +
// `row.fg` when a row has no spans. Per-span bold goes through
// [`PaintSurface::surface_draw_text_run_styled`]; a surface that takes
// that verb's default drops the style rather than failing.
//
// A row whose `font_role` is [`crate::FontRole::Editor`] (a markdown
// fenced-code-block line) paints through
// [`PaintSurface::surface_draw_text_run_with_role`] instead, so it reads
// in the user's editor font regardless of the ambient role the rest of
// the widget paints in. That verb carries italic but not bold/underline
// — acceptable here because renderer-produced code-block content is
// never emphasis-parsed (see `compose::markdown::render_code_content`),
// so no code-block span is ever bold or underlined in the first place.
//
// Not carried:
//
// - **Per-span italic / underline on a `Chrome` row.** Passed through to
//   `surface_draw_text_run_styled`; a surface adapter that does not wire
//   an italic format or underline attribute drops them.
// - **Underline on a scaled row.** A styled row whose `scale` is not
//   `1.0` (a markdown heading) paints as one shaped line through
//   [`PaintSurface::surface_draw_text_line`], with every span's run at
//   `row.scale` times the role font's size, so the glyphs grow rather
//   than stretch. [`crate::paint_surface::TextRunStyle`] has no
//   underline, so an underlined span on such a row paints without it.
//   The row's own box is already `row.scale` times the base row height
//   (see [`MessageList::layout_scaled`]), so the enlarged line fills it
//   with no slack to centre into; a uniform-height layout
//   ([`MessageList::layout`]) still centres it the way a heading row
//   always has.
//
// **Zero-size guard**: a row whose own `bounds.height` is `<= 0.0` is
// skipped without touching `surface` — `MessageList::layout`/
// `layout_scaled` never produce one, but an empty `visible_rows` (e.g.
// `line_height <= 0.0`) naturally paints nothing.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
#[allow(dead_code)]
pub(crate) mod native_surface_paint {
    use super::{MessageList, MessageListLayout};
    use crate::event::{Point, Rect};
    use crate::paint_surface::{PaintSurface, TextRunStyle};

    /// Paint `list` on `surface` at the row positions `layout` already
    /// resolved — see the comment above this module for what it carries.
    pub(crate) fn paint(
        list: &MessageList,
        surface: &mut dyn PaintSurface,
        layout: &MessageListLayout,
    ) {
        for visible in &layout.visible_rows {
            if visible.bounds.height <= 0.0 {
                continue;
            }
            let Some(row) = list.rows.get(visible.idx) else {
                continue;
            };
            let row_rect = visible.bounds;
            let role = row.font_role;

            if !row.spans.is_empty() && (row.scale - 1.0).abs() > f32::EPSILON {
                // ── Scaled styled path (heading rows) ───────────────────
                let mut text = String::new();
                let mut runs = Vec::with_capacity(row.spans.len());
                for span in &row.spans {
                    let start = text.len();
                    text.push_str(&span.text);
                    let mut run = TextRunStyle::new(start..text.len(), span.fg.unwrap_or(row.fg))
                        .with_scale(row.scale);
                    run.bold = span.bold;
                    run.italic = span.italic;
                    runs.push(run);
                }
                crate::backend::paint_in_role(surface, role, &mut |surface| {
                    let (_, sh) = surface.surface_measure_text(&text);
                    let sy = row_rect.y + (row_rect.height - sh * row.scale).max(0.0) / 2.0;
                    surface.surface_draw_text_line(
                        Point::new(row_rect.x + row.indent, sy),
                        &text,
                        &runs,
                        role,
                    );
                });
            } else if !row.spans.is_empty() {
                // ── Styled path ─────────────────────────────────────────
                //
                // Measuring and drawing both run inside `paint_in_role`'s
                // editor-font twin (when `role` asks for one) rather than
                // measuring against the surface's own default (chrome)
                // font and only switching fonts for the draw call: a
                // cursor advanced by chrome-font widths while painting
                // editor-font glyphs drifts off true on a proportional
                // surface — the fault `Markdown`'s pipe tables hit before
                // this, since a table row is several spans (borders,
                // padding, cell content) stacked left to right.
                crate::backend::paint_in_role(surface, role, &mut |surface| {
                    let mut cursor_x = row_rect.x + row.indent;
                    for span in &row.spans {
                        let span_fg = span.fg.unwrap_or(row.fg);
                        let (sw, sh) = surface.surface_measure_text_styled(&span.text, span.bold);
                        let sy = row_rect.y + (row_rect.height - sh).max(0.0) / 2.0;
                        let rect = Rect::new(cursor_x, sy, sw.max(1.0), sh.max(1.0));
                        surface.surface_draw_text_run_styled(
                            rect,
                            &span.text,
                            span_fg,
                            span.bold,
                            span.italic,
                            span.underline,
                            1.0,
                        );
                        cursor_x += sw;
                    }
                });
            } else {
                // ── Flat path (unchanged from before spans were added) ───
                crate::backend::paint_in_role(surface, role, &mut |surface| {
                    let (sw, sh) = surface.surface_measure_text(&row.text);
                    let sy = row_rect.y + (row_rect.height - sh).max(0.0) / 2.0;
                    let rect = Rect::new(row_rect.x + row.indent, sy, sw.max(1.0), sh.max(1.0));
                    surface.surface_draw_text_run(rect, &row.text, row.fg);
                });
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::backend::ImagePaintResult;
        use crate::primitives::message_list::{MessageListMeasure, MessageRow};
        use crate::types::{Color, StyledSpan, WidgetId};
        use crate::{FontRole, Image};

        /// `list.layout(rect, MessageListMeasure::new(line_height))` —
        /// every test below builds the layout `paint` now reads rows'
        /// bounds from, rather than passing `rect`/`line_height` to
        /// `paint` directly.
        fn layout_of(list: &MessageList, rect: Rect, line_height: f32) -> MessageListLayout {
            list.layout(rect, MessageListMeasure::new(line_height))
        }

        /// Records every surface verb this primitive's paint uses —
        /// mirrors `primitives::command_line`'s identical test double, so
        /// this test runs on any host without Core Graphics/Direct2D.
        #[derive(Default)]
        struct RecordingSurface {
            text_runs: Vec<(Rect, String, Color)>,
            styled_runs: Vec<(Rect, String, Color, bool, bool, bool)>,
            text_lines: Vec<(String, Vec<TextRunStyle>)>,
        }

        impl PaintSurface for RecordingSurface {
            fn surface_begin_frame(&mut self, _viewport: crate::Viewport) {}
            fn surface_end_frame(&mut self) {}
            fn surface_viewport(&self) -> crate::Viewport {
                crate::Viewport::new(200.0, 100.0, 1.0)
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
            fn surface_fill_rect(&mut self, _rect: Rect, _color: Color) {}
            fn surface_fill_rounded_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {}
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
                italic: bool,
                underline: bool,
                _scale_x: f32,
            ) {
                self.styled_runs
                    .push((rect, text.to_string(), color, bold, italic, underline));
            }
            fn surface_draw_line(
                &mut self,
                _from: crate::Point,
                _to: crate::Point,
                _color: Color,
                _stroke_width: f32,
            ) {
            }
            fn surface_draw_text_line(
                &mut self,
                _origin: crate::Point,
                text: &str,
                runs: &[TextRunStyle],
                _role: crate::FontRole,
            ) {
                self.text_lines.push((text.to_string(), runs.to_vec()));
            }
            fn surface_push_clip(&mut self, _rect: Rect) {}
            fn surface_pop_clip(&mut self) {}
            fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
                ImagePaintResult::Unsupported
            }
        }

        #[test]
        fn scaled_styled_row_paints_one_shaped_line_at_its_scale() {
            let mut list = sample_list();
            list.rows = vec![MessageRow {
                text: "Title here".into(),
                fg: Color::rgb(220, 220, 220),
                indent: 0.0,
                spans: vec![
                    StyledSpan {
                        text: "Title".into(),
                        fg: Some(Color::rgb(255, 0, 0)),
                        bg: None,
                        bold: true,
                        italic: false,
                        underline: false,
                    },
                    StyledSpan::plain(" here"),
                ],
                scale: 2.0,
                font_role: FontRole::Chrome,
            }];
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint(&list, &mut surface, &layout_of(&list, rect, 40.0));
            assert!(surface.styled_runs.is_empty());
            assert!(surface.text_runs.is_empty());
            assert_eq!(surface.text_lines.len(), 1);
            let (text, runs) = &surface.text_lines[0];
            assert_eq!(text, "Title here");
            assert_eq!(runs.len(), 2);
            assert_eq!(runs[0].range, 0..5);
            assert_eq!(runs[1].range, 5..10);
            assert!(runs[0].bold);
            assert_eq!(runs[0].fg, Color::rgb(255, 0, 0));
            assert_eq!(runs[1].fg, Color::rgb(220, 220, 220));
            assert!(runs.iter().all(|r| (r.scale - 2.0).abs() < f32::EPSILON));
        }

        fn sample_list() -> MessageList {
            MessageList {
                id: WidgetId::new("ml"),
                rows: vec![
                    MessageRow::new("You:", Color::rgb(255, 220, 0), 0.0),
                    MessageRow::new("hi there", Color::rgb(220, 220, 220), 8.0),
                ],
                scroll_top: 0,
            }
        }

        #[test]
        fn flat_rows_paint_via_plain_text_run() {
            let list = sample_list();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint(&list, &mut surface, &layout_of(&list, rect, 16.0));
            assert_eq!(surface.text_runs.len(), 2);
            assert!(surface.styled_runs.is_empty());
            assert_eq!(surface.text_runs[0].1, "You:");
            assert_eq!(surface.text_runs[0].2, Color::rgb(255, 220, 0));
        }

        /// The styled row case: `paint` now reads `row.spans` uniformly
        /// on all backends, allowing per-span styling that was previously
        /// unavailable on macOS. This asserts that capability works.
        #[test]
        fn styled_rows_paint_per_span_via_styled_run() {
            let mut list = sample_list();
            list.rows = vec![MessageRow {
                text: "bold text".into(),
                fg: Color::rgb(220, 220, 220),
                indent: 0.0,
                spans: vec![
                    StyledSpan {
                        text: "bold".into(),
                        fg: Some(Color::rgb(255, 0, 0)),
                        bg: None,
                        bold: true,
                        italic: false,
                        underline: false,
                    },
                    StyledSpan::plain(" text"),
                ],
                scale: 1.0,
                font_role: FontRole::Chrome,
            }];
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint(&list, &mut surface, &layout_of(&list, rect, 16.0));
            assert!(surface.text_runs.is_empty());
            assert_eq!(surface.styled_runs.len(), 2);
            assert_eq!(surface.styled_runs[0].1, "bold");
            assert_eq!(surface.styled_runs[0].2, Color::rgb(255, 0, 0));
            assert!(surface.styled_runs[0].3, "first span should paint bold");
            // Second span falls back to the row's own fg.
            assert_eq!(surface.styled_runs[1].2, Color::rgb(220, 220, 220));
            assert!(!surface.styled_runs[1].3);
        }

        #[test]
        fn scroll_top_skips_leading_rows() {
            let mut list = sample_list();
            list.scroll_top = 1;
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint(&list, &mut surface, &layout_of(&list, rect, 16.0));
            assert_eq!(surface.text_runs.len(), 1);
            assert_eq!(surface.text_runs[0].1, "hi there");
        }

        #[test]
        fn rows_past_bottom_edge_are_not_painted() {
            let mut list = sample_list();
            for i in 0..20 {
                list.rows.push(MessageRow::new(
                    format!("row {i}"),
                    Color::rgb(200, 200, 200),
                    0.0,
                ));
            }
            let mut surface = RecordingSurface::default();
            // Only 3 rows worth of height available.
            let rect = Rect::new(0.0, 0.0, 200.0, 48.0);
            paint(&list, &mut surface, &layout_of(&list, rect, 16.0));
            assert_eq!(surface.text_runs.len(), 3);
        }

        #[test]
        fn zero_line_height_paints_nothing() {
            let list = sample_list();
            let mut surface = RecordingSurface::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            paint(&list, &mut surface, &layout_of(&list, rect, 0.0));
            assert!(surface.text_runs.is_empty());
            assert!(surface.styled_runs.is_empty());
        }

        #[test]
        fn layout_scaled_gives_a_heading_row_a_taller_box_than_a_body_row() {
            let list = MessageList {
                id: WidgetId::new("ml"),
                rows: vec![
                    MessageRow {
                        scale: 2.0,
                        ..MessageRow::new("Heading", Color::rgb(0, 0, 0), 0.0)
                    },
                    MessageRow::new("body", Color::rgb(0, 0, 0), 0.0),
                ],
                scroll_top: 0,
            };
            let layout = list.layout_scaled(Rect::new(0.0, 0.0, 200.0, 100.0), 16.0);
            assert_eq!(layout.visible_rows.len(), 2);
            assert_eq!(layout.visible_rows[0].bounds.height, 32.0);
            assert_eq!(layout.visible_rows[1].bounds.height, 16.0);
            // The second row starts right after the first's taller box,
            // not at a uniform `16.0` pitch.
            assert_eq!(layout.visible_rows[1].bounds.y, 32.0);
        }

        #[test]
        fn paint_places_a_scaled_row_at_its_own_variable_height_box() {
            let mut list = sample_list();
            list.rows[0].scale = 2.0;
            list.rows[0].spans = vec![StyledSpan::plain("You:")];
            let layout = list.layout_scaled(Rect::new(0.0, 0.0, 200.0, 100.0), 16.0);
            let mut surface = RecordingSurface::default();
            paint(&list, &mut surface, &layout);
            assert_eq!(surface.text_lines.len(), 1, "the scaled row paints once");
            assert_eq!(
                surface.text_runs.len(),
                1,
                "the unscaled second row still paints its own flat run"
            );
            // The second (unscaled, `scale == 1.0`) row paints at
            // `y == 32.0` — right after the first row's doubled-height
            // box, not at a uniform `16.0` pitch.
            assert_eq!(layout.visible_rows[1].bounds.y, 32.0);
        }

        /// Regression test: an editor-role row must *measure* through the
        /// same editor-font twin it *draws* through — not measure against
        /// the outer (chrome) surface's own metrics and only switch fonts
        /// for the draw call. A row with styled spans (several of them,
        /// mimicking a `Markdown` pipe table's border/padding/content
        /// spans) advances its cursor by each span's own measured width;
        /// measuring that width in the wrong font drifts the whole row's
        /// columns off true on a proportional surface.
        #[test]
        fn an_editor_role_row_measures_and_draws_through_the_same_editor_twin() {
            /// The editor twin: a distinctive 10px/char, so a draw rect's
            /// width proves which surface measured it.
            #[derive(Default)]
            struct EditorTwin {
                draws: Vec<(String, Rect)>,
            }
            impl PaintSurface for EditorTwin {
                fn surface_begin_frame(&mut self, _viewport: crate::Viewport) {}
                fn surface_end_frame(&mut self) {}
                fn surface_viewport(&self) -> crate::Viewport {
                    crate::Viewport::new(200.0, 100.0, 1.0)
                }
                fn surface_line_height(&self) -> f32 {
                    16.0
                }
                fn surface_char_width(&self) -> f32 {
                    10.0
                }
                fn surface_measure_text(&self, text: &str) -> (f32, f32) {
                    (text.chars().count() as f32 * 10.0, 16.0)
                }
                fn surface_measure_text_styled(&self, text: &str, _bold: bool) -> (f32, f32) {
                    self.surface_measure_text(text)
                }
                fn surface_fill_rect(&mut self, _rect: Rect, _color: Color) {}
                fn surface_fill_rounded_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {}
                fn surface_stroke_rect(&mut self, _rect: Rect, _color: Color, _stroke_width: f32) {}
                fn surface_draw_text_run(&mut self, rect: Rect, text: &str, _color: Color) {
                    self.draws.push((text.to_string(), rect));
                }
                fn surface_draw_text_run_styled(
                    &mut self,
                    rect: Rect,
                    text: &str,
                    _color: Color,
                    _bold: bool,
                    _italic: bool,
                    _underline: bool,
                    _scale_x: f32,
                ) {
                    self.draws.push((text.to_string(), rect));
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

            /// The outer (chrome) surface: an 8px/char, deliberately
            /// different from [`EditorTwin`]'s 10px/char, plus the twin
            /// itself — so any draw that leaks through the outer
            /// surface's own `surface_draw_text_run*` instead of the
            /// twin's is both visible (`chrome_draws`) and measured wrong
            /// (8px, not 10px, per char).
            #[derive(Default)]
            struct OuterSurface {
                twin: EditorTwin,
                chrome_draws: usize,
            }
            impl PaintSurface for OuterSurface {
                fn surface_begin_frame(&mut self, _viewport: crate::Viewport) {}
                fn surface_end_frame(&mut self) {}
                fn surface_viewport(&self) -> crate::Viewport {
                    crate::Viewport::new(200.0, 100.0, 1.0)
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
                fn surface_fill_rect(&mut self, _rect: Rect, _color: Color) {}
                fn surface_fill_rounded_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {}
                fn surface_stroke_rect(&mut self, _rect: Rect, _color: Color, _stroke_width: f32) {}
                fn surface_draw_text_run(&mut self, _rect: Rect, _text: &str, _color: Color) {
                    self.chrome_draws += 1;
                }
                fn surface_draw_text_run_styled(
                    &mut self,
                    _rect: Rect,
                    _text: &str,
                    _color: Color,
                    _bold: bool,
                    _italic: bool,
                    _underline: bool,
                    _scale_x: f32,
                ) {
                    self.chrome_draws += 1;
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
                fn surface_with_editor_font(
                    &mut self,
                    paint: &mut dyn FnMut(&mut dyn PaintSurface),
                ) -> bool {
                    paint(&mut self.twin);
                    true
                }
            }

            let list = MessageList {
                id: WidgetId::new("ml"),
                rows: vec![MessageRow {
                    font_role: crate::FontRole::Editor,
                    ..MessageRow::styled(
                        crate::types::StyledText {
                            spans: vec![StyledSpan::plain("ab"), StyledSpan::plain("cd")],
                        },
                        Color::rgb(0, 0, 0),
                        0.0,
                        1.0,
                    )
                }],
                scroll_top: 0,
            };
            let layout = list.layout(
                Rect::new(0.0, 0.0, 200.0, 100.0),
                MessageListMeasure::new(16.0),
            );
            let mut surface = OuterSurface::default();
            paint(&list, &mut surface, &layout);

            assert_eq!(
                surface.chrome_draws, 0,
                "an editor-role row must never paint through the outer (chrome) surface"
            );
            assert_eq!(surface.twin.draws.len(), 2, "both spans paint");
            assert_eq!(
                surface.twin.draws[0],
                ("ab".to_string(), Rect::new(0.0, 0.0, 20.0, 16.0))
            );
            // The second span's `x` is the first span's own *editor*-measured
            // width (20px = 2 chars * 10px/char) — had the cursor advanced
            // by the outer surface's chrome measurement (16px = 2 * 8px)
            // instead, this span would start 4px short of where it paints.
            assert_eq!(
                surface.twin.draws[1],
                ("cd".to_string(), Rect::new(20.0, 0.0, 20.0, 16.0))
            );
        }
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_region_lists_the_whole_rows_painted_from_the_scroll_offset() {
        let list = MessageList {
            id: WidgetId::new("ml"),
            rows: (0..6)
                .map(|i| MessageRow::new(format!("row {i}"), Color::rgb(9, 9, 9), 0.0))
                .collect(),
            scroll_top: 2,
        };
        let ctx = crate::primitive::LayoutCtx::new(10.0, 8.0, false);
        let layout =
            crate::primitive::Primitive::layout(&list, &ctx, Rect::new(0.0, 0.0, 80.0, 25.0));
        let region = crate::primitive::Primitive::text_region(&list, &layout).expect("a region");
        assert_eq!(region.id, WidgetId::new("ml"));
        assert_eq!(region.bounds, layout.bounds);
        assert_eq!(region.lines, vec!["row 2".to_string(), "row 3".to_string()]);
    }

    #[test]
    fn new_has_empty_spans_and_unit_scale() {
        let row = MessageRow::new("hello", Color::rgb(200, 200, 200), 2.0);
        assert!(
            row.spans.is_empty(),
            "MessageRow::new must produce empty spans"
        );
        assert!(
            (row.scale - 1.0).abs() < f32::EPSILON,
            "MessageRow::new must set scale to 1.0"
        );
        assert_eq!(row.text, "hello");
        assert_eq!(row.indent, 2.0);
    }

    #[test]
    fn styled_carries_spans_and_scale() {
        let spans = vec![
            StyledSpan {
                text: "bold".to_string(),
                fg: Some(Color::rgb(255, 255, 0)),
                bg: None,
                bold: true,
                italic: false,
                underline: false,
            },
            StyledSpan::plain(" text"),
        ];
        let styled = StyledText {
            spans: spans.clone(),
        };
        let row = MessageRow::styled(styled, Color::rgb(200, 200, 200), 2.0, 1.5);

        assert_eq!(row.spans, spans);
        assert!((row.scale - 1.5).abs() < f32::EPSILON);
        assert_eq!(row.text, "bold text");
        assert_eq!(row.indent, 2.0);
    }

    #[test]
    fn styled_with_empty_styled_text_produces_empty_spans_and_empty_text() {
        let row = MessageRow::styled(StyledText::default(), Color::rgb(100, 100, 100), 0.0, 1.0);
        assert!(row.spans.is_empty());
        assert_eq!(row.text, "");
    }

    #[test]
    fn new_and_equivalent_styled_plain_rows_have_same_text() {
        // A styled row built from a plain StyledText must have the same
        // text field as the corresponding flat row — ensuring callers that
        // read `row.text` on the plain path see the same value.
        let plain = StyledText::plain("same content");
        let flat = MessageRow::new("same content", Color::rgb(200, 200, 200), 2.0);
        let rich = MessageRow::styled(plain, Color::rgb(200, 200, 200), 2.0, 1.0);
        assert_eq!(flat.text, rich.text);
        assert_eq!(flat.fg, rich.fg);
        assert_eq!(flat.indent, rich.indent);
        assert_eq!(flat.scale, rich.scale);
        // The styled constructor always populates spans (even if just plain).
        assert_eq!(rich.spans.len(), 1);
        assert!(flat.spans.is_empty());
    }

    #[test]
    fn serde_round_trip_flat_row() {
        let row = MessageRow::new("flat", Color::rgb(1, 2, 3), 0.0);
        let json = serde_json::to_string(&row).unwrap();
        let decoded: MessageRow = serde_json::from_str(&json).unwrap();
        assert_eq!(row, decoded);
    }

    #[test]
    fn serde_round_trip_styled_row() {
        let styled = StyledText {
            spans: vec![StyledSpan {
                text: "hi".to_string(),
                fg: Some(Color::rgb(255, 0, 0)),
                bg: None,
                bold: true,
                italic: false,
                underline: false,
            }],
        };
        let row = MessageRow::styled(styled, Color::rgb(200, 200, 200), 2.0, 1.5);
        let json = serde_json::to_string(&row).unwrap();
        let decoded: MessageRow = serde_json::from_str(&json).unwrap();
        assert_eq!(row, decoded);
    }

    #[test]
    fn serde_legacy_json_without_spans_defaults_to_empty() {
        // Deserialise a JSON object that has no "spans" or "scale" fields —
        // this is the pre-styled-row wire format.  Both fields must default
        // gracefully so old serialised data remains loadable.
        let legacy = r#"{"text":"legacy","fg":{"r":100,"g":100,"b":100,"a":255},"indent":0.0}"#;
        let row: MessageRow = serde_json::from_str(legacy).unwrap();
        assert!(row.spans.is_empty(), "spans must default to empty");
        assert!(
            (row.scale - 1.0).abs() < f32::EPSILON,
            "scale must default to 1.0"
        );
        assert_eq!(row.text, "legacy");
    }

    fn list_with_rows(n: usize, scroll_top: usize) -> MessageList {
        MessageList {
            id: WidgetId::new("ml"),
            rows: (0..n)
                .map(|i| MessageRow::new(format!("row{i}"), Color::rgb(0, 0, 0), 0.0))
                .collect(),
            scroll_top,
        }
    }

    #[test]
    fn hit_test_returns_row_index_at_scroll_offset() {
        let list = list_with_rows(10, 2);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);
        let measure = MessageListMeasure::new(1.0);
        // Row 1 of the viewport (y in [1,2)) maps to rows[scroll_top + 1] = rows[3].
        assert_eq!(
            list.hit_test(rect, measure, 5.0, 1.5),
            MessageListHit::Row(3)
        );
    }

    #[test]
    fn hit_test_below_last_row_is_empty() {
        let list = list_with_rows(2, 0);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);
        let measure = MessageListMeasure::new(1.0);
        // Row index 3 (y in [3,4)) has no backing message row.
        assert_eq!(
            list.hit_test(rect, measure, 5.0, 3.5),
            MessageListHit::Empty
        );
    }

    #[test]
    fn hit_test_outside_rect_is_empty() {
        let list = list_with_rows(5, 0);
        let rect = Rect::new(10.0, 10.0, 40.0, 5.0);
        let measure = MessageListMeasure::new(1.0);
        assert_eq!(
            list.hit_test(rect, measure, 0.0, 0.0),
            MessageListHit::Empty
        );
    }

    #[test]
    fn hit_test_zero_line_height_is_empty() {
        let list = list_with_rows(5, 0);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);
        let measure = MessageListMeasure::new(0.0);
        assert_eq!(
            list.hit_test(rect, measure, 1.0, 1.0),
            MessageListHit::Empty
        );
    }

    #[test]
    fn layout_builds_visible_rows_from_scroll_top() {
        let list = list_with_rows(10, 2);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);
        let layout = list.layout(rect, MessageListMeasure::new(1.0));
        assert_eq!(layout.resolved_scroll_offset, 2);
        let idxs: Vec<usize> = layout.visible_rows.iter().map(|r| r.idx).collect();
        assert_eq!(idxs, vec![2, 3, 4, 5, 6]);
        assert_eq!(
            layout.visible_rows[0].bounds,
            Rect::new(0.0, 0.0, 40.0, 1.0)
        );
    }

    #[test]
    fn layout_clips_the_last_row_to_the_viewport() {
        let list = list_with_rows(3, 0);
        let rect = Rect::new(0.0, 0.0, 40.0, 2.5);
        let layout = list.layout(rect, MessageListMeasure::new(1.0));
        assert_eq!(layout.visible_rows.len(), 3);
        assert_eq!(layout.visible_rows[2].bounds.height, 0.5);
    }

    /// `scroll_top` past the end of `rows` clamps to the last reachable
    /// row via `row_stack::layout_row_stack`, matching `ListView`/
    /// `TreeView`/`Palette`'s convention for this new layout. No
    /// rasteriser paints from `layout` yet, and `hit_test` deliberately
    /// does not inherit this clamp (see
    /// `hit_test_does_not_pin_an_overscrolled_scroll_top`) — this pins
    /// `layout`'s own behaviour, not a user-visible guarantee.
    #[test]
    fn layout_clamps_an_overscrolled_scroll_top_to_the_last_row() {
        let list = list_with_rows(5, 1000);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);
        let layout = list.layout(rect, MessageListMeasure::new(1.0));
        assert_eq!(layout.resolved_scroll_offset, 4);
        let idxs: Vec<usize> = layout.visible_rows.iter().map(|r| r.idx).collect();
        assert_eq!(idxs, vec![4]);
    }

    #[test]
    fn layout_empty_rows_is_empty() {
        let list = list_with_rows(0, 0);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);
        let layout = list.layout(rect, MessageListMeasure::new(1.0));
        assert!(layout.visible_rows.is_empty());
        assert_eq!(layout.resolved_scroll_offset, 0);
    }

    /// Unlike [`layout_clamps_an_overscrolled_scroll_top_to_the_last_row`],
    /// `hit_test` does **not** inherit `layout`'s overscroll clamp: every
    /// rasteriser's own `rows.iter().skip(scroll_top)` walk paints nothing
    /// when `scroll_top` is past the end, so a click there must keep
    /// missing too.
    #[test]
    fn hit_test_does_not_pin_an_overscrolled_scroll_top() {
        let list = list_with_rows(5, 1000);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);
        let measure = MessageListMeasure::new(1.0);
        assert_eq!(
            list.hit_test(rect, measure, 5.0, 0.5),
            MessageListHit::Empty
        );
    }

    #[test]
    fn layout_sets_max_scroll_top_from_the_uniform_viewport_rows() {
        let list = list_with_rows(11, 0);
        let rect = Rect::new(0.0, 0.0, 40.0, 48.0);
        let layout = list.layout(rect, MessageListMeasure::new(16.0));
        // Unchanged from the pre-`max_scroll_top` arithmetic:
        // `rows.len() - floor(bounds.height / line_height)`.
        assert_eq!(layout.max_scroll_top, 11 - 3);
    }

    /// Regression test for a wheel that could never reach the last line
    /// when the trailing rows' real heights (variable, via
    /// [`MessageList::layout_scaled`]) summed to more than the viewport —
    /// a heading row near the end made the uniform
    /// `rows.len() - floor(viewport_height / base_line_height)` clamp let
    /// `MessageList::handle` scroll to a `scroll_top` from which
    /// `row_stack::layout_row_stack` dropped the final row outright
    /// (`y >= y_end` before it was reached).
    #[test]
    fn layout_scaled_max_scroll_top_accounts_for_a_trailing_heading_row() {
        // 11 rows, matching the shape of a Markdown document ending
        // `# C\n\nend`: row 8 is a heading (scale 2.0, so 32px tall at a
        // 16px base), rows 9 and 10 are the blank line and `end` (16px
        // each). Viewport is exactly 3 base rows (48px) tall.
        let mut list = list_with_rows(11, 0);
        list.rows[8].scale = 2.0;
        let rect = Rect::new(0.0, 0.0, 40.0, 48.0);

        // The uniform clamp would allow scrolling only to row 8 — from
        // there, the heading (32px) plus the two trailing rows (16px
        // each) is 64px, overflowing the 48px viewport.
        let uniform_max = list.rows.len() - 3;
        assert_eq!(uniform_max, 8);

        let layout = list.layout_scaled(rect, 16.0);
        // The scaled clamp stops one row later: from row 9, the blank
        // line plus `end` is 32px, which fits whole.
        assert_eq!(layout.max_scroll_top, 9);
    }

    #[test]
    fn layout_scaled_max_scroll_top_lets_the_last_row_paint_in_full() {
        let mut list = list_with_rows(11, 0);
        list.rows[8].scale = 2.0;
        let rect = Rect::new(0.0, 0.0, 40.0, 48.0);
        list.scroll_top = list.layout_scaled(rect, 16.0).max_scroll_top;

        let layout = list.layout_scaled(rect, 16.0);
        let last = layout
            .visible_rows
            .last()
            .expect("the last row is visible once scrolled to max_scroll_top");
        assert_eq!(last.idx, 10, "the last row (`end`) is reached");
        assert_eq!(
            last.bounds.height, 16.0,
            "the last row paints at its full, unclipped height"
        );
    }

    #[test]
    fn handle_wheels_all_the_way_to_a_trailing_heading_without_dropping_the_last_row() {
        use crate::interactive::{Interactive, RoutedEvent};
        use crate::primitive::Units;
        use crate::Handled;

        let mut list = list_with_rows(11, 0);
        list.rows[8].scale = 2.0;
        let rect = Rect::new(0.0, 0.0, 40.0, 48.0);
        let wheel = RoutedEvent::Wheel {
            dx: 0.0,
            dy: -1.0,
            local: crate::event::Point::new(1.0, 1.0),
            mods: Default::default(),
        };

        // Scroll wheel notches down until the list stops reporting a
        // scroll change.
        loop {
            let layout = list.layout_scaled(rect, 16.0);
            let (handled, _) = crate::compose::widget_host::with_cx(list.id, Units::Pixels, |cx| {
                list.handle(&mut (), &wheel, &layout, cx)
            });
            match handled {
                Handled::Event(MessageListEvent::Scrolled { scroll_top, .. }) => {
                    list.scroll_top = scroll_top;
                }
                _ => break,
            }
        }

        let layout = list.layout_scaled(rect, 16.0);
        let last = layout
            .visible_rows
            .last()
            .expect("wheeling to the end must leave the last row visible");
        assert_eq!(last.idx, 10);
        assert_eq!(
            last.bounds.height, 16.0,
            "the last row is never clipped or dropped once wheeled all the way down"
        );
    }
}
