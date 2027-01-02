"""`App`: wraps a `QuiApp` so `view()` returns `Node`/`Component` trees
instead of raw wire dicts, and event dispatch goes through the `on_*`
callbacks those trees carried on their last render instead of one big
`handle(event)` switch.

Walking the tree (`_walk`) does three things in the same pass: resolves
every `Node`'s wire id (explicit `id=`, or a stable auto-id derived from
the node's position in the tree -- see `_auto_id`), expands every
`Component` into whatever its own `view(state)` returns (creating that
component's state slot from `initial_state()` the first time its
`key`/position is seen, and threading the *same* dict back in on every
later render), gives every `Widget` the same kind of slot keyed by its
class and wire id (seeded from the `state=` it was built with the first
time that id is seen), and records each node's `callbacks` into a fresh
id -> {event_name: callable} registry. `App._handle` looks a dispatched
event's own widget id up in that registry (rebuilt by the render this
event's own `step()` just triggered) and calls whichever callback matches
the event's shape -- see `_CONTAINER_EVENT_MAP` for the event-shape ->
callback-name table, `_FORM_FIELD_EVENT_MAP` for the `Form`-field/
standalone-leaf equivalent (looked up by the *payload's* own id rather
than the event's outer one -- see its own doc for why), and `Button`'s
own doc for why its `on_click` needs its own two-path dispatch instead of
a table entry. `App._render` swaps
in only the component-state keys seen during that same pass, so a
component that stops being rendered (a closed tab, a removed list row)
drops its state slot instead of leaving it behind for a future, unrelated
component to inherit.

A callback mutating app/component state needs no explicit "please
redraw" call: `QuiApp` already repaints once per `step()` whenever a
render callback is registered (see `QuiApp`'s own module doc), so the
mutation a callback makes is already visible by the time that same
`step()` returns. An `async def` `on_*` callback is the one exception:
every dispatch site above calls it through `App._invoke_callback`, which
schedules its coroutine instead of running it to completion inline, so a
mutation it makes after its own `await` renders only once that task
finishes and something steps again -- `App.drain` in a headless test, or
the next wake a live `run`/`run_async` session observes.
"""

from __future__ import annotations

import asyncio
import inspect
import time
from typing import Any, Callable, Dict, List, Mapping, Optional, Sequence, Tuple, Union, cast

from . import hot_reload as _hr
from .component import Component
from .nodes import Node, _menu_views_var
from .widget import Widget

__all__ = ["App", "WIRE_VERSION", "key_name"]


# The `User` payload `App.quit()` posts when it is called outside a dispatch,
# so the next step's handler call sees it and ends the run.
QUIT_WAKE = "quadraui.app:quit"


# The `User` payload `App._arm_tick_wake` schedules through `self._waker.post_after`
# to get `_tick` called again at exactly the next due `tick_interval` boundary,
# rather than waiting for `AppLogic::tick`'s own idle-poll fallback (see
# `DEFAULT_TICK_INTERVAL`'s own doc) or whichever native-event batch happens
# to arrive first. `_handle_event` recognizes and swallows it the same way it
# already does `QUIT_WAKE`/`_hr.HOT_RELOAD_WAKE` -- it carries no payload of
# its own; the step it triggers calls `_tick` again regardless.
TICK_WAKE = "quadraui.app:tick_wake"


# `App.__init__`'s own `tick_interval` default (seconds): how often `on_tick`
# actually runs. `QuiApp.set_tick_handler`'s underlying `AppLogic::tick` fires
# far more often than this -- after every native-event batch, and at most
# once per `quadraui::runtime::IDLE_POLL_CEILING` (250ms) while idle, neither
# of which lands anywhere near a sub-250ms `tick_interval` on its own -- so
# `App._tick` both throttles those extra wakes down to this cadence and, via
# `_arm_tick_wake`, schedules a `TICK_WAKE` through `self._waker.post_after`
# for the next due boundary, the Python-level stand-in for
# `Reaction::RedrawAfter`/`Backend::request_frame_in` (neither reachable from
# here -- see `QuiAppWaker.post_after`'s own doc) that keeps a live
# `run_tui()`/`run_native()` session on cadence instead of only the idle-poll
# fallback's coarser one.
DEFAULT_TICK_INTERVAL = 0.1


# `App.show_dialog`'s own fixed `layout_dialog` chrome id (passed as the
# `dialog.id` wire key) and `_walk` path prefix: there is only ever one
# `show_dialog`-opened dialog at a time (the same single-slot contract
# `confirm`/`alert` already document), so a fixed id/path, rather than one
# derived per call, is enough to keep every render's re-walk of
# `App._dialog_content` resolving the same node ids as the original
# `show_overlay` call that painted it. Dismissing it (`close_dialog`) uses
# the `"layout_dialog"` *kind* sentinel instead -- `dismiss_overlay`'s own
# id vocabulary is the six fixed per-kind sentinels for every content-free
# overlay kind, not a popover's/layout-dialog's own chrome id (that id is
# only `show_overlay`'s *return* value, for a caller that wants to tell
# two of its own popovers apart -- not meaningful here, with only one
# `show_dialog` dialog ever open at a time).
_DIALOG_ID = "dialog:app"
_DIALOG_KIND = "layout_dialog"
_DIALOG_PATH: Tuple[Any, ...] = ("dialog",)


# Mirrors `quadraui_binding_core::WIRE_VERSION` -- every tree
# this layer renders carries it as a `"wire_version"` sibling key (see
# `_render_once`), so the host's own version gate
# (`quadraui_binding_core::wire::check_wire_version`) applies to a typed-layer
# tree exactly the way it already does to a hand-built wire dict passed to
# `QuiApp.set_render` directly. This constant has no runtime link to the Rust
# one (the Python package can't read a Rust crate constant at import time),
# so it needs a matching bump by hand if that constant ever changes.
WIRE_VERSION = 1


def _auto_id(path: Tuple[Any, ...]) -> str:
    """A stable id for a `Node` that didn't give its own: deterministic for
    a given structural position, as long as the shape of the tree above it
    (how many siblings, which slot names) doesn't change between renders --
    the same assumption a list index or dict key relies on anywhere else."""
    return "auto:" + ".".join(str(part) for part in path)


def _type_key(value: Any) -> str:
    """The type half of a component's or widget's state key: the class's
    qualified name rather than the class object, so the class a hot reload
    replaces still maps to the state slot its predecessor filled."""
    cls = type(value)
    return f"{cls.__module__}.{cls.__qualname__}"


def _walk(
    value: Any,
    path: Tuple[Any, ...],
    registry: Dict[str, Dict[str, Callable[..., None]]],
    old_states: Dict[Any, Dict[str, Any]],
    new_states: Dict[Any, Dict[str, Any]],
    migrate: bool = False,
) -> Any:
    if value is None:
        return None
    if isinstance(value, list):
        return [_walk(item, path + (i,), registry, old_states, new_states, migrate) for i, item in enumerate(value)]
    if isinstance(value, Component):
        state_key = (_type_key(value), value.key if value.key is not None else path)
        state = new_states.get(state_key)
        if state is None:
            state = old_states.get(state_key)
            if state is None:
                state = value.initial_state()
            elif migrate:
                state = value.migrate_state(state)
            new_states[state_key] = state
        child = value.view(state)
        return _walk(child, path + ("component",), registry, old_states, new_states, migrate)
    if isinstance(value, Node):
        node_id = value.id if value.id is not None else _auto_id(path)
        if isinstance(value, Widget):
            widget_key = ("widget", _type_key(value), node_id)
            state = new_states.get(widget_key)
            if state is None:
                state = old_states.get(widget_key)
                if state is None:
                    state = value.state
                new_states[widget_key] = state
            value.state = state
        children_wire = {
            slot: _walk(child, path + (slot,), registry, old_states, new_states, migrate)
            for slot, child in value.children.items()
        }
        if value.callbacks:
            registry[node_id] = value.callbacks
        if value.extra_callbacks is not None:
            for extra_id, extra_cb in value.extra_callbacks(node_id).items():
                if extra_cb:
                    registry[extra_id] = extra_cb
        wire = value.build(node_id, children_wire)
        return {**wire, **value.layout} if value.layout else wire
    if isinstance(value, dict):
        return value
    raise TypeError(f"not a renderable node: {value!r}")


def _raw_key_name(key: Any) -> Optional[str]:
    """Canonical name of a raw `Key`: a plain top-level `KeyPressed` carries
    a tagged dict (`{"Named": "Down"}`/`{"Char": "o"}`/`{"Named": {"F": 2}}`);
    a focus-scoped leaf event carries the already-stringified name. Both
    collapse to the name (a function key becomes `"F2"`)."""
    if isinstance(key, str):
        return key
    if not isinstance(key, dict):
        return None
    char = key.get("Char")
    if char is not None:
        return str(char)
    named = key.get("Named")
    if named is None:
        return None
    if isinstance(named, dict):
        return f"F{named['F']}"
    return str(named)


def key_name(event: Any) -> Optional[str]:
    """The canonical key name out of a key event in any shape a backend
    delivers one: a plain top-level `KeyPressed`, or a focus-scoped
    `{"<Tree/List/TabBar/...>": [id, {"KeyPressed": ...}]}` -- the focus
    manager rewrites a focused leaf's own keys into that shape before this
    layer ever sees them. Returns `None` for anything else, including a
    bare-string event (`isinstance(event, str)`)."""
    if not isinstance(event, dict):
        return None
    if "KeyPressed" in event:
        return _raw_key_name(event["KeyPressed"]["key"])
    for inner in event.values():
        if isinstance(inner, (list, tuple)) and len(inner) == 2:
            _widget_id, activation = inner
            if isinstance(activation, dict) and "KeyPressed" in activation:
                return _raw_key_name(activation["KeyPressed"]["key"])
    return None


def _key_pressed(event: Any) -> Tuple[Optional[Dict[str, Any]], bool]:
    """The `KeyPressed` payload out of a key event in either shape `key_name`
    accepts, and whether it arrived bare (`True`) or focus-scoped inside a
    focused widget's own event (`False`). `(None, False)` for anything else."""
    if not isinstance(event, dict):
        return None, False
    if "KeyPressed" in event:
        return event["KeyPressed"], True
    for inner in event.values():
        if isinstance(inner, (list, tuple)) and len(inner) == 2:
            activation = inner[1]
            if isinstance(activation, dict) and "KeyPressed" in activation:
                return activation["KeyPressed"], False
    return None, False


def _is_quit_key(event: Any) -> bool:
    """Ctrl-C in any key shape that reaches the app (a focused text field
    consumes it, so it never arrives); `q` or Escape only as a bare `KeyPressed`,
    which no focused widget claimed (a focused widget's keys arrive wrapped
    in its own event, and a focused text field turns `q` into an edit)."""
    payload, bare = _key_pressed(event)
    if payload is None:
        return False
    name = _raw_key_name(payload.get("key"))
    modifiers = payload.get("modifiers") or {}
    if modifiers.get("ctrl") and name in ("c", "C"):
        return True
    if not bare or any(modifiers.get(m) for m in ("ctrl", "alt", "cmd")):
        return False
    return name in ("q", "Escape")


_ACTIVATE_KEY_NAMES = ("Enter", " ")


def _is_activate_key(name: Optional[str]) -> bool:
    return name in _ACTIVATE_KEY_NAMES


def _accepts_positional_ctx(fn: Callable[..., Any]) -> bool:
    """Whether `fn` -- an app's own `view` callback -- can take a `ctx`
    argument positionally: `True` for `def view(ctx):`/`def view(ctx=None):`/
    `def view(*args):`, `False` for the original zero-argument `def view():`
    shape every pre-#2613 script still uses (and still works unchanged,
    since `_render_once` below only passes `ctx` when this reports `True`).

    Checked via `inspect.Signature.bind_partial`, not a bare parameter
    count, so `def view(**kwargs):` (one parameter, but not a positional
    one) still reports `False` rather than being handed `ctx` it has no
    slot for. A callable `inspect.signature` can't introspect (some
    C-implemented callables) also reports `False` -- the same "call with
    no arguments" default every pre-#2613 script already relies on."""
    try:
        inspect.signature(fn).bind_partial(None)
        return True
    except (TypeError, ValueError):
        return False


def _bindable_prefix_len(fn: Callable[..., Any], args: Tuple[Any, ...]) -> int:
    """How many of `args`, taken as a positional prefix, `fn`'s own
    signature can bind -- for a callback whose wire event grew a new
    trailing argument (`ToolbarEvent::MenuRequested`'s own `rect`): an
    `on_menu(id)` callback written before `rect` existed still binds
    with just its first argument, while `on_menu(id, rect)` gets both.
    Tries the full length first and shortens only if that overflows
    `fn`'s own positional parameters, so a callback that *does* accept
    every argument (`def on_menu(*args)`, or the new two-argument form)
    always gets all of them.

    Falls back to `len(args)` (pass everything) when the signature
    can't be introspected -- the same default `_accepts_positional_ctx`
    uses for a callable it can't inspect either."""
    try:
        sig = inspect.signature(fn)
    except (TypeError, ValueError):
        return len(args)
    for n in range(len(args), -1, -1):
        try:
            sig.bind_partial(*args[:n])
            return n
        except TypeError:
            continue
    return 0


# Maps a container-event wrapper's own key (`event["Tree"]`, `event["DataTable"]`,
# ...) to {variant_name: (callback_name, args_from_payload)} -- the shape
# every typed leaf node constructor's own `on_*` keyword documents. A unit
# variant with no payload (`Breadcrumbs`' own `"EditRequested"`) arrives as
# a bare string rather than a one-key dict; `args_from_payload` for one of
# those is still called, with an empty dict, so every entry has the same
# shape regardless of which form its variant takes on the wire.
_CONTAINER_EVENT_MAP: Dict[str, Dict[str, Tuple[str, Callable[[Dict[str, Any]], Tuple[Any, ...]]]]] = {
    "Tree": {
        "RowClicked": ("on_click", lambda p: (p["path"], p["button"])),
        "RowToggleExpand": ("on_toggle_expand", lambda p: (p["path"],)),
        "RowDoubleClicked": ("on_activate", lambda p: (p["path"],)),
        "SelectionChanged": ("on_select", lambda p: (p["path"],)),
        "SelectionSet": ("on_selection", lambda p: (p["paths"],)),
        "ContextMenuRequested": ("on_context_menu", lambda p: (p["path"], p["position"])),
        "ScrollChanged": ("on_scroll", lambda p: (p["scroll_offset"],)),
        "RowAction": ("on_row_action", lambda p: (p["path"], p["action_id"])),
    },
    "DataTable": {
        # `RowDoubleClicked`/`RowActivated`/`ContextMenuRequested`/
        # `RowClicked` are dispatched by `_dispatch`'s own `DataTable`
        # block above this map, not here -- each needs a `col` trailing
        # argument gated by `_bindable_prefix_len`, which this map's
        # fixed-arity `extract_args` can't express.
        "RowSelected": ("on_select", lambda p: (p["idx"],)),
        "HeaderClicked": ("on_header_click", lambda p: (p["col"],)),
        "ColumnResized": ("on_column_resized", lambda p: (p["col"], p["overrides"])),
        "SelectionSet": ("on_selection", lambda p: (p["indices"],)),
        "HeaderContextMenuRequested": ("on_header_context_menu", lambda p: (p["col"], p["position"])),
        "ScrollChanged": ("on_scroll", lambda p: (p["scroll_offset"],)),
        # Left/Right moved the keyboard's column cursor, or a press
        # landed on a different column than it was last on -- see
        # `DataTable::focus_column` on the Rust side.
        "ColumnFocused": ("on_column_focus", lambda p: (p["col"],)),
    },
    "List": {
        "SelectionChanged": ("on_select", lambda p: (p["idx"],)),
        "ItemDoubleClicked": ("on_activate", lambda p: (p["idx"],)),
        "ItemActivated": ("on_activate", lambda p: (p["idx"],)),
        "SelectionSet": ("on_selection", lambda p: (p["indices"],)),
        "ContextMenuRequested": ("on_context_menu", lambda p: (p["idx"], p["position"])),
        "ItemClicked": ("on_click", lambda p: (p["idx"], p["button"])),
    },
    "TreeTableController": {
        "RowSelected": ("on_select", lambda p: (p["id"],)),
        "RowActivated": ("on_activate", lambda p: (p["id"],)),
        "ToggleExpand": ("on_toggle_expand", lambda p: (p["id"], p["expand"])),
        "ChildrenRequested": ("on_children_requested", lambda p: (p["id"],)),
        "ChildrenWindowRequested": (
            "on_children_window_requested",
            lambda p: (p["id"], p["start"], p["count"]),
        ),
        "SortChanged": ("on_header_click", lambda p: (p["col"],)),
        "SelectionSet": ("on_selection", lambda p: (p["ids"],)),
        "ContextMenuRequested": ("on_context_menu", lambda p: (p["id"], p["position"])),
        "ColumnResized": ("on_column_resized", lambda p: (p["col"], p["overrides"])),
        "HeaderContextMenuRequested": ("on_header_context_menu", lambda p: (p["col"], p["position"])),
        "ScrollChanged": ("on_scroll", lambda p: (p["scroll_offset"],)),
    },
    "IconGrid": {
        "SelectionChanged": ("on_select", lambda p: (p["idx"],)),
        "ItemActivated": ("on_activate", lambda p: (p["idx"],)),
        "ContextMenuRequested": ("on_context_menu", lambda p: (p["idx"], p["position"])),
    },
    "TabBar": {
        "TabClosed": ("on_close", lambda p: (p["index"],)),
        "TabActivated": ("on_activate", lambda p: (p["index"],)),
        "TabReordered": ("on_reorder", lambda p: (p["from_index"], p["to_index"])),
        "ButtonClicked": ("on_button_click", lambda p: (p["id"],)),
        "ContextMenuRequested": ("on_context_menu", lambda p: (p["index"], p["position"])),
        "TabMiddleClicked": ("on_middle_click", lambda p: (p["index"],)),
    },
    "Workspace": {
        "Opened": ("on_open", lambda p: (p["id"], p["index"])),
        "Activated": ("on_activate", lambda p: (p["id"], p["index"])),
        "Closed": ("on_close", lambda p: (p["id"], p["index"])),
        "Reordered": ("on_reorder", lambda p: (p["id"], p["from"], p["to"])),
        "Promoted": ("on_promote", lambda p: (p["id"],)),
    },
    # `MenuRequested`/`OverflowRequested` aren't here: `rect` is a new
    # trailing argument on an existing callback shape, so `_dispatch`
    # special-cases both below (`_bindable_prefix_len`) rather than
    # going through this map's fixed-arity `extract_args`.
    "Toolbar": {
        "ButtonClicked": ("on_click", lambda p: (p["id"], p["is_active"])),
        "GroupSelected": ("on_group_select", lambda p: (p["group"], p["id"])),
    },
    "Chat": {
        "Submit": ("on_submit", lambda p: (p["text"],)),
        "StopRequested": ("on_stop", lambda _p: ()),
        "Cancelled": ("on_cancel", lambda _p: ()),
        "KeyPressed": ("on_key", lambda p: (p["key"], p["modifiers"])),
        "TurnClicked": ("on_turn_click", lambda p: (p["turn_idx"], p["row_in_turn"])),
        "InputChanged": ("on_chat_state", lambda p: ({"InputChanged": p},)),
        "TranscriptScrolled": ("on_chat_state", lambda p: ({"TranscriptScrolled": p},)),
        "FocusedTurnChanged": ("on_chat_state", lambda p: ({"FocusedTurnChanged": p},)),
        "TurnCollapsed": ("on_chat_state", lambda p: ({"TurnCollapsed": p},)),
    },
    "Breadcrumbs": {
        "CrumbClicked": ("on_click", lambda p: (p["index"],)),
        "EditRequested": ("on_edit_request", lambda _p: ()),
        "CrumbMenuRequested": ("on_crumb_menu", lambda p: (p["index"], p["position"])),
    },
    "StatusBar": {
        "SegmentClicked": ("on_segment_click", lambda p: (p["id"],)),
    },
    "CellGrid": {
        "Navigated": (
            "on_navigate",
            lambda p: (p["cursor"], p.get("selection_anchor"), p["row_scroll"], p["col_scroll"]),
        ),
        "CursorMoved": ("on_cursor_move", lambda p: (p["row"], p["col"])),
        "CellsRequested": (
            "on_cells_requested",
            lambda p: (p["row_start"], p["col_start"], p["rows"], p["cols"]),
        ),
        "CellEditRequested": ("on_edit_request", lambda p: (p["row"], p["col"])),
        "CellEditStarted": ("on_edit_start", lambda p: (p["row"], p["col"], p["edit"])),
        "CellEditChanged": ("on_edit_change", lambda p: (p["row"], p["col"], p["edit"])),
        "CellEditCommitted": ("on_edit_commit", lambda p: (p["row"], p["col"], p["text"])),
        "CellEditCancelled": ("on_edit_cancel", lambda p: (p["row"], p["col"])),
        "CellToggled": ("on_toggle", lambda p: (p["row"], p["col"], p["checked"])),
        "CellClicked": ("on_cell_click", lambda p: (p["row"], p["col"], p["button"])),
    },
    "Palette": {
        "QueryChanged": ("on_query_change", lambda p: (p["value"],)),
        "SelectionChanged": ("on_select", lambda p: (p["idx"],)),
        "ItemConfirmed": ("on_confirm", lambda p: (p["idx"],)),
        "ExpandToggled": ("on_toggle_expand", lambda p: (p["idx"], p["expanded"])),
        "Closed": ("on_close", lambda _p: ()),
        "KeyPressed": ("on_key", lambda p: (p["key"], p["modifiers"])),
    },
    "Terminal": {
        "SelectStart": ("on_select_start", lambda p: (p["row"], p["col"])),
        "SelectExtend": ("on_select_extend", lambda p: (p["row"], p["col"])),
        "SelectEnd": ("on_select_end", lambda _p: ()),
        "Scroll": ("on_scroll", lambda p: (p["delta"],)),
    },
    "Chart": {
        "DataPointHovered": ("on_hover", lambda p: (p.get("point"),)),
        "Clicked": ("on_click", lambda _p: ()),
        "DataPointClicked": ("on_point_click", lambda p: (p["series_idx"], p["data_idx"])),
        "LegendClicked": ("on_legend_click", lambda p: (p["series_idx"],)),
    },
    "DiffView": {
        "Scrolled": ("on_scroll", lambda p: (p["scroll_offset"],)),
        "PaneFocused": ("on_pane_focus", lambda p: (p["pane"],)),
    },
    # `Body` isn't here -- its payload is itself a full `UiEvent`, not a
    # fixed-arity argument tuple, so `_dispatch` special-cases it (right
    # before this map's own loop) by recursing into `_dispatch` with that
    # inner event instead.
    "MultiSectionView": {
        "HeaderActivated": ("on_header_activate", lambda p: (p["section"], p["hit"])),
        "CollapseChanged": ("on_collapse", lambda p: (p["section"], p["collapsed"])),
        "SectionResized": (
            "on_resize",
            lambda p: (p["above"], p["above_size"], p["below"], p["below_size"]),
        ),
        "ScrollChanged": ("on_scroll", lambda p: (p.get("section"), p["offset"])),
        "AuxActivated": ("on_aux_activate", lambda p: (p["section"], p["hit"])),
        "AuxInputChanged": ("on_aux_change", lambda p: (p["section"], p["text"], p["caret"])),
        "AuxInputSubmitted": ("on_aux_submit", lambda p: (p["section"], p["text"])),
    },
}


# Maps a `CommandCenterTarget` (the flat `{"CommandCenterActivated":
# {"widget": .., "target": ..}}` event's own `target`) to the callback name
# `CommandCenter`'s own `on_back`/`on_forward`/`on_search` keyword
# documents -- see `_dispatch`'s own handling, right beside the
# `ButtonActivated` case this event shape otherwise matches (flat, not
# wrapped under a container key, since `UiEvent::CommandCenterActivated`
# carries no sub-event enum of its own to key `_CONTAINER_EVENT_MAP` by).
_COMMAND_CENTER_TARGET_CALLBACK: Dict[str, str] = {
    "Back": "on_back",
    "Forward": "on_forward",
    "Search": "on_search",
}


# Maps a `FormEvent` variant name (the `{"Form": [widget_id, {<variant>:
# <payload>}]}` activation's own key) to (callback_name, args_from_payload)
# -- the shape every typed field builder's own `on_change`/`on_submit`
# keyword documents, and the one every standalone leaf that reuses this
# event shape (`Checkbox`, `Slider`, `Select`, `Password`, `TextArea`,
# `ComboBox` -- see `quadraui_binding_core::extra_paint`'s own doc) shares
# with it.
#
# Unlike `_CONTAINER_EVENT_MAP`, which is keyed by the event's own wrapper
# id (one widget per event), this is looked up by the *payload's* own
# `id` -- a `Form`-embedded field's own id, never the wrapping `Form`'s
# (see `quadraui::primitives::form::FormEvent`'s own doc: the event's
# `id` is the field's; `UiEvent::Form`'s own outer id is the `Form`'s). A
# standalone leaf's payload id and its event's outer id are the same
# value, so this lookup is correct for both shapes without needing to
# know which one it's looking at.
#
# `ComboBox` is a controlled component (see its own doc in `nodes.py`):
# every one of its four `FormEvent` variants, including
# `ComboBoxHighlightChanged` (Up/Down moving the dropdown cursor), maps to
# a callback here, and the app must apply each one back onto the keyword
# arguments it passed for the box to do anything past the first
# keystroke.
_FORM_FIELD_EVENT_MAP: Dict[str, Tuple[str, Callable[[Dict[str, Any]], Tuple[Any, ...]]]] = {
    "ToggleChanged": ("on_change", lambda p: (p["value"],)),
    "TextInputChanged": ("on_change", lambda p: (p["value"],)),
    "TextInputCommitted": ("on_submit", lambda p: (p["value"],)),
    "SliderChanged": ("on_change", lambda p: (p["value"],)),
    "DropdownChanged": ("on_change", lambda p: (p["selected_idx"],)),
    "ComboBoxTextChanged": ("on_text_change", lambda p: (p["value"],)),
    "ComboBoxHighlightChanged": ("on_highlight_change", lambda p: (p["index"],)),
    "ComboBoxCommitted": ("on_commit", lambda p: (p["value"],)),
    "ComboBoxCancelled": ("on_cancel", lambda _p: ()),
    "NumberChanged": ("on_change", lambda p: (p["value"],)),
    "RadioChanged": ("on_change", lambda p: (p["selected"],)),
}


def _stamp_version(wire: Any) -> Any:
    if isinstance(wire, dict) and "wire_version" not in wire:
        return {**wire, "wire_version": WIRE_VERSION}
    return wire


class App:
    """A `QuiApp` driven by a `view()` callback returning `Node`/`Component`
    trees, with events dispatched to the `on_*` callbacks those trees
    carried on their last render rather than a hand-written `handle`.

    `width`/`height` are the cell grid a headless run (a test, `step()`,
    `screen()`) renders into, 80x24 by default; `run_tui()` and
    `run_native()` size to the real terminal or window instead.

    `on_event`, if given, is still called for every event this layer's own
    dispatch doesn't claim (a global key, an unrecognized shape, ...) --
    the escape hatch a keyboard-driven app (arrow keys moving a cursor with
    no single widget "owning" them) still needs; see `key_name` for
    pulling a key name out of whatever shape it arrived in.

    `quit()` ends the run from anywhere: a node callback, `on_event`, an
    `async` task, or top-level code. `q` or Escape quit unless the focused
    widget takes the key, and Ctrl-C quits unless a focused text field
    takes it (a list that reports Ctrl-C still quits); `on_event` sees those keys
    first and keeps the app running by returning `True`. Pass
    `quit_keys=False` to turn the default quit keys off.

    `strict` and `on_unknown_key` set the underlying `QuiApp`'s
    unknown-optional-wire-key policy for every `view()` render -- see
    `QuiApp.set_strict`/`QuiApp.set_on_unknown_key` for the full contract.
    Both can also be changed later, after construction, by calling
    `app.qui.set_strict(...)`/`app.qui.set_on_unknown_key(...)` directly.

    `confirm`/`alert` wrap `show_overlay("message_dialog", ...)` +
    `MessageDialogResolved` into a single call that reports the clicked
    button's id back to the caller, either through an `on_resolve` callback
    (sync or `async def`) or, when `on_resolve` is omitted, an awaitable
    future -- see `confirm`'s own doc for the full contract. `show_dialog`
    is their counterpart for an arbitrary `Node`/`Component` tree instead
    of a fixed message: it wraps `show_overlay("layout_dialog", ...)`,
    reporting a chrome button's id back through `on_close` the same way
    `confirm`'s `on_resolve` does -- see its own doc.

    `view` may declare an optional `ctx` parameter (`def view(ctx):` or
    `def view(ctx=None):`) to receive this frame's `quadraui.RenderCtx` --
    real text measurement (`ctx.measure_text`/`ctx.line_height`/
    `ctx.char_width`), the cell-grid-vs-pixel surface facts
    (`ctx.cell_grid`/`ctx.scale`), and read-only theme/style token lookup
    by name (`ctx.theme_token`/`ctx.style_token`), answered by whichever
    live backend is painting this frame -- the same capabilities a Rust
    widget gets through its own `Backend` parameter. A `view()` that keeps
    the original zero-argument shape is called exactly as before; only one
    that actually declares a slot for it receives `ctx` -- see
    `_accepts_positional_ctx`'s own doc.

    `on_tick`, if given, runs on the main thread -- between frames, never
    overlapping a node callback's own dispatch -- at most once every
    `tick_interval` seconds (default `DEFAULT_TICK_INTERVAL`, 100ms); a
    mutation it makes is already visible by the time it returns, the same
    "no explicit redraw call needed" guarantee any other callback here gets,
    since this always runs with a render callback registered (see
    `reaction_for_callback`'s doc on the Rust side for why that alone forces
    a repaint). It is the hook time-driven state -- a toast's countdown, an
    export's progress bar, a spinner's frame -- animates through, instead of
    jumping straight to its end state with no frames in between. Driven the
    same way under `run_tui()`/`run_native()` and a headless `step()`/`run()`
    loop -- a live session is kept on `tick_interval`'s own cadence by
    `_arm_tick_wake` (see `TICK_WAKE`'s own doc), not just whatever cadence
    `AppLogic::tick`'s idle-poll fallback happens to run at, so a
    sub-250ms `tick_interval` is actually honoured rather than rounded up to
    that ceiling. `quadraui.testing.Harness.tick(n)` advances `self`'s own
    virtual clock by `n` intervals for a deterministic headless test, with
    no real sleep (and no `TICK_WAKE` scheduled, since nothing needs to
    actually wait for one). Call `quit()` from inside it to end the run, the
    same as from any other callback here -- its own return value is ignored.
    """

    def __init__(
        self,
        width: int = 80,
        height: int = 24,
        *,
        view: Callable[..., Any],
        on_event: Optional[Callable[[Any], Any]] = None,
        on_tick: Optional[Callable[[], Any]] = None,
        tick_interval: float = DEFAULT_TICK_INTERVAL,
        quit_keys: bool = True,
        strict: bool = False,
        on_unknown_key: Optional[Callable[[str, str], None]] = None,
        shell: Optional[Mapping[str, Any]] = None,
    ) -> None:
        from quadraui import QuiApp  # local import: avoids a cycle with quadraui/__init__.py

        self._view = view
        # The global fallback chain: one single-item list per registration,
        # so the same function registered twice is two independently
        # removable entries, and hot reload can rebind each entry in place.
        self._on_event_handlers: List[List[Callable[[Any], Any]]] = []
        if on_event is not None:
            self._on_event_handlers.append([on_event])
        self._on_tick = on_tick
        self._tick_interval_ms = max(tick_interval, 0.0) * 1000.0
        # `None` until `_tick` first runs `on_tick` (or `set_test_clock_ms`
        # resets it -- see that method's own doc): the first tick is always
        # due, so there is no "elapsed since never" case to special-case
        # past this sentinel.
        self._last_tick_ms: Optional[float] = None
        # `None` means "read the real wall clock" (`time.monotonic`); set by
        # `set_test_clock_ms` for a deterministic headless test.
        self._test_clock_ms: Optional[float] = None
        # Whether a `TICK_WAKE` is currently outstanding -- see
        # `_arm_tick_wake`'s own doc for why at most one is ever scheduled.
        self._tick_wake_armed = False
        self._quit_keys = quit_keys
        self._quit_requested = False
        self._dispatching = False
        self._registry: Dict[str, Dict[str, Callable[..., None]]] = {}
        # Every `DataTable`'s last `ColumnFocused` column, by widget id --
        # see `_dispatch`'s own `DataTable` block.
        self._data_table_column_cursor: Dict[str, int] = {}
        self._pending_tasks: "set[asyncio.Task[Any]]" = set()
        self._component_states: Dict[Any, Dict[str, Any]] = {}
        self._menu_views: Dict[str, Dict[str, Any]] = {}
        self._focused_id: Optional[str] = None
        # The `(kind, resolver)` pairs waiting on `MessageDialogResolved`,
        # bottom to top: at most one `"message"` (`confirm`/`alert`) and one
        # `"layout"` (`show_dialog`), in the order the engine stacks their
        # dialogs. Only the topmost dialog takes input, so an answer always
        # belongs to the last entry.
        self._pending_dialogs: List[Tuple[str, Callable[[str], None]]] = []
        self._dialog_content: Optional[Node] = None
        self._watcher: Optional[_hr.ModuleWatcher] = None
        self._poller: Optional[_hr._PollThread] = None
        self._on_reload: Optional[Callable[["App"], None]] = None
        self._rollback: Optional[Callable[[], None]] = None
        self._migrate_next_render = False
        self.reload_error: Optional[BaseException] = None
        self.reload_count = 0
        shell = dict(shell) if shell is not None else None
        self._title_bar_view = shell.get("title_bar_view") if shell else None
        self._status_bar_view = shell.get("status_bar_view") if shell else None
        self._title_bar_wire: Any = None
        self._status_bar_wire: Any = None
        self._sidebar_view = shell.get("sidebar_view") if shell else None
        self._bottom_panel_view = shell.get("bottom_panel_view") if shell else None
        # Wire of the shell regions staged by the latest main render, handed
        # to the native side right after it.
        self._sidebar_wire: Any = None
        self._bottom_panel_wire: Any = None
        self.qui = QuiApp(
            width,
            height,
            render=self._render,
            strict=strict,
            on_unknown_key=on_unknown_key,
            shell=dict(shell["config"]) if shell else None,
        )
        if shell:
            if shell.get("on_shell_event") is not None:
                self.qui.set_on_shell_event(shell["on_shell_event"])
            if shell.get("on_bottom_panel_event") is not None:
                self.qui.set_on_bottom_panel_event(shell["on_bottom_panel_event"])
            if self._sidebar_view is not None:
                self.qui.set_sidebar_render(lambda: self._sidebar_wire)
            if self._bottom_panel_view is not None:
                self.qui.set_bottom_panel_render(lambda: self._bottom_panel_wire)
            if self._title_bar_view is not None:
                self.qui.set_title_bar_render(lambda: self._title_bar_wire)
            if self._status_bar_view is not None:
                self.qui.set_status_bar_render(lambda: self._status_bar_wire)
        self.qui.set_handler(self._handle)
        if on_tick is not None:
            self.qui.set_tick_handler(self._tick)
        self.actions = self.qui.actions()
        # Changes the shell from app code (show/hide/toggle the sidebar and
        # bottom panel, switch the sidebar panel or bottom-panel tab). Set on
        # a `ShellApp`; every call only queues, so it is safe from any
        # callback and takes effect at the shell's next event or tick.
        self.shell: Any = self.qui.shell_control() if shell else None
        # Hoisted here (not inside `confirm`) because `waker()` is a `&self`
        # method that borrows the underlying `QuiApp` cell -- calling it from
        # inside a dispatched callback (where `step()` already holds that
        # cell mutably) would raise a raw PyO3 `RuntimeError`, not the
        # friendly `ReentrantCallError` the genuinely-restricted methods
        # give. A handle taken once here stays valid for the app's lifetime.
        self._waker = self.qui.waker()

    def quit(self) -> None:
        """Ends the run: the current `step()` (or the next one, when this is
        called outside a dispatch) returns `False`, and `run_tui()`/
        `run_native()` restore the terminal or close the window and return.
        Safe from any callback, including one running inside `step()`."""
        self._quit_requested = True
        if not self._dispatching:
            self._waker.post(QUIT_WAKE)

    def set_on_event(self, on_event: Optional[Callable[[Any], Any]]) -> Callable[[], None]:
        """Adds a global `on_event` fallback handler alongside the one given
        at construction and any earlier `set_on_event` registrations -- it
        never replaces them. Handlers run in registration order (the
        constructor's `on_event` first) for every event no node callback
        claims; the first to return `True` claims the event, so later
        handlers and the default quit keys don't see it. Independent regions
        of an app (a dialog layer, a workspace, a pane) can each install
        their own key map without a hand-written dispatcher.

        Returns a function that removes exactly this registration (calling
        it again is a no-op). Passing `None` removes every handler,
        including the constructor's `on_event`, and returns a no-op."""
        if on_event is None:
            self._on_event_handlers = []
            return lambda: None
        entry = [on_event]
        self._on_event_handlers.append(entry)

        def unsubscribe() -> None:
            self._on_event_handlers = [h for h in self._on_event_handlers if h is not entry]

        return unsubscribe

    @property
    def tick_interval_ms(self) -> float:
        """`tick_interval` (the constructor argument) converted to
        milliseconds -- the interval `_tick` throttles `on_tick` to.
        `quadraui.testing.Harness.tick`'s own sanctioned way to read it,
        instead of reading the private `_tick_interval_ms` attribute
        directly."""
        return self._tick_interval_ms

    @property
    def has_on_tick(self) -> bool:
        """Whether this app was constructed with `on_tick` set.
        `quadraui.testing.Harness.tick`'s own sanctioned way to check,
        instead of reading the private `_on_tick` attribute directly."""
        return self._on_tick is not None

    # --- confirm / alert -------------------------------------------------------

    def confirm(
        self,
        title: str,
        body: str,
        buttons: Sequence[Mapping[str, Any]],
        severity: Optional[str] = None,
        *,
        on_resolve: Optional[Callable[[str], Any]] = None,
    ) -> "Optional[asyncio.Future[str]]":
        """Opens an in-canvas confirm dialog (`show_overlay("message_dialog",
        ...)` under the hood) and reports whichever button's `id` the user
        picked -- a click, or Enter/Escape activating the button marked
        `is_default`/`is_cancel` respectively.

        With `on_resolve` given, it is called with the clicked button's id
        once resolved and this returns `None` -- the shape a synchronous
        `on_click`/`on_event` callback uses. `on_resolve` may itself be an
        `async def`: it is then scheduled as a fire-and-forget task on the
        currently running asyncio loop instead of called directly -- see
        `quadraui.aio.schedule_callback`'s own doc for that shape, the same
        one `quadraui.aio.async_handler` gives a registered event handler.

        With `on_resolve` omitted, this returns an `asyncio.Future`
        instead -- needs a running asyncio loop (e.g. under
        `quadraui.aio.run`/`app.run_async()`) -- so `await app.confirm(...)`
        from an `async def` handler resolves to the clicked button's id
        directly.

        Queues through `self.actions` rather than calling
        `self.qui.show_overlay` directly, so this is safe to call from
        inside a node callback (a `Button`'s `on_click`, say) as well as
        from top-level script code -- see `QuiAppActions`'s own doc for
        why.

        Opened over a `show_dialog` dialog, it stacks on top: that dialog
        stays open but inert, and takes input again once this one is
        answered. Calling `confirm`/`alert` again while an earlier
        `confirm`/`alert` is still open replaces that one silently: the
        earlier call's `on_resolve`/future is abandoned, never called or
        resolved. Only one `confirm`/`alert` call should be outstanding at
        a time.
        """
        descriptor: Dict[str, Any] = {"title": title, "body": body, "buttons": list(buttons)}
        if severity is not None:
            descriptor["severity"] = severity

        if on_resolve is not None:

            def _resolve(button_id: str) -> None:
                from quadraui import aio as _aio  # local import: avoids a cycle

                task = _aio.schedule_callback(self._waker, on_resolve, button_id)
                if task is not None:
                    self._track_pending(task)

            self._push_pending_dialog("message", _resolve)
            self.actions.show_overlay("message_dialog", descriptor, None)
            return None

        future: "asyncio.Future[str]" = asyncio.get_running_loop().create_future()

        def _resolve_future(button_id: str) -> None:
            # The awaiting task may already be cancelled/timed-out by the
            # time the user clicks -- `set_result` on a done future raises
            # `InvalidStateError`, which would propagate out of `step()`.
            if not future.done():
                future.set_result(button_id)

        self._push_pending_dialog("message", _resolve_future)
        self.actions.show_overlay("message_dialog", descriptor, None)
        return future

    def alert(
        self,
        title: str,
        body: str,
        *,
        id: str = "ok",
        label: str = "OK",
        severity: Optional[str] = None,
        on_resolve: Optional[Callable[[str], Any]] = None,
    ) -> "Optional[asyncio.Future[str]]":
        """`confirm` with a single button (`id`, `"ok"` by default), both
        `is_default` and `is_cancel` -- Enter, Escape, and a click on it
        all resolve the same returned future/`on_resolve` call. `label`
        overrides its text (`"OK"` by default)."""
        return self.confirm(
            title,
            body,
            [{"id": id, "label": label, "is_default": True, "is_cancel": True}],
            severity,
            on_resolve=on_resolve,
        )

    def show_dialog(
        self,
        content: Node,
        *,
        title: str,
        buttons: Sequence[Mapping[str, Any]] = (),
        on_close: Optional[Callable[[str], Any]] = None,
        width: Optional[float] = None,
        height: Optional[float] = None,
    ) -> None:
        """Opens `content` -- any `Node`/`Component` tree, typically a
        `Form` -- as a modal dialog (`show_overlay("layout_dialog", ...)`
        under the hood): the same focus trap, Tab/Shift-Tab cycling among
        `content`'s own stops and the dialog's buttons, and Escape/
        default-button behaviour `confirm`/`alert` already give a fixed
        message, with `content` painted into the dialog's own body
        instead.

        `content` goes through the same `_walk` pass as the main tree,
        both right now (to build the wire this opens the overlay with)
        and on every later render (see `_render_once`'s own dialog-content
        branch), so a typed node's own callbacks -- a `Form` field's
        `on_change`, a footer `Button`'s `on_click` -- are registered and
        dispatched exactly like one in the main tree, for as long as the
        dialog stays open. Each of those later renders also pushes its
        freshly-walked wire onto what is actually painted (via
        `set_layout_dialog_content`), so `content` can be a closure over
        mutable app/component state -- a radio choice that changes a
        default, a validation error line, a Save button disabled until a
        field is valid -- and the dialog repaints it like any other `view()`
        output, not just a static snapshot taken at this call.

        `buttons` are the dialog chrome's own row, `confirm`'s own shape
        (`id`/`label`/`is_default`/`is_cancel`): a click, or Enter/Escape
        activating the default/cancel one, closes the dialog and calls
        `on_close(button_id)` -- sync or `async def`, same as `confirm`'s
        own `on_resolve`. `content` supplying its own footer `Button`s
        (e.g. a `Form`'s own Save/Cancel row) can pass `buttons=()` and
        call `close_dialog()` from one of those instead.

        Opened over a `confirm`/`alert` dialog, it stacks on top and leaves
        that one waiting beneath. Opening it while an earlier `show_dialog`
        dialog is still open replaces that one silently, abandoning its
        `on_close`.

        `width` is the dialog box's full width and `height` is the content
        slot's own height (the title/button chrome comes on top), in the
        host's own units (cells on a terminal, pixels elsewhere). Either
        Give both or neither: neither takes the viewport-relative default
        (half the width, clamped to 30..64 characters, and a third of the
        height), and one alone raises `ValueError`.
        """
        if (width is None) != (height is None):
            raise ValueError("show_dialog: pass width and height together, or neither")
        self._dialog_content = content
        descriptor: Dict[str, Any] = {
            "dialog": {"id": _DIALOG_ID, "title": title, "buttons": list(buttons)},
            "content": self._build_dialog_wire(content),
        }

        def _resolve(button_id: str) -> None:
            self._dialog_content = None
            if on_close is not None:
                self._invoke_callback(on_close, button_id)

        self._push_pending_dialog("layout", _resolve)
        size = None if width is None or height is None else (width, height, 0.0, 0.0)
        self.actions.show_overlay("layout_dialog", descriptor, size)

    def close_dialog(self) -> None:
        """Closes a dialog opened by `show_dialog`, without calling
        `on_close` -- the imperative counterpart to a click on one of its
        own `buttons` (which does call it). A no-op if no
        `show_dialog`-opened dialog is currently open. A `confirm`/`alert`
        stacked over it stays open and still resolves. Queues through `self.actions`,
        so it is safe to call from inside a node callback (`content`'s own
        footer `Button`, say) as well as from top-level script code."""
        if self._dialog_content is None:
            return
        self._dialog_content = None
        self._pending_dialogs = [d for d in self._pending_dialogs if d[0] != "layout"]
        self.actions.dismiss_overlay(_DIALOG_KIND)

    def _push_pending_dialog(self, kind: str, resolve: Callable[[str], None]) -> None:
        """Puts `resolve` on top of `_pending_dialogs`, replacing its own kind."""
        self._pending_dialogs = [d for d in self._pending_dialogs if d[0] != kind]
        self._pending_dialogs.append((kind, resolve))

    def _build_dialog_wire(self, content: Node) -> Any:
        """`show_dialog`'s own one-shot `_walk` of `content`: builds the
        wire tree its `show_overlay` call opens the dialog with, and
        registers `content`'s callbacks into `self._registry` immediately
        -- not just at the next `_render_once` -- so an event dispatched
        before that next render (`show_dialog` called from top-level
        script code, with no render having happened yet) still finds
        them. Any `Component` state this walk creates is thrown away
        rather than merged into `self._component_states`: the next
        `_render_once` walks the same `content` object again (see its own
        dialog-content branch) and creates the real, persisted slot then,
        identically, since nothing can have mutated it in between."""
        registry: Dict[str, Dict[str, Callable[..., None]]] = {}
        throwaway_states: Dict[Any, Dict[str, Any]] = {}
        wire = _walk(content, _DIALOG_PATH, registry, self._component_states, throwaway_states, False)
        self._registry.update(registry)
        return wire

    # --- file / folder pickers -------------------------------------------------

    def show_folder_dialog(
        self,
        title: Optional[str] = None,
        initial_dir: Optional[str] = None,
        *,
        on_result: Optional[Callable[[Optional[str]], Any]] = None,
    ) -> "Optional[asyncio.Future[Optional[str]]]":
        """Opens the platform's directory picker (a `FolderPicker` overlay on
        a terminal) and reports the chosen directory, or `None` on cancel.

        Queues through `self.actions`, so it is safe from inside a node
        callback (a `Button`'s `on_click`): the picker opens once that
        callback returns. `on_result` is called with the result and may be
        `async def`, the same shapes `confirm`'s `on_resolve` takes; with
        `on_result` omitted this returns an `asyncio.Future` resolving to
        the result instead (needs a running asyncio loop)."""
        return self._queue_dialog(
            lambda deliver: self.actions.show_folder_dialog(
                on_result=deliver, title=title, initial_dir=initial_dir
            ),
            on_result,
        )

    def show_file_open_dialog(
        self,
        title: Optional[str] = None,
        initial_dir: Optional[str] = None,
        filters: Optional[Sequence[Tuple[str, Sequence[str]]]] = None,
        *,
        on_result: Optional[Callable[[Optional[str]], Any]] = None,
    ) -> "Optional[asyncio.Future[Optional[str]]]":
        """`show_folder_dialog` for picking an existing file. `filters` is a
        list of `(label, [ext, ...])` pairs, e.g. `[("CSV", ["csv"])]`."""
        return self._queue_dialog(
            lambda deliver: self.actions.show_file_open_dialog(
                on_result=deliver, title=title, initial_dir=initial_dir, filters=filters
            ),
            on_result,
        )

    def show_file_save_dialog(
        self,
        title: Optional[str] = None,
        initial_dir: Optional[str] = None,
        initial_filename: Optional[str] = None,
        filters: Optional[Sequence[Tuple[str, Sequence[str]]]] = None,
        *,
        on_result: Optional[Callable[[Optional[str]], Any]] = None,
    ) -> "Optional[asyncio.Future[Optional[str]]]":
        """`show_folder_dialog` for picking a file to write;
        `initial_filename` seeds the name field."""
        return self._queue_dialog(
            lambda deliver: self.actions.show_file_save_dialog(
                on_result=deliver,
                title=title,
                initial_dir=initial_dir,
                initial_filename=initial_filename,
                filters=filters,
            ),
            on_result,
        )

    def _queue_dialog(
        self,
        queue: Callable[[Callable[[Optional[str]], None]], None],
        on_result: Optional[Callable[[Optional[str]], Any]],
    ) -> "Optional[asyncio.Future[Optional[str]]]":
        """Shared tail of the three picker methods: `queue` hands a
        delivery callback to the matching `QuiAppActions` method, which
        either forwards to `on_result` (scheduled when `async def`) or
        resolves the returned future."""
        if on_result is not None:
            callback = on_result

            def _deliver(path: Optional[str]) -> None:
                from quadraui import aio as _aio  # local import: avoids a cycle

                task = _aio.schedule_callback(self._waker, callback, path)
                if task is not None:
                    self._track_pending(task)

            queue(_deliver)
            return None

        future: "asyncio.Future[Optional[str]]" = asyncio.get_running_loop().create_future()

        def _resolve_future(path: Optional[str]) -> None:
            if not future.done():
                future.set_result(path)

        queue(_resolve_future)
        return future

    # --- hot reload -----------------------------------------------------------

    def enable_hot_reload(
        self,
        *modules: Any,
        interval: Optional[float] = 0.5,
        on_reload: Optional[Callable[["App"], None]] = None,
    ) -> None:
        """Watches `modules` (module objects or dotted names, reloaded in
        the order given -- list a dependency before the module importing
        from it) and re-imports them when their source files change,
        keeping component, app-object and widget state; see
        `quadraui.app.hot_reload` for exactly what survives.

        With `interval` (seconds) a daemon thread checks the files and
        wakes the event loop on a change, so `run_tui()`/`run_native()`
        pick an edit up without any input; with `interval=None` nothing
        is checked until `reload_if_changed()` is called. `on_reload(app)`
        runs after every successful reload, before the first render with
        the new code. Calling this again replaces the watch list."""
        self.disable_hot_reload()
        self._watcher = _hr.ModuleWatcher(_hr.resolve_modules(modules))
        self._on_reload = on_reload
        if interval is not None:
            waker = self.qui.waker()
            self._poller = _hr._PollThread(self._watcher, interval, lambda: waker.post(_hr.HOT_RELOAD_WAKE))

    def disable_hot_reload(self) -> None:
        """Stops watching (and stops the watcher thread, if any)."""
        if self._poller is not None:
            self._poller.stop()
        self._poller = None
        self._watcher = None

    def reload_if_changed(self) -> bool:
        """Reloads the watched modules if any source file changed since the
        last check; `True` when the re-import succeeded, with the same
        "not yet rendered" caveat `reload()` documents. Needs
        `enable_hot_reload()` first."""
        if self._watcher is None:
            raise RuntimeError("enable_hot_reload() has not been called")
        if not self._watcher.changed():
            return False
        return self.reload()

    def reload(self) -> bool:
        """Re-imports every watched module now, whether or not it changed,
        and swaps the view/`on_event` over to the new code. On failure the
        previous code stays in place, the exception is stored on
        `reload_error`, and this returns `False`.

        `True` means the re-import and the view/`on_event` rebind
        succeeded -- *not* that the new code has rendered, since rendering
        is driven separately (the next `step()`). A view that raises on
        that first render is rolled back there instead: `reload_error`
        becomes that exception and `reload_count` goes back down, after
        this call has already returned `True`. Read `reload_error` after
        the next render, not this return value, to know a reload stuck."""
        if self._watcher is None:
            raise RuntimeError("enable_hot_reload() has not been called")
        modules = self._watcher.modules
        self._watcher.snapshot()
        try:
            saved = _hr.reload_modules(modules)
        except Exception as exc:  # a broken edit must not take the app down
            self.reload_error = exc
            return False
        reloaded = {m.__name__: m for m in modules}
        rebound: Dict[int, Tuple[Any, type]] = {}
        old_view = self._view
        old_handlers = [entry[0] for entry in self._on_event_handlers]

        def rollback() -> None:
            _hr.restore_modules(saved)
            for instance, cls in rebound.values():
                instance.__class__ = cls
            self._view = old_view
            for entry, fn in zip(self._on_event_handlers, old_handlers):
                entry[0] = fn
            self._migrate_next_render = False

        try:
            self._view = _hr.rebind_callable(self._view, reloaded, rebound)
            for entry in self._on_event_handlers:
                entry[0] = _hr.rebind_callable(entry[0], reloaded, rebound)
            if self._on_reload is not None:
                self._on_reload(self)
        except Exception as exc:
            rollback()
            self.reload_error = exc
            return False
        self._rollback = rollback
        self._migrate_next_render = True
        self.reload_error = None
        self.reload_count += 1
        return True

    # --- async callbacks / drain ----------------------------------------------

    def _track_pending(self, task: "asyncio.Task[Any]") -> None:
        """Keeps `task` in `_pending_tasks` until it finishes -- the set
        `App.drain` waits on. Shared by `confirm`'s `_resolve`/
        `_resolve_future` (whose own `on_resolve` may be `async def`) and
        `_invoke_callback` (a dispatched node callback that turned out to
        be one)."""
        self._pending_tasks.add(task)
        task.add_done_callback(self._pending_tasks.discard)

    def _invoke_callback(self, callback: Callable[..., Any], *args: Any) -> None:
        """Calls a node-registered `on_*` callback (`on_click`,
        `on_activate`, a form field's `on_change`, ...) with `args` and, if
        it is `async def` -- so `callback(*args)` just handed back a
        coroutine instead of running anything -- schedules that coroutine
        on the currently running asyncio loop via
        `quadraui.aio.schedule_coroutine` instead of leaving it an
        unawaited, never-run coroutine object (and a Python "coroutine was
        never awaited" warning).

        Every `_dispatch*` call site in this class calls a registered
        callback through here rather than directly, so an `async def`
        `on_*` works uniformly no matter which event shape routed to it.
        Needs a running asyncio loop only when the callback it is given
        actually is `async def` -- a plain (sync, the original and still
        default shape) callback runs exactly as before, with no `asyncio`
        call on this path at all.

        The scheduled task is tracked in `_pending_tasks` (see
        `_track_pending`) until it finishes, which is what `App.drain`
        waits on, and `schedule_coroutine` itself makes sure
        `self._waker.notify()` prompts a re-step once it does, so a model
        mutation the callback makes after its own `await` renders the same
        way a synchronous callback's mutation already does -- just not
        before that `await` returns.
        """
        result = callback(*args)
        if inspect.iscoroutine(result):
            from quadraui.aio import schedule_coroutine as _schedule_coroutine

            self._track_pending(_schedule_coroutine(self._waker, result))

    async def drain(self, timeout: float = 5.0) -> bool:
        """Steps this headless app until every task `_invoke_callback`/
        `confirm`'s `on_resolve` scheduled has finished and the render its
        mutation produced has already happened, or `timeout` seconds
        elapse first -- the deterministic "wait for background work, then
        check the screen" a headless test needs instead of a hand-rolled
        retry loop around `step()`.

        Needs a currently running asyncio loop -- the same one those tasks
        were scheduled on -- so call it as `await app.drain(...)` from an
        `async def` test, same as `step()` is still called directly from
        one (see `test_confirm_on_resolve_async_def_is_scheduled_as_a_task`
        in `tests/test_app_layer.py` for that shape already in use).

        Steps once immediately (so an event already pushed, e.g. by
        `push_event`, dispatches and gets a chance to schedule a task
        before this looks at `_pending_tasks` at all), then alternates
        waiting for at least one outstanding task to finish with another
        `step()` -- which renders whatever that task's own mutation left
        behind -- until none remain. A task one of those steps goes on to
        schedule (a callback's own coroutine scheduling another, or a
        fresh event dispatched by that render) is picked up by the next
        loop iteration, same as the first.

        Returns `True` once every task is finished and rendered; `False`
        if `timeout` elapses first with some still outstanding -- this
        never raises on a timeout, so a caller checks the return value
        rather than catching an exception.
        """
        loop = asyncio.get_running_loop()
        deadline = loop.time() + timeout
        self.step()
        while self._pending_tasks:
            remaining = deadline - loop.time()
            if remaining <= 0:
                return False
            done, _pending = await asyncio.wait(set(self._pending_tasks), timeout=remaining)
            if not done:
                return False
            self.step()
        return True

    # --- render / dispatch ---------------------------------------------------

    def _render(self) -> Any:
        if self._rollback is None:
            return self._render_once()
        rollback, self._rollback = self._rollback, None
        try:
            return self._render_once()
        except Exception as exc:
            rollback()
            self.reload_error = exc
            self.reload_count -= 1
            return self._render_once()

    def _render_once(self) -> Any:
        # Local import: avoids a cycle with `quadraui/__init__.py`, same
        # reason `__init__`'s own `from quadraui import QuiApp` is local
        # rather than module-level.
        from quadraui import current_ctx

        registry: Dict[str, Dict[str, Callable[..., None]]] = {}
        new_states: Dict[Any, Dict[str, Any]] = {}
        migrate, self._migrate_next_render = self._migrate_next_render, False
        try:
            # `current_ctx()` is only non-`None` while this call is itself
            # nested inside `QuiApp`'s own native render callback -- see
            # `quadraui._quadraui`'s own `RenderCtx` module doc -- which is
            # exactly the call this method *is*, so it is always real here,
            # not a leftover from the "outside render" case. Forwarded to
            # `self._view` only when it can take a positional argument, so
            # a script's pre-#2613 zero-argument `view()` keeps working
            # unchanged -- see `_accepts_positional_ctx`'s own doc.
            ctx = current_ctx()
            menu_views_token = _menu_views_var.set(self._menu_views)
            try:
                view = self._view(ctx) if _accepts_positional_ctx(self._view) else self._view()
                wire = _walk(view, (), registry, self._component_states, new_states, migrate)
                # The shell's own regions share this render's registry, so a
                # callback in any of them resolves by its widget id.
                if self._sidebar_view is not None:
                    self._sidebar_wire = _stamp_version(
                        _walk(self._call_region(self._sidebar_view, ctx), ("sidebar",), registry,
                              self._component_states, new_states, migrate)
                    )
                if self._title_bar_view is not None:
                    self._title_bar_wire = _stamp_version(
                        _walk(self._call_region(self._title_bar_view, ctx), ("title",), registry,
                              self._component_states, new_states, migrate)
                    )
                if self._status_bar_view is not None:
                    self._status_bar_wire = _stamp_version(
                        _walk(self._call_region(self._status_bar_view, ctx), ("status",), registry,
                              self._component_states, new_states, migrate)
                    )
                if self._bottom_panel_view is not None:
                    self._bottom_panel_wire = _stamp_version(
                        _walk(self._call_region(self._bottom_panel_view, ctx), ("bottom",), registry,
                              self._component_states, new_states, migrate)
                    )
                # A `show_dialog`-opened dialog's own content: re-walked
                # every render (not just once, at `show_dialog`'s own call)
                # so its callbacks stay in `registry` -- which fully
                # replaces `self._registry` below -- for as long as the
                # dialog stays open. The freshly-walked wire is also pushed
                # onto the engine's own painted copy of the dialog, via
                # `set_layout_dialog_content` (applied immediately, before
                # this frame paints, not deferred to the next dispatch like
                # every other action `self.actions` queues -- see its own
                # doc), so a `Form` field's live value, a validation error
                # line, or a Save button this `view()` call just disabled
                # actually shows up.
                if self._dialog_content is not None:
                    dialog_wire = _walk(
                        self._dialog_content, _DIALOG_PATH, registry, self._component_states, new_states, migrate
                    )
                    self.actions.set_layout_dialog_content(dialog_wire)
            finally:
                _menu_views_var.reset(menu_views_token)
        except BaseException:
            self._migrate_next_render = migrate
            raise
        self._registry = registry
        self._component_states = new_states
        return _stamp_version(wire)

    @staticmethod
    def _call_region(view: Callable[..., Any], ctx: Any) -> Any:
        return view(ctx) if _accepts_positional_ctx(view) else view()

    def _handle(self, event: Any) -> Union[Optional[bool], List[Any]]:
        """`QuiApp`'s handler: `False` (end the run) once `quit()` was called
        or a default quit key arrived, `None` (keep running) otherwise. A
        `"drag_out"` event is a question rather than a notification: it is
        answered with the files to drag out (see `_drag_out_paths`)."""
        self._dispatching = True
        try:
            if isinstance(event, dict) and event.get("kind") == "drag_out":
                return self._drag_out_paths(event)
            self._handle_event(event)
        finally:
            self._dispatching = False
        return False if self._quit_requested else None

    def _now_ms(self) -> float:
        """The clock `_tick`'s own `tick_interval` throttle reads: the real
        wall clock (`time.monotonic`), or `self._test_clock_ms` once
        `set_test_clock_ms` has pinned one -- the same "test override wins"
        contract `quadraui_binding_core::BindingHost::now_ms` already uses
        for the hover-tooltip clock, kept separate from it here since this
        throttle has nothing to do with that one and a test driving both
        independently (`Harness.tick` alongside a hover-delay assertion)
        must be able to set them to different values."""
        if self._test_clock_ms is not None:
            return self._test_clock_ms
        return time.monotonic() * 1000.0

    def set_test_clock_ms(self, ms: Optional[float]) -> None:
        """Pins the clock `_tick`'s own `tick_interval` throttle reads to
        `ms`, for a deterministic headless test -- `quadraui.testing.Harness.tick`
        is the usual caller, not this directly. `None` reverts to the real
        wall clock (as if this had never been called).

        Resets `_last_tick_ms` (the throttle's own "last ran at" anchor)
        the first time this call actually switches which clock domain is
        active -- real wall-clock milliseconds and a test's own small,
        app-chosen values are not comparable, so whatever the throttle last
        recorded in one domain means nothing in the other; without this
        reset, a test's first `set_test_clock_ms` call after any real tick
        had already run could read as a large *negative* elapsed time and
        leave `on_tick` permanently "not due". A later call that stays in
        the same domain (test-to-test, as every `Harness.tick` call after
        the first one does) does not reset it, so the throttle still
        enforces `tick_interval` between two test-clock values exactly like
        it does between two real ones."""
        was_test_clock = self._test_clock_ms is not None
        self._test_clock_ms = ms
        if was_test_clock != (ms is not None):
            self._last_tick_ms = None

    def _tick(self) -> Optional[bool]:
        """`QuiApp`'s tick handler: runs `on_tick` (sync or `async def`,
        through `_invoke_callback` like any other node callback here) at
        most once every `tick_interval`, then answers the same `False`-ends-
        the-run/`None`-keeps-going contract `_handle` does -- `on_tick`'s
        own return value is ignored; call `quit()` from inside it instead.

        `AppLogic::tick` fires far more often than `tick_interval` on its
        own (every native-event batch, and at most once every backend's
        idle-poll ceiling while idle -- see `quadraui::AppLogic::tick`'s own
        doc), so this throttles those extra wakes rather than running
        `on_tick` on each one; the ones it skips still repaint, since a
        render callback is always registered on `self.qui` and every
        `AppLogic::tick` return is promoted to a redraw once one is. Past
        that throttle, `_arm_tick_wake` schedules a `TICK_WAKE` for the next
        due boundary, so a live session is actually woken again at
        `tick_interval`'s own cadence instead of only whenever the next
        native-event batch or idle-poll fallback happens to call this
        again -- see that method's own doc."""
        if self._on_tick is not None:
            now_ms = self._now_ms()
            last_ms = self._last_tick_ms
            elapsed_ms = None if last_ms is None else now_ms - last_ms
            if elapsed_ms is None or elapsed_ms >= self._tick_interval_ms:
                self._last_tick_ms = now_ms
                self._tick_wake_armed = False
                self._dispatching = True
                try:
                    self._invoke_callback(self._on_tick)
                finally:
                    self._dispatching = False
                remaining_ms = self._tick_interval_ms
            else:
                remaining_ms = self._tick_interval_ms - elapsed_ms
            # Not armed once `quit()` already ended the run from inside
            # `on_tick` -- nothing is left to wake for another tick.
            if not self._quit_requested:
                self._arm_tick_wake(remaining_ms)
        return False if self._quit_requested else None

    def _arm_tick_wake(self, remaining_ms: float) -> None:
        """Schedules one `TICK_WAKE` (see that constant's own doc) via
        `self._waker.post_after`, `remaining_ms` from now, unless one is
        already outstanding (`self._tick_wake_armed`) or `self._test_clock_ms`
        is pinned -- `Harness.tick` already drives `_tick` deterministically,
        by advancing that clock and stepping by hand, with no real wait to
        schedule.

        At most one `TICK_WAKE` is ever outstanding: `_tick` clears
        `self._tick_wake_armed` only when a due run actually happens, so a
        burst of early calls (a fast mouse move also calls `tick` -- see
        `_tick`'s own doc) between one due run and the next don't each spawn
        their own background thread racing to deliver the same wake."""
        if self._test_clock_ms is not None or self._tick_wake_armed or self._tick_interval_ms <= 0:
            return
        self._tick_wake_armed = True
        self._waker.post_after(max(int(remaining_ms), 1), TICK_WAKE)

    def _drag_out_paths(self, event: Dict[str, Any]) -> List[Any]:
        """The files a drag leaving the window carries out to the OS: the
        dragged leaf's own `on_drag_out(indices)` answer, as a list. No
        `on_drag_out` registered for `event["id"]` (or one returning
        `None`) answers `[]`, which keeps the drag in-window. Called
        directly rather than through `_invoke_callback`: the native side
        needs the answer now, so an `async def` callback cannot be
        awaited for it and is a `TypeError`."""
        callback = self._registry.get(event["id"], {}).get("on_drag_out")
        if callback is None:
            return []
        # The registry types every callback as returning None; on_drag_out
        # is the one that answers a value.
        paths: Any = cast(Callable[..., Any], callback)(event["indices"])
        if inspect.iscoroutine(paths):
            paths.close()
            raise TypeError("on_drag_out must return its paths synchronously, not be `async def`")
        return [] if paths is None else list(paths)

    def _handle_event(self, event: Any) -> None:
        if isinstance(event, dict) and event.get("User") == QUIT_WAKE:
            self._quit_requested = True
            return
        if isinstance(event, dict) and event.get("User") == _hr.HOT_RELOAD_WAKE and self._watcher is not None:
            self.reload_if_changed()
            return
        if isinstance(event, dict) and event.get("User") == TICK_WAKE:
            # Carries no payload of its own -- `_handle`'s own caller
            # (`step`) already calls `_tick` again right after this, the
            # same "after every native-event batch" cadence that runs it
            # anyway, so there is nothing further to do with this event
            # itself.
            return
        if isinstance(event, dict) and "FocusChanged" in event:
            self._focused_id = event["FocusChanged"]
        if self._dispatch(event):
            return
        claimed = None
        # A snapshot, so a handler that registers or unsubscribes another
        # one mid-event changes the chain from the next event on.
        for entry in list(self._on_event_handlers):
            claimed = entry[0](event)
            if claimed is True:
                break
        if claimed is not True and self._quit_keys and _is_quit_key(event):
            self._quit_requested = True

    def _dispatch_button_clicked(self, event: Dict[str, Any]) -> bool:
        """The `{"Form": [id, {"ButtonClicked": ...}]}` half of `_dispatch`:
        the semantic activation a button *embedded in a `form` leaf* emits,
        for both a pointer click on its body and an Enter/Space while the
        form holds keyboard focus. A standalone `button` leaf takes the
        generic `ButtonActivated` route in `_dispatch` instead.

        Only an activation with no `"hit"` dict of its own runs `on_click`:
        one that carries a hit is the semantic twin of a raw press the
        caller also sees, so keying the callback off the press alone keeps
        one `on_click` per press, where claiming every activation would
        fire twice for a fast double-click (whose second press arrives as
        `DoubleClick`, carrying its own activation). Either way the
        semantic event is claimed rather than left to fall through to
        `on_event`, so a button's own activation never reaches the global
        escape hatch.

        An id this layer registered no `on_click` for is not one of its
        `Button` nodes, so its event falls through untouched."""
        inner = event["Form"]
        if not (isinstance(inner, (list, tuple)) and len(inner) == 2):
            return False
        widget_id, activation = inner
        if not isinstance(activation, dict) or "ButtonClicked" not in activation:
            return False
        callback = self._registry.get(widget_id, {}).get("on_click")
        if callback is None:
            return False
        if "hit" not in event:
            self._invoke_callback(callback)
        return True

    def _dispatch_form_field_event(self, event: Dict[str, Any]) -> bool:
        """The non-`ButtonClicked` half of a `{"Form": [id, activation]}`
        event: a field (or standalone-leaf) value change, routed to
        whichever `on_change`/`on_submit` that field's own id was
        registered under -- see `_FORM_FIELD_EVENT_MAP`'s own doc for why
        the lookup key is the *payload's* id, not this event's outer one.
        An id this layer registered no matching callback for falls
        through untouched, same as `_dispatch_button_clicked`."""
        inner = event["Form"]
        if not (isinstance(inner, (list, tuple)) and len(inner) == 2):
            return False
        _widget_id, activation = inner
        if not isinstance(activation, dict):
            return False
        for variant_name, (callback_name, extract_args) in _FORM_FIELD_EVENT_MAP.items():
            payload = activation.get(variant_name)
            if payload is None:
                continue
            field_id = payload.get("id")
            callback = self._registry.get(field_id, {}).get(callback_name) if field_id is not None else None
            if callback is None:
                return False
            self._invoke_callback(callback, *extract_args(payload))
            return True
        return False

    def _dispatch_message_dialog_resolved(self, event: Dict[str, Any]) -> bool:
        """Answers the topmost `confirm`/`alert`/`show_dialog` dialog with
        the clicked button's id. `False` (so the event falls through to
        `on_event` like any other unclaimed one) when none is waiting -- a
        dialog opened some other way (a raw
        `actions.show_overlay("message_dialog", ...)`/
        `qui.show_overlay("message_dialog", ...)` call) has no resolver
        here."""
        if not self._pending_dialogs:
            return False
        _, resolve = self._pending_dialogs.pop()
        resolve(event["MessageDialogResolved"])
        return True

    def _dispatch_drag_gesture(self, event: Dict[str, Any]) -> bool:
        """`DragGestureWireEvent`'s own wire shape -- flat and tagged by its
        own `kind` (`"drag_started"`/`"drag_over"`/`"dropped"`/
        `"drag_cancelled"`), unlike every `_CONTAINER_EVENT_MAP` entry's
        `{"<Container>": [id, {<variant>: ...}]}` shape, since this event
        names no single widget's own id at its outer level the same way.

        `"drag_started"`'s `id` is the leaf a `draggable=True` gesture
        started on -- looked up for `on_drag_start(indices)`, `indices`
        being that leaf's own current multi-selection (or just the pressed
        row) at arm time. `"drag_over"`'s `id` is the `drop_target=True`
        leaf the pointer just entered -- looked up for `on_drag_over(
        target_idx, modifiers)`, `target_idx` the row under the pointer
        within it (`None` for a `drop_target="widget"` leaf, or a hit with
        no row address). `"dropped"`'s `target_id` is the same drop-target
        leaf the gesture ended over -- looked up for `on_drop(source_id,
        indices, target_idx, modifiers)`, carrying the dragged leaf's own
        id and its `indices` alongside `target_idx`/`modifiers`.
        `"drag_cancelled"` (a release over no drop target) has no
        registered callback of its own yet and always falls through
        unclaimed, the same as an event none of the three above found a
        callback for."""
        kind = event.get("kind")
        if kind == "drag_started":
            callback = self._registry.get(event["id"], {}).get("on_drag_start")
            if callback is None:
                return False
            self._invoke_callback(callback, event["indices"])
            return True
        if kind == "drag_over":
            callback = self._registry.get(event["id"], {}).get("on_drag_over")
            if callback is None:
                return False
            self._invoke_callback(callback, event["target_idx"], event["modifiers"])
            return True
        if kind == "dropped":
            callback = self._registry.get(event["target_id"], {}).get("on_drop")
            if callback is None:
                return False
            self._invoke_callback(
                callback, event["source_id"], event["indices"], event["target_idx"], event["modifiers"]
            )
            return True
        return False

    def _dispatch(self, event: Any) -> bool:
        """Tries every node-callback dispatch path in turn; `True` means the
        event was claimed -- a callback ran, or (see
        `_dispatch_button_clicked`) it is the semantic twin of one that
        does -- so `_handle` must not also call `on_event`."""
        if not isinstance(event, dict):
            return False

        if "KeyPressed" in event:
            name = _raw_key_name(event["KeyPressed"]["key"])
            if self._focused_id is not None:
                focused_callbacks = self._registry.get(self._focused_id, {})
                if _is_activate_key(name):
                    callback = focused_callbacks.get("on_click")
                    if callback is not None:
                        self._invoke_callback(callback)
                        return True
                elif name == "Escape":
                    # `TextField` has no Escape behaviour of its own (an
                    # unclaimed key bubbles here as a bare `KeyPressed`),
                    # so a registered `on_cancel` is claimed here, ahead
                    # of the default quit keys -- see `TextField`'s own
                    # doc.
                    callback = focused_callbacks.get("on_cancel")
                    if callback is not None:
                        self._invoke_callback(callback)
                        return True
            return False

        # The semantic activation a standalone `button` leaf's own press
        # resolves to -- it replaces the raw `MouseDown`/`KeyPressed`
        # outright, so this is the only signal `on_click` has for a real
        # pointer click.
        if "ButtonActivated" in event:
            widget = event["ButtonActivated"].get("widget")
            callback = self._registry.get(widget, {}).get("on_click") if widget else None
            if callback is not None:
                self._invoke_callback(callback)
                return True
            return False

        # A `CommandCenter`'s back arrow, forward arrow or search box was
        # pressed -- flat, like `ButtonActivated` above, since
        # `UiEvent::CommandCenterActivated` carries no sub-event enum of
        # its own for `_CONTAINER_EVENT_MAP` to key by.
        if "CommandCenterActivated" in event:
            payload = event["CommandCenterActivated"]
            widget = payload.get("widget")
            callback_name = _COMMAND_CENTER_TARGET_CALLBACK.get(payload.get("target"))
            callback = self._registry.get(widget, {}).get(callback_name) if widget and callback_name else None
            if callback is not None:
                self._invoke_callback(callback)
                return True
            return False

        # A clickable `Column`/`Row` (built with `id=`/`on_click=`) was
        # pressed somewhere no narrower child claimed -- flat, like
        # `ButtonActivated` above, since `UiEvent::ContainerClicked` carries
        # no sub-event enum of its own for `_CONTAINER_EVENT_MAP` to key by.
        # `on_click` fires for a plain left click only, mirroring
        # `quadraui::app::node::Node::on_click`'s own native filter: a
        # double-click's second press (reported separately as
        # `DoubleClick`) does not also invoke it.
        if "ContainerClicked" in event:
            payload = event["ContainerClicked"]
            widget = payload.get("container")
            callback = self._registry.get(widget, {}).get("on_click") if widget else None
            if callback is None:
                return False
            if payload.get("button") == "Left" and not payload.get("double_click"):
                self._invoke_callback(callback)
                return True
            return False

        if "Form" in event:
            if self._dispatch_button_clicked(event):
                return True
            return self._dispatch_form_field_event(event)

        # `MenuBar`'s own echo of `AppMenuEvent::Changed` -- which menu is
        # open and where the highlight sits -- scoped to a bar id this
        # render actually saw a `MenuBar(...)` node for (seeded into
        # `_menu_views` by that node's own `build`, see its doc): claimed
        # here so `view()` never has to pattern-match `AppMenu` itself.
        # A `menu_bar` id built from a raw wire dict instead (no `MenuBar`
        # node, so never seeded) falls through unclaimed, to whatever
        # `on_event` logic that app already wrote for it.
        if "AppMenu" in event:
            inner = event["AppMenu"]
            if not (isinstance(inner, (list, tuple)) and len(inner) == 2):
                return False
            bar_id, activation = inner
            if bar_id not in self._menu_views or not isinstance(activation, dict):
                return False
            changed = activation.get("Changed")
            if changed is None:
                return False
            self._menu_views[bar_id] = changed
            return True

        # A menu item was activated -- a native install's own menu or a
        # `menu_bar` leaf's in-window dropdown report the same event (see
        # `MenuBar`'s own doc), so one lookup covers both.
        if "MenuActivated" in event:
            widget = event["MenuActivated"]
            callback = self._registry.get(widget, {}).get("on_activate")
            if callback is not None:
                self._invoke_callback(callback, widget)
                return True
            return False

        if "MessageDialogResolved" in event:
            return self._dispatch_message_dialog_resolved(event)

        # `DragGestureWireEvent` is the only event reaching this method
        # tagged by a flat top-level `"kind"` rather than wrapped under its
        # own container key -- a new event shape that also uses `"kind"`
        # as a top-level key would collide with this check.
        if "kind" in event and event["kind"] in ("drag_started", "drag_over", "dropped"):
            return self._dispatch_drag_gesture(event)

        # A `DataTable` press, double-click or keyboard column move that
        # needs more than its own flat payload: `ColumnFocused` (a press
        # or Left/Right landing on a different column than the table's
        # own `cursor_col`, see `DataTable::focus_column` on the Rust
        # side) latches this table's last-known column in
        # `self._data_table_column_cursor`, so `RowDoubleClicked`/
        # `RowActivated` -- whose own payload carries no `col` -- can
        # report it to `on_activate` as a trailing argument, the same
        # column `ContextMenuRequested`'s own `col` field and
        # `RowClicked`'s own `col` field already carry. `col` is a
        # trailing argument gated by `_bindable_prefix_len`, the same way
        # `Toolbar`'s own `rect`/`hidden` are below, so an
        # `on_activate(idx)`/`on_context_menu(idx, position)`/
        # `on_click(idx, button)` callback written before this existed
        # keeps working unchanged. `ColumnFocused` itself, and every
        # other `DataTable` variant, falls through to
        # `_CONTAINER_EVENT_MAP` below.
        if "DataTable" in event:
            widget_id, activation = event["DataTable"]
            if isinstance(activation, dict):
                if "ColumnFocused" in activation:
                    self._data_table_column_cursor[widget_id] = activation["ColumnFocused"]["col"]
                else:
                    for variant_name, callback_name, keys in (
                        ("RowDoubleClicked", "on_activate", ("idx",)),
                        ("RowActivated", "on_activate", ("idx",)),
                        ("ContextMenuRequested", "on_context_menu", ("idx", "position")),
                        ("RowClicked", "on_click", ("idx", "button")),
                    ):
                        payload = activation.get(variant_name)
                        if payload is None:
                            continue
                        callback = self._registry.get(widget_id, {}).get(callback_name)
                        if callback is None:
                            return False
                        col = payload.get("col", self._data_table_column_cursor.get(widget_id))
                        cell_args: Tuple[Any, ...] = tuple(payload[key] for key in keys) + (col,)
                        n = _bindable_prefix_len(callback, cell_args)
                        self._invoke_callback(callback, *cell_args[:n])
                        return True

        # A windowed widget asking for another slice of its rows: a
        # top-level event keyed by the payload's own widget id.
        if "RowsRequested" in event:
            payload = event["RowsRequested"]
            callback = self._registry.get(payload.get("id"), {}).get("on_rows_requested")
            if callback is not None:
                self._invoke_callback(callback, payload["start"], payload["count"])
                return True
            return False

        # A widget whose own event enum has no dedicated scroll variant
        # (`List`) reports a wheel notch, scrollbar gesture or a selection
        # move into view through this flat, generic event, keyed by the
        # payload's own `widget` id. `Table`'s, `Tree`'s and `TreeTable`'s
        # own `ScrollChanged` reach `on_scroll` through
        # `_CONTAINER_EVENT_MAP` instead.
        if "ScrollOffsetChanged" in event:
            payload = event["ScrollOffsetChanged"]
            callback = self._registry.get(payload.get("widget"), {}).get("on_scroll")
            if callback is not None:
                self._invoke_callback(callback, payload["new_offset"])
                return True
            return False

        # A `Split`/`SplitTree` divider drag, keyed by the split's own id.
        # The framework has already applied the new ratio; `on_resize` only
        # reports it. `Split` registers an adapter that drops `split_index`
        # (it has one divider), so every `on_resize` here takes both.
        if "SplitDividerDragged" in event:
            payload = event["SplitDividerDragged"]
            callback = self._registry.get(payload.get("tree"), {}).get("on_resize")
            if callback is not None:
                self._invoke_callback(callback, payload["split_index"], payload["new_ratio"])
                return True
            return False

        # `ToolbarStrip`'s menu-button pull-down and overflow `»`
        # affordance, keyed like every other `_CONTAINER_EVENT_MAP`
        # "Toolbar" entry but handled here instead: `rect` -- the pill's
        # own painted bounds, surface-absolute, the anchor a host hands
        # to `show_overlay`'s own anchor argument -- is a trailing
        # argument added to an already-shipped callback shape, so
        # `_bindable_prefix_len` passes it only to an `on_menu`/
        # `on_overflow` written to accept it; the original `on_menu(id)`
        # keeps working unchanged. `OverflowRequested` grows a further
        # trailing `hidden` -- the dropped button ids, in bar order, so
        # `on_overflow(id, rect, hidden)` can build the `»` menu without
        # redoing the width budget itself -- gated the same way.
        if "Toolbar" in event:
            widget_id, activation = event["Toolbar"]
            if isinstance(activation, dict):
                for variant_name, callback_name in (
                    ("MenuRequested", "on_menu"),
                    ("OverflowRequested", "on_overflow"),
                ):
                    payload = activation.get(variant_name)
                    if payload is None:
                        continue
                    callback = self._registry.get(widget_id, {}).get(callback_name)
                    if callback is None:
                        return False
                    full_args: Tuple[Any, ...] = (payload["id"], payload["rect"])
                    if variant_name == "OverflowRequested":
                        full_args = full_args + (payload["hidden"],)
                    n = _bindable_prefix_len(callback, full_args)
                    self._invoke_callback(callback, *full_args[:n])
                    return True

        # A `MultiSectionView` section body's own event, wrapped under
        # `MultiSectionViewEvent::Body(section, Box<UiEvent>)`: recurse
        # into `_dispatch` with that inner `UiEvent` first, so a body
        # built by `TableBody`/... (registered under its own id through
        # `MultiSectionView`'s `extra_callbacks`) dispatches exactly like
        # a standalone node of that same kind would. Falls back to the
        # view's own `on_body_event(section, event)` for a body with no
        # callback of its own registered for this event -- a raw
        # `SectionBody` dict, or a shape this layer hasn't special-cased.
        # Doesn't `return` for any other `MultiSectionViewEvent` variant,
        # so those still reach `_CONTAINER_EVENT_MAP`'s own entry below.
        if "MultiSectionView" in event:
            widget_id, activation = event["MultiSectionView"]
            if isinstance(activation, dict) and "Body" in activation:
                section_idx, inner = activation["Body"]
                if self._dispatch(inner):
                    return True
                callback = self._registry.get(widget_id, {}).get("on_body_event")
                if callback is not None:
                    self._invoke_callback(callback, section_idx, inner)
                    return True
                return False

        for container, variants in _CONTAINER_EVENT_MAP.items():
            if container not in event:
                continue
            widget_id, activation = event[container]
            if isinstance(activation, str):
                # A unit variant (no payload) arrives as a bare string, e.g.
                # `Breadcrumbs`' own `EditRequested`.
                entry = variants.get(activation)
                if entry is None:
                    return False
                callback_name, extract_args = entry
                callback = self._registry.get(widget_id, {}).get(callback_name)
                if callback is not None:
                    self._invoke_callback(callback, *extract_args({}))
                    return True
                return False
            if not isinstance(activation, dict):
                return False
            for variant_name, (callback_name, extract_args) in variants.items():
                if variant_name in activation:
                    callback = self._registry.get(widget_id, {}).get(callback_name)
                    if callback is not None:
                        self._invoke_callback(callback, *extract_args(activation[variant_name]))
                        return True
                    return False
            return False

        return False

    # --- thin passthroughs to the wrapped QuiApp -----------------------------

    def step(self) -> bool:
        return self.qui.step()

    def run(self, max_steps: int = 0) -> bool:
        return self.qui.run(max_steps)

    def push_event(self, event: Any) -> None:
        self.qui.push_event(event)

    def push_key_event(self, ch: int) -> None:
        self.qui.push_key_event(ch)

    def screen(self) -> str:
        return self.qui.screen()

    def screen_contains(self, needle: str) -> bool:
        return self.qui.screen_contains(needle)

    def widget_state(self, widget_id: str) -> Optional[Dict[str, Any]]:
        return cast(Optional[Dict[str, Any]], self.qui.widget_state(widget_id))

    def run_tui(self, mouse: bool = True) -> None:
        self.qui.run_tui(mouse)

    def run_native(self, **kwargs: Any) -> None:
        self.qui.run_native(**kwargs)

    async def run_async(self, *, fallback_interval: Optional[float] = None) -> None:
        """Drives this app's own `step()`/render from the currently running
        asyncio loop. See `quadraui.aio.run`'s own doc for the full
        contract."""
        from quadraui.aio import run as _aio_run  # local import: avoids a cycle

        kwargs: Dict[str, float] = (
            {} if fallback_interval is None else {"fallback_interval": fallback_interval}
        )
        await _aio_run(self.qui, **kwargs)


class ShellApp(App):
    """An `App` that is always wrapped in shell chrome: `view()` renders
    into the main content, beside an activity bar, a sidebar and an optional
    tabbed bottom panel.

    `shell` is a mapping: `config` (the `ShellConfig` dict: `title`,
    `panels`, `bottom_items`, `bottom_panel`, ...), and optionally
    `sidebar_view`, `bottom_panel_view`, `title_bar_view` and `status_bar_view`
    (each a `view()`-style callable painted into the sidebar body, under the
    bottom panel's tab strip, and into the title / status bar -- the config
    needs `has_title_bar` / `has_status_bar`),
    `on_shell_event` and `on_bottom_panel_event` (called with the pythonized
    `ShellEvent` / `BottomPanelEvent`). `app.shell` changes the shell from app
    code: `show_panel`, `show_bottom_tab`, `toggle_sidebar`,
    `set_sidebar_visible`, `toggle_bottom_panel`, `set_bottom_panel_visible`.
    """

    def __init__(self, width: int = 80, height: int = 24, *, shell: Mapping[str, Any], **kwargs: Any) -> None:
        if "config" not in shell:
            raise TypeError("ShellApp needs shell={'config': {...}}")
        super().__init__(width, height, shell=shell, **kwargs)
