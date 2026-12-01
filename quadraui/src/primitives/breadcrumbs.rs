//! `Breadcrumbs` primitive: a horizontal strip of clickable path
//! segments — a file manager's address/path bar (Explorer's address
//! bar, Finder's path bar).
//!
//! On the widget contract (`Primitive` + `A11yPrimitive` + `Interactive`,
//! see `quadraui/docs/PRIMITIVE_RULES.md`'s "Adding a widget"): one leaf
//! widget, no `Backend` method, no per-backend file, no `Surface`/
//! `FrameZone` variant of its own. It reaches a frame as
//! `Surface::Widget`.
//!
//! # Layout
//!
//! [`Breadcrumbs::layout`] is the one geometry pass every backend and
//! every test shares — the same "resolve once, paint/hit-test verbatim"
//! split [`crate::TabBar::layout`] and [`crate::IconGrid::layout`] use.
//! The **last crumb is never elided**: when the full strip does not fit
//! `bar_width`, the crumbs [`Breadcrumbs::overflow`] marks for elision
//! (leading crumbs for [`BreadcrumbsOverflow::Left`], the crumbs
//! strictly between the first and last for [`BreadcrumbsOverflow::Middle`])
//! collapse into one `…` token. If the last crumb alone is wider than
//! `bar_width`, it is end-truncated with `…` instead — it never
//! disappears. The returned [`BreadcrumbsLayout`] carries one ordered
//! `tokens` list (each crumb or the `…` placeholder, paired with its own
//! rect and the separator rect painted immediately before it) plus the
//! bar's trailing empty-space rect, so paint, hit-test and
//! accessibility all read the same geometry.
//!
//! # Events
//!
//! [`BreadcrumbsEvent`] is not produced by [`Breadcrumbs::layout`] or
//! [`Primitive::paint`] — [`Interactive::handle`] derives it from a
//! routed pointer/keyboard event plus [`BreadcrumbsLayout::hit_test`].
//! A click on a crumb reports [`BreadcrumbsEvent::CrumbClicked`]; a click
//! on the collapsed `…` token reports
//! [`BreadcrumbsEvent::OverflowClicked`] with the hidden indices and the
//! token's own rect as an anchor, so the host opens a menu of the hidden
//! crumbs through its own context-menu/overlay service — this widget
//! never draws its own dropdown. A click on the bar's empty space (past
//! the last crumb) reports [`BreadcrumbsEvent::EditRequested`], so the
//! host can swap in a `TextField` for "Go to Folder". A right-click on a
//! crumb reports [`BreadcrumbsEvent::CrumbMenuRequested`] for an
//! Explorer-style sibling menu.
//!
//! # Keyboard
//!
//! While focused, Left/Right move the keyboard-focused crumb (starting
//! from the last crumb — the current folder — the first time either key
//! is pressed), Home/End jump to the first/last crumb, and Enter/Space
//! activate the focused crumb as [`BreadcrumbsEvent::CrumbClicked`].
//! [`Breadcrumbs::focused_index`] is the app-threaded-back value a host
//! paints the focus ring from, the same convention
//! [`crate::TabChrome::focused_index`] uses; [`BreadcrumbsState`] is the
//! live value [`Interactive::handle`] actually navigates, falling back
//! to the descriptor's value until the first arrow press.

use serde::{Deserialize, Serialize};

use crate::event::{Point, Rect};
use crate::types::{Icon, WidgetId};
use crate::Handled;

/// Glyph collapsed crumbs are replaced with.
const ELLIPSIS: &str = "…";

/// Declarative description of a breadcrumb bar.
///
/// # Examples
///
/// ```
/// use quadraui::{Breadcrumbs, Crumb, WidgetId};
///
/// let bar = Breadcrumbs::new(
///     WidgetId::new("path:address"),
///     vec![Crumb::new("Documents"), Crumb::new("quadraui")],
/// );
/// assert_eq!(bar.crumbs.len(), 2);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Breadcrumbs {
    pub id: WidgetId,
    pub crumbs: Vec<Crumb>,
    /// Which crumbs collapse into the `…` token when the strip doesn't
    /// fit. Defaults to [`BreadcrumbsOverflow::Left`].
    #[serde(default)]
    pub overflow: BreadcrumbsOverflow,
    /// Themed glyph painted between crumbs, surrounded by one space on
    /// each side at paint time. `›` by default; `/` is a common
    /// alternative for a Unix-path-flavoured bar.
    #[serde(default = "default_separator")]
    pub separator: String,
    /// Whether this bar currently holds keyboard focus.
    #[serde(default)]
    pub has_focus: bool,
    /// Index into [`Self::crumbs`] of the keyboard-focused crumb, for
    /// the host to paint the focus ring on — the same app-threaded-back
    /// convention [`crate::TabChrome::focused_index`] uses. `None`
    /// paints no per-crumb ring even when [`Self::has_focus`] is set.
    #[serde(default)]
    pub focused_index: Option<usize>,
}

fn default_separator() -> String {
    DEFAULT_SEPARATOR.to_string()
}

const DEFAULT_SEPARATOR: &str = "›";

impl Default for Breadcrumbs {
    fn default() -> Self {
        Self {
            id: WidgetId::new("breadcrumbs"),
            crumbs: Vec::new(),
            overflow: BreadcrumbsOverflow::default(),
            separator: default_separator(),
            has_focus: false,
            focused_index: None,
        }
    }
}

impl Breadcrumbs {
    /// A left-overflow, unfocused bar over `crumbs` with the default `›`
    /// separator.
    pub fn new(id: WidgetId, crumbs: Vec<Crumb>) -> Self {
        Self {
            id,
            crumbs,
            ..Default::default()
        }
    }

    /// Set [`Self::overflow`].
    #[must_use]
    pub fn with_overflow(mut self, overflow: BreadcrumbsOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Set [`Self::separator`].
    #[must_use]
    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.separator = separator.into();
        self
    }

    /// The separator as painted: [`Self::separator`] surrounded by one
    /// space on each side.
    fn sep_display(&self) -> String {
        format!(" {} ", self.separator)
    }
}

/// One crumb in a [`Breadcrumbs`] bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Crumb {
    pub text: String,
    #[serde(default)]
    pub icon: Option<Icon>,
}

impl Crumb {
    /// A plain crumb with no icon.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            icon: None,
        }
    }

    /// Attach a leading icon.
    #[must_use]
    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Which crumbs [`Breadcrumbs::layout`] collapses into the `…` token
/// when the strip doesn't fit `bar_width`. The last crumb is never
/// elided under either variant.
///
/// `#[non_exhaustive]`: a future overflow style is additive.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum BreadcrumbsOverflow {
    /// Leading crumbs collapse first — an address bar's usual
    /// convention, since the current folder (the last crumb) matters
    /// most.
    #[default]
    Left,
    /// The first and last crumbs are always kept; crumbs strictly
    /// between them collapse first.
    Middle,
}

/// Which sub-part of a [`BreadcrumbsLayout`] a token or a click
/// addresses — a crumb by index into [`Breadcrumbs::crumbs`], or the
/// collapsed `…` placeholder. No `Empty` variant: "no sub-part under
/// the point" is [`BreadcrumbsHit::Empty`]'s job instead, mirroring
/// [`crate::primitives::tab_bar::TabBarSubPart`]'s own split from
/// [`crate::TabBarHit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BreadcrumbsSubPart {
    /// A crumb, by index into [`Breadcrumbs::crumbs`].
    Crumb(usize),
    /// The collapsed `…` placeholder.
    Overflow,
}

impl BreadcrumbsSubPart {
    /// This part's [`crate::interactive::SubTarget`] tag — the same
    /// kind-in-high-bits/index-in-low-32 packing
    /// [`crate::primitives::tab_bar::TabBarSubPart::sub_target`] uses.
    pub fn sub_target(self) -> crate::interactive::SubTarget {
        let (kind, idx) = match self {
            Self::Crumb(i) => (1u64, i as u64),
            Self::Overflow => (2u64, 0u64),
        };
        crate::interactive::SubTarget((kind << 32) | (idx & 0xffff_ffff))
    }

    /// Decode a [`Self::sub_target`] tag back into a part, or `None` for
    /// a tag this widget never produced.
    pub fn from_sub_target(sub: crate::interactive::SubTarget) -> Option<Self> {
        let idx = (sub.0 & 0xffff_ffff) as usize;
        match sub.0 >> 32 {
            1 => Some(Self::Crumb(idx)),
            2 => Some(Self::Overflow),
            _ => None,
        }
    }
}

/// Classification of a [`BreadcrumbsLayout::hit_test`] result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreadcrumbsHit {
    /// Click landed on a crumb. Index is into [`Breadcrumbs::crumbs`].
    Crumb(usize),
    /// Click landed on the collapsed `…` token.
    Overflow,
    /// Click landed in the bar's trailing empty space.
    Empty,
}

/// Resolved position of one token (a crumb or the `…` placeholder)
/// after layout.
#[derive(Debug, Clone, PartialEq)]
pub struct VisibleToken {
    pub token: BreadcrumbsSubPart,
    /// This token's own rect — paint and hit-test use the identical
    /// value, so the two can never disagree.
    pub bounds: Rect,
    /// The separator rect painted immediately before this token, or
    /// `None` for the very first token in the strip (nothing precedes
    /// it).
    pub separator_bounds: Option<Rect>,
    /// Overrides the painted text for [`BreadcrumbsSubPart::Crumb`] —
    /// set only when the solo-crumb-too-wide case end-truncates it.
    /// `None` means "paint [`Crumb::text`] verbatim".
    pub display_text: Option<String>,
}

/// Fully-resolved breadcrumb-bar layout. Backends iterate `tokens` for
/// painting; call [`Self::hit_test`] for clicks.
///
/// `#[non_exhaustive]`: a backend-returned value, never constructed by a
/// consumer via struct literal, the same convention
/// [`crate::IconGridLayout`] documents.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct BreadcrumbsLayout {
    pub bar_width: f32,
    pub bar_height: f32,
    /// Every token that made it onto the bar, left to right as drawn:
    /// each visible crumb, plus the `…` placeholder when crumbs overflow.
    pub tokens: Vec<VisibleToken>,
    /// Indices into [`Breadcrumbs::crumbs`] collapsed into the `…`
    /// token. Empty when nothing overflowed.
    pub hidden: Vec<usize>,
    /// The bar's trailing empty-space rect, when the tokens don't fill
    /// `bar_width`. A click here is [`BreadcrumbsHit::Empty`].
    pub empty_space: Option<Rect>,
    /// Ordered hit-region list. [`Self::hit_test`] walks this from the
    /// start and returns the first containing region.
    pub hit_regions: Vec<(Rect, BreadcrumbsHit)>,
}

impl BreadcrumbsLayout {
    /// Test which region (if any) contains point `(x, y)`. Returns
    /// [`BreadcrumbsHit::Empty`] when no region matches.
    pub fn hit_test(&self, x: f32, y: f32) -> BreadcrumbsHit {
        for (rect, hit) in &self.hit_regions {
            if x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height {
                return *hit;
            }
        }
        BreadcrumbsHit::Empty
    }

    /// The collapsed `…` token's own rect, when one is present this
    /// frame — the anchor [`BreadcrumbsEvent::OverflowClicked`] carries.
    pub fn overflow_bounds(&self) -> Option<Rect> {
        self.tokens
            .iter()
            .find(|t| t.token == BreadcrumbsSubPart::Overflow)
            .map(|t| t.bounds)
    }
}

/// Every addressable sub-part of a resolved [`BreadcrumbsLayout`],
/// paired with the [`crate::interactive::SubTarget`] that names it —
/// backs [`crate::interactive::Interactive::sub_regions`], mirroring
/// [`crate::primitives::tab_bar::tab_bar_sub_regions`].
pub fn breadcrumbs_sub_regions(
    layout: &BreadcrumbsLayout,
) -> Vec<(Rect, crate::interactive::SubTarget)> {
    layout
        .tokens
        .iter()
        .map(|t| (t.bounds, t.token.sub_target()))
        .collect()
}

/// The absolute center of one breadcrumb-bar sub-part in bar `bar` this
/// frame — the point a driver clicks to land on it. Resolves against the
/// frame's painted-layout record ([`crate::primitive::PaintedWidgets`]),
/// which every bar painted through [`crate::DrawsPrimitives::draw_dyn`]
/// registers itself in, the same convention
/// [`crate::primitives::tab_bar::tab_part_center`] uses.
///
/// `None` when `bar` didn't paint this frame, or when the named part
/// isn't on screen this frame (the crumb is hidden behind the `…` token,
/// or there is no `…` token to find).
pub fn breadcrumbs_part_center(bar: &WidgetId, part: BreadcrumbsSubPart) -> Option<(f32, f32)> {
    crate::primitive::painted_sub_center(bar, part.sub_target())
}

impl Breadcrumbs {
    /// Compute the full rendering + hit-test layout for this bar.
    ///
    /// `icon_width(i)` returns the width crumb `i`'s leading icon
    /// reserves (glyph plus a one-space gap), or `0.0` when it has
    /// none. `measure_text(s)` returns the width of an arbitrary string
    /// in the caller's native unit — char-cell counts for TUI, real
    /// font metrics (via [`crate::primitive::LayoutCtx::text_width`])
    /// for a pixel backend. Both share one unit; this method itself is
    /// unit-agnostic, the same convention
    /// [`crate::TabBar::layout`]/[`crate::IconGrid::layout`] follow.
    ///
    /// # Overflow policy
    ///
    /// - The **last crumb is never elided**. If it alone is wider than
    ///   `bar_width`, it is end-truncated with `…` (via
    ///   [`crate::text_util::truncate_with_ellipsis`]) and returned as
    ///   the strip's only token; every other crumb is reported in
    ///   [`BreadcrumbsLayout::hidden`].
    /// - Otherwise, crumbs are greedily kept starting from the last one
    ///   going backward (and, for [`BreadcrumbsOverflow::Middle`], also
    ///   keeping the first crumb and growing inward from the last) while
    ///   they fit; anything left over collapses into one `…` token,
    ///   trimmed further if needed to make room for the `…` itself.
    pub fn layout<F1, F2>(
        &self,
        bar_width: f32,
        bar_height: f32,
        icon_width: F1,
        measure_text: F2,
    ) -> BreadcrumbsLayout
    where
        F1: Fn(usize) -> f32,
        F2: Fn(&str) -> f32,
    {
        if self.crumbs.is_empty() {
            let empty = Rect::new(0.0, 0.0, bar_width.max(0.0), bar_height);
            return BreadcrumbsLayout {
                bar_width,
                bar_height,
                tokens: Vec::new(),
                hidden: Vec::new(),
                empty_space: Some(empty),
                hit_regions: vec![(empty, BreadcrumbsHit::Empty)],
            };
        }

        let last_idx = self.crumbs.len() - 1;
        let crumb_w = |i: usize| icon_width(i) + measure_text(&self.crumbs[i].text);
        let sep_display = self.sep_display();
        let sep_w = measure_text(&sep_display);
        let ellipsis_w = measure_text(ELLIPSIS);

        let last_w = crumb_w(last_idx);
        if last_w > bar_width {
            // The solo crumb alone overflows: end-truncate it rather than
            // dropping it. Every other crumb (if any) is reported hidden.
            let budget = (bar_width - icon_width(last_idx)).max(0.0);
            let (fitted, _) = crate::text_util::truncate_with_ellipsis(
                &self.crumbs[last_idx].text,
                budget,
                &measure_text,
            );
            let bounds = Rect::new(0.0, 0.0, bar_width, bar_height);
            return BreadcrumbsLayout {
                bar_width,
                bar_height,
                tokens: vec![VisibleToken {
                    token: BreadcrumbsSubPart::Crumb(last_idx),
                    bounds,
                    separator_bounds: None,
                    display_text: Some(fitted),
                }],
                hidden: (0..last_idx).collect(),
                empty_space: None,
                hit_regions: vec![(bounds, BreadcrumbsHit::Crumb(last_idx))],
            };
        }

        // Everything fits without collapsing anything — render the full
        // strip plain, under either overflow style. Checking this first
        // (rather than letting `Middle` unconditionally reserve room for
        // `…`) means a strip that just barely fits never collapses a
        // crumb for no reason.
        let total_w = sep_w * last_idx as f32 + (0..=last_idx).map(crumb_w).sum::<f32>();
        if total_w <= bar_width {
            let (tokens, hit_regions, cursor_x) =
                build_plain_tokens(last_idx, sep_w, bar_height, crumb_w);
            let empty_space = if cursor_x < bar_width {
                let r = Rect::new(cursor_x, 0.0, bar_width - cursor_x, bar_height);
                Some(r)
            } else {
                None
            };
            let mut hit_regions = hit_regions;
            if let Some(r) = empty_space {
                hit_regions.push((r, BreadcrumbsHit::Empty));
            }
            return BreadcrumbsLayout {
                bar_width,
                bar_height,
                tokens,
                hidden: Vec::new(),
                empty_space,
                hit_regions,
            };
        }

        let (tokens, hidden, mut hit_regions, cursor_x) = match self.overflow {
            BreadcrumbsOverflow::Left => {
                let (keep_from, show_overflow) =
                    left_anchor_fit(bar_width, last_idx, crumb_w, sep_w, ellipsis_w);
                build_right_anchored_tokens(
                    keep_from,
                    show_overflow,
                    last_idx,
                    sep_w,
                    ellipsis_w,
                    bar_height,
                    crumb_w,
                )
            }
            BreadcrumbsOverflow::Middle => {
                let w0 = crumb_w(0);
                let minimal_middle = w0 + 2.0 * sep_w + ellipsis_w + last_w;
                if last_idx >= 2 && minimal_middle <= bar_width {
                    let mut tokens = Vec::new();
                    let mut hit_regions = Vec::new();
                    let mut cursor_x = 0.0f32;

                    let bounds0 = Rect::new(cursor_x, 0.0, w0, bar_height);
                    cursor_x += w0;
                    tokens.push(VisibleToken {
                        token: BreadcrumbsSubPart::Crumb(0),
                        bounds: bounds0,
                        separator_bounds: None,
                        display_text: None,
                    });
                    hit_regions.push((bounds0, BreadcrumbsHit::Crumb(0)));

                    let reserved = w0 + sep_w + ellipsis_w + sep_w + last_w;
                    let mut budget = (bar_width - reserved).max(0.0);
                    let mut right_from = last_idx;
                    while right_from > 1 {
                        let candidate = right_from - 1;
                        let cost = sep_w + crumb_w(candidate);
                        if cost <= budget {
                            budget -= cost;
                            right_from = candidate;
                        } else {
                            break;
                        }
                    }

                    let hidden: Vec<usize> = if right_from > 1 {
                        (1..right_from).collect()
                    } else {
                        Vec::new()
                    };

                    if !hidden.is_empty() {
                        let sep = Rect::new(cursor_x, 0.0, sep_w, bar_height);
                        cursor_x += sep_w;
                        let bounds = Rect::new(cursor_x, 0.0, ellipsis_w, bar_height);
                        cursor_x += ellipsis_w;
                        tokens.push(VisibleToken {
                            token: BreadcrumbsSubPart::Overflow,
                            bounds,
                            separator_bounds: Some(sep),
                            display_text: None,
                        });
                        hit_regions.push((bounds, BreadcrumbsHit::Overflow));
                    }

                    let start = if hidden.is_empty() { 1 } else { right_from };
                    for idx in start..=last_idx {
                        let sep = Rect::new(cursor_x, 0.0, sep_w, bar_height);
                        cursor_x += sep_w;
                        let w = crumb_w(idx);
                        let bounds = Rect::new(cursor_x, 0.0, w, bar_height);
                        cursor_x += w;
                        tokens.push(VisibleToken {
                            token: BreadcrumbsSubPart::Crumb(idx),
                            bounds,
                            separator_bounds: Some(sep),
                            display_text: None,
                        });
                        hit_regions.push((bounds, BreadcrumbsHit::Crumb(idx)));
                    }
                    (tokens, hidden, hit_regions, cursor_x)
                } else {
                    // Even the minimal "first › … › last" skeleton
                    // doesn't fit (or there's no middle crumb to collapse
                    // at all, e.g. exactly 2 crumbs) — crumb 0 loses its
                    // anchor and degrades into an ordinary hideable
                    // leading crumb, i.e. this collapses to `Left`'s own
                    // algorithm over the full strip.
                    let (keep_from, show_overflow) =
                        left_anchor_fit(bar_width, last_idx, crumb_w, sep_w, ellipsis_w);
                    build_right_anchored_tokens(
                        keep_from,
                        show_overflow,
                        last_idx,
                        sep_w,
                        ellipsis_w,
                        bar_height,
                        crumb_w,
                    )
                }
            }
        };

        let empty_space = if cursor_x < bar_width {
            let r = Rect::new(cursor_x, 0.0, bar_width - cursor_x, bar_height);
            hit_regions.push((r, BreadcrumbsHit::Empty));
            Some(r)
        } else {
            None
        };

        BreadcrumbsLayout {
            bar_width,
            bar_height,
            tokens,
            hidden,
            empty_space,
            hit_regions,
        }
    }

    /// The width crumb `idx`'s leading icon reserves on this ctx's units
    /// (glyph width plus a one-space gap), or `0.0` when it has none —
    /// the `icon_width` closure [`Primitive::layout`] feeds
    /// [`Self::layout`].
    fn icon_width(&self, idx: usize, ctx: &crate::primitive::LayoutCtx) -> f32 {
        match self.crumbs.get(idx).and_then(|c| c.icon.as_ref()) {
            Some(icon) => {
                let glyph = icon.resolve(ctx.nerd_fonts_enabled);
                ctx.text_width(glyph, crate::FontRole::Icon)
                    + ctx.text_width(" ", crate::FontRole::Chrome)
            }
            None => 0.0,
        }
    }

    /// The crumb index the focus ring paints on, or `None` when
    /// [`Self::has_focus`] is unset. Mirrors [`Self::a11y_focus_key`]'s
    /// own resolution: [`Self::focused_index`] when it names a crumb,
    /// else the last crumb — so a sighted keyboard user sees the ring on
    /// the current folder from the first Tab, not only once an arrow key
    /// has moved it.
    fn painted_focus_index(&self) -> Option<usize> {
        if !self.has_focus || self.crumbs.is_empty() {
            return None;
        }
        Some(
            self.focused_index
                .filter(|&i| i < self.crumbs.len())
                .unwrap_or(self.crumbs.len() - 1),
        )
    }

    /// The text painted for `token` — [`VisibleToken::display_text`]
    /// when set, else the crumb's own text, prefixed with its icon glyph
    /// (resolved per `nerd_fonts_enabled`) and a space when it has one.
    /// `…` for [`BreadcrumbsSubPart::Overflow`].
    fn token_display(&self, token: &VisibleToken, nerd_fonts_enabled: bool) -> String {
        match token.token {
            BreadcrumbsSubPart::Overflow => ELLIPSIS.to_string(),
            BreadcrumbsSubPart::Crumb(idx) => {
                let text = token
                    .display_text
                    .clone()
                    .unwrap_or_else(|| self.crumbs[idx].text.clone());
                match self.crumbs.get(idx).and_then(|c| c.icon.as_ref()) {
                    Some(icon) => format!("{} {}", icon.resolve(nerd_fonts_enabled), text),
                    None => text,
                }
            }
        }
    }
}

/// Lay out every crumb `0..=last_idx` plain, with no collapsing and no
/// `…` token — the shape [`Breadcrumbs::layout`] returns once it has
/// confirmed the whole strip fits `bar_width` as is. Returns the tokens,
/// their hit regions, and the cursor position after the last one.
fn build_plain_tokens<F: Fn(usize) -> f32>(
    last_idx: usize,
    sep_w: f32,
    bar_height: f32,
    crumb_w: F,
) -> (Vec<VisibleToken>, Vec<(Rect, BreadcrumbsHit)>, f32) {
    let mut tokens = Vec::new();
    let mut hit_regions = Vec::new();
    let mut cursor_x = 0.0f32;
    for idx in 0..=last_idx {
        let separator_bounds = if idx == 0 {
            None
        } else {
            let r = Rect::new(cursor_x, 0.0, sep_w, bar_height);
            cursor_x += sep_w;
            Some(r)
        };
        let w = crumb_w(idx);
        let bounds = Rect::new(cursor_x, 0.0, w, bar_height);
        cursor_x += w;
        tokens.push(VisibleToken {
            token: BreadcrumbsSubPart::Crumb(idx),
            bounds,
            separator_bounds,
            display_text: None,
        });
        hit_regions.push((bounds, BreadcrumbsHit::Crumb(idx)));
    }
    (tokens, hit_regions, cursor_x)
}

/// Compute the right-anchored overflow split [`BreadcrumbsOverflow::Left`]
/// collapses to, and which [`BreadcrumbsOverflow::Middle`] degrades to
/// once its own two-anchor skeleton can't fit `bar_width` either: crumbs
/// `0..keep_from` collapse (or vanish outright), crumbs
/// `keep_from..=last_idx` are kept verbatim.
///
/// Returns `(keep_from, show_overflow)`. `show_overflow` is `false` only
/// when `keep_from == last_idx` and even "`…` › last" doesn't fit
/// alongside the last crumb — the last crumb is never elided, so the
/// `…` token is dropped instead, with no on-screen trace of the crumbs
/// it would have named.
fn left_anchor_fit<F: Fn(usize) -> f32>(
    bar_width: f32,
    last_idx: usize,
    crumb_w: F,
    sep_w: f32,
    ellipsis_w: f32,
) -> (usize, bool) {
    let last_w = crumb_w(last_idx);
    let mut keep_from = last_idx;
    let mut used = last_w;
    while keep_from > 0 {
        let candidate = keep_from - 1;
        let add = sep_w + crumb_w(candidate);
        if used + add <= bar_width {
            used += add;
            keep_from = candidate;
        } else {
            break;
        }
    }

    let mut show_overflow = keep_from > 0;
    if show_overflow {
        while keep_from < last_idx && used + sep_w + ellipsis_w > bar_width {
            used -= sep_w + crumb_w(keep_from);
            keep_from += 1;
        }
        if used + sep_w + ellipsis_w > bar_width {
            // Only the last crumb remains and there still isn't room
            // for "`…` › last" alongside it — drop the `…` token rather
            // than lose the last crumb, which `last_w <= bar_width`
            // (checked by `Breadcrumbs::layout`'s caller) guarantees fits
            // on its own.
            show_overflow = false;
        }
    }
    (keep_from, show_overflow)
}

/// The tokens, hidden-index list, hit regions and final cursor position
/// [`build_right_anchored_tokens`] resolves — the same four values
/// [`Breadcrumbs::layout`]'s overflow match arms each produce.
type OverflowLayout = (
    Vec<VisibleToken>,
    Vec<usize>,
    Vec<(Rect, BreadcrumbsHit)>,
    f32,
);

/// Build the tokens, hit regions and hidden-index list [`left_anchor_fit`]
/// resolved to: an optional `…` token for `0..keep_from` when
/// `show_overflow` is set, followed by crumbs `keep_from..=last_idx`
/// verbatim.
fn build_right_anchored_tokens<F: Fn(usize) -> f32>(
    keep_from: usize,
    show_overflow: bool,
    last_idx: usize,
    sep_w: f32,
    ellipsis_w: f32,
    bar_height: f32,
    crumb_w: F,
) -> OverflowLayout {
    let mut tokens = Vec::new();
    let mut hit_regions = Vec::new();
    let mut cursor_x = 0.0f32;
    let hidden: Vec<usize> = (0..keep_from).collect();
    if show_overflow {
        let bounds = Rect::new(cursor_x, 0.0, ellipsis_w, bar_height);
        tokens.push(VisibleToken {
            token: BreadcrumbsSubPart::Overflow,
            bounds,
            separator_bounds: None,
            display_text: None,
        });
        hit_regions.push((bounds, BreadcrumbsHit::Overflow));
        cursor_x += ellipsis_w;
    }
    for idx in keep_from..=last_idx {
        let separator_bounds = if idx == keep_from && !show_overflow {
            None
        } else {
            let r = Rect::new(cursor_x, 0.0, sep_w, bar_height);
            cursor_x += sep_w;
            Some(r)
        };
        let w = crumb_w(idx);
        let bounds = Rect::new(cursor_x, 0.0, w, bar_height);
        cursor_x += w;
        tokens.push(VisibleToken {
            token: BreadcrumbsSubPart::Crumb(idx),
            bounds,
            separator_bounds,
            display_text: None,
        });
        hit_regions.push((bounds, BreadcrumbsHit::Crumb(idx)));
    }
    (tokens, hidden, hit_regions, cursor_x)
}

/// Events a [`Breadcrumbs`] bar's [`Interactive::handle`] can produce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum BreadcrumbsEvent {
    /// A crumb was clicked (or activated via Enter/Space while focused).
    CrumbClicked { index: usize },
    /// The collapsed `…` token was clicked. `hidden` is the collapsed
    /// indices into [`Breadcrumbs::crumbs`]; `anchor` is the token's own
    /// rect, in the bar's local space, for the host to open a menu of
    /// the hidden crumbs against.
    OverflowClicked { hidden: Vec<usize>, anchor: Rect },
    /// A click landed on the bar's empty trailing space — the host
    /// should swap in a text field for "Go to Folder".
    EditRequested,
    /// A right-click landed on a crumb — the host should open an
    /// Explorer-style sibling menu for it. `position` is in the same
    /// local space the routed pointer event carried.
    CrumbMenuRequested { index: usize, position: Point },
    /// Left/Right/Home/End moved the keyboard-focused crumb. The host
    /// threads `index` back onto the next frame's
    /// [`Breadcrumbs::focused_index`] to keep the focus ring in step.
    FocusMoved { index: usize },
}

impl crate::interactive::WidgetAction for BreadcrumbsEvent {
    fn into_ui_event(self, id: WidgetId) -> crate::UiEvent {
        crate::UiEvent::Breadcrumbs(id, self)
    }
}

/// [`crate::interactive::Interactive::State`] for [`Breadcrumbs`]: just
/// the keyboard-focused crumb, the same shape
/// [`crate::primitives::tab_bar::TabBarState::focused_index`] is for a
/// `TabBar`.
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BreadcrumbsState {
    /// The crumb Left/Right/Home/End last moved keyboard focus to.
    /// `None` until the first arrow press, in which case Left/Right
    /// moves relative to the last crumb (the natural starting point: the
    /// current folder).
    pub focused_index: Option<usize>,
}

// ── Accessibility ───────────────────────────────────────────────────

impl crate::a11y::A11yPrimitive for Breadcrumbs {
    fn a11y_info(&self) -> crate::a11y::A11yInfo {
        crate::a11y::A11yInfo::new().with_role(crate::a11y::A11yRole::List)
    }

    fn a11y_children(&self) -> Vec<crate::a11y::A11yChild> {
        let set_size = self.crumbs.len() as u32;
        self.crumbs
            .iter()
            .enumerate()
            .map(|(idx, crumb)| {
                let info = crate::a11y::A11yInfo::new()
                    .with_role(crate::a11y::A11yRole::ListItem)
                    .with_position_in_set(idx as u32 + 1)
                    .with_set_size(set_size)
                    .with_label(crumb.text.clone());
                crate::a11y::A11yChild::new(format!("crumb.{idx}"), info)
            })
            .collect()
    }

    fn a11y_focus_key(&self) -> Option<String> {
        if !self.has_focus || self.crumbs.is_empty() {
            return None;
        }
        let idx = self
            .focused_index
            .filter(|&i| i < self.crumbs.len())
            .unwrap_or(self.crumbs.len() - 1);
        Some(format!("crumb.{idx}"))
    }
}

// ── `crate::primitive::Primitive` impl ──────────────────────────────

/// A translated copy of `local` (in [`BreadcrumbsLayout`]'s own
/// bar-relative space) into absolute `area`-relative space — the one
/// helper every paint call site below uses, so a token's painted rect
/// and its hit-tested rect are always built from the same
/// `BreadcrumbsLayout` value.
fn translate(area: Rect, local: Rect) -> Rect {
    Rect::new(
        area.x + local.x,
        area.y + local.y,
        local.width,
        local.height,
    )
}

/// Intersect `rect` (already in `area`-relative absolute space) with
/// `area` itself, or `None` when they don't overlap at all.
///
/// [`Breadcrumbs::layout`] never resolves a token past `bar_width`, so
/// this is a defensive clamp rather than something normal layouts rely
/// on: [`crate::CellSurface`] has no clip-region concept of its own, so
/// without this a token whose rect (through a future bug, or float
/// rounding at the very edge) strayed past `area`'s right edge would
/// paint straight over whatever widget the host placed next to this bar.
#[cfg(feature = "tui")]
fn clip_to_area(area: Rect, rect: Rect) -> Option<Rect> {
    let x0 = rect.x.max(area.x);
    let y0 = rect.y.max(area.y);
    let x1 = (rect.x + rect.width).min(area.x + area.width);
    let y1 = (rect.y + rect.height).min(area.y + area.height);
    if x1 > x0 && y1 > y0 {
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    } else {
        None
    }
}

/// [`crate::primitive::Primitive::Layout`] for [`Breadcrumbs`] — the
/// bar-local [`BreadcrumbsLayout`] paired with the absolute area it was
/// resolved for, mirroring [`crate::primitives::icon_grid::IconGridPrimitiveLayout`]'s
/// shape.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct BreadcrumbsPrimitiveLayout {
    /// Absolute area [`Breadcrumbs::layout`] was called with.
    pub area: Rect,
    /// Nerd-Font toggle resolved from the
    /// [`crate::primitive::LayoutCtx`] [`Primitive::layout`] was called
    /// with.
    pub nerd_fonts_enabled: bool,
    /// The bar-local layout itself.
    pub layout: BreadcrumbsLayout,
}

impl BreadcrumbsPrimitiveLayout {
    /// Hit-test at an absolute `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32) -> BreadcrumbsHit {
        self.layout.hit_test(x - self.area.x, y - self.area.y)
    }
}

/// The pointer-driven slice of a bar's paint state, decoded from a
/// [`crate::PaintEnv`]'s hover and press for this bar — the same
/// `TabPointer`-shaped helper
/// [`crate::primitives::tab_bar`]'s own module keeps private to itself.
struct BreadcrumbsPointer {
    hovered: Option<BreadcrumbsSubPart>,
    pressed: Option<BreadcrumbsSubPart>,
}

impl BreadcrumbsPointer {
    fn from_env(bar: &Breadcrumbs, env: &crate::PaintEnv) -> Self {
        Self {
            hovered: env
                .hovered_sub(&bar.id)
                .and_then(BreadcrumbsSubPart::from_sub_target),
            pressed: env
                .pressed_sub(&bar.id)
                .and_then(BreadcrumbsSubPart::from_sub_target),
        }
    }
}

impl crate::primitive::Primitive for Breadcrumbs {
    type Layout = BreadcrumbsPrimitiveLayout;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// One row tall; no natural width — the bar fills whatever width a
    /// container gives it.
    fn measure(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        _avail: crate::primitive::Size,
    ) -> crate::NaturalSize {
        crate::NaturalSize::new(None, Some(ctx.line_height.max(1.0)))
    }

    fn layout(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> Self::Layout {
        let area = match ctx.units() {
            crate::primitive::Units::Cells => crate::primitive::cell_grid_rect(rect),
            _ => rect,
        };
        let nerd_fonts_enabled = ctx.nerd_fonts_enabled;
        let layout = self.layout(
            area.width,
            area.height,
            |i| self.icon_width(i, ctx),
            |s| ctx.text_width(s, crate::FontRole::Chrome),
        );
        BreadcrumbsPrimitiveLayout {
            area,
            nerd_fonts_enabled,
            layout,
        }
    }

    /// Theme colours only — background wash plus hover/pressed tint per
    /// token, a focus ring on the keyboard-focused crumb, no explicit
    /// per-segment colours (unlike the `status_bar`-built address bar
    /// this primitive replaces for quadrafiles).
    fn paint(
        &self,
        layout: &Self::Layout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        let theme = env.theme();
        let style = env.style();
        let pointer = BreadcrumbsPointer::from_env(self, env);
        surface.surface_push_clip(layout.area);
        surface.surface_fill_rect(layout.area, theme.surface_bg);

        let sep_text = self.sep_display();
        let painted_focus = self.painted_focus_index();
        for token in &layout.layout.tokens {
            let bounds = translate(layout.area, token.bounds);
            if let Some(sep) = token.separator_bounds {
                surface.surface_draw_text_run(
                    translate(layout.area, sep),
                    &sep_text,
                    theme.muted_fg,
                );
            }
            let hovered = pointer.hovered == Some(token.token);
            let pressed = pointer.pressed == Some(token.token);
            let focused_ring =
                matches!(token.token, BreadcrumbsSubPart::Crumb(i) if Some(i) == painted_focus);
            if pressed || hovered {
                let bg = if pressed {
                    theme.list_pressed_bg(theme.surface_bg)
                } else {
                    theme.list_hover_bg(theme.surface_bg)
                };
                surface.surface_fill_rect(bounds, bg);
            }
            let text = self.token_display(token, layout.nerd_fonts_enabled);
            surface.surface_draw_text_run(bounds, &text, theme.surface_fg);
            if focused_ring {
                surface.surface_stroke_rect(
                    bounds,
                    theme.focus_ring_color(),
                    style.focus_ring_width,
                );
            }
        }
        surface.surface_pop_clip();
    }

    /// Paints directly onto the TUI cell buffer — this primitive's one
    /// and only cell-grid rasteriser, the same shape
    /// [`crate::IconGrid`]'s `paint_cells` impl is its own.
    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &Self::Layout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        use crate::cell_surface::{draw_text_row, solid_style};

        let theme = env.theme();
        let area = layout.area;
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }
        let bg = theme.surface_bg;
        let fg = theme.surface_fg;
        cells.fill(area, solid_style(fg, bg));

        let pointer = BreadcrumbsPointer::from_env(self, env);
        let sep_text = self.sep_display();
        let painted_focus = self.painted_focus_index();
        for token in &layout.layout.tokens {
            let Some(bounds) = clip_to_area(area, translate(area, token.bounds)) else {
                continue;
            };
            if bounds.width <= 0.0 {
                continue;
            }
            if let Some(sep) = token.separator_bounds {
                if let Some(sep) = clip_to_area(area, translate(area, sep)) {
                    draw_text_row(cells, sep, &sep_text, solid_style(theme.muted_fg, bg));
                }
            }
            let hovered = pointer.hovered == Some(token.token);
            let pressed = pointer.pressed == Some(token.token);
            let focused_ring =
                matches!(token.token, BreadcrumbsSubPart::Crumb(i) if Some(i) == painted_focus);
            let row_bg = if pressed {
                theme.list_pressed_bg(bg)
            } else if hovered {
                theme.list_hover_bg(bg)
            } else {
                bg
            };
            let mut cell_style = solid_style(fg, row_bg);
            cell_style.reverse = focused_ring;
            cells.fill(bounds, cell_style);
            let text = self.token_display(token, layout.nerd_fonts_enabled);
            draw_text_row(cells, bounds, &text, cell_style);
        }
    }
}

impl crate::interactive::Interactive for Breadcrumbs {
    type State = BreadcrumbsState;
    type Action = BreadcrumbsEvent;

    /// One focus stop as a whole. [`crate::interactive::FocusSpec::None`]
    /// for an empty bar — there is no crumb for keyboard focus to land on.
    fn focus(&self) -> crate::interactive::FocusSpec {
        if self.crumbs.is_empty() {
            crate::interactive::FocusSpec::None
        } else {
            crate::interactive::FocusSpec::Stop
        }
    }

    fn sub_regions(&self, layout: &Self::Layout) -> Vec<(Rect, crate::interactive::SubTarget)> {
        breadcrumbs_sub_regions(&layout.layout)
    }

    fn a11y_actions(&self, _state: &BreadcrumbsState) -> Vec<crate::a11y::A11yAction> {
        if self.crumbs.is_empty() {
            Vec::new()
        } else {
            vec![
                crate::a11y::A11yAction::Focus,
                crate::a11y::A11yAction::Click,
            ]
        }
    }

    fn handle(
        &self,
        state: &mut BreadcrumbsState,
        event: &crate::interactive::RoutedEvent,
        layout: &Self::Layout,
        cx: &mut crate::interactive::EventCx,
    ) -> Handled<BreadcrumbsEvent> {
        use crate::interactive::{PointerKind, RoutedEvent};
        use crate::MouseButton;

        match event {
            RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Left),
                local,
                ..
            } => match layout.layout.hit_test(local.x, local.y) {
                BreadcrumbsHit::Crumb(index) => {
                    cx.request_focus(None);
                    state.focused_index = Some(index);
                    Handled::Event(BreadcrumbsEvent::CrumbClicked { index })
                }
                BreadcrumbsHit::Overflow => {
                    cx.request_focus(None);
                    let anchor = layout
                        .layout
                        .overflow_bounds()
                        .unwrap_or(Rect::new(local.x, local.y, 0.0, 0.0));
                    Handled::Event(BreadcrumbsEvent::OverflowClicked {
                        hidden: layout.layout.hidden.clone(),
                        anchor,
                    })
                }
                BreadcrumbsHit::Empty => {
                    cx.request_focus(None);
                    Handled::Event(BreadcrumbsEvent::EditRequested)
                }
            },
            RoutedEvent::Pointer {
                kind: PointerKind::Down(MouseButton::Right),
                local,
                ..
            } => match layout.layout.hit_test(local.x, local.y) {
                BreadcrumbsHit::Crumb(index) => {
                    Handled::Event(BreadcrumbsEvent::CrumbMenuRequested {
                        index,
                        position: *local,
                    })
                }
                _ => Handled::Ignored,
            },
            RoutedEvent::Key(key) => self.handle_key_routed(state, &key.key),
            RoutedEvent::Action(crate::a11y::A11yAction::Click) => {
                if self.crumbs.is_empty() {
                    Handled::Ignored
                } else {
                    let idx = state
                        .focused_index
                        .or(self.focused_index)
                        .filter(|&i| i < self.crumbs.len())
                        .unwrap_or(self.crumbs.len() - 1);
                    Handled::Event(BreadcrumbsEvent::CrumbClicked { index: idx })
                }
            }
            RoutedEvent::Action(crate::a11y::A11yAction::Focus) => {
                cx.request_focus(None);
                Handled::Consumed
            }
            _ => Handled::Ignored,
        }
    }
}

impl Breadcrumbs {
    /// Dispatch one keystroke against live [`BreadcrumbsState`]: Left/
    /// Right move the focused crumb (starting from the last one the
    /// first time either is pressed), Home/End jump to the ends, Enter/
    /// Space activate the focused crumb. Every other key is ignored —
    /// there is no raw-key passthrough event for this widget, unlike
    /// [`crate::primitives::tab_bar::TabBar`]'s `KeyPressed`.
    fn handle_key_routed(
        &self,
        state: &mut BreadcrumbsState,
        key: &crate::event::Key,
    ) -> Handled<BreadcrumbsEvent> {
        use crate::event::{Key, NamedKey};

        if self.crumbs.is_empty() {
            return Handled::Ignored;
        }
        let last = self.crumbs.len() - 1;
        let focused = state.focused_index.or(self.focused_index);
        match key {
            Key::Named(NamedKey::Left) => {
                let next = focused.unwrap_or(last).saturating_sub(1);
                state.focused_index = Some(next);
                Handled::Event(BreadcrumbsEvent::FocusMoved { index: next })
            }
            Key::Named(NamedKey::Right) => {
                let next = (focused.unwrap_or(last) + 1).min(last);
                state.focused_index = Some(next);
                Handled::Event(BreadcrumbsEvent::FocusMoved { index: next })
            }
            Key::Named(NamedKey::Home) => {
                state.focused_index = Some(0);
                Handled::Event(BreadcrumbsEvent::FocusMoved { index: 0 })
            }
            Key::Named(NamedKey::End) => {
                state.focused_index = Some(last);
                Handled::Event(BreadcrumbsEvent::FocusMoved { index: last })
            }
            Key::Named(NamedKey::Enter) | Key::Char(' ') => {
                let index = focused.unwrap_or(last);
                Handled::Event(BreadcrumbsEvent::CrumbClicked { index })
            }
            _ => Handled::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crumbs(letters: &[&str]) -> Vec<Crumb> {
        letters.iter().map(|s| Crumb::new(*s)).collect()
    }

    fn bar(letters: &[&str]) -> Breadcrumbs {
        Breadcrumbs::new(WidgetId::new("bar"), crumbs(letters))
    }

    /// The measurer the acceptance scenario is written against: any
    /// single-letter crumb text measures `10.0`, the padded separator
    /// `" › "` measures `3.0`, and the ellipsis measures `1.0` — chosen
    /// so the 30-cell, 8-crumb scenario collapses to exactly three
    /// tokens, matching the issue's worked example byte for byte.
    fn measure_text(s: &str) -> f32 {
        match s {
            "…" => 1.0,
            " › " => 3.0,
            other => other.chars().count() as f32 * 10.0,
        }
    }

    fn no_icon(_idx: usize) -> f32 {
        0.0
    }

    // ── layout: acceptance scenarios ────────────────────────────────

    #[test]
    fn eight_crumbs_in_30_cells_collapse_to_ellipsis_g_h() {
        let b = bar(&["a", "b", "c", "d", "e", "f", "g", "h"]);
        let layout = b.layout(30.0, 1.0, no_icon, measure_text);

        assert_eq!(layout.hidden, vec![0, 1, 2, 3, 4, 5]);
        let rendered: Vec<String> = layout
            .tokens
            .iter()
            .map(|t| b.token_display(t, false))
            .collect();
        assert_eq!(rendered, vec!["…", "g", "h"]);

        // `h` (the last crumb) is complete — no truncation applied.
        let last = layout.tokens.last().unwrap();
        assert_eq!(last.token, BreadcrumbsSubPart::Crumb(7));
        assert!(last.display_text.is_none());
    }

    #[test]
    fn middle_overflow_keeps_the_first_and_last_crumbs() {
        let b = bar(&["a", "b", "c", "d", "e", "f", "g", "h"])
            .with_overflow(BreadcrumbsOverflow::Middle);
        let layout = b.layout(30.0, 1.0, no_icon, measure_text);

        let visible: Vec<BreadcrumbsSubPart> = layout.tokens.iter().map(|t| t.token).collect();
        assert_eq!(visible.first(), Some(&BreadcrumbsSubPart::Crumb(0)));
        assert_eq!(visible.last(), Some(&BreadcrumbsSubPart::Crumb(7)));
        assert!(
            visible.contains(&BreadcrumbsSubPart::Overflow),
            "the middle crumbs don't all fit in 30 cells, so some collapse: {visible:?}"
        );
        assert!(!layout.hidden.is_empty());
        assert!(layout.hidden.iter().all(|&i| i > 0 && i < 7));
    }

    /// A one-cell-per-char measurer — the shape most of the "does this
    /// actually fit" regression tests below reason about explicitly,
    /// unlike [`measure_text`]'s scaled-up acceptance-scenario numbers.
    fn char_cells(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn middle_overflow_with_a_wide_first_crumb_never_pushes_the_last_crumb_off_the_bar() {
        // Crumb 0 alone (24 cells) is already wider than the 15-cell
        // bar, so the two-anchor `Middle` skeleton ("first › … › last")
        // can never fit either — it must degrade to `Left`'s own
        // collapse instead of blindly placing crumb 0 at full width and
        // leaving `src` laid out past the bar's right edge.
        let b = bar(&["a-long-first-folder-name", "x", "src"])
            .with_overflow(BreadcrumbsOverflow::Middle);
        let layout = b.layout(15.0, 1.0, no_icon, char_cells);

        let last = layout.tokens.last().expect("at least one token");
        assert_eq!(
            last.token,
            BreadcrumbsSubPart::Crumb(2),
            "`src` is never elided"
        );
        assert!(last.bounds.x + last.bounds.width <= 15.0 + f32::EPSILON);
        assert!(layout.hidden.contains(&0), "the wide first crumb collapses");
    }

    #[test]
    fn middle_overflow_with_exactly_two_crumbs_degrades_to_left() {
        // `Middle`'s anchor-both-ends algorithm needs a middle crumb to
        // collapse; with only 2 crumbs there is none, so this must
        // behave exactly like `Left` rather than laying the pair out
        // unconditionally and overflowing the bar.
        let b = bar(&["aaaaaaaaaa", "b"]).with_overflow(BreadcrumbsOverflow::Middle);

        // Wide enough for `… › b` (1 + 3 + 1 == 5) but not for both
        // crumbs together.
        let layout = b.layout(5.0, 1.0, no_icon, char_cells);
        assert_eq!(layout.hidden, vec![0]);
        let rendered: Vec<BreadcrumbsSubPart> = layout.tokens.iter().map(|t| t.token).collect();
        assert_eq!(
            rendered,
            vec![BreadcrumbsSubPart::Overflow, BreadcrumbsSubPart::Crumb(1)]
        );

        // Too narrow even for `… › b` — the `…` token itself must be
        // the one dropped, not `b`.
        let layout = b.layout(3.0, 1.0, no_icon, char_cells);
        assert_eq!(layout.tokens.len(), 1);
        assert_eq!(layout.tokens[0].token, BreadcrumbsSubPart::Crumb(1));
        assert_eq!(layout.hidden, vec![0]);
    }

    #[test]
    fn left_overflow_drops_the_ellipsis_when_it_cannot_fit_beside_the_last_crumb() {
        // The last crumb (4 cells) fits the 7-cell bar on its own, but
        // "`…` › last" needs 8 (1 + 3 + 4) — one more than the bar has.
        // The last crumb must still be the only thing shown; the `…`
        // marker is dropped rather than clipping or hiding `last`.
        let b = bar(&["firstfirstfirstfirst", "last"]);
        let layout = b.layout(7.0, 1.0, no_icon, char_cells);

        assert_eq!(layout.tokens.len(), 1);
        let token = &layout.tokens[0];
        assert_eq!(token.token, BreadcrumbsSubPart::Crumb(1));
        assert!(
            token.display_text.is_none(),
            "`last` is shown whole, not truncated"
        );
        assert_eq!(token.separator_bounds, None);
        assert_eq!(layout.hidden, vec![0]);
        assert!(!layout
            .tokens
            .iter()
            .any(|t| t.token == BreadcrumbsSubPart::Overflow));
    }

    #[test]
    fn a_single_crumb_wider_than_the_bar_is_end_truncated_not_dropped() {
        let b = bar(&["a-very-long-folder-name-indeed"]);
        let layout = b.layout(10.0, 1.0, no_icon, |s| s.chars().count() as f32);

        assert_eq!(layout.tokens.len(), 1);
        let token = &layout.tokens[0];
        assert_eq!(token.token, BreadcrumbsSubPart::Crumb(0));
        let text = token.display_text.as_ref().expect("truncated");
        assert!(text.ends_with('…'));
        assert!(text.chars().count() as f32 <= 10.0);
        assert!(!text.is_empty());
    }

    #[test]
    fn a_single_crumb_within_two_overflows_truncated() {
        let b = bar(&["short", "a-very-long-folder-name-indeed"]);
        let layout = b.layout(10.0, 1.0, no_icon, |s| s.chars().count() as f32);

        // The last crumb alone is still wider than the bar, so it is the
        // only token shown — "short" is reported hidden, not dropped
        // silently.
        assert_eq!(layout.tokens.len(), 1);
        assert_eq!(layout.tokens[0].token, BreadcrumbsSubPart::Crumb(1));
        assert_eq!(layout.hidden, vec![0]);
    }

    #[test]
    fn hit_rects_equal_paint_rects() {
        let b = bar(&["a", "b", "c", "d", "e", "f", "g", "h"]);
        let layout = b.layout(30.0, 1.0, no_icon, measure_text);

        for token in &layout.tokens {
            let hit = layout.hit_test(
                token.bounds.x + token.bounds.width / 2.0,
                token.bounds.y + token.bounds.height / 2.0,
            );
            let expected = match token.token {
                BreadcrumbsSubPart::Crumb(i) => BreadcrumbsHit::Crumb(i),
                BreadcrumbsSubPart::Overflow => BreadcrumbsHit::Overflow,
            };
            assert_eq!(
                hit, expected,
                "token {:?} bounds {:?}",
                token.token, token.bounds
            );
        }
    }

    #[test]
    fn empty_space_after_the_last_token_is_hit_tested_as_empty() {
        let b = bar(&["a"]);
        let layout = b.layout(30.0, 1.0, no_icon, measure_text);
        let empty = layout.empty_space.expect("trailing space");
        assert_eq!(layout.hit_test(empty.x + 1.0, 0.0), BreadcrumbsHit::Empty);
    }

    #[test]
    fn an_empty_bar_is_all_empty_space() {
        let b = bar(&[]);
        let layout = b.layout(30.0, 1.0, no_icon, measure_text);
        assert!(layout.tokens.is_empty());
        assert_eq!(layout.hit_test(5.0, 0.0), BreadcrumbsHit::Empty);
    }

    #[test]
    fn everything_fitting_has_no_overflow_token() {
        let b = bar(&["a", "b"]);
        let layout = b.layout(100.0, 1.0, no_icon, measure_text);
        assert!(layout.hidden.is_empty());
        assert!(!layout
            .tokens
            .iter()
            .any(|t| t.token == BreadcrumbsSubPart::Overflow));
        assert_eq!(layout.tokens[0].separator_bounds, None);
        assert!(layout.tokens[1].separator_bounds.is_some());
    }

    // ── serde ────────────────────────────────────────────────────────

    #[test]
    fn breadcrumbs_roundtrip_serde() {
        let b = bar(&["a", "b", "c"]);
        let json = serde_json::to_string(&b).unwrap();
        let back: Breadcrumbs = serde_json::from_str(&json).unwrap();
        assert_eq!(b, back);
    }

    #[test]
    fn default_separator_is_the_chevron() {
        assert_eq!(Breadcrumbs::default().separator, "›");
        let decoded: Breadcrumbs = serde_json::from_value(serde_json::json!({
            "id": "bar",
            "crumbs": [],
        }))
        .unwrap();
        assert_eq!(decoded.separator, "›");
        assert_eq!(decoded.overflow, BreadcrumbsOverflow::Left);
    }

    // ── a11y ─────────────────────────────────────────────────────────

    #[test]
    fn a11y_children_cover_every_crumb() {
        use crate::a11y::A11yPrimitive;
        let b = bar(&["a", "b", "c"]);
        let children = b.a11y_children();
        assert_eq!(children.len(), 3);
    }

    #[test]
    fn a11y_focus_key_defaults_to_the_last_crumb() {
        use crate::a11y::A11yPrimitive;
        let mut b = bar(&["a", "b", "c"]);
        b.has_focus = true;
        assert_eq!(b.a11y_focus_key(), Some("crumb.2".to_string()));
        b.focused_index = Some(0);
        assert_eq!(b.a11y_focus_key(), Some("crumb.0".to_string()));
    }

    #[test]
    fn painted_focus_index_matches_a11y_focus_key() {
        // A sighted keyboard user sees the ring on the current folder
        // from the first Tab, not only once an arrow key has set
        // `focused_index` explicitly -- the same default
        // `a11y_focus_key` resolves to.
        let mut b = bar(&["a", "b", "c"]);
        assert_eq!(b.painted_focus_index(), None, "unfocused bar has no ring");
        b.has_focus = true;
        assert_eq!(b.painted_focus_index(), Some(2));
        b.focused_index = Some(0);
        assert_eq!(b.painted_focus_index(), Some(0));
    }

    // ── `Interactive` ────────────────────────────────────────────────

    mod interactive_tests {
        use super::*;
        use crate::interactive::{EventHost, Interactive, KeyEvent, PointerKind, RoutedEvent};
        use crate::primitive::Primitive;
        use crate::primitive::Units;
        use crate::{MouseButton, PointerShape};

        #[derive(Debug, Default)]
        struct MockHost {
            focus_requests: u32,
        }

        impl EventHost for MockHost {
            fn is_focused(
                &self,
                _id: &WidgetId,
                _sub: Option<crate::interactive::SubTarget>,
            ) -> bool {
                false
            }
            fn request_focus(
                &mut self,
                _id: &WidgetId,
                _sub: Option<crate::interactive::SubTarget>,
            ) {
                self.focus_requests += 1;
            }
            fn capture_pointer(&mut self, _id: &WidgetId) {}
            fn release_pointer(&mut self) {}
            fn set_cursor(&mut self, _cursor: PointerShape) {}
            fn request_redraw(&mut self) {}
            fn emit(&mut self, _event: crate::UiEvent) {}
            fn units(&self) -> Units {
                Units::Cells
            }
        }

        fn layout_for(b: &Breadcrumbs, width: f32) -> BreadcrumbsPrimitiveLayout {
            let ctx = crate::primitive::LayoutCtx::new(1.0, 1.0, false);
            Primitive::layout(b, &ctx, Rect::new(0.0, 0.0, width, 1.0))
        }

        fn click(
            b: &Breadcrumbs,
            state: &mut BreadcrumbsState,
            layout: &BreadcrumbsPrimitiveLayout,
            x: f32,
            button: MouseButton,
        ) -> Handled<BreadcrumbsEvent> {
            let mut host = MockHost::default();
            let event = RoutedEvent::Pointer {
                kind: PointerKind::Down(button),
                sub: None,
                local: crate::event::Point::new(x, 0.0),
                mods: Default::default(),
            };
            let mut cx = crate::interactive::EventCx::new(b.id, &mut host);
            b.handle(state, &event, layout, &mut cx)
        }

        #[test]
        fn clicking_a_crumb_emits_crumb_clicked() {
            let b = bar(&["a", "b", "c", "d", "e", "f", "g", "h"]);
            let layout = layout_for(&b, 30.0);
            // All 8 crumbs fit in 30 cells, so `g` is simply the
            // seventh of eight visible tokens -- locate it via the
            // resolved layout rather than a hardcoded coordinate.
            let g = layout
                .layout
                .tokens
                .iter()
                .find(|t| t.token == BreadcrumbsSubPart::Crumb(6))
                .expect("g is visible");
            let x = g.bounds.x + 0.5;
            let mut state = BreadcrumbsState::default();
            assert_eq!(
                click(&b, &mut state, &layout, x, MouseButton::Left),
                Handled::Event(BreadcrumbsEvent::CrumbClicked { index: 6 })
            );
        }

        #[test]
        fn clicking_the_overflow_token_emits_overflow_clicked_with_hidden_indices() {
            let b = bar(&["a", "b", "c", "d", "e", "f", "g", "h"]);
            // Narrow enough, at the real `LayoutCtx`'s 1-cell-per-char
            // measure, that only the ellipsis plus `g`/`h` fit: `…` (1)
            // + ` › ` (3) + `g` (1) + ` › ` (3) + `h` (1) == 9.
            let layout = layout_for(&b, 9.0);
            let overflow = layout.layout.overflow_bounds().expect("overflow present");
            let mut state = BreadcrumbsState::default();
            let event = click(&b, &mut state, &layout, overflow.x + 0.5, MouseButton::Left);
            match event {
                Handled::Event(BreadcrumbsEvent::OverflowClicked { hidden, .. }) => {
                    assert_eq!(hidden, vec![0, 1, 2, 3, 4, 5]);
                }
                other => panic!("expected OverflowClicked, got {other:?}"),
            }
        }

        #[test]
        fn clicking_empty_space_emits_edit_requested() {
            let b = bar(&["a"]);
            let layout = layout_for(&b, 30.0);
            let empty = layout.layout.empty_space.expect("trailing space");
            let mut state = BreadcrumbsState::default();
            assert_eq!(
                click(&b, &mut state, &layout, empty.x + 1.0, MouseButton::Left),
                Handled::Event(BreadcrumbsEvent::EditRequested)
            );
        }

        #[test]
        fn right_clicking_a_crumb_emits_crumb_menu_requested() {
            let b = bar(&["a", "b", "c"]);
            let layout = layout_for(&b, 100.0);
            let a = layout.layout.tokens.first().expect("a is visible");
            let x = a.bounds.x + 0.5;
            let mut state = BreadcrumbsState::default();
            match click(&b, &mut state, &layout, x, MouseButton::Right) {
                Handled::Event(BreadcrumbsEvent::CrumbMenuRequested { index, .. }) => {
                    assert_eq!(index, 0);
                }
                other => panic!("expected CrumbMenuRequested, got {other:?}"),
            }
        }

        #[test]
        fn focus_left_left_enter_activates_two_crumbs_left_of_the_last() {
            let b = bar(&["a", "b", "c", "d", "e", "f", "g", "h"]);
            let layout = layout_for(&b, 30.0);
            let mut state = BreadcrumbsState::default();
            let mut host = MockHost::default();
            let mut cx = crate::interactive::EventCx::new(b.id, &mut host);

            let key = |k: crate::event::Key| {
                RoutedEvent::Key(KeyEvent {
                    key: k,
                    modifiers: Default::default(),
                    repeat: false,
                })
            };
            use crate::event::NamedKey;

            let r1 = b.handle(
                &mut state,
                &key(crate::event::Key::Named(NamedKey::Left)),
                &layout,
                &mut cx,
            );
            assert_eq!(
                r1,
                Handled::Event(BreadcrumbsEvent::FocusMoved { index: 6 })
            );
            let r2 = b.handle(
                &mut state,
                &key(crate::event::Key::Named(NamedKey::Left)),
                &layout,
                &mut cx,
            );
            assert_eq!(
                r2,
                Handled::Event(BreadcrumbsEvent::FocusMoved { index: 5 })
            );
            let r3 = b.handle(
                &mut state,
                &key(crate::event::Key::Named(NamedKey::Enter)),
                &layout,
                &mut cx,
            );
            assert_eq!(
                r3,
                Handled::Event(BreadcrumbsEvent::CrumbClicked { index: 5 })
            );
        }

        #[test]
        fn an_empty_bar_ignores_every_gesture() {
            let b = bar(&[]);
            let layout = layout_for(&b, 30.0);
            let mut state = BreadcrumbsState::default();
            assert_eq!(
                click(&b, &mut state, &layout, 1.0, MouseButton::Left),
                Handled::Event(BreadcrumbsEvent::EditRequested),
                "an empty bar is all empty space, so a click still requests edit"
            );
            assert_eq!(Interactive::focus(&b), crate::interactive::FocusSpec::None);
        }
    }

    #[cfg(feature = "tui")]
    mod clip_to_area_tests {
        use super::*;

        #[test]
        fn a_rect_fully_inside_area_is_unchanged() {
            let area = Rect::new(10.0, 5.0, 20.0, 3.0);
            let rect = Rect::new(12.0, 5.0, 4.0, 1.0);
            assert_eq!(clip_to_area(area, rect), Some(rect));
        }

        #[test]
        fn a_rect_straying_past_the_right_edge_is_narrowed() {
            let area = Rect::new(0.0, 0.0, 10.0, 1.0);
            let rect = Rect::new(8.0, 0.0, 10.0, 1.0);
            assert_eq!(
                clip_to_area(area, rect),
                Some(Rect::new(8.0, 0.0, 2.0, 1.0))
            );
        }

        #[test]
        fn a_rect_entirely_past_the_right_edge_is_dropped() {
            let area = Rect::new(0.0, 0.0, 10.0, 1.0);
            let rect = Rect::new(12.0, 0.0, 4.0, 1.0);
            assert_eq!(clip_to_area(area, rect), None);
        }
    }
}
