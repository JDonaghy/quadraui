//! `PaintSurface` — the low-level drawing-verb trait underneath the
//! three pixel backends.
//!
//! # The problem this solves
//!
//! [`crate::Backend`] fuses two different jobs into one trait: "what to
//! paint" (71 `draw_*`/`*_layout` methods, one per primitive) and "how
//! the platform draws at all" (frame lifecycle, measurement, and a
//! handful of drawing verbs every one of those 71 methods ultimately
//! bottoms out in). Each pixel backend already has its own *private*
//! copy of that second job — GTK's `set_source` / `cr.rectangle` /
//! `gtk::painted_text::show_layout` (all crate-private), macOS's
//! per-file `fill_rect`/`color_to_cg` duplicated across ~30 rasteriser
//! modules plus [`crate::macos::text::draw_text`]/[`crate::macos::text::measure_text`],
//! and Windows's `win::text::fill_rect`/`stroke_rect`/`push_clip`/
//! `DWrite::draw_text` (also crate-private) — but nothing names it as a
//! shared shape, so nothing can be written once against it.
//!
//! `PaintSurface` is that shape: ~15 backend-primitive verbs, every one
//! `Rect`/`Point`-taking rather than a loose bag of `x`/`y`/`w`/`h`
//! scalars.
//!
//! # Why every method is `surface_`-prefixed
//!
//! [`crate::Backend`] already has methods named `begin_frame`,
//! `end_frame`, `viewport`, `line_height` and `char_width` — the exact
//! concepts this trait's frame/measurement verbs cover, on the *same*
//! concrete types ([`GtkBackend`](crate::gtk::backend::GtkBackend) etc.
//! implement both traits). Naming this trait's methods identically would
//! make every existing `backend.line_height()` call site in this crate
//! ambiguous the moment both traits are in scope together (Rust's method
//! resolution doesn't prefer one trait over another same-arity-name
//! sibling), forcing fully-qualified syntax everywhere `Backend` is used
//! today — a real behaviour-affecting change. The `surface_` prefix
//! sidesteps that entirely: no existing call site anywhere in the crate
//! needs to change for this trait to exist.
//!
//! # Why TUI stays out
//!
//! TUI paints a cell grid, not a pixel canvas — there is no sub-cell
//! `Rect`, no fractional `stroke_width`, no clip rect narrower than a
//! whole cell. Forcing [`crate::tui::backend::TuiBackend`] to implement
//! this trait would mean either lying about sub-cell precision or
//! growing every verb an extra "how do I round this to cells" branch,
//! which is exactly the kind of leaky abstraction `Backend` itself
//! already avoids by keeping TUI a first-class separate implementation.
//!
//! # Public — the unsealed paint seam
//!
//! The bulk of `Backend`'s `draw_*` methods route through
//! `primitives::<name>::native_surface_paint` helpers that take `&mut dyn
//! PaintSurface`, so this trait is the real paint seam.
//!
//! That seam is `pub`: the ~15 verbs below are this crate's
//! public paint-primitive surface, exposed off [`crate::Backend`] via
//! [`crate::Backend::paint_surface`] — mirroring how [`crate::Backend::window`]
//! exposes [`crate::WindowControl`] and [`crate::Backend::services`] exposes
//! [`crate::PlatformServices`]. A future pixel backend (macOS/Windows today;
//! any later platform) now only needs to implement this ~15-verb trait, plus
//! `Services`/`WindowHost`, to paint every primitive whose rasteriser has
//! already migrated onto it — it does not need to reimplement any of
//! `Backend`'s 71 `draw_*`/`*_layout` methods for those primitives, since
//! the shared `native_surface_paint::paint` helpers do that work once,
//! generically, against `&mut dyn PaintSurface`.
//!
//! `Backend` itself stays sealed (`sealed::Sealed`, still `pub(crate)`) —
//! only this one piece of it is unsealed.

use crate::backend::ImagePaintResult;
use crate::style_override::FontWeight;
use crate::{Color, Image, Point, Rect, Viewport};

/// A row-major coverage bitmap, `0` transparent to `255` opaque: `width`
/// by `height` bytes in `alpha`. [`PaintSurface::surface_glyph_alpha_sheet`]
/// returns one, and [`PaintSurface::surface_blit_alpha`] paints one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AlphaSheet {
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
}

impl AlphaSheet {
    /// A `width` by `height` sheet over `alpha`, which must hold
    /// `width * height` bytes.
    pub fn new(width: u32, height: u32, alpha: Vec<u8>) -> Self {
        Self {
            width,
            height,
            alpha,
        }
    }
}

/// A per-node font request for [`PaintSurface::surface_draw_text_run_font`]/
/// [`PaintSurface::surface_measure_text_font`]: the `font_family`/
/// `font_size`/`font_weight` tokens a [`crate::style_override::StyleOverride`]
/// decoded for one node, carried to the rasteriser as a single value
/// rather than three loose arguments. Every field `None` (the default)
/// means "this token wasn't overridden — paint at whatever this surface
/// would already use" for that one token, independently of the other two.
///
/// Build one from a resolved override with
/// [`crate::style_override::StyleOverride::text_font`].
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct TextFont {
    /// Font family name (e.g. `"Fira Code"`), or `None` for this
    /// surface's own default face.
    pub family: Option<String>,
    /// Point size in surface-native pixels, or `None` for the role
    /// font's own default size.
    pub size: Option<f32>,
    /// Weight, or `None` for the role font's own default weight.
    pub weight: Option<FontWeight>,
}

impl TextFont {
    /// `true` when [`Self::weight`] is [`FontWeight::Bold`] — the one
    /// distinction every `PaintSurface` default this struct feeds can
    /// honour without a real point-size/family-aware font API.
    pub fn is_bold(&self) -> bool {
        matches!(self.weight, Some(FontWeight::Bold))
    }
}

/// One styled byte range of a line of text, for
/// [`PaintSurface::surface_draw_text_line`].
///
/// `range` is a byte range into the line's text; an end past the text or
/// off a char boundary snaps back to the nearest boundary.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TextRunStyle {
    pub range: std::ops::Range<usize>,
    pub fg: Color,
    pub bold: bool,
    pub italic: bool,
    /// Multiplier on the role font's size for this run (1.0 = the role
    /// font as-is). The line box grows to fit the tallest run, and every
    /// run shares one baseline.
    pub scale: f32,
}

impl TextRunStyle {
    /// `range` painted in `fg`, regular weight, upright and unscaled.
    pub fn new(range: std::ops::Range<usize>, fg: Color) -> Self {
        Self {
            range,
            fg,
            bold: false,
            italic: false,
            scale: 1.0,
        }
    }

    /// This run at `scale` times the role font's size. A non-finite or
    /// non-positive `scale` paints at 1.0.
    #[must_use]
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self
    }

    /// Whether this run paints at a size other than the role font's.
    pub fn is_scaled(&self) -> bool {
        (self.scale - 1.0).abs() > f32::EPSILON
    }

    /// This run in bold when `bold` is true.
    #[must_use]
    pub fn with_bold(mut self, bold: bool) -> Self {
        self.bold = bold;
        self
    }

    /// This run in italic when `italic` is true.
    #[must_use]
    pub fn with_italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }

    /// [`Self::range`] snapped onto `text`'s char boundaries, or `None`
    /// when it covers no bytes.
    pub(crate) fn byte_range_in(&self, text: &str) -> Option<std::ops::Range<usize>> {
        let start = crate::text_util::snap_to_char_boundary(text, self.range.start);
        let end = crate::text_util::snap_to_char_boundary(text, self.range.end);
        (start < end).then_some(start..end)
    }
}

/// The byte index in `text` of the cluster boundary whose advance
/// `x_at` reports nearest to `x`. A boundary in front of a zero-width
/// char (a combining mark) is skipped, so the result never splits a base
/// character from its marks.
pub(crate) fn nearest_text_boundary(
    text: &str,
    x: f32,
    x_at: &mut dyn FnMut(usize) -> f32,
) -> usize {
    let mut best = (0usize, (x_at(0) - x).abs());
    for (i, ch) in text.char_indices().skip(1) {
        if crate::text_util::char_cell_width(ch) == 0 {
            continue;
        }
        let d = (x_at(i) - x).abs();
        if d < best.1 {
            best = (i, d);
        }
    }
    let d = (x_at(text.len()) - x).abs();
    if !text.is_empty() && d < best.1 {
        best = (text.len(), d);
    }
    best.0
}

/// Walk `text[..byte_idx]` segment by segment in range order, handing
/// `visit` each segment's byte range with its run, or `None` for bytes no
/// run covers. Bytes a later run shares with an earlier one belong to the
/// earlier run.
pub(crate) fn styled_segments<'r>(
    text: &str,
    runs: &'r [TextRunStyle],
    byte_idx: usize,
    visit: &mut dyn FnMut(std::ops::Range<usize>, Option<&'r TextRunStyle>),
) {
    let end = crate::text_util::snap_to_char_boundary(text, byte_idx);
    let prefix = &text[..end];
    let mut ordered: Vec<&TextRunStyle> = runs.iter().collect();
    ordered.sort_by_key(|r| r.range.start);
    let mut cursor = 0usize;
    for run in ordered {
        let Some(range) = run.byte_range_in(prefix) else {
            continue;
        };
        if range.end <= cursor {
            continue;
        }
        let start = range.start.max(cursor);
        if start > cursor {
            visit(cursor..start, None);
        }
        visit(start..range.end, Some(run));
        cursor = range.end;
    }
    if cursor < prefix.len() {
        visit(cursor..prefix.len(), None);
    }
}

/// Advance of `text[..byte_idx]` laid out segment by segment: each
/// [`styled_segments`] segment measured by `measure` with its run.
pub(crate) fn styled_prefix_x(
    text: &str,
    runs: &[TextRunStyle],
    byte_idx: usize,
    measure: &mut dyn FnMut(&str, Option<&TextRunStyle>) -> f32,
) -> f32 {
    let mut x = 0.0;
    styled_segments(text, runs, byte_idx, &mut |range, run| {
        x += measure(&text[range], run);
    });
    x
}

/// [`styled_prefix_x`] on a monospace grid of `char_width`-wide cells:
/// each byte range's display width in cells, times its run's scale.
pub(crate) fn monospace_text_x(
    text: &str,
    runs: &[TextRunStyle],
    byte_idx: usize,
    char_width: f32,
) -> f32 {
    styled_prefix_x(text, runs, byte_idx, &mut |seg, run| {
        crate::text_util::display_width(seg) as f32 * char_width * run.map_or(1.0, |r| r.scale)
    })
}

/// A single segment of the open or closed polyline [`PaintSurface::surface_draw_path`]
/// strokes.
///
/// Deliberately straight-segments-only — no `ArcTo`/`CurveTo` variant
/// yet. None of the overlay primitives this verb is wired up for
/// (`Palette`'s chevron, `Dialog`'s callout pointer) need a curve; a
/// future caller that does gets its own variant added the same
/// additive way every other [`PaintSurface`] verb grew bold/scale_x/role
/// parameters over time, not by generalizing this enum speculatively
/// ahead of a real caller.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum PathVerb {
    /// Start a new subpath at `Point`, with no segment drawn to it.
    MoveTo(Point),
    /// Draw a straight segment from the current point to `Point`.
    LineTo(Point),
    /// Draw a straight segment from the current point back to the most
    /// recent [`PathVerb::MoveTo`] point. A no-op if no `MoveTo` has
    /// been seen yet.
    Close,
}

/// Widest spread of [`PaintSurface::surface_draw_shadow`]'s outermost
/// layer, per elevation step.
const SHADOW_SPREAD_PER_ELEVATION: f32 = 1.5;

/// Downward offset of [`PaintSurface::surface_draw_shadow`]'s outermost
/// layer, per elevation step.
const SHADOW_OFFSET_PER_ELEVATION: f32 = 2.0;

/// How far beyond its `rect` [`PaintSurface::surface_draw_shadow`] paints
/// at `elevation`, on the side it reaches furthest (below the rect: the
/// outermost layer's spread plus its downward offset). A primitive that
/// paints a shadow reports this through
/// [`crate::primitive::Primitive::paint_bleed`].
pub(crate) fn shadow_extent(elevation: u8) -> f32 {
    f32::from(elevation.min(3)) * (SHADOW_SPREAD_PER_ELEVATION + SHADOW_OFFSET_PER_ELEVATION)
}

/// The ~15 drawing verbs shared by every pixel backend, extracted from
/// helpers each of [`crate::gtk::backend::GtkBackend`],
/// [`crate::macos::backend::MacBackend`] and
/// [`crate::win::backend::WinBackend`] already had privately. See the
/// module doc for scope, naming, and why TUI does not implement this.
///
/// This is the public backend-paint seam (see the module doc's *Public*
/// section). A caller outside this crate can write a function generic over
/// `&mut dyn PaintSurface` the same way every `primitives::*::native_surface_paint`
/// helper in this crate already does.
pub trait PaintSurface {
    // ─── Frame + viewport ──────────────────────────────────────────────
    /// Begin a frame at `viewport`. Phase 1 implementations simply
    /// forward to [`crate::Backend::begin_frame`] — this verb exists so
    /// a future call site that only holds `&mut dyn PaintSurface` (a
    /// primitive rasteriser that has been migrated off direct cairo/
    /// CoreGraphics/Direct2D access) doesn't need `Backend` in scope too.
    fn surface_begin_frame(&mut self, viewport: Viewport);

    /// Flush the current frame. See [`Self::surface_begin_frame`]'s doc
    /// for why this forwards to [`crate::Backend::end_frame`] rather
    /// than duplicating its logic.
    fn surface_end_frame(&mut self);

    /// Current viewport, scale included ([`Viewport::scale`] carries the
    /// DPI ratio already — see that type's docs — so this single verb
    /// covers "viewport/scale" as one call, not two).
    fn surface_viewport(&self) -> Viewport;

    // ─── Measurement ───────────────────────────────────────────────────
    /// Height of one standard text row in surface-native units. Mirrors
    /// [`crate::Backend::line_height`].
    fn surface_line_height(&self) -> f32;

    /// Approximate monospace character width in surface-native units.
    /// Mirrors [`crate::Backend::char_width`].
    fn surface_char_width(&self) -> f32;

    /// `(width, height)` of `text` laid out against this surface's
    /// current font, in surface-native units.
    fn surface_measure_text(&self, text: &str) -> (f32, f32);

    /// [`Self::surface_measure_text`] with an optional bold weight.
    ///
    /// Defaults to ignoring `bold` and forwarding to
    /// [`Self::surface_measure_text`] — correct only for a surface that
    /// can't tell bold and regular text apart. No implementor actually
    /// wants the full default, mirroring [`Self::surface_draw_text_run_styled`]'s
    /// per-backend split: [`crate::gtk::backend::GtkBackend`] overrides
    /// with a Pango bold `AttrList` weight; [`crate::win::backend::WinBackend`]
    /// overrides via `DWrite::measure_text_styled`;
    /// [`crate::macos::backend::MacBackend`] takes the default as-is —
    /// this backend does not distinguish bold weight in measurement.
    fn surface_measure_text_styled(&self, text: &str, bold: bool) -> (f32, f32) {
        let _ = bold;
        self.surface_measure_text(text)
    }

    /// [`Self::surface_measure_text_styled`] with a full [`TextFont`]
    /// request (`family`/`size`/`weight`) in place of a single `bold`
    /// flag — the measurement half of
    /// [`Self::surface_draw_text_run_font`].
    ///
    /// Defaults to reading only [`TextFont::is_bold`] and forwarding to
    /// [`Self::surface_measure_text_styled`], ignoring `font.family`/
    /// `font.size` entirely — additive and behaviour-preserving for every
    /// existing implementor, the same way [`Self::surface_measure_text_styled`]
    /// itself defaults onto [`Self::surface_measure_text`]. A pixel
    /// backend that wants real point-size/family measurement overrides
    /// this directly; see [`Self::surface_draw_text_run_font`]'s own doc
    /// for the TUI story (size/family ignored there too, by construction
    /// — `CellSurface` has no font API for this default to even reach).
    fn surface_measure_text_font(&self, text: &str, font: &TextFont) -> (f32, f32) {
        let _ = (font.family.as_deref(), font.size);
        self.surface_measure_text_styled(text, font.is_bold())
    }

    // ─── Fills + strokes ────────────────────────────────────────────────
    /// Fill `rect` with a solid `color`.
    fn surface_fill_rect(&mut self, rect: Rect, color: Color);

    /// Fill `rect` with `color`, corners rounded to `radius` — the shape
    /// every chrome background/border rasteriser not yet ported onto
    /// `PaintSurface` needs (dialogs, context menus, buttons, the
    /// bordered `ListView`/command-center panels — see
    /// `crate::gtk::rounded_rect_path`'s call sites for the current,
    /// per-backend-private equivalents) and the reason none of them
    /// could move onto this trait before now.
    ///
    /// `radius` is clamped to half of `rect`'s shorter side (and floored
    /// at `0.0`) by every implementation — a radius larger than that
    /// would overlap the opposite corner's arc, which every one of the
    /// three native 2D APIs this trait sits on (Cairo, CoreGraphics,
    /// Direct2D) either refuses outright or renders as an unintended
    /// lens shape rather than a rounded rectangle, and a negative radius
    /// has no rounding to give. Clamping instead of asserting keeps a
    /// caller that wants "as round as this box allows" (radius >= half
    /// the shorter side, e.g. a pill-shaped badge) a one-line call
    /// instead of its own `min()` — mirrors `radius.min(rect.width /
    /// 2.0).min(rect.height / 2.0).max(0.0)`, computed once per
    /// implementation rather than once per call site.
    ///
    /// No default: unlike the style/measurement verbs above, there is no
    /// backend-agnostic way to approximate a rounded corner out of the
    /// other verbs on this trait (`surface_fill_rect` is axis-aligned
    /// only, and there is no arc/path verb to build one from) — every
    /// implementor draws a real rounded rect, honouring `color.a` the
    /// same way [`Self::surface_fill_rect`] already does on every
    /// backend.
    fn surface_fill_rounded_rect(&mut self, rect: Rect, radius: f32, color: Color);

    /// [`Self::surface_fill_rect`] with `color`'s own alpha channel
    /// overridden by `alpha` (`0.0`..=`1.0`, clamped) — the explicit,
    /// discoverable "fill translucently" entry point.
    ///
    /// Provided as a default rather than requiring an override: every
    /// [`Self::surface_fill_rect`] implementation on every one of the
    /// three pixel backends already honours `color.a` with a real,
    /// native alpha blend against whatever is already on the target
    /// (Cairo's `set_source_rgba`, CoreGraphics' `CGContextSetRGBFillColor`,
    /// Direct2D's `CreateSolidColorBrush`), so there is no
    /// backend-specific behaviour left to add here beyond overriding
    /// `color`'s own alpha with `alpha`. A caller that already has an
    /// alpha-carrying `Color` can call [`Self::surface_fill_rect`]
    /// directly; this exists for the (more common) case of an opaque
    /// theme colour that needs a one-off translucency at a single call
    /// site, without constructing a throwaway [`Color::with_alpha`]'d
    /// copy first.
    ///
    /// **One documented exception:** [`crate::gtk::surface::CairoSurface`]
    /// constructed with `translucent_fill: false` (`form`, `sidebar_panel`,
    /// `split`, `split_tree`'s adapters) calls Cairo's opaque-only
    /// `set_source` from *its* [`Self::surface_fill_rect`] override, so
    /// routing this default through one of those four adapters silently
    /// paints fully opaque instead of blending, with no panic. No call
    /// site does that today (those four adapters never call
    /// `surface_fill_rect_alpha`), but a future one that does must either
    /// pre-blend the colour itself or use a `translucent_fill: true`
    /// adapter instead.
    fn surface_fill_rect_alpha(&mut self, rect: Rect, color: Color, alpha: f32) {
        self.surface_fill_rect(rect, color.with_alpha(alpha as f64));
    }

    /// Stroke the outline of `rect` in `color` at `stroke_width`. Every
    /// backend's underlying primitive insets the stroke so it lands
    /// fully inside `rect` rather than straddling its boundary — see the
    /// crate-private `win::text::stroke_rect`'s doc comment for the
    /// geometry this convention exists to keep crisp.
    fn surface_stroke_rect(&mut self, rect: Rect, color: Color, stroke_width: f32);

    /// [`Self::surface_stroke_rect`]'s rounded-corner twin — the border
    /// every overlay styled with
    /// [`crate::Style::corner_radius`] strokes its box outline with,
    /// mirroring how [`Self::surface_fill_rounded_rect`] is
    /// [`Self::surface_fill_rect`]'s rounded-corner twin.
    ///
    /// `radius` is clamped the same way, and for the same reason, as
    /// [`Self::surface_fill_rounded_rect`]'s own doc describes. The
    /// stroke itself lands fully inside `rect`, matching
    /// [`Self::surface_stroke_rect`]'s own inset convention.
    ///
    /// Default: falls back to [`Self::surface_stroke_rect`], ignoring
    /// `radius` — the same square border a surface without rounded-stroke
    /// support (e.g. the TUI cell grid) already paints. Having a default
    /// keeps this an additive change for out-of-crate implementors of
    /// this trait. Every in-crate pixel backend overrides it to stroke a
    /// real rounded-rect path.
    fn surface_stroke_rounded_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        color: Color,
        stroke_width: f32,
    ) {
        let _ = radius;
        self.surface_stroke_rect(rect, color, stroke_width);
    }

    /// Paint `text` at `rect`'s top-left corner in `color`, using this
    /// surface's current font.
    ///
    /// "This surface's current font" is an implementor's choice, not a
    /// fixed rule, for every primitive-generic adapter that paints more
    /// than one kind of primitive through the same `&mut dyn
    /// PaintSurface` (every pixel backend implementing this trait
    /// directly on itself, rather than on a role-dedicated wrapper): the
    /// convention such an adapter should follow is to default to
    /// [`crate::FontRole::Chrome`], since most primitives reaching this
    /// method are chrome, and give the few genuinely editor-class callers
    /// (see `crate::font_role::EditorClassPrimitive`) their own
    /// role-dedicated adapter instead, mirroring
    /// [`crate::macos::backend::MacBackend`]'s `ChromeSurface`/
    /// `EditorSurface` pair — see `crate::font_role`'s module doc for the
    /// fuller account of why a primitive-generic adapter defaulting to
    /// the *editor* font instead is the wrong shape.
    /// [`Self::surface_draw_text_run_with_role`] is for the rarer case of
    /// a single call site needing to choose per-call rather than
    /// per-adapter.
    fn surface_draw_text_run(&mut self, rect: Rect, text: &str, color: Color);

    /// [`Self::surface_draw_text_run`] with optional bold/italic/underline
    /// styling and horizontal scale.
    ///
    /// `scale_x` of `1.0` means "natural width, no scaling".
    ///
    /// Defaults to dropping `bold`/`italic`/`underline`/`scale_x`
    /// entirely and forwarding to [`Self::surface_draw_text_run`] —
    /// correct only for a surface that can style *and* scale text no
    /// better than that. No implementor actually wants the full default:
    /// [`crate::gtk::backend::GtkBackend`] overrides for all three style
    /// flags (Pango `AttrList`) plus `scale_x` (`cr.scale`);
    /// [`crate::win::backend::WinBackend`] overrides for `bold` only
    /// (`DWrite::draw_text_styled`) plus `scale_x`
    /// (`with_horizontal_scale`), silently dropping `italic`/`underline`;
    /// [`crate::macos::backend::MacBackend`] overrides for `scale_x`
    /// only (`draw_text_scaled_x`), dropping every style flag.
    #[allow(clippy::too_many_arguments)]
    fn surface_draw_text_run_styled(
        &mut self,
        rect: Rect,
        text: &str,
        color: Color,
        bold: bool,
        italic: bool,
        underline: bool,
        scale_x: f32,
    ) {
        let _ = (bold, italic, underline, scale_x);
        self.surface_draw_text_run(rect, text, color);
    }

    /// [`Self::surface_draw_text_run_styled`] with a full [`TextFont`]
    /// request (`family`/`size`/`weight`) in place of a single `bold`
    /// flag — the verb a node's own
    /// [`crate::style_override::StyleOverride::font_family`]/
    /// [`crate::style_override::StyleOverride::font_size`]/
    /// [`crate::style_override::StyleOverride::font_weight`] paints
    /// through once a widget resolves them (see
    /// [`crate::style_override::StyleOverride::text_font`] and
    /// [`crate::PaintEnv::style_override`]).
    ///
    /// Defaults to reading only [`TextFont::is_bold`] and forwarding to
    /// [`Self::surface_draw_text_run_styled`] with `scale_x` at `1.0`,
    /// ignoring `font.family`/`font.size` entirely — additive and
    /// behaviour-preserving for every existing implementor, the same way
    /// [`Self::surface_draw_text_run_styled`] itself defaults onto
    /// [`Self::surface_draw_text_run`]. No in-tree pixel backend
    /// overrides this yet (GTK/macOS/Win each gain a real point-size/
    /// family-aware override in their own follow-up issue); every one of
    /// them keeps painting through this default, at its role font's
    /// regular size, until then.
    ///
    /// **TUI never reaches this at all.** [`crate::tui::backend::TuiBackend`]
    /// implements neither this trait nor `CellSurface`'s equivalent — a
    /// terminal cell grid has exactly one font at one size, so
    /// `font.size`/`font.family` have nothing to act on there. TUI's own
    /// story for a style override's font tokens is `font_weight: bold`
    /// painting bold cells (via `CellStyle::bold`, the same flag a
    /// `StyledSpan`'s own `bold` already paints) and `font_size`/
    /// `font_family` being silently ignored — see each cell-painting
    /// primitive's own call site for where that flag is set.
    #[allow(clippy::too_many_arguments)]
    fn surface_draw_text_run_font(
        &mut self,
        rect: Rect,
        text: &str,
        color: Color,
        font: &TextFont,
        italic: bool,
        underline: bool,
    ) {
        let _ = (font.family.as_deref(), font.size);
        self.surface_draw_text_run_styled(
            rect,
            text,
            color,
            font.is_bold(),
            italic,
            underline,
            1.0,
        );
    }

    /// [`Self::surface_draw_text_run_styled`] with an explicit
    /// [`crate::FontRole`] instead of "this surface's current font".
    ///
    /// Defaults to ignoring `role` and forwarding to
    /// [`Self::surface_draw_text_run_styled`] with `bold`/`underline`
    /// left off and `scale_x` at `1.0` — correct only for a surface that
    /// has exactly one font to offer regardless of which role is asked
    /// for (every primitive-generic adapter: [`crate::gtk::surface::CairoSurface`],
    /// [`crate::macos::surface::CgSurface`], [`crate::win::surface::D2dSurface`]
    /// are each constructed against one specific, caller-chosen font).
    /// [`crate::gtk::backend::GtkBackend`],
    /// [`crate::macos::backend::MacBackend`] and
    /// [`crate::win::backend::WinBackend`] all override this for real —
    /// see each backend's own impl for how it resolves `role` against
    /// its live chrome/editor font state.
    fn surface_draw_text_run_with_role(
        &mut self,
        rect: Rect,
        text: &str,
        color: Color,
        role: crate::FontRole,
        italic: bool,
    ) {
        let _ = role;
        self.surface_draw_text_run_styled(rect, text, color, false, italic, false, 1.0)
    }

    /// Run `paint` against this surface's editor-font twin — the same
    /// target, with every text verb painting in [`crate::FontRole::Editor`]
    /// and [`Self::surface_line_height`]/[`Self::surface_char_width`]
    /// reporting the editor metrics — and return `true`. An editor-class
    /// primitive (`crate::font_role::EditorClassPrimitive`) paints its
    /// text through it.
    ///
    /// Defaults to returning `false` without calling `paint`: a surface
    /// with a single font has no twin, and the caller paints through the
    /// surface itself. Every pixel backend's own impl overrides this with
    /// its `EditorSurface` adapter.
    fn surface_with_editor_font(&mut self, paint: &mut dyn FnMut(&mut dyn PaintSurface)) -> bool {
        let _ = paint;
        false
    }

    /// Run `paint` against this surface's icon-font twin — the same
    /// target, with every text verb measuring and painting in the icon
    /// glyph font at `size_px` device-independent pixels — and return
    /// `true`. A rail of icon buttons (an activity bar) paints its glyphs
    /// through it, so the icon size stays independent of the chrome
    /// font's size.
    ///
    /// Defaults to returning `false` without calling `paint`: a surface
    /// with a single font has no twin, and the caller paints through the
    /// surface itself. Every pixel backend's own impl overrides this.
    fn surface_with_icon_font(
        &mut self,
        size_px: f32,
        paint: &mut dyn FnMut(&mut dyn PaintSurface),
    ) -> bool {
        let _ = (size_px, paint);
        false
    }

    /// Paint `text` (conventionally one glyph from an icon font's
    /// Private-Use-Area range, e.g. a Nerd Font codepoint) at `rect`'s
    /// top-left corner in `color`, resolving through this surface's
    /// icon-glyph fallback family — [`crate::Backend::set_nerd_font_fallback`]
    /// — rather than whatever font
    /// [`Self::surface_draw_text_run`] would otherwise use alone.
    ///
    /// Defaults to forwarding straight to [`Self::surface_draw_text_run`]
    /// — correct exactly when the surface's current font already
    /// resolves the fallback family itself, which is true for every
    /// primitive-generic adapter (see [`Self::surface_draw_text_run_with_role`]'s
    /// doc: each is constructed against a caller-chosen font, and it is
    /// that constructor's responsibility to have already applied a
    /// fallback-aware description if the primitive paints icon glyphs)
    /// and, on two of the three real backends, already true of their
    /// live font state too:
    /// [`crate::macos::backend::MacBackend::set_current_font`]/`set_chrome_font`
    /// re-apply [`crate::macos::backend::MacBackend::set_nerd_font_fallback`]'s
    /// cascade to `current_font`/`chrome_font` themselves, and Win-GUI's
    /// `DWrite::new` bakes the equivalent `IDWriteFontFallback` into
    /// every `IDWriteTextFormat` it builds — so [`crate::macos::backend::MacBackend`]
    /// and [`crate::win::backend::WinBackend`] both override this
    /// verb only to document that the default already does the right
    /// thing for them, not to change its behaviour.
    /// [`crate::gtk::backend::GtkBackend`] is the one real exception: its
    /// per-frame editor `pango::Layout` (built fresh every frame from
    /// `editor_font_pango_string`, see `gtk/run.rs::render_frame`) never
    /// gets [`crate::gtk::with_nerd_font_fallback`] applied — only
    /// individual chrome call sites wrap their *own* one-off
    /// `FontDescription` with it today — so `GtkBackend` overrides this
    /// verb for real, temporarily swapping in a fallback-wrapped
    /// description for the one glyph being painted.
    fn surface_draw_icon_glyph(&mut self, rect: Rect, text: &str, color: Color) {
        self.surface_draw_text_run(rect, text, color)
    }

    /// Stroke a line segment from `from` to `to` in `color` at
    /// `stroke_width`.
    fn surface_draw_line(&mut self, from: Point, to: Point, color: Color, stroke_width: f32);

    // ─── Shaped text lines ─────────────────────────────────────────────
    /// Shape and draw `text` as one line at `origin` (the top-left of
    /// the line box; the baseline sits the tallest run's ascent below
    /// it), in `role`'s font. Each [`TextRunStyle`] styles its byte
    /// range; bytes no run covers are left unpainted, so a caller covers
    /// the gaps with runs in its default colour.
    ///
    /// Defaults to one [`Self::surface_draw_text_run_styled`] per run,
    /// placed at [`Self::surface_text_x_at_index`], with a scaled run
    /// stretched horizontally by its scale — correct for a surface with
    /// one monospace font. Every pixel backend overrides it with its
    /// platform shaper, which sizes a scaled run's glyphs in full.
    fn surface_draw_text_line(
        &mut self,
        origin: Point,
        text: &str,
        runs: &[TextRunStyle],
        role: crate::FontRole,
    ) {
        for run in runs {
            let Some(range) = run.byte_range_in(text) else {
                continue;
            };
            let x = self.surface_text_x_at_index(text, runs, role, range.start);
            let slice = &text[range];
            let (w, h) = self.surface_measure_text(slice);
            self.surface_draw_text_run_styled(
                Rect::new(origin.x + x, origin.y, w * run.scale, h),
                slice,
                run.fg,
                run.bold,
                run.italic,
                false,
                run.scale,
            );
        }
    }

    /// Advance width of `text[..byte_idx]` shaped in `role` with `runs`
    /// applied (weight, slant and [`TextRunStyle::scale`] all change a
    /// glyph's advance); `byte_idx` snaps back onto a char boundary.
    ///
    /// Defaults to monospace arithmetic: each byte range's display width
    /// in cells times [`Self::surface_char_width`], times the covering
    /// run's scale.
    fn surface_text_x_at_index(
        &mut self,
        text: &str,
        runs: &[TextRunStyle],
        role: crate::FontRole,
        byte_idx: usize,
    ) -> f32 {
        let _ = role;
        monospace_text_x(text, runs, byte_idx, self.surface_char_width())
    }

    /// Byte index of the grapheme boundary nearest to `x` in `text`
    /// shaped in `role` with `runs` applied, where `x` is measured from
    /// the start of the line.
    ///
    /// Defaults to searching the boundaries
    /// [`Self::surface_text_x_at_index`] reports.
    fn surface_text_index_at_x(
        &mut self,
        text: &str,
        runs: &[TextRunStyle],
        role: crate::FontRole,
        x: f32,
    ) -> usize {
        nearest_text_boundary(text, x, &mut |i| {
            self.surface_text_x_at_index(text, runs, role, i)
        })
    }

    // ─── Alpha bitmaps ─────────────────────────────────────────────────
    /// Paint the `width` by `height` coverage bitmap `alpha` stretched over
    /// `dest`, tinted `color`: each byte is the opacity of `color` over
    /// its share of `dest`.
    ///
    /// Defaults to one [`Self::surface_fill_rect_alpha`] per horizontal
    /// run of equal, non-zero coverage. The GTK and macOS surfaces
    /// override it with a native mask blit.
    fn surface_blit_alpha(
        &mut self,
        dest: Rect,
        alpha: &[u8],
        width: u32,
        height: u32,
        color: Color,
    ) {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || alpha.len() < w * h {
            return;
        }
        let px_w = dest.width / width as f32;
        let px_h = dest.height / height as f32;
        for row in 0..h {
            let line = &alpha[row * w..(row + 1) * w];
            let mut col = 0;
            while col < w {
                let a = line[col];
                let start = col;
                while col < w && line[col] == a {
                    col += 1;
                }
                if a == 0 {
                    continue;
                }
                self.surface_fill_rect_alpha(
                    Rect::new(
                        dest.x + start as f32 * px_w,
                        dest.y + row as f32 * px_h,
                        (col - start) as f32 * px_w,
                        px_h,
                    ),
                    color,
                    f32::from(a) / 255.0,
                );
            }
        }
    }

    /// Shape each char of `chars` once, bold, in `role`'s font family, into
    /// its own `cell`-sized slot of one sheet laid left to right, and
    /// return the sheet's coverage: `cell.width * chars.chars().count()`
    /// wide and `cell.height` tall. A glyph is sized to fit the cell
    /// height, not at the role's own point size.
    ///
    /// Defaults to `None`: the surface cannot rasterise text offscreen,
    /// and a caller falls back to painting without glyph shapes. The GTK
    /// and macOS surfaces implement it.
    fn surface_glyph_alpha_sheet(
        &mut self,
        chars: &str,
        role: crate::FontRole,
        cell: crate::primitive::Size,
    ) -> Option<AlphaSheet> {
        let _ = (chars, role, cell);
        None
    }

    // ─── Shadow + path ─────────────────────────────────────────────────
    /// Record `rect` as a floating overlay (a tooltip or toast box)
    /// painted into this frame, so chrome drawn later in the same frame
    /// can keep clear of it.
    ///
    /// Default: a no-op. A terminal has no sub-cell chrome to collide
    /// with, so TUI never needs it; `GtkBackend`/`MacBackend`/
    /// `WinBackend` each override it to remember the box, and their
    /// `Backend::draw_focus_ring` skips a ring whose stroke band would
    /// cross one — an overlay has to stay topmost.
    fn surface_note_overlay(&mut self, _rect: Rect) {}

    /// Paint an elevation-based drop shadow behind the rounded box
    /// described by `rect`/`radius`, in `color` (typically a near-black
    /// translucent tint the caller already has to hand — this trait has
    /// no dedicated "shadow color" of its own, deliberately: see
    /// [`crate::Style`]'s module doc for why `Theme` doesn't grow a new
    /// field just for this). `elevation` is [`crate::Style::shadow_elevation`]'s
    /// own `0`–`3` scale: `0` paints nothing; `1`–`3` paint a
    /// progressively larger, softer, more vertically-offset shadow —
    /// VS Code's own hover/menu/modal elevation tiers. Values above `3`
    /// are clamped to `3`.
    ///
    /// Default: composed entirely out of [`Self::surface_fill_rounded_rect`]
    /// — three concentric translucent layers, widest-and-faintest first,
    /// narrowest-and-most-opaque last, each wider than `rect` by a
    /// `spread` that shrinks per layer while `color`'s own alpha grows,
    /// approximating a soft blur with no blur primitive at all. This is
    /// correct (not just a stand-in) for every pixel backend today:
    /// `GtkBackend`/`MacBackend`/`WinBackend` all already implement
    /// `surface_fill_rounded_rect` for real, so the composed shadow
    /// paints identically — and deliberately so, rather than each
    /// backend reaching for its own native shadow primitive (Cairo has
    /// none; CoreGraphics' `CGContextSetShadow` and Direct2D's
    /// `ID2D1Effect` blur both exist but would make the *same* elevation
    /// look different per platform, which is exactly the inconsistency
    /// a fixed VS-Code-style token set exists to avoid). No implementor
    /// overrides this.
    fn surface_draw_shadow(&mut self, rect: Rect, radius: f32, elevation: u8, color: Color) {
        let elevation = elevation.min(3);
        if elevation == 0 {
            return;
        }
        let elevation = f32::from(elevation);
        let base_alpha = color.a as f64 / 255.0;
        const LAYERS: u8 = 3;
        for layer in (1..=LAYERS).rev() {
            let t = f32::from(layer) / f32::from(LAYERS);
            let spread = elevation * t * SHADOW_SPREAD_PER_ELEVATION;
            let offset_y = elevation * t * SHADOW_OFFSET_PER_ELEVATION;
            let alpha = base_alpha * f64::from(1.0 - t) * 0.35 + base_alpha * 0.05;
            let shadow_rect = Rect::new(
                rect.x - spread,
                rect.y - spread + offset_y,
                rect.width + spread * 2.0,
                rect.height + spread * 2.0,
            );
            self.surface_fill_rounded_rect(shadow_rect, radius + spread, color.with_alpha(alpha));
        }
    }

    /// Stroke the open or closed polyline described by `verbs` in
    /// `color` at `stroke_width` — the shape every chevron/arrow/
    /// pointer-triangle rasteriser not yet ported onto `PaintSurface`
    /// needs (`Palette`'s dropdown chevron, `Dialog`'s callout pointer,
    /// a menu's submenu arrow), none of which are axis-aligned rects or
    /// single line segments.
    ///
    /// Default: decomposed entirely into [`Self::surface_draw_line`]
    /// calls, one per `LineTo`/`Close` verb — correct because
    /// [`PathVerb`] is deliberately straight-segments-only today (no
    /// arc verb yet; see [`PathVerb`]'s own doc for why that's a
    /// separate, later addition rather than scope creep here). No
    /// implementor overrides this.
    fn surface_draw_path(&mut self, verbs: &[PathVerb], color: Color, stroke_width: f32) {
        let mut current: Option<Point> = None;
        let mut start: Option<Point> = None;
        for verb in verbs {
            match *verb {
                PathVerb::MoveTo(p) => {
                    current = Some(p);
                    start = Some(p);
                }
                PathVerb::LineTo(p) => {
                    if let Some(from) = current {
                        self.surface_draw_line(from, p, color, stroke_width);
                    }
                    current = Some(p);
                }
                PathVerb::Close => {
                    if let (Some(from), Some(to)) = (current, start) {
                        self.surface_draw_line(from, to, color, stroke_width);
                        current = Some(to);
                    }
                }
            }
        }
    }

    // ─── Clipping ──────────────────────────────────────────────────────
    /// Push an axis-aligned clip rect. Every push must be balanced by a
    /// [`Self::surface_pop_clip`] — see the crate-private
    /// `win::text::push_clip`'s doc comment for the rationale (content
    /// rasterisers that paint wider than their own bounds, e.g. a
    /// horizontally-scrolled row, use this pair to keep scrolled-off
    /// content from bleeding into neighbours).
    fn surface_push_clip(&mut self, rect: Rect);

    /// Pop the clip most recently pushed by [`Self::surface_push_clip`]
    /// or [`Self::surface_push_rounded_clip`].
    fn surface_pop_clip(&mut self);

    /// Push a clip to `rect` with its corners rounded at `radius`, so a
    /// framed widget's fills stay inside the rounded frame it strokes.
    /// Balanced by [`Self::surface_pop_clip`] like
    /// [`Self::surface_push_clip`].
    ///
    /// Default: the square [`Self::surface_push_clip`], ignoring
    /// `radius` — a surface with no rounded clip paints square corners
    /// under the frame, the same fallback
    /// [`Self::surface_stroke_rounded_rect`] takes.
    fn surface_push_rounded_clip(&mut self, rect: Rect, radius: f32) {
        let _ = radius;
        self.surface_push_clip(rect);
    }

    // ─── Overlay scrollbars ────────────────────────────────────────────
    /// The opacity (`0.0..=1.0`) an overlay scrollbar paints at on this
    /// surface right now — the platform's idle fade, which hides the bar
    /// until the user scrolls and fades it out again once they stop
    /// ([`crate::primitives::scrollbar::idle_fade_opacity`]).
    ///
    /// Default: `1.0`, always visible — a surface with no fade clock.
    fn surface_overlay_scrollbar_opacity(&self) -> f32 {
        1.0
    }

    // ─── Images ────────────────────────────────────────────────────────
    /// Paint `image` into `rect`, decoding it through this surface's
    /// platform image service. Reports [`ImagePaintResult::Unsupported`]
    /// and paints nothing on a decode failure, a zero-size `rect`, or a
    /// surface with no image support.
    fn surface_draw_image(&mut self, rect: Rect, image: &Image) -> ImagePaintResult;
}

/// [`PaintSurface`]-backed wrapper over the shared
/// [`crate::text_util::truncate_with_ellipsis`]: measures with
/// `surface.surface_measure_text_styled(_, bold)` so GTK/macOS/Win each
/// get their own font's real metrics.
///
/// Returns the prefix-plus-ellipsis string and its measured width. If even
/// a bare `…` does not fit, returns an empty string and width `0.0`. If the
/// whole of `text` already fits in `max_width`, returns it unchanged.
///
/// Binary-searches over `char` count rather than bytes, assuming — as every
/// text-shaping backend behind [`PaintSurface`] does (Pango on GTK, Core
/// Text on macOS, DirectWrite on Windows) — that appending characters never
/// *decreases* measured width.
#[cfg(any(
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) fn fit_text_prefix(
    surface: &dyn PaintSurface,
    text: &str,
    bold: bool,
    max_width: f32,
) -> (String, f32) {
    crate::text_util::truncate_with_ellipsis(text, max_width, |s| {
        surface.surface_measure_text_styled(s, bold).0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styled_segments_visit_each_byte_once_in_range_order() {
        let fg = Color::rgb(1, 2, 3);
        let runs = [
            TextRunStyle::new(6..9, fg),
            TextRunStyle::new(1..4, fg).with_scale(2.0),
            TextRunStyle::new(2..5, fg),
        ];
        let mut seen = Vec::new();
        styled_segments("abcdefghij", &runs, 10, &mut |range, run| {
            seen.push((range, run.map(|r| r.range.clone())));
        });
        assert_eq!(
            seen,
            vec![
                (0..1, None),
                (1..4, Some(1..4)),
                (4..5, Some(2..5)),
                (5..6, None),
                (6..9, Some(6..9)),
                (9..10, None),
            ]
        );
    }

    /// Minimal mock recording every call it receives — proves the
    /// *default* decompositions of [`PaintSurface::surface_draw_shadow`]
    /// and [`PaintSurface::surface_draw_path`] call the right lower-level
    /// verbs the right number of times, independent of any real pixel
    /// backend (those get their own paint-and-probe proof in
    /// `gtk::backend::tests`/`win::backend::tests`).
    #[derive(Default)]
    struct RecordingSurface {
        fill_rounded_rects: Vec<(Rect, f32, Color)>,
        lines: Vec<(Point, Point, Color, f32)>,
    }

    impl PaintSurface for RecordingSurface {
        fn surface_begin_frame(&mut self, _viewport: Viewport) {}
        fn surface_end_frame(&mut self) {}
        fn surface_viewport(&self) -> Viewport {
            Viewport::new(0.0, 0.0, 1.0)
        }
        fn surface_line_height(&self) -> f32 {
            0.0
        }
        fn surface_char_width(&self) -> f32 {
            0.0
        }
        fn surface_measure_text(&self, _text: &str) -> (f32, f32) {
            (0.0, 0.0)
        }
        fn surface_fill_rect(&mut self, _rect: Rect, _color: Color) {}
        fn surface_fill_rounded_rect(&mut self, rect: Rect, radius: f32, color: Color) {
            self.fill_rounded_rects.push((rect, radius, color));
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
        fn surface_draw_text_run(&mut self, _rect: Rect, _text: &str, _color: Color) {}
        fn surface_draw_line(&mut self, from: Point, to: Point, color: Color, stroke_width: f32) {
            self.lines.push((from, to, color, stroke_width));
        }
        fn surface_push_clip(&mut self, _rect: Rect) {}
        fn surface_pop_clip(&mut self) {}
        fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
            ImagePaintResult::Unsupported
        }
    }

    /// Elevation `0` is the explicit "no shadow" tier — the default must
    /// return before calling `surface_fill_rounded_rect` at all.
    #[test]
    fn surface_draw_shadow_elevation_zero_calls_nothing() {
        let mut surface = RecordingSurface::default();
        surface.surface_draw_shadow(Rect::new(0.0, 0.0, 10.0, 10.0), 4.0, 0, Color::rgb(0, 0, 0));
        assert!(
            surface.fill_rounded_rects.is_empty(),
            "elevation 0 must not paint any shadow layer"
        );
    }

    /// A nonzero elevation paints a fixed three-layer stack, widest
    /// first — the shape the module doc promises.
    #[test]
    fn surface_draw_shadow_nonzero_elevation_paints_three_layers() {
        let mut surface = RecordingSurface::default();
        surface.surface_draw_shadow(
            Rect::new(10.0, 10.0, 20.0, 20.0),
            6.0,
            2,
            Color::rgba(0, 0, 0, 128),
        );
        assert_eq!(
            surface.fill_rounded_rects.len(),
            3,
            "every nonzero elevation paints exactly three layers"
        );
        // Widest-and-faintest layer first.
        let (first_rect, _first_radius, first_color) = surface.fill_rounded_rects[0];
        let (last_rect, _last_radius, last_color) = surface.fill_rounded_rects[2];
        assert!(
            first_rect.width > last_rect.width,
            "the first layer must be wider than the last — widest first"
        );
        assert!(
            first_color.a < last_color.a,
            "the first (widest) layer must be the faintest"
        );
    }

    /// Elevation is clamped to `3` — a caller passing e.g. `200` must
    /// paint the same three layers an elevation of exactly `3` does, not
    /// scale up without bound.
    #[test]
    fn surface_draw_shadow_clamps_elevation_above_three() {
        let mut clamped = RecordingSurface::default();
        clamped.surface_draw_shadow(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            4.0,
            200,
            Color::rgb(0, 0, 0),
        );
        let mut exact = RecordingSurface::default();
        exact.surface_draw_shadow(Rect::new(0.0, 0.0, 10.0, 10.0), 4.0, 3, Color::rgb(0, 0, 0));
        assert_eq!(clamped.fill_rounded_rects, exact.fill_rounded_rects);
    }

    /// `MoveTo`/`LineTo`/`Close` must each decompose into exactly one
    /// `surface_draw_line` call, in order, closing back to the most
    /// recent `MoveTo` point.
    #[test]
    fn surface_draw_path_decomposes_into_lines() {
        let mut surface = RecordingSurface::default();
        let a = Point::new(0.0, 0.0);
        let b = Point::new(10.0, 0.0);
        let c = Point::new(10.0, 10.0);
        surface.surface_draw_path(
            &[
                PathVerb::MoveTo(a),
                PathVerb::LineTo(b),
                PathVerb::LineTo(c),
                PathVerb::Close,
            ],
            Color::rgb(0, 255, 0),
            2.0,
        );
        assert_eq!(
            surface.lines,
            vec![
                (a, b, Color::rgb(0, 255, 0), 2.0),
                (b, c, Color::rgb(0, 255, 0), 2.0),
                (c, a, Color::rgb(0, 255, 0), 2.0),
            ],
            "MoveTo draws no segment; each LineTo draws from the current point; \
             Close draws back to the last MoveTo"
        );
    }

    /// A lone `LineTo`/`Close` with no preceding `MoveTo` has no current
    /// point to draw from, so it must be silently skipped rather than
    /// panicking.
    #[test]
    fn surface_draw_path_without_a_moveto_draws_nothing() {
        let mut surface = RecordingSurface::default();
        surface.surface_draw_path(
            &[PathVerb::LineTo(Point::new(5.0, 5.0)), PathVerb::Close],
            Color::rgb(0, 255, 0),
            1.0,
        );
        assert!(surface.lines.is_empty());
    }

    /// Implements only the required verbs, so `surface_stroke_rounded_rect`
    /// runs the trait's default body.
    #[derive(Default)]
    struct SquareOnlySurface {
        strokes: Vec<(Rect, Color, f32)>,
    }

    impl PaintSurface for SquareOnlySurface {
        fn surface_begin_frame(&mut self, _viewport: Viewport) {}
        fn surface_end_frame(&mut self) {}
        fn surface_viewport(&self) -> Viewport {
            Viewport::new(0.0, 0.0, 1.0)
        }
        fn surface_line_height(&self) -> f32 {
            0.0
        }
        fn surface_char_width(&self) -> f32 {
            0.0
        }
        fn surface_measure_text(&self, _text: &str) -> (f32, f32) {
            (0.0, 0.0)
        }
        fn surface_fill_rect(&mut self, _rect: Rect, _color: Color) {}
        fn surface_fill_rounded_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {}
        fn surface_stroke_rect(&mut self, rect: Rect, color: Color, stroke_width: f32) {
            self.strokes.push((rect, color, stroke_width));
        }
        fn surface_draw_text_run(&mut self, _rect: Rect, _text: &str, _color: Color) {}
        fn surface_draw_line(&mut self, _from: Point, _to: Point, _color: Color, _w: f32) {}
        fn surface_push_clip(&mut self, _rect: Rect) {}
        fn surface_pop_clip(&mut self) {}
        fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
            ImagePaintResult::Unsupported
        }
    }

    #[test]
    fn surface_stroke_rounded_rect_default_falls_back_to_square_stroke() {
        let mut surface = SquareOnlySurface::default();
        let rect = Rect::new(1.0, 2.0, 30.0, 40.0);
        surface.surface_stroke_rounded_rect(rect, 6.0, Color::rgb(9, 9, 9), 1.5);
        assert_eq!(surface.strokes, vec![(rect, Color::rgb(9, 9, 9), 1.5)]);
    }

    /// A deterministic 8px-per-char measurer, so `fit_text_prefix`'s
    /// binary search can be checked against hand-computed widths.
    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[derive(Default)]
    struct WidthSurface;

    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    impl PaintSurface for WidthSurface {
        fn surface_begin_frame(&mut self, _viewport: Viewport) {}
        fn surface_end_frame(&mut self) {}
        fn surface_viewport(&self) -> Viewport {
            Viewport::new(0.0, 0.0, 1.0)
        }
        fn surface_line_height(&self) -> f32 {
            14.0
        }
        fn surface_char_width(&self) -> f32 {
            8.0
        }
        fn surface_measure_text(&self, text: &str) -> (f32, f32) {
            (text.chars().count() as f32 * 8.0, 14.0)
        }
        fn surface_fill_rect(&mut self, _rect: Rect, _color: Color) {}
        fn surface_fill_rounded_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {}
        fn surface_stroke_rect(&mut self, _rect: Rect, _color: Color, _stroke_width: f32) {}
        fn surface_draw_text_run(&mut self, _rect: Rect, _text: &str, _color: Color) {}
        fn surface_draw_line(&mut self, _from: Point, _to: Point, _color: Color, _w: f32) {}
        fn surface_push_clip(&mut self, _rect: Rect) {}
        fn surface_pop_clip(&mut self) {}
        fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
            ImagePaintResult::Unsupported
        }
    }

    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn fit_text_prefix_returns_whole_text_unchanged_when_it_already_fits() {
        let surface = WidthSurface;
        let (fitted, w) = fit_text_prefix(&surface, "ab", false, 100.0);
        assert_eq!(fitted, "ab");
        assert_eq!(w, 2.0 * 8.0);
    }

    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn fit_text_prefix_finds_longest_fitting_prefix() {
        let surface = WidthSurface;
        // "hello world" is 11 chars * 8px = 88px. A 50px budget fits a
        // prefix of 5 chars plus the ellipsis (6 * 8 = 48px) but not 6
        // chars plus ellipsis (7 * 8 = 56px).
        let (fitted, w) = fit_text_prefix(&surface, "hello world", false, 50.0);
        assert_eq!(fitted, "hello…");
        assert_eq!(w, 48.0);
    }

    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn fit_text_prefix_with_budget_too_small_for_even_the_ellipsis_returns_empty() {
        let surface = WidthSurface;
        let (fitted, w) = fit_text_prefix(&surface, "hello world", false, 4.0);
        assert_eq!(fitted, "");
        assert_eq!(w, 0.0);
    }

    #[cfg(any(
        feature = "gtk",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn fit_text_prefix_with_budget_for_only_the_ellipsis_returns_bare_ellipsis() {
        let surface = WidthSurface;
        let (fitted, w) = fit_text_prefix(&surface, "hello world", false, 8.0);
        assert_eq!(fitted, "…");
        assert_eq!(w, 8.0);
    }
}
