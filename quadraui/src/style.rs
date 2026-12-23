//! [`Style`] — non-colour visual tokens (spacing, radius, border width,
//! focus-ring weight, …), the geometry half of theming that
//! [`crate::Theme`] deliberately does not cover.
//!
//! # Why this is a separate struct, not new `Theme` fields
//!
//! `Theme`'s own module doc already states the rule: adding a `pub`
//! field to `Theme` is a breaking change, because `coord-tui` builds
//! three of its four palettes with exhaustive struct literals and no
//! `..Default::default()` spread. A flat colour struct and a flat
//! geometry struct would share that exact liability, for no benefit —
//! colour and geometry are independent axes an app may want to override
//! separately (a high-contrast *colour* theme with the *same* spacing,
//! or a compact-density *geometry* preset layered under three different
//! colour themes). Keeping them as two independently defaulted types
//! means a consumer who only ever wants to touch colours — today, both
//! of them — never has to look at this file at all, and a later field
//! goes through the ordinary additive path this file sets up from its
//! first commit.
//!
//! # Where each token maps on TUI
//!
//! D-014 in `docs/decisions/DECISIONS.md` requires every new capability
//! to declare its TUI story. Every [`Style`] token's is the same shape,
//! stated once here rather than per-field: TUI paints a whole-cell
//! grid, so a sub-cell geometry token has nothing to refine — see
//! [`crate::paint_surface`]'s module doc, "Why TUI stays out", for the
//! identical reasoning applied to the drawing-verb trait this struct's
//! tokens are consumed through. Concretely:
//!
//! - **No-op** — the token has no effect because the TUI rasteriser
//!   for that primitive doesn't read [`Style`] at all. [`Self::focus_ring_width`]
//!   is this: `crate::tui::draw_focus_ring` (`#[doc(hidden)]`, so not
//!   linked here) always paints a 1-cell box-drawing border regardless
//!   of what a GUI backend's style carries (its own doc already says so
//!   — this struct doesn't change that).
//! - **Cell-quantised** — a spacing/padding token rounds to whole cells
//!   rather than being dropped outright, the same way
//!   `LayoutMetrics::cell_quantum` already quantises hit-test geometry
//!   (`docs/decisions/DECISIONS.md` D-016's "Paint/click drift" note).
//!   [`Self::row_padding_x`]/[`Self::tab_padding_x`] are this — see
//!   their own docs for the exact rounding rule.
//! - **Pre-blend** — a token whose pixel-backend refinement is alpha
//!   compositing, which ratatui's `Buffer` has no primitive for.
//!   [`Self::backdrop_opacity`] is this: the palette's cell painter
//!   pre-mixes the backdrop
//!   colour on the CPU via [`crate::Color::blend`]
//!   before writing opaque cells, the same technique
//!   the minimap's cell painter already uses to simulate a translucent
//!   highlight tint.
//!
//! No [`Style`] token is physically absent on TUI the way a tray icon
//! or dock badge is (D-014's **N/A** tier) — every one of them is a
//! pixel-only *refinement* with a well-defined cell-grid fallback, so
//! **no-op**/**cell-quantised**/**pre-blend** cover the whole token set
//! by construction, not by accident.
//!
//! # Scope — the fixed VS Code token set
//!
//! This struct carries [`Self::focus_ring_width`] plus the rest of the
//! catalogue `CLAUDE.md` wants — padding, corner radius, border width,
//! shadow elevation and control height — as one fixed, VS-Code-shaped
//! set rather than a per-widget style sheet: every overlay primitive
//! reads the same five shared tokens, the same way every one of them
//! reads the same five-ish [`crate::Theme`] colours, instead of each
//! carrying its own bespoke radius/padding constant.
//! [`Self::backdrop_opacity`] is the one exception — only
//! [`crate::Palette`] reads it, because it is the one overlay whose
//! backdrop ever needs to be anything but fully opaque; see that field's
//! own doc. [`Self::default`]'s values are chosen to match VS Code's own
//! chrome metrics (hover cards, the quick-pick/command-palette widget,
//! notifications, menus) — see each field's own doc for the specific VS
//! Code surface it mirrors.
//!
//! [`Self::scrollbar_width`] is a further single-owner token, the same
//! shape as [`Self::backdrop_opacity`]: `List`/`TreeView`'s shared
//! vertical-scrollbar painters read it (`DataTable` keeps its own fixed
//! override — see that field's own doc for why), independent of the
//! chrome-metric group's `row_height`.
//!
//! A second group of five tokens — [`Self::tab_height`],
//! [`Self::status_bar_height`], [`Self::activity_bar_width`],
//! [`Self::row_height`] and [`Self::toolbar_height`] — sizes shell
//! *chrome* (`ShellView`'s tab strip/status bar/activity bar/sidebar
//! header, `SidebarPanel`'s own header, and `List`/`TreeView`/
//! `DataTable` row pitch) rather than overlay padding/radius/border; no
//! overlay primitive reads them. They follow the same cell-grid-no-op
//! TUI story as the rest of this struct — see each field's own
//! "TUI story" paragraph.
//!
//! [`Self::row_padding_x`] and [`Self::tab_padding_x`] are a third
//! group of two: horizontal content insets rather than chrome sizes or
//! overlay padding/radius/border. `row_padding_x` is read by the one
//! shared [`crate::paint_surface::PaintSurface`] painter `List`/
//! `TreeView`/`ContextMenu`/`Palette` all route every GTK/macOS/Win32
//! rasteriser through; `tab_padding_x` is read by each backend's own
//! `tab_bar.rs` painter instead, since tab-strip painting isn't on that
//! shared path. Both are the cell-quantised TUI case the mapping
//! section above describes — see each field's own doc for the rounding
//! rule.
//!
//! Each further token lands as its own additive field, the same shape
//! [`Self::focus_ring_width`] already has — `docs/decisions/DECISIONS.md`
//! D-017's one-token/primitive-at-a-time discipline applies to *adding*
//! a token, not to how many existing tokens a single consuming change
//! may read; `Toast`/`Tooltip`/`ContextMenu`/`Palette`/`Dialog`/
//! `Spinner`/`ProgressBar` all read these five together because that is
//! the one set of overlays the owner decision names, not a batch of
//! unrelated hardcoded-literal cleanups (`PRIMITIVE_RULES.md` rule 4 is
//! about unrelated changes riding one PR, not about a single design
//! decision's consistent rollout).
//!
//! See `docs/decisions/DECISIONS.md` D-017 for why this is a separate
//! struct and the TUI-mapping rule, and D-020 for the fixed token-set
//! catalogue and the verbs each token is painted through.

use serde::{Deserialize, Serialize};

/// How a cell-grid painter cuts text wider than the cells its layout
/// left it. Set per widget family on [`Style`]:
/// [`Style::status_bar_cell_overflow`] for a [`crate::StatusBar`]
/// segment, [`Style::list_cell_overflow`] for a [`crate::ListView`] row.
///
/// `#[non_exhaustive]`: a future overflow style is additive.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CellOverflow {
    /// End the visible text in `…`, so the cut reads as deliberate.
    #[default]
    Ellipsis,
    /// Cut the text at the last cell with no marker.
    Clip,
}

/// A plain string transform applied to already-resolved text content
/// immediately before a widget hands it to a paint call — see
/// [`Style::text_transform`]. The transform runs on the string itself,
/// before any backend-specific text-drawing verb (`PaintSurface::
/// surface_draw_text_run`, `CellSurface::put_str_clipped`, …) ever sees
/// it, so every backend — including TUI — applies it identically; this
/// token has no per-backend story to state, unlike every other token in
/// this module's own *Where each token maps on TUI* section.
///
/// `#[non_exhaustive]`: a future transform is additive.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TextTransform {
    /// No transform — text paints exactly as given.
    #[default]
    None,
    /// Every character upper-cased ([`str::to_uppercase`]).
    Uppercase,
    /// Every character lower-cased ([`str::to_lowercase`]).
    Lowercase,
    /// The first alphabetic character of every whitespace-separated word
    /// upper-cased; every other character, and every non-alphabetic
    /// leading character, is left as-is.
    Capitalize,
}

impl TextTransform {
    /// Applies this transform to `text` — the plain string transform a
    /// widget's painter calls on its own already-resolved text content,
    /// immediately before handing it to a `PaintSurface`/`CellSurface`
    /// text-drawing verb. Borrows `text` unchanged for
    /// [`TextTransform::None`] rather than allocating.
    #[must_use]
    pub fn apply(self, text: &str) -> std::borrow::Cow<'_, str> {
        match self {
            TextTransform::None => std::borrow::Cow::Borrowed(text),
            TextTransform::Uppercase => std::borrow::Cow::Owned(text.to_uppercase()),
            TextTransform::Lowercase => std::borrow::Cow::Owned(text.to_lowercase()),
            TextTransform::Capitalize => std::borrow::Cow::Owned(capitalize_words(text)),
        }
    }

    /// [`Self::apply`]'s counterpart for a widget whose row content is a
    /// [`crate::types::StyledText`] (a list of spans) rather than one
    /// plain string — a [`crate::primitives::tree::TreeRow::text`] or a
    /// [`crate::primitives::data_table::DataRow::cells`] entry, neither of
    /// which is a `String` like [`crate::Button::label`]. Maps [`Self::apply`]
    /// over each span's own `text`, leaving that span's colour/attrs
    /// (`fg`/`bg`/`bold`/`italic`/`underline`) untouched — the transform
    /// changes what a span says, never how it looks. Borrows `text`
    /// unchanged for [`TextTransform::None`], the same no-allocation
    /// contract [`Self::apply`] itself documents.
    ///
    /// [`TextTransform::Capitalize`] carries word-boundary state *across*
    /// spans rather than resetting it at the start of each one — a word
    /// a highlighting pass split across two spans (e.g. a fuzzy-match
    /// highlight) still capitalizes only its true first letter, not the
    /// first letter of each span that happens to start mid-word.
    /// `Uppercase`/`Lowercase` have no such state, so they still map
    /// [`Self::apply`] independently per span.
    #[must_use]
    pub fn apply_to_styled_text<'a>(
        self,
        text: &'a crate::types::StyledText,
    ) -> std::borrow::Cow<'a, crate::types::StyledText> {
        if matches!(self, TextTransform::None) {
            return std::borrow::Cow::Borrowed(text);
        }
        if matches!(self, TextTransform::Capitalize) {
            let mut at_word_start = true;
            return std::borrow::Cow::Owned(crate::types::StyledText {
                spans: text
                    .spans
                    .iter()
                    .map(|span| crate::types::StyledSpan {
                        text: capitalize_words_with_state(&span.text, &mut at_word_start),
                        ..span.clone()
                    })
                    .collect(),
            });
        }
        std::borrow::Cow::Owned(crate::types::StyledText {
            spans: text
                .spans
                .iter()
                .map(|span| crate::types::StyledSpan {
                    text: self.apply(&span.text).into_owned(),
                    ..span.clone()
                })
                .collect(),
        })
    }
}

/// [`TextTransform::Capitalize`]'s own logic: upper-cases the first
/// alphabetic character of every whitespace-separated word, leaving
/// every other character — including the rest of that same word —
/// unchanged.
fn capitalize_words(text: &str) -> String {
    let mut at_word_start = true;
    capitalize_words_with_state(text, &mut at_word_start)
}

/// [`capitalize_words`], with the word-boundary flag threaded in rather
/// than always starting `true` — lets [`TextTransform::apply_to_styled_text`]
/// carry that state across a `StyledText`'s spans, so a word split mid-way
/// by a span boundary is not mistaken for the start of a new one.
fn capitalize_words_with_state(text: &str, at_word_start: &mut bool) -> String {
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        if *at_word_start && ch.is_alphabetic() {
            result.extend(ch.to_uppercase());
            *at_word_start = false;
        } else {
            result.push(ch);
            *at_word_start = ch.is_whitespace();
        }
    }
    result
}

/// Non-colour visual tokens shared by every pixel backend. See the
/// module doc for why this is a separate type from [`crate::Theme`],
/// which rasterisers that want styling read alongside it the same way
/// [`crate::Backend::style`] pairs with [`crate::Backend::theme`].
///
/// `#[non_exhaustive]`, from this struct's first commit: every future
/// token (padding, corner radius, border width, …) lands as a purely
/// additive field, with no retrofit later needed — the same
/// `Default`/`with_*` shape `TextInput`, `Toolbar` and `Editor` carry
/// (see [`Style::default`] and
/// [`Style::with_focus_ring_width`]). Unlike a plain struct,
/// `#[non_exhaustive]` blocks *any* struct-literal construction from
/// outside this crate — including `Style { focus_ring_width: 4.0,
/// ..Default::default() }` — so a downstream consumer always goes
/// through `Default::default()` plus a `with_*` builder, which is the
/// construction shape that keeps compiling as fields are added. Compare
/// `Theme`'s own doc, which explains why it *can't* adopt this attribute
/// while `coord-tui` builds it with exhaustive literals — `Style`
/// avoids that trap only because it is new.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Style {
    /// Stroke width, in surface-native pixels, of the focus ring
    /// [`crate::Backend::draw_focus_ring`] paints on every pixel
    /// backend. Consumed via [`crate::paint_surface::PaintSurface::surface_stroke_rect`]
    /// — see that trait's module doc for why this reaches `GtkBackend`,
    /// `MacBackend` and `WinBackend` from one call site.
    ///
    /// **TUI story: no-op.** `crate::tui::draw_focus_ring`
    /// (`#[doc(hidden)]`, so not linked here) always
    /// paints a 1-cell box-drawing border; there is no sub-cell stroke
    /// weight on a terminal grid to refine. See the module doc's *Where
    /// each token maps on TUI* section.
    ///
    /// Default `2.0` — the one stroke width all three pixel backends
    /// agree on, so [`Style::default()`] paints the stock focus ring.
    pub focus_ring_width: f32,

    /// Inner spacing, in surface-native pixels, between an overlay's
    /// border and its content — the gap `Toast`, `Tooltip`,
    /// `ContextMenu`, `Palette` and `Dialog` reserve on every edge
    /// before laying out their label/list/button content.
    ///
    /// **TUI story: cell-quantised.** A sub-cell padding has no grid
    /// position to paint into; a TUI rasteriser that wants to honour this
    /// token rounds it to the *nearest* whole cell first — `round(padding
    /// / nominal_cell_px)`, **not** `padding / Backend::char_width()`:
    /// `char_width`/`line_height` report `1.0` on a cell-grid backend (the
    /// native unit already *is* one cell, architecturally) rather than a
    /// real font pixel size, so they can't supply the pixel reference this
    /// formula needs; a nominal "one cell ≈ 8×16px" estimate stands in
    /// instead, the same way `LayoutMetrics::cell_quantum` already
    /// quantises hit-test geometry. No TUI primitive reads this field yet
    /// — every one of the six overlay primitives' TUI rasterisers keeps
    /// its own pre-existing fixed cell gutter — so today this is a
    /// documented fallback rule, not yet a live call site.
    /// `quadraui-binding-core`'s own `layout::Spacing` (the
    /// `padding`/`margin`/`gap` keys a Python/JS render callback's
    /// `"row"`/`"column"` layout-tree node may declare) is a *live* call
    /// site of this identical rule, nominal constant and all — see that
    /// type's own doc for why rounding to the nearest whole native unit
    /// degrades correctly on both a pixel backend and TUI from the same
    /// formula, without a small native value costing a whole cell.
    ///
    /// Default `8.0` — VS Code's own hover-card/quick-pick body padding.
    pub padding: f32,

    /// Corner radius, in surface-native pixels, every rounded-rect
    /// overlay rasterises its box with — fed to
    /// [`crate::paint_surface::PaintSurface::surface_fill_rounded_rect`]/
    /// [`crate::paint_surface::PaintSurface::surface_stroke_rounded_rect`].
    ///
    /// **TUI story: no-op.** A terminal cell grid has no sub-cell corner
    /// to round — the TUI rasteriser for every primitive this token
    /// touches keeps painting its square box-drawing border exactly as
    /// before. See the module doc's *Where each token maps on TUI*.
    ///
    /// Default `6.0` — VS Code's own widget corner radius (hover,
    /// quick-pick, notifications, context menus).
    pub corner_radius: f32,

    /// Corner radius, in surface-native pixels, a [`crate::Button`]
    /// rasterises its own fill/border with — read by
    /// [`crate::primitives::button::ButtonMetrics::resolve`] instead of
    /// [`Self::corner_radius`]. A button reads its own narrower radius
    /// because VS Code's buttons (and the OK/Cancel pair on its message
    /// dialogs) are a much subtler rounded rect than the hover-card/
    /// quick-pick/notification/context-menu/dialog-box radius
    /// [`Self::corner_radius`] stays at, and every other rounded-rect
    /// overlay already shares that one token — splitting this one out
    /// lets a host retune buttons without retuning every other overlay's
    /// box.
    ///
    /// **TUI story: no-op**, same as [`Self::corner_radius`] — a
    /// terminal cell grid has no sub-cell corner to round.
    ///
    /// Default `2.0` — VS Code's own button corner radius.
    #[serde(default = "default_button_radius")]
    pub button_radius: f32,

    /// Border stroke width, in surface-native pixels, every bordered
    /// overlay strokes its box outline with — independent of
    /// [`Self::focus_ring_width`], which is specifically the *focus
    /// ring* weight, not a widget's resting border.
    ///
    /// **TUI story: no-op.** [`crate::tui::backend::TuiBackend`]'s
    /// box-drawing borders are always exactly one cell wide; there is no
    /// sub-cell stroke weight to refine.
    ///
    /// Default `1.0` — VS Code's own widget border width.
    pub border_width: f32,

    /// Drop-shadow elevation, `0`–`3`, every overlay passes to
    /// [`crate::paint_surface::PaintSurface::surface_draw_shadow`]: `0`
    /// paints no shadow at all, `1`–`3` paint a progressively larger,
    /// softer, more-offset shadow — VS Code's own hover (`1`) vs.
    /// quick-pick/menu (`2`) vs. modal dialog (`3`) elevation tiers.
    /// Values above `3` are clamped by every
    /// [`crate::paint_surface::PaintSurface::surface_draw_shadow`]
    /// implementation (see that method's doc).
    ///
    /// **TUI story: no-op.** A terminal has no pixel-level blur/offset
    /// to approximate a shadow with — `crate::tui`'s rasterisers paint
    /// no shadow at any elevation, matching
    /// [`crate::paint_surface::PaintSurface::surface_draw_shadow`]'s own
    /// module doc ("Why TUI stays out").
    ///
    /// Default `1` — the lightest tier, matching a hover-class overlay;
    /// primitives that want the heavier modal/menu tiers override it
    /// per call with [`Self::with_shadow_elevation`].
    pub shadow_elevation: u8,

    /// Height, in surface-native pixels, of a standard single-line
    /// control (a button, a text input, a list row) — the metric
    /// `Spinner`/`ProgressBar` and the other overlays size their own
    /// single-line chrome against instead of each hardcoding their own
    /// row height.
    ///
    /// **TUI story: cell-quantised.** A terminal row is always exactly
    /// one cell tall; a TUI rasteriser that wants to honour this token
    /// rounds it up to the nearest whole cell. No TUI primitive reads
    /// this field yet, for the same reason as [`Self::padding`] above.
    ///
    /// Default `26.0` — VS Code's own standard control height (input
    /// boxes, compact buttons, list rows).
    pub control_height: f32,

    /// Opacity, `0.0`–`1.0`, [`crate::Palette`]'s own popup backdrop is
    /// painted at — independent of every other overlay's own (always
    /// fully opaque) [`crate::Theme::surface_bg`] fill, since this is
    /// the one token only [`crate::primitives::palette`]'s `paint`
    /// reads; `Toast`/`Tooltip`/`ContextMenu`/`Dialog`/`Spinner`/
    /// `ProgressBar` are unaffected.
    ///
    /// **TUI story: pre-blend.** See the module doc's *Where each token
    /// maps on TUI* section. Concretely,
    /// the palette's cell painter blends
    /// [`crate::Theme::background`] with [`crate::Theme::surface_bg`] at
    /// this opacity — a static theme token, not whatever content the
    /// ratatui `Buffer` already holds at those cells — since `Buffer` has
    /// no read-back-and-composite primitive to blend against live screen
    /// content with.
    ///
    /// Default `1.0` — fully opaque, reproducing
    /// [`crate::Theme::surface_bg`] exactly, so every existing caller's
    /// popup looks identical to before this field existed.
    #[serde(default = "default_backdrop_opacity")]
    pub backdrop_opacity: f32,

    /// Height, in surface-native pixels, of a tab strip row — the
    /// editor tab bar, the bottom-panel tab row, and a `SidebarPanel`
    /// header slot all reserve this much height on a pixel backend
    /// instead of the chrome font's own line height, which is usually
    /// shorter than VS Code's actual tab height.
    ///
    /// **TUI story: no-op.** A terminal tab strip is always exactly one
    /// cell tall; every caller only reads this field once it has already
    /// confirmed it is on a pixel backend (`chrome_line_height() > 1.0`),
    /// so a TUI backend's cell-grid strip never consults it at all.
    ///
    /// Default `35.0` — VS Code's own tab bar height.
    #[serde(default = "default_tab_height")]
    pub tab_height: f32,

    /// Height, in surface-native pixels, of the status bar strip at the
    /// bottom of the window.
    ///
    /// **TUI story: no-op**, for the same reason as [`Self::tab_height`].
    ///
    /// Default `22.0` — VS Code's own status bar height.
    #[serde(default = "default_status_bar_height")]
    pub status_bar_height: f32,

    /// Width, in surface-native pixels, of the activity bar column on
    /// the window's edge.
    ///
    /// **TUI story: no-op**, for the same reason as [`Self::tab_height`].
    ///
    /// Default `48.0` — VS Code's own activity bar width.
    #[serde(default = "default_activity_bar_width")]
    pub activity_bar_width: f32,

    /// Height, in surface-native pixels, of one row in a `List`,
    /// `TreeView` or `DataTable` — independent of [`Self::control_height`],
    /// which is the single-line-control metric (buttons, inputs), not a
    /// multi-row list's own row pitch.
    ///
    /// **TUI story: no-op**, for the same reason as [`Self::tab_height`].
    ///
    /// Default `22.0` — VS Code's own list/tree row height.
    #[serde(default = "default_row_height")]
    pub row_height: f32,

    /// Height, in surface-native pixels, of a toolbar strip — the
    /// `Toolbar` header slot a `SidebarPanel` reserves above its content.
    ///
    /// **TUI story: no-op**, for the same reason as [`Self::tab_height`].
    ///
    /// Default `35.0` — VS Code's own toolbar height.
    #[serde(default = "default_toolbar_height")]
    pub toolbar_height: f32,

    /// Width, in surface-native pixels, of a `List`/`TreeView` vertical
    /// scrollbar track — independent of [`Self::row_height`], since VS
    /// Code's overlay scrollbar is a fixed 10px regardless of the row
    /// pitch it scrolls.
    ///
    /// **TUI story: no-op.** A terminal scrollbar is always exactly one
    /// cell wide; every TUI rasteriser for `List`/`TreeView`/`DataTable`
    /// keeps that one-cell track regardless of this field.
    ///
    /// Read by the one shared
    /// [`crate::primitives::tree::native_surface_paint::paint`] and
    /// [`crate::primitives::list::native_surface_paint::paint`] functions
    /// every GTK/macOS/Win32 rasteriser routes its `TreeView`/`List`
    /// vertical scrollbar paint through — via
    /// [`crate::primitives::tree::TreeView::vscrollbar_with_track_width`]
    /// / [`crate::primitives::list::ListView::vscrollbar_with_track_width`]
    /// — so wiring either widget to this token is one change to its
    /// shared painter, not one per backend. `ListView`'s `Primitive::layout`
    /// reads this same live field for the vertical scrollbar it reports,
    /// so `List`'s paint and hit-test can't drift apart at a non-default
    /// style. `TreeView`'s
    /// own pixel layout sizes its scrollbar from this field's default.
    ///
    /// **`DataTable` keeps its own fixed
    /// [`crate::primitives::layout_metrics::pixel::DATA_TABLE_SCROLLBAR_WIDTH`]
    /// (`8.0`) override, deliberately not wired to this field.** Doing so
    /// would require threading `&Style` through
    /// [`crate::primitives::layout_metrics::pixel_data_table_layout`] and
    /// therefore every backend's own `*_data_table_layout` resolver —
    /// layout, not just paint, since `DataTable`'s column widths are
    /// computed against the viewport width net of the scrollbar column —
    /// which is per-backend wiring, not this shared-painter seam. It also
    /// means `DataTable`'s scrollbar stays visually narrower than
    /// `List`/`TreeView`'s; a later issue can add a `DataTable`-specific
    /// width override field instead of widening this one and changing
    /// `DataTable`'s look.
    ///
    /// `Palette`'s own scrollbar similarly keeps its narrower
    /// `primitives::palette::native_surface_paint::SB_W` (`6.0`)
    /// convention rather than reading this field — the popup's inline
    /// command list was never part of this field's VS Code reference
    /// (list/tree sidebar rows), so widening it to `10.0` would be a
    /// visual change with no VS Code target to match, not a bug fix.
    ///
    /// Default `10.0` — VS Code's own list/tree overlay scrollbar width,
    /// matching the
    /// [`crate::primitives::layout_metrics::pixel::TREE_VSCROLLBAR_WIDTH`]
    /// constant.
    #[serde(default = "default_scrollbar_width")]
    pub scrollbar_width: f32,

    /// Horizontal inset, in surface-native pixels, between a row's
    /// left edge and its leading chevron/icon/text — the gap `List`,
    /// `TreeView`, `ContextMenu` and `Palette` all reserve before
    /// painting a row's leading content. Consumed directly by the one
    /// shared [`crate::paint_surface::PaintSurface`] painter each of
    /// those four primitives routes every GTK/macOS/Win32 rasteriser
    /// through — `primitives::{list,tree,context_menu,palette}::native_surface_paint`'s
    /// own `paint`/`paint_with_glyphs` — so wiring this token there is
    /// one change per primitive, not one per backend, the same shape
    /// [`Self::scrollbar_width`]'s own doc describes for a future
    /// `TreeView` scrollbar wire-up.
    ///
    /// `ContextMenu` also uses this token as the trailing inset before
    /// a row's check-glyph/submenu-arrow/shortcut; `List`/`TreeView`/
    /// `Palette` still reserve their trailing detail/badge gap with a
    /// fixed literal — a host-set `row_padding_x` only moves those
    /// three primitives' leading edge today.
    ///
    /// **TUI story: cell-quantised, dropped below one cell.** A sub-cell
    /// inset has no grid column to paint into; a TUI rasteriser that
    /// wants to honour this token rounds it up to whole cells first —
    /// `ceil(row_padding_x / nominal_cell_px)`, the same nominal-cell-width
    /// fallback [`Self::padding`]'s own doc describes — *except* that a
    /// result below one whole cell is dropped to `0` rather than forced
    /// up to a 1-cell minimum: a terminal list row is already flush
    /// against its own border character, and forcing every row's text
    /// one full cell inward by default would look like a layout bug, not
    /// VS Code's much subtler sub-cell inset. No TUI primitive reads this
    /// field yet, for the same reason as [`Self::padding`] above.
    ///
    /// Default `8.0` — VS Code's own list/tree/menu row horizontal inset.
    #[serde(default = "default_row_padding_x")]
    pub row_padding_x: f32,

    /// Horizontal inset, in surface-native pixels, between a tab strip's
    /// edge and a tab label's text. Defined here alongside
    /// [`Self::row_padding_x`] but consumed by each GUI backend's own
    /// `tab_bar.rs` painter rather than a primitive shared across
    /// backends — see the per-backend follow-up issues this field's
    /// introducing change tracks.
    ///
    /// **TUI story: cell-quantised, dropped below one cell** — the same
    /// rule as [`Self::row_padding_x`]'s own doc.
    ///
    /// Default `10.0` — VS Code's own tab label horizontal inset.
    #[serde(default = "default_tab_padding_x")]
    pub tab_padding_x: f32,

    /// How long the pointer has to stay over a widget's hover zone,
    /// in milliseconds, before a hover-driven tooltip shows — the delay
    /// a [`crate::compose::HoverTooltipTracker`] waits out via its own
    /// `tick` before transitioning from pending to visible. Independent
    /// of every other token in this struct: it gates *when* a tooltip
    /// appears, not how it's painted once shown.
    ///
    /// **TUI story:** no TUI *rasteriser* reads this token — `crate::tui`'s
    /// own tooltip treatment stays keyboard-focus-driven (shown
    /// immediately once a widget has focus), with no continuous
    /// pointer-motion stream to time a hover delay against. It is read
    /// at the host level, though: [`crate::compose::HoverTooltipTracker`]
    /// is backend-neutral, and a binding's `BindingHost::drive_hover_tooltip`
    /// runs it on the TUI backend the same as every other, so a
    /// mouse-capable terminal's hover-driven tooltip does observe this
    /// delay even though no `tui` rasteriser consults it directly.
    ///
    /// Default `500` — VS Code's own hover-card delay.
    #[serde(default = "default_tooltip_delay_ms")]
    pub tooltip_delay_ms: u64,

    /// How long a hover-driven tooltip stays visible, in milliseconds,
    /// before it auto-dismisses even though the pointer never moved off
    /// it — the third dismissal path [`crate::compose::HoverTooltipTracker::tick_auto_dismiss`]
    /// implements, alongside pointer-leave and an explicit dismiss.
    ///
    /// `0` disables auto-dismiss, and is the default: a shown tooltip
    /// then stays until the pointer leaves or something else dismisses
    /// it.
    ///
    /// **TUI story:** no TUI rasteriser reads this token, for the same
    /// reason as [`Self::tooltip_delay_ms`] — but the host-level hover
    /// driver, `BindingHost::drive_hover_tooltip` in `quadraui-binding-core`,
    /// does, so a binding's mouse-capable TUI session still observes the
    /// auto-dismiss timeout.
    #[serde(default = "default_tooltip_auto_dismiss_ms")]
    pub tooltip_auto_dismiss_ms: u64,

    /// Minimum gap, in cells, a cell-grid [`crate::StatusBar`] keeps
    /// between its left and right groups. The gap still gives way before
    /// left text is cut; `0.0` lets the left group run right up to the
    /// right group.
    ///
    /// **Pixel story: no-op.** Pixel backends keep their own pixel gap,
    /// [`crate::primitives::status_bar::PIXEL_MIN_GAP`].
    ///
    /// Default [`crate::primitives::status_bar::MIN_GAP_CELLS`] (`2.0`).
    #[serde(default = "default_status_bar_cell_gap")]
    pub status_bar_cell_gap: f32,

    /// How a cell-grid [`crate::StatusBar`] cuts a segment whose text is
    /// wider than the cells its layout left it:
    /// [`CellOverflow::Ellipsis`] ends it in `…`,
    /// [`CellOverflow::Clip`] cuts it with no marker.
    ///
    /// **Pixel story: no-op.** Pixel backends always end overlong text
    /// in an ellipsis.
    ///
    /// Default [`CellOverflow::Ellipsis`].
    #[serde(default)]
    pub status_bar_cell_overflow: CellOverflow,

    /// How a cell-grid [`crate::ListView`] cuts a row whose text is wider
    /// than the row: [`CellOverflow::Ellipsis`] ends it in `…`,
    /// [`CellOverflow::Clip`] cuts it at the row's last cell with no
    /// marker.
    ///
    /// **Pixel story: no-op.** Pixel backends always end overlong text
    /// in an ellipsis.
    ///
    /// Default [`CellOverflow::Ellipsis`].
    #[serde(default)]
    pub list_cell_overflow: CellOverflow,

    /// A plain string transform applied to a subtree's already-resolved
    /// text content immediately before it reaches a paint call — see
    /// [`TextTransform`]'s own doc for the exact transforms, and
    /// [`crate::StyleOverride`]'s "Token mapping" doc for how a subtree
    /// overrides this field (the `text_transform` token).
    ///
    /// **Backend story: uniform**, not per-backend — see
    /// [`TextTransform`]'s own doc.
    ///
    /// Default [`TextTransform::None`] — text paints unchanged, matching
    /// every existing caller's behaviour before this field existed.
    #[serde(default)]
    pub text_transform: TextTransform,
}

/// `#[serde(default)]` value for [`Style::button_radius`] — a struct
/// serialized before this field existed deserializes at the VS Code
/// default, matching [`Style::default`].
fn default_button_radius() -> f32 {
    2.0
}

/// `#[serde(default)]` value for [`Style::tab_height`] — a struct
/// serialized before this field existed deserializes at the VS Code
/// default, matching [`Style::default`].
fn default_tab_height() -> f32 {
    35.0
}

/// `#[serde(default)]` value for [`Style::status_bar_height`] — see
/// [`default_tab_height`].
fn default_status_bar_height() -> f32 {
    22.0
}

/// `#[serde(default)]` value for [`Style::activity_bar_width`] — see
/// [`default_tab_height`].
fn default_activity_bar_width() -> f32 {
    48.0
}

/// `#[serde(default)]` value for [`Style::row_height`] — see
/// [`default_tab_height`].
fn default_row_height() -> f32 {
    22.0
}

/// `#[serde(default)]` value for [`Style::toolbar_height`] — see
/// [`default_tab_height`].
fn default_toolbar_height() -> f32 {
    35.0
}

/// `#[serde(default)]` value for [`Style::backdrop_opacity`] — a struct
/// serialized before this field existed deserializes as fully opaque,
/// matching [`Style::default`].
fn default_backdrop_opacity() -> f32 {
    1.0
}

/// `#[serde(default)]` value for [`Style::scrollbar_width`] — see
/// [`default_tab_height`].
fn default_scrollbar_width() -> f32 {
    10.0
}

/// `#[serde(default)]` value for [`Style::row_padding_x`] — see
/// [`default_tab_height`].
fn default_row_padding_x() -> f32 {
    8.0
}

/// `#[serde(default)]` value for [`Style::tab_padding_x`] — see
/// [`default_tab_height`].
fn default_tab_padding_x() -> f32 {
    10.0
}

/// `#[serde(default)]` value for [`Style::tooltip_delay_ms`] — a struct
/// serialized before this field existed deserializes at the VS Code
/// hover delay, matching [`Style::default`].
fn default_tooltip_delay_ms() -> u64 {
    500
}

/// `#[serde(default)]` value for [`Style::status_bar_cell_gap`] — see
/// [`default_tab_height`].
fn default_status_bar_cell_gap() -> f32 {
    crate::primitives::status_bar::MIN_GAP_CELLS
}

/// `#[serde(default)]` value for [`Style::tooltip_auto_dismiss_ms`] — a
/// struct serialized before this field existed deserializes with
/// auto-dismiss disabled, matching [`Style::default`].
fn default_tooltip_auto_dismiss_ms() -> u64 {
    0
}

impl Default for Style {
    fn default() -> Self {
        Self {
            focus_ring_width: 2.0,
            padding: 8.0,
            corner_radius: 6.0,
            button_radius: 2.0,
            border_width: 1.0,
            shadow_elevation: 1,
            control_height: 26.0,
            backdrop_opacity: 1.0,
            tab_height: 35.0,
            status_bar_height: 22.0,
            activity_bar_width: 48.0,
            row_height: 22.0,
            toolbar_height: 35.0,
            scrollbar_width: 10.0,
            row_padding_x: 8.0,
            tab_padding_x: 10.0,
            tooltip_delay_ms: 500,
            tooltip_auto_dismiss_ms: 0,
            status_bar_cell_gap: crate::primitives::status_bar::MIN_GAP_CELLS,
            status_bar_cell_overflow: CellOverflow::Ellipsis,
            list_cell_overflow: CellOverflow::Ellipsis,
            text_transform: TextTransform::None,
        }
    }
}

impl Style {
    /// Set [`Self::focus_ring_width`]. A consumer starts from
    /// [`Style::default`] and chains `with_*` builders, e.g.
    /// `Style::default().with_focus_ring_width(4.0)` — see the module
    /// doc for why `#[non_exhaustive]` makes this the only construction
    /// shape.
    #[must_use]
    pub fn with_focus_ring_width(mut self, focus_ring_width: f32) -> Self {
        self.focus_ring_width = focus_ring_width;
        self
    }

    /// Set [`Self::padding`].
    #[must_use]
    pub fn with_padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// Set [`Self::corner_radius`].
    #[must_use]
    pub fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = corner_radius;
        self
    }

    /// Set [`Self::button_radius`].
    #[must_use]
    pub fn with_button_radius(mut self, button_radius: f32) -> Self {
        self.button_radius = button_radius;
        self
    }

    /// Set [`Self::border_width`].
    #[must_use]
    pub fn with_border_width(mut self, border_width: f32) -> Self {
        self.border_width = border_width;
        self
    }

    /// Set [`Self::shadow_elevation`]. Not clamped here — every
    /// [`crate::paint_surface::PaintSurface::surface_draw_shadow`]
    /// implementation clamps its own `elevation` argument to `0..=3`
    /// (see that method's doc), so a caller that sets a larger value is
    /// harmless, just redundant.
    #[must_use]
    pub fn with_shadow_elevation(mut self, shadow_elevation: u8) -> Self {
        self.shadow_elevation = shadow_elevation;
        self
    }

    /// Set [`Self::control_height`].
    #[must_use]
    pub fn with_control_height(mut self, control_height: f32) -> Self {
        self.control_height = control_height;
        self
    }

    /// Set [`Self::backdrop_opacity`]. Not clamped here — both
    /// consuming sides clamp on their own: [`crate::Color::with_alpha`]
    /// clamps to `0.0..=1.0` before scaling, and
    /// [`crate::Color::blend`] clamps its own fraction the same way.
    #[must_use]
    pub fn with_backdrop_opacity(mut self, backdrop_opacity: f32) -> Self {
        self.backdrop_opacity = backdrop_opacity;
        self
    }

    /// Set [`Self::tab_height`].
    #[must_use]
    pub fn with_tab_height(mut self, tab_height: f32) -> Self {
        self.tab_height = tab_height;
        self
    }

    /// Set [`Self::status_bar_height`].
    #[must_use]
    pub fn with_status_bar_height(mut self, status_bar_height: f32) -> Self {
        self.status_bar_height = status_bar_height;
        self
    }

    /// Set [`Self::activity_bar_width`].
    #[must_use]
    pub fn with_activity_bar_width(mut self, activity_bar_width: f32) -> Self {
        self.activity_bar_width = activity_bar_width;
        self
    }

    /// Set [`Self::row_height`].
    #[must_use]
    pub fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = row_height;
        self
    }

    /// Set [`Self::toolbar_height`].
    #[must_use]
    pub fn with_toolbar_height(mut self, toolbar_height: f32) -> Self {
        self.toolbar_height = toolbar_height;
        self
    }

    /// Set [`Self::scrollbar_width`].
    #[must_use]
    pub fn with_scrollbar_width(mut self, scrollbar_width: f32) -> Self {
        self.scrollbar_width = scrollbar_width;
        self
    }

    /// Set [`Self::row_padding_x`].
    #[must_use]
    pub fn with_row_padding_x(mut self, row_padding_x: f32) -> Self {
        self.row_padding_x = row_padding_x;
        self
    }

    /// Set [`Self::tab_padding_x`].
    #[must_use]
    pub fn with_tab_padding_x(mut self, tab_padding_x: f32) -> Self {
        self.tab_padding_x = tab_padding_x;
        self
    }

    /// Set [`Self::tooltip_delay_ms`].
    #[must_use]
    pub fn with_tooltip_delay_ms(mut self, tooltip_delay_ms: u64) -> Self {
        self.tooltip_delay_ms = tooltip_delay_ms;
        self
    }

    /// Set [`Self::tooltip_auto_dismiss_ms`].
    #[must_use]
    pub fn with_tooltip_auto_dismiss_ms(mut self, tooltip_auto_dismiss_ms: u64) -> Self {
        self.tooltip_auto_dismiss_ms = tooltip_auto_dismiss_ms;
        self
    }

    /// Set [`Self::status_bar_cell_gap`].
    #[must_use]
    pub fn with_status_bar_cell_gap(mut self, status_bar_cell_gap: f32) -> Self {
        self.status_bar_cell_gap = status_bar_cell_gap;
        self
    }

    /// Set [`Self::status_bar_cell_overflow`].
    #[must_use]
    pub fn with_status_bar_cell_overflow(mut self, overflow: CellOverflow) -> Self {
        self.status_bar_cell_overflow = overflow;
        self
    }

    /// Set [`Self::list_cell_overflow`].
    #[must_use]
    pub fn with_list_cell_overflow(mut self, overflow: CellOverflow) -> Self {
        self.list_cell_overflow = overflow;
        self
    }

    /// Set [`Self::text_transform`].
    #[must_use]
    pub fn with_text_transform(mut self, text_transform: TextTransform) -> Self {
        self.text_transform = text_transform;
        self
    }
}

/// A container's cascading style: surface background, foreground, row
/// height, cross-axis alignment and a gap/padding scale, set once on a
/// container and read by every descendant through
/// [`crate::primitive::PaintEnv::style_context`]/
/// [`crate::primitive::LayoutCtx::style_context`] unless a descendant
/// overrides a field of its own.
///
/// Every field is an `Option`, so the default — every field unset — is
/// the empty context [`crate::primitive::PaintEnv::new`]/
/// [`crate::primitive::LayoutCtx::new`] already start from: a descendant
/// that never reads this type paints exactly as it always has, and a
/// descendant that does read it falls back to the theme/style token the
/// field mirrors via the `resolved_*` methods below (see each method's
/// own doc for which token). [`Self::cascade`] is the one combinator a
/// container uses to fold its own explicit overrides over whatever
/// context its own ancestor already cascaded to it, before handing the
/// result down to its children.
///
/// `#[non_exhaustive]`: a future cascading token is additive, the same
/// shape [`Style`] itself already uses — construct through
/// [`Self::default`] plus a `with_*` builder.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct StyleContext {
    /// Surface background colour descendants paint with unless they set
    /// their own — see [`Self::resolved_surface`].
    pub surface: Option<crate::types::Color>,
    /// Foreground colour descendants paint with unless they set their
    /// own — see [`Self::resolved_fg`].
    pub fg: Option<crate::types::Color>,
    /// Row pitch descendants resolve unless they set their own — see
    /// [`Self::resolved_row_height`].
    pub row_height: Option<f32>,
    /// Cross-axis alignment descendants use unless they set their own —
    /// see [`Self::resolved_align`] and [`crate::layout::stack::Align`].
    pub align: Option<crate::layout::stack::Align>,
    /// Gap/padding scale descendants multiply their own gap/padding by
    /// unless they set their own — see [`Self::resolved_gap_scale`].
    pub gap_scale: Option<f32>,
}

impl StyleContext {
    /// Set [`Self::surface`].
    #[must_use]
    pub fn with_surface(mut self, surface: crate::types::Color) -> Self {
        self.surface = Some(surface);
        self
    }

    /// Set [`Self::fg`].
    #[must_use]
    pub fn with_fg(mut self, fg: crate::types::Color) -> Self {
        self.fg = Some(fg);
        self
    }

    /// Set [`Self::row_height`].
    #[must_use]
    pub fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = Some(row_height);
        self
    }

    /// Set [`Self::align`].
    #[must_use]
    pub fn with_align(mut self, align: crate::layout::stack::Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Set [`Self::gap_scale`].
    #[must_use]
    pub fn with_gap_scale(mut self, gap_scale: f32) -> Self {
        self.gap_scale = Some(gap_scale);
        self
    }

    /// This context folded over `ancestor`: each field `self` leaves
    /// unset falls through to `ancestor`'s own value, and a field `self`
    /// does set wins outright, regardless of what `ancestor` carried —
    /// the inheritance rule a container applies to combine its own
    /// explicit overrides with whatever its own parent already cascaded
    /// to it, before handing the result down to its own children.
    ///
    /// ```
    /// use quadraui::{Color, StyleContext};
    ///
    /// let ancestor = StyleContext::default()
    ///     .with_surface(Color::rgb(10, 10, 10))
    ///     .with_fg(Color::rgb(200, 200, 200));
    /// let child = StyleContext::default().with_fg(Color::rgb(255, 0, 0));
    /// let resolved = child.cascade(ancestor);
    /// assert_eq!(resolved.surface, Some(Color::rgb(10, 10, 10)));
    /// assert_eq!(resolved.fg, Some(Color::rgb(255, 0, 0)));
    /// ```
    #[must_use]
    pub fn cascade(self, ancestor: StyleContext) -> StyleContext {
        StyleContext {
            surface: self.surface.or(ancestor.surface),
            fg: self.fg.or(ancestor.fg),
            row_height: self.row_height.or(ancestor.row_height),
            align: self.align.or(ancestor.align),
            gap_scale: self.gap_scale.or(ancestor.gap_scale),
        }
    }

    /// [`Self::surface`], resolved onto [`crate::Theme::background`] when
    /// unset.
    pub fn resolved_surface(&self, theme: &crate::Theme) -> crate::types::Color {
        self.surface.unwrap_or(theme.background)
    }

    /// [`Self::fg`], resolved onto [`crate::Theme::foreground`] when
    /// unset.
    pub fn resolved_fg(&self, theme: &crate::Theme) -> crate::types::Color {
        self.fg.unwrap_or(theme.foreground)
    }

    /// [`Self::row_height`], resolved onto [`Style::row_height`] when
    /// unset.
    pub fn resolved_row_height(&self, style: &Style) -> f32 {
        self.row_height.unwrap_or(style.row_height)
    }

    /// [`Self::align`], resolved onto [`crate::layout::stack::Align::default`]
    /// (`Stretch`) when unset.
    pub fn resolved_align(&self) -> crate::layout::stack::Align {
        self.align.unwrap_or_default()
    }

    /// [`Self::gap_scale`], resolved onto `1.0` (no scaling) when unset.
    pub fn resolved_gap_scale(&self) -> f32 {
        self.gap_scale.unwrap_or(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pins the stock `2.0` stroke width every pixel backend paints, so
    /// a future edit to this default is a deliberate, reviewed visual
    /// change — not an accidental one.
    #[test]
    fn default_focus_ring_width_matches_pre_style_constant() {
        assert_eq!(Style::default().focus_ring_width, 2.0);
    }

    /// The `Default` + `with_*` construction shape the module doc
    /// promises stays compiling as fields are added — unlike a struct
    /// literal, unaffected by `#[non_exhaustive]`.
    #[test]
    fn with_focus_ring_width_builder_overrides_only_that_field() {
        let style = Style::default().with_focus_ring_width(4.0);
        assert_eq!(style.focus_ring_width, 4.0);
    }

    /// Pins the VS-Code-matching defaults for these five tokens, so a
    /// future edit to any of them is a deliberate, reviewed visual
    /// change — not an accidental one. See each field's own doc comment
    /// for which VS Code surface it mirrors.
    #[test]
    fn defaults_match_vs_code_token_set() {
        let style = Style::default();
        assert_eq!(style.padding, 8.0);
        assert_eq!(style.corner_radius, 6.0);
        assert_eq!(style.border_width, 1.0);
        assert_eq!(style.shadow_elevation, 1);
        assert_eq!(style.control_height, 26.0);
    }

    /// Pins the narrower VS-Code-matching button radius, distinct from
    /// [`Style::corner_radius`] — a future edit to either is a
    /// deliberate, reviewed visual change.
    #[test]
    fn default_button_radius_is_narrower_than_corner_radius() {
        let style = Style::default();
        assert_eq!(style.button_radius, 2.0);
        assert_eq!(style.corner_radius, 6.0);
    }

    /// Same proof as `with_focus_ring_width_builder_overrides_only_that_field`,
    /// for [`Style::button_radius`].
    #[test]
    fn with_button_radius_builder_overrides_only_that_field() {
        let style = Style::default().with_button_radius(4.0);
        assert_eq!(style.button_radius, 4.0);
        assert_eq!(style.corner_radius, Style::default().corner_radius);
    }

    /// A JSON payload serialized before [`Style::button_radius`] existed
    /// has no such key; `#[serde(default = "…")]` must deserialize it at
    /// the VS Code default rather than erroring.
    #[test]
    fn deserializing_without_button_radius_defaults_to_two_pixels() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style = serde_json::from_str(json).expect("deserialize without button_radius");
        assert_eq!(style.button_radius, 2.0);
    }

    /// Pins the VS-Code-matching GUI chrome-metric defaults, so a future
    /// edit to any of them is a deliberate, reviewed visual change.
    #[test]
    fn defaults_match_vs_code_chrome_metrics() {
        let style = Style::default();
        assert_eq!(style.tab_height, 35.0);
        assert_eq!(style.status_bar_height, 22.0);
        assert_eq!(style.activity_bar_width, 48.0);
        assert_eq!(style.row_height, 22.0);
        assert_eq!(style.toolbar_height, 35.0);
    }

    /// Each chrome-metric `with_*` builder overrides only its own field.
    #[test]
    fn chrome_metric_builders_each_override_only_their_own_field() {
        let defaults = Style::default();

        let tab_height = defaults.with_tab_height(40.0);
        assert_eq!(tab_height.tab_height, 40.0);
        assert_eq!(tab_height.status_bar_height, defaults.status_bar_height);

        let status_bar_height = defaults.with_status_bar_height(28.0);
        assert_eq!(status_bar_height.status_bar_height, 28.0);
        assert_eq!(
            status_bar_height.activity_bar_width,
            defaults.activity_bar_width
        );

        let activity_bar_width = defaults.with_activity_bar_width(56.0);
        assert_eq!(activity_bar_width.activity_bar_width, 56.0);
        assert_eq!(activity_bar_width.row_height, defaults.row_height);

        let row_height = defaults.with_row_height(28.0);
        assert_eq!(row_height.row_height, 28.0);
        assert_eq!(row_height.toolbar_height, defaults.toolbar_height);

        let toolbar_height = defaults.with_toolbar_height(40.0);
        assert_eq!(toolbar_height.toolbar_height, 40.0);
        assert_eq!(toolbar_height.tab_height, defaults.tab_height);
    }

    /// A JSON payload serialized before the chrome-metric fields existed
    /// has no such keys; `#[serde(default = "…")]` must deserialize them
    /// at the VS Code defaults rather than erroring, so a consumer's
    /// persisted config from an earlier `quadraui` version keeps loading.
    #[test]
    fn deserializing_without_chrome_metrics_defaults_to_vs_code_values() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style = serde_json::from_str(json).expect("deserialize without chrome metrics");
        assert_eq!(style.tab_height, 35.0);
        assert_eq!(style.status_bar_height, 22.0);
        assert_eq!(style.activity_bar_width, 48.0);
        assert_eq!(style.row_height, 22.0);
        assert_eq!(style.toolbar_height, 35.0);
    }

    /// A JSON payload serialized before [`Style::scrollbar_width`]
    /// existed has no such key; `#[serde(default = "…")]` must
    /// deserialize it at the VS Code default rather than erroring.
    #[test]
    fn deserializing_without_scrollbar_width_defaults_to_ten_pixels() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style = serde_json::from_str(json).expect("deserialize without scrollbar_width");
        assert_eq!(style.scrollbar_width, 10.0);
    }

    /// Every one of these `with_*` builders overrides only its own
    /// field — the same proof `with_focus_ring_width_builder_overrides_only_that_field`
    /// already gives for the original token, extended to the rest of
    /// the set so a copy/paste mistake between builders (e.g. two of
    /// them writing the same field) would fail here.
    #[test]
    fn style_token_builders_each_override_only_their_own_field() {
        let defaults = Style::default();

        let padding = defaults.with_padding(20.0);
        assert_eq!(padding.padding, 20.0);
        assert_eq!(padding.corner_radius, defaults.corner_radius);

        let corner_radius = defaults.with_corner_radius(12.0);
        assert_eq!(corner_radius.corner_radius, 12.0);
        assert_eq!(corner_radius.border_width, defaults.border_width);

        let border_width = defaults.with_border_width(3.0);
        assert_eq!(border_width.border_width, 3.0);
        assert_eq!(border_width.shadow_elevation, defaults.shadow_elevation);

        let shadow_elevation = defaults.with_shadow_elevation(3);
        assert_eq!(shadow_elevation.shadow_elevation, 3);
        assert_eq!(shadow_elevation.control_height, defaults.control_height);

        let control_height = defaults.with_control_height(32.0);
        assert_eq!(control_height.control_height, 32.0);
        assert_eq!(control_height.focus_ring_width, defaults.focus_ring_width);

        let backdrop_opacity = defaults.with_backdrop_opacity(0.5);
        assert_eq!(backdrop_opacity.backdrop_opacity, 0.5);
        assert_eq!(backdrop_opacity.padding, defaults.padding);
    }

    /// Pins the fully-opaque default so every existing `Palette` caller's
    /// popup keeps looking identical to before this field existed.
    #[test]
    fn default_backdrop_opacity_is_fully_opaque() {
        assert_eq!(Style::default().backdrop_opacity, 1.0);
    }

    /// Same proof as `with_focus_ring_width_builder_overrides_only_that_field`,
    /// for the one token added after the original fixed VS-Code batch.
    #[test]
    fn with_backdrop_opacity_builder_overrides_only_that_field() {
        let style = Style::default().with_backdrop_opacity(0.3);
        assert_eq!(style.backdrop_opacity, 0.3);
        assert_eq!(style.shadow_elevation, Style::default().shadow_elevation);
    }

    /// Same proof as `with_focus_ring_width_builder_overrides_only_that_field`,
    /// for [`Style::scrollbar_width`].
    #[test]
    fn with_scrollbar_width_builder_overrides_only_that_field() {
        let style = Style::default().with_scrollbar_width(14.0);
        assert_eq!(style.scrollbar_width, 14.0);
        assert_eq!(style.row_height, Style::default().row_height);
    }

    /// A JSON payload serialized before `backdrop_opacity` existed has no
    /// such key; `#[serde(default = "default_backdrop_opacity")]` must
    /// deserialize it as fully opaque rather than erroring, so a
    /// consumer's persisted config from an earlier `quadraui` version
    /// keeps loading.
    #[test]
    fn deserializing_without_backdrop_opacity_field_defaults_to_fully_opaque() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style =
            serde_json::from_str(json).expect("deserialize without backdrop_opacity");
        assert_eq!(style.backdrop_opacity, 1.0);
    }

    /// Pins the VS-Code-matching defaults for the row/tab padding
    /// tokens, so a future edit to either is a deliberate, reviewed
    /// visual change.
    #[test]
    fn defaults_match_vs_code_row_and_tab_padding() {
        let style = Style::default();
        assert_eq!(style.row_padding_x, 8.0);
        assert_eq!(style.tab_padding_x, 10.0);
    }

    /// Same proof as `with_focus_ring_width_builder_overrides_only_that_field`,
    /// for [`Style::row_padding_x`] and [`Style::tab_padding_x`].
    #[test]
    fn row_and_tab_padding_builders_each_override_only_their_own_field() {
        let defaults = Style::default();

        let row_padding_x = defaults.with_row_padding_x(12.0);
        assert_eq!(row_padding_x.row_padding_x, 12.0);
        assert_eq!(row_padding_x.tab_padding_x, defaults.tab_padding_x);

        let tab_padding_x = defaults.with_tab_padding_x(14.0);
        assert_eq!(tab_padding_x.tab_padding_x, 14.0);
        assert_eq!(tab_padding_x.row_padding_x, defaults.row_padding_x);
    }

    /// A JSON payload serialized before [`Style::row_padding_x`] /
    /// [`Style::tab_padding_x`] existed has no such keys;
    /// `#[serde(default = "…")]` must deserialize them at the VS Code
    /// defaults rather than erroring.
    #[test]
    fn deserializing_without_row_or_tab_padding_defaults_to_vs_code_values() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style = serde_json::from_str(json).expect("deserialize without row/tab padding");
        assert_eq!(style.row_padding_x, 8.0);
        assert_eq!(style.tab_padding_x, 10.0);
    }

    /// Pins the VS-Code-matching hover delay default, so a future edit
    /// is a deliberate, reviewed change.
    #[test]
    fn default_tooltip_delay_is_five_hundred_ms() {
        assert_eq!(Style::default().tooltip_delay_ms, 500);
    }

    /// Same proof as `with_focus_ring_width_builder_overrides_only_that_field`,
    /// for [`Style::tooltip_delay_ms`].
    #[test]
    fn with_tooltip_delay_ms_builder_overrides_only_that_field() {
        let style = Style::default().with_tooltip_delay_ms(750);
        assert_eq!(style.tooltip_delay_ms, 750);
        assert_eq!(style.padding, Style::default().padding);
    }

    /// A JSON payload serialized before [`Style::tooltip_delay_ms`]
    /// existed has no such key; `#[serde(default = "…")]` must
    /// deserialize it at the VS Code default rather than erroring.
    #[test]
    fn deserializing_without_tooltip_delay_defaults_to_five_hundred_ms() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style =
            serde_json::from_str(json).expect("deserialize without tooltip_delay_ms");
        assert_eq!(style.tooltip_delay_ms, 500);
    }

    /// Pins the "auto-dismiss off by default" contract: a struct built
    /// before this field existed keeps showing a hovered tooltip until
    /// the pointer leaves, with no surprise timeout.
    #[test]
    fn default_tooltip_auto_dismiss_is_disabled() {
        assert_eq!(Style::default().tooltip_auto_dismiss_ms, 0);
    }

    /// Same proof as `with_tooltip_delay_ms_builder_overrides_only_that_field`,
    /// for [`Style::tooltip_auto_dismiss_ms`].
    #[test]
    fn with_tooltip_auto_dismiss_ms_builder_overrides_only_that_field() {
        let style = Style::default().with_tooltip_auto_dismiss_ms(5_000);
        assert_eq!(style.tooltip_auto_dismiss_ms, 5_000);
        assert_eq!(style.tooltip_delay_ms, Style::default().tooltip_delay_ms);
    }

    /// A JSON payload serialized before [`Style::tooltip_auto_dismiss_ms`]
    /// existed has no such key; `#[serde(default = "…")]` must deserialize
    /// it disabled rather than erroring.
    #[test]
    fn deserializing_without_tooltip_auto_dismiss_defaults_to_disabled() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style =
            serde_json::from_str(json).expect("deserialize without tooltip_auto_dismiss_ms");
        assert_eq!(style.tooltip_auto_dismiss_ms, 0);
    }

    /// Pins the "no transform by default" contract: a struct built before
    /// this field existed keeps painting text unchanged.
    #[test]
    fn default_text_transform_is_none() {
        assert_eq!(Style::default().text_transform, TextTransform::None);
    }

    /// Same proof as `with_focus_ring_width_builder_overrides_only_that_field`,
    /// for [`Style::text_transform`].
    #[test]
    fn with_text_transform_builder_overrides_only_that_field() {
        let style = Style::default().with_text_transform(TextTransform::Uppercase);
        assert_eq!(style.text_transform, TextTransform::Uppercase);
        assert_eq!(style.padding, Style::default().padding);
    }

    /// A JSON payload serialized before [`Style::text_transform`] existed
    /// has no such key; `#[serde(default)]` must deserialize it as
    /// [`TextTransform::None`] rather than erroring.
    #[test]
    fn deserializing_without_text_transform_defaults_to_none() {
        let json = r#"{
            "focus_ring_width": 2.0,
            "padding": 8.0,
            "corner_radius": 6.0,
            "border_width": 1.0,
            "shadow_elevation": 1,
            "control_height": 26.0
        }"#;
        let style: Style = serde_json::from_str(json).expect("deserialize without text_transform");
        assert_eq!(style.text_transform, TextTransform::None);
    }

    /// [`TextTransform::apply`]'s own proof for each variant — the plain
    /// string transform a widget's painter runs on already-resolved text
    /// content immediately before a paint call.
    #[test]
    fn text_transform_apply_transforms_each_variant() {
        assert_eq!(TextTransform::None.apply("Save Draft"), "Save Draft");
        assert_eq!(TextTransform::Uppercase.apply("Save Draft"), "SAVE DRAFT");
        assert_eq!(TextTransform::Lowercase.apply("Save Draft"), "save draft");
        assert_eq!(TextTransform::Capitalize.apply("save draft"), "Save Draft");
    }

    /// `Capitalize` only upper-cases a word's first alphabetic character —
    /// everything else in the word, and non-alphabetic leading characters,
    /// are left untouched.
    #[test]
    fn text_transform_capitalize_leaves_the_rest_of_each_word_alone() {
        assert_eq!(
            TextTransform::Capitalize.apply("  save-draft now"),
            "  Save-draft Now"
        );
    }

    /// `TextTransform::None` never allocates — it borrows the input
    /// unchanged, which matters for a painter that calls this on every
    /// frame's already-resolved text.
    #[test]
    fn text_transform_none_borrows_rather_than_allocates() {
        let text = "Save Draft";
        assert!(matches!(
            TextTransform::None.apply(text),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    /// [`TextTransform::apply_to_styled_text`] maps the transform over
    /// each span's own text, leaving every span's colour untouched.
    #[test]
    fn apply_to_styled_text_transforms_each_span_leaves_colour_alone() {
        use crate::types::{Color, StyledSpan, StyledText};

        let red = Color::rgb(200, 0, 0);
        let text = StyledText {
            spans: vec![
                StyledSpan::with_fg("save", red),
                StyledSpan::plain(" draft"),
            ],
        };
        let out = TextTransform::Uppercase.apply_to_styled_text(&text);
        assert_eq!(out.spans[0].text, "SAVE");
        assert_eq!(out.spans[0].fg, Some(red));
        assert_eq!(out.spans[1].text, " DRAFT");
        assert_eq!(out.spans[1].fg, None);
    }

    /// `TextTransform::None` borrows the whole [`crate::types::StyledText`]
    /// unchanged rather than allocating a new one — the `StyledText`
    /// counterpart of [`text_transform_none_borrows_rather_than_allocates`].
    #[test]
    fn apply_to_styled_text_none_borrows_rather_than_allocates() {
        use crate::types::StyledText;

        let text = StyledText::plain("Save Draft");
        assert!(matches!(
            TextTransform::None.apply_to_styled_text(&text),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    /// `Capitalize` must not mistake a span boundary that falls mid-word
    /// (e.g. a fuzzy-match highlight) for the start of a new word. Mapping
    /// the transform over each span independently, resetting word-start
    /// state every time, would capitalize `"ve"` in `"ve draft"` even
    /// though it is really the back half of `"save"` — this proves the
    /// word-start flag carries across the whole `StyledText` instead.
    #[test]
    fn apply_to_styled_text_capitalize_does_not_break_a_word_split_across_spans() {
        use crate::types::{Color, StyledSpan, StyledText};

        let red = Color::rgb(200, 0, 0);
        let text = StyledText {
            spans: vec![
                StyledSpan::with_fg("sa", red),
                StyledSpan::plain("ve draft"),
            ],
        };
        let out = TextTransform::Capitalize.apply_to_styled_text(&text);
        assert_eq!(out.spans[0].text, "Sa");
        assert_eq!(out.spans[0].fg, Some(red));
        assert_eq!(out.spans[1].text, "ve Draft");
        assert_eq!(out.spans[1].fg, None);
        // Whole-string equivalent: splitting "Save Draft" at any point
        // mid-word must read the same as capitalizing it unsplit.
        assert_eq!(
            format!("{}{}", out.spans[0].text, out.spans[1].text),
            TextTransform::Capitalize.apply("save draft")
        );
    }

    /// The empty [`StyleContext::default`] cascaded over anything changes
    /// nothing — a descendant that never sets a field of its own inherits
    /// exactly what its ancestor carried.
    #[test]
    fn style_context_default_cascade_is_a_no_op() {
        let ancestor = StyleContext::default()
            .with_row_height(30.0)
            .with_align(crate::layout::stack::Align::Center)
            .with_gap_scale(2.0);
        let resolved = StyleContext::default().cascade(ancestor);
        assert_eq!(resolved, ancestor);
    }

    /// A field the child sets wins outright over the ancestor's own
    /// value; a field the child leaves unset falls through to the
    /// ancestor's — [`StyleContext::cascade`]'s whole contract, field by
    /// field.
    #[test]
    fn style_context_cascade_overrides_only_the_fields_the_child_sets() {
        use crate::types::Color;

        let ancestor = StyleContext::default()
            .with_surface(Color::rgb(10, 10, 10))
            .with_row_height(30.0);
        let child = StyleContext::default().with_row_height(44.0);
        let resolved = child.cascade(ancestor);

        assert_eq!(resolved.surface, Some(Color::rgb(10, 10, 10)));
        assert_eq!(resolved.row_height, Some(44.0));
    }

    /// Every `resolved_*` accessor falls back to the matching theme/style
    /// token when its own [`StyleContext`] field is unset — the "nothing
    /// cascaded" case behaves exactly like code written before this type
    /// existed.
    #[test]
    fn style_context_resolved_accessors_fall_back_to_theme_and_style_defaults() {
        let theme = crate::Theme::default();
        let style = Style::default();
        let ctx = StyleContext::default();

        assert_eq!(ctx.resolved_surface(&theme), theme.background);
        assert_eq!(ctx.resolved_fg(&theme), theme.foreground);
        assert_eq!(ctx.resolved_row_height(&style), style.row_height);
        assert_eq!(ctx.resolved_align(), crate::layout::stack::Align::Stretch);
        assert_eq!(ctx.resolved_gap_scale(), 1.0);
    }
}
