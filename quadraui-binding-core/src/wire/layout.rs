//! Decodes the eight [`LAYOUT_NODE_KEYS`] container node kinds a layout
//! tree may hold — `"row"`/`"column"`/`"grid"`/`"split"`/`"tabs"`/
//! `"sidebar_panel"`/`"split_tree"`/`"scroll"` — plus the `"style"`/
//! `"class"` wrapping and `"padding"`/`"margin"`/`"gap"`/`"justify"`/
//! `"align"` siblings every node dict may carry regardless of its own
//! kind. A dict matching none of these falls through to
//! [`super::leaf::layout_leaf_from_value`].

use serde_json::Value;

use quadraui::{
    BorderSet, Chrome, Color, Icon, ScrollAxis, SectionSize, SidebarPanel, Split, SplitDirection,
    SplitTree, TabBar, TabBarSegment, TabChrome, TabIcon, TabItem, WidgetId,
};

use quadraui::layout::GridTrack;

use crate::layout::{
    LayoutChild, LayoutContainer, LayoutGrid, LayoutNode, LayoutScroll, LayoutSidebarPanel,
    LayoutSplit, LayoutSplitTree, LayoutStyled, LayoutTabEntry, LayoutTabs,
};
use crate::{decode_value, DecodeError};
use quadraui::{Align, EdgeInsets, Justify, Spacing};

use super::frame::{all_node_kind_keys, unknown_node_kind_key};
use super::leaf::layout_leaf_from_value;
use super::style::{style_classes_from_value, style_override_from_value, StyleContext};
use super::value::{
    check_node_sibling_keys, check_unknown_keys, dict_str, drag_role_from_leaf_value, must_be_dict,
    obj_get, opt_bool, opt_f32, opt_usize, required_dict, required_f32, required_list,
    required_str, title_bar_from_leaf_value, DecodeDiagnostics, DRAG_ROLE_KEYS,
};

/// `"horizontal"`/`"vertical"` → [`SplitDirection`], shared by a top-level
/// `"split"` node and a `"split_tree"` node's own nested `"split"` shape —
/// the lowercase, Python-idiomatic spelling this wire format accepts,
/// independent of [`SplitDirection`]'s own (PascalCase, serde-default)
/// wire form.
const SPLIT_ORIENTATIONS: [&str; 2] = ["horizontal", "vertical"];

fn split_direction(context: &str, orientation: &str) -> Result<SplitDirection, DecodeError> {
    match orientation {
        "horizontal" => Ok(SplitDirection::Horizontal),
        "vertical" => Ok(SplitDirection::Vertical),
        _ => Err(DecodeError::unknown_variant(
            context,
            "orientation",
            orientation,
            &SPLIT_ORIENTATIONS,
        )),
    }
}

/// `"square"`/`"rounded"`/`"double"`/`"heavy"` → [`BorderSet`], the same
/// snake-case spelling [`BorderSet`]'s own `serde` derive uses.
const SPLIT_DIVIDERS: [&str; 4] = ["square", "rounded", "double", "heavy"];

/// Optional `"divider"` → the [`BorderSet`] line family the split's
/// divider paints with on a cell grid, decoded through `BorderSet`'s own
/// snake-case serde names; absent is `BorderSet::Square` (`│`/`─`). A
/// string outside [`SPLIT_DIVIDERS`] is an [`DecodeError::unknown_variant`];
/// a non-string value is a [`DecodeError::type_mismatch`].
fn split_divider(value: &Value, context: &str) -> Result<BorderSet, DecodeError> {
    let Some(v) = obj_get(value, "divider") else {
        return Ok(BorderSet::default());
    };
    let Some(name) = v.as_str() else {
        return Err(DecodeError::type_mismatch(context, "divider", "a string"));
    };
    serde_json::from_value(Value::String(name.to_string()))
        .map_err(|_| DecodeError::unknown_variant(context, "divider", name, &SPLIT_DIVIDERS))
}

/// Rejects `value` carrying either of [`DRAG_ROLE_KEYS`] when it is also
/// one of [`LAYOUT_NODE_KEYS`]'s container kinds — a leaf dict is left
/// alone, and a `"sidebar_panel"` reads both inside its chrome dict
/// instead. A hard [`DecodeError`] regardless of the warn/strict policy.
fn reject_drag_role_keys_on_container(what: &str, value: &Value) -> Result<(), DecodeError> {
    if !LAYOUT_NODE_KEYS
        .iter()
        .any(|kind| obj_get(value, kind).is_some())
    {
        return Ok(());
    }
    for key in DRAG_ROLE_KEYS {
        if obj_get(value, key).is_some() {
            return Err(DecodeError::borrow(
                what,
                format!("{key:?} is only valid on a leaf node, not a container"),
            ));
        }
    }
    Ok(())
}

// ─── Layout tree decode ─────────────────────────────────────────────────────

/// The dispatch keys [`crate::wire::decode_layout_node`] checks, in check
/// order — a `"row"`/`"column"`/`"grid"`/`"split"`/`"tabs"`/
/// `"sidebar_panel"`/`"split_tree"`/`"scroll"` node, else a leaf. Shared
/// with [`super::frame::is_layout_tree`]'s flat-vs-tree sniff so the two
/// can't drift onto different key lists.
pub const LAYOUT_NODE_KEYS: [&str; 8] = [
    "row",
    "column",
    "grid",
    "split",
    "tabs",
    "sidebar_panel",
    "split_tree",
    "scroll",
];

// Per-kind sibling-key vocabularies [`layout_node_from_value_inner`] passes
// to [`check_node_sibling_keys`] (`UNIVERSAL_NODE_SIBLING_KEYS` folds in
// automatically, so none of these repeats `"style"`/`"class"`/`"size"`/
// `"min"`/`"max"`/`"wire_version"`). Named constants, not inline literals
// at each call site, so `wire::schema`'s
// `node_shape_key_constants_match_the_schema_properties` test can
// cross-check every one against the property list of that node kind's
// `schema` type below: a field added on one side without the other fails
// that test instead of silently drifting into a false "unknown key"
// warning (or a strict-mode app's new hard rejection) the first time a real
// app sends it.
pub(super) const ROW_SHAPE_KEYS: [&str; 9] = [
    "row", "padding", "margin", "gap", "justify", "align", "wrap", "id", "border",
];
pub(super) const COLUMN_SHAPE_KEYS: [&str; 9] = [
    "column", "padding", "margin", "gap", "justify", "align", "wrap", "id", "border",
];
pub(super) const GRID_SHAPE_KEYS: [&str; 3] = ["grid", "padding", "margin"];
pub(super) const SPLIT_SHAPE_KEYS: [&str; 4] = ["split", "padding", "margin", "gap"];
pub(super) const TABS_SHAPE_KEYS: [&str; 3] = ["tabs", "padding", "margin"];
pub(super) const SIDEBAR_PANEL_SHAPE_KEYS: [&str; 1] = ["sidebar_panel"];
pub(super) const SPLIT_TREE_SHAPE_KEYS: [&str; 1] = ["split_tree"];
pub(super) const SCROLL_SHAPE_KEYS: [&str; 3] = ["scroll", "padding", "margin"];

/// Decodes one layout-tree node dict, then wraps it in a
/// [`LayoutNode::Styled`] if that same dict also carries a `"class"`
/// and/or `"style"` sibling key — see [`style_classes_from_value`] and
/// [`style_override_from_value`]. Every node kind dispatches through
/// [`layout_node_from_value_inner`] first, so both keys are handled
/// exactly once here rather than separately in each of that function's own
/// branches.
///
/// The two merge with inline `"style"` winning over the `"class"` list's
/// own left-to-right merge — [`StyleSets::resolve`]'s own precedence doc.
/// A node whose classes are all unknown and whose `"style"` is absent or
/// empty gets no wrapper at all, the same as a node carrying neither key.
pub(super) fn layout_node_from_value(
    what: &str,
    value: &Value,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutNode, DecodeError> {
    let node = layout_node_from_value_inner(what, value, styles, diagnostics)?;
    let classes = style_classes_from_value(what, value)?;
    let inline = style_override_from_value(what, value)?.unwrap_or_default();
    let style = inline.merged_over(styles.sets.resolve(&classes, styles.theme));
    if style.is_empty() {
        return Ok(node);
    }
    Ok(LayoutNode::Styled(LayoutStyled {
        style: Box::new(style),
        node: Box::new(node),
    }))
}

/// Decodes the node-kind-specific part of a layout-tree node dict --
/// [`layout_node_from_value`]'s own `"style"`-wrapping is applied around
/// this function's result, not inside it.
fn layout_node_from_value_inner(
    what: &str,
    value: &Value,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutNode, DecodeError> {
    reject_drag_role_keys_on_container(what, value)?;
    if let Some(v) = obj_get(value, "row") {
        check_node_sibling_keys(diagnostics, what, "\"row\"", value, &ROW_SHAPE_KEYS)?;
        let children = layout_children_from_value(what, v, "\"row\"", styles, diagnostics)?;
        let spacing = spacing_from_value(what, value, "\"row\"", true)?;
        let justify = justify_from_value(what, value, "\"row\"")?;
        let align = align_from_value(what, value, "\"row\"")?;
        let wrap = wrap_from_value(what, value, "\"row\"")?;
        let id = dict_str(what, value, "id")?;
        let chrome = chrome_from_value(what, value, "\"row\"")?;
        return Ok(LayoutNode::Row(LayoutContainer {
            children,
            spacing,
            justify,
            align,
            wrap,
            id,
            chrome,
        }));
    }
    if let Some(v) = obj_get(value, "column") {
        check_node_sibling_keys(diagnostics, what, "\"column\"", value, &COLUMN_SHAPE_KEYS)?;
        let children = layout_children_from_value(what, v, "\"column\"", styles, diagnostics)?;
        let spacing = spacing_from_value(what, value, "\"column\"", true)?;
        let justify = justify_from_value(what, value, "\"column\"")?;
        let align = align_from_value(what, value, "\"column\"")?;
        let wrap = wrap_from_value(what, value, "\"column\"")?;
        let id = dict_str(what, value, "id")?;
        let chrome = chrome_from_value(what, value, "\"column\"")?;
        return Ok(LayoutNode::Column(LayoutContainer {
            children,
            spacing,
            justify,
            align,
            wrap,
            id,
            chrome,
        }));
    }
    if let Some(v) = obj_get(value, "grid") {
        check_node_sibling_keys(diagnostics, what, "\"grid\"", value, &GRID_SHAPE_KEYS)?;
        let spacing = spacing_from_value(what, value, "\"grid\"", false)?;
        let grid_value = must_be_dict(what, v, "grid")?;
        return Ok(LayoutNode::Grid(layout_grid_from_value(
            what,
            grid_value,
            spacing,
            styles,
            diagnostics,
        )?));
    }
    if let Some(v) = obj_get(value, "split") {
        check_node_sibling_keys(diagnostics, what, "\"split\"", value, &SPLIT_SHAPE_KEYS)?;
        // `gap` is meaningful here -- the space between the split's two
        // panes -- unlike `"tabs"` below.
        let spacing = spacing_from_value(what, value, "\"split\"", true)?;
        let split_value = must_be_dict(what, v, "split")?;
        return Ok(LayoutNode::Split(layout_split_from_value(
            what,
            split_value,
            spacing,
            styles,
            diagnostics,
        )?));
    }
    if let Some(v) = obj_get(value, "tabs") {
        check_node_sibling_keys(diagnostics, what, "\"tabs\"", value, &TABS_SHAPE_KEYS)?;
        let spacing = spacing_from_value(what, value, "\"tabs\"", false)?;
        let tabs_value = must_be_dict(what, v, "tabs")?;
        return Ok(LayoutNode::Tabs(layout_tabs_from_value(
            what,
            tabs_value,
            spacing,
            styles,
            diagnostics,
        )?));
    }
    if let Some(v) = obj_get(value, "sidebar_panel") {
        reject_unsupported_spacing_keys(what, value, "a \"sidebar_panel\" node")?;
        check_node_sibling_keys(
            diagnostics,
            what,
            "\"sidebar_panel\"",
            value,
            &SIDEBAR_PANEL_SHAPE_KEYS,
        )?;
        let sidebar_value = must_be_dict(what, v, "sidebar_panel")?;
        return Ok(LayoutNode::SidebarPanel(layout_sidebar_panel_from_value(
            what,
            sidebar_value,
            styles,
            diagnostics,
        )?));
    }
    if let Some(v) = obj_get(value, "split_tree") {
        reject_unsupported_spacing_keys(what, value, "a \"split_tree\" node")?;
        check_node_sibling_keys(
            diagnostics,
            what,
            "\"split_tree\"",
            value,
            &SPLIT_TREE_SHAPE_KEYS,
        )?;
        let split_tree_value = must_be_dict(what, v, "split_tree")?;
        return Ok(LayoutNode::SplitTree(layout_split_tree_from_value(
            what,
            split_tree_value,
            styles,
            diagnostics,
        )?));
    }
    if let Some(v) = obj_get(value, "scroll") {
        check_node_sibling_keys(diagnostics, what, "\"scroll\"", value, &SCROLL_SHAPE_KEYS)?;
        let spacing = spacing_from_value(what, value, "\"scroll\"", false)?;
        let scroll_value = must_be_dict(what, v, "scroll")?;
        return Ok(LayoutNode::Scroll(layout_scroll_from_value(
            what,
            scroll_value,
            spacing,
            styles,
            diagnostics,
        )?));
    }
    if let Some(key) = unknown_node_kind_key(value) {
        let expected = all_node_kind_keys();
        return Err(DecodeError::unknown_variant(
            what,
            "node kind",
            key,
            &expected,
        ));
    }
    let leaf = LayoutNode::Leaf(layout_leaf_from_value(what, value, diagnostics)?);
    if title_bar_from_leaf_value(what, value)? {
        return Ok(LayoutNode::TitleBarContent(Box::new(leaf)));
    }
    Ok(leaf)
}

/// Rejects a `"padding"`/`"margin"`/`"gap"` spacing key found alongside a
/// node `label` names, for a node kind that doesn't honour those keys yet
/// — `"sidebar_panel"` and `"split_tree"` are the only ones left; every
/// other node kind decodes spacing via [`spacing_from_value`] instead.
/// Without this, `{"sidebar_panel": {...}, "padding": 12}` would decode
/// successfully and silently drop the key, which is a worse failure mode
/// for an optional styling key than a decode error naming exactly what was
/// ignored.
fn reject_unsupported_spacing_keys(
    what: &str,
    value: &Value,
    label: &str,
) -> Result<(), DecodeError> {
    for key in ["padding", "margin", "gap"] {
        if obj_get(value, key).is_some() {
            return Err(DecodeError::borrow(
                what,
                format!(
                    "{label} does not support \"{key}\" yet -- only \"row\"/\"column\"/\"split\"/\"tabs\"/\"scroll\" nodes do"
                ),
            ));
        }
    }
    Ok(())
}

/// Decodes a `"row"`/`"column"` container's children: a `list` of child
/// dicts, each recursively decoded by [`layout_node_from_value`] into a
/// [`LayoutChild`], picking up that child's own optional `"size"`/`"min"`/
/// `"max"` keys (siblings of whatever key names the child's own node kind,
/// in the same child dict) via [`child_size_from_value`]. Accepts any
/// `[Value::Array]`-shaped input, not only a `list` in the strict
/// Python-type sense — `materialize`'s own `visit_seq` already folds a
/// Python `tuple`, `set`, or `frozenset` into the same `Value::Array`
/// shape, so a tuple or (nondeterministically ordered) set of children is
/// accepted here too. Tightening that back to "a real `list`" needs a
/// pyo3-aware check this crate can't make; it would live in a binding's
/// own decode adapter instead.
///
/// `label` is the container's own key (`"row"`/`"column"`), used
/// the same way [`spacing_from_value`]/[`justify_from_value`]/
/// [`align_from_value`] already fold it into their own error paths --
/// a container-shape problem (this `list` itself, or one of its entries,
/// not being the shape expected) names the container it was found on,
/// not just the ancestor path leading to it.
fn layout_children_from_value(
    what: &str,
    value: &Value,
    label: &str,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<Vec<LayoutChild>, DecodeError> {
    let container_context = format!("{what} › {label}");
    let list = value
        .as_array()
        .ok_or_else(|| DecodeError::type_mismatch(&container_context, "children", "an array"))?;
    list.iter()
        .enumerate()
        .map(|(index, child)| {
            let context = format!("{container_context} › children[{index}]");
            if !child.is_object() {
                return Err(DecodeError::type_mismatch(
                    &container_context,
                    format!("children[{index}]"),
                    "an object",
                ));
            }
            let node = layout_node_from_value(&context, child, styles, diagnostics)?;
            let size = child_size_from_value(child, &context)?;
            let min = opt_f32(child, "min", &context)?;
            let max = opt_f32(child, "max", &context)?;
            Ok(LayoutChild {
                node,
                size,
                min,
                max,
            })
        })
        .collect()
}

/// Decodes a row/column child's optional `"size"` key: `"EqualShare"`/
/// `"Content"` (bare strings) or `{"Fixed": n}`/`{"Percent": p}`/
/// `{"Weight": w}` (object wrappers) — [`quadraui::SectionSize`]'s own
/// serde representation, the same wire shape `quadraui::MultiSectionView`'s
/// own per-section `"size"` key already uses, reused here rather than
/// inventing a second vocabulary for the same concept. Missing defaults to
/// [`SectionSize::default`] (`EqualShare`), matching every child's
/// pre-per-child-sizing behaviour. `{"Percent": p}` is additionally
/// range-checked to `0.0..=1.0` — `quadraui::SectionSize::Percent`'s own
/// documented "share of the original container" contract — so a plausible
/// typo like `{"Percent": 25}` (meaning "25 percent") is rejected here
/// rather than silently read as `2500%` and clamped to `100%` by
/// `quadraui::layout::stack::resolve_main_axis_sizes`.
fn child_size_from_value(value: &Value, context: &str) -> Result<SectionSize, DecodeError> {
    let size = match obj_get(value, "size") {
        None => return Ok(SectionSize::default()),
        Some(v) => serde_json::from_value::<SectionSize>(v.clone())
            .map_err(|err| DecodeError::borrow(context, format!("\"size\": {err}")))?,
    };
    if let SectionSize::Percent(p) = size {
        if !(0.0..=1.0).contains(&p) {
            return Err(DecodeError::borrow(
                context,
                format!("\"size\": {{\"Percent\": ..}} must be between 0.0 and 1.0, got {p}"),
            ));
        }
    }
    Ok(size)
}

/// The lowercase, Python-idiomatic spellings `"justify"` accepts —
/// [`SPLIT_ORIENTATIONS`]'s own convention, independent of
/// [`quadraui::Justify`]'s PascalCase Rust variant names.
const JUSTIFY_VALUES: [&str; 4] = ["start", "center", "end", "space_between"];

/// Decodes a `"row"`/`"column"` node's optional `"justify"` key — the
/// main-axis distribution of any leftover space once every child's size is
/// resolved. Missing defaults to [`Justify::default`] (`Start`), matching
/// every container's pre-`justify` behaviour.
fn justify_from_value(what: &str, value: &Value, label: &str) -> Result<Justify, DecodeError> {
    let context = format!("{what} › {label}");
    match obj_get(value, "justify") {
        None => Ok(Justify::default()),
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| DecodeError::type_mismatch(&context, "justify", "a string"))?;
            match s {
                "start" => Ok(Justify::Start),
                "center" => Ok(Justify::Center),
                "end" => Ok(Justify::End),
                "space_between" => Ok(Justify::SpaceBetween),
                _ => Err(DecodeError::unknown_variant(
                    &context,
                    "justify",
                    s,
                    &JUSTIFY_VALUES,
                )),
            }
        }
    }
}

/// [`JUSTIFY_VALUES`]'s counterpart for `"align"`.
const ALIGN_VALUES: [&str; 4] = ["start", "center", "end", "stretch"];

/// Decodes a `"row"`/`"column"` node's optional `"align"` key — the
/// cross-axis treatment of each child. Missing defaults to
/// [`Align::default`] (`Stretch`), matching every container's
/// pre-`align` behaviour (every child filled the container's full
/// cross-axis extent).
fn align_from_value(what: &str, value: &Value, label: &str) -> Result<Align, DecodeError> {
    let context = format!("{what} › {label}");
    match obj_get(value, "align") {
        None => Ok(Align::default()),
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| DecodeError::type_mismatch(&context, "align", "a string"))?;
            match s {
                "start" => Ok(Align::Start),
                "center" => Ok(Align::Center),
                "end" => Ok(Align::End),
                "stretch" => Ok(Align::Stretch),
                _ => Err(DecodeError::unknown_variant(
                    &context,
                    "align",
                    s,
                    &ALIGN_VALUES,
                )),
            }
        }
    }
}

/// Decodes a `"row"`/`"column"` node's optional `"wrap"` key. Missing
/// defaults to `false` — the pre-`wrap` behaviour, every child laid out on
/// a single line regardless of overflow.
fn wrap_from_value(what: &str, value: &Value, label: &str) -> Result<bool, DecodeError> {
    let context = format!("{what} › {label}");
    Ok(opt_bool(value, "wrap", &context)?.unwrap_or(false))
}

/// `"border"`'s accepted shapes: `[Chrome]`'s own snake-case `serde`
/// spelling — `"fill"`, `"frame"`, `"none"`, or `{"group": {"caption":
/// str}}` (`"caption"` optional, defaulting to an empty one).
const CHROME_VALUES: [&str; 4] = ["fill", "frame", "group", "none"];

/// Decodes a `"row"`/`"column"` node's optional `"border"` key into
/// [`crate::layout::LayoutContainer::chrome`] — see that field's own doc.
/// Missing is [`Chrome::default`] (`Chrome::None`), matching every
/// `"row"`/`"column"` node decoded before this key existed.
fn chrome_from_value(what: &str, value: &Value, label: &str) -> Result<Chrome, DecodeError> {
    let Some(v) = obj_get(value, "border") else {
        return Ok(Chrome::default());
    };
    let context = format!("{what} › {label}");
    serde_json::from_value(v.clone()).map_err(|_| {
        DecodeError::borrow(
            &context,
            format!(
                "\"border\" must be one of {CHROME_VALUES:?} (a bare string, or \
                 {{\"group\": {{\"caption\": str}}}})"
            ),
        )
    })
}

/// Decodes a layout node's optional `"padding"`/`"margin"`/`"gap"` spacing
/// keys — siblings of the node's own key (`"row"`, `"split"`, ...) in the
/// same node dict, e.g. `{"row": [...], "padding": 12, "gap": 8}`. Every
/// key is optional and defaults to [`Spacing::default`], so an existing
/// dict with none of them decodes to exactly the same (no-op) spacing as
/// before this existed. `allow_gap` is false for a node kind where `"gap"`
/// has no meaning (`"tabs"` — there's no second sibling to space
/// it from); `"gap"` present there is a decode error naming the key,
/// rather than a silent no-op.
fn spacing_from_value(
    what: &str,
    value: &Value,
    label: &str,
    allow_gap: bool,
) -> Result<Spacing, DecodeError> {
    let context = format!("{what} › {label}");
    if !allow_gap {
        if let Some(_gap) = obj_get(value, "gap") {
            return Err(DecodeError::borrow(
                &context,
                "does not support \"gap\" -- only \"row\"/\"column\"/\"split\" nodes do",
            ));
        }
    }
    let padding = match obj_get(value, "padding") {
        Some(v) => edge_insets_from_value(v, &context)?,
        None => EdgeInsets::default(),
    };
    let margin = opt_f32(value, "margin", &context)?.unwrap_or(0.0);
    let gap = if allow_gap {
        opt_f32(value, "gap", &context)?.unwrap_or(0.0)
    } else {
        0.0
    };
    Ok(Spacing {
        padding,
        margin,
        gap,
    })
}

/// Decodes a `"padding"` value: a bare number (the same inset on every
/// side), an `{"x": .., "y": ..}` axis pair, or a full `{"top": ..,
/// "right": .., "bottom": .., "left": ..}` shape. Every key inside either
/// dict shape is itself optional and defaults to `0.0` — but an object
/// shape rejects any key outside the six named above (a typo like
/// `{"lef": 4}` is a decode error, not a silently-zero `left`) and
/// rejects mixing the two shapes (`{"x": 6, "top": 3}` is a decode error
/// instead of silently dropping `top`).
fn edge_insets_from_value(value: &Value, context: &str) -> Result<EdgeInsets, DecodeError> {
    if let Some(n) = value.as_f64() {
        return Ok(EdgeInsets::uniform(n as f32));
    }
    if let Some(obj) = value.as_object() {
        const KNOWN_KEYS: [&str; 6] = ["x", "y", "top", "right", "bottom", "left"];
        for key in obj.keys() {
            if !KNOWN_KEYS.contains(&key.as_str()) {
                return Err(DecodeError::unknown_key(
                    context,
                    "padding",
                    key.as_str(),
                    &KNOWN_KEYS,
                ));
            }
        }
        let x = opt_f32(value, "x", context)?;
        let y = opt_f32(value, "y", context)?;
        let top = opt_f32(value, "top", context)?;
        let right = opt_f32(value, "right", context)?;
        let bottom = opt_f32(value, "bottom", context)?;
        let left = opt_f32(value, "left", context)?;
        let has_axis = x.is_some() || y.is_some();
        let has_sides = top.is_some() || right.is_some() || bottom.is_some() || left.is_some();
        if has_axis && has_sides {
            return Err(DecodeError::borrow(
                context,
                "\"padding\" cannot mix \"x\"/\"y\" with \"top\"/\"right\"/\"bottom\"/\"left\" in the same object",
            ));
        }
        if has_axis {
            return Ok(EdgeInsets::xy(x.unwrap_or(0.0), y.unwrap_or(0.0)));
        }
        return Ok(EdgeInsets {
            top: top.unwrap_or(0.0),
            right: right.unwrap_or(0.0),
            bottom: bottom.unwrap_or(0.0),
            left: left.unwrap_or(0.0),
        });
    }
    Err(DecodeError::borrow(
        context,
        "\"padding\" must be a number, or an object with \"x\"/\"y\" or \"top\"/\"right\"/\"bottom\"/\"left\"",
    ))
}
/// Decodes a `"split"` node: `{"id", "orientation", "ratio", "first",
/// "second"}`, with `"divider"` optional (see [`split_divider`]) and
/// `"first_min"`/`"second_min"` optional (defaulting to
/// `0.0`, in the same portable surface-native-pixel unit [`Spacing`]'s own
/// fields use — [`crate::render::paint_layout`]'s `LayoutNode::Split` arm
/// quantises each into the backend's native unit on the axis it actually
/// bounds, `char_width` for a `Horizontal` split's width-bounding minimum
/// or `line_height` for a `Vertical` one's height-bounding minimum, right
/// before painting). `"first"`/`"second"` are full child node dicts, recursively
/// decoded by [`layout_node_from_value`]. `spacing` is the node's own
/// `"padding"`/`"margin"`/`"gap"` siblings, already decoded by
/// [`spacing_from_value`] in the caller (its `"gap"` is the space between
/// the two panes).
fn layout_split_from_value(
    what: &str,
    value: &Value,
    spacing: Spacing,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutSplit, DecodeError> {
    let id = match obj_get(value, "id") {
        Some(v) => v
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| DecodeError::type_mismatch(what, "split.id", "a string"))?,
        None => return Err(DecodeError::missing_field(what, "split.id")),
    };
    let context = format!("{what} › split#{id}");
    check_unknown_keys(
        diagnostics,
        &context,
        "split",
        value,
        &[
            "id",
            "orientation",
            "ratio",
            "first_min",
            "second_min",
            "divider",
            "first",
            "second",
        ],
    )?;

    let orientation = required_str(value, "orientation", &context)?;
    let direction = split_direction(&context, &orientation)?;
    let ratio = required_f32(value, "ratio", &context)?;
    let first_min = opt_f32(value, "first_min", &context)?.unwrap_or(0.0);
    let second_min = opt_f32(value, "second_min", &context)?.unwrap_or(0.0);
    let divider = split_divider(value, &context)?;

    let first_value = required_dict(value, "first", &context)?;
    let first = layout_node_from_value(
        &format!("{context} › first"),
        first_value,
        styles,
        diagnostics,
    )?;
    let second_value = required_dict(value, "second", &context)?;
    let second = layout_node_from_value(
        &format!("{context} › second"),
        second_value,
        styles,
        diagnostics,
    )?;

    Ok(LayoutSplit {
        split: Split {
            id: WidgetId::new(id),
            direction,
            ratio,
            first_min,
            second_min,
            divider,
        },
        first: Box::new(first),
        second: Box::new(second),
        spacing,
    })
}

/// Decodes a `"sidebar_panel"` node: the chrome dict decoded generically
/// into a [`SidebarPanel`] (optional `toolbar`/`toolbar_height`) plus a
/// required `"content"` child node, recursively decoded by
/// [`layout_node_from_value`]. The chrome dict may also set
/// [`DRAG_ROLE_KEYS`], recorded against the panel's own id.
fn layout_sidebar_panel_from_value(
    what: &str,
    value: &Value,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutSidebarPanel, DecodeError> {
    let sidebar_panel: SidebarPanel = decode_value(what, value)?;
    let id = sidebar_panel.id.as_str().to_owned();
    let context = format!("{what} › sidebar_panel#{id}");
    check_unknown_keys(
        diagnostics,
        &context,
        "sidebar_panel",
        value,
        &[
            "id",
            "toolbar",
            "toolbar_height",
            "content",
            "draggable",
            "drop_target",
            "drag_payload_kind",
        ],
    )?;
    if let Some(role) = drag_role_from_leaf_value(&context, value)? {
        diagnostics.record_drag_role(&id, role);
    }
    let content_value = required_dict(value, "content", &context)?;
    let content = layout_node_from_value(
        &format!("{context} › content"),
        content_value,
        styles,
        diagnostics,
    )?;
    Ok(LayoutSidebarPanel {
        sidebar_panel,
        content: Box::new(content),
    })
}

/// The lowercase, Python-idiomatic spellings `"scroll"`'s own `"axis"` key
/// accepts — [`SPLIT_ORIENTATIONS`]'s own convention, independent of
/// [`quadraui::ScrollAxis`]'s own (PascalCase, serde-default) wire form,
/// which the standalone `"scroll_view"` additive-primitive leaf still uses
/// via generic [`decode_value`].
const SCROLL_AXES: [&str; 2] = ["vertical", "horizontal"];

fn scroll_axis_from_value(context: &str, value: &Value) -> Result<ScrollAxis, DecodeError> {
    match obj_get(value, "axis") {
        None => Ok(ScrollAxis::Vertical),
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| DecodeError::type_mismatch(context, "axis", "a string"))?;
            match s {
                "vertical" => Ok(ScrollAxis::Vertical),
                "horizontal" => Ok(ScrollAxis::Horizontal),
                _ => Err(DecodeError::unknown_variant(
                    context,
                    "axis",
                    s,
                    &SCROLL_AXES,
                )),
            }
        }
    }
}

/// Decodes one `"columns"`/`"rows"` track list entry:
/// `{"Fixed": n}`/`{"Percent": p}`/`{"Weight": w}`/`{"Content": n}` —
/// [`GridTrack`]'s own serde representation, deliberately the same object-
/// wrapper vocabulary a row/column child's `"size"` key already uses for
/// [`quadraui::SectionSize`] (see [`child_size_from_value`]) rather than a
/// second spelling of the same concept. `{"Percent": p}` is range-checked
/// to `0.0..=1.0` for the same reason it is there: `{"Percent": 25}`
/// meaning "25 percent" is a plausible typo, and silently reading it as
/// `2500%` would paint a single track over the whole axis.
fn grid_track_from_value(
    value: &Value,
    context: &str,
    axis: &str,
) -> Result<GridTrack, DecodeError> {
    let track = serde_json::from_value::<GridTrack>(value.clone())
        .map_err(|err| DecodeError::borrow(context, format!("\"{axis}\": {err}")))?;
    if let GridTrack::Percent(p) = track {
        if !(0.0..=1.0).contains(&p) {
            return Err(DecodeError::borrow(
                context,
                format!("\"{axis}\": {{\"Percent\": ..}} must be between 0.0 and 1.0, got {p}"),
            ));
        }
    }
    Ok(track)
}

/// Decodes a `"grid"` node's `"columns"` or `"rows"` key: a required list
/// of [`grid_track_from_value`] entries, one per track along that axis.
fn grid_tracks_from_value(
    value: &Value,
    axis: &str,
    context: &str,
) -> Result<Vec<GridTrack>, DecodeError> {
    required_list(value, axis, context)?
        .iter()
        .map(|track| grid_track_from_value(track, context, axis))
        .collect()
}

/// Decodes a `"grid"` node: `{"columns", "rows", "cells"}`, where
/// `"columns"`/`"rows"` are the two independent track lists (see
/// [`grid_tracks_from_value`]) and `"cells"` is the row-major list of
/// child nodes filling the grid — left to right within a row, then top to
/// bottom — each recursively decoded by [`layout_node_from_value`].
///
/// More cells than the tracks describe (`columns.len() * rows.len()`) is a
/// decode error naming both counts: the overflow has nowhere to paint, and
/// silently dropping it would read as "my last tile vanished" with nothing
/// pointing at the cause. Fewer is accepted — the trailing cells stay
/// empty, which is how a dashboard with a ragged last row is written.
///
/// `spacing` is the node's own `"padding"`/`"margin"` siblings, already
/// decoded by [`spacing_from_value`] in the caller (`"gap"` is rejected
/// there: grid tracks carry no gutter, so a caller wanting one pads the
/// cell's own child or inserts a `Fixed` spacer track).
fn layout_grid_from_value(
    what: &str,
    value: &Value,
    spacing: Spacing,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutGrid, DecodeError> {
    let context = format!("{what} › grid");
    check_unknown_keys(
        diagnostics,
        &context,
        "grid",
        value,
        &["columns", "rows", "cells"],
    )?;
    let columns = grid_tracks_from_value(value, "columns", &context)?;
    let rows = grid_tracks_from_value(value, "rows", &context)?;
    let cells = required_list(value, "cells", &context)?;
    let capacity = columns.len() * rows.len();
    if cells.len() > capacity {
        return Err(DecodeError::borrow(
            &context,
            format!(
                "\"cells\" has {} entries but {} columns x {} rows leaves room for {capacity}",
                cells.len(),
                columns.len(),
                rows.len()
            ),
        ));
    }
    let children = cells
        .iter()
        .enumerate()
        .map(|(index, cell)| {
            let cell_context = format!("{context} › cells[{index}]");
            let cell = must_be_dict(&context, cell, &format!("cells[{index}]"))?;
            layout_node_from_value(&cell_context, cell, styles, diagnostics)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(LayoutGrid {
        columns,
        rows,
        children,
        spacing,
    })
}

/// Decodes a `"scroll"` node: `{"id", "axis", "offset", "show_scrollbar",
/// "content"}`. `"show_scrollbar"` is an optional bool (see
/// [`LayoutScroll::show_scrollbar`] for what omitting it means).
/// `"axis"` is optional (defaulting to `"vertical"`); `"offset"` is
/// optional and, when present, pins the controlled scroll position (see
/// [`LayoutScroll::offset`]'s own doc for the controlled/uncontrolled
/// policy); `"content"` is a required child node, recursively decoded by
/// [`layout_node_from_value`]. `spacing` is the node's own `"padding"`/
/// `"margin"` siblings, already decoded by [`spacing_from_value`] in the
/// caller (`"gap"` is rejected there — a scroll has no second sibling to
/// space it from).
fn layout_scroll_from_value(
    what: &str,
    value: &Value,
    spacing: Spacing,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutScroll, DecodeError> {
    let id = match obj_get(value, "id") {
        Some(v) => v
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| DecodeError::type_mismatch(what, "scroll.id", "a string"))?,
        None => return Err(DecodeError::missing_field(what, "scroll.id")),
    };
    let context = format!("{what} › scroll#{id}");
    check_unknown_keys(
        diagnostics,
        &context,
        "scroll",
        value,
        &["id", "axis", "offset", "show_scrollbar", "content"],
    )?;
    let axis = scroll_axis_from_value(&context, value)?;
    let offset = opt_f32(value, "offset", &context)?;
    let show_scrollbar = opt_bool(value, "show_scrollbar", &context)?;
    let content_value = required_dict(value, "content", &context)?;
    let content = layout_node_from_value(
        &format!("{context} › content"),
        content_value,
        styles,
        diagnostics,
    )?;
    Ok(LayoutScroll {
        id,
        axis,
        offset,
        content: Box::new(content),
        spacing,
        show_scrollbar,
    })
}

/// Decodes a `"split_tree"` node: `{"id", "root"}`, where `"root"` is
/// recursively either `{"leaf": <child node dict>}` or `{"split":
/// {"orientation", "ratio", "first", "second"}}` plus an optional
/// `"divider"` (the same `"orientation"`/`"divider"` spellings and values
/// as a top-level `"split"` node). Each `"leaf"`
/// becomes one position in the `quadraui::SplitTree` geometry built
/// alongside it, addressed by a synthetic, internal-only id; its decoded
/// content node is pushed onto the matching [`LayoutSplitTree::leaves`] in
/// the same pre-order, for [`crate::render::paint_layout`] to zip back
/// against the resolved rects at paint time.
fn layout_split_tree_from_value(
    what: &str,
    value: &Value,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutSplitTree, DecodeError> {
    let id = match obj_get(value, "id") {
        Some(v) => v
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| DecodeError::type_mismatch(what, "split_tree.id", "a string"))?,
        None => return Err(DecodeError::missing_field(what, "split_tree.id")),
    };
    let context = format!("{what} › split_tree#{id}");
    check_unknown_keys(diagnostics, &context, "split_tree", value, &["id", "root"])?;
    let root_value = required_dict(value, "root", &context)?;

    let mut leaves = Vec::new();
    let tree =
        split_tree_node_from_value(&context, &id, root_value, &mut leaves, styles, diagnostics)?;
    Ok(LayoutSplitTree { id, tree, leaves })
}

/// Recursively decodes one node of a `"split_tree"`'s `"root"` tree. A
/// `{"leaf": <node dict>}` decodes its content via [`layout_node_from_value`],
/// pushes it onto `leaves`, and returns a `SplitTree::Leaf` carrying a
/// synthetic id addressing its position (`"{tree_id}::leaf::{index}"`,
/// never user-facing, never checked by [`validate_unique_leaf_ids`]). A
/// `{"split": {...}}` recurses into `"first"`/`"second"` in pre-order,
/// matching the order the resolved split-tree layout's leaves are in.
fn split_tree_node_from_value(
    what: &str,
    tree_id: &str,
    value: &Value,
    leaves: &mut Vec<LayoutNode>,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<SplitTree, DecodeError> {
    check_unknown_keys(
        diagnostics,
        what,
        "split_tree node",
        value,
        &["leaf", "split"],
    )?;
    if let Some(v) = obj_get(value, "leaf") {
        let leaf_context = format!("{what} › leaf");
        let leaf_value = must_be_dict(what, v, "leaf")?;
        let content = layout_node_from_value(&leaf_context, leaf_value, styles, diagnostics)?;
        let placeholder = WidgetId::new(format!("{tree_id}::leaf::{}", leaves.len()));
        leaves.push(content);
        return Ok(SplitTree::leaf(placeholder));
    }
    if let Some(v) = obj_get(value, "split") {
        let split_value = must_be_dict(what, v, "split")?;
        let context = format!("{what} › split");
        check_unknown_keys(
            diagnostics,
            &context,
            "split",
            split_value,
            &["orientation", "ratio", "divider", "first", "second"],
        )?;

        let orientation = required_str(split_value, "orientation", &context)?;
        let direction = split_direction(&context, &orientation)?;
        let ratio = required_f32(split_value, "ratio", &context)?;
        let divider = split_divider(split_value, &context)?;

        let first_value = required_dict(split_value, "first", &context)?;
        let first = split_tree_node_from_value(
            &format!("{context} › first"),
            tree_id,
            first_value,
            leaves,
            styles,
            diagnostics,
        )?;
        let second_value = required_dict(split_value, "second", &context)?;
        let second = split_tree_node_from_value(
            &format!("{context} › second"),
            tree_id,
            second_value,
            leaves,
            styles,
            diagnostics,
        )?;

        return Ok(SplitTree::split(direction, ratio, first, second).with_divider(divider));
    }
    Err(DecodeError::borrow(
        what,
        "node must have a \"leaf\" or \"split\" key",
    ))
}

/// Per-tab icon colour when the `"icon"` dict omits its own `"color"` --
/// [`Icon::color`] is optional (`None` means "inherit the surrounding
/// row's foreground"), but [`TabIcon::color`] is mandatory, since a tab's
/// icon paints in its own identity colour regardless of the tab's
/// active/inactive state. White is as neutral a default as any fixed
/// colour can be against both light and dark themes.
const DEFAULT_TAB_ICON_COLOR: Color = Color::rgb(255, 255, 255);

/// Decodes a `"tabs"` node: `{"id", "tabs", "selected", "closable",
/// "scroll_offset", "right_segments", "active_accent", "compact",
/// "focused_index", "chrome"}`. `"tabs"` lists `{"id", "title", "content",
/// "closable", "is_dirty", "is_preview", "icon"}` entries (an empty list is
/// valid); `"selected"` indexes the one whose `"content"` child node paints
/// beneath the strip. `spacing` is the caller-decoded `"padding"`/`"margin"`.
/// `"chrome"` decodes into [`TabChrome`] on `tab_bar.chrome`; the node's
/// own `"focused_index"` overrides the one it carries. A tab's `"icon"`
/// decodes as the same [`Icon`] dict shape every other leaf accepts, and
/// lands on `tab_bar.icons` -- a list parallel to `tab_bar.tabs` -- as a
/// [`TabIcon`]; see [`DEFAULT_TAB_ICON_COLOR`] for the colour an `"icon"`
/// with no `"color"` of its own gets.
fn layout_tabs_from_value(
    what: &str,
    value: &Value,
    spacing: Spacing,
    styles: StyleContext<'_>,
    diagnostics: &DecodeDiagnostics,
) -> Result<LayoutTabs, DecodeError> {
    let id = match obj_get(value, "id") {
        Some(v) => v
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| DecodeError::type_mismatch(what, "tabs.id", "a string"))?,
        None => return Err(DecodeError::missing_field(what, "tabs.id")),
    };
    let context = format!("{what} › tabs#{id}");
    check_unknown_keys(
        diagnostics,
        &context,
        "tabs",
        value,
        &[
            "id",
            "tabs",
            "selected",
            "closable",
            "scroll_offset",
            "right_segments",
            "active_accent",
            "compact",
            "focused_index",
            "chrome",
        ],
    )?;

    let tabs_list = required_list(value, "tabs", &context)?;
    let mut items = Vec::with_capacity(tabs_list.len());
    let mut entries = Vec::with_capacity(tabs_list.len());
    let mut icons: Vec<Option<TabIcon>> = Vec::with_capacity(tabs_list.len());
    for (index, entry) in tabs_list.iter().enumerate() {
        let entry_context = format!("{context} › tabs[{index}]");
        if !entry.is_object() {
            return Err(DecodeError::type_mismatch(
                &context,
                format!("tabs[{index}]"),
                "an object",
            ));
        }
        check_unknown_keys(
            diagnostics,
            &entry_context,
            "tab",
            entry,
            &[
                "id",
                "title",
                "content",
                "closable",
                "is_dirty",
                "is_preview",
                "icon",
            ],
        )?;
        let tab_id = required_str(entry, "id", &entry_context)?;
        let tab_context = format!("{context} › tab#{tab_id}");
        let title = required_str(entry, "title", &tab_context)?;
        let content_value = required_dict(entry, "content", &tab_context)?;
        let content = layout_node_from_value(
            &format!("{tab_context} › content"),
            content_value,
            styles,
            diagnostics,
        )?;
        let is_closable = opt_bool(entry, "closable", &tab_context)?.unwrap_or(true);
        let is_dirty = opt_bool(entry, "is_dirty", &tab_context)?.unwrap_or(false);
        let is_preview = opt_bool(entry, "is_preview", &tab_context)?.unwrap_or(false);
        let icon: Option<TabIcon> = match obj_get(entry, "icon") {
            Some(v) => {
                let icon_value = must_be_dict(&tab_context, v, "icon")?;
                let icon: Icon = decode_value(&tab_context, icon_value)?;
                Some(TabIcon {
                    glyph: icon.glyph,
                    color: icon.color.unwrap_or(DEFAULT_TAB_ICON_COLOR),
                })
            }
            None => None,
        };

        items.push(TabItem {
            label: title,
            is_closable,
            is_dirty,
            is_preview,
            ..Default::default()
        });
        entries.push(LayoutTabEntry {
            id: tab_id,
            content: Box::new(content),
        });
        icons.push(icon);
    }

    let selected = opt_usize(value, "selected", &context)?.unwrap_or(0);
    if !items.is_empty() && selected >= items.len() {
        return Err(DecodeError::borrow(
            &context,
            format!(
                "\"selected\" index {selected} is out of range for {len} tab(s)",
                len = items.len()
            ),
        ));
    }
    if let Some(item) = items.get_mut(selected) {
        item.is_active = true;
    }

    let show_tab_close = opt_bool(value, "closable", &context)?.unwrap_or(true);
    let scroll_offset = opt_usize(value, "scroll_offset", &context)?.unwrap_or(0);
    let focused_index = opt_usize(value, "focused_index", &context)?;
    if let Some(idx) = focused_index {
        if !items.is_empty() && idx >= items.len() {
            return Err(DecodeError::borrow(
                &context,
                format!(
                    "\"focused_index\" {idx} is out of range for {len} tab(s)",
                    len = items.len()
                ),
            ));
        }
    }
    let right_segments: Vec<TabBarSegment> = match obj_get(value, "right_segments") {
        Some(v) => {
            if !v.is_array() {
                return Err(DecodeError::type_mismatch(
                    &context,
                    "right_segments",
                    "an array",
                ));
            }
            serde_json::from_value(v.clone()).map_err(|err| {
                DecodeError::borrow(&context, format!("invalid \"right_segments\": {err}"))
            })?
        }
        None => Vec::new(),
    };
    let active_accent: Option<Color> = match obj_get(value, "active_accent") {
        Some(v) => {
            let accent_value = must_be_dict(&context, v, "active_accent")?;
            Some(decode_value(&context, accent_value)?)
        }
        None => None,
    };
    let compact = opt_bool(value, "compact", &context)?.unwrap_or(false);
    let chrome: TabChrome = match obj_get(value, "chrome") {
        Some(v) => decode_value(&context, must_be_dict(&context, v, "chrome")?)?,
        None => TabChrome::default(),
    };

    Ok(LayoutTabs {
        tab_bar: TabBar {
            id: WidgetId::new(id),
            tabs: items,
            icons,
            scroll_offset,
            right_segments,
            active_accent,
            show_tab_close,
            compact,
            chrome,
            ..Default::default()
        },
        entries,
        selected,
        spacing,
        focused_index,
    })
}

#[cfg(test)]
#[path = "tests/layout.rs"]
mod tests;

/// The wire shapes of the eight [`LAYOUT_NODE_KEYS`] container nodes, the
/// leaf node and their shared sibling keys, as `schemars` types. The
/// decoder above reads these dicts key by key; these types describe the
/// same keys so the exported wire schema covers layout trees, and
/// `wire::schema`'s tests check every node the decoder accepts against
/// them.
#[cfg(feature = "schema")]
// These types are never constructed: they exist only for their derived
// `JsonSchema` impls.
#[allow(dead_code)]
pub mod schema {
    use std::borrow::Cow;

    use schemars::{JsonSchema, Schema, SchemaGenerator};

    use quadraui::{Chrome, Color, Icon, SectionSize, TabBarSegment, TabChrome, Toolbar};

    /// A `"padding"` value: one number for every side, an `{x, y}` pair,
    /// or per-side numbers.
    #[derive(JsonSchema)]
    #[serde(untagged)]
    pub enum PaddingValue {
        Uniform(f32),
        Axis(PaddingAxis),
        Sides(PaddingSides),
    }

    #[derive(JsonSchema)]
    pub struct PaddingAxis {
        #[serde(default)]
        pub x: Option<f32>,
        #[serde(default)]
        pub y: Option<f32>,
    }

    #[derive(JsonSchema)]
    pub struct PaddingSides {
        #[serde(default)]
        pub top: Option<f32>,
        #[serde(default)]
        pub right: Option<f32>,
        #[serde(default)]
        pub bottom: Option<f32>,
        #[serde(default)]
        pub left: Option<f32>,
    }

    /// A `"style"` colour token: a `Color` object, or a `"#rrggbb"` /
    /// `"#rrggbbaa"` hex string.
    #[derive(JsonSchema)]
    #[serde(untagged)]
    pub enum StyleColorValue {
        Color(Color),
        Hex(String),
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum CellOverflowValue {
        Ellipsis,
        Clip,
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum FontWeightValue {
        Normal,
        Bold,
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum TextTransformValue {
        None,
        Uppercase,
        Lowercase,
        Capitalize,
    }

    macro_rules! style_schema_ty {
        (f32) => {
            f32
        };
        (u8) => {
            u8
        };
        (u64) => {
            u64
        };
        (CellOverflow) => {
            CellOverflowValue
        };
        (TextTransform) => {
            TextTransformValue
        };
    }

    macro_rules! define_style_value {
        (
            colors: [ $( $cfield:ident => $tfield:ident ),* $(,)? ],
            theme_floats: [ $( $ffield:ident => $tffield:ident ),* $(,)? ],
            metrics: [ $( $mfield:ident : $mty:ident => $setter:ident => $decode:ident ),* $(,)? ],
        ) => {
            /// A node's `"style"` override, scoped to its subtree: every
            /// `Theme` colour token and `Style` metric token is an optional
            /// key (with `bg`/`fg`/`border`/`accent` aliasing
            /// `Theme::background`/`foreground`/`border_fg`/`accent_fg`),
            /// plus the font keys and the `hover`/`pressed`/`focus`
            /// interaction-state branches.
            #[derive(JsonSchema)]
            pub struct StyleValue {
                $( #[serde(default)] pub $cfield: Option<StyleColorValue>, )*
                $( #[serde(default)] pub $ffield: Option<f32>, )*
                $( #[serde(default)] pub $mfield: Option<style_schema_ty!($mty)>, )*
                #[serde(default)]
                pub font_family: Option<String>,
                #[serde(default)]
                pub font_size: Option<f32>,
                #[serde(default)]
                pub font_weight: Option<FontWeightValue>,
                #[serde(default)]
                pub hover: Option<Box<StyleValue>>,
                #[serde(default)]
                pub pressed: Option<Box<StyleValue>>,
                #[serde(default)]
                pub focus: Option<Box<StyleValue>>,
            }
        };
    }
    crate::layout::style_override_tokens!(define_style_value);

    /// One or more named style sets: a name, a whitespace-separated list
    /// of names, or an array of names.
    #[derive(JsonSchema)]
    #[serde(untagged)]
    pub enum ClassValue {
        One(String),
        Many(Vec<String>),
    }

    /// The sibling keys every node dict may carry.
    #[derive(JsonSchema)]
    pub struct NodeCommon {
        #[serde(default)]
        pub wire_version: Option<u32>,
        #[serde(default)]
        pub style: Option<StyleValue>,
        #[serde(default)]
        pub class: Option<ClassValue>,
        #[serde(default)]
        pub size: Option<SectionSize>,
        #[serde(default)]
        pub min: Option<f32>,
        #[serde(default)]
        pub max: Option<f32>,
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum JustifyValue {
        Start,
        Center,
        End,
        SpaceBetween,
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum AlignValue {
        Start,
        Center,
        End,
        Stretch,
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum OrientationValue {
        Horizontal,
        Vertical,
    }

    /// A split divider's cell-grid line family.
    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum DividerValue {
        Square,
        Rounded,
        Double,
        Heavy,
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum ScrollAxisValue {
        Vertical,
        Horizontal,
    }

    #[derive(JsonSchema)]
    pub struct LayoutRowNode {
        pub row: Vec<LayoutNode>,
        #[serde(default)]
        pub padding: Option<PaddingValue>,
        #[serde(default)]
        pub margin: Option<f32>,
        #[serde(default)]
        pub gap: Option<f32>,
        #[serde(default)]
        pub justify: Option<JustifyValue>,
        #[serde(default)]
        pub align: Option<AlignValue>,
        #[serde(default)]
        pub wrap: Option<bool>,
        /// Makes this row clickable — see [`crate::layout::LayoutContainer::id`].
        #[serde(default)]
        pub id: Option<String>,
        /// This row's own background/border — see
        /// [`crate::layout::LayoutContainer::chrome`].
        #[serde(default)]
        pub border: Option<Chrome>,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    pub struct LayoutColumnNode {
        pub column: Vec<LayoutNode>,
        #[serde(default)]
        pub padding: Option<PaddingValue>,
        #[serde(default)]
        pub margin: Option<f32>,
        #[serde(default)]
        pub gap: Option<f32>,
        #[serde(default)]
        pub justify: Option<JustifyValue>,
        #[serde(default)]
        pub align: Option<AlignValue>,
        #[serde(default)]
        pub wrap: Option<bool>,
        /// Makes this column clickable — see [`crate::layout::LayoutContainer::id`].
        #[serde(default)]
        pub id: Option<String>,
        /// This column's own background/border — see
        /// [`crate::layout::LayoutContainer::chrome`].
        #[serde(default)]
        pub border: Option<Chrome>,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    pub struct LayoutGridPayload {
        pub columns: Vec<quadraui::layout::GridTrack>,
        pub rows: Vec<quadraui::layout::GridTrack>,
        pub cells: Vec<LayoutNode>,
    }

    #[derive(JsonSchema)]
    pub struct LayoutGridNode {
        pub grid: LayoutGridPayload,
        #[serde(default)]
        pub padding: Option<PaddingValue>,
        #[serde(default)]
        pub margin: Option<f32>,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    pub struct LayoutSplitPayload {
        pub id: String,
        pub orientation: OrientationValue,
        pub ratio: f32,
        #[serde(default)]
        pub first_min: Option<f32>,
        #[serde(default)]
        pub second_min: Option<f32>,
        #[serde(default)]
        pub divider: Option<DividerValue>,
        pub first: Box<LayoutNode>,
        pub second: Box<LayoutNode>,
    }

    #[derive(JsonSchema)]
    pub struct LayoutSplitNode {
        pub split: LayoutSplitPayload,
        #[serde(default)]
        pub padding: Option<PaddingValue>,
        #[serde(default)]
        pub margin: Option<f32>,
        #[serde(default)]
        pub gap: Option<f32>,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    pub struct LayoutTabEntryNode {
        pub id: String,
        pub title: String,
        pub content: Box<LayoutNode>,
        #[serde(default)]
        pub closable: Option<bool>,
        #[serde(default)]
        pub is_dirty: Option<bool>,
        #[serde(default)]
        pub is_preview: Option<bool>,
        #[serde(default)]
        pub icon: Option<Icon>,
    }

    #[derive(JsonSchema)]
    pub struct LayoutTabsPayload {
        pub id: String,
        pub tabs: Vec<LayoutTabEntryNode>,
        #[serde(default)]
        pub selected: Option<usize>,
        #[serde(default)]
        pub closable: Option<bool>,
        #[serde(default)]
        pub scroll_offset: Option<usize>,
        #[serde(default)]
        pub focused_index: Option<usize>,
        #[serde(default)]
        pub right_segments: Option<Vec<TabBarSegment>>,
        #[serde(default)]
        pub active_accent: Option<Color>,
        #[serde(default)]
        pub compact: Option<bool>,
        #[serde(default)]
        pub chrome: Option<TabChrome>,
    }

    #[derive(JsonSchema)]
    pub struct LayoutTabsNode {
        pub tabs: LayoutTabsPayload,
        #[serde(default)]
        pub padding: Option<PaddingValue>,
        #[serde(default)]
        pub margin: Option<f32>,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    pub struct LayoutSidebarPanelPayload {
        pub id: String,
        #[serde(default)]
        pub toolbar: Option<Toolbar>,
        #[serde(default)]
        pub toolbar_height: Option<f32>,
        /// Same `"draggable"` flag a leaf's `LeafCommon` carries.
        #[serde(default)]
        pub draggable: Option<bool>,
        /// Same `"drop_target"` key a leaf's `LeafCommon` carries.
        #[serde(default)]
        pub drop_target: Option<DropTargetValue>,
        /// Same `"drag_payload_kind"` key a leaf's `LeafCommon` carries.
        #[serde(default)]
        pub drag_payload_kind: Option<String>,
        pub content: Box<LayoutNode>,
    }

    #[derive(JsonSchema)]
    pub struct LayoutSidebarPanelNode {
        pub sidebar_panel: LayoutSidebarPanelPayload,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    pub struct LayoutScrollPayload {
        pub id: String,
        #[serde(default)]
        pub axis: Option<ScrollAxisValue>,
        #[serde(default)]
        pub offset: Option<f32>,
        #[serde(default)]
        pub show_scrollbar: Option<bool>,
        pub content: Box<LayoutNode>,
    }

    #[derive(JsonSchema)]
    pub struct LayoutScrollNode {
        pub scroll: LayoutScrollPayload,
        #[serde(default)]
        pub padding: Option<PaddingValue>,
        #[serde(default)]
        pub margin: Option<f32>,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    pub struct SplitTreeSplitPayload {
        pub orientation: OrientationValue,
        pub ratio: f32,
        #[serde(default)]
        pub divider: Option<DividerValue>,
        pub first: Box<SplitTreeNode>,
        pub second: Box<SplitTreeNode>,
    }

    /// One `"split_tree"` node: a `{"leaf": <node>}` pane or a nested
    /// `{"split": {...}}`.
    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum SplitTreeNode {
        Leaf(Box<LayoutNode>),
        Split(SplitTreeSplitPayload),
    }

    #[derive(JsonSchema)]
    pub struct LayoutSplitTreePayload {
        pub id: String,
        pub root: SplitTreeNode,
    }

    #[derive(JsonSchema)]
    pub struct LayoutSplitTreeNode {
        pub split_tree: LayoutSplitTreePayload,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum A11yLiveValue {
        Off,
        Polite,
        Assertive,
    }

    /// A leaf's `"a11y"` override.
    #[derive(JsonSchema)]
    pub struct LeafA11y {
        #[serde(default)]
        pub label: Option<String>,
        #[serde(default)]
        pub description: Option<String>,
        #[serde(default)]
        pub live: Option<A11yLiveValue>,
    }

    /// The address scheme a leaf's (or `"sidebar_panel"` chrome's)
    /// `"drop_target"` wire key names: the bare legacy `true`/`false`, or
    /// `"rows"`/`"widget"` naming [`crate::wire::value::DropTargetKind`]
    /// explicitly. Mirrors [`drag_role_from_leaf_value`]'s own accepted
    /// shape.
    #[derive(JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum DropTargetKindValue {
        Rows,
        Widget,
    }

    /// See [`DropTargetKindValue`].
    #[derive(JsonSchema)]
    #[serde(untagged)]
    pub enum DropTargetValue {
        Bool(bool),
        Kind(DropTargetKindValue),
    }

    /// The keys a leaf node carries besides its one widget-kind key.
    #[derive(JsonSchema)]
    pub struct LeafCommon {
        pub id: String,
        #[serde(default)]
        pub draggable: Option<bool>,
        #[serde(default)]
        pub drop_target: Option<DropTargetValue>,
        /// An arbitrary string tag a binding reads back off the drag this
        /// leaf starts — see [`crate::wire::value::DragRole::drag_payload_kind`].
        #[serde(default)]
        pub drag_payload_kind: Option<String>,
        #[serde(default)]
        pub a11y: Option<LeafA11y>,
        /// Designates this leaf as title-bar content (see
        /// `crate::layout::LayoutNode::TitleBarContent`) rather than an
        /// ordinary in-window node.
        #[serde(default)]
        pub title_bar: Option<bool>,
        #[serde(flatten)]
        pub common: NodeCommon,
    }

    /// A leaf node: `{"id": ..., "<kind>": {...descriptor...}}`, with
    /// exactly one widget-kind key out of the kinds
    /// [`crate::wire::schema::leaf_kind_schemas`] lists.
    pub struct LayoutLeafNode;

    impl JsonSchema for LayoutLeafNode {
        fn schema_name() -> Cow<'static, str> {
            "LayoutLeafNode".into()
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            let mut schema = LeafCommon::json_schema(generator);
            let kinds = crate::wire::schema::leaf_kind_schemas(generator);
            let props = schema
                .ensure_object()
                .entry("properties")
                .or_insert_with(|| serde_json::Value::Object(Default::default()));
            if let Some(props) = props.as_object_mut() {
                for (kind, kind_schema) in kinds {
                    props.insert(kind.to_string(), kind_schema.to_value());
                }
            }
            schema.insert(
                "description".into(),
                "A widget leaf: an `id` plus exactly one widget-kind key holding that kind's \
                 descriptor."
                    .into(),
            );
            schema
        }
    }

    /// One layout-tree node: a container or a widget leaf.
    #[derive(JsonSchema)]
    #[serde(untagged)]
    pub enum LayoutNode {
        Row(LayoutRowNode),
        Column(LayoutColumnNode),
        Grid(LayoutGridNode),
        Split(LayoutSplitNode),
        Tabs(LayoutTabsNode),
        SidebarPanel(LayoutSidebarPanelNode),
        Scroll(LayoutScrollNode),
        SplitTree(LayoutSplitTreeNode),
        Leaf(LayoutLeafNode),
    }
}
