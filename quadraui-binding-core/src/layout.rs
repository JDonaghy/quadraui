//! The retained layout-tree descriptor model a binding's render callback
//! decodes into: `LayoutNode` and its `Row`/`Column`/`Grid`/`Leaf`/`Split`/
//! `Tabs`/`SidebarPanel`/`SplitTree` shapes, each paired with the
//! `quadraui` descriptor(s) it carries. A binding owns decoding its own
//! wire format (a Python `dict`, a JS object, ...) into these types; this
//! module owns what the decoded shape looks like and how it paints
//! ([`crate::render::paint_layout`]).

use std::collections::HashSet;
use std::rc::Rc;

use quadraui::{
    Align, Chrome, Justify, Rect, ScrollAxis, SectionSize, SidebarPanel, Spacing, Split, SplitTree,
    Style, TabBar,
};

use quadraui::layout::{grid_cell_rects, GridTrack};
use quadraui::primitive::{DynWidget, Units};

use crate::DecodeError;

/// One node of a render callback's layout tree: a `Row`/`Column` container
/// holding child nodes, a `Leaf` wrapping one id-addressable primitive
/// descriptor, a `Split` holding exactly two named child nodes divided by a
/// draggable ratio, a `Tabs` holding a tab strip plus one content subtree
/// per tab (of which only the selected one paints), a `SidebarPanel`
/// holding one chrome descriptor plus a single content
/// subtree, a `SplitTree` holding an arbitrarily nested divider tree of
/// content subtrees, a `Scroll` holding one content subtree painted at
/// its own natural size and offset inside a clipped viewport, a `Grid`
/// holding one child subtree per cell of a two-dimensional column/row
/// track grid, a `Styled` wrapper applying a [`StyleOverride`] to one
/// wrapped subtree, or a `TitleBarContent` wrapper marking one wrapped
/// subtree (e.g. a `command_center` leaf) as title-bar content.
pub enum LayoutNode {
    Row(LayoutContainer),
    Column(LayoutContainer),
    Grid(LayoutGrid),
    Leaf(LayoutLeaf),
    Split(LayoutSplit),
    Tabs(LayoutTabs),
    SidebarPanel(LayoutSidebarPanel),
    SplitTree(LayoutSplitTree),
    Scroll(LayoutScroll),
    Styled(LayoutStyled),
    TitleBarContent(Box<LayoutNode>),
}

impl LayoutNode {
    /// Peels every nested [`LayoutNode::Styled`] wrapper, returning the
    /// first node underneath that isn't one. A `"style"` key is purely
    /// cosmetic — it never changes what a node structurally *is* — so
    /// every structural match against a node's own kind (a scroll's
    /// content being a `Row`/`Column` vs. an atomic leaf, a direct scroll
    /// child being a `Leaf`, a leaf's descriptor kind) must match against
    /// this, not the raw (possibly `Styled`) node, or a purely cosmetic
    /// `"style"` sibling key would silently change that structural
    /// decision — see `crate::render::scroll_content_slots`,
    /// `natural_main_length`, `is_offset_windowed_leaf`,
    /// `offset_windowed_leaf_scrolled_to_offset`, and
    /// `crate::host::resolve_layout_node`'s own `LayoutNode::Scroll` arm,
    /// each of which calls this (or [`Self::unstyled_mut`]) rather than
    /// matching the node directly. The override(s) peeled off here still
    /// apply to the subtree's own *paint* — see
    /// `crate::render::push_styled_scope`, which brackets
    /// `Backend::set_theme`/`set_style` around the same nested layers this
    /// unwraps, so a caller that needs the structural node AND the correct
    /// paint state calls both.
    pub fn unstyled(&self) -> &LayoutNode {
        let mut node = self;
        while let LayoutNode::Styled(styled) = node {
            node = &styled.node;
        }
        node
    }

    /// [`Self::unstyled`]'s mutable counterpart, for a resolve pass that
    /// needs to mutate the real node underneath any `Styled` wrapper(s)
    /// (`crate::host::resolve_layout_node`'s `LayoutNode::Scroll` arm,
    /// which writes a resolved cursor/scroll position back onto a content
    /// child).
    pub fn unstyled_mut(&mut self) -> &mut LayoutNode {
        let mut node = self;
        while let LayoutNode::Styled(styled) = node {
            node = &mut styled.node;
        }
        node
    }
}

/// A [`LayoutNode::Styled`]'s decoded shape: a [`StyleOverride`] paired
/// with the single wrapped subtree it applies to. Every node kind's own
/// `"style"` wire sibling key decodes to this wrapper around whatever node
/// the rest of that same dict already decoded to — see
/// `crate::wire::layout_node_from_value`'s own wrapping, applied uniformly
/// after the row/column/split/tabs/sidebar_panel/split_tree/scroll/
/// leaf dispatch, so every node kind gets the same `"style"` key for free
/// rather than each needing its own decode of it.
///
/// `style` is boxed for the same reason `node` already is:
/// [`StyleOverride`] covers every [`quadraui::Theme`]/[`quadraui::Style`]
/// token, so storing it inline here would make this (and therefore
/// [`LayoutNode::Styled`], and every other node kind that nests a
/// `LayoutNode` by value) the dominant size of the whole [`LayoutNode`]
/// enum. Every read site reaches straight through the box via `Deref`
/// (`styled.style.bg`, `styled.style.apply_theme(..)`), so only a
/// construction site (`LayoutStyled { style: Box::new(..), .. }`) ever
/// needs to know it's boxed.
pub struct LayoutStyled {
    pub style: Box<StyleOverride>,
    pub node: Box<LayoutNode>,
}

/// The binding-agnostic resolution engine for a `"style"`/`"class"` wire
/// override — [`StyleOverride`] (the scoped [`quadraui::Theme`]/
/// [`quadraui::Style`] token subset, with `font_family`/`font_size`/
/// `font_weight` and `hover`/`pressed`/`focus` branches), [`FontWeight`],
/// [`StyleSets`] (the named-class registry, with the `primary`/
/// `secondary`/`danger`/`subtle` built-ins) and [`style_override_tokens!`]
/// (the single token table both this crate's wire decode and the core
/// struct expand from) live in [`quadraui::style_override`] — re-exported
/// here under their original paths
/// (`quadraui_binding_core::layout::StyleOverride`, etc.) so this crate's
/// own public surface, and `wire/style.rs`'s decode built on top of them,
/// are unaffected. See that module's own doc for the full token-mapping
/// table and the built-in style-set table.
///
/// `StyleOverride::resolve` takes plain `is_hovered`/`is_pressed`/
/// `is_focused` booleans rather than a tag enum: a three-variant
/// branch-picker type named `InteractionState` would sit in the same
/// crate as the unrelated `quadraui::InteractionState` (the hover/pressed
/// *tracking store* keyed by `WidgetId` that `PaintEnv` reads), so this
/// crate derives the three booleans from its own hit-test/focus tracking
/// at each call site instead of naming a tag type at all.
pub use quadraui::style_override::{FontWeight, StyleOverride, StyleSets, BUILTIN_STYLE_SET_NAMES};
pub use quadraui::style_override_tokens;

/// A [`LayoutNode::Row`]/[`LayoutNode::Column`]'s decoded shape: its child
/// slots ([`LayoutChild`], each pairing one child node with its own
/// main-axis size/min/max) paired with the [`Spacing`] (`padding`/`margin`/
/// `gap`), the main-axis [`Justify`]/cross-axis [`Align`], and `wrap` the
/// render callback's `"row"`/`"column"` dict declared alongside them — see
/// `crate::wire::layout_node_from_value`'s decode for the wire shape.
/// `spacing`/`justify`/`align` each default to no inset/no gap/`Start`/
/// `Stretch`, `wrap` defaults to `false`, and every child's own size
/// defaults to [`SectionSize::EqualShare`] with no min/max, so an existing
/// tree with none of these keys paints the same shares as before they
/// existed: every child gets the same share of the full container, the way
/// [`quadraui::layout::stack::split_rects_with_gap`] (this container's own
/// predecessor) always divided it — down to floating-point tolerance, not
/// necessarily the identical bit pattern, since the two now reach that
/// share by different arithmetic (see
/// `crate::render::layout_container_rects`).
///
/// `wrap: true` flows children onto a new line, stacked along the cross
/// axis, once the next child would overflow the container's main-axis
/// extent — CSS flexbox's `flex-wrap: wrap`, restricted to a single
/// direction (no `wrap-reverse`). See
/// `quadraui::layout::stack::stack_rects` for the multi-line
/// resolution; `justify`/`align` still apply, each scoped to the line a
/// child landed on rather than the container's full extent.
///
/// `id: Some` makes the container clickable: a press no child claims
/// resolves to the innermost such container as
/// [`quadraui::UiEvent::ContainerClicked`] (see
/// [`crate::hit::PaintedHit::Container`]).
///
/// `chrome` is this container's own background/border — the wire's
/// `"border"` sibling key, decoded onto a [`quadraui::Chrome`] the same
/// way an in-tree [`quadraui::Container`] carries one on its own
/// `chrome` field. Defaults to [`Chrome::None`], so an existing `"row"`/
/// `"column"` node with no `"border"` key paints exactly as it always
/// has. `crate::render::paint_layout`'s own `Row`/`Column` arm paints it
/// (through an ad hoc zero-child [`quadraui::Container`], never
/// re-deriving [`Chrome`]'s own paint logic) before this container's
/// children, which [`Self::content_rect`] then places inside the
/// resulting border/padding inset — `crate::host::resolve_layout_node`'s
/// own `Row`/`Column` arm calls the same method, so a nested `Scroll`'s
/// viewport can't diverge from what is actually painted.
pub struct LayoutContainer {
    pub children: Vec<LayoutChild>,
    pub spacing: Spacing,
    pub justify: Justify,
    pub align: Align,
    pub wrap: bool,
    pub id: Option<String>,
    pub chrome: Chrome,
}

impl LayoutContainer {
    /// Builds a container whose every child uses the default
    /// [`LayoutChild::new`] sizing (`EqualShare`, no min/max) and whose
    /// `justify`/`align`/`wrap`/`id`/`chrome` are all their defaults — the
    /// equal-share-only, non-clickable, chromeless shape. Convenient for a
    /// call site that only ever deals in bare
    /// [`LayoutNode`]s (most of this crate's own tests, and any decode
    /// path that hasn't been taught the new per-child keys).
    pub fn new(children: Vec<LayoutNode>, spacing: Spacing) -> Self {
        Self {
            children: children.into_iter().map(LayoutChild::new).collect(),
            spacing,
            justify: Justify::default(),
            align: Align::default(),
            wrap: false,
            id: None,
            chrome: Chrome::default(),
        }
    }

    /// This container's children inset inside `area`: margin, then
    /// [`Self::chrome`]'s own border (and, on a pixel surface,
    /// [`quadraui::Chrome::caption_band`]'s layout-time approximation of
    /// a [`Chrome::Group`] caption's reserved height), then
    /// [`Self::spacing`]'s padding — the same box-model order an in-tree
    /// [`quadraui::Container`] resolves for its own children. A plain
    /// `Chrome::None` container (the pre-`chrome` default) takes the
    /// `margin`-then-`padding` shortcut [`Spacing::inset`] already
    /// resolved for every `Row`/`Column` before this field existed, so
    /// an existing tree with no `"border"` key sees the exact same rect.
    ///
    /// Called from both [`crate::render::paint_layout`] (painting
    /// children into the rect this resolves) and
    /// [`crate::host::resolve_layout_node`] (resolving nested container
    /// state, e.g. a `Scroll`'s viewport, against the same rect) — never
    /// duplicated at either call site, so the two can't drift apart.
    pub fn content_rect(
        &self,
        area: Rect,
        style: &Style,
        char_width: f32,
        line_height: f32,
        units: Units,
    ) -> Rect {
        if matches!(self.chrome, Chrome::None) {
            return self.spacing.inset(area, char_width, line_height);
        }
        let border = self.chrome.border_width(style, units);
        let band = self.chrome.caption_band(line_height);
        self.chrome
            .content_rect(area, &self.spacing, char_width, line_height, border, band)
    }
}

/// One [`LayoutContainer`] child slot: the child [`LayoutNode`] itself,
/// paired with the main-axis [`SectionSize`] strategy it resolves under
/// (default [`SectionSize::EqualShare`], the only strategy that existed
/// before per-child sizing), and an optional `min`/`max` clamp in the same
/// portable surface-native-pixel unit [`Spacing`]'s fields use (quantised
/// to a whole native unit at paint time, same as `padding`/`margin`/`gap`
/// — see `crate::render::layout_container_rects`).
pub struct LayoutChild {
    pub node: LayoutNode,
    pub size: SectionSize,
    pub min: Option<f32>,
    pub max: Option<f32>,
}

impl LayoutChild {
    /// A child with the pre-existing default sizing: `EqualShare`, no
    /// min/max.
    pub fn new(node: LayoutNode) -> Self {
        Self {
            node,
            size: SectionSize::default(),
            min: None,
            max: None,
        }
    }
}

/// A [`LayoutNode::Grid`]'s decoded shape: two independent track lists —
/// `columns` along the horizontal axis, `rows` along the vertical one —
/// plus one child subtree per cell, in row-major order (left to right
/// within a row, then top to bottom), and this node's own
/// `padding`/`margin` inset.
///
/// Geometry is [`quadraui::layout::resolve_grid_tracks`]'s, never
/// reimplemented here: both axes resolve through the same
/// `Fixed`/`Content` → `Percent` → `Weight` pass order a `Row`/`Column`
/// child's [`SectionSize`] resolves under, so a two-dimensional dashboard
/// is one node instead of a hand-nested row-of-columns whose cells only
/// line up by accident. There is no `gap` key (a grid's own tracks carry
/// no gutter — a caller wanting one adds `padding` to the cell's own
/// child, or a `Fixed` spacer track), and no id: a grid holds no
/// interaction state of its own, exactly like `Row`/`Column`.
///
/// `children` never exceeds `columns.len() * rows.len()` — a binding's
/// decode rejects an over-full grid rather than silently dropping the
/// overflow. Fewer children than cells is fine: the trailing cells paint
/// nothing.
pub struct LayoutGrid {
    pub columns: Vec<GridTrack>,
    pub rows: Vec<GridTrack>,
    pub children: Vec<LayoutNode>,
    pub spacing: Spacing,
}

impl LayoutGrid {
    /// This grid's cell rects inside `area`, flattened row-major so the
    /// result zips straight against [`Self::children`] — resolved by
    /// [`quadraui::layout::grid_cell_rects`] against the painting
    /// backend's `char_width`/`line_height`. [`crate::render::paint_layout`]
    /// and [`crate::host::resolve_layout_node`] both call this, so the rect
    /// a nested leaf is resolved against is the rect it is painted into.
    pub fn cell_rects(&self, area: Rect, char_width: f32, line_height: f32) -> Vec<Rect> {
        grid_cell_rects(
            &self.columns,
            &self.rows,
            &self.spacing,
            area,
            char_width,
            line_height,
        )
    }
}

/// A [`LayoutNode::Split`]'s decoded shape: the `quadraui::Split` descriptor
/// (its own `id`, `direction`, `ratio`, pane minimums) paired with the two
/// named child nodes it divides. `first`/`second` are full [`LayoutNode`]s,
/// not leaf-only slots, so a pane may itself hold a nested row/column/split.
/// `spacing` is this node's own `padding`/`margin`/`gap` — `gap` is the
/// space between `first` and `second`, inserted after `Split::first_min`/
/// `second_min` are evaluated (see `crate::render::paint_layout`'s
/// `LayoutNode::Split` arm), so a minimum applies to the pane after the
/// gap is already carved out of the available space.
pub struct LayoutSplit {
    pub split: Split,
    pub first: Box<LayoutNode>,
    pub second: Box<LayoutNode>,
    pub spacing: Spacing,
}

/// A [`LayoutNode::Tabs`]'s decoded shape: a `quadraui::TabBar` descriptor
/// built from each tab's title (with `selected`'s item marked active) for
/// painting the strip, paired with `entries` holding the full content
/// subtree behind each tab. A tab group is a `Split` whose `first`/`second`
/// are each a `Tabs` — no separate "group" concept. `spacing` is this
/// node's own `padding`/`margin` (its `gap` is always `0.0` — a `"tabs"`
/// node decodes `"gap"` as an error instead, see
/// `crate::wire::spacing_from_value`), inset around the whole node
/// (strip and content both) before the strip/content split.
pub struct LayoutTabs {
    pub tab_bar: TabBar,
    pub entries: Vec<LayoutTabEntry>,
    pub selected: usize,
    pub spacing: Spacing,
    /// Index of the keyboard-focused tab, decoded from the `"tabs"`
    /// dict's optional `"focused_index"` key. Threaded into a
    /// [`quadraui::TabChrome`] rather than onto `tab_bar` directly — see
    /// that field's doc for why `TabBar` itself stays a plain field.
    pub focused_index: Option<usize>,
}

/// One tab inside a [`LayoutTabs`]: the id that addresses it, and the full
/// [`LayoutNode`] subtree painted beneath the strip while it is selected.
pub struct LayoutTabEntry {
    pub id: String,
    pub content: Box<LayoutNode>,
}

/// A [`LayoutNode::SidebarPanel`]'s decoded shape: the `quadraui::SidebarPanel`
/// chrome descriptor (optional toolbar) paired with the single content
/// subtree painted beneath the toolbar slot.
pub struct LayoutSidebarPanel {
    pub sidebar_panel: SidebarPanel,
    pub content: Box<LayoutNode>,
}

/// A [`LayoutNode::Scroll`]'s decoded shape: a generic scrollable region
/// hosting one content subtree, built on [`quadraui::ScrollView`] for
/// offset clamping, visible-range, and scrollbar geometry — never
/// reimplemented here, see that primitive's own module doc. `content`'s
/// natural size along `axis` becomes `ScrollView::content_len`;
/// [`crate::render::paint_layout`]/[`crate::host::resolve_layout_node`] lay
/// it out at that natural size, offset by the resolved scroll position,
/// and clip to the viewport via `Backend::push_clip`/`Backend::pop_clip`.
/// `id` is a bare `String`, not a `WidgetId`, matching [`LayoutSplitTree::id`]/
/// [`LayoutLeaf::id`]'s own convention — wrapped at each use site instead.
pub struct LayoutScroll {
    pub id: String,
    pub axis: ScrollAxis,
    /// Controlled scroll offset from the wire — `None` means uncontrolled
    /// (the engine owns it, resolved in [`crate::host::resolve_layout_node`]
    /// against [`quadraui::WidgetStateStore`] the same way
    /// [`crate::host::resolve_split_ratio`] resolves a `Split`'s divider).
    /// Unlike `Split::ratio` (a bare `f32` with no "unset" sentinel), this
    /// field is already `Option<f32>`, so `WidgetStateStore::resolve`'s own
    /// controlled/uncontrolled policy applies directly — no baseline latch
    /// needed.
    pub offset: Option<f32>,
    pub content: Box<LayoutNode>,
    /// Inset around the viewport before scroll content is measured/painted
    /// — this node's own `padding`/`margin` (no `gap`: there's only one
    /// content subtree).
    pub spacing: Spacing,
    /// The wire's `"show_scrollbar"`, for either axis. `None` reserves the
    /// gutter and paints the bar on overflow; `Some(true)` also makes the
    /// pane one Tab stop that its axis's arrows, PageUp/PageDown and
    /// Home/End scroll; `Some(false)` reserves no gutter and paints no bar.
    pub show_scrollbar: Option<bool>,
}

impl LayoutScroll {
    /// The scrollbar gutter this pane reserves along its trailing edge:
    /// `line_height`, or zero for `show_scrollbar: false`.
    pub fn scrollbar_gutter(&self, line_height: f32) -> f32 {
        if self.show_scrollbar == Some(false) {
            return 0.0;
        }
        line_height
    }
}

/// A [`LayoutNode::SplitTree`]'s decoded shape: the `quadraui::SplitTree`
/// geometry tree (every leaf position holding a synthetic, internal-only
/// `WidgetId`) paired with `leaves`, the matching content subtree for each
/// leaf position in the same pre-order [`SplitTree::leaf_ids`] would
/// produce. [`crate::render::paint_layout`]'s `LayoutNode::SplitTree` arm zips
/// `SplitTreeLayout::leaves`' resolved rects back against `leaves` by
/// position — the synthetic ids in `tree` are never user-facing and never
/// checked for uniqueness; `id` is the node's own user-supplied id instead.
pub struct LayoutSplitTree {
    pub id: String,
    pub tree: SplitTree,
    pub leaves: Vec<LayoutNode>,
}

/// Shrinks `area`'s leading edge past the part of `inset` (the
/// [`quadraui::Backend::titlebar_control_inset`] union rect, in window
/// coordinates) that overlaps it, clamped to zero width; `y`/`height` pass
/// through. Shared by the resolve and paint `TitleBarContent` arms so both
/// see the same rect.
pub(crate) fn carve_titlebar_leading_edge(area: Rect, inset: Rect) -> Rect {
    if inset.width <= 0.0 {
        return area;
    }
    let carve = (titlebar_leading_extent(inset) - area.x)
        .max(0.0)
        .min(area.width);
    Rect::new(area.x + carve, area.y, area.width - carve, area.height)
}

/// The most [`carve_titlebar_leading_edge`] can take off any area: the
/// inset's trailing x (`inset.x + inset.width`), or zero for an empty
/// inset. A `TitleBarContent`'s natural width adds this so the carve never
/// eats into the wrapped leaf's own natural extent.
pub(crate) fn titlebar_leading_extent(inset: Rect) -> f32 {
    if inset.width <= 0.0 {
        return 0.0;
    }
    (inset.x + inset.width).max(0.0)
}

/// One id-addressable primitive inside a layout tree, decoded from a
/// `{"id": ..., "<kind>": <descriptor>}` dict. `id` is unique across the
/// whole tree ([`validate_unique_leaf_ids`] checks this, called by
/// [`crate::wire::decode_render_output`] after decoding a tree), so a kind
/// may appear more than once (e.g. two `data_table`s side by side) with
/// each instance still addressable on its own.
pub struct LayoutLeaf {
    pub id: String,
    pub descriptor: LeafDescriptor,
}

/// The decoded descriptor carried by a [`LayoutLeaf`]: a kind registered
/// in [`quadraui::widget_kinds!`] or at runtime, decoded through
/// [`quadraui::decode_widget`] into a type-erased
/// [`quadraui::primitive::DynWidget`]. Painted via
/// [`quadraui::DrawsPrimitives::draw_dyn`] (see
/// [`crate::render::paint_leaf`]), hit-tested as a whole area (see
/// [`crate::hit::PaintedHit::Widget`]), and routed to [`DynWidget::handle`]
/// (see [`crate::engine::InteractionEngine::handle`]'s
/// `HitDetail::WidgetBody` arm). `kind` is the matched kind string, kept
/// for diagnostics.
pub enum LeafDescriptor {
    Widget {
        kind: &'static str,
        widget: Rc<dyn DynWidget>,
    },
}

/// Builds the [`DecodeError::Borrow`] [`validate_unique_leaf_ids`]'s walk
/// raises on the first repeated id, naming both the offending `kind` (the
/// node currently being visited -- the second, colliding occurrence of
/// `id`, not whichever earlier node first claimed its namespace) and `id`
/// itself.
fn duplicate_leaf_id_error(what: &str, kind: &str, id: &str) -> DecodeError {
    DecodeError::borrow(
        format!("{what} › {kind}#{id}"),
        format!("duplicate leaf id {id:?}"),
    )
}

/// Walks `node` collecting every leaf and split `id` into one namespace,
/// returning a [`DecodeError`] on the first repeat. A unique id per
/// leaf/split lets host code address one instance unambiguously even when a
/// kind appears more than once, and keeps a split's id from silently
/// shadowing a leaf's. `what` labels the error message the same way every
/// other decoder in this crate does — [`crate::wire::decode_render_output`]
/// passes its own caller-supplied label through unchanged.
///
/// `what` accumulates every ancestor's `kind#id` segment on the way down
/// (the same ` › `-joined shape every other decoder in this crate builds),
/// so a collision five levels into a tree names the whole subtree it was
/// found in, not just the colliding leaf's bare `kind#id` hung directly off
/// the tree's root label.
pub fn validate_unique_leaf_ids(what: &str, node: &LayoutNode) -> Result<(), DecodeError> {
    fn walk(what: &str, node: &LayoutNode, seen: &mut HashSet<String>) -> Result<(), DecodeError> {
        match node {
            LayoutNode::Row(container) | LayoutNode::Column(container) => {
                if let Some(id) = &container.id {
                    if !seen.insert(id.clone()) {
                        return Err(duplicate_leaf_id_error(what, "container", id));
                    }
                }
                for (index, child) in container.children.iter().enumerate() {
                    let context = format!("{what} › children[{index}]");
                    walk(&context, &child.node, seen)?;
                }
                Ok(())
            }
            LayoutNode::Grid(grid) => {
                for (index, child) in grid.children.iter().enumerate() {
                    let context = format!("{what} › cells[{index}]");
                    walk(&context, child, seen)?;
                }
                Ok(())
            }
            LayoutNode::Leaf(leaf) => {
                if !seen.insert(leaf.id.clone()) {
                    return Err(duplicate_leaf_id_error(what, "leaf", &leaf.id));
                }
                Ok(())
            }
            LayoutNode::Split(split) => {
                let id = split.split.id.as_str().to_owned();
                if !seen.insert(id.clone()) {
                    return Err(duplicate_leaf_id_error(what, "split", &id));
                }
                let context = format!("{what} › split#{id}");
                walk(&context, &split.first, seen)?;
                walk(&context, &split.second, seen)
            }
            LayoutNode::Tabs(tabs) => {
                let id = tabs.tab_bar.id.as_str().to_owned();
                if !seen.insert(id.clone()) {
                    return Err(duplicate_leaf_id_error(what, "tabs", &id));
                }
                let context = format!("{what} › tabs#{id}");
                for entry in &tabs.entries {
                    if !seen.insert(entry.id.clone()) {
                        return Err(duplicate_leaf_id_error(&context, "tab", &entry.id));
                    }
                    let entry_context = format!("{context} › tab#{}", entry.id);
                    walk(&entry_context, &entry.content, seen)?;
                }
                Ok(())
            }
            LayoutNode::SidebarPanel(sidebar_node) => {
                let id = sidebar_node.sidebar_panel.id.as_str().to_owned();
                if !seen.insert(id.clone()) {
                    return Err(duplicate_leaf_id_error(what, "sidebar_panel", &id));
                }
                let context = format!("{what} › sidebar_panel#{id}");
                walk(&context, &sidebar_node.content, seen)
            }
            LayoutNode::SplitTree(split_tree) => {
                if !seen.insert(split_tree.id.clone()) {
                    return Err(duplicate_leaf_id_error(what, "split_tree", &split_tree.id));
                }
                let context = format!("{what} › split_tree#{}", split_tree.id);
                for leaf in &split_tree.leaves {
                    walk(&context, leaf, seen)?;
                }
                Ok(())
            }
            LayoutNode::Scroll(scroll_node) => {
                if !seen.insert(scroll_node.id.clone()) {
                    return Err(duplicate_leaf_id_error(what, "scroll", &scroll_node.id));
                }
                let context = format!("{what} › scroll#{}", scroll_node.id);
                walk(&context, &scroll_node.content, seen)
            }
            // A `"style"` wrapper carries no id of its own -- it's purely
            // a paint-time overlay around whatever node it wraps, so this
            // walk passes straight through to it.
            LayoutNode::Styled(styled) => walk(what, &styled.node, seen),
            LayoutNode::TitleBarContent(inner) => walk(what, inner, seen),
        }
    }
    let mut seen = HashSet::new();
    walk(what, node, &mut seen)
}

#[cfg(test)]
mod tests {
    use quadraui::Button;

    use super::*;

    /// A non-default inset (standing in for a live macOS window's
    /// traffic-light cluster, which `quadraui::Backend`'s sealed trait
    /// keeps this crate from mocking directly) carves exactly its own
    /// leading-edge extent — `inset.x + inset.width` — off `area`'s own
    /// leading edge, leaving `y`/`height` untouched.
    #[test]
    fn carve_titlebar_leading_edge_carves_the_inset_leading_extent() {
        let area = Rect::new(0.0, 0.0, 200.0, 32.0);
        let inset = Rect::new(4.0, 6.0, 70.0, 16.0);
        let carved = carve_titlebar_leading_edge(area, inset);
        assert_eq!(carved, Rect::new(74.0, 0.0, 126.0, 32.0));
    }

    /// `Rect::default()` -- every non-macOS backend's own answer -- carves
    /// nothing: the leaf gets the whole area, unchanged.
    #[test]
    fn carve_titlebar_leading_edge_is_a_no_op_for_the_default_inset() {
        let area = Rect::new(0.0, 0.0, 200.0, 32.0);
        let carved = carve_titlebar_leading_edge(area, Rect::default());
        assert_eq!(carved, area);
    }

    /// A leaf offset from the window's leading edge loses only the part of
    /// the inset that overlaps it, and nothing once it starts past it.
    #[test]
    fn carve_titlebar_leading_edge_is_relative_to_the_area_origin() {
        let inset = Rect::new(4.0, 6.0, 70.0, 16.0);
        let overlapping = Rect::new(50.0, 0.0, 100.0, 32.0);
        assert_eq!(
            carve_titlebar_leading_edge(overlapping, inset),
            Rect::new(74.0, 0.0, 76.0, 32.0)
        );
        let past = Rect::new(120.0, 0.0, 80.0, 32.0);
        assert_eq!(carve_titlebar_leading_edge(past, inset), past);
    }

    /// An inset wider than `area` itself collapses the carved rect to
    /// zero width rather than going negative.
    #[test]
    fn carve_titlebar_leading_edge_clamps_an_oversized_inset() {
        let area = Rect::new(0.0, 0.0, 50.0, 32.0);
        let inset = Rect::new(0.0, 0.0, 999.0, 16.0);
        let carved = carve_titlebar_leading_edge(area, inset);
        assert_eq!(carved, Rect::new(50.0, 0.0, 0.0, 32.0));
    }

    #[test]
    fn layout_child_new_defaults_to_equal_share_with_no_min_max() {
        let child = LayoutChild::new(LayoutNode::Row(LayoutContainer::new(
            Vec::new(),
            Spacing::default(),
        )));
        assert_eq!(child.size, SectionSize::EqualShare);
        assert_eq!(child.min, None);
        assert_eq!(child.max, None);
    }

    #[test]
    fn validate_unique_leaf_ids_passes_through_a_styled_wrapper() {
        let node = LayoutNode::Styled(LayoutStyled {
            style: Box::new(StyleOverride {
                bg: Some(quadraui::Color::rgb(1, 1, 1)),
                ..StyleOverride::default()
            }),
            node: Box::new(LayoutNode::Leaf(LayoutLeaf {
                id: "a".to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "button",
                    widget: Rc::new(Button::new(quadraui::WidgetId::new("a"), "A")),
                },
            })),
        });
        assert!(validate_unique_leaf_ids("test", &node).is_ok());
    }

    /// A repeated leaf id is a [`DecodeError::Borrow`] naming the offending
    /// node's own path, not just the bare id string -- `"test ›
    /// children[1] › leaf#a"`, not just `"a"`, so a binding can tell which
    /// of two leaves sharing an id is the second (colliding) one.
    #[test]
    fn validate_unique_leaf_ids_names_the_colliding_nodes_path() {
        let leaf = |id: &str| {
            LayoutNode::Leaf(LayoutLeaf {
                id: id.to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "button",
                    widget: Rc::new(Button::new(quadraui::WidgetId::new(id), id)),
                },
            })
        };
        let node = LayoutNode::Row(LayoutContainer {
            children: vec![LayoutChild::new(leaf("a")), LayoutChild::new(leaf("a"))],
            spacing: Spacing::default(),
            justify: Justify::default(),
            align: Align::default(),
            wrap: false,
            id: None,
            chrome: Chrome::default(),
        });
        let error = validate_unique_leaf_ids("test", &node).unwrap_err();
        assert_eq!(error.code(), "decode_failed");
        assert_eq!(error.path(), "test › children[1] › leaf#a");
        assert!(
            error.to_string().contains("duplicate leaf id \"a\""),
            "{error}"
        );
    }

    /// The same collision, but found several levels deep inside a
    /// `split`/`sidebar_panel` nesting -- every ancestor's own `kind#id`
    /// accumulates into the error's path, so it names the whole subtree
    /// the collision was found in, not just the colliding leaf hung
    /// directly off the tree's root label.
    #[test]
    fn validate_unique_leaf_ids_accumulates_every_ancestors_path() {
        let leaf = |id: &str| {
            LayoutNode::Leaf(LayoutLeaf {
                id: id.to_string(),
                descriptor: LeafDescriptor::Widget {
                    kind: "button",
                    widget: Rc::new(Button::new(quadraui::WidgetId::new(id), id)),
                },
            })
        };
        let panel = LayoutNode::SidebarPanel(LayoutSidebarPanel {
            sidebar_panel: quadraui::SidebarPanel {
                id: quadraui::WidgetId::new("chrome"),
                toolbar: None,
                toolbar_height: None,
            },
            content: Box::new(leaf("dup")),
        });
        let split = LayoutNode::Split(LayoutSplit {
            split: quadraui::Split {
                id: quadraui::WidgetId::new("body"),
                direction: quadraui::SplitDirection::Horizontal,
                ratio: 0.5,
                first_min: 0.0,
                second_min: 0.0,
                divider: Default::default(),
            },
            first: Box::new(leaf("dup")),
            second: Box::new(panel),
            spacing: Spacing::default(),
        });
        let error = validate_unique_leaf_ids("render", &split).unwrap_err();
        assert_eq!(error.code(), "decode_failed");
        assert_eq!(
            error.path(),
            "render › split#body › sidebar_panel#chrome › leaf#dup"
        );
    }

    /// A `Row`/`Column`'s own `id` shares the same namespace as every leaf
    /// and split id in the tree: a container id colliding with a leaf's own
    /// id is caught exactly like two leaves sharing one.
    #[test]
    fn validate_unique_leaf_ids_catches_a_container_id_colliding_with_a_leaf() {
        let leaf = LayoutNode::Leaf(LayoutLeaf {
            id: "tile".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "button",
                widget: Rc::new(Button::new(quadraui::WidgetId::new("tile"), "tile")),
            },
        });
        let node = LayoutNode::Row(LayoutContainer {
            children: vec![LayoutChild::new(leaf)],
            spacing: Spacing::default(),
            justify: Justify::default(),
            align: Align::default(),
            wrap: false,
            id: Some("tile".to_string()),
            chrome: Chrome::default(),
        });
        let error = validate_unique_leaf_ids("test", &node).unwrap_err();
        assert_eq!(error.code(), "decode_failed");
        assert!(
            error.to_string().contains("duplicate leaf id \"tile\""),
            "{error}"
        );
    }

    /// A container with no id (the common case) doesn't claim any
    /// namespace slot at all, so its children's ids are unaffected.
    #[test]
    fn validate_unique_leaf_ids_passes_a_container_with_no_id() {
        let leaf = LayoutNode::Leaf(LayoutLeaf {
            id: "only".to_string(),
            descriptor: LeafDescriptor::Widget {
                kind: "button",
                widget: Rc::new(Button::new(quadraui::WidgetId::new("only"), "only")),
            },
        });
        let node = LayoutNode::Column(LayoutContainer {
            children: vec![LayoutChild::new(leaf)],
            spacing: Spacing::default(),
            justify: Justify::default(),
            align: Align::default(),
            wrap: false,
            id: None,
            chrome: Chrome::default(),
        });
        assert!(validate_unique_leaf_ids("test", &node).is_ok());
    }
}
