//! `Container` primitive: a generic box of other widgets, stacked in a
//! `Row`/`Column` or placed on a `Grid`.
//!
//! A [`Container`] holds its [`Child`]ren as type-erased
//! [`crate::DynWidget`]s, so a child can be any built-in widget, any
//! external one, or another `Container` — nesting to any depth. Layout
//! reuses the crate's own stack solver ([`crate::layout::stack::stack_rects`])
//! for [`Flow::Row`]/[`Flow::Column`] and the grid track resolver
//! ([`crate::layout::resolve_grid_tracks`]) for [`Flow::Grid`]; neither is
//! modified for `Container`. [`Primitive::layout`] resolves every
//! child's own layout exactly once, storing it in [`ContainerLayout`]
//! alongside the rect it was given, so [`Primitive::paint`]/
//! [`Primitive::paint_cells`]/[`Primitive::children`] all read that same
//! resolution rather than re-deriving geometry.
//!
//! [`Primitive::children`] hands back each child's widget, rect and
//! resolved layout — a caller recurses through
//! [`crate::DynWidget::children`] on a child that is itself a `Container`
//! to walk an arbitrarily deep tree, with no second layout pass.
//!
//! [`Container::chrome`] paints the container's own background/border
//! before any child, through the same [`Primitive::paint`]/
//! [`Primitive::paint_cells`] this type already implements — see
//! [`Chrome`]'s own doc for each variant's look and TUI degrade.
//!
//! [`Container::clickable`] makes a `Container` report a press/
//! double-click no child claimed as [`crate::UiEvent::ContainerClicked`]
//! under its own id, through its [`crate::interactive::Interactive`]
//! impl — the nested counterpart of the flat
//! [`crate::frame_tree::FrameTree::push_container`] mechanism, reached
//! the same way any other [`crate::interactive::Interactive::handle`]
//! answer bubbles outward through [`crate::DynWidget::children`]'s
//! parent chain (`docs/decisions/DECISIONS.md` D-041). A non-clickable
//! container (the default) is `Interactive` but always
//! [`crate::Handled::Ignored`], so an event it doesn't claim keeps
//! bubbling to its own ancestors exactly as before this field existed.
//!
//! For [`Flow::Row`]/[`Flow::Column`], [`Primitive::layout`] runs
//! `crate::adapt`'s pass over every child's own natural main-axis size
//! before handing the result to [`crate::layout::stack::stack_rects`]:
//! [`Child::priority`] decides which child sheds first, [`Child::floor`]
//! is what it collapses to before that, and [`Container::overflow`]
//! decides whether a child that still doesn't fit sheds into
//! [`Container::menu_projection`] or stays collapsed. What the pass did
//! is reported on [`ContainerLayout::adapt`].

use crate::a11y::{A11yChild, A11yInfo, A11yPrimitive, A11yRole};
use crate::adapt::{adapt, AdaptCandidate, AdaptReport, AdaptState, Overflow, Priority};
use crate::event::{MouseButton, Rect};
use crate::interactive::{
    EventCx, FocusPolicy, FocusSpec, Interactive, Never, PointerKind, RoutedEvent, WidgetAction,
};
use crate::layout::stack::{
    apply_min_max, quantise_horizontal, quantise_margin_horizontal, quantise_margin_vertical,
    quantise_spacing_horizontal, quantise_spacing_vertical, quantise_vertical,
    stack_child_main_spec, stack_rects, Spacing, StackChild, StackStyle,
};
use crate::layout::{resolve_grid_tracks, GridTrack, NaturalSize};
use crate::paint_surface::PaintSurface;
use crate::primitive::{
    Density, DynWidget, LayoutCtx, PaintEnv, PaintTarget, PlacedChild, Primitive, Size, Units,
};
use crate::primitives::multi_section_view::SectionSize;
use crate::style::Style;
use crate::types::{Color, WidgetId};
#[cfg(feature = "tui")]
use crate::CellSurface;
use crate::{Handled, UiEvent};

/// Which axis (or grid) a [`Container`] lays its [`Child`]ren out along.
///
/// `#[non_exhaustive]`: a later slice of the container epic may add a
/// variant (e.g. a `Flow::Stack` of overlapping children) without
/// breaking a downstream match.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum Flow {
    /// Children stack left to right — [`crate::layout::stack::stack_rects`]'s
    /// `horizontal = true`.
    Row,
    /// Children stack top to bottom — [`crate::layout::stack::stack_rects`]'s
    /// `horizontal = false`.
    Column,
    /// Children are placed on a 2D grid, resolved with
    /// [`crate::layout::resolve_grid_tracks`]. A child with no
    /// [`Child::grid`] placement of its own takes the next free cell in
    /// row-major reading order, in declaration order; a child that does
    /// name a [`GridPlacement`] is placed exactly there, span included.
    Grid {
        columns: Vec<GridTrack>,
        rows: Vec<GridTrack>,
    },
}

/// How a [`Container`] paints its own background and border, independent
/// of [`Flow`] (which only arranges children). Painted before any child,
/// inset from [`Container::spacing`]'s own margin, through the same
/// [`Primitive::paint`]/[`Primitive::paint_cells`] this type already
/// implements — no new `Backend` method, no per-backend widget file.
///
/// `Frame`'s and `Group`'s border sits between [`Spacing::margin`] and
/// [`Spacing::padding`] (CSS's own box-model order): children are placed
/// inside the border, inset by [`Container::spacing`]'s padding, and
/// never paint outside it.
///
/// Colour comes from [`crate::Theme::surface_bg`]/[`crate::Theme::border_fg`]
/// (hover tints and any [`crate::StyleOverride`] in scope resolve onto
/// them the same way every other chrome-painting primitive's colours
/// do), or [`crate::Theme::selected_bg`]/[`crate::Theme::accent_fg`] when
/// [`Container::selected`] is set — a selected tile reads the same way a
/// selected [`crate::BoardModel`] card already does.
///
/// # TUI story
///
/// `Fill` fills every cell inside the container's own box; `Frame`/
/// `Group` additionally stroke a one-cell
/// [`crate::BorderSet::Square`] border around it —
/// [`crate::Style::corner_radius`] is read on a pixel surface only, since
/// a terminal cell grid has no rounded corner to approximate; the border
/// is always square regardless of that token. `Group`'s `caption`
/// overwrites the top border's own cells (`┌─ caption ─┐`, one space of
/// padding each side, clipped to the border's width) rather than
/// reserving a caption row of its own — the border and the content inset
/// stay exactly the size `Frame`'s do.
///
/// # Pixel story
///
/// On a pixel surface, `Group`'s caption needs its own reserved row —
/// unlike TUI's border cells, a pixel border's single stroke has nowhere
/// to fit a whole text patch without it colliding with either the box
/// above it or the first child below. So the box (`border_rect`, and
/// everything inside it) is pushed down off [`Container::spacing`]'s
/// margin by the caption's own measured height, and the caption paints
/// into that reserved band, directly above the border — never straddling
/// the stroke, never overlapping a child, never painted above the
/// container's own rect.
///
/// `#[non_exhaustive]`: a later slice (the launcher glyph `Group` is
/// meant to grow towards) is additive.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Chrome {
    /// No background, no border — today's `Container`, unchanged.
    #[default]
    None,
    /// Fills the container's own box with its resolved background,
    /// square corners, no border.
    Fill,
    /// [`Self::Fill`], rounded to [`crate::Style::corner_radius`] on a
    /// pixel surface, plus a stroked border inset from the fill.
    Frame,
    /// [`Self::Frame`] with `caption` painted at the top of the box — the
    /// ribbon group-box look. See [`Chrome`]'s own TUI/pixel story for
    /// exactly where: into the border row on TUI, into a reserved band
    /// directly above the border on a pixel surface.
    Group {
        /// Painted at the top of the box; a container with an empty
        /// caption paints a plain [`Self::Frame`] border.
        caption: String,
    },
}

/// Where a [`Child`] sits on a [`Flow::Grid`]: its starting cell plus how
/// many rows/columns it spans from there.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPlacement {
    pub row: usize,
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
}

impl GridPlacement {
    /// A one-cell placement at `(row, column)`.
    pub fn new(row: usize, column: usize) -> Self {
        Self {
            row,
            column,
            row_span: 1,
            column_span: 1,
        }
    }

    /// This placement spanning `row_span` rows and `column_span`
    /// columns from its own `row`/`column` (each clamped to at least
    /// `1`).
    pub fn with_span(mut self, row_span: usize, column_span: usize) -> Self {
        self.row_span = row_span.max(1);
        self.column_span = column_span.max(1);
        self
    }
}

/// One of a [`Container`]'s children: the widget itself, its
/// [`StackChild`] sizing for [`Flow::Row`]/[`Flow::Column`], and an
/// optional [`GridPlacement`] for [`Flow::Grid`] (ignored on the other
/// two flows).
///
/// `#[non_exhaustive]`: construct with [`Child::new`] and the `with_*`
/// builders, so a later field lands without breaking a struct literal
/// outside this crate.
#[non_exhaustive]
pub struct Child {
    pub widget: Box<dyn DynWidget>,
    pub size: StackChild,
    pub grid: Option<GridPlacement>,
    /// This child's own adapt [`Priority`] among its siblings — see
    /// [`Container::overflow`]/`crate::adapt`'s module doc. Ignored for
    /// [`Flow::Grid`] (a grid cell count doesn't shrink/shed the way a
    /// row/column's main axis does). Defaults to [`Priority::NORMAL`].
    pub priority: Priority,
    /// The smallest main-axis extent (portable surface-native pixels,
    /// same units as [`Container::spacing`]'s own fields) this child can
    /// collapse to before its container sheds it instead of clipping —
    /// see `crate::adapt`'s module doc. `None` (the default) means this
    /// child has no smaller shape to offer: the adapt pass moves it
    /// straight from shown to shed (or leaves it alone under
    /// [`Overflow::Clip`]) with no intermediate collapsed step. Only a
    /// [`SectionSize::Fixed`]/[`SectionSize::Content`] child ever needs
    /// one: a flexible (`Percent`/`Weight`/`EqualShare`) child shrinks into
    /// whatever room is left on its own, so the adapt pass counts it at
    /// its `min` and never collapses or sheds it for lack of room. Ignored
    /// for a [`StackStyle::wrap`] stack, which wraps instead.
    pub floor: Option<f32>,
}

impl Child {
    /// `widget`, with an equal-share [`StackChild`] (matching
    /// [`crate::primitives::multi_section_view::SectionSize`]'s own
    /// default), no grid placement, [`Priority::NORMAL`] and no floor.
    pub fn new(widget: impl DynWidget) -> Self {
        Self::boxed(Box::new(widget))
    }

    /// [`Self::new`] over a widget that is already type-erased.
    pub(crate) fn boxed(widget: Box<dyn DynWidget>) -> Self {
        Self {
            widget,
            size: StackChild::default(),
            grid: None,
            priority: Priority::NORMAL,
            floor: None,
        }
    }

    /// This child with its [`Flow::Row`]/[`Flow::Column`] sizing
    /// replaced.
    pub fn with_size(mut self, size: StackChild) -> Self {
        self.size = size;
        self
    }

    /// This child with a [`Flow::Grid`] placement.
    pub fn with_grid(mut self, placement: GridPlacement) -> Self {
        self.grid = Some(placement);
        self
    }

    /// This child with [`Self::priority`] replaced.
    pub fn with_priority(mut self, priority: Priority) -> Self {
        self.priority = priority;
        self
    }

    /// This child with [`Self::floor`] replaced.
    pub fn with_floor(mut self, floor: f32) -> Self {
        self.floor = Some(floor);
        self
    }
}

impl std::fmt::Debug for Child {
    /// The widget field prints as its own id (if any) rather than its
    /// content — `Box<dyn DynWidget>` has no `Debug` impl of its own,
    /// the same reason [`Container`]'s own manual impl exists.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Child")
            .field("widget", &self.widget.id())
            .field("size", &self.size)
            .field("grid", &self.grid)
            .field("priority", &self.priority)
            .field("floor", &self.floor)
            .finish()
    }
}

/// Declarative description of a generic container: a [`Flow`] plus its
/// [`Child`]ren, [`StackStyle`] and [`Spacing`]. See the module doc.
///
/// # Examples
///
/// ```
/// use quadraui::primitive::{LayoutCtx, Primitive};
/// use quadraui::primitives::container::{Child, Container, Flow};
/// use quadraui::{Rect, TextDisplay, WidgetId};
///
/// let container = Container::new(WidgetId::new("row"), Flow::Row).with_children([
///     Child::new(TextDisplay::new(WidgetId::new("a"))),
///     Child::new(TextDisplay::new(WidgetId::new("b"))),
/// ]);
///
/// let layout = container.layout(
///     &LayoutCtx::new(1.0, 1.0, false),
///     Rect::new(0.0, 0.0, 10.0, 1.0),
/// );
/// assert_eq!(layout.children.len(), 2);
/// assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 5.0, 1.0));
/// assert_eq!(layout.children[1].rect, Rect::new(5.0, 0.0, 5.0, 1.0));
/// ```
#[non_exhaustive]
pub struct Container {
    pub id: WidgetId,
    pub flow: Flow,
    pub children: Vec<Child>,
    pub style: StackStyle,
    pub spacing: Spacing,
    /// This container's own background/border — see [`Chrome`]'s own
    /// doc. Defaults to [`Chrome::None`], so an existing `Container`
    /// built before this field paints exactly as it always has.
    pub chrome: Chrome,
    /// Host-owned visible state: paints [`Self::chrome`] with
    /// [`crate::Theme::selected_bg`]/[`crate::Theme::accent_fg`] instead
    /// of its resting colours — the same "the app sets it, the widget
    /// only reads it" shape every other selection flag in this crate
    /// follows (e.g. [`crate::BoardModel::selected_card_id`]). No effect
    /// on [`Chrome::None`].
    pub selected: bool,
    /// This container's own [`A11yInfo::role`]. Defaults to
    /// [`A11yRole::Group`], matching every `Container` built before this
    /// field existed — a plain layout box reads as a generic grouping to
    /// an assistive technology unless the app names something more
    /// specific (e.g. [`A11yRole::Toolbar`] for a container standing in
    /// for one).
    pub role: A11yRole,
    /// Whether the host's recursive focus-stop walk descends into
    /// [`Self::children`] — see [`FocusPolicy`]. Defaults to
    /// [`FocusPolicy::Flow`]: a `Container`'s own descendants are
    /// reachable by Tab unless the app opts a particular container out
    /// with [`FocusPolicy::Skip`] (e.g. a decorative wrapper around
    /// otherwise-focusable content that should never receive keyboard
    /// focus at all).
    pub focus: FocusPolicy,
    /// Whether this container reports a press/double-click no child
    /// claims as [`crate::UiEvent::ContainerClicked`] under
    /// [`Self::id`] — see the module doc. Defaults to `false`, so an
    /// existing `Container` built before this field keeps bubbling an
    /// unclaimed press outward to its own ancestors untouched.
    pub clickable: bool,
    /// What happens, for [`Flow::Row`]/[`Flow::Column`], to a child the
    /// adapt pass can't fit even at its own [`Child::floor`] — see
    /// `crate::adapt`'s module doc. Defaults to [`Overflow::Clip`]: an
    /// existing `Container` built before this field adapts exactly as it
    /// always has (nothing ever sheds into [`Self::menu_projection`]).
    pub overflow: Overflow,
}

impl Container {
    /// An empty container over `flow`, default style, no spacing, no
    /// chrome, [`A11yRole::Group`] and [`FocusPolicy::Flow`].
    pub fn new(id: WidgetId, flow: Flow) -> Self {
        Self {
            id,
            flow,
            children: Vec::new(),
            style: StackStyle::default(),
            spacing: Spacing::default(),
            chrome: Chrome::default(),
            selected: false,
            role: A11yRole::Group,
            focus: FocusPolicy::Flow,
            clickable: false,
            overflow: Overflow::default(),
        }
    }

    /// This container with `children` replacing whatever it held.
    pub fn with_children(mut self, children: impl IntoIterator<Item = Child>) -> Self {
        self.children = children.into_iter().collect();
        self
    }

    /// This container with [`Self::style`] replaced.
    pub fn with_style(mut self, style: StackStyle) -> Self {
        self.style = style;
        self
    }

    /// This container with [`Self::spacing`] replaced.
    pub fn with_spacing(mut self, spacing: Spacing) -> Self {
        self.spacing = spacing;
        self
    }

    /// This container with [`Self::chrome`] replaced.
    pub fn with_chrome(mut self, chrome: Chrome) -> Self {
        self.chrome = chrome;
        self
    }

    /// This container with [`Self::selected`] replaced.
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// This container with [`Self::role`] replaced.
    pub fn with_role(mut self, role: A11yRole) -> Self {
        self.role = role;
        self
    }

    /// This container with [`Self::focus`] replaced.
    pub fn with_focus(mut self, focus: FocusPolicy) -> Self {
        self.focus = focus;
        self
    }

    /// This container with [`Self::clickable`] replaced.
    pub fn with_clickable(mut self, clickable: bool) -> Self {
        self.clickable = clickable;
        self
    }

    /// This container with [`Self::overflow`] replaced.
    pub fn with_overflow(mut self, overflow: Overflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Whether [`Self::flow`] stacks left-to-right — `false` for
    /// [`Flow::Column`] and meaningless (never read) for [`Flow::Grid`].
    fn horizontal(&self) -> bool {
        matches!(self.flow, Flow::Row)
    }

    /// [`Self::chrome`]'s border stroke width, in `char_width`/
    /// `line_height`'s own units: always exactly one cell on a cell
    /// grid (there is no fractional cell border to approximate), else
    /// [`crate::Style::border_width`] resolved through `style_override`
    /// — `0.0` for [`Chrome::None`]/[`Chrome::Fill`], which paint no
    /// border at all.
    fn border_width(&self, style: &Style, units: Units) -> f32 {
        match self.chrome {
            Chrome::Frame | Chrome::Group { .. } => match units {
                Units::Cells => 1.0,
                Units::Pixels => style.border_width,
            },
            Chrome::None | Chrome::Fill => 0.0,
        }
    }

    /// Resolves [`crate::Style::border_width`]/[`crate::Style::corner_radius`]
    /// through `style_override`'s metric tokens — the shared "did a
    /// style override narrow this token" step every other
    /// [`crate::Style`] reader in this crate chains before using the
    /// value.
    fn resolved_style(
        style: &Style,
        style_override: Option<&crate::style_override::StyleOverride>,
    ) -> Style {
        match style_override {
            Some(over) => over.apply_style(*style),
            None => *style,
        }
    }

    /// [`Self::chrome`]'s geometry over `rect`: the box [`Chrome::Fill`]/
    /// [`Chrome::Frame`]/[`Chrome::Group`] paint (inset from `rect` by
    /// [`Self::spacing`]'s own margin, then by `caption_band` on its top
    /// edge only), that box's own border width, and the content rect
    /// children are placed in and clipped to — the border inset further
    /// by [`Self::spacing`]'s padding.
    ///
    /// `caption_band` is the height [`Chrome::Group`]'s caption needs
    /// reserved above the box on a pixel surface, `0.0` for every other
    /// [`Chrome`] variant and for a cell grid (TUI's caption paints into
    /// the border row itself — see [`Chrome`]'s own TUI doc — so it never
    /// reserves one). Reserving it here, on the box's *margin* side
    /// rather than inside [`Self::spacing`]'s padding, keeps the caption
    /// entirely above `border_rect` — never straddling the stroke, never
    /// overlapping [`Self::children`]'s own content rect, and never
    /// painted above `rect` itself, whatever [`Self::spacing`]'s margin/
    /// padding are. [`Self::caption_band`]/[`Self::paint_chrome`]'s own
    /// doc covers who computes the value passed in here.
    ///
    /// Shared by [`Self::child_rects`]/[`Primitive::measure`] (against a
    /// real [`LayoutCtx`]) and [`Primitive::paint`]/
    /// [`Primitive::paint_cells`] (against the painting backend's own
    /// native units — paint re-derives this rather than reading it off
    /// [`ContainerLayout`], which does not carry it: adding a field there
    /// would be a breaking change on an already-published,
    /// non-`#[non_exhaustive]` layout type).
    fn chrome_geometry(
        &self,
        rect: Rect,
        char_width: f32,
        line_height: f32,
        border: f32,
        caption_band: f32,
    ) -> ChromeGeometry {
        let margin_h = quantise_margin_horizontal(self.spacing.margin, char_width);
        let margin_v = quantise_margin_vertical(self.spacing.margin, line_height);
        let after_margin = inset_rect(rect, margin_h, margin_v);
        let band = caption_band.max(0.0).min(after_margin.height);
        let border_rect = Rect::new(
            after_margin.x,
            after_margin.y + band,
            after_margin.width,
            after_margin.height - band,
        );
        let after_border = inset_rect(border_rect, border, border);
        let content_rect = self
            .spacing
            .padding
            .inset(after_border, char_width, line_height);
        ChromeGeometry {
            border_rect,
            border_width: border,
            content_rect,
        }
    }

    /// The height [`Chrome::Group`]'s caption reserves above `border_rect`
    /// at layout/measure time, approximated from the chrome font's own
    /// `line_height` (there is no [`crate::paint_surface::PaintSurface`]
    /// to measure the caption's real text height against here, unlike
    /// [`Self::paint_chrome`], which knows it exactly and passes that
    /// instead — see [`Self::chrome_geometry`]'s own doc for why the two
    /// call sites can read slightly differently and still never collide).
    /// `0.0` for every [`Chrome`] variant but [`Chrome::Group`] with a
    /// non-empty caption, and `0.0` on a cell grid (`line_height <= 1.0`),
    /// which never reserves a band at all.
    fn caption_band(&self, line_height: f32) -> f32 {
        match &self.chrome {
            Chrome::Group { caption } if !caption.is_empty() && line_height > 1.0 => line_height,
            _ => 0.0,
        }
    }

    /// [`Self::chrome`]'s resting `(fill, border)` colours: `selected_bg`/
    /// `accent_fg` when [`Self::selected`], else `surface_bg`/`border_fg` —
    /// see [`Chrome`]'s own doc for why those two theme tokens. A
    /// hovered container (`env.is_hovered(&self.id)`) then folds its
    /// `style_override`'s hover branch over that base the same way every
    /// other chrome-painting primitive in this crate resolves a hover
    /// tint, falling back to [`crate::Theme::hover_bg`] when no override
    /// is in scope at all.
    ///
    /// Precedence when both apply: a `style_override` in scope wins over
    /// [`Self::selected`] at rest — [`crate::style_override::StyleOverride`]
    /// has no selected branch of its own today, so its resting
    /// `surface_bg`/`border` (when it sets either) replaces the selected
    /// colours rather than layering under them. A selected container
    /// under such an override stops reading as selected; narrowing this
    /// is a later slice's job, once `StyleOverride` grows a selected
    /// branch to fold onto the base instead of past it.
    fn resolved_colors(&self, env: &PaintEnv) -> (Color, Color) {
        let theme = env.theme();
        let (mut bg, mut border) = if self.selected {
            (theme.selected_bg, theme.accent_fg)
        } else {
            (theme.surface_bg, theme.border_fg)
        };
        let hovered = env.is_hovered(&self.id);
        match env.style_override {
            Some(over) => {
                let resolved = over.resolve(hovered, false, false);
                bg = resolved.surface_bg.unwrap_or(bg);
                border = resolved.border.unwrap_or(border);
            }
            None if hovered => bg = theme.hover_bg,
            None => {}
        }
        (bg, border)
    }

    /// Paints [`Self::chrome`] on a pixel surface, before any child —
    /// [`Chrome::Fill`] a plain fill, [`Chrome::Frame`]/[`Chrome::Group`]
    /// additionally rounded (to `style_override`'s own
    /// [`crate::Style::corner_radius`]) and bordered, with
    /// [`Chrome::Group`]'s caption painted into the band
    /// [`Self::chrome_geometry`] reserves directly above `border_rect` —
    /// entirely inside `rect`, never straddling the stroke and never
    /// overlapping [`Self::children`]'s own content rect, regardless of
    /// [`Self::spacing`]'s margin/padding. No-op for [`Chrome::None`].
    ///
    /// Geometry is rederived through [`Self::chrome_geometry`] rather than
    /// `layout`'s own: [`PaintEnv`] carries no `char_width`/`line_height`
    /// the way [`LayoutCtx`] does, but any value greater than `1.0`
    /// quantises [`Self::spacing`]'s margin/padding identically (see
    /// [`PIXEL_NATIVE_METRIC`]'s own doc), so the placeholder below
    /// reproduces exactly the inset `layout` already resolved for
    /// [`Self::children`]. The caption band is the one exception: unlike
    /// [`Self::caption_band`]'s own layout-time approximation, this reads
    /// the caption's *real* measured height off `surface`, since paint
    /// (unlike measure/layout) always has one to ask.
    fn paint_chrome(&self, rect: Rect, surface: &mut dyn PaintSurface, env: &PaintEnv) -> Rect {
        if matches!(self.chrome, Chrome::None) {
            return rect;
        }
        let style = Self::resolved_style(env.style(), env.style_override);
        let border = self.border_width(&style, Units::Pixels);
        let caption = match &self.chrome {
            Chrome::Group { caption } if !caption.is_empty() => Some(caption.as_str()),
            _ => None,
        };
        let caption_metrics = caption.map(|c| surface.surface_measure_text(c));
        let band = caption_metrics.map_or(0.0, |(_, h)| h);
        let geometry =
            self.chrome_geometry(rect, PIXEL_NATIVE_METRIC, PIXEL_NATIVE_METRIC, border, band);
        let (bg, border_color) = self.resolved_colors(env);
        match &self.chrome {
            Chrome::Fill => surface.surface_fill_rect(geometry.border_rect, bg),
            Chrome::Frame | Chrome::Group { .. } => {
                surface.surface_fill_rounded_rect(geometry.border_rect, style.corner_radius, bg);
                surface.surface_stroke_rounded_rect(
                    geometry.border_rect,
                    style.corner_radius,
                    border_color,
                    geometry.border_width.max(1.0),
                );
                if let (Some(caption), Some((text_w, text_h))) = (caption, caption_metrics) {
                    let pad = style.padding.min(geometry.border_rect.width / 4.0).max(2.0);
                    let patch = Rect::new(
                        geometry.border_rect.x + pad * 2.0,
                        geometry.border_rect.y - text_h,
                        text_w + pad * 2.0,
                        text_h,
                    );
                    surface.surface_fill_rect(patch, bg);
                    surface.surface_draw_text_run(
                        Rect::new(patch.x + pad, patch.y, text_w, text_h),
                        caption,
                        border_color,
                    );
                }
            }
            Chrome::None => unreachable!("returned above"),
        }
        geometry.content_rect
    }

    /// [`Self::paint_chrome`]'s cell-grid counterpart: [`Chrome::Fill`]
    /// fills every cell in the box, [`Chrome::Frame`]/[`Chrome::Group`]
    /// additionally stroke a square [`crate::BorderSet::Square`] border
    /// (radius has no cell-grid equivalent — see [`Chrome`]'s own TUI
    /// doc), with [`Chrome::Group`]'s caption overwriting the border's
    /// own top-row cells. No-op for [`Chrome::None`].
    #[cfg(feature = "tui")]
    fn paint_chrome_cells(&self, rect: Rect, cells: &mut dyn CellSurface, env: &PaintEnv) -> Rect {
        if matches!(self.chrome, Chrome::None) {
            return rect;
        }
        let style = Self::resolved_style(env.style(), env.style_override);
        let geometry =
            self.chrome_geometry(rect, 1.0, 1.0, self.border_width(&style, Units::Cells), 0.0);
        let (bg, border_color) = self.resolved_colors(env);
        let r = crate::primitive::cell_grid_rect(geometry.border_rect);
        cells.fill(
            r,
            crate::cell_surface::solid_style(env.theme().foreground, bg),
        );
        if let Chrome::Frame | Chrome::Group { .. } = &self.chrome {
            let border_style = crate::cell_surface::solid_style(border_color, bg);
            cells.draw_border(r, crate::BorderSet::Square, border_style);
            if let Chrome::Group { caption } = &self.chrome {
                if !caption.is_empty() {
                    let x0 = r.x.round() as u16;
                    let y0 = r.y.round() as u16;
                    let w = r.width.round() as u16;
                    if w > 4 {
                        let label = format!(" {caption} ");
                        let max_w = w.saturating_sub(4);
                        cells.put_str_clipped(x0 + 2, y0, &label, max_w, border_style);
                    }
                }
            }
        }
        geometry.content_rect
    }

    /// Each child's rect inside `rect`, in declaration order, plus the
    /// adapt pass's own report for [`Flow::Row`]/[`Flow::Column`] (`None`
    /// for [`Flow::Grid`], which has no main axis to shed a child along,
    /// and for a [`StackStyle::wrap`] stack, which wraps instead) — the shared geometry [`Primitive::layout`]/
    /// [`Primitive::measure`] build on.
    fn child_rects(&self, ctx: &LayoutCtx, rect: Rect) -> (Vec<Rect>, Option<AdaptReport>) {
        let style = Self::resolved_style(ctx.style(), ctx.style_override());
        let border = self.border_width(&style, ctx.units());
        let band = self.caption_band(ctx.line_height);
        let area = self
            .chrome_geometry(rect, ctx.char_width, ctx.line_height, border, band)
            .content_rect;
        match &self.flow {
            Flow::Row | Flow::Column => {
                let horizontal = self.horizontal();
                // A wrapping stack moves a child that doesn't fit onto the
                // next line instead of overflowing, so there is nothing for
                // the adapt pass to collapse or shed.
                if self.style.wrap {
                    let rects = self.stacked_child_rects(ctx, area, horizontal, None);
                    return (rects, None);
                }
                let report = self.adapt_report(ctx, area, horizontal);
                let rects = self.stacked_child_rects(ctx, area, horizontal, Some(&report));
                (rects, Some(report))
            }
            Flow::Grid { columns, rows } => {
                let grid = resolve_grid_tracks(columns, rows, area);
                let total_cols = grid.first().map(Vec::len).unwrap_or(0);
                let mut auto_idx = 0usize;
                let rects = self
                    .children
                    .iter()
                    .map(|child| {
                        let (r0, c0, r1, c1) = match child.grid {
                            Some(p) => (
                                p.row,
                                p.column,
                                p.row + p.row_span.max(1) - 1,
                                p.column + p.column_span.max(1) - 1,
                            ),
                            None => {
                                let idx = auto_idx;
                                auto_idx += 1;
                                let (r, c) = match idx.checked_div(total_cols) {
                                    Some(r) => (r, idx % total_cols),
                                    None => (0, 0),
                                };
                                (r, c, r, c)
                            }
                        };
                        grid_span_rect(&grid, r0, c0, r1, c1)
                    })
                    .collect();
                (rects, None)
            }
        }
    }

    /// Run `crate::adapt`'s pass over every [`Self::children`] entry's own
    /// main-axis extent, resolved from the same
    /// [`crate::layout::stack::MainAxisSpec`]
    /// [`stack_rects`] lays it out by, so [`Self::stacked_child_rects`] and
    /// [`Self::menu_projection`] agree on exactly what shed:
    ///
    /// - a [`SectionSize::Fixed`] child counts its quantised fixed size;
    /// - a [`SectionSize::Content`] child counts its measurement
    ///   ([`DynWidget::measure`]);
    /// - a [`SectionSize::Percent`]/[`SectionSize::Weight`]/
    ///   [`SectionSize::EqualShare`] child counts only its `min` (or
    ///   `0.0`): [`stack_rects`] shrinks it into whatever room is left, so
    ///   it never overflows on its own account;
    ///
    /// and every natural size and [`Child::floor`] is clamped by the
    /// child's own `min`/`max` exactly as [`stack_rects`] clamps it.
    /// [`LayoutCtx::density`] at [`Density::Compact`] tightens the gap
    /// between children to `0.0` before the pass runs, on top of whatever
    /// [`Self::style`]'s own gap already is — a host under room pressure
    /// gets the tighter packing for free, before any child needs to
    /// collapse or shed at all.
    fn adapt_report(&self, ctx: &LayoutCtx, area: Rect, horizontal: bool) -> AdaptReport {
        let gap = if horizontal {
            quantise_spacing_horizontal(self.style.gap, ctx.char_width)
        } else {
            quantise_spacing_vertical(self.style.gap, ctx.line_height)
        };
        let gap = if ctx.density() == Density::Compact {
            0.0
        } else {
            gap
        };
        let available = if horizontal { area.width } else { area.height };
        let candidates: Vec<AdaptCandidate> = self
            .children
            .iter()
            .map(|child| {
                let spec =
                    stack_child_main_spec(&child.size, horizontal, ctx.char_width, ctx.line_height);
                let raw = match spec.size {
                    SectionSize::Fixed(v) => v as f32,
                    SectionSize::Content => child
                        .widget
                        .measure(ctx, Size::new(area.width, area.height))
                        .main(horizontal)
                        .unwrap_or(0.0),
                    SectionSize::Percent(_) | SectionSize::Weight(_) | SectionSize::EqualShare => {
                        0.0
                    }
                };
                let natural = apply_min_max(&spec, raw);
                let mut candidate = AdaptCandidate::new(natural, child.priority);
                if let Some(floor) = child.floor {
                    // A floor is a size constraint like `Fixed`/`min`/`max`,
                    // not a gap: round it up the same way `stacked_child_rects`
                    // rounds up a `SectionSize::Fixed`, then clamp it the way
                    // `stack_rects` clamps the collapsed child's fixed size,
                    // so the report and the rects agree on exactly how much
                    // room it needs.
                    let floor = if horizontal {
                        quantise_horizontal(floor, ctx.char_width)
                    } else {
                        quantise_vertical(floor, ctx.line_height)
                    };
                    candidate = candidate.with_floor(apply_min_max(&spec, floor));
                }
                candidate
            })
            .collect();
        adapt(&candidates, available, gap, self.overflow)
    }

    /// [`Self::children`]'s own rects once `report` (`None`: every child
    /// shown) has decided which ones
    /// collapse to [`Child::floor`] or shed out of the main flow — the
    /// [`AdaptState::Overflowed`] ones are dropped from the
    /// [`stack_rects`] call entirely (so the ones left behind share
    /// exactly the space freed up, not a zero-size slot) and get a
    /// zero-size rect here instead, at `area`'s own origin; a
    /// [`AdaptState::Collapsed`] one keeps its slot but sized to its own
    /// floor ([`SectionSize::Fixed`]) instead of [`Child::size`].
    fn stacked_child_rects(
        &self,
        ctx: &LayoutCtx,
        area: Rect,
        horizontal: bool,
        report: Option<&AdaptReport>,
    ) -> Vec<Rect> {
        let state = |i: usize| {
            report
                .and_then(|r| r.states.get(i).copied())
                .unwrap_or(AdaptState::Shown)
        };
        let kept: Vec<usize> = (0..self.children.len())
            .filter(|&i| state(i) != AdaptState::Overflowed)
            .collect();
        let sizing: Vec<StackChild> = kept
            .iter()
            .map(|&i| {
                let child = &self.children[i];
                if state(i) == AdaptState::Collapsed {
                    StackChild {
                        // A floor is a size constraint: round up, not to
                        // the nearest unit, so a fractional-pixel floor
                        // never comes out smaller than what was asked
                        // for.
                        size: SectionSize::Fixed(child.floor.unwrap_or(0.0).max(0.0).ceil() as u16),
                        min: child.size.min,
                        max: child.size.max,
                    }
                } else {
                    child.size
                }
            })
            .collect();
        let style = if ctx.density() == Density::Compact {
            StackStyle {
                gap: 0.0,
                ..self.style
            }
        } else {
            self.style
        };
        let kept_rects = stack_rects(
            area,
            &sizing,
            style,
            horizontal,
            ctx.char_width,
            ctx.line_height,
            &mut |local_i| {
                self.children[kept[local_i]]
                    .widget
                    .measure(ctx, Size::new(area.width, area.height))
            },
        );
        let mut rects = vec![Rect::new(area.x, area.y, 0.0, 0.0); self.children.len()];
        for (local_i, &orig_i) in kept.iter().enumerate() {
            rects[orig_i] = kept_rects[local_i];
        }
        rects
    }

    /// Read-only view of which of [`Self::children`] [`Overflow::Menu`]
    /// shed out of the main flow in `layout`'s own adapt pass — the list a
    /// caller renders as a popup's
    /// [`crate::popup::ContentRouting::Content`] when it wants "click to
    /// see the rest" instead of [`AdaptReport::floor_reached`]'s silent
    /// clip (`docs/decisions/DECISIONS.md` D-041). Empty when
    /// [`Self::overflow`] is [`Overflow::Clip`], `layout` is a
    /// [`Flow::Grid`]'s own (no adapt pass ran), or nothing shed.
    /// `layout` must be this container's own [`Primitive::layout`]
    /// result: children are looked up by index, and a layout from another
    /// container is not detected.
    pub fn menu_projection<'a>(&'a self, layout: &ContainerLayout) -> Vec<&'a Child> {
        let Some(report) = &layout.adapt else {
            return Vec::new();
        };
        report.shed().filter_map(|i| self.children.get(i)).collect()
    }
}

/// The bounding [`Rect`] of `grid`'s cells from `(r0, c0)` to `(r1, c1)`
/// inclusive — [`resolve_grid_tracks`]'s own `[row][col]` indexing. An
/// index past `grid`'s own extent is simply not there to union over; a
/// placement entirely out of range answers a zero-size rect at the
/// origin rather than panicking.
fn grid_span_rect(grid: &[Vec<Rect>], r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
    let top_left = grid.get(r0).and_then(|row| row.get(c0)).copied();
    let bottom_right = grid.get(r1).and_then(|row| row.get(c1)).copied();
    match (top_left, bottom_right) {
        (Some(tl), Some(br)) => Rect::new(
            tl.x,
            tl.y,
            (br.x + br.width - tl.x).max(0.0),
            (br.y + br.height - tl.y).max(0.0),
        ),
        (Some(tl), None) => tl,
        _ => Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

/// A placeholder `char_width`/`line_height` [`Container::paint_chrome`]
/// hands [`Container::chrome_geometry`] on a pixel surface, which has no
/// real one to hand (unlike [`LayoutCtx`]). Any value greater than `1.0`
/// reproduces the same inset: [`quantise_margin_horizontal`]/
/// [`quantise_margin_vertical`]/[`crate::layout::stack::EdgeInsets::inset`]
/// treat a metric above `1.0` as "already native pixels, just round" —
/// see [`Spacing`]'s own module doc — so the exact value here never
/// changes the result, only whether the branch that divides by a nominal
/// cell size is reached at all.
const PIXEL_NATIVE_METRIC: f32 = 100.0;

/// `rect` inset by `dx` on the left/right and `dy` on the top/bottom,
/// floored at zero size — the uniform-inset shape
/// [`Container::chrome_geometry`] applies for a margin (`dx`/`dy` may
/// differ) and a border (`dx == dy`, the stroke width).
fn inset_rect(rect: Rect, dx: f32, dy: f32) -> Rect {
    Rect::new(
        rect.x + dx,
        rect.y + dy,
        (rect.width - dx * 2.0).max(0.0),
        (rect.height - dy * 2.0).max(0.0),
    )
}

/// [`Container::chrome_geometry`]'s result: where [`Chrome::Fill`]/
/// [`Chrome::Frame`]/[`Chrome::Group`] paint their own box, that box's
/// resolved border width, and the content rect children are placed in
/// and clipped to.
struct ChromeGeometry {
    /// [`Chrome::Fill`]'s fill rect, and [`Chrome::Frame`]/
    /// [`Chrome::Group`]'s border stroke rect — already pushed down off
    /// the margin-inset rect by [`Chrome::Group`]'s own reserved caption
    /// band, when it has one.
    border_rect: Rect,
    /// `0.0` for [`Chrome::None`]/[`Chrome::Fill`] — see
    /// [`Container::border_width`].
    border_width: f32,
    /// [`Self::border_rect`] inset by [`Self::border_width`] and then
    /// [`Container::spacing`]'s own padding.
    content_rect: Rect,
}

/// [`Primitive::Layout`] for [`Container`]: the area it was laid out
/// into, plus each child's own rect and resolved layout, index-aligned
/// with [`Container::children`].
pub struct ContainerLayout {
    pub area: Rect,
    pub children: Vec<PlacedChildLayout>,
    /// [`Container::layout`]'s own adapt-pass report for
    /// [`Flow::Row`]/[`Flow::Column`] — `None` for [`Flow::Grid`], which
    /// has no main axis to run `crate::adapt`'s pass along. See
    /// [`Container::menu_projection`].
    pub adapt: Option<AdaptReport>,
}

/// One child's resolved placement, as [`Container::layout`] stored it.
pub struct PlacedChildLayout {
    pub rect: Rect,
    pub layout: Box<dyn crate::primitive::PrimitiveLayout>,
}

impl Primitive for Container {
    type Layout = ContainerLayout;
    type Event = Never;

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// For [`Flow::Row`]/[`Flow::Column`]: every child's own natural
    /// size end to end along the main axis (plus the gaps between them)
    /// and the largest across it, outset by [`Self::spacing`], then
    /// [`Self::chrome`]'s own border (on each side) and — for
    /// [`Chrome::Group`] with a non-empty caption, on a pixel surface —
    /// [`Self::caption_band`]'s reserved height on top, the same
    /// computation [`crate::app::node`]'s view-tree `Node::natural` runs
    /// for its own `column`/`row` containers, plus the chrome this type
    /// adds on top. [`Flow::Grid`] has no single end-to-end axis to
    /// measure this way, so it reports [`NaturalSize::NONE`] until a
    /// later slice gives it one.
    fn measure(&self, ctx: &LayoutCtx, avail: Size) -> NaturalSize {
        match &self.flow {
            Flow::Row | Flow::Column => {
                let horizontal = self.horizontal();
                let gap = if horizontal {
                    quantise_spacing_horizontal(self.style.gap, ctx.char_width)
                } else {
                    quantise_spacing_vertical(self.style.gap, ctx.line_height)
                };
                let content = NaturalSize::stacked(
                    self.children.iter().map(|c| c.widget.measure(ctx, avail)),
                    horizontal,
                    gap,
                );
                let padded = self
                    .spacing
                    .outset(content, ctx.char_width, ctx.line_height);
                let style = Self::resolved_style(ctx.style(), ctx.style_override());
                let border = self.border_width(&style, ctx.units()) * 2.0;
                let band = self.caption_band(ctx.line_height);
                NaturalSize::new(
                    padded.width.map(|w| w + border),
                    padded.height.map(|h| h + border + band),
                )
            }
            Flow::Grid { .. } => NaturalSize::NONE,
        }
    }

    /// Resolves every child's own rect via [`Self::child_rects`], then
    /// each child's own [`Primitive::layout`] (through
    /// [`crate::DynWidget::layout`]) inside it — once, stored in
    /// [`ContainerLayout`] for [`Primitive::paint`]/
    /// [`Primitive::children`] to read back rather than re-derive.
    fn layout(&self, ctx: &LayoutCtx, rect: Rect) -> ContainerLayout {
        let (rects, adapt) = self.child_rects(ctx, rect);
        let children = self
            .children
            .iter()
            .zip(rects)
            .map(|(child, rect)| PlacedChildLayout {
                rect,
                layout: child.widget.layout(ctx, rect),
            })
            .collect();
        ContainerLayout {
            area: rect,
            children,
            adapt,
        }
    }

    /// [`Self::chrome`] first ([`Self::paint_chrome`]), clipping every
    /// child to the content rect it returns, then each child through its
    /// own pixel painter ([`crate::DynWidget::paint`]), with ambient
    /// hover/press re-addressed from this container's id to the child's
    /// own (when it has one) via [`PaintEnv::child_interaction`], and the
    /// child's own persistent [`crate::interactive::Interactive::State`]
    /// read out of the runtime's per-thread store the same way
    /// [`crate::backend::DrawsPrimitives::draw_dyn`] reads it for a
    /// top-level widget.
    fn paint(&self, layout: &ContainerLayout, surface: &mut dyn PaintSurface, env: &PaintEnv) {
        let clipped = !matches!(self.chrome, Chrome::None);
        let content_rect = self.paint_chrome(layout.area, surface, env);
        if clipped {
            surface.surface_push_clip(content_rect);
        }
        for (child, placed) in self.children.iter().zip(&layout.children) {
            let interaction = child
                .widget
                .id()
                .map(|cid| env.child_interaction(&self.id, cid));
            let env = match &interaction {
                Some(ia) => env.with_interaction(ia),
                None => *env,
            };
            crate::widget_state::with_widget_state_ref(child.widget.id(), |state| {
                let env = env.with_widget_state(state);
                child.widget.paint(
                    placed.layout.as_ref(),
                    PaintTarget::Surface(&mut *surface),
                    &env,
                );
            });
        }
        if clipped {
            surface.surface_pop_clip();
        }
    }

    /// [`Self::paint`]'s cell-grid counterpart — [`Self::paint_chrome_cells`]
    /// paints the chrome; a cell grid has no clip verb
    /// ([`crate::CellSurface`] carries none), so each child painting
    /// inside the content rect [`Self::layout`] already placed it in is
    /// what keeps it off the border/padding band.
    #[cfg(feature = "tui")]
    fn paint_cells(&self, layout: &ContainerLayout, cells: &mut dyn CellSurface, env: &PaintEnv) {
        self.paint_chrome_cells(layout.area, cells, env);
        for (child, placed) in self.children.iter().zip(&layout.children) {
            let interaction = child
                .widget
                .id()
                .map(|cid| env.child_interaction(&self.id, cid));
            let env = match &interaction {
                Some(ia) => env.with_interaction(ia),
                None => *env,
            };
            crate::widget_state::with_widget_state_ref(child.widget.id(), |state| {
                let env = env.with_widget_state(state);
                child.widget.paint(
                    placed.layout.as_ref(),
                    PaintTarget::Cells(&mut *cells),
                    &env,
                );
            });
        }
    }

    /// Each child paired with the rect and layout [`Self::layout`]
    /// already resolved for it — see [`PlacedChild`] and the module doc.
    fn children<'s>(&'s self, layout: &'s ContainerLayout) -> Vec<PlacedChild<'s>> {
        self.children
            .iter()
            .zip(&layout.children)
            .map(|(child, placed)| PlacedChild {
                rect: placed.rect,
                widget: child.widget.as_ref(),
                layout: placed.layout.as_ref(),
            })
            .collect()
    }
}

impl A11yPrimitive for Container {
    fn a11y_info(&self) -> A11yInfo {
        A11yInfo::new().with_role(self.role)
    }

    /// Each child's own [`A11yPrimitive::a11y_info`]/`a11y_children`,
    /// keyed by its position among [`Self::children`].
    fn a11y_children(&self) -> Vec<A11yChild> {
        self.children
            .iter()
            .enumerate()
            .map(|(i, child)| {
                A11yChild::new(i.to_string(), child.widget.a11y_info())
                    .with_children(child.widget.a11y_children())
            })
            .collect()
    }
}

/// [`Container::clickable`]'s own reported action: a press or
/// double-click no child claimed, rides [`crate::UiEvent::ContainerClicked`]
/// under the container's own id via [`WidgetAction::into_ui_event`] — the
/// nested counterpart of the flat
/// [`crate::frame_tree::FrameTree::push_container`] mechanism's own
/// report, same fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerClick {
    button: MouseButton,
    double_click: bool,
}

impl WidgetAction for ContainerClick {
    fn into_ui_event(self, id: WidgetId) -> UiEvent {
        UiEvent::ContainerClicked {
            container: id,
            button: self.button,
            double_click: self.double_click,
        }
    }
}

impl Interactive for Container {
    type State = ();
    type Action = ContainerClick;

    /// Never a focus stop, clickable or not — matches the flat
    /// [`crate::frame_tree::FrameTree::push_container`] contract.
    fn focus(&self) -> FocusSpec {
        FocusSpec::None
    }

    /// [`Self::focus`]'s policy field — see [`FocusPolicy`]'s own doc.
    fn focus_policy(&self) -> FocusPolicy {
        self.focus
    }

    /// [`Self::clickable`] reports a press/double-click as
    /// [`ContainerClick`] so the routing engine's ancestor-bubbling walk
    /// (`docs/decisions/DECISIONS.md` D-041) can offer it to this
    /// container when none of its children claimed it — the path
    /// [`crate::interactive::Handled::Event`] takes to becoming
    /// [`crate::UiEvent::ContainerClicked`]. `Ignored` for every other
    /// event, and always `Ignored` when not clickable, so a plain
    /// `Container` keeps bubbling an unclaimed press straight past
    /// itself to its own ancestors.
    fn handle(
        &self,
        _state: &mut (),
        event: &RoutedEvent,
        _layout: &ContainerLayout,
        _cx: &mut EventCx,
    ) -> Handled<ContainerClick> {
        if !self.clickable {
            return Handled::Ignored;
        }
        match event {
            RoutedEvent::Pointer {
                kind: PointerKind::Down(button),
                ..
            } => Handled::Event(ContainerClick {
                button: *button,
                double_click: false,
            }),
            RoutedEvent::Pointer {
                kind: PointerKind::DoubleClick(button),
                ..
            } => Handled::Event(ContainerClick {
                button: *button,
                double_click: true,
            }),
            _ => Handled::Ignored,
        }
    }
}

impl std::fmt::Debug for Container {
    /// Prints [`Self::children`] through [`Child`]'s own manual `Debug`
    /// impl — `Box<dyn DynWidget>` has no `Debug` of its own.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Container")
            .field("id", &self.id)
            .field("flow", &self.flow)
            .field("children", &self.children)
            .field("style", &self.style)
            .field("spacing", &self.spacing)
            .field("chrome", &self.chrome)
            .field("selected", &self.selected)
            .field("role", &self.role)
            .field("focus", &self.focus)
            .field("clickable", &self.clickable)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::text_display::TextDisplay;

    fn ctx() -> LayoutCtx<'static> {
        LayoutCtx::new(1.0, 1.0, false)
    }

    /// A ctx whose metrics are already `> 1.0` — the "pixel-native" path
    /// [`quantise_spacing_horizontal`]/[`quantise_horizontal`] (and their
    /// vertical counterparts) special-case to skip the portable-px-to-cell
    /// division entirely, so a test built on this ctx can assert exact
    /// literal widths instead of working backward through that division.
    fn pixel_ctx() -> LayoutCtx<'static> {
        LayoutCtx::new(100.0, 100.0, false)
    }

    fn leaf(id: &str) -> TextDisplay {
        TextDisplay::new(WidgetId::new(id))
    }

    /// A leaf with a fixed natural size on both axes — controllable input
    /// for the adapt-pass tests below, unlike an empty [`TextDisplay`]
    /// (always `0.0`-wide).
    #[derive(Debug, Clone)]
    struct FixedWidth {
        id: WidgetId,
        width: f32,
    }

    impl FixedWidth {
        fn new(id: &str, width: f32) -> Self {
            Self {
                id: WidgetId::new(id),
                width,
            }
        }
    }

    impl A11yPrimitive for FixedWidth {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for FixedWidth {
        type Layout = Rect;
        type Event = Never;

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn measure(&self, _ctx: &LayoutCtx, _avail: Size) -> NaturalSize {
            NaturalSize::new(Some(self.width), Some(1.0))
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(&self, _layout: &Rect, _surface: &mut dyn PaintSurface, _env: &PaintEnv) {}
    }

    crate::non_interactive!(FixedWidth);

    /// A [`Child`] wrapping [`FixedWidth::new`] at [`SectionSize::Content`]
    /// sizing, so it actually occupies its own measured `width` when
    /// [`AdaptState::Shown`] instead of whatever [`StackChild::default`]'s
    /// equal-share strategy would give it.
    fn fixed_child(id: &str, width: f32) -> Child {
        Child::new(FixedWidth::new(id, width)).with_size(StackChild {
            size: SectionSize::Content,
            ..StackChild::default()
        })
    }

    #[test]
    fn row_splits_evenly_by_default() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_children([Child::new(leaf("a")), Child::new(leaf("b"))]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 10.0, 2.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 5.0, 2.0));
        assert_eq!(layout.children[1].rect, Rect::new(5.0, 0.0, 5.0, 2.0));
    }

    #[test]
    fn column_stacks_top_to_bottom() {
        let container = Container::new(WidgetId::new("col"), Flow::Column)
            .with_children([Child::new(leaf("a")), Child::new(leaf("b"))]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 4.0, 10.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 4.0, 5.0));
        assert_eq!(layout.children[1].rect, Rect::new(0.0, 5.0, 4.0, 5.0));
    }

    /// Row > Column > Row > leaf, three levels deep: every descendant's
    /// rect is still reachable (and still correct) purely by walking
    /// [`Primitive::children`]/[`crate::DynWidget::children`], with no
    /// second layout pass.
    #[test]
    fn nested_containers_place_every_descendant() {
        let inner_row = Container::new(WidgetId::new("inner_row"), Flow::Row)
            .with_children([Child::new(leaf("leaf"))]);
        let column = Container::new(WidgetId::new("column"), Flow::Column)
            .with_children([Child::new(inner_row)]);
        let outer_row = Container::new(WidgetId::new("outer_row"), Flow::Row)
            .with_children([Child::new(column)]);

        let area = Rect::new(2.0, 3.0, 8.0, 6.0);
        let layout = Primitive::layout(&outer_row, &ctx(), area);
        assert_eq!(layout.children.len(), 1);
        let column_placed = &layout.children[0];
        assert_eq!(column_placed.rect, area);

        let column_children = Primitive::children(&outer_row, &layout);
        assert_eq!(column_children.len(), 1);
        let column_child = &column_children[0];
        assert_eq!(column_child.rect, area);

        let inner_row_children = column_child.widget.children(column_child.layout);
        assert_eq!(inner_row_children.len(), 1);
        let inner_row_child = &inner_row_children[0];
        assert_eq!(inner_row_child.rect, area);

        let leaf_children = inner_row_child.widget.children(inner_row_child.layout);
        assert_eq!(leaf_children.len(), 1);
        assert_eq!(leaf_children[0].rect, area);
        assert_eq!(leaf_children[0].widget.id(), Some(&WidgetId::new("leaf")));
    }

    #[test]
    fn grid_places_children_in_explicit_cells() {
        let container = Container::new(
            WidgetId::new("grid"),
            Flow::Grid {
                columns: vec![GridTrack::Fixed(4.0), GridTrack::Fixed(4.0)],
                rows: vec![GridTrack::Fixed(2.0), GridTrack::Fixed(2.0)],
            },
        )
        .with_children([
            Child::new(leaf("tl")).with_grid(GridPlacement::new(0, 0)),
            Child::new(leaf("br")).with_grid(GridPlacement::new(1, 1)),
        ]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 8.0, 4.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 4.0, 2.0));
        assert_eq!(layout.children[1].rect, Rect::new(4.0, 2.0, 4.0, 2.0));
    }

    #[test]
    fn grid_auto_places_children_with_no_placement_row_major() {
        let container = Container::new(
            WidgetId::new("grid"),
            Flow::Grid {
                columns: vec![GridTrack::Fixed(4.0), GridTrack::Fixed(4.0)],
                rows: vec![GridTrack::Fixed(2.0), GridTrack::Fixed(2.0)],
            },
        )
        .with_children([
            Child::new(leaf("a")),
            Child::new(leaf("b")),
            Child::new(leaf("c")),
        ]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 8.0, 4.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 4.0, 2.0));
        assert_eq!(layout.children[1].rect, Rect::new(4.0, 0.0, 4.0, 2.0));
        assert_eq!(layout.children[2].rect, Rect::new(0.0, 2.0, 4.0, 2.0));
    }

    #[test]
    fn grid_placement_spans_multiple_cells() {
        let container = Container::new(
            WidgetId::new("grid"),
            Flow::Grid {
                columns: vec![GridTrack::Fixed(4.0), GridTrack::Fixed(4.0)],
                rows: vec![GridTrack::Fixed(2.0), GridTrack::Fixed(2.0)],
            },
        )
        .with_children([
            Child::new(leaf("wide")).with_grid(GridPlacement::new(0, 0).with_span(1, 2))
        ]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 8.0, 4.0));
        assert_eq!(layout.children[0].rect, Rect::new(0.0, 0.0, 8.0, 2.0));
    }

    #[test]
    fn measure_is_children_end_to_end_plus_gap() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_children([Child::new(leaf("a")), Child::new(leaf("b"))])
            .with_style(StackStyle {
                gap: 1.0,
                ..StackStyle::default()
            });
        let c = ctx();
        let natural = Primitive::measure(&container, &c, Size::new(100.0, 100.0));
        // Each empty `TextDisplay` leaf measures a `0.0`-wide natural
        // size, so the row's own combined width is just the one gap
        // between them, quantised the same way `stack_rects` quantises
        // it.
        let gap = quantise_spacing_horizontal(1.0, c.char_width);
        assert_eq!(natural.width, Some(gap));
    }

    #[test]
    fn frame_chrome_insets_the_single_child_by_the_border() {
        let container = Container::new(WidgetId::new("frame"), Flow::Row)
            .with_chrome(Chrome::Frame)
            .with_children([Child::new(leaf("a"))]);
        let layout = Primitive::layout(&container, &ctx(), Rect::new(0.0, 0.0, 10.0, 4.0));
        // `ctx()` is a cell-grid ctx (`char_width == line_height == 1.0`),
        // so the border costs exactly one cell on every side.
        assert_eq!(layout.children[0].rect, Rect::new(1.0, 1.0, 8.0, 2.0));
    }

    #[test]
    fn group_chrome_insets_children_exactly_like_frame() {
        let frame = Container::new(WidgetId::new("f"), Flow::Row)
            .with_chrome(Chrome::Frame)
            .with_children([Child::new(leaf("a"))]);
        let group = Container::new(WidgetId::new("g"), Flow::Row)
            .with_chrome(Chrome::Group {
                caption: "Settings".into(),
            })
            .with_children([Child::new(leaf("a"))]);
        let rect = Rect::new(0.0, 0.0, 10.0, 4.0);
        assert_eq!(
            Primitive::layout(&frame, &ctx(), rect).children[0].rect,
            Primitive::layout(&group, &ctx(), rect).children[0].rect
        );
    }

    #[test]
    fn fill_and_none_chrome_add_no_inset() {
        let none =
            Container::new(WidgetId::new("none"), Flow::Row).with_children([Child::new(leaf("a"))]);
        let fill = Container::new(WidgetId::new("fill"), Flow::Row)
            .with_chrome(Chrome::Fill)
            .with_children([Child::new(leaf("a"))]);
        let rect = Rect::new(0.0, 0.0, 10.0, 4.0);
        let expected = Rect::new(0.0, 0.0, 10.0, 4.0);
        assert_eq!(
            Primitive::layout(&none, &ctx(), rect).children[0].rect,
            expected
        );
        assert_eq!(
            Primitive::layout(&fill, &ctx(), rect).children[0].rect,
            expected
        );
    }

    #[test]
    fn measure_outsets_frame_chrome_by_the_border_on_each_side() {
        let none =
            Container::new(WidgetId::new("none"), Flow::Row).with_children([Child::new(leaf("a"))]);
        let frame = Container::new(WidgetId::new("frame"), Flow::Row)
            .with_chrome(Chrome::Frame)
            .with_children([Child::new(leaf("a"))]);
        let c = ctx();
        let none_natural = Primitive::measure(&none, &c, Size::new(100.0, 100.0));
        let frame_natural = Primitive::measure(&frame, &c, Size::new(100.0, 100.0));
        assert_eq!(frame_natural.width, none_natural.width.map(|w| w + 2.0));
        assert_eq!(frame_natural.height, none_natural.height.map(|h| h + 2.0));
    }

    /// A row that already fits at every child's natural size never runs
    /// the adapt pass's collapse/shed steps — every child stays
    /// [`AdaptState::Shown`] and [`AdaptReport::floor_reached`] is
    /// `false`, the same as before this field existed.
    #[test]
    fn everything_fitting_reports_every_child_shown() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_children([fixed_child("a", 3.0), fixed_child("b", 3.0)]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 20.0, 1.0));
        let report = layout.adapt.expect("Row always reports an adapt pass");
        assert_eq!(report.states, vec![AdaptState::Shown, AdaptState::Shown]);
        assert!(!report.floor_reached);
    }

    /// Three children, the middle one at [`Priority::LOW`]: once the row
    /// doesn't fit at natural size, the adapt pass collapses the
    /// low-priority one to its floor first — the other two stay at their
    /// own natural width, unchanged.
    #[test]
    fn adapt_collapses_the_lowest_priority_child_first() {
        let container = Container::new(WidgetId::new("row"), Flow::Row).with_children([
            fixed_child("a", 10.0),
            fixed_child("b", 10.0)
                .with_priority(Priority::LOW)
                .with_floor(2.0),
            fixed_child("c", 10.0),
        ]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 24.0, 1.0));
        let report = layout.adapt.expect("Row always reports an adapt pass");
        assert_eq!(
            report.states,
            vec![AdaptState::Shown, AdaptState::Collapsed, AdaptState::Shown]
        );
        assert!(!report.floor_reached);
        // The collapsed child is sized to its own floor (2.0), not
        // dropped from the row — it still has a slot, just a narrower one.
        assert_eq!(layout.children[1].rect.width, 2.0);
        assert_eq!(layout.children[0].rect.width, 10.0);
        assert_eq!(layout.children[2].rect.width, 10.0);
    }

    /// [`Overflow::Clip`] (the default): once every child has collapsed to
    /// its own floor and the row still doesn't fit, nothing sheds —
    /// [`AdaptReport::floor_reached`] reports it instead, and
    /// [`Container::menu_projection`] stays empty.
    #[test]
    fn clip_overflow_reports_the_floor_and_projects_nothing() {
        let container = Container::new(WidgetId::new("row"), Flow::Row).with_children([
            fixed_child("a", 10.0).with_floor(8.0),
            fixed_child("b", 10.0).with_floor(8.0),
        ]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 10.0, 1.0));
        let report = layout.adapt.as_ref().expect("Row always reports adapt");
        assert_eq!(
            report.states,
            vec![AdaptState::Collapsed, AdaptState::Collapsed]
        );
        assert!(report.floor_reached);
        assert!(container.menu_projection(&layout).is_empty());
    }

    /// [`Overflow::Menu`]: once every child has collapsed and the row
    /// still doesn't fit, the lowest-priority child sheds into the
    /// overflow menu instead of clipping, and
    /// [`Container::menu_projection`] reports it by reference.
    #[test]
    fn menu_overflow_sheds_into_the_projection() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_overflow(Overflow::Menu)
            .with_children([
                fixed_child("a", 10.0).with_floor(8.0),
                fixed_child("b", 10.0)
                    .with_priority(Priority::LOW)
                    .with_floor(8.0),
            ]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 10.0, 1.0));
        let report = layout.adapt.as_ref().expect("Row always reports adapt");
        assert_eq!(
            report.states,
            vec![AdaptState::Collapsed, AdaptState::Overflowed]
        );
        assert!(!report.floor_reached);
        // The shed child is still laid out (a zero-size rect), never
        // painted over the surviving one.
        assert_eq!(layout.children[1].rect.width, 0.0);

        let projected = container.menu_projection(&layout);
        assert_eq!(projected.len(), 1);
        assert_eq!(projected[0].widget.id(), Some(&WidgetId::new("b")));
    }

    /// A leaf measuring `measured` wide, sized [`SectionSize::Fixed`]`(fixed)`.
    fn fixed_size_child(id: &str, measured: f32, fixed: u16) -> Child {
        Child::new(FixedWidth::new(id, measured)).with_size(StackChild {
            size: SectionSize::Fixed(fixed),
            ..StackChild::default()
        })
    }

    /// A [`SectionSize::Fixed`] child is counted at its fixed size, not
    /// its (smaller) measurement: two `Fixed(20)` children over 5-wide
    /// leaves don't fit 30, so [`Overflow::Menu`] sheds one, and the
    /// surviving rect is the 20 the report counted.
    #[test]
    fn fixed_children_adapt_by_their_fixed_size_not_their_measurement() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_overflow(Overflow::Menu)
            .with_children([
                fixed_size_child("a", 5.0, 20),
                fixed_size_child("b", 5.0, 20).with_priority(Priority::LOW),
            ]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 30.0, 1.0));
        let report = layout.adapt.as_ref().expect("Row always reports adapt");
        assert_eq!(
            report.states,
            vec![AdaptState::Shown, AdaptState::Overflowed]
        );
        assert!(!report.floor_reached);
        assert_eq!(layout.children[0].rect.width, 20.0);
        assert_eq!(layout.children[1].rect.width, 0.0);
        let projected = container.menu_projection(&layout);
        assert_eq!(projected.len(), 1);
        assert_eq!(projected[0].widget.id(), Some(&WidgetId::new("b")));
    }

    /// The reverse: a `Fixed(2)` child whose leaf measures 50 only ever
    /// takes 2, so a 10-wide row of it and a 5-wide sibling fits with
    /// nothing collapsed or shed.
    #[test]
    fn small_fixed_child_with_a_large_measurement_is_not_shed() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_overflow(Overflow::Menu)
            .with_children([
                fixed_size_child("a", 50.0, 2)
                    .with_priority(Priority::LOW)
                    .with_floor(1.0),
                fixed_child("b", 5.0),
            ]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 10.0, 1.0));
        let report = layout.adapt.as_ref().expect("Row always reports adapt");
        assert_eq!(report.states, vec![AdaptState::Shown, AdaptState::Shown]);
        assert!(!report.floor_reached);
        assert_eq!(layout.children[0].rect.width, 2.0);
        assert_eq!(layout.children[1].rect.width, 5.0);
    }

    /// A collapsed child's `min` wins over a smaller [`Child::floor`] in
    /// both the report and the rect: the floor counted is the clamped 6,
    /// so a 12-wide row of two 10-wide children floored at 2 (min 6) still
    /// can't fit and sheds one under [`Overflow::Menu`].
    #[test]
    fn collapsed_floor_is_clamped_by_min_in_report_and_rects() {
        let min_child = |id: &str| {
            Child::new(FixedWidth::new(id, 10.0))
                .with_size(StackChild {
                    size: SectionSize::Content,
                    min: Some(7.0),
                    max: None,
                })
                .with_floor(2.0)
        };
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_overflow(Overflow::Menu)
            .with_children([min_child("a"), min_child("b").with_priority(Priority::LOW)]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 12.0, 1.0));
        let report = layout.adapt.as_ref().expect("Row always reports adapt");
        assert_eq!(
            report.states,
            vec![AdaptState::Collapsed, AdaptState::Overflowed]
        );
        assert!(!report.floor_reached);
        // Collapsed to its floor, clamped up to its min — 7, not 2.
        assert_eq!(layout.children[0].rect.width, 7.0);
        assert_eq!(layout.children[1].rect.width, 0.0);
    }

    /// Flexible (default [`SectionSize::EqualShare`]) children share the
    /// room [`stack_rects`] has without overflowing it, so the adapt pass
    /// never reports the floor for them, however wide their leaves measure.
    #[test]
    fn flexible_children_never_reach_the_floor() {
        let container = Container::new(WidgetId::new("row"), Flow::Row).with_children([
            Child::new(FixedWidth::new("a", 50.0)),
            Child::new(FixedWidth::new("b", 50.0)),
        ]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 10.0, 1.0));
        let report = layout.adapt.as_ref().expect("Row always reports adapt");
        assert_eq!(report.states, vec![AdaptState::Shown, AdaptState::Shown]);
        assert!(!report.floor_reached);
        assert_eq!(layout.children[0].rect.width, 5.0);
        assert_eq!(layout.children[1].rect.width, 5.0);
    }

    /// A [`StackStyle::wrap`] row wraps a child that doesn't fit onto the
    /// next line instead of shedding it: no adapt report, nothing
    /// projected, every child laid out at its own size.
    #[test]
    fn wrapping_row_skips_the_adapt_pass() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_style(StackStyle {
                wrap: true,
                ..StackStyle::default()
            })
            .with_overflow(Overflow::Menu)
            .with_children([
                fixed_child("a", 8.0).with_floor(4.0),
                fixed_child("b", 8.0)
                    .with_priority(Priority::LOW)
                    .with_floor(4.0),
            ]);
        let layout = Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 10.0, 4.0));
        assert!(layout.adapt.is_none());
        assert!(container.menu_projection(&layout).is_empty());
        assert_eq!(layout.children[0].rect.width, 8.0);
        assert_eq!(layout.children[1].rect.width, 8.0);
        assert!(layout.children[1].rect.y > layout.children[0].rect.y);
    }

    /// [`Density::Compact`] tightens the gap between children to `0.0`
    /// before the adapt pass runs, on top of [`StackStyle::gap`] — a host
    /// under room pressure gets the gap back without any child needing to
    /// collapse.
    #[test]
    fn compact_density_zeroes_the_gap_before_adapting() {
        let container = Container::new(WidgetId::new("row"), Flow::Row)
            .with_style(StackStyle {
                gap: 1.0,
                ..StackStyle::default()
            })
            .with_children([fixed_child("a", 5.0), fixed_child("b", 5.0)]);
        // Natural total with the 1.0 gap is 11.0 — doesn't fit 10.0, so a
        // comfortable pass reports the floor (nothing to collapse/shed).
        let comfortable =
            Primitive::layout(&container, &pixel_ctx(), Rect::new(0.0, 0.0, 10.0, 1.0));
        assert!(
            comfortable
                .adapt
                .as_ref()
                .expect("Row always reports adapt")
                .floor_reached
        );

        // The same row under Compact density loses the gap (10.0 total)
        // and fits exactly, with nothing collapsed or shed.
        let compact_ctx = pixel_ctx().with_density(Density::Compact);
        let compact = Primitive::layout(&container, &compact_ctx, Rect::new(0.0, 0.0, 10.0, 1.0));
        let report = compact.adapt.as_ref().expect("Row always reports adapt");
        assert_eq!(report.states, vec![AdaptState::Shown, AdaptState::Shown]);
        assert!(!report.floor_reached);

        // The rects the Compact pass actually hands back agree with the
        // report: no gap between them, and both fit inside the 10.0-wide
        // area instead of overflowing it.
        assert_eq!(compact.children.len(), 2);
        let a_rect = compact.children[0].rect;
        let b_rect = compact.children[1].rect;
        assert_eq!(a_rect.width, 5.0);
        assert_eq!(b_rect.width, 5.0);
        assert_eq!(a_rect.x + a_rect.width, b_rect.x);
        assert!(b_rect.x + b_rect.width <= 10.0);
    }

    /// Cell-grid chrome paint — `BufferCellSurface` over a plain ratatui
    /// `Buffer`, the same harness every other primitive's own cell-paint
    /// unit tests use.
    #[cfg(feature = "tui")]
    mod cell_chrome {
        use super::*;
        use ratatui::buffer::Buffer;

        fn cell_char(buf: &Buffer, x: u16, y: u16) -> char {
            buf[(x, y)].symbol().chars().next().unwrap_or(' ')
        }

        fn paint(container: &Container, rect: Rect, buf: &mut Buffer) {
            let layout = Primitive::layout(container, &ctx(), rect);
            container.paint_cells(
                &layout,
                &mut crate::tui::BufferCellSurface::new(buf),
                &crate::PaintEnv::new(&crate::Theme::default(), &crate::Style::default()),
            );
        }

        #[test]
        fn fill_chrome_fills_every_cell_no_border() {
            let container =
                Container::new(WidgetId::new("fill"), Flow::Row).with_chrome(Chrome::Fill);
            let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, 6, 3));
            paint(&container, Rect::new(0.0, 0.0, 6.0, 3.0), &mut buf);
            // A plain fill paints a blank glyph everywhere, not a border
            // corner.
            assert_eq!(cell_char(&buf, 0, 0), ' ');
            assert_eq!(cell_char(&buf, 3, 1), ' ');
        }

        #[test]
        fn frame_chrome_strokes_a_square_border() {
            let container =
                Container::new(WidgetId::new("frame"), Flow::Row).with_chrome(Chrome::Frame);
            let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, 6, 3));
            paint(&container, Rect::new(0.0, 0.0, 6.0, 3.0), &mut buf);
            assert_eq!(cell_char(&buf, 0, 0), '┌');
            assert_eq!(cell_char(&buf, 5, 0), '┐');
            assert_eq!(cell_char(&buf, 0, 2), '└');
            assert_eq!(cell_char(&buf, 5, 2), '┘');
        }

        #[test]
        fn group_chrome_writes_the_caption_into_the_top_border() {
            let container =
                Container::new(WidgetId::new("group"), Flow::Row).with_chrome(Chrome::Group {
                    caption: "Hi".into(),
                });
            let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, 10, 3));
            paint(&container, Rect::new(0.0, 0.0, 10.0, 3.0), &mut buf);
            let top_row: String = (0..10).map(|x| cell_char(&buf, x, 0)).collect();
            assert!(
                top_row.contains("Hi"),
                "caption must land in the top border row: {top_row:?}"
            );
            // The border's own corners still stand either side of it.
            assert_eq!(cell_char(&buf, 0, 0), '┌');
            assert_eq!(cell_char(&buf, 9, 0), '┐');
        }
    }

    /// Pixel chrome paint — a recording `PaintSurface` double, the same
    /// shape `primitives::date_picker`'s own pixel tests use, so these run
    /// on any host without a real Cairo/CoreGraphics/Direct2D surface.
    mod pixel_chrome {
        use super::*;
        use crate::backend::ImagePaintResult;
        use crate::event::{Point, Viewport};
        use crate::types::Color;
        use crate::Image;

        #[derive(Default)]
        struct RecordingSurface {
            fills: Vec<(Rect, Color)>,
            /// `(rect, radius, color)`.
            rounded_fills: Vec<(Rect, f32, Color)>,
            /// `(rect, radius, color, stroke_width)`.
            rounded_strokes: Vec<(Rect, f32, Color, f32)>,
            clips: Vec<Rect>,
        }

        impl PaintSurface for RecordingSurface {
            fn surface_begin_frame(&mut self, _viewport: Viewport) {}
            fn surface_end_frame(&mut self) {}
            fn surface_viewport(&self) -> Viewport {
                Viewport::new(200.0, 100.0, 1.0)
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
            }
            fn surface_fill_rounded_rect(&mut self, rect: Rect, radius: f32, color: Color) {
                self.rounded_fills.push((rect, radius, color));
            }
            fn surface_stroke_rect(&mut self, rect: Rect, color: Color, stroke_width: f32) {
                self.rounded_strokes.push((rect, 0.0, color, stroke_width));
            }
            fn surface_stroke_rounded_rect(
                &mut self,
                rect: Rect,
                radius: f32,
                color: Color,
                stroke_width: f32,
            ) {
                self.rounded_strokes
                    .push((rect, radius, color, stroke_width));
            }
            fn surface_draw_text_run(&mut self, _rect: Rect, _text: &str, _color: Color) {}
            fn surface_draw_line(&mut self, _from: Point, _to: Point, _color: Color, _w: f32) {}
            fn surface_push_clip(&mut self, rect: Rect) {
                self.clips.push(rect);
            }
            fn surface_pop_clip(&mut self) {}
            fn surface_draw_image(&mut self, _rect: Rect, _image: &Image) -> ImagePaintResult {
                ImagePaintResult::Unsupported
            }
        }

        fn paint(container: &Container, rect: Rect) -> (RecordingSurface, ContainerLayout) {
            let layout = Primitive::layout(container, &ctx(), rect);
            let mut surface = RecordingSurface::default();
            let theme = crate::Theme::default();
            let style = crate::Style::default();
            Primitive::paint(
                container,
                &layout,
                &mut surface,
                &crate::PaintEnv::new(&theme, &style),
            );
            (surface, layout)
        }

        #[test]
        fn fill_chrome_paints_a_plain_fill_with_no_border() {
            let container =
                Container::new(WidgetId::new("fill"), Flow::Row).with_chrome(Chrome::Fill);
            let (surface, _) = paint(&container, Rect::new(0.0, 0.0, 40.0, 20.0));
            assert_eq!(surface.fills.len(), 1);
            assert!(surface.rounded_fills.is_empty());
            assert!(surface.rounded_strokes.is_empty());
        }

        /// Acceptance scenario the review flagged: on a pixel surface
        /// `Chrome::Group`'s caption patch has nowhere to sit except a
        /// band [`Container::chrome_geometry`] reserves above the border,
        /// so it must land entirely inside the container's own rect and
        /// never overlap the first child's rect — whatever
        /// [`Container::spacing`]'s margin/padding are (both default to
        /// zero here, the tightest case).
        #[test]
        fn group_chrome_caption_stays_inside_rect_and_off_the_first_child() {
            let container = Container::new(WidgetId::new("group"), Flow::Row)
                .with_chrome(Chrome::Group {
                    caption: "Settings".into(),
                })
                .with_children([Child::new(leaf("a"))]);
            let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
            // A pixel-mode ctx matching `RecordingSurface`'s own
            // `surface_char_width`/`surface_line_height`, so `layout`'s
            // caption-band reservation (approximated from `line_height`)
            // lines up with `paint`'s (the caption's real measured
            // height, also `16.0` on this double) exactly.
            let pixel_ctx = LayoutCtx::new(16.0, 8.0, false);
            let layout = Primitive::layout(&container, &pixel_ctx, rect);
            let mut surface = RecordingSurface::default();
            let theme = crate::Theme::default();
            let style = crate::Style::default();
            Primitive::paint(
                &container,
                &layout,
                &mut surface,
                &crate::PaintEnv::new(&theme, &style),
            );

            let container_rect = layout.area;
            let child_rect = layout.children[0].rect;

            let within = |outer: Rect, inner: Rect| {
                inner.x >= outer.x
                    && inner.y >= outer.y
                    && inner.x + inner.width <= outer.x + outer.width
                    && inner.y + inner.height <= outer.y + outer.height
            };

            // The caption patch is the only plain (non-rounded) fill
            // `paint_chrome` issues for `Group`. The child may paint its
            // own background fill inside its rect (whether it does
            // depends on the enabled features), so those are excluded.
            let chrome_fills: Vec<_> = surface
                .fills
                .iter()
                .filter(|(r, _)| !within(child_rect, *r))
                .collect();
            assert_eq!(
                chrome_fills.len(),
                1,
                "expected exactly the caption's own patch fill: {:?}",
                surface.fills
            );
            let patch = chrome_fills[0].0;
            let intersects = |a: Rect, b: Rect| {
                a.x < b.x + b.width
                    && b.x < a.x + a.width
                    && a.y < b.y + b.height
                    && b.y < a.y + a.height
            };
            assert!(
                within(container_rect, patch),
                "caption patch {patch:?} must lie inside the container's own rect {container_rect:?}"
            );
            assert!(
                !intersects(patch, child_rect),
                "caption patch {patch:?} must not overlap the first child's rect {child_rect:?}"
            );
        }

        #[test]
        fn frame_chrome_paints_rounded_fill_and_border() {
            let container =
                Container::new(WidgetId::new("frame"), Flow::Row).with_chrome(Chrome::Frame);
            let (surface, _) = paint(&container, Rect::new(0.0, 0.0, 40.0, 20.0));
            assert_eq!(surface.rounded_fills.len(), 1);
            assert_eq!(surface.rounded_strokes.len(), 1);
            assert_eq!(
                surface.rounded_fills[0].1,
                crate::Style::default().corner_radius
            );
        }

        /// Acceptance scenario: a selected tile paints its [`Chrome::Frame`]
        /// with the theme's selection colours — still rounded, the "rounded
        /// highlight" a selected card reads by.
        #[test]
        fn selected_frame_chrome_paints_the_selection_colours_rounded() {
            let container = Container::new(WidgetId::new("tile"), Flow::Row)
                .with_chrome(Chrome::Frame)
                .with_selected(true);
            let (surface, _) = paint(&container, Rect::new(0.0, 0.0, 40.0, 20.0));
            let theme = crate::Theme::default();
            assert_eq!(surface.rounded_fills[0].2, theme.selected_bg);
            assert_eq!(surface.rounded_strokes[0].2, theme.accent_fg);
            assert!(
                surface.rounded_fills[0].1 > 0.0,
                "selection must still be rounded"
            );
        }

        #[test]
        fn chrome_clips_children_fill_does_not() {
            let framed =
                Container::new(WidgetId::new("frame"), Flow::Row).with_chrome(Chrome::Frame);
            let (surface, _) = paint(&framed, Rect::new(0.0, 0.0, 40.0, 20.0));
            assert_eq!(surface.clips.len(), 1);

            let none = Container::new(WidgetId::new("none"), Flow::Row);
            let (surface, _) = paint(&none, Rect::new(0.0, 0.0, 40.0, 20.0));
            assert!(surface.clips.is_empty());
        }
    }
}
