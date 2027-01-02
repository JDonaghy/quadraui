"""Typed node constructors: small functions that build a `Node` -- a tiny,
backend-agnostic description of one layout-tree element -- instead of a raw
wire dict. Each constructor takes the same fields the matching
`quadraui.wire` `TypedDict` names, plus `on_*` callback keywords for the
`UiEvent` shapes that element can raise (see `quadraui.app.runtime` for how
those get dispatched). `Node.build` closes over everything except its
children, so `quadraui.app.runtime._walk` only has to resolve children and
an id before calling it.

A constructor that produces a `TypedDict` your type checker already knows
(`Button`, `TreeView`, ...) is deliberately *not*
re-validated here -- passing a malformed `rows`/`columns`/`style` fails the
same way it always has, at the native extension's own decode step.
"""

from __future__ import annotations

import itertools
from contextvars import ContextVar
from dataclasses import dataclass, field
from typing import List as _List
from typing import Tuple as _Tuple
from typing import TYPE_CHECKING, Any, Callable, Dict, Literal, Optional, Sequence, Union

# `list[...]` (lowercase, PEP 585) rather than `typing.List` throughout this
# module's own annotations -- `List` is this module's own node constructor
# (`List(items, ...)`, the typed-widget counterpart of `Table`/`Tree`), so
# importing `typing.List` under that same name would shadow it the moment
# the constructor is defined below. `from __future__ import annotations`
# (above) means every annotation here is a deferred string, never evaluated
# at import time, so the lowercase builtin generic is safe on this package's
# minimum-supported interpreter too.

if TYPE_CHECKING:
    # `quadraui.wire` is a stub-only module (no backing `.py`) -- see its own
    # module docstring -- so this import only runs under a type checker.
    from quadraui.wire import (
        Accelerator,
        BreadcrumbsOverflow,
        Cell as CellDescriptor,
        Chart as ChartDescriptor,
        ChartEvent,
        ChartKind,
        ChatEvent,
        ChatRole,
        CellEditMode,
        CellEditState,
        Color,
        Column as ColumnDescriptor,
        CommandCenterTarget,
        ControlWidth,
        Crumb as CrumbDescriptor,
        DataRow as DataRowDescriptor,
        DiffEditability,
        DiffHunk as DiffHunkDescriptor,
        DiffMode,
        DiffPane,
        DropTargetKindValue,
        FormSpacing,
        HeaderAction as HeaderActionDescriptor,
        Icon,
        IconGridItem as IconGridItemDescriptor,
        ImageFit,
        ItemsWindow,
        LabelAlign,
        LabelPosition,
        ListItem as ListItemDescriptor,
        PaletteItem as PaletteItemDescriptor,
        PaletteMode,
        PalettePreview as PalettePreviewDescriptor,
        RowAlign,
        Series as SeriesDescriptor,
        StatusBarSegment,
        StyledText,
        TabBarSegment as TabBarSegmentDescriptor,
        TabChrome,
        TabItem as TabItemDescriptor,
        TerminalCell as TerminalCellDescriptor,
        TerminalScrollbar as TerminalScrollbarDescriptor,
        TextDisplayLine as TextDisplayLineDescriptor,
        ToolbarButton as ToolbarButtonDescriptor,
        Toolbar as ToolbarDescriptor,
        TreeRow as TreeRowDescriptor,
        TreeRowActions,
        TreeStyle,
        TreeTableControllerNode as TreeTableControllerNodeDescriptor,
        ValidationState,
    )

__all__ = [
    "Node",
    "Split",
    "Column",
    "Row",
    "SidebarPanel",
    "Scroll",
    "Tab",
    "Tabs",
    "TabBar",
    "SplitTree",
    "SplitTreeLeaf",
    "SplitTreeSplit",
    "Breadcrumbs",
    "Tree",
    "Table",
    "TableBody",
    "MsvSection",
    "MultiSectionView",
    "TreeTable",
    "CellGrid",
    "CellGridCheckbox",
    "List",
    "IconGrid",
    "StatusBar",
    "TextDisplay",
    "Text",
    "Button",
    "Toolbar",
    "MenuBar",
    "Menu",
    "MenuItem",
    "MenuSeparator",
    "Form",
    "ToggleField",
    "TextInputField",
    "SliderField",
    "PasswordField",
    "TextAreaField",
    "SelectField",
    "Checkbox",
    "Slider",
    "Select",
    "Password",
    "TextArea",
    "TextField",
    "Image",
    "CommandCenter",
    "Palette",
    "Terminal",
    "Chart",
    "DiffView",
    "Progress",
]

# A renderable value: a `Node`, a `Component` (duck-typed -- `quadraui.app`
# imports both from the same place, but `nodes.py` itself never imports
# `component.py`, so there is no import cycle), a raw wire dict/`None`
# (passed through unchanged, the escape hatch into the lower-level API), or
# a list of any of those (a repeated child slot, e.g. `Tabs`' own `tabs`).
Renderable = Any

# `TreeView.style` is a required field on the wire (unlike every
# other layout knob this layer leaves optional) -- used whenever `Tree(...)`
# doesn't pass its own `style=`.
_DEFAULT_TREE_STYLE = {
    "indent": 2,
    "show_chevrons": True,
    "chevron_expanded": "▾",
    "chevron_collapsed": "▸",
}

# `MenuBar`'s own echo of `AppMenuEvent::Changed` -- which menu is open and
# where the highlight sits -- is visible state the host owns (see
# `quadraui::compose::AppMenu`'s own module doc); unlike every other
# controlled/uncontrolled split in this module, there's no tree position to
# hang that state on, since a `MenuBar` node's own `build` is a plain
# function called fresh on every render with no link back to the `App`
# driving it. `App._render_once` binds this to its own per-bar-id store
# before calling `view()` (see `runtime.py`), and clears it again after, so
# `MenuBar.build` below can read the previous frame's view back without
# either one importing the other -- `nodes.py` never imports `runtime.py`,
# only the reverse (see this module's own doc on the import direction).
_menu_views_var: "ContextVar[Optional[Dict[str, Dict[str, Any]]]]" = ContextVar("_menu_views_var", default=None)


@dataclass
class Node:
    """One layout-tree element awaiting an id and a place in the tree.
    `kind` is cosmetic (debugging only); `children` maps each named child
    slot this node has (`"first"`/`"second"` for `Split`, `"tabs"` for
    `Tabs`, ...) to whatever `Renderable` was passed in. `callbacks` names
    the `on_*` keywords this node's own constructor was given, by the same
    name `quadraui.app.runtime`'s event-dispatch table looks them up under.
    `build(resolved_id, resolved_children)` returns the wire dict: every
    constructor below supplies its own closure, so a `Node` itself never
    needs to know the wire shape of anything but its own children slots.
    `layout` holds the `size`/`min`/`max` sibling keys this node carries as
    a `Column`/`Row` child (see `_sized`), merged into the built dict.

    `extra_callbacks`, when set, is called with the resolved node id and
    returns further id -> {event_name: callable} registrations besides the
    node's own (`callbacks`) -- for a node whose wire payload embeds other
    addressable ids of its own that aren't separate tree children, so
    `_walk` never sees them as `Node`s to resolve on its own (`MenuBar`'s
    per-item `on_activate`, keyed by each menu item's own id rather than
    the bar's). Takes the resolved id so an item with no explicit id of
    its own can still derive a stable one from it.
    """

    kind: str
    id: Optional[str]
    callbacks: Dict[str, Callable[..., None]]
    children: Dict[str, Renderable]
    build: Callable[[str, Dict[str, Any]], Dict[str, Any]]
    layout: Dict[str, Any] = field(default_factory=dict)
    extra_callbacks: Optional[Callable[[str], Dict[str, Dict[str, Callable[..., None]]]]] = None


# How much of its parent `Column`/`Row` a child takes along the stack's main
# axis: an `int` is a fixed size in portable pixels (a TUI cell is 8 px wide
# and 16 px tall, so `size=32` is two rows of a `Column` on TUI),
# `"30%"` a share of the parent, `"2fr"` a weight shared out of what is left,
# `"content"` the child's natural size, and `None` (the default) an equal share
# of what is left. A raw wire `SectionSize` (`{"Weight": 2.0}`, `"Content"`)
# passes through unchanged.
SizeSpec = Union[int, str, Dict[str, Any], None]


def _size_wire(size: SizeSpec) -> Any:
    """`SizeSpec` -> the wire `SectionSize` the stack solver reads."""
    if isinstance(size, bool):
        raise TypeError(f"size must be an int, a str or a dict, not {size!r}")
    if isinstance(size, int):
        return {"Fixed": size}
    if isinstance(size, dict):
        return size
    if isinstance(size, str):
        text = size.strip()
        if text in ("Content", "EqualShare"):
            return text
        if text == "content":
            return "Content"
        try:
            if text.endswith("%"):
                return {"Percent": float(text[:-1]) / 100.0}
            if text.endswith("fr"):
                return {"Weight": float(text[:-2])}
        except ValueError:
            pass
    raise ValueError(f'size must be an int, "N%", "Nfr", "content" or a wire SectionSize, not {size!r}')


def _sized(node: Node, size: SizeSpec, min: Optional[float], max: Optional[float]) -> Node:
    """Records a node's own `size`/`min`/`max` as a `Column`/`Row` child.
    `min`/`max` clamp the resolved main-axis size, in the same portable
    pixels as an `int` size."""
    if size is not None:
        node.layout["size"] = _size_wire(size)
    if min is not None:
        node.layout["min"] = min
    if max is not None:
        node.layout["max"] = max
    return node


def _callbacks(**named: Optional[Callable[..., None]]) -> Dict[str, Callable[..., None]]:
    return {name: fn for name, fn in named.items() if fn is not None}


# `drop_target=`'s own type: the bare legacy `True`/`False` (still means
# "widget"), or `"rows"`/`"widget"` naming `crate::wire::value::DropTargetKind`
# explicitly so a drop resolves `DragOver`/`Dropped`'s own `target_idx` to a
# row index rather than `None` -- see `crate::wire::value::drag_role_from_leaf_value`.
DropTarget = Union[bool, "DropTargetKindValue"]


def _drag_role_wire(
    wire: Dict[str, Any],
    draggable: Optional[bool],
    drop_target: Optional["DropTarget"],
    drag_payload_kind: Optional[str] = None,
) -> None:
    """Merges `draggable=`/`drop_target=`/`drag_payload_kind=` into a
    leaf's own outer wire dict, in place, as siblings of `id` and the one
    widget-kind key -- the shape the wire decoder's `LeafCommon` requires
    for all three keys. Leaf-only: a container (`Split`/`Column`/`Row`/
    `Tabs`/`Scroll`/`split_tree`/`grid`) rejects them with a hard decode
    error, so this is only ever called from a leaf node's own `build`."""
    if draggable is not None:
        wire["draggable"] = draggable
    if drop_target is not None:
        wire["drop_target"] = drop_target
    if drag_payload_kind is not None:
        wire["drag_payload_kind"] = drag_payload_kind


def _drag_event_callbacks(
    on_drag_start: Optional[Callable[..., None]],
    on_drag_over: Optional[Callable[..., None]],
    on_drop: Optional[Callable[..., None]],
    on_drag_started: Optional[Callable[..., None]] = None,
    on_dropped: Optional[Callable[..., None]] = None,
    on_drag_out: Optional[Callable[..., Any]] = None,
) -> Dict[str, Callable[..., Any]]:
    """Resolves the drag-gesture callback keywords every draggable/
    drop_target leaf shares: `on_drag_start`/`on_drop` are the current
    names, `on_drag_started`/`on_dropped` the pre-`DragGestureWireEvent`-
    reshape spelling this layer still accepts as an alias -- the new
    keyword wins when a caller somehow passes both. `on_drag_over` keeps
    its one name; only its own call shape changed. Registers under the
    new names alone, so `App._dispatch`'s own lookup
    (`_dispatch_drag_gesture`) only ever has one callback-name table to
    check per event kind, regardless of which keyword spelling the node
    was built with. `on_drag_out` registers as-is: `App` calls it when a
    drag from this leaf leaves the window (see `Table`'s own doc)."""
    return _callbacks(
        on_drag_start=on_drag_start if on_drag_start is not None else on_drag_started,
        on_drag_over=on_drag_over,
        on_drop=on_drop if on_drop is not None else on_dropped,
        on_drag_out=on_drag_out,
    )


def _as_styled_text(value: Any) -> Any:
    """`Form`/field `label=`/`hint=` take either a plain string (wrapped
    here into one unstyled span) or an already-built `StyledText`
    `TypedDict`, so the two text fields every form field has don't force
    a raw dict just to set a caption -- unlike `rows`/`options`/other
    structured fields elsewhere in this module, which stay raw per this
    module's own doc on deliberately not re-validating a `TypedDict`
    shape your type checker already knows."""
    if isinstance(value, str):
        return {"spans": [{"text": value, "fg": None, "bg": None}]}
    return value


# --- composition: split / column / row / sidebar_panel / scroll / tabs -----


def Split(
    first: Renderable,
    second: Renderable,
    *,
    id: Optional[str] = None,
    orientation: str = "horizontal",
    ratio: float = 0.5,
    first_min: Optional[float] = None,
    second_min: Optional[float] = None,
    on_resize: Optional[Callable[[float], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A resizable two-pane divider. `ratio` is read back as *uncontrolled*
    from the second frame on as long as every render resends the same
    literal -- a user drag then persists in the framework's own
    widget-state store with no state this layer needs to track; see
    `QuiApp.widget_state`'s own doc.

    `on_resize(ratio)` fires for each move of a divider drag
    (`SplitDividerDragged`) with the new first-pane ratio, after the
    framework has already applied it -- for an app that persists the
    layout, or pins `ratio` from its own state."""

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "orientation": orientation,
            "ratio": ratio,
            "first": children["first"],
            "second": children["second"],
        }
        if first_min is not None:
            payload["first_min"] = first_min
        if second_min is not None:
            payload["second_min"] = second_min
        return {"split": payload}

    callbacks = _callbacks(on_resize=_split_resize_adapter(on_resize))
    return _sized(Node("split", id, callbacks, {"first": first, "second": second}, build), size, min, max)


def _split_resize_adapter(on_resize: Optional[Callable[[float], Any]]) -> Optional[Callable[..., Any]]:
    """`Split`'s `on_resize(ratio)` as the `(split_index, ratio)` callback
    the runtime's `SplitDividerDragged` route calls for every split kind."""
    if on_resize is None:
        return None
    resize = on_resize

    def adapter(_split_index: int, ratio: float) -> Any:
        return resize(ratio)

    return adapter


class _SplitTreeSpec:
    """One `SplitTree` node: a leaf pane (`content` set) or a nested
    split (`first`/`second` set) -- built by `SplitTreeLeaf` and
    `SplitTreeSplit`, never directly."""

    def __init__(
        self,
        content: Renderable = None,
        first: Optional["_SplitTreeSpec"] = None,
        second: Optional["_SplitTreeSpec"] = None,
        orientation: str = "horizontal",
        ratio: float = 0.5,
    ) -> None:
        self.content = content
        self.first = first
        self.second = second
        self.orientation = orientation
        self.ratio = ratio

    def is_leaf(self) -> bool:
        return self.first is None


def SplitTreeLeaf(content: Renderable) -> _SplitTreeSpec:
    """A `SplitTree` pane holding `content`."""
    return _SplitTreeSpec(content=content)


def SplitTreeSplit(
    first: _SplitTreeSpec,
    second: _SplitTreeSpec,
    *,
    orientation: str = "horizontal",
    ratio: float = 0.5,
) -> _SplitTreeSpec:
    """A `SplitTree` divider between two sub-trees (each a `SplitTreeLeaf`
    or another `SplitTreeSplit`). `ratio` is the first side's share, read
    back as uncontrolled the same way `Split`'s own `ratio` is."""
    return _SplitTreeSpec(first=first, second=second, orientation=orientation, ratio=ratio)


def _split_tree_leaves(spec: _SplitTreeSpec, out: _List[Renderable]) -> None:
    if spec.is_leaf():
        out.append(spec.content)
        return
    assert spec.first is not None and spec.second is not None
    _split_tree_leaves(spec.first, out)
    _split_tree_leaves(spec.second, out)


def _split_tree_wire(spec: _SplitTreeSpec, leaves: _List[Any], cursor: _List[int]) -> Dict[str, Any]:
    if spec.is_leaf():
        leaf = leaves[cursor[0]]
        cursor[0] += 1
        return {"leaf": leaf}
    assert spec.first is not None and spec.second is not None
    return {
        "split": {
            "orientation": spec.orientation,
            "ratio": spec.ratio,
            "first": _split_tree_wire(spec.first, leaves, cursor),
            "second": _split_tree_wire(spec.second, leaves, cursor),
        }
    }


def SplitTree(
    root: _SplitTreeSpec,
    *,
    id: Optional[str] = None,
    on_resize: Optional[Callable[[int, float], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """An N-pane tiling layout (`split_tree`): `root` is a
    `SplitTreeLeaf(content)` or a `SplitTreeSplit(first, second,
    orientation=..., ratio=...)` nesting more of either. Every divider is
    draggable; a drag persists in the framework's widget-state store the
    same way `Split`'s does. `on_resize(split_index, ratio)` fires for
    each move of a divider drag (`SplitDividerDragged`), where
    `split_index` is the pre-order index of the dragged split among
    `root`'s `SplitTreeSplit` nodes."""

    leaves: _List[Renderable] = []
    _split_tree_leaves(root, leaves)

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        return {"split_tree": {"id": node_id, "root": _split_tree_wire(root, children["leaves"], [0])}}

    callbacks = _callbacks(on_resize=on_resize)
    return _sized(Node("split_tree", id, callbacks, {"leaves": leaves}, build), size, min, max)


def Column(
    *items: Renderable,
    id: Optional[str] = None,
    on_click: Optional[Callable[[], None]] = None,
    padding: Any = None,
    margin: Optional[float] = None,
    gap: Optional[float] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A vertical stack. Giving it `id=` or `on_click=` makes the whole
    stack clickable: a press that lands in its padding/gaps, or on passive
    content such as a plain `Text`, with no narrower child claiming it,
    resolves to this container as a whole (`UiEvent::ContainerClicked`) --
    the same composite-tile seam `quadraui::app::node::Node::on_click`
    documents on the native side. `on_click()` fires for a plain left
    click only; a double-click's own second press (reported separately as
    `DoubleClick`) does not also invoke it. Omitting both keeps the
    pre-existing, non-clickable shape every `Column` had before a
    container could carry an id."""

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        wire: Dict[str, Any] = {"column": children["items"]}
        if padding is not None:
            wire["padding"] = padding
        if margin is not None:
            wire["margin"] = margin
        if gap is not None:
            wire["gap"] = gap
        if id is not None or on_click is not None:
            wire["id"] = node_id
        return wire

    callbacks = _callbacks(on_click=on_click)
    return _sized(Node("column", id, callbacks, {"items": list(items)}, build), size, min, max)


def Row(
    *items: Renderable,
    id: Optional[str] = None,
    on_click: Optional[Callable[[], None]] = None,
    padding: Any = None,
    margin: Optional[float] = None,
    gap: Optional[float] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A horizontal stack -- `Column`'s sibling, same `id=`/`on_click=`
    clickable-container shape."""

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        wire: Dict[str, Any] = {"row": children["items"]}
        if padding is not None:
            wire["padding"] = padding
        if margin is not None:
            wire["margin"] = margin
        if gap is not None:
            wire["gap"] = gap
        if id is not None or on_click is not None:
            wire["id"] = node_id
        return wire

    callbacks = _callbacks(on_click=on_click)
    return _sized(Node("row", id, callbacks, {"items": list(items)}, build), size, min, max)


def SidebarPanel(
    content: Renderable,
    *,
    id: Optional[str] = None,
    toolbar: Optional["ToolbarDescriptor"] = None,
    toolbar_height: Optional[float] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A reserved-top-slot chrome wrapper -- `toolbar` is a raw
    `ToolbarDescriptor` (build one with `Toolbar(...)`), not a child `Node`:
    it paints above `content` but isn't itself a layout-tree child. Takes no
    `draggable=`/`drop_target=` of its own: the wire decoder's drag-role
    keys are leaf-only, and `sidebar_panel` is one of the container node
    kinds that rejects them outright -- a leaf inside `content` carries
    either instead."""

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "content": children["content"]}
        if toolbar is not None:
            payload["toolbar"] = toolbar
        if toolbar_height is not None:
            payload["toolbar_height"] = toolbar_height
        return {"sidebar_panel": payload}

    return _sized(Node("sidebar_panel", id, {}, {"content": content}, build), size, min, max)


def Scroll(
    content: Renderable,
    *,
    id: Optional[str] = None,
    axis: Literal["vertical", "horizontal"] = "vertical",
    offset: Optional[float] = None,
    show_scrollbar: Optional[bool] = None,
    padding: Any = None,
    margin: Optional[float] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A scrollable viewport around a single `content` subtree, built on
    `quadraui::ScrollView`. `axis` picks which dimension scrolls
    (`"vertical"`/`"horizontal"`); `offset` is the same controlled/
    uncontrolled surface-pixel scroll position `scroll_offset` is
    elsewhere -- omit it to let the framework own the position across
    frames (mouse wheel, PageUp/PageDown, a scrollbar drag), or pass it on
    every render to pin it from the app's own state. `padding`/`margin`
    inset the viewport before `content` is measured/painted; there's no
    `gap` -- a scroll has only one content subtree, nothing to space it
    from.

    `show_scrollbar`, on either axis: omitted, the bar is painted along
    the scrolling edge whenever the content overflows. `True` also makes
    the pane itself a Tab stop (and clickable to focus) that the arrow
    keys along `axis`, PageUp/PageDown and Home/End scroll, as
    `TextDisplay(show_scrollbar=True)` does. `False` paints no bar and
    gives its gutter back to the content."""

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "content": children["content"]}
        if axis != "vertical":
            payload["axis"] = axis
        if offset is not None:
            payload["offset"] = offset
        if show_scrollbar is not None:
            payload["show_scrollbar"] = show_scrollbar
        wire: Dict[str, Any] = {"scroll": payload}
        if padding is not None:
            wire["padding"] = padding
        if margin is not None:
            wire["margin"] = margin
        return wire

    return _sized(Node("scroll", id, {}, {"content": content}, build), size, min, max)


@dataclass
class _TabSpec:
    content: Renderable
    title: str
    id: Optional[str] = None
    closable: Optional[bool] = None
    is_dirty: Optional[bool] = None
    is_preview: Optional[bool] = None


def Tab(
    content: Renderable,
    *,
    title: str,
    id: Optional[str] = None,
    closable: Optional[bool] = None,
    is_dirty: Optional[bool] = None,
    is_preview: Optional[bool] = None,
) -> _TabSpec:
    """One `Tabs(...)` entry. `id` defaults to `"<tabs_id>:tab:<index>"` if
    omitted -- stable across re-render as long as this tab's position among
    its siblings doesn't change, the same rule `Node`'s own auto-id follows."""
    return _TabSpec(content, title, id, closable, is_dirty, is_preview)


def Tabs(
    tabs: Sequence[_TabSpec],
    *,
    id: Optional[str] = None,
    closable: Optional[bool] = None,
    show_tab_close: Optional[bool] = None,
    active_index: Optional[int] = None,
    scroll_offset: Optional[int] = None,
    focused_index: Optional[int] = None,
    chrome: Optional["TabChrome"] = None,
    right_segments: Optional[list["TabBarSegmentDescriptor"]] = None,
    active_accent: Optional["Color"] = None,
    compact: Optional[bool] = None,
    on_close: Optional[Callable[[int], None]] = None,
    on_activate: Optional[Callable[[int], None]] = None,
    on_reorder: Optional[Callable[[int, int], None]] = None,
    on_button_click: Optional[Callable[[str], None]] = None,
    on_context_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    on_middle_click: Optional[Callable[[int], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A closable tab strip. Which tab is *active* is framework-owned
    widget state (a click already applies `TabActivated` before this
    layer's own `on_activate` would even see it) -- `on_activate` exists for
    the rarer case an app wants to react to the switch itself (logging,
    say), not to pin the index back into this node; see `Node` callbacks
    for how it is looked up. `on_close` fires on the tab's own `TabClosed`;
    this node never removes the tab itself -- the caller still owns `tabs`.
    `on_reorder(from_index, to_index)` fires once a tab drag completes
    (`TabReordered`); like `on_activate`/`on_close`, the widget's own strip
    already reflects the drag by the time this fires -- the caller still owns
    `tabs` and reorders its own list to keep the next render in sync.
    `on_button_click(id)` fires on `ButtonClicked` -- a click on a
    `right_segments` entry, with that segment's own id; it never activates
    or closes a tab. `on_context_menu(index, position)` fires on a
    right-click on a tab's body (`ContextMenuRequested`) and
    `on_middle_click(index)` on a middle-click (`TabMiddleClicked`, the
    conventional "close this tab" gesture); neither changes the strip
    itself.

    `active_index` pins which tab is active from app state (the wire's
    `selected`); omit it to leave the choice uncontrolled. Pass it on every
    render, updating it from `on_activate` too, so a click and the pinned
    value never fight. `scroll_offset` is the first visible tab when the
    strip overflows (omit it to let the strip keep the active tab in
    view); `focused_index` paints a keyboard-focus ring on that tab without
    activating it; `chrome` is a `TabChrome` dict (active-tab framing,
    close-glyph separator) whose own `focused_index` is ignored in favour
    of this node's. `show_tab_close=False` hides every tab's close button
    -- the same bar-wide switch `closable` writes; `closable` wins when
    both are given."""

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        wired_tabs = []
        for i, (spec, content_wire) in enumerate(zip(tabs, children["tabs"])):
            entry: Dict[str, Any] = {
                "id": spec.id or f"{node_id}:tab:{i}",
                "title": spec.title,
                "content": content_wire,
            }
            if spec.closable is not None:
                entry["closable"] = spec.closable
            if spec.is_dirty is not None:
                entry["is_dirty"] = spec.is_dirty
            if spec.is_preview is not None:
                entry["is_preview"] = spec.is_preview
            wired_tabs.append(entry)
        payload: Dict[str, Any] = {"id": node_id, "tabs": wired_tabs}
        show_close = closable if closable is not None else show_tab_close
        if show_close is not None:
            payload["closable"] = show_close
        if active_index is not None:
            payload["selected"] = active_index
        if scroll_offset is not None:
            payload["scroll_offset"] = scroll_offset
        if focused_index is not None:
            payload["focused_index"] = focused_index
        if chrome is not None:
            payload["chrome"] = chrome
        if right_segments is not None:
            payload["right_segments"] = right_segments
        if active_accent is not None:
            payload["active_accent"] = active_accent
        if compact is not None:
            payload["compact"] = compact
        return {"tabs": payload}

    callbacks = _callbacks(
        on_close=on_close,
        on_activate=on_activate,
        on_reorder=on_reorder,
        on_button_click=on_button_click,
        on_context_menu=on_context_menu,
        on_middle_click=on_middle_click,
    )
    children = {"tabs": [spec.content for spec in tabs]}
    return _sized(Node("tabs", id, callbacks, children, build), size, min, max)


def TabBar(
    tabs: list["TabItemDescriptor"],
    *,
    id: Optional[str] = None,
    active_accent: Optional["Color"] = None,
    compact: Optional[bool] = None,
    show_tab_close: Optional[bool] = None,
    scroll_offset: Optional[int] = None,
    right_segments: Optional[list["TabBarSegmentDescriptor"]] = None,
    on_activate: Optional[Callable[[int], None]] = None,
    on_close: Optional[Callable[[int], None]] = None,
    on_reorder: Optional[Callable[[int, int], None]] = None,
    on_button_click: Optional[Callable[[str], None]] = None,
    on_context_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    on_middle_click: Optional[Callable[[int], None]] = None,
    draggable: Optional[bool] = None,
    drop_target: Optional["DropTarget"] = None,
    drag_payload_kind: Optional[str] = None,
    on_drag_start: Optional[Callable[[list[int]], None]] = None,
    on_drag_over: Optional[Callable[[Optional[int], Dict[str, bool]], None]] = None,
    on_drop: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    on_drag_out: Optional[Callable[[list[int]], Sequence[Any]]] = None,
    on_drag_started: Optional[Callable[[list[int]], None]] = None,
    on_dropped: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A standalone `tab_bar` leaf: just the strip, with no per-tab
    `content` subtree of its own -- unlike `Tabs`, which pairs the same
    strip with each tab's own content panel. `tabs` is a plain list of
    raw `TabItem` dicts (`{"label": ..., "is_active": ..., "is_closable":
    ..., "is_dirty": ..., "is_preview": ...}`), per this module's own
    policy of not re-validating a `TypedDict` shape your type checker
    already knows.

    `on_activate(index)` fires on `TabActivated` (a click); `on_close(index)`
    on `TabClosed` (the tab's own close button, only painted when
    `show_tab_close` and the tab's own `is_closable` both hold);
    `on_reorder(from_index, to_index)` on `TabReordered` (a press-drag-
    release gesture that moved one tab within this bar); `on_button_click(id)`
    on `ButtonClicked` -- a click on a `right_segments` entry, never
    activating or closing a tab; `on_context_menu(index, position)` on
    `ContextMenuRequested` (a right-click on a tab's body) and
    `on_middle_click(index)` on `TabMiddleClicked` -- the same callback
    names `Tabs`' own strip reports, since both wire kinds share one
    `UiEvent::TabBar` shape.

    `draggable=True`/`drop_target=True` (or `"rows"`/`"widget"`) and
    `on_drag_start`/`on_drag_over`/`on_drop` (`on_drag_started`/`on_dropped`
    still work as aliases) are the same generic drag-gesture surface
    `Table`'s own doc describes -- distinct from `on_reorder`'s own
    within-bar `TabReordered`: this is the generic gesture a `tab_bar`
    marked both `draggable` and `drop_target` fires for the same press,
    e.g. to drag a tab out into another bar entirely."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "tabs": tabs}
        if active_accent is not None:
            payload["active_accent"] = active_accent
        if compact is not None:
            payload["compact"] = compact
        if show_tab_close is not None:
            payload["show_tab_close"] = show_tab_close
        if scroll_offset is not None:
            payload["scroll_offset"] = scroll_offset
        if right_segments is not None:
            payload["right_segments"] = right_segments
        wire: Dict[str, Any] = {"id": node_id, "tab_bar": payload}
        _drag_role_wire(wire, draggable, drop_target, drag_payload_kind)
        return wire

    callbacks = _callbacks(
        on_activate=on_activate,
        on_close=on_close,
        on_reorder=on_reorder,
        on_button_click=on_button_click,
        on_context_menu=on_context_menu,
        on_middle_click=on_middle_click,
        **_drag_event_callbacks(
            on_drag_start, on_drag_over, on_drop, on_drag_started, on_dropped, on_drag_out=on_drag_out
        ),
    )
    return _sized(Node("tab_bar", id, callbacks, {}, build), size, min, max)


@dataclass
class _WorkspaceDocSpec:
    id: str
    label: str
    closable: Optional[bool] = None
    dirty: Optional[bool] = None


def WorkspaceDoc(
    id: str,
    label: str,
    *,
    closable: Optional[bool] = None,
    dirty: Optional[bool] = None,
) -> _WorkspaceDocSpec:
    """One `Workspace(...)` entry: an opaque, host-defined `id` (a path, a
    URI, a database key -- whatever the app wants) plus the `label` its tab
    paints. `closable=False` hides that tab's close button (defaults to
    `True`); `dirty=True` paints the unsaved-changes marker (`●`) instead
    of the close glyph."""
    return _WorkspaceDocSpec(id, label, closable, dirty)


def Workspace(
    docs: Sequence[_WorkspaceDocSpec],
    *,
    id: Optional[str] = None,
    active_index: Optional[int] = None,
    preview: Optional[str] = None,
    active_accent: Optional["Color"] = None,
    on_open: Optional[Callable[[str, int], None]] = None,
    on_activate: Optional[Callable[[str, int], None]] = None,
    on_close: Optional[Callable[[str, int], None]] = None,
    on_reorder: Optional[Callable[[str, int, int], None]] = None,
    on_promote: Optional[Callable[[str], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """An open-N-view-one document strip, built on `quadraui::Workspace`:
    an ordered set of opaque document ids with exactly one active, painted
    as a tab strip. Unlike `Tabs`/`TabBar`, a `Workspace` owns no per-tab
    `content` of its own -- the host paints the active document's body
    wherever it likes (a `Scroll` below this node in a `Column`, a
    panel elsewhere in the tree); `docs` is just the bookkeeping model
    (`WorkspaceDoc(id, label)` entries), not a slot that takes children.

    `active_index` is which document is active (the wire's `active`).
    `Workspace` is purely controlled: it paints no tab as active, and a
    click changes nothing on screen, until the host passes this (the same
    is true of `preview`). Update it from `on_activate`/`on_open`/
    `on_close` so a click and this value never fight. `preview` names the
    single preview document's id (see `quadraui::compose::workspace`'s
    own doc for the preview-tab policy); a document re-opened, selected,
    edited, saved or pinned while it is the preview promotes it, reported
    as `on_promote(id)`.

    `on_open(id, index)` fires when a document is appended and made
    active (`WorkspaceEvent::Opened`); `on_activate(id, index)` when a
    different document becomes active (`Activated`); `on_close(id, index)`
    when a document is removed, reported **before** any `on_activate` its
    closing the active document triggers (`Closed`) -- closing the active
    document activates its right-hand neighbour, or its left-hand one when
    it was last; `on_reorder(id, from_index, to_index)` once a tab drag
    completes (`Reordered`). This node never applies any of these to
    `docs`/`active_index` itself -- the caller still owns both and updates
    them from its own state to keep the next render in sync."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        wired_docs = []
        for spec in docs:
            entry: Dict[str, Any] = {"id": spec.id, "label": spec.label}
            if spec.closable is not None:
                entry["closable"] = spec.closable
            if spec.dirty is not None:
                entry["dirty"] = spec.dirty
            wired_docs.append(entry)
        payload: Dict[str, Any] = {"id": node_id, "docs": wired_docs}
        if active_index is not None:
            payload["active"] = active_index
        if preview is not None:
            payload["preview"] = preview
        if active_accent is not None:
            payload["active_accent"] = active_accent
        return {"workspace": payload}

    callbacks = _callbacks(
        on_open=on_open,
        on_activate=on_activate,
        on_close=on_close,
        on_reorder=on_reorder,
        on_promote=on_promote,
    )
    return _sized(Node("workspace", id, callbacks, {}, build), size, min, max)


def Form(
    fields: Sequence[Renderable],
    *,
    id: Optional[str] = None,
    focused_field: Optional[str] = None,
    scroll_offset: Optional[int] = None,
    has_focus: bool = False,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    spacing: Optional["FormSpacing"] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `Form`: a vertical stack of labeled field rows. `fields`
    is a list of this module's own field-builder `Node`s --
    `ToggleField`/`TextInputField`/`SliderField`/`PasswordField`/
    `TextAreaField`/`SelectField` -- each already carrying its own
    `on_change`/`on_submit`. Every field goes through the same `_walk`
    pass as any other child, so each resolves its own stable id (explicit
    or auto, from its position under `"fields"`) and registers its own
    callbacks under *that* id -- not `Form`'s own id -- exactly matching
    where `FormEvent`'s own `id` points (see
    `quadraui::primitives::form::FormEvent`'s doc: the event's `id` is the
    field's, the wrapping `UiEvent::Form`'s own id is the `Form`'s).

    `focused_field`/`has_focus` follow the controlled/uncontrolled split
    `Form::focused_field`'s own doc describes: leave `focused_field`
    unset (the default) to let the engine own Tab/Shift-Tab/click focus
    movement between fields itself; pass a field's id on every render
    only to pin it from app state. Keyboard editing and dropdown
    navigation inside a field are entirely the form's own -- nothing here
    needs to decode a raw key itself, the same "just works" contract every
    field builder's own doc repeats.

    For a single boolean/slider/select/password/text-area control with no
    surrounding `Form` chrome, use the standalone leaf instead:
    `Checkbox`/`Slider`/`Select`/`Password`/`TextArea`."""

    def build(node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "fields": children["fields"]}
        if focused_field is not None:
            payload["focused_field"] = focused_field
        if scroll_offset is not None:
            payload["scroll_offset"] = scroll_offset
        if has_focus:
            payload["has_focus"] = has_focus
        if label_position is not None:
            payload["label_position"] = label_position
        if label_align is not None:
            payload["label_align"] = label_align
        if label_width is not None:
            payload["label_width"] = label_width
        if control_width is not None:
            payload["control_width"] = control_width
        if min_control_width is not None:
            payload["min_control_width"] = min_control_width
        if spacing is not None:
            payload["spacing"] = spacing
        return {"id": node_id, "form": payload}

    return _sized(Node("form", id, {}, {"fields": list(fields)}, build), size, min, max)


def _form_field(
    kind: Any,
    node_id: str,
    label: Any,
    hint: Any,
    disabled: Optional[bool],
    validation: Any,
    label_position: Any,
    label_align: Any,
    label_width: Optional[float],
    tab_index: Optional[int],
    control_width: Any,
    min_control_width: Optional[float],
    row_align: Any,
) -> Dict[str, Any]:
    """Shared `FormField` assembly for every field builder below
    -- the knobs every `FieldKind` row has regardless of its own `kind`
    payload (already built by the caller)."""
    payload: Dict[str, Any] = {"id": node_id, "label": _as_styled_text(label), "kind": kind}
    if hint is not None:
        payload["hint"] = _as_styled_text(hint)
    for key, value in (
        ("disabled", disabled),
        ("validation", validation),
        ("label_position", label_position),
        ("label_align", label_align),
        ("label_width", label_width),
        ("tab_index", tab_index),
        ("control_width", control_width),
        ("min_control_width", min_control_width),
        ("row_align", row_align),
    ):
        if value is not None:
            payload[key] = value
    return payload


def ToggleField(
    value: bool,
    *,
    id: Optional[str] = None,
    label: Any = "",
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[bool], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::Toggle` row. Space/Enter while
    focused, or a click, flips `value` (handled by the form itself);
    `on_change(new_value)` fires on the resulting
    `FormEvent::ToggleChanged`. `FieldKind::Toggle` has no bare
    standalone-leaf counterpart of its own -- use `Checkbox` outside a
    `Form` for the same boolean shape."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        return _form_field(
            {"Toggle": {"value": value}},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change)
    return Node("form_field_toggle", id, callbacks, {}, build)


def TextInputField(
    value: str,
    *,
    id: Optional[str] = None,
    label: Any = "",
    placeholder: str = "",
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[str], None]] = None,
    on_submit: Optional[Callable[[str], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::TextInput` row: a single-line text
    field, same controlled-`value` contract as every other field here.
    Typing (engine-owned) fires `on_change(new_value)` on every keystroke
    (`FormEvent::TextInputChanged`); `on_submit(value)` fires once, on
    Enter (`FormEvent::TextInputCommitted`). Cursor/selection are entirely
    the form's own -- nothing here needs to track or echo one."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        return _form_field(
            {"TextInput": {"value": value, "placeholder": placeholder}},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change, on_submit=on_submit)
    return Node("form_field_text_input", id, callbacks, {}, build)


def SliderField(
    value: float,
    min: float,
    max: float,
    *,
    id: Optional[str] = None,
    label: Any = "",
    step: Optional[float] = None,
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[float], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::Slider` row, bounded by `min..=max`
    with increment `step`. A click or drag on the track, the arrow keys
    (by `step`) and Home/End (to the bounds) move it while it is focused;
    `on_change(new_value)` fires on every resulting
    `FormEvent::SliderChanged`."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        kind: Dict[str, Any] = {"value": value, "min": min, "max": max}
        if step is not None:
            kind["step"] = step
        return _form_field(
            {"Slider": kind},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change)
    return Node("form_field_slider", id, callbacks, {}, build)


def PasswordField(
    value: str,
    *,
    id: Optional[str] = None,
    label: Any = "",
    placeholder: str = "",
    mask_char: Optional[str] = None,
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[str], None]] = None,
    on_submit: Optional[Callable[[str], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::PasswordInput` row: masked on screen
    (`mask_char`, default `'•'` server-side), plaintext in `value`
    and in every callback -- only rendering is masked. Same `on_change`/
    `on_submit` contract as `TextInputField`."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        kind: Dict[str, Any] = {"value": value, "placeholder": placeholder}
        if mask_char is not None:
            kind["mask_char"] = mask_char
        return _form_field(
            {"PasswordInput": kind},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change, on_submit=on_submit)
    return Node("form_field_password", id, callbacks, {}, build)


def TextAreaField(
    value: str,
    *,
    id: Optional[str] = None,
    label: Any = "",
    placeholder: str = "",
    visible_rows: Optional[int] = None,
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[str], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::TextArea` row: multi-line, `value`
    may embed `'\\n'`. `on_change(new_value)` fires on every keystroke
    that modifies it (`FormEvent::TextInputChanged`, the same variant
    `TextInputField` uses). Enter inserts a newline here rather than
    committing -- there is no `on_submit`; a caller wanting an explicit
    "done editing" action pairs this with its own `Button`/key binding."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        kind: Dict[str, Any] = {"value": value, "placeholder": placeholder}
        if visible_rows is not None:
            kind["visible_rows"] = visible_rows
        return _form_field(
            {"TextArea": kind},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change)
    return Node("form_field_text_area", id, callbacks, {}, build)


def SelectField(
    options: Sequence[Any],
    selected_idx: int = 0,
    *,
    id: Optional[str] = None,
    label: Any = "",
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[int], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::Dropdown` row (a single choice from a
    fixed `options` list -- each a plain string or an already-built
    `StyledText`). While focused, backends show the full option list open
    below the row; Up/Down move the selection and commit it immediately
    (engine-owned) -- there's no separate open/confirm step.
    `on_change(new_selected_idx)` fires on every move
    (`FormEvent::DropdownChanged`)."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        kind = {
            "options": [_as_styled_text(option) for option in options],
            "selected_idx": selected_idx,
        }
        return _form_field(
            {"Dropdown": kind},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change)
    return Node("form_field_select", id, callbacks, {}, build)


def _radio_option_wire(option: Any, field_id: str, index: int) -> Dict[str, Any]:
    """One `RadioField` option -> a wire `RadioOption`: a plain string
    auto-ids from its position under the field (`{field_id}:option:{i}`);
    an already-built dict (with its own `id`/`disabled`) passes through
    unchanged."""
    if isinstance(option, dict):
        return option
    return {"id": f"{field_id}:option:{index}", "label": option}


def RadioField(
    options: Sequence[Any],
    selected: Optional[int] = None,
    *,
    id: Optional[str] = None,
    label: Any = "",
    inline: bool = False,
    focused: Optional[bool] = None,
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[int], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::RadioGroup` row: a fixed set of
    mutually exclusive `options` (each a plain string label, or an
    already-built `RadioOption` dict for an explicit `id`/`disabled`),
    one radio button per option. `inline` lays them out on one row
    (`( ) SQLite  (•) Postgres  ( ) MySQL`) instead of stacked one per
    row. Up/Down/Left/Right move the cursor and select immediately
    (engine-owned, wrapping, skipping disabled options);
    `on_change(new_selected_idx)` fires on every resulting
    `FormEvent::RadioChanged`."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        kind: Dict[str, Any] = {
            "id": node_id,
            "options": [_radio_option_wire(option, node_id, i) for i, option in enumerate(options)],
            "selected": selected,
        }
        if inline:
            kind["inline"] = inline
        if focused is not None:
            kind["focused"] = focused
        return _form_field(
            {"RadioGroup": kind},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change)
    return Node("form_field_radio", id, callbacks, {}, build)


def NumberField(
    value: float,
    min: float,
    max: float,
    *,
    id: Optional[str] = None,
    label: Any = "",
    step: Optional[float] = None,
    precision: Optional[int] = None,
    draft: Optional[str] = None,
    focused: Optional[bool] = None,
    hint: Any = None,
    disabled: Optional[bool] = None,
    validation: Optional["ValidationState"] = None,
    label_position: Optional["LabelPosition"] = None,
    label_align: Optional["LabelAlign"] = None,
    label_width: Optional[float] = None,
    tab_index: Optional[int] = None,
    control_width: Optional["ControlWidth"] = None,
    min_control_width: Optional[float] = None,
    row_align: Optional["RowAlign"] = None,
    on_change: Optional[Callable[[float], None]] = None,
) -> Node:
    """A `Form`-embedded `FieldKind::NumberInput` row: a value bounded by
    `min..=max`, with stepper buttons. The stepper buttons, Up/Down and
    the mouse wheel step by `step` (engine-owned) and fire
    `on_change(new_value)` on every resulting `FormEvent::NumberChanged`.
    Typing a digit starts an in-progress draft instead, committed on
    Enter (`FormEvent::NumberCommitted`) or discarded on Escape
    (`FormEvent::NumberCancelled`) -- this builder only wires the direct
    `on_change` path; read a `NumberDraftChanged`/`NumberCommitted`/
    `NumberCancelled` off `App`'s own raw `on_event` `{"Form": [id,
    activation]}` shape for the typed-entry round trip."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        kind: Dict[str, Any] = {"id": node_id, "value": value, "min": min, "max": max}
        if step is not None:
            kind["step"] = step
        if precision is not None:
            kind["precision"] = precision
        if draft is not None:
            kind["draft"] = draft
        if focused is not None:
            kind["focused"] = focused
        return _form_field(
            {"NumberInput": kind},
            node_id,
            label,
            hint,
            disabled,
            validation,
            label_position,
            label_align,
            label_width,
            tab_index,
            control_width,
            min_control_width,
            row_align,
        )

    callbacks = _callbacks(on_change=on_change)
    return Node("form_field_number", id, callbacks, {}, build)


# --- leaves -------------------------------------------------------------


def Tree(
    rows: list["TreeRowDescriptor"],
    *,
    id: Optional[str] = None,
    selection_mode: str = "Single",
    selected_path: Optional[list[int]] = None,
    has_focus: bool = False,
    style: Optional["TreeStyle"] = None,
    on_click: Optional[Callable[[list[int], str], None]] = None,
    on_toggle_expand: Optional[Callable[[list[int]], None]] = None,
    on_activate: Optional[Callable[[list[int]], None]] = None,
    on_select: Optional[Callable[[list[int]], None]] = None,
    on_selection: Optional[Callable[[list[list[int]]], None]] = None,
    on_context_menu: Optional[Callable[[list[int], Dict[str, float]], None]] = None,
    on_row_action: Optional[Callable[[list[int], str], None]] = None,
    row_actions: Optional[Sequence["TreeRowActions"]] = None,
    scroll_offset: Optional[int] = None,
    scroll_px: Optional[float] = None,
    window: Optional["ItemsWindow"] = None,
    on_scroll: Optional[Callable[[int], None]] = None,
    on_rows_requested: Optional[Callable[[int, int], None]] = None,
    draggable: Optional[bool] = None,
    drop_target: Optional["DropTarget"] = None,
    drag_payload_kind: Optional[str] = None,
    on_drag_start: Optional[Callable[[list[int]], None]] = None,
    on_drag_over: Optional[Callable[[Optional[int], Dict[str, bool]], None]] = None,
    on_drop: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    on_drag_out: Optional[Callable[[list[int]], Sequence[Any]]] = None,
    on_drag_started: Optional[Callable[[list[int]], None]] = None,
    on_dropped: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `TreeRowDescriptor` list. `on_click(path, button)` fires on
    `RowClicked` (a row body press with any button but the right one;
    `button` is `"Left"`, `"Middle"`, `"X1"`, ... as for `List` and
    `Table`); `on_toggle_expand` on `RowToggleExpand`
    (the chevron); `on_activate` on `RowDoubleClicked`; `on_select` on
    `SelectionChanged`; `on_selection(paths)` on `SelectionSet` (with
    `selection_mode="Multi"`, a Ctrl/Cmd or Shift click);
    `on_context_menu(path, position)` on `ContextMenuRequested` (a
    right-click); `on_row_action(path, action_id)` on `RowAction` (a
    click on one of that row's `row_actions` buttons -- the row itself is
    not activated, selected, or expanded/collapsed).

    `row_actions` is a list of `{"path": ..., "actions": [...]}` entries:
    each `RowAction` paints at its row's right edge, before the badge. A
    tree with any sends the `row_action_tree` wire kind; one without
    sends a plain `tree`.

    `scroll_offset` is the first visible row, uncontrolled unless pinned:
    a wheel notch, a scrollbar gesture or a selection move into view
    advances it on its own and reports the new value through
    `on_scroll(scroll_offset)` (`ScrollChanged`, falling through to
    `on_event` when `on_scroll` is unset). Pass a value on every render
    only to drive it from app state; once sent it latches as controlled
    for this widget id, so a remount keeps its place by passing the last
    value `on_scroll` reported. `scroll_px` is a finer-than-a-row
    position in the surface's native units (pixels on GUI backends, rows
    on TUI) and wins over `scroll_offset` when set.

    With `window={"start": ..., "total": ...}`, `rows` is the loaded slice
    `start..` of `total` visible rows (one entry per row shown, not per
    tree path) and the tree asks for more through
    `on_rows_requested(start, count)` (`RowsRequested`) once that slice no
    longer covers the scroll position -- the same protocol `Table`'s own
    `window` follows.

    `draggable=True`/`drop_target=True` (or `"rows"`/`"widget"`) and
    `on_drag_start`/`on_drag_over`/`on_drop` (`on_drag_started`/`on_dropped`
    still work as aliases) are the same generic drag-gesture surface
    `Table`'s own doc describes -- see there for the full contract.
    `indices` there is the tree's own flat visible-row ordinal, the same
    one `on_select`/`on_click` report as `path[-1]`'s sibling index at the
    root, not a full `path`."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "rows": rows,
            "selection_mode": selection_mode,
            "selected_path": selected_path,
            "has_focus": has_focus,
            "style": style if style is not None else _DEFAULT_TREE_STYLE,
        }
        if scroll_offset is not None:
            payload["scroll_offset"] = scroll_offset
        if scroll_px is not None:
            payload["scroll_px"] = scroll_px
        if window is not None:
            payload["items_window"] = window
        wire: Dict[str, Any]
        if row_actions:
            wire = {"id": node_id, "row_action_tree": {"tree": payload, "row_actions": list(row_actions)}}
        else:
            wire = {"id": node_id, "tree": payload}
        _drag_role_wire(wire, draggable, drop_target, drag_payload_kind)
        return wire

    callbacks = _callbacks(
        on_click=on_click,
        on_toggle_expand=on_toggle_expand,
        on_activate=on_activate,
        on_select=on_select,
        on_selection=on_selection,
        on_context_menu=on_context_menu,
        on_row_action=on_row_action,
        on_scroll=on_scroll,
        on_rows_requested=on_rows_requested,
        **_drag_event_callbacks(
            on_drag_start, on_drag_over, on_drop, on_drag_started, on_dropped, on_drag_out=on_drag_out
        ),
    )
    return _sized(Node("tree", id, callbacks, {}, build), size, min, max)


SortSpec = Union[_Tuple[int, Union[bool, str]], _List[Any], None]


def _sort_wire(sort: SortSpec) -> Optional[list[Any]]:
    """`(col, ascending)` or `(col, "Ascending"/"Descending")` -> the wire
    `[col, SortDirection]` pair `DataTable.sort` holds."""
    if sort is None:
        return None
    col, direction = sort
    if isinstance(direction, bool):
        direction = "Ascending" if direction else "Descending"
    if direction not in ("Ascending", "Descending"):
        raise ValueError(f'sort direction must be a bool, "Ascending" or "Descending", not {direction!r}')
    return [int(col), direction]


def _next_sort_ascending(sort: Optional[list[Any]], col: int) -> bool:
    """The direction a click on header `col` asks for: a click on the
    column already sorted ascending flips it to descending; any other click
    sorts ascending."""
    return not (sort is not None and sort[0] == col and sort[1] == "Ascending")


def _header_click_with_sort(
    on_header_click: Optional[Callable[[int], None]],
    on_sort: Optional[Callable[[int, bool], None]],
    sort: Optional[list[Any]],
) -> Optional[Callable[[int], None]]:
    """The one `HeaderClicked` callback a `Table` registers: `on_header_click`
    then `on_sort(col, ascending)`, whichever of the two were given."""
    if on_sort is None:
        return on_header_click

    def header_click(col: int) -> None:
        if on_header_click is not None:
            on_header_click(col)
        on_sort(col, _next_sort_ascending(sort, col))

    return header_click


def _data_table_payload(
    widget_id: str,
    columns: list["ColumnDescriptor"],
    rows: list["DataRowDescriptor"],
    *,
    selected: Optional[int],
    selection_mode: str,
    has_focus: bool,
    selected_indices: Optional[list[int]],
    sort_wire: Optional[list[Any]],
    striped: Optional[bool],
    bordered: Optional[bool],
    row_height: Optional[float],
    cell_padding_x: Optional[float],
    column_overrides: Optional[list[Optional[float]]],
    footer: Optional["DataRowDescriptor"],
    window: Optional["ItemsWindow"],
    scroll_offset: Optional[int],
    scroll_px: Optional[float],
    min_total_width: Optional[float],
    h_scroll: Optional[float],
) -> Dict[str, Any]:
    """The `DataTable` wire dict `Table()`'s own `build` embeds under
    `"data_table"`, and `TableBody()` embeds under `SectionBody::Table`'s
    `"Table"` tag for a `MultiSectionView` section -- the two places a
    `DataTable` descriptor is built from this module's typed keywords,
    sharing one field list rather than two copies of it."""
    table: Dict[str, Any] = {
        "id": widget_id,
        "columns": columns,
        "rows": rows,
        "selection_mode": selection_mode,
        "has_focus": has_focus,
    }
    if selected is not None:
        table["selected_idx"] = selected
    if selected_indices is not None:
        table["selected_indices"] = selected_indices
    if sort_wire is not None:
        table["sort"] = sort_wire
    if striped is not None:
        table["striped"] = striped
    if bordered is not None:
        table["bordered"] = bordered
    if row_height is not None:
        table["row_height"] = row_height
    if cell_padding_x is not None:
        table["cell_padding_x"] = cell_padding_x
    if column_overrides is not None:
        table["column_overrides"] = column_overrides
    if footer is not None:
        table["footer"] = footer
    if window is not None:
        table["items_window"] = window
    if scroll_offset is not None:
        table["scroll_offset"] = scroll_offset
    if scroll_px is not None:
        table["scroll_px"] = scroll_px
    if min_total_width is not None:
        table["min_total_width"] = min_total_width
    if h_scroll is not None:
        table["h_scroll"] = h_scroll
    return table


def Table(
    columns: list["ColumnDescriptor"],
    rows: list["DataRowDescriptor"],
    *,
    id: Optional[str] = None,
    selected: Optional[int] = None,
    sort: SortSpec = None,
    has_focus: bool = False,
    striped: Optional[bool] = None,
    bordered: Optional[bool] = None,
    row_height: Optional[float] = None,
    cell_padding_x: Optional[float] = None,
    column_overrides: Optional[list[Optional[float]]] = None,
    footer: Optional["DataRowDescriptor"] = None,
    window: Optional["ItemsWindow"] = None,
    scroll_offset: Optional[int] = None,
    scroll_px: Optional[float] = None,
    min_total_width: Optional[float] = None,
    h_scroll: Optional[float] = None,
    selection_mode: str = "Single",
    selected_indices: Optional[list[int]] = None,
    on_activate: Optional[Callable[..., None]] = None,
    on_select: Optional[Callable[[int], None]] = None,
    on_header_click: Optional[Callable[[int], None]] = None,
    on_sort: Optional[Callable[[int, bool], None]] = None,
    on_scroll: Optional[Callable[[int], None]] = None,
    on_column_resized: Optional[Callable[[int, list[Optional[float]]], None]] = None,
    on_rows_requested: Optional[Callable[[int, int], None]] = None,
    on_selection: Optional[Callable[[list[int]], None]] = None,
    on_context_menu: Optional[Callable[..., None]] = None,
    on_header_context_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    on_click: Optional[Callable[..., None]] = None,
    on_column_focus: Optional[Callable[[int], None]] = None,
    draggable: Optional[bool] = None,
    drop_target: Optional["DropTarget"] = None,
    drag_payload_kind: Optional[str] = None,
    on_drag_start: Optional[Callable[[list[int]], None]] = None,
    on_drag_over: Optional[Callable[[Optional[int], Dict[str, bool]], None]] = None,
    on_drop: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    on_drag_out: Optional[Callable[[list[int]], Sequence[Any]]] = None,
    on_drag_started: Optional[Callable[[list[int]], None]] = None,
    on_dropped: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `DataTable`. `on_activate` fires on either
    `RowDoubleClicked` or `RowActivated` (a mouse double-click and an
    Enter-to-activate both mean "open this row"); `on_select` on
    `RowSelected`; `on_header_click` on `HeaderClicked`.

    `selected` is the cursor row (`selected_idx`); `sort` is the sorted
    column as `(col, ascending)` (or `(col, "Ascending"/"Descending")`) and
    paints the header's direction marker. `on_sort(col, ascending)` fires on
    a header click with the direction that click asks for: descending when
    `col` is already sorted ascending, ascending otherwise -- re-sort the rows
    and pass the new `sort` back. `striped` tints every other row,
    `bordered` reserves a frame margin, `row_height` sets the row (and
    header) pitch in pixels on a pixel backend (no effect on a terminal),
    `cell_padding_x` the horizontal padding inside every cell (pixels, or
    whole cells on a terminal; keep it small there), `column_overrides` holds per-column
    widths (usually the complete list `on_column_resized(col, overrides)`
    reported on a divider drag -- `col` is the dragged column and
    `overrides` is the whole `column_overrides`-shaped result, including
    the column it traded space with, so pass it straight back rather than
    writing just `overrides[col]`), and `footer` is a pinned summary row.

    `window` (an `ItemsWindow`, `{"start": ..., "total": ...}`) says `rows`
    is the loaded slice `start..` of `total` real rows; the table asks for
    more through `on_rows_requested(start, count)` (`RowsRequested`) and the
    app re-renders with that slice and `window={"start": start, ...}`.

    `scroll_offset` is the first visible row, uncontrolled unless pinned:
    a wheel notch, a scrollbar gesture or a selection move into view
    advances it on its own and reports the new value through
    `on_scroll(scroll_offset)` (`ScrollChanged`, falling through to `on_event` when
    `on_scroll` is unset). Pass a value on every render only to drive it
    from app state; once sent it latches as controlled for this widget id,
    so a remount keeps its place by passing the last value `on_scroll`
    reported. `scroll_px` is a finer-than-a-row position in the
    surface's native units (pixels on GUI backends, rows on TUI) and wins
    over `scroll_offset` when set.

    `min_total_width` pins the columns to that total width even when the
    viewport is narrower, so a wide table scrolls sideways instead of
    crushing a `Flex` column to its minimum; `h_scroll` is the horizontal
    scroll position into that wider content (pixels on GUI backends, cells
    on TUI).

    With `selection_mode="Multi"`, Ctrl/Cmd and Shift clicks, Shift+Up/Down,
    Ctrl/Cmd+A and Ctrl+Space/Insert grow a multi-selection and fire
    `on_selection(indices)` (`SelectionSet`); pass the set back as
    `selected_indices` to paint it. `on_context_menu(idx, position, col)` fires
    on a right-click (`ContextMenuRequested`), and `on_click(idx, button, col)`
    on a middle or back/forward press (`RowClicked`) -- `col` is the column
    under the pointer, accepted only by a callback whose own signature
    takes it (an `on_context_menu(idx, position)`/`on_click(idx, button)`
    written before `col` existed keeps working unchanged).
    `on_header_context_menu(col, position)` fires on a right-click on the
    header strip itself, rather than a row (`HeaderContextMenuRequested`).

    `on_column_focus(col)` fires on `ColumnFocused`: Left/Right moving the
    keyboard's column cursor, or a press landing on a different column
    than it was last on. `on_activate`'s own trailing `col` (also accepted
    only by a callback that declares it) is this same last-focused
    column, not a field of `RowDoubleClicked`/`RowActivated` themselves.

    `draggable=True` arms this table as a drag source, `drop_target=True`
    (or `"rows"`/`"widget"`, naming the address scheme explicitly -- a bare
    `True` means `"widget"`) as a drop target -- a generic gesture
    (`DragGestureWireEvent`) independent of the row-level click/selection
    semantics above, which still fire for the same press. `drag_payload_kind`
    is an arbitrary string tag read back off the drag this table starts,
    for a host juggling more than one kind of draggable content.

    `on_drag_start(indices)` fires once a drag starts (`DragStarted`), with
    the dragged row's own index, or the table's full current multi-selection
    when that row is already part of it. `on_drag_over(target_idx, modifiers)`
    fires each time the pointer enters this table while a drag from
    anywhere is armed (`DragOver`), and `on_drop(source_id, indices,
    target_idx, modifiers)` once, on release over it (`Dropped`) --
    `source_id` is the dragged leaf's own id, `indices` its dragged
    row(s), and `target_idx` is the row under the pointer within this
    table when `drop_target="rows"`, else `None`. `modifiers` is a
    `{"shift", "ctrl", "alt", "cmd"}` dict frozen from the drag's own
    arming press. `on_drag_started`/`on_dropped` are this layer's older
    spelling of `on_drag_start`/`on_drop`, kept working as aliases.

    `on_drag_out(indices) -> list[path]` fires when a drag from this table
    leaves the window, with the same `indices` `on_drag_start` got. The
    `str`/`os.PathLike` paths it returns are handed to the OS as a file
    drag (Finder, Explorer, another app) through `begin_drag_out`, and the
    in-window drag ends as cancelled. Return an empty list to keep the
    drag in-window. It is asked once each time the pointer leaves, and
    must answer synchronously (no `async def`). Backends with no OS drag
    session (TUI) keep the drag in-window."""

    sort_wire = _sort_wire(sort)

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        table = _data_table_payload(
            node_id,
            columns,
            rows,
            selected=selected,
            selection_mode=selection_mode,
            has_focus=has_focus,
            selected_indices=selected_indices,
            sort_wire=sort_wire,
            striped=striped,
            bordered=bordered,
            row_height=row_height,
            cell_padding_x=cell_padding_x,
            column_overrides=column_overrides,
            footer=footer,
            window=window,
            scroll_offset=scroll_offset,
            scroll_px=scroll_px,
            min_total_width=min_total_width,
            h_scroll=h_scroll,
        )
        wire: Dict[str, Any] = {"id": node_id, "data_table": table}
        _drag_role_wire(wire, draggable, drop_target, drag_payload_kind)
        return wire

    callbacks = _callbacks(
        on_activate=on_activate,
        on_select=on_select,
        on_header_click=_header_click_with_sort(on_header_click, on_sort, sort_wire),
        on_column_resized=on_column_resized,
        on_rows_requested=on_rows_requested,
        on_selection=on_selection,
        on_context_menu=on_context_menu,
        on_header_context_menu=on_header_context_menu,
        on_click=on_click,
        on_scroll=on_scroll,
        on_column_focus=on_column_focus,
        **_drag_event_callbacks(
            on_drag_start, on_drag_over, on_drop, on_drag_started, on_dropped, on_drag_out=on_drag_out
        ),
    )
    return _sized(Node("data_table", id, callbacks, {}, build), size, min, max)


class _MsvBody:
    """A `MultiSectionView` section body built by one of this module's
    body helpers (`TableBody`, ...): the already-tagged `SectionBody`
    wire value (e.g. `{"Table": {...}}`), plus the body widget's own id
    and `on_*` callbacks, if it has any of its own. `MultiSectionView`
    collects `id`/`callbacks` into its own `extra_callbacks` (keyed by
    this body's id, not the view's), so a click or selection inside the
    body dispatches to this helper's own keyword exactly like it would
    for a standalone `Table()`/`Tree()`/... node -- `App._dispatch`
    recurses into the body's own `UiEvent` through
    `MultiSectionViewEvent::Body` before falling back to the view's own
    `on_body_event`. A plain dict (already in `SectionBody` wire shape,
    e.g. `{"Text": [...]}`) works too, for a body kind with no helper of
    its own yet; it just carries no callbacks."""

    def __init__(self, wire: Dict[str, Any], *, id: Optional[str] = None, callbacks: Optional[Dict[str, Any]] = None) -> None:
        self.wire = wire
        self.id = id
        self.callbacks = callbacks or {}


def TableBody(
    columns: list["ColumnDescriptor"],
    rows: list["DataRowDescriptor"],
    *,
    id: str,
    selected: Optional[int] = None,
    sort: SortSpec = None,
    has_focus: bool = False,
    striped: Optional[bool] = None,
    bordered: Optional[bool] = None,
    row_height: Optional[float] = None,
    cell_padding_x: Optional[float] = None,
    column_overrides: Optional[list[Optional[float]]] = None,
    footer: Optional["DataRowDescriptor"] = None,
    window: Optional["ItemsWindow"] = None,
    scroll_offset: Optional[int] = None,
    scroll_px: Optional[float] = None,
    min_total_width: Optional[float] = None,
    h_scroll: Optional[float] = None,
    selection_mode: str = "Single",
    selected_indices: Optional[list[int]] = None,
    on_activate: Optional[Callable[..., None]] = None,
    on_select: Optional[Callable[[int], None]] = None,
    on_header_click: Optional[Callable[[int], None]] = None,
    on_sort: Optional[Callable[[int, bool], None]] = None,
    on_scroll: Optional[Callable[[int], None]] = None,
    on_column_resized: Optional[Callable[[int, list[Optional[float]]], None]] = None,
    on_rows_requested: Optional[Callable[[int, int], None]] = None,
    on_selection: Optional[Callable[[list[int]], None]] = None,
    on_context_menu: Optional[Callable[..., None]] = None,
    on_header_context_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    on_click: Optional[Callable[..., None]] = None,
    on_column_focus: Optional[Callable[[int], None]] = None,
) -> _MsvBody:
    """A `DataTable` section body for a `MultiSectionView`'s
    `MsvSection(body=...)` -- the wire-level `SectionBody::Table` a
    section's `body` key carries, sized and scrolled by the view itself
    (collapse, the shared per-section scrollbar gutter) rather than this
    table's own chrome. Every keyword here is the same one `Table()`
    documents; `id` is required (there is no tree position to derive an
    auto-id from, since a section's body is not its own `Node` in the
    tree) and every `on_*` callback here fires exactly as it would for a
    standalone `Table()`, routed by `MultiSectionView`'s own
    `extra_callbacks`."""
    table = _data_table_payload(
        id,
        columns,
        rows,
        selected=selected,
        selection_mode=selection_mode,
        has_focus=has_focus,
        selected_indices=selected_indices,
        sort_wire=_sort_wire(sort),
        striped=striped,
        bordered=bordered,
        row_height=row_height,
        cell_padding_x=cell_padding_x,
        column_overrides=column_overrides,
        footer=footer,
        window=window,
        scroll_offset=scroll_offset,
        scroll_px=scroll_px,
        min_total_width=min_total_width,
        h_scroll=h_scroll,
    )
    callbacks = _callbacks(
        on_activate=on_activate,
        on_select=on_select,
        on_header_click=_header_click_with_sort(on_header_click, on_sort, _sort_wire(sort)),
        on_column_resized=on_column_resized,
        on_rows_requested=on_rows_requested,
        on_selection=on_selection,
        on_context_menu=on_context_menu,
        on_header_context_menu=on_header_context_menu,
        on_click=on_click,
        on_scroll=on_scroll,
        on_column_focus=on_column_focus,
    )
    return _MsvBody({"Table": table}, id=id, callbacks=callbacks)


class MsvSection:
    """One `MultiSectionView` section: a header (`title`, optionally
    `icon`/`badge`/right-aligned `actions`) over a `body` -- a `_MsvBody`
    from a body helper (`TableBody`, ...) or an already-tagged
    `SectionBody` dict for a kind with no helper of its own yet
    (`{"Tree": {...}}`, `{"Text": [...]}`, `{"Empty": {...}}`, ...).

    `aux` is a raw, already-tagged `SectionAux` dict (`{"Input": {...}}`/
    `{"Toolbar": [...]}`/`{"Search": {...}}`/`{"Custom": "widget:id"}`)
    rendered between the header and the body. `size` takes the same
    `SizeSpec` a `Column`/`Row` child does (an `int` of portable pixels,
    `"30%"`, `"2fr"`, `"content"`, or a raw wire `SectionSize`); unlike a
    stack child, a section's `size` has no `None`-means-equal-share
    default distinct from its own `EqualShare` -- both spell the same
    thing. `min_size`/`max_size` clamp the resolved size, in the same
    units as an `int` `size`. `collapsed` is read back from
    `MultiSectionView`'s own `on_collapse`; pass the latest value on
    every render to keep it controlled."""

    def __init__(
        self,
        id: str,
        title: Union[str, "StyledText"],
        body: Union[_MsvBody, Dict[str, Any]],
        *,
        icon: Optional["Icon"] = None,
        badge: Optional[Union[str, "StyledText"]] = None,
        actions: Optional[list["HeaderActionDescriptor"]] = None,
        show_chevron: bool = True,
        aux: Optional[Dict[str, Any]] = None,
        size: "SizeSpec" = None,
        collapsed: bool = False,
        min_size: Optional[int] = None,
        max_size: Optional[int] = None,
    ) -> None:
        self.id = id
        self.title = title
        self.body = body
        self.icon = icon
        self.badge = badge
        self.actions = actions
        self.show_chevron = show_chevron
        self.aux = aux
        self.size = size
        self.collapsed = collapsed
        self.min_size = min_size
        self.max_size = max_size


def MultiSectionView(
    sections: Sequence[MsvSection],
    *,
    id: Optional[str] = None,
    active_section: Optional[int] = None,
    axis: str = "Vertical",
    allow_resize: bool = False,
    allow_collapse: bool = True,
    scroll_mode: str = "PerSection",
    has_focus: bool = False,
    panel_scroll: Optional[float] = None,
    on_header_activate: Optional[Callable[[int, Any], None]] = None,
    on_collapse: Optional[Callable[[int, bool], None]] = None,
    on_resize: Optional[Callable[[int, int, int, int], None]] = None,
    on_scroll: Optional[Callable[[Optional[int], float], None]] = None,
    on_aux_activate: Optional[Callable[[int, Any], None]] = None,
    on_aux_change: Optional[Callable[[int, str, int], None]] = None,
    on_aux_submit: Optional[Callable[[int, str], None]] = None,
    on_body_event: Optional[Callable[[int, Any], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `MultiSectionView`: stacked, individually collapsible sections,
    each its own scrollable body -- VSCode-style Explorer/Source-Control
    sidebars, or a SQL client's stacked query results, one `TableBody`
    per result set. Collapse, each section's own scroll and the panel
    scroll (`scroll_mode="WholePanel"`) are descriptor fields this node
    keeps controlled the same way `Tabs`' `active_index` is: pass the
    latest value from the matching `on_*` callback on every render.

    `axis` is `"Vertical"` or `"Horizontal"`; `scroll_mode` is
    `"PerSection"` (each section owns a scrollbar, sized by its own
    `MsvSection.size`) or `"WholePanel"` (one scrollbar for the whole
    stack, every section at its natural content height). `allow_resize`
    makes the dividers between sections user-draggable;
    `allow_collapse` (default `True`) lets a header click or Space toggle
    `collapsed`.

    `on_header_activate(section, hit)`/`on_aux_activate(section, hit)`
    fire with the raw `HeaderHit`/`AuxHit` wire value (`"Chevron"`,
    `"TitleArea"`, or `{"Action": "action:id"}`) for a click or
    keyboard activation this layer leaves for the app to interpret;
    `on_collapse(section, collapsed)` fires right alongside a title/
    chevron activation that one already toggled, with the state to write
    back as that section's own `MsvSection.collapsed`. `on_resize(above,
    above_size, below, below_size)` fires on a divider drag
    (`allow_resize=True`), with both sides' new `Fixed` sizes.
    `on_scroll(section, offset)` fires for a scrollbar gesture --
    `section` is `None` for a `WholePanel` scroll, else that section's
    index; write `offset` back as `panel_scroll` or that section's own
    scroll field. `on_aux_change(section, text, caret)`/`on_aux_submit(
    section, text)` fire for an `Input`/`Search` aux's own edits and
    Enter.

    A body widget's own event (a `TableBody`'s `on_select`, say) reaches
    that same keyword with no change -- `MultiSectionViewEvent::Body`
    routes to it before this node's own dispatch ever sees it.
    `on_body_event(section, event)` is the fallback for a body with no
    helper-registered callbacks of its own (a raw `SectionBody` dict, or
    a body event shape this layer hasn't special-cased): the body's full
    `UiEvent` wire value, unclaimed by its own id's callbacks."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        wired_sections = []
        for section in sections:
            header: Dict[str, Any] = {"title": _as_styled_text(section.title)}
            if section.icon is not None:
                header["icon"] = section.icon
            if section.badge is not None:
                header["badge"] = _as_styled_text(section.badge)
            if section.actions is not None:
                header["actions"] = section.actions
            if not section.show_chevron:
                header["show_chevron"] = False
            entry: Dict[str, Any] = {
                "id": section.id,
                "header": header,
                "body": section.body.wire if isinstance(section.body, _MsvBody) else section.body,
                "size": _size_wire(section.size) if section.size is not None else "EqualShare",
            }
            if section.aux is not None:
                entry["aux"] = section.aux
            if section.collapsed:
                entry["collapsed"] = True
            if section.min_size is not None:
                entry["min_size"] = section.min_size
            if section.max_size is not None:
                entry["max_size"] = section.max_size
            wired_sections.append(entry)
        payload: Dict[str, Any] = {
            "id": node_id,
            "sections": wired_sections,
            "axis": axis,
            "scroll_mode": scroll_mode,
            "has_focus": has_focus,
        }
        if active_section is not None:
            payload["active_section"] = active_section
        if allow_resize:
            payload["allow_resize"] = True
        if not allow_collapse:
            payload["allow_collapse"] = False
        if panel_scroll is not None:
            payload["panel_scroll"] = panel_scroll
        return {"id": node_id, "multi_section_view": payload}

    def extra_callbacks(_node_id: str) -> Dict[str, Dict[str, Callable[..., None]]]:
        return {
            section.body.id: section.body.callbacks
            for section in sections
            if isinstance(section.body, _MsvBody) and section.body.id is not None and section.body.callbacks
        }

    callbacks = _callbacks(
        on_header_activate=on_header_activate,
        on_collapse=on_collapse,
        on_resize=on_resize,
        on_scroll=on_scroll,
        on_aux_activate=on_aux_activate,
        on_aux_change=on_aux_change,
        on_aux_submit=on_aux_submit,
        on_body_event=on_body_event,
    )
    node = Node("multi_section_view", id, callbacks, {}, build, extra_callbacks=extra_callbacks)
    return _sized(node, size, min, max)


def TreeTable(
    columns: list["ColumnDescriptor"],
    nodes: list["TreeTableControllerNodeDescriptor"],
    *,
    id: Optional[str] = None,
    selected_id: Optional[str] = None,
    selected_ids: Optional[list[str]] = None,
    selection_mode: str = "Single",
    expanded: Optional[list[str]] = None,
    folders_first: Optional[bool] = None,
    vim_keys: Optional[bool] = None,
    sort: SortSpec = None,
    has_focus: bool = False,
    bordered: Optional[bool] = None,
    show_scrollbar: Optional[bool] = None,
    sort_override: Optional[bool] = None,
    striped: Optional[bool] = None,
    window: Optional["ItemsWindow"] = None,
    scroll_offset: Optional[int] = None,
    min_total_width: Optional[float] = None,
    h_scroll: Optional[float] = None,
    cell_padding_x: Optional[float] = None,
    on_toggle_expand: Optional[Callable[[str, bool], None]] = None,
    on_children_requested: Optional[Callable[[str], None]] = None,
    on_select: Optional[Callable[[str], None]] = None,
    on_activate: Optional[Callable[[str], None]] = None,
    on_header_click: Optional[Callable[[int], None]] = None,
    on_selection: Optional[Callable[[list[str]], None]] = None,
    on_context_menu: Optional[Callable[[str, Dict[str, float]], None]] = None,
    on_header_context_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    on_column_resized: Optional[Callable[[int, list[Optional[float]]], None]] = None,
    on_rows_requested: Optional[Callable[[int, int], None]] = None,
    on_children_window_requested: Optional[Callable[[str, int, int], None]] = None,
    on_scroll: Optional[Callable[[int], None]] = None,
    draggable: Optional[bool] = None,
    drop_target: Optional["DropTarget"] = None,
    drag_payload_kind: Optional[str] = None,
    on_drag_start: Optional[Callable[[list[int]], None]] = None,
    on_drag_over: Optional[Callable[[Optional[int], Dict[str, bool]], None]] = None,
    on_drop: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    on_drag_out: Optional[Callable[[list[int]], Sequence[Any]]] = None,
    on_drag_started: Optional[Callable[[list[int]], None]] = None,
    on_dropped: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `TreeTableControllerDescriptor` -- a hierarchical outline list
    (Finder's list view, a lazily-scanned directory tree) over the
    `TreeTableController` contract widget. Rows are named by each node's
    own app-chosen `id` (a file path works well as one) rather than by
    position, so a sort or a lazily-loaded branch never invalidates an id
    a caller is still holding on to; a node's own expand, selection, scroll
    and sort state lives in the widget itself, keyed by that id, and
    survives a re-render that resends the same ids unchanged.

    `on_toggle_expand(id, expand)` fires on `ToggleExpand` (the chevron,
    or Left/Right/Space on the selected branch) once that node's children
    are already loaded. `on_children_requested(id)` fires once, the first
    time a `has_children` node with no `children` of its own is expanded
    -- answer it by re-rendering with that node's `children` filled in
    (that's also what a node named by `expanded` that has no `children`
    yet fires, with no chevron click needed). `on_select(id)` fires on
    `RowSelected` (a click or arrow-key navigation); `on_activate(id)` on
    `RowActivated` (Enter, or a double-click). `on_header_click(col)`
    fires on a header click (`SortChanged`); the widget already re-sorts
    `nodes` by that column's cell text at every level on its own unless
    `sort_override=True`, so this is only needed to mirror the sort
    elsewhere in the app's own UI.

    `selected_id` pins the selected node from app state. `expanded` pins
    the set of expanded node ids from app state the same way -- the
    user's own chevron/key expand and collapse stand until the app sends
    a changed `expanded`. `folders_first` sorts branch nodes before
    leaves at every level a header click sorts; `vim_keys` (default
    `True`) lets `j`/`k` navigate alongside the arrow keys. `sort` seeds
    the header's sort indicator as `(col, ascending)` (or `(col,
    "Ascending"/"Descending")`) the same way `selected_id` seeds the
    selection -- a header click still re-sorts on top of it.

    `striped` tints every other visible row. With
    `selection_mode="Multi"`, Ctrl/Cmd and Shift clicks, Shift+Up/Down,
    Ctrl/Cmd+A and Ctrl+Space/Insert grow a multi-selection and fire
    `on_selection(ids)` (`SelectionSet`); pass the set back as
    `selected_ids` to paint it. `on_context_menu(id, position)` fires on
    a right-click (`ContextMenuRequested`); `on_header_context_menu(col,
    position)` fires on a right-click on the header strip itself, rather
    than a row (`HeaderContextMenuRequested`); `on_column_resized(col,
    overrides)` fires on a divider drag (`ColumnResized`) --
    `overrides` is the complete resized-column-shaped list (the dragged
    column and the one it traded space with, by position), so set every
    non-`None` entry's column's `ColumnDescriptor.width` from it rather
    than just `overrides[col]`.

    `window` (an `ItemsWindow`, `{"start": ..., "total": ...}`) says
    `nodes` is the loaded slice `start..` of `total` real top-level
    nodes; the widget asks for more through `on_rows_requested(start,
    count)` (`RowsRequested`) and the app re-renders with that slice and
    `window={"start": start, ...}`, the same protocol `Table`'s own
    `window` follows. A single node in `nodes` can window its own
    `children` the same way, through that node's `children_window` (an
    `ItemsWindow`): once the loaded children no longer cover the rows the
    scroll position needs, `on_children_window_requested(id, start,
    count)` fires (`ChildrenWindowRequested`) and the app re-renders that
    node with the requested `children` and `children_window.start`
    updated to match.

    `scroll_offset` is the first visible row, uncontrolled unless pinned:
    a wheel notch, a scrollbar gesture or a selection move into view
    advances it on its own and reports the new value through
    `on_scroll(scroll_offset)` (`ScrollChanged`, falling through to `on_event` when
    `on_scroll` is unset). Pass a value on every render only to drive it
    from app state; once sent it latches as controlled for this widget id,
    so a remount keeps its place by passing the last value `on_scroll`
    reported.
    `min_total_width`/`h_scroll`/`cell_padding_x` are the same fields
    `Table` takes, forwarded to the flattened table: `cell_padding_x` is
    the horizontal padding inside every header and body cell (pixels, or
    whole cells on a terminal), on both sides of the content, so a
    right-aligned column keeps a gap before the next column's text.

    `draggable=True`/`drop_target=True` (or `"rows"`/`"widget"`) and
    `on_drag_start`/`on_drag_over`/`on_drop` (`on_drag_started`/`on_dropped`
    still work as aliases) are the same generic drag-gesture surface
    `Table`'s own doc describes -- see there for the full contract.
    """

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "columns": columns,
            "nodes": nodes,
            "has_focus": has_focus,
            "selection_mode": selection_mode,
        }
        if selected_id is not None:
            payload["selected_id"] = selected_id
        if selected_ids is not None:
            payload["selected_ids"] = selected_ids
        if expanded is not None:
            payload["expanded"] = expanded
        if folders_first is not None:
            payload["folders_first"] = folders_first
        if vim_keys is not None:
            payload["vim_keys"] = vim_keys
        if sort is not None:
            payload["sort"] = _sort_wire(sort)
        if bordered is not None:
            payload["bordered"] = bordered
        if show_scrollbar is not None:
            payload["show_scrollbar"] = show_scrollbar
        if sort_override is not None:
            payload["sort_override"] = sort_override
        if striped is not None:
            payload["striped"] = striped
        if window is not None:
            payload["items_window"] = window
        if scroll_offset is not None:
            payload["scroll_offset"] = scroll_offset
        if min_total_width is not None:
            payload["min_total_width"] = min_total_width
        if h_scroll is not None:
            payload["h_scroll"] = h_scroll
        if cell_padding_x is not None:
            payload["cell_padding_x"] = cell_padding_x
        wire: Dict[str, Any] = {"id": node_id, "tree_table_controller": payload}
        _drag_role_wire(wire, draggable, drop_target, drag_payload_kind)
        return wire

    callbacks = _callbacks(
        on_toggle_expand=on_toggle_expand,
        on_children_requested=on_children_requested,
        on_select=on_select,
        on_activate=on_activate,
        on_header_click=on_header_click,
        on_selection=on_selection,
        on_context_menu=on_context_menu,
        on_header_context_menu=on_header_context_menu,
        on_column_resized=on_column_resized,
        on_rows_requested=on_rows_requested,
        on_children_window_requested=on_children_window_requested,
        on_scroll=on_scroll,
        **_drag_event_callbacks(
            on_drag_start, on_drag_over, on_drop, on_drag_started, on_dropped, on_drag_out=on_drag_out
        ),
    )
    return _sized(Node("tree_table_controller", id, callbacks, {}, build), size, min, max)


# --- cell grid / editor ------------------------------------------------------

#: One `CellGrid` cell: a wire `Cell` dict, or a bare string for an unstyled one.
CellGridCell = Union["CellDescriptor", str]

#: An absolute `(row, col)` sheet position.
CellPos = _Tuple[int, int]

#: One column's width in `CellGrid`'s `col_widths` option: a number of
#: character-widths (portable: the same size on every backend), `"Nfr"` for a
#: proportional fill share of whatever width is left over once every other
#: column is accounted for (a `"1fr"`/`"1fr"` pair splits the remainder
#: evenly, like a CSS Grid track), or `"auto"` to fall back to `col_width`
#: for that one column.
CellGridColumnWidth = Union[int, float, str]


def _cell_grid_column_width_wire(width: CellGridColumnWidth) -> Optional[Dict[str, Any]]:
    if isinstance(width, str):
        if width == "auto":
            return None
        if width.endswith("fr"):
            return {"Fr": float(width[:-2])}
        raise ValueError(f'col_widths value must be a number, "Nfr" or "auto", not {width!r}')
    return {"Fixed": float(width)}


def CellGridCheckbox(checked: bool = False) -> CellGridCell:
    """A `CellGrid` checkbox cell (`CellKind.Checkbox`) at `checked` -- a
    real checkbox on a pixel backend, `[x]`/`[ ]` on TUI. A click or
    Space flips it and fires `CellGrid`'s `on_toggle(row, col, checked)`
    instead of starting an edit, even with `edit_on_click` set. Named
    `CellGridCheckbox` rather than `Checkbox` to avoid colliding with the
    standalone `Checkbox` node -- this is a cell value, not a widget."""
    return {"text": "", "kind": {"Checkbox": {"checked": checked}}}


def CellGrid(
    cells: list[list[CellGridCell]],
    *,
    id: Optional[str] = None,
    row_count: Optional[int] = None,
    col_count: Optional[int] = None,
    row_height: float = 1,
    col_width: float = 12,
    col_widths: Optional[Dict[int, CellGridColumnWidth]] = None,
    row_heights: Optional[Dict[int, float]] = None,
    col_labels: Optional[Dict[int, str]] = None,
    row_labels: Optional[Dict[int, str]] = None,
    show_col_headers: Optional[bool] = None,
    show_row_headers: Optional[bool] = None,
    show_scrollbar: Optional[bool] = None,
    column_separators: Optional[bool] = None,
    striped: Optional[bool] = None,
    frozen_rows: Optional[int] = None,
    frozen_cols: Optional[int] = None,
    loaded_row_start: Optional[int] = None,
    loaded_col_start: Optional[int] = None,
    cursor: Optional[CellPos] = None,
    selection_anchor: Optional[CellPos] = None,
    row_scroll: Optional[int] = None,
    col_scroll: Optional[int] = None,
    editing: Optional["CellEditState"] = None,
    edit_mode: Optional["CellEditMode"] = None,
    edit_on_click: Optional[bool] = None,
    has_focus: Optional[bool] = None,
    on_navigate: Optional[Callable[[CellPos, Optional[CellPos], int, int], None]] = None,
    on_cursor_move: Optional[Callable[[int, int], None]] = None,
    on_cells_requested: Optional[Callable[[int, int, int, int], None]] = None,
    on_edit_request: Optional[Callable[[int, int], None]] = None,
    on_edit_start: Optional[Callable[[int, int, "CellEditState"], None]] = None,
    on_edit_change: Optional[Callable[[int, int, "CellEditState"], None]] = None,
    on_edit_commit: Optional[Callable[[int, int, str], None]] = None,
    on_edit_cancel: Optional[Callable[[int, int], None]] = None,
    on_toggle: Optional[Callable[[int, int, bool], None]] = None,
    on_cell_click: Optional[Callable[[int, int, str], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `CellGrid` spreadsheet. Navigation and inline editing run inside the
    widget itself; this builder only reports what they did. The grid's
    cursor, selection, scroll and in-progress edit are app state, sent back
    on every render through `cursor`/`selection_anchor`/`row_scroll`/
    `col_scroll`/`editing` -- keep whatever the callbacks below last
    reported, or the next render puts the grid back where it was.

    `row_height`/`col_width` are **portable units**, the same convention
    every other quadraui layout node sizes in: `1` is exactly one text line
    on every backend, so the defaults paint one line per row and a sensible
    multiple of it per column on TUI and a pixel backend alike. `row_heights`
    (plural, per-row overrides) and `col_widths` (plural, per-column
    overrides) are portable too: a row with no `row_heights` entry falls
    back to `row_height`, and `col_widths` takes a portable fixed width,
    `"Nfr"` for a proportional fill share, or `"auto"` -- see
    `CellGridColumnWidth`.

    `edit_on_click=True` makes a single click on an editable cell start its
    inline edit there (the caret placed at the clicked position) instead of
    only navigating -- Bruno's/VS Code's form-table convention. A
    double-click always starts an edit at the clicked position regardless
    of this flag, the same as a real spreadsheet. A `CellGridCheckbox` cell
    always toggles on click instead, whatever `edit_on_click` is set to.

    `on_navigate(cursor, selection_anchor, row_scroll, col_scroll)` fires on
    `Navigated` (a click, an arrow, Tab/Shift+Tab across the row, a page
    key); `on_edit_start(row, col, edit)` on `CellEditStarted` (typing a
    character, F2, Enter, a click with `edit_on_click` set, or a
    double-click); `on_edit_change(row, col, edit)` on `CellEditChanged`
    (each keystroke of the edit); `on_edit_commit(row, col, text)` on
    `CellEditCommitted` (Enter, Tab or an arrow while editing);
    `on_edit_cancel(row, col)` on `CellEditCancelled` (Escape).
    `on_cells_requested(row_start, col_start, rows, cols)` fires on
    `CellsRequested` when `cells` holds only a window of the sheet and a
    move brings unloaded cells into view; answer it by rendering that block
    with `loaded_row_start`/`loaded_col_start`. `on_cursor_move` and
    `on_edit_request` answer `CursorMoved` and `CellEditRequested`.
    `on_toggle(row, col, checked)` fires on `CellToggled` -- a click or
    Space on a `CellGridCheckbox` cell. `on_cell_click(row, col, button)`
    fires on `CellClicked`, alongside whichever of the above the same
    press already fires -- a hook for a per-row action (e.g. a delete
    icon in its own column) without a dedicated button widget.
    """
    wire_cells = [[{"text": c} if isinstance(c, str) else c for c in row] for row in cells]
    # Not `max(len(row) for row in wire_cells)`: this function's own `max`
    # keyword argument (the layout-slot clamp every node builder takes)
    # shadows the builtin throughout this closure.
    widest_row = 0
    for row in wire_cells:
        if len(row) > widest_row:
            widest_row = len(row)

    col_sizes: Optional[Dict[str, Any]] = None
    if col_widths is not None:
        col_sizes = {
            str(col): wire
            for col, width in col_widths.items()
            if (wire := _cell_grid_column_width_wire(width)) is not None
        }

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "cells": wire_cells,
            "row_count": row_count if row_count is not None else len(wire_cells),
            "col_count": col_count if col_count is not None else widest_row,
            # Portable units: `row_height`/`col_width` resolve to one text
            # line and `col_width` character-widths on every backend,
            # instead of the one-pixel rows/columns a literal
            # `default_row_height`/`default_col_width` would paint on a
            # pixel backend.
            "row_height": row_height,
            "col_width": col_width,
        }
        if col_sizes:
            payload["col_sizes"] = col_sizes
        if row_heights is not None:
            payload["row_sizes"] = {str(k): v for k, v in row_heights.items()}
        if col_labels is not None:
            payload["col_labels"] = {str(k): v for k, v in col_labels.items()}
        if row_labels is not None:
            payload["row_labels"] = {str(k): v for k, v in row_labels.items()}
        if show_col_headers is not None:
            payload["show_col_headers"] = show_col_headers
        if show_row_headers is not None:
            payload["show_row_headers"] = show_row_headers
        if show_scrollbar is not None:
            payload["show_scrollbar"] = show_scrollbar
        if column_separators is not None:
            payload["column_separators"] = column_separators
        if striped is not None:
            payload["striped"] = striped
        if frozen_rows is not None:
            payload["frozen_rows"] = frozen_rows
        if frozen_cols is not None:
            payload["frozen_cols"] = frozen_cols
        if loaded_row_start is not None:
            payload["loaded_row_start"] = loaded_row_start
        if loaded_col_start is not None:
            payload["loaded_col_start"] = loaded_col_start
        if cursor is not None:
            payload["cursor"] = cursor
        if selection_anchor is not None:
            payload["selection_anchor"] = selection_anchor
        if row_scroll is not None:
            payload["row_scroll"] = row_scroll
        if col_scroll is not None:
            payload["col_scroll"] = col_scroll
        if editing is not None:
            payload["editing"] = editing
        if edit_mode is not None:
            payload["edit_mode"] = edit_mode
        if edit_on_click is not None:
            payload["edit_on_click"] = edit_on_click
        if has_focus is not None:
            payload["has_focus"] = has_focus
        return {"id": node_id, "cell_grid": payload}

    callbacks = _callbacks(
        on_navigate=on_navigate,
        on_cursor_move=on_cursor_move,
        on_cells_requested=on_cells_requested,
        on_edit_request=on_edit_request,
        on_edit_start=on_edit_start,
        on_edit_change=on_edit_change,
        on_edit_commit=on_edit_commit,
        on_edit_cancel=on_edit_cancel,
        on_toggle=on_toggle,
        on_cell_click=on_cell_click,
    )
    return _sized(Node("cell_grid", id, callbacks, {}, build), size, min, max)


def List(
    items: list["ListItemDescriptor"],
    *,
    id: Optional[str] = None,
    selected: Optional[int] = None,
    title: Optional["StyledText"] = None,
    has_focus: bool = False,
    bordered: Optional[bool] = None,
    scroll_offset: Optional[int] = None,
    scroll_px: Optional[float] = None,
    window: Optional["ItemsWindow"] = None,
    on_select: Optional[Callable[[int], None]] = None,
    on_activate: Optional[Callable[[int], None]] = None,
    on_selection: Optional[Callable[[list[int]], None]] = None,
    on_context_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    on_click: Optional[Callable[[int, str], None]] = None,
    on_scroll: Optional[Callable[[int], None]] = None,
    on_rows_requested: Optional[Callable[[int, int], None]] = None,
    draggable: Optional[bool] = None,
    drop_target: Optional["DropTarget"] = None,
    drag_payload_kind: Optional[str] = None,
    on_drag_start: Optional[Callable[[list[int]], None]] = None,
    on_drag_over: Optional[Callable[[Optional[int], Dict[str, bool]], None]] = None,
    on_drop: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    on_drag_out: Optional[Callable[[list[int]], Sequence[Any]]] = None,
    on_drag_started: Optional[Callable[[list[int]], None]] = None,
    on_dropped: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `ListView`. `on_select` fires on `SelectionChanged` (a
    plain click, or `j`/`k` moving the keyboard selection); `on_activate`
    fires on either `ItemDoubleClicked` (a mouse double-click) or
    `ItemActivated` (Enter while a row holds the selection) -- the same
    "open this row" pairing `Table`'s own `on_activate` documents.
    `selected` is the row index to render as selected (defaults to `0`,
    the same as the underlying `ListView` field it fills). While
    `selected_idx` stays `0`, the host owns and advances the cursor on its
    own (clicks, `j`/`k`, arrow keys) -- the same uncontrolled-unless-pinned
    shape `Tree`'s `selected_path` follows; pass a non-zero `selected` on
    every render only to pin the cursor from app state, and once sent it
    latches as controlled for this widget id and does not go back.
    `on_selection(indices)` fires on `SelectionSet` (a Ctrl/Cmd or Shift
    click, Ctrl/Cmd+A, Ctrl+Space/Insert), `on_context_menu(idx,
    position)` on a right-click (`ContextMenuRequested`) and `on_click(idx,
    button)` on a middle or back/forward press (`ItemClicked`).
    `KeyPressed` falls through to `on_event`.

    `scroll_offset` is the first visible row, uncontrolled unless pinned:
    a wheel notch, a scrollbar gesture or a selection move into view
    advances it on its own and reports the new value through
    `on_scroll(scroll_offset)` (`ScrollOffsetChanged`, falling through to `on_event` when
    `on_scroll` is unset). Pass a value on every render only to drive it
    from app state; once sent it latches as controlled for this widget id,
    so a remount keeps its place by passing the last value `on_scroll`
    reported. `scroll_px` is a finer-than-a-row position in the
    surface's native units and wins over `scroll_offset` when set.

    With `window={"start": ..., "total": ...}`, `items` is the loaded slice
    `start..` of `total` real items and the list asks for more through
    `on_rows_requested(start, count)` (`RowsRequested`), the same protocol
    `Table`'s own `window` follows.

    `draggable=True`/`drop_target=True` (or `"rows"`/`"widget"`) and
    `on_drag_start`/`on_drag_over`/`on_drop` (`on_drag_started`/`on_dropped`
    still work as aliases) are the same generic drag-gesture surface
    `Table`'s own doc describes -- see there for the full contract."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "items": items,
            "selected_idx": selected if selected is not None else 0,
            "has_focus": has_focus,
        }
        if title is not None:
            payload["title"] = title
        if bordered is not None:
            payload["bordered"] = bordered
        if scroll_offset is not None:
            payload["scroll_offset"] = scroll_offset
        if scroll_px is not None:
            payload["scroll_px"] = scroll_px
        if window is not None:
            payload["items_window"] = window
        wire: Dict[str, Any] = {"id": node_id, "list": payload}
        _drag_role_wire(wire, draggable, drop_target, drag_payload_kind)
        return wire

    callbacks = _callbacks(
        on_select=on_select,
        on_activate=on_activate,
        on_selection=on_selection,
        on_context_menu=on_context_menu,
        on_click=on_click,
        on_scroll=on_scroll,
        on_rows_requested=on_rows_requested,
        **_drag_event_callbacks(
            on_drag_start, on_drag_over, on_drop, on_drag_started, on_dropped, on_drag_out=on_drag_out
        ),
    )
    return _sized(Node("list", id, callbacks, {}, build), size, min, max)


def IconGrid(
    items: list["IconGridItemDescriptor"],
    *,
    id: Optional[str] = None,
    selected: Optional[int] = None,
    scroll_offset: Optional[int] = None,
    tile_size: Optional[_Tuple[float, float]] = None,
    has_focus: bool = False,
    on_select: Optional[Callable[[int], None]] = None,
    on_activate: Optional[Callable[[int], None]] = None,
    on_context_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    draggable: Optional[bool] = None,
    drop_target: Optional["DropTarget"] = None,
    drag_payload_kind: Optional[str] = None,
    on_drag_start: Optional[Callable[[list[int]], None]] = None,
    on_drag_over: Optional[Callable[[Optional[int], Dict[str, bool]], None]] = None,
    on_drop: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    on_drag_out: Optional[Callable[[list[int]], Sequence[Any]]] = None,
    on_drag_started: Optional[Callable[[list[int]], None]] = None,
    on_dropped: Optional[Callable[[str, list[int], Optional[int], Dict[str, bool]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """An `IconGrid` -- a 2D grid of icon-and-label tiles (a folder's icon
    view, a palette of swatches). `on_select` fires on `SelectionChanged`
    (arrow keys moving the 2D cursor, or a click); `on_activate` on
    `ItemActivated` (Enter, or a mouse double-click) -- the same
    "open this tile" pairing `List`'s own `on_activate` documents.
    `on_context_menu(idx, position)` fires on a right-click or the Menu
    key / Shift+F10 on the selected tile (`ContextMenuRequested`).

    `selected` is the tile index to render as selected (defaults to `0`,
    the same as the underlying `IconGrid` field it fills) -- the same
    uncontrolled-unless-pinned shape `List`'s own `selected` follows: while
    it stays `0` the host owns and advances the cursor on its own (clicks,
    arrow keys), and once a non-zero `selected` is sent it latches as
    controlled for this widget id and does not go back. `scroll_offset`
    is the same uncontrolled-unless-pinned shape, but for the first
    visible tile-row: a mouse wheel notch or a scrollbar drag/track click
    moves it on its own and reports the new value as a `ScrollOffsetChanged`
    event, falling through to `on_event` the same way `KeyPressed` does
    above, the same way `TabBar`'s own `scrollOffset` works. `tile_size`
    is an optional `(width, height)`
    hint, in the layout caller's native units (cells on TUI, pixels on
    GUI); omitted, the widget picks its own default. `KeyPressed` falls
    through to `on_event`.

    `draggable=True`/`drop_target=True` (or `"rows"`/`"widget"`) and
    `on_drag_start`/`on_drag_over`/`on_drop` (`on_drag_started`/`on_dropped`
    still work as aliases) are the same generic drag-gesture surface
    `Table`'s own doc describes -- see there for the full contract."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "items": items,
            "selected_idx": selected if selected is not None else 0,
            "has_focus": has_focus,
        }
        if scroll_offset is not None:
            payload["scroll_offset"] = scroll_offset
        if tile_size is not None:
            payload["tile_size"] = list(tile_size)
        wire: Dict[str, Any] = {"id": node_id, "icon_grid": payload}
        _drag_role_wire(wire, draggable, drop_target, drag_payload_kind)
        return wire

    callbacks = _callbacks(
        on_select=on_select,
        on_activate=on_activate,
        on_context_menu=on_context_menu,
        **_drag_event_callbacks(
            on_drag_start, on_drag_over, on_drop, on_drag_started, on_dropped, on_drag_out=on_drag_out
        ),
    )
    return _sized(Node("icon_grid", id, callbacks, {}, build), size, min, max)


def StatusBar(
    left_segments: list["StatusBarSegment"],
    right_segments: list["StatusBarSegment"],
    *,
    id: Optional[str] = None,
    on_segment_click: Optional[Callable[[str], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `StatusBar`. `on_segment_click` fires on `SegmentClicked`,
    with that segment's own `id`."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        return {
            "id": node_id,
            "status_bar": {
                "id": node_id,
                "left_segments": left_segments,
                "right_segments": right_segments,
            },
        }

    callbacks = _callbacks(on_segment_click=on_segment_click)
    return _sized(Node("status_bar", id, callbacks, {}, build), size, min, max)


TextVAlign = Literal["Top", "Center", "Bottom"]

_VALIGN_JUSTIFY = {"Top": "start", "Center": "center", "Bottom": "end"}


def _inset_leaf(
    leaf: Node,
    padding: Any,
    valign: Optional[str],
    size: "SizeSpec",
    min: Optional[float],
    max: Optional[float],
) -> Node:
    """Places any leaf in its slot: a `Column` around `leaf` carrying
    `padding` (the same number / `{"x", "y"}` / per-edge shape a `Column`'s
    own `padding` takes) and justifying it per `valign`, so the slot's
    `size`/`min`/`max` belong to the column and the leaf keeps its own
    main-axis extent inside it -- its natural content height for a `Text`/
    `TextDisplay` leaf, or an explicit fixed height a caller (`Button`) set
    on `leaf` itself before calling this."""
    if valign is not None and valign not in _VALIGN_JUSTIFY:
        raise ValueError(f"valign must be one of {sorted(_VALIGN_JUSTIFY)}, got {valign!r}")

    def build(_node_id: str, children: Dict[str, Any]) -> Dict[str, Any]:
        wire: Dict[str, Any] = {"column": children["items"]}
        if padding is not None:
            wire["padding"] = padding
        if valign is not None:
            wire["justify"] = _VALIGN_JUSTIFY[valign]
        return wire

    return _sized(Node("column", None, {}, {"items": [leaf]}, build), size, min, max)


def TextDisplay(
    lines: list["TextDisplayLineDescriptor"],
    *,
    id: Optional[str] = None,
    show_scrollbar: bool = False,
    padding: Any = None,
    valign: Optional[TextVAlign] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `TextDisplay` leaf -- plain read-only text. It is not a Tab stop;
    `show_scrollbar=True` paints a scrollbar and makes the pane a Tab stop
    the keyboard can scroll, as in Rust.

    `padding` insets the text from its slot's edges: a number for every
    side, `{"x": .., "y": ..}` for an axis pair, or per-edge
    `{"left": .., "top": .., ...}`, in the same portable pixels a
    `Column`'s `padding` takes (quantised to whole cells on TUI). `valign` (`"Top"`, `"Center"` or `"Bottom"`) positions the
    lines vertically in a slot taller than they are; with it set, the
    display takes its content height rather than filling the slot."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "lines": lines}
        if show_scrollbar:
            payload["show_scrollbar"] = True
        return {"id": node_id, "text_display": payload}

    leaf = Node("text_display", id, {}, {}, build)
    if padding is None and valign is None:
        return _sized(leaf, size, min, max)
    if valign is not None:
        _sized(leaf, "content", None, None)
    return _inset_leaf(leaf, padding, valign, size, min, max)


def Text(
    text: str,
    *,
    id: Optional[str] = None,
    padding: Any = None,
    valign: Optional[TextVAlign] = None,
    size: SizeSpec = "content",
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """Plain text: a `TextDisplay` with one unstyled line per `\\n`-separated
    line of `text`. Sized to its content by default, so a label in a
    `Column` takes one row rather than an equal share; pass `size=None` for
    an equal share instead.

    `padding` and `valign` place the label in its slot as `TextDisplay`
    documents -- e.g. `Text("CONNECTIONS", padding={"x": 8}, valign="Center",
    size=32)` for a section header inset from the edge and centred in a
    fixed-height strip. A padded `Text` sized `"content"` grows by its
    padding."""
    lines: list["TextDisplayLineDescriptor"] = [{"spans": [{"text": line}]} for line in text.split("\n")]
    if padding is None and valign is None:
        return TextDisplay(lines, id=id, size=size, min=min, max=max)
    leaf = TextDisplay(lines, id=id, size="content")
    return _inset_leaf(leaf, padding, valign, size, min, max)


def Button(
    label: str,
    *,
    id: Optional[str] = None,
    on_click: Optional[Callable[[], None]] = None,
    variant: Optional[str] = None,
    icon: Optional["Icon"] = None,
    tooltip: Optional[str] = None,
    focused: Optional[bool] = None,
    disabled: Optional[bool] = None,
    height: Optional[int] = None,
    valign: Optional[TextVAlign] = None,
    padding: Any = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `Button` leaf. `quadraui` hit-tests a press landing on
    the leaf and replaces it outright with a `ButtonActivated` event naming
    the button, for both a pointer click on its body and an `Enter`/`Space`
    while it holds real keyboard focus. `on_click` is dispatched by
    `quadraui.app.runtime.App` itself, from that activation or -- for a
    button this layer marked `focused` without the engine's own focus tree
    agreeing -- from a raw `Enter`/`Space` `KeyPressed` (the same paths
    `examples/tui_interactive_demo.py` hand-rolls).

    `height` fixes the button's own vertical extent in portable pixels --
    e.g. a 24px pill in a `Row` whose cross-axis slot (the row's own
    height) is taller -- instead of stretching to fill whatever slot its
    container hands it (a `Row`'s cross-axis default is to stretch every
    child to its own full height, which is what makes an icon-only button
    balloon to match a taller label alongside it). `valign` (`"Top"`,
    `"Center"` or `"Bottom"`) positions that pill within the slot, and
    `padding` insets it further. Giving any of `height`/`valign`/`padding`
    without `height` itself sizes the button to its own natural content
    height first, so it reads as a pill rather than staying stretched.
    All three place the leaf through the same `Column`-wrapping trick
    `Text`'s own `padding`/`valign` already use, and are a no-op unless
    the enclosing container hands this button a taller slot than its own
    resolved height."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "label": label}
        for key, value in (
            ("variant", variant),
            ("icon", icon),
            ("tooltip", tooltip),
            ("focused", focused),
            ("disabled", disabled),
        ):
            if value is not None:
                payload[key] = value
        return {"id": node_id, "button": payload}

    callbacks = _callbacks(on_click=on_click)
    leaf = Node("button", id, callbacks, {}, build)
    if height is None and valign is None and padding is None:
        return _sized(leaf, size, min, max)
    _sized(leaf, height if height is not None else "content", None, None)
    return _inset_leaf(leaf, padding, valign, size, min, max)


_toolbar_auto_ids = itertools.count()


def Toolbar(buttons: list["ToolbarButtonDescriptor"], *, id: Optional[str] = None) -> "ToolbarDescriptor":
    """A raw `ToolbarDescriptor` -- not a `Node`: every place a toolbar can
    go (`SidebarPanel`'s own `toolbar=`, a `LayoutLeafNode`'s `"toolbar"`
    key) wants the descriptor dict directly, and the bindings don't yet
    route toolbar button clicks to an event (see `Button`'s own
    doc on why `on_click` lives on `Button`, not here).

    Because this result never passes through `Node`/`_walk`, omitting
    `id=` can't fall back to a tree-position auto-id the way every other
    constructor here does -- there is no tree position to derive it from.
    It falls back to a call-order counter instead, stable only as long as
    this call site runs the same number of times, in the same order, on
    every render. That holds for the common case (build one `Toolbar(...)`
    once, e.g. as a module-level constant reused every frame); give an
    explicit `id=` if constructing a fresh one inside `view()` itself."""
    resolved_id = id if id is not None else f"auto:toolbar:{next(_toolbar_auto_ids)}"
    return {"id": resolved_id, "buttons": buttons}


def ToolbarStrip(
    buttons: Sequence["ToolbarButtonDescriptor"],
    *,
    id: Optional[str] = None,
    orientation: Optional[str] = None,
    overflow: Optional[str] = None,
    overflow_priorities: Optional[Sequence[Dict[str, Any]]] = None,
    item_gap: Optional[float] = None,
    focused_index: Optional[int] = None,
    bg: Optional[Dict[str, int]] = None,
    valign: Optional[str] = None,
    button_padding: Optional[float] = None,
    button_height: Optional[float] = None,
    on_click: Optional[Callable[[str, bool], None]] = None,
    on_group_select: Optional[Callable[[str, str], None]] = None,
    on_menu: Optional[Callable[..., None]] = None,
    on_overflow: Optional[Callable[..., None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A standalone `Toolbar` strip that reports its clicks. `buttons` are
    the same `ToolbarButton` values `Toolbar()` takes; unlike that
    descriptor helper, which only feeds `SidebarPanel`'s `toolbar=` slot,
    this is a node, so a click reaches `on_click` and friends.

    `on_click(id, is_active)` fires when an `Action` button is clicked, or
    activated with Enter/Space while focused; `is_active` is the button's
    toggled state after the click. `on_group_select(group, id)` fires when
    a child of an `exclusive` `Group` is chosen, instead of `on_click`.
    `on_menu(id, rect)` fires when a `MenuButton`'s menu is requested, and
    `on_overflow(id, rect, hidden)` when the overflow chevron of a toolbar
    with `overflow="Menu"` is clicked; `rect` is the clicked pill's/chevron's
    own painted bounds (`{"x", "y", "width", "height"}`), surface-absolute
    -- the same anchor space `show_overlay`'s own anchor argument takes,
    so a host can open a `ContextMenu` there without re-deriving the
    bounds itself. `hidden` is the id of every top-level button
    `overflow="Menu"` dropped to make room for the chevron, in original
    bar order, so an app can build the `»` menu straight from it instead
    of redoing the width budget itself. Both callbacks also accept the
    original shorter shapes unchanged: `on_menu(id)`, and
    `on_overflow(id)`/`on_overflow(id, rect)`. `orientation` is
    `"Horizontal"` or `"Vertical"`; `overflow` is `"Clip"`, `"Wrap"` or
    `"Menu"`; `overflow_priorities` says which buttons `overflow="Menu"`
    drops first -- a list of `{"id": button_id, "priority": n}`, keyed by
    the owning `Action`/`Group`'s own id (an id with no entry defaults to
    priority `0`); the *lower* the priority the *earlier* it is dropped,
    read only while `overflow="Menu"`. `item_gap` is blank space between
    adjacent top-level buttons, and `bg` the strip's background colour.

    `valign` (`"Top"` (default), `"Center"` or `"Bottom"`) positions each
    button's text within a slot taller than one text row -- give the
    strip a taller `size`/`min` to have a slot to position within.
    `button_padding` (px/DIPs on a native backend) widens the gap between
    an `Action`/`MenuButton`'s own highlight/focus-ring pill and the slot
    it occupies, and also grows the strip's own default height so it
    needn't be sized explicitly for the room. `button_height` (px/DIPs)
    fixes that pill's own height independent of the slot's, positioned
    within it per `valign`. Both are native-pixel-only -- a no-op on the
    TUI backend, which has no sub-cell geometry to inset into."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "buttons": list(buttons)}
        if orientation is not None:
            payload["orientation"] = orientation
        if overflow is not None:
            payload["overflow"] = overflow
        if overflow_priorities is not None:
            payload["overflow_priorities"] = list(overflow_priorities)
        if item_gap is not None:
            payload["item_gap"] = item_gap
        if focused_index is not None:
            payload["focused_index"] = focused_index
        if bg is not None:
            payload["bg"] = bg
        if valign is not None:
            payload["valign"] = valign
        if button_padding is not None:
            payload["button_padding"] = button_padding
        if button_height is not None:
            payload["button_height"] = button_height
        return {"id": node_id, "toolbar": payload}

    callbacks = _callbacks(
        on_click=on_click, on_group_select=on_group_select, on_menu=on_menu, on_overflow=on_overflow
    )
    return _sized(Node("toolbar", id, callbacks, {}, build), size, min, max)


def Breadcrumbs(
    crumbs: Sequence["CrumbDescriptor"],
    *,
    id: Optional[str] = None,
    overflow: Optional["BreadcrumbsOverflow"] = None,
    separator: Optional[str] = None,
    has_focus: Optional[bool] = None,
    focused_index: Optional[int] = None,
    on_click: Optional[Callable[[int], None]] = None,
    on_edit_request: Optional[Callable[[], None]] = None,
    on_crumb_menu: Optional[Callable[[int, Dict[str, float]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `Breadcrumbs` path bar -- a file manager's address/path bar.
    `crumbs` is a plain list of `Crumb` `TypedDict`s (`{"text": ...}`,
    optionally `"icon"`), per this module's own doc on not re-validating a
    shape your type checker already knows.

    `on_click(index)` fires on `CrumbClicked` -- a crumb was clicked (or
    activated via Enter/Space while it holds keyboard focus).
    `on_edit_request()` fires when a click lands on the bar's own empty
    trailing space (past the last crumb), the host's cue to swap in a
    text field for "Go to Folder". `on_crumb_menu(index, position)` fires
    on a right-click landing on a crumb (`CrumbMenuRequested`), for an
    Explorer-style sibling menu opened at `position`."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "crumbs": list(crumbs)}
        if overflow is not None:
            payload["overflow"] = overflow
        if separator is not None:
            payload["separator"] = separator
        if has_focus is not None:
            payload["has_focus"] = has_focus
        if focused_index is not None:
            payload["focused_index"] = focused_index
        return {"id": node_id, "breadcrumbs": payload}

    callbacks = _callbacks(on_click=on_click, on_edit_request=on_edit_request, on_crumb_menu=on_crumb_menu)
    return _sized(Node("breadcrumbs", id, callbacks, {}, build), size, min, max)


# --- application menu bar ------------------------------------------------


_menu_auto_ids = itertools.count()
_menu_item_auto_ids = itertools.count()
_accelerator_auto_ids = itertools.count()


def _key_equivalent_wire(value: Any, owner_id: Optional[str]) -> Any:
    """`key_equivalent=` -> the wire `Accelerator` a rasteriser renders as
    the item's right-aligned shortcut hint (`render_accelerator`, `⌘S` on
    macOS, `Ctrl+S` elsewhere). A plain string (vim-style `<C-S-t>` or
    plus-style `"Ctrl+Shift+T"`, either parses -- see
    `quadraui::accelerator::KeyBinding::Literal`'s own doc) is the common
    case; an already-built `Accelerator` `TypedDict` passes through
    unchanged, per this module's own doc on not re-validating a shape your
    type checker already knows.

    Beyond the rendered hint, the runtime itself matches a raw key press
    against this item's `key_equivalent` -- with Ctrl and Cmd folded into
    one "primary" modifier, so `"Ctrl+K"` fires on a real Cmd+K press too,
    and vice versa -- and activates the item the same way a click does
    (`on_activate`), whenever no focused widget (a text field's own
    Ctrl+C, say) claims the key first. This is separate from
    `PlatformServices::register_global_shortcut`/`UiEvent::Accelerator`,
    which an app still reaches for itself for a shortcut that has to work
    with no menu involved at all."""
    if isinstance(value, dict):
        return value
    if isinstance(value, str):
        accel_id = f"{owner_id}:key_equivalent" if owner_id is not None else f"auto:accel:{next(_accelerator_auto_ids)}"
        return {"id": accel_id, "binding": {"Literal": value}, "scope": "Global", "label": None}
    raise TypeError(f"key_equivalent must be a str or a raw wire Accelerator dict, not {value!r}")


@dataclass
class _MenuItemSpec:
    """One `MenuItem(...)`/`MenuSeparator()` result: a `ContextMenuItem`
    awaiting its wire shape, nested under a `Menu(...)`'s own `items` or
    another `_MenuItemSpec`'s own `submenu`. Not a `Node` -- a menu's
    items aren't separate layout-tree children, they're embedded in the
    one `menu_bar` leaf `MenuBar` itself builds; see `MenuBar`'s own doc
    for how an item's `id` still reaches `on_activate` without being one."""

    label: Any
    id: Optional[str] = None
    key_equivalent: Optional[Any] = None
    enabled: Optional[bool] = None
    checked: Optional[bool] = None
    icon: Optional[Any] = None
    detail: Any = None
    submenu: Optional[Sequence["_MenuItemSpec"]] = None

    def wire(self) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"label": _as_styled_text(self.label)}
        if self.id is not None:
            payload["id"] = self.id
        if self.key_equivalent is not None:
            payload["key_equivalent"] = _key_equivalent_wire(self.key_equivalent, self.id)
        if self.enabled is False:
            payload["disabled"] = True
        if self.checked is not None:
            payload["checked"] = self.checked
        if self.icon is not None:
            payload["icon"] = self.icon
        if self.detail is not None:
            payload["detail"] = _as_styled_text(self.detail)
        if self.submenu is not None:
            payload["submenu"] = [item.wire() for item in self.submenu]
        return payload


def MenuItem(
    label: Any,
    *,
    id: Optional[str] = None,
    key_equivalent: Optional[Union[str, "Accelerator"]] = None,
    enabled: Optional[bool] = None,
    checked: Optional[bool] = None,
    icon: Optional["Icon"] = None,
    detail: Any = None,
    submenu: Optional[Sequence["_MenuItemSpec"]] = None,
) -> "_MenuItemSpec":
    """One action (or submenu parent) in a `Menu(...)`'s own `items`, or
    nested under another `MenuItem`'s own `submenu` -- a `ContextMenuItem`
    on the wire. `id` defaults to a call-order auto-id (there is no tree
    position to derive one from, the same `Toolbar`'s own doc explains);
    give an explicit one to have `MenuBar`'s `on_activate` name it
    meaningfully, or if this item is itself a `submenu` parent with no
    action of its own, which never activates.

    `key_equivalent` is the item's keyboard shortcut, rendered right-
    aligned (see `_key_equivalent_wire`'s own doc); `enabled=False` dims
    the row and makes a click emit nothing; `checked` (`True`/`False`,
    `None` for "no checkmark state at all") paints a leading `✓` or
    reserves its column; `submenu` nests another cascade under this item
    instead of making it an action -- an item with a `submenu` ignores a
    click/`Enter` as an activation and opens the nested list instead, the
    same way a `Menu`'s own top-level item does."""
    resolved_id = id if id is not None else f"auto:menu_item:{next(_menu_item_auto_ids)}"
    return _MenuItemSpec(
        label=label,
        id=resolved_id,
        key_equivalent=key_equivalent,
        enabled=enabled,
        checked=checked,
        icon=icon,
        detail=detail,
        submenu=submenu,
    )


def MenuSeparator() -> "_MenuItemSpec":
    """A non-interactive divider row in a `Menu`'s own `items`/a
    `MenuItem`'s own `submenu` -- a `ContextMenuItem` with `id=None`."""
    return _MenuItemSpec(label="", id=None)


@dataclass
class _MenuSpec:
    """One `Menu(...)` result: a `MenuDef` awaiting its wire shape, held in
    a `MenuBar(...)`'s own `menus`. Not a `Node` for the same reason
    `_MenuItemSpec` isn't -- see its own doc."""

    label: str
    items: Sequence[_MenuItemSpec]
    id: str
    enabled: Optional[bool] = None

    def wire(self) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": self.id, "label": self.label, "submenu": [item.wire() for item in self.items]}
        if self.enabled is False:
            payload["disabled"] = True
        return payload


def Menu(
    label: str,
    items: Sequence["_MenuItemSpec"],
    *,
    id: Optional[str] = None,
    enabled: Optional[bool] = None,
) -> "_MenuSpec":
    """One top-level menu (`"&File"`, `"&Edit"`, ...) in a `MenuBar(...)`'s
    own `menus`, with `items` (built with `MenuItem`/`MenuSeparator`) as
    its dropdown. `&` in `label` marks the Alt-activation character, the
    same convention `MenuDef.label`'s own doc documents. `id` defaults to
    a call-order auto-id, the same fallback `MenuItem`'s own doc explains
    (there is no tree position to derive one from); `enabled=False` dims
    the bar item and it does not open."""
    resolved_id = id if id is not None else f"auto:menu:{next(_menu_auto_ids)}"
    return _MenuSpec(label=label, items=list(items), id=resolved_id, enabled=enabled)


def _menu_item_ids(items: Sequence["_MenuItemSpec"], out: _List[str]) -> None:
    for item in items:
        if item.id is not None:
            out.append(item.id)
        if item.submenu:
            _menu_item_ids(item.submenu, out)


def MenuBar(
    menus: Sequence["_MenuSpec"],
    *,
    id: Optional[str] = None,
    on_activate: Optional[Callable[[str], None]] = None,
    size: "SizeSpec" = "content",
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """An application menu bar -- a `menu_bar` leaf (`quadraui::compose::
    AppMenu`), built from `Menu(...)`/`MenuItem(...)`/`MenuSeparator()`
    instead of a raw wire dict. Installs through the native menu bar on a
    backend that has one (macOS `NSMenu`; `Backend::install_menu_bar`) and
    paints its own dropdown cascade in-window otherwise (TUI; `Alt+<the
    `&`-marked letter>`/`F10`/a click opens it, arrow keys and `Enter`
    navigate it, `Escape`/an outside press closes it) -- which one a given
    frame gets is the host's own call (`Backend::effective_menu_style`),
    transparent to this node.

    `on_activate(item_id)` fires once an item with no `submenu` of its own
    is picked -- a click, or `Enter` on the keyboard-highlighted row --
    for both presentations: `UiEvent::MenuActivated` is the one event a
    native install and this leaf's own in-window dropdown both report
    (`quadraui::compose::AppMenuEvent::into_ui_event`'s own doc), so one
    callback covers both without this layer needing to know which
    presentation painted this frame.

    Which menu is open and where the highlight sits inside it
    (`AppMenuEvent::Changed`) is visible state `quadraui::compose::AppMenu`
    documents as host-owned -- unlike every other node in this module,
    there's no tree position to hang that echo on, so `App` keeps it
    itself, per bar id, and this node reads last frame's value back
    through `runtime.py`'s own context binding (see `_menu_views_var`'s
    doc); nothing in `view()` needs to track or apply it by hand. An app
    rendering this same `menus` tree through a raw `QuiApp` (not `App`)
    instead gets the lower-level contract `quadraui-py`'s own test suite
    documents: it must echo `AppMenuEvent::Changed` itself.

    `size` defaults to `"content"` (one row), the same default `Text`
    carries, so placing this as a `Column`/`Row` child doesn't claim an
    equal share of the stack by default; pass `size=None` for that
    instead."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        views = _menu_views_var.get()
        view: Dict[str, Any] = {}
        if views is not None:
            view = views.setdefault(node_id, {})
        payload: Dict[str, Any] = {"id": node_id, "items": [menu.wire() for menu in menus], **view}
        return {"id": node_id, "menu_bar": payload}

    def extra_callbacks(_node_id: str) -> Dict[str, Dict[str, Callable[..., None]]]:
        if on_activate is None:
            return {}
        item_ids: _List[str] = []
        for menu in menus:
            _menu_item_ids(menu.items, item_ids)
        return {item_id: {"on_activate": on_activate} for item_id in item_ids}

    return _sized(Node("menu_bar", id, {}, {}, build, extra_callbacks=extra_callbacks), size, min, max)


# --- standalone leaves that double as single-`Form`-field widgets --------
#
# Each of these is the layout-tree lift of the matching `Field*` builder
# above, reached through its own `"checkbox"`/`"slider"`/`"select"`/
# `"password"`/`"textarea"` extra kind instead of a `Form`'s `"form"` kind
# -- no label column, no surrounding `Form` chrome, just the control
# itself. Every one reuses the same `FormEvent` shape its `Form`-embedded
# counterpart emits (`quadraui_binding_core::extra_paint`'s own doc), with
# both halves of the wrapping `UiEvent::Form(id, FormEvent)` equal to this
# leaf's own id -- `App._dispatch_form_field_event` doesn't need to know
# which of the two shapes it's looking at.


def Checkbox(
    value: bool,
    *,
    id: Optional[str] = None,
    disabled: Optional[bool] = None,
    focused: Optional[bool] = None,
    on_change: Optional[Callable[[bool], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A standalone `Checkbox` leaf -- the `"checkbox"` extra
    kind, `FieldKind::Toggle`'s bare-leaf sibling with no `Form` chrome.
    Space/Enter while focused, or a click, flips `value` (engine-owned);
    `on_change(new_value)` fires on the resulting `FormEvent::
    ToggleChanged`. For a labeled row inside a `Form`, use `ToggleField`
    instead."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "value": value}
        if disabled is not None:
            payload["disabled"] = disabled
        if focused is not None:
            payload["focused"] = focused
        return {"id": node_id, "checkbox": payload}

    callbacks = _callbacks(on_change=on_change)
    return _sized(Node("checkbox", id, callbacks, {}, build), size, min, max)


def Slider(
    value: float,
    min: float,
    max: float,
    *,
    id: Optional[str] = None,
    step: Optional[float] = None,
    disabled: Optional[bool] = None,
    focused: Optional[bool] = None,
    on_change: Optional[Callable[[float], None]] = None,
) -> Node:
    """A standalone `Slider` leaf, bounded by `min..=max` with
    increment `step` -- `FieldKind::Slider`'s bare-leaf sibling with no
    `Form` chrome. Click-and-drag on the track, arrow keys, or Home/End
    move `value` (engine-owned); `on_change(new_value)` fires on every
    adjustment (`FormEvent::SliderChanged`). For a labeled row inside a
    `Form`, use `SliderField` instead."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "value": value, "min": min, "max": max}
        if step is not None:
            payload["step"] = step
        if disabled is not None:
            payload["disabled"] = disabled
        if focused is not None:
            payload["focused"] = focused
        return {"id": node_id, "slider": payload}

    callbacks = _callbacks(on_change=on_change)
    return Node("slider", id, callbacks, {}, build)


def Select(
    options: list[str],
    *,
    id: Optional[str] = None,
    selected_idx: Optional[int] = None,
    disabled: Optional[bool] = None,
    focused: Optional[bool] = None,
    on_change: Optional[Callable[[int], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A standalone `Select` leaf -- `FieldKind::Dropdown`'s
    bare-leaf sibling with no `Form` chrome; unlike `SelectField`,
    `options` is a plain string list (no `StyledText` wrapping, matching
    `Select.options`'s own wire shape). Up/Down move the
    selection and commit it immediately (engine-owned);
    `on_change(new_selected_idx)` fires on every move (`FormEvent::
    DropdownChanged`). For a labeled row inside a `Form`, use
    `SelectField` instead."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "options": list(options)}
        if selected_idx is not None:
            payload["selected_idx"] = selected_idx
        if disabled is not None:
            payload["disabled"] = disabled
        if focused is not None:
            payload["focused"] = focused
        return {"id": node_id, "select": payload}

    callbacks = _callbacks(on_change=on_change)
    return _sized(Node("select", id, callbacks, {}, build), size, min, max)


def ComboBox(
    choices: list[str],
    text: str,
    *,
    id: Optional[str] = None,
    committed: Optional[str] = None,
    open: Optional[bool] = None,
    highlighted: Optional[int] = None,
    disabled: Optional[bool] = None,
    focused: Optional[bool] = None,
    padding_x: Optional[float] = None,
    on_text_change: Optional[Callable[[str], None]] = None,
    on_highlight_change: Optional[Callable[[int], None]] = None,
    on_commit: Optional[Callable[[str], None]] = None,
    on_cancel: Optional[Callable[[], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `ComboBox` leaf: a free-text field backed by a fixed `choices`
    list, with a type-ahead filtered dropdown anchored under it (the same
    floating popup `DropdownField`/`Select` use) -- a searchable picker,
    unlike those two closed-choice dropdowns.

    Controlled, not widget-owned: unlike `DropdownField`/`Select`, the box
    never latches its own `open`/`highlighted`/`focused` -- those are
    plain keyword arguments it only reads, and every callback below exists
    to be applied back onto them on the next render:

    - `on_text_change(text)` fires per keystroke in the live edit buffer,
      and also the field's own click-to-open affordance (the callback
      receives the unchanged `text`). Apply contract: pass the given
      value back as `text`, and pass `open=True`.
    - `on_highlight_change(index)` fires on Up/Down moving the dropdown
      cursor while open (`FormEvent::ComboBoxHighlightChanged`). Apply
      contract: pass the given index back as `highlighted`. Omit this and
      the arrow keys do nothing, since the widget never moves its own
      `highlighted`.
    - `on_commit(value)` fires on Enter or a row pick
      (`FormEvent::ComboBoxCommitted`). Apply contract: pass the given
      value back as both `committed` and `text`, and pass `open=False`.
    - `on_cancel()` fires on Escape or an outside click while editing
      (`FormEvent::ComboBoxCancelled`). Apply contract: pass `committed`
      back as `text`, and pass `open=False`.

    Skip the round-trip (e.g. `ComboBox(choices, "", on_commit=...)` with
    nothing else wired) and the field opens on a click but never shows a
    row, because nothing ever sets `open`/`text`; Up/Down does nothing,
    because nothing ever sets `highlighted` or `focused`.

    `padding_x` insets the field's text from its left and right edges
    (pixels on a native backend, whole cells inside the border on TUI)
    and widens the field's natural width to match."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "options": list(choices), "text": text}
        if padding_x is not None:
            payload["padding_x"] = padding_x
        if committed is not None:
            payload["committed"] = committed
        if open is not None:
            payload["open"] = open
        if highlighted is not None:
            payload["highlighted"] = highlighted
        if disabled is not None:
            payload["disabled"] = disabled
        if focused is not None:
            payload["focused"] = focused
        return {"id": node_id, "combo_box": payload}

    callbacks = _callbacks(
        on_text_change=on_text_change,
        on_highlight_change=on_highlight_change,
        on_commit=on_commit,
        on_cancel=on_cancel,
    )
    return _sized(Node("combo_box", id, callbacks, {}, build), size, min, max)


def Password(
    value: str,
    *,
    id: Optional[str] = None,
    cursor: Optional[int] = None,
    has_focus: Optional[bool] = None,
    mask_char: Optional[str] = None,
    on_change: Optional[Callable[[str], None]] = None,
    on_submit: Optional[Callable[[str], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A standalone `PasswordInput` leaf -- `FieldKind::
    PasswordInput`'s bare-leaf sibling with no `Form` chrome, masked on
    screen only; `value` and every callback stay plaintext. `on_change`
    fires per keystroke (`FormEvent::TextInputChanged`), `on_submit` once
    on Enter (`FormEvent::TextInputCommitted`). For a labeled row inside a
    `Form`, use `PasswordField` instead."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "value": value}
        if cursor is not None:
            payload["cursor"] = cursor
        if has_focus is not None:
            payload["has_focus"] = has_focus
        if mask_char is not None:
            payload["mask_char"] = mask_char
        return {"id": node_id, "password": payload}

    callbacks = _callbacks(on_change=on_change, on_submit=on_submit)
    return _sized(Node("password", id, callbacks, {}, build), size, min, max)


def TextArea(
    value: str,
    *,
    id: Optional[str] = None,
    placeholder: Optional[str] = None,
    has_focus: Optional[bool] = None,
    visible_rows: Optional[int] = None,
    on_change: Optional[Callable[[str], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A standalone `TextArea` leaf -- `FieldKind::TextArea`'s
    bare-leaf sibling with no `Form` chrome; `value` may embed `'\\n'`.
    `on_change(new_value)` fires on every keystroke that modifies it
    (`FormEvent::TextInputChanged`). Enter inserts a newline here rather
    than committing -- there is no `on_submit`, the same contract
    `TextAreaField` documents. For a labeled row inside a `Form`, use
    `TextAreaField` instead."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "value": value}
        if placeholder is not None:
            payload["placeholder"] = placeholder
        if has_focus is not None:
            payload["has_focus"] = has_focus
        if visible_rows is not None:
            payload["visible_rows"] = visible_rows
        return {"id": node_id, "textarea": payload}

    callbacks = _callbacks(on_change=on_change)
    return _sized(Node("textarea", id, callbacks, {}, build), size, min, max)


def TextField(
    value: str,
    *,
    id: Optional[str] = None,
    placeholder: str = "",
    selection: Optional[_Tuple[int, Optional[int]]] = None,
    has_focus: bool = False,
    clearable: Optional[bool] = None,
    leading_icon: Optional["Icon"] = None,
    on_change: Optional[Callable[[str], None]] = None,
    on_submit: Optional[Callable[[str], None]] = None,
    on_cancel: Optional[Callable[[], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A standalone, framed `TextField` leaf -- an address bar or a search
    box with no `Form` row around it. `on_change(new_value)` fires on
    every keystroke (`FormEvent::TextInputChanged`); `on_submit(value)`
    fires once, on Enter (`FormEvent::TextInputCommitted`) -- the same
    pair `TextInputField`/`Password` already document.

    `selection` is `(cursor, anchor)`, both byte offsets into `value`:
    `anchor=None` is a bare caret, a non-`None` anchor a selected range.
    Leave it unset to let the field own the caret across frames the same
    way every other editable leaf here does.

    `on_cancel()` fires on Escape while this field holds real keyboard
    focus -- `quadraui::TextField` itself has no Escape behaviour of its
    own (it falls through unclaimed), so this layer's own dispatch
    (`App._dispatch`) claims it ahead of the global quit keys whenever a
    `TextField` registered one; nothing fires if `on_cancel` is omitted
    and Escape continues on to `on_event`/the default quit keys as
    before."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "value": value, "placeholder": placeholder, "has_focus": has_focus}
        if selection is not None:
            cursor, anchor = selection
            payload["cursor"] = cursor
            payload["selection_anchor"] = anchor
        if clearable is not None:
            payload["clearable"] = clearable
        if leading_icon is not None:
            payload["leading_icon"] = leading_icon
        return {"id": node_id, "text_field": payload}

    callbacks = _callbacks(on_change=on_change, on_submit=on_submit, on_cancel=on_cancel)
    return _sized(Node("text_field", id, callbacks, {}, build), size, min, max)


ImageSourceSpec = Union[str, bytes, bytearray, Dict[str, Any]]


def _image_source_wire(source: ImageSourceSpec) -> Dict[str, Any]:
    """`ImageSourceSpec` -> the wire `ImageSource` tagged dict: a plain
    `str` is a filesystem `Path`, `bytes`/`bytearray` the raw encoded
    `Bytes` of an image file already read into memory, and an
    already-tagged dict (`{"Path": ...}`/`{"Bytes": [...]}`) passes
    through unchanged, per this module's own doc on not re-validating a
    `TypedDict` shape a type checker already knows."""
    if isinstance(source, dict):
        return source
    if isinstance(source, (bytes, bytearray)):
        return {"Bytes": list(source)}
    if isinstance(source, str):
        return {"Path": source}
    raise TypeError(f"source must be a str, bytes/bytearray or a raw wire ImageSource dict, not {source!r}")


def Image(
    source: ImageSourceSpec,
    *,
    id: Optional[str] = None,
    fit: "ImageFit" = "Contain",
    fallback_text: str = "",
    intrinsic_size: Optional[_Tuple[int, int]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """An `Image` leaf -- a preview thumbnail or a static picture, with no
    children and no events of its own (`quadraui::Image` is
    `non_interactive!`). `source` is a filesystem path, raw encoded bytes
    already read into memory, or an already-tagged wire `ImageSource`
    dict (`_image_source_wire`). `fit` is the CSS-`object-fit`-style
    mapping of the image's own pixels onto its target rect
    (`"Contain"`/`"Cover"`/`"Fill"`/`"None"`).

    `fallback_text` is painted in its place on every backend and every
    failure mode TUI can hit decoding real pixels (no `tui-images`
    feature, a terminal that hasn't confirmed Kitty-protocol graphics
    support, a real decode failure) -- it is what a forced-legacy
    terminal caps profile always renders instead of pixels, so it is
    worth setting even when the common case paints real graphics.
    `intrinsic_size` is the image's own `(width, height)` in pixels, if
    already known, so a backend can lay it out before it has decoded the
    bytes itself."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "source": _image_source_wire(source),
            "fit": fit,
            "fallback_text": fallback_text,
        }
        if intrinsic_size is not None:
            payload["intrinsic_size"] = list(intrinsic_size)
        return {"id": node_id, "image": payload}

    return _sized(Node("image", id, {}, {}, build), size, min, max)


def CommandCenter(
    *,
    id: Optional[str] = None,
    back_enabled: bool = False,
    forward_enabled: bool = False,
    search_label: str = "",
    on_back: Optional[Callable[[], None]] = None,
    on_forward: Optional[Callable[[], None]] = None,
    on_search: Optional[Callable[[], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `CommandCenter` strip: back/forward nav arrows plus a clickable
    search box. `on_back`/`on_forward` fire on a left press on the
    corresponding arrow while it is enabled; `on_search` on a press on the
    search box -- all three from the single `CommandCenterActivated` event
    the widget emits, keyed by `CommandCenterTarget`. `search_label` is the
    text shown inside the search box; an empty string hides it entirely."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        return {
            "id": node_id,
            "command_center": {
                "id": node_id,
                "back_enabled": back_enabled,
                "forward_enabled": forward_enabled,
                "search_label": search_label,
            },
        }

    callbacks = _callbacks(on_back=on_back, on_forward=on_forward, on_search=on_search)
    return _sized(Node("command_center", id, callbacks, {}, build), size, min, max)


def Palette(
    items: list["PaletteItemDescriptor"],
    *,
    id: Optional[str] = None,
    title: str = "",
    query: str = "",
    query_cursor: int = 0,
    selected_idx: int = 0,
    scroll_offset: int = 0,
    total_count: int = 0,
    has_focus: bool = False,
    show_query: bool = True,
    create_label: Optional[str] = None,
    preview: Optional["PalettePreviewDescriptor"] = None,
    mode: "PaletteMode" = "List",
    show_mode_badge: bool = True,
    on_query_change: Optional[Callable[[str], None]] = None,
    on_select: Optional[Callable[[int], None]] = None,
    on_confirm: Optional[Callable[[int], None]] = None,
    on_toggle_expand: Optional[Callable[[int, bool], None]] = None,
    on_close: Optional[Callable[[], None]] = None,
    on_key: Optional[Callable[[str, Dict[str, bool]], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `Palette`: a modal search-and-select overlay (command palette,
    quick-open, fuzzy finder). `on_query_change(value)` fires on
    `QueryChanged` (typing in the query row); `on_select(idx)` on
    `SelectionChanged` (keyboard/mouse moving the highlight);
    `on_confirm(idx)` on `ItemConfirmed` (Enter or double-click);
    `on_toggle_expand(idx, expanded)` on `ExpandToggled` (a tree item's
    expand arrow); `on_close()` on `Closed` (Escape, click outside);
    `on_key(key, modifiers)` on `KeyPressed` -- a key the palette itself did
    not consume while it held focus.

    The app owns filtering: re-score its own source against `query` each
    frame and pass the filtered, pre-scored `items` back in. `mode`
    (`"List"`/`"Input"`) switches between the default search+list behaviour
    and a free-text input where the item list is hidden and Enter is the
    host's to interpret."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "title": title,
            "query": query,
            "query_cursor": query_cursor,
            "items": items,
            "selected_idx": selected_idx,
            "scroll_offset": scroll_offset,
            "total_count": total_count,
            "has_focus": has_focus,
            "show_query": show_query,
            "mode": mode,
            "show_mode_badge": show_mode_badge,
        }
        if create_label is not None:
            payload["create_label"] = create_label
        if preview is not None:
            payload["preview"] = preview
        return {"id": node_id, "palette": payload}

    callbacks = _callbacks(
        on_query_change=on_query_change,
        on_select=on_select,
        on_confirm=on_confirm,
        on_toggle_expand=on_toggle_expand,
        on_close=on_close,
        on_key=on_key,
    )
    return _sized(Node("palette", id, callbacks, {}, build), size, min, max)


def Terminal(
    cells: list[list["TerminalCellDescriptor"]],
    *,
    id: Optional[str] = None,
    scrollbar: Optional["TerminalScrollbarDescriptor"] = None,
    on_select_start: Optional[Callable[[int, int], None]] = None,
    on_select_extend: Optional[Callable[[int, int], None]] = None,
    on_select_end: Optional[Callable[[], None]] = None,
    on_scroll: Optional[Callable[[int], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `Terminal`: a cell grid of already-styled `TerminalCell`s (no PTY
    of its own -- the app fills `cells` from whatever session it is
    driving). `on_select_start(row, col)`/`on_select_extend(row, col)`/
    `on_select_end()` track a mouse text-selection drag
    (`SelectStart`/`SelectExtend`/`SelectEnd`); `on_scroll(delta)` fires on
    a wheel notch (`Scroll`), positive scrolling toward live output,
    negative back into history. `KeyPressed` is never emitted by this
    widget -- keys bubble to the host unconsumed -- so there is no
    `on_key` here; read them off `App`'s own `on_event`/focus routing."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {"id": node_id, "cells": cells}
        if scrollbar is not None:
            payload["scrollbar"] = scrollbar
        return {"id": node_id, "terminal": payload}

    callbacks = _callbacks(
        on_select_start=on_select_start,
        on_select_extend=on_select_extend,
        on_select_end=on_select_end,
        on_scroll=on_scroll,
    )
    return _sized(Node("terminal", id, callbacks, {}, build), size, min, max)


def Chart(
    kind: "ChartKind",
    series: list["SeriesDescriptor"],
    *,
    id: Optional[str] = None,
    x_label: Optional[str] = None,
    y_label: Optional[str] = None,
    y_range: Optional[_Tuple[float, float]] = None,
    x_range: Optional[_Tuple[float, float]] = None,
    show_legend: bool = False,
    y_ticks: Optional[int] = None,
    x_ticks: Optional[int] = None,
    show_grid: bool = False,
    hovered_point: Optional[_Tuple[int, int]] = None,
    crosshair_x: Optional[float] = None,
    on_hover: Optional[Callable[[Optional[_Tuple[int, int]]], None]] = None,
    on_click: Optional[Callable[[], None]] = None,
    on_point_click: Optional[Callable[[int, int], None]] = None,
    on_legend_click: Optional[Callable[[int], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `Chart`. `on_hover(point)` fires on `DataPointHovered` (`point` is
    `(series_idx, data_idx)`, or `None` once the pointer leaves every
    point's snap radius) -- write it back onto `hovered_point` to paint the
    hover marker. `on_click()` fires on `Clicked` (the chart body, away
    from a point); `on_point_click(series_idx, data_idx)` on
    `DataPointClicked`; `on_legend_click(series_idx)` on `LegendClicked`.
    `kind` is `"Sparkline"`/`"Line"`/`"Bar"`/`"BarGrouped"`; `y_range`/
    `x_range` fix the axes, `None` auto-deriving from the data."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "kind": kind,
            "series": series,
            "show_legend": show_legend,
            "show_grid": show_grid,
        }
        if x_label is not None:
            payload["x_label"] = x_label
        if y_label is not None:
            payload["y_label"] = y_label
        if y_range is not None:
            payload["y_range"] = list(y_range)
        if x_range is not None:
            payload["x_range"] = list(x_range)
        if y_ticks is not None:
            payload["y_ticks"] = y_ticks
        if x_ticks is not None:
            payload["x_ticks"] = x_ticks
        if hovered_point is not None:
            payload["hovered_point"] = list(hovered_point)
        if crosshair_x is not None:
            payload["crosshair_x"] = crosshair_x
        return {"id": node_id, "chart": payload}

    callbacks = _callbacks(
        on_hover=on_hover,
        on_click=on_click,
        on_point_click=on_point_click,
        on_legend_click=on_legend_click,
    )
    return _sized(Node("chart", id, callbacks, {}, build), size, min, max)


def DiffView(
    left: str,
    right: str,
    hunks: list["DiffHunkDescriptor"],
    *,
    id: Optional[str] = None,
    left_label: Optional[str] = None,
    right_label: Optional[str] = None,
    mode: "DiffMode" = "SideBySide",
    editability: "DiffEditability" = "ReadOnly",
    scroll_offset: int = 0,
    focused_pane: "DiffPane" = "Left",
    has_focus: bool = False,
    on_scroll: Optional[Callable[[int], None]] = None,
    on_pane_focus: Optional[Callable[[str], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `DiffView`: a two-pane side-by-side (or unified) diff. The app
    computes `hunks` itself (`quadraui.diff.compute_hunks(left, right)` --
    this primitive never recomputes a diff) and passes them straight
    through, alongside the same `left`/`right` text they were computed
    from. `on_scroll(scroll_offset)` fires on `Scrolled` (a wheel notch or
    PageUp/PageDown, already clamped); `on_pane_focus(pane)` on
    `PaneFocused` (`"Left"`/`"Right"`, Tab or a click moving keyboard
    focus in side-by-side mode) -- write both back onto `scroll_offset`/
    `focused_pane` to keep the widget's state in sync."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "left": left,
            "right": right,
            "hunks": hunks,
            "mode": mode,
            "editability": editability,
            "scroll_offset": scroll_offset,
            "focused_pane": focused_pane,
            "has_focus": has_focus,
        }
        if left_label is not None:
            payload["left_label"] = left_label
        if right_label is not None:
            payload["right_label"] = right_label
        return {"id": node_id, "diff_view": payload}

    callbacks = _callbacks(on_scroll=on_scroll, on_pane_focus=on_pane_focus)
    return _sized(Node("diff_view", id, callbacks, {}, build), size, min, max)


def Progress(
    value: Optional[float] = None,
    *,
    id: Optional[str] = None,
    label: str = "",
    frame_idx: int = 0,
    cancellable: bool = False,
    accent: Optional["Color"] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `ProgressBar` -- a determinate (`value` set, clamped `0.0..=1.0`)
    or indeterminate (`value=None`, animated through `frame_idx`) progress
    indicator, with no events of its own (`quadraui::ProgressBar` is
    `non_interactive!`): advance `frame_idx` yourself (e.g. from
    `App`'s `on_tick`) for the indeterminate sliding-fill animation.
    `cancellable=True` paints a trailing cancel affordance; there is no
    typed callback for it yet since the primitive reports no click event --
    route a click some other way (e.g. a `Button` beside it) until it does."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        payload: Dict[str, Any] = {
            "id": node_id,
            "label": label,
            "frame_idx": frame_idx,
            "cancellable": cancellable,
        }
        if value is not None:
            payload["value"] = value
        if accent is not None:
            payload["accent"] = accent
        return {"id": node_id, "progress": payload}

    return _sized(Node("progress", id, {}, {}, build), size, min, max)


class ChatModel:
    """The state of one `Chat`. A chat is controlled: it paints exactly the
    fields it is sent, and each gesture (typing, scrolling, folding a turn,
    moving focus) comes back as an event the app has to store. A `ChatModel`
    holds those fields and stores the events for you -- `Chat` wires its
    write-back events to `ChatModel.apply` -- so the app only keeps the model,
    changes what it owns (`transcript`, `busy`, `status`) and reacts to
    `on_submit`/`on_stop`.

    Storing an event runs the library's own `Chat::apply` (`chat_apply`), not
    a copy of it. `fields` is the descriptor without its `id`; change it
    directly."""

    def __init__(self, **fields: Any) -> None:
        self.fields: Dict[str, Any] = dict(fields)

    def apply(self, event: "ChatEvent") -> None:
        """Stores one event the chat reported; the semantic ones (`Submit`,
        `Cancelled`, ...) change nothing."""
        from quadraui._quadraui import chat_apply

        applied = dict(chat_apply({"id": "", **self.fields}, event))
        applied.pop("id", None)
        self.fields = applied

    def push_turn(self, role: "ChatRole", text: Union[str, "StyledText"]) -> None:
        """Appends a turn. A string is plain text; pass a `StyledText` for
        styled spans."""
        styled = {"spans": [{"text": text, "fg": None, "bg": None}]} if isinstance(text, str) else text
        self.fields["transcript"] = [*self.fields.get("transcript", ()), {"role": role, "text": styled}]

    @property
    def input_text(self) -> str:
        """The input buffer as one string, `\\n` between lines."""
        return "\n".join(self.fields.get("input_lines", [""]))

    def clear_input(self) -> None:
        """Empties the input and puts the caret at its start -- what an app
        does after a `Submit`."""
        self.fields["input_lines"] = [""]
        self.fields["input_cursor"] = (0, 0)
        self.fields["input_anchor"] = None
        self.fields["input_scroll_offset"] = 0


def Chat(
    model: ChatModel,
    *,
    id: Optional[str] = None,
    on_submit: Optional[Callable[[str], None]] = None,
    on_stop: Optional[Callable[[], None]] = None,
    on_cancel: Optional[Callable[[], None]] = None,
    on_key: Optional[Callable[[str, Dict[str, bool]], None]] = None,
    on_turn_click: Optional[Callable[[int, int], None]] = None,
    on_change: Optional[Callable[["ChatEvent"], None]] = None,
    size: "SizeSpec" = None,
    min: Optional[float] = None,
    max: Optional[float] = None,
) -> Node:
    """A `Chat` -- a status strip, a scrollable transcript and a multi-line
    composer with a Send/Stop button, as one widget. `model` holds its state
    (`ChatModel`); the widget's own write-back events are stored on it before
    any `on_change` runs. Give the chat a fixed `id` when more than one is on
    screen.

    `on_submit(text)` fires with the whole input (lines joined by `\\n`); the
    app appends it to the transcript and calls `model.clear_input()`.
    `on_stop()` fires when Stop is clicked while `busy`, `on_cancel()` on Esc,
    `on_key(key, modifiers)` for a key the chat did not consume, and
    `on_turn_click(turn_idx, row_in_turn)` for a click on a transcript turn
    (row 0 is the role header)."""

    def build(node_id: str, _children: Dict[str, Any]) -> Dict[str, Any]:
        return {"id": node_id, "chat": {**model.fields, "id": node_id}}

    def on_chat_state(event: "ChatEvent") -> None:
        model.apply(event)
        if on_change is not None:
            on_change(event)

    callbacks = _callbacks(
        on_submit=on_submit,
        on_stop=on_stop,
        on_cancel=on_cancel,
        on_key=on_key,
        on_turn_click=on_turn_click,
        on_chat_state=on_chat_state,
    )
    return _sized(Node("chat", id, callbacks, {}, build), size, min, max)
