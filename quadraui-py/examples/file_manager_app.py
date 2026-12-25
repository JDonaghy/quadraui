"""`examples/file_manager.py`, ported onto `quadraui.app`: the same
cross-backend two-pane file manager (lazily-loaded folders-only tree on the
left, one closable, draggable-to-reorder data-table tab per opened folder
on the right, a live status bar), but every interactive leaf now carries
its own `on_*`
callback instead of `FileManager._handle` switching on widget id and event
shape. Scroll, the split ratio, the active tab, and the tree's own
selection/navigation state are all framework-owned widget state -- nothing
here reads or writes any of them directly. The one exception is which
branches are open: `FileManager.expanded` mirrors it (seeded with the root,
grown by `on_toggle_expand` and by drilling into a subfolder from the
details pane) so it can be pinned back onto the tree's own `expanded`
field -- the widget still owns every expand/collapse the user makes that
this app never explicitly names.

The folder tree is one `TreeTable` node with no raw `tree_table_controller`
dict: a folder's own absolute path is its node id,
a `has_children` branch with no `children` of its own is read lazily
through `on_children_requested` the first time it is expanded, and
row navigation and the chevron both route through the widget's own
key/mouse handling -- this app never flattens the tree or tracks a cursor
row by hand. Each details tab is one `Table` node with no raw `data_table`
dict either: rows striped, a totals footer, the cursor row echoed back as
`selected`, a header click re-sorting through `on_sort`, a divider drag
kept as a `column_overrides` width, and a right-click naming the entry in
the status bar.

`v` toggles each tab between that `Table` and an `IconGrid` -- the same
contents (name, size, folder-vs-file) as a 2D grid of icon/label tiles
instead of rows, with no raw `icon_grid` dict either: arrow keys move the
tile cursor, `on_activate` drills into a subfolder or reports a file's size
the same way the table's double-click/Enter does, and a right-click names
the tile in the status bar.

Above the tree sits a standalone `TextField` (`fm:filter`, no `Form` around
it, no raw `text_field` dict): `on_change` keeps a live substring filter on
the tree's own subfolder names (`tree_node`'s own `name_filter`), and
`on_cancel` -- Escape while it holds focus -- clears it, since
`quadraui::TextField` has no Escape behaviour of its own for this layer's
default quit keys to not steal otherwise.

An Explorer-style address bar sits above the whole body split: one
`Breadcrumbs` node (`fm:breadcrumbs`, no raw `breadcrumbs` dict) naming
every ancestor of the cursored folder. `on_click` jumps straight to the
clicked ancestor; `on_edit_request` (a click past the last crumb) and
`on_crumb_menu` (a right-click on one) both just name themselves in the
status bar -- see `FileManager._breadcrumbs_pane`.

Interaction, and the headless/`--tui`/`--native` run modes, are close to
`file_manager.py`'s own docstring -- see that module for the walkthrough of
what each key/click does. `--dump` (the raw-descriptor inspection mode) is
not ported here -- it has nothing to do with the app layer this port
exists to demonstrate, and re-adding its ~100 lines of inspection plumbing
would undercut the shorter-and-with-no-manual-bookkeeping point of the
port. Pass anything other than `--tui`/`--native` (including `--dump`) and
this module falls back to the headless demo.

One wire-level difference from the original: a details tab's own id is
`Tabs`' auto-id convention (`"<tabs_id>:tab:<index>"`, here `"fm:tabs:tab:0"`,
...) rather than the original's bare `"tab:0"` -- harmless (nothing reads a
tab id directly), but worth knowing if you diff the two examples' screens.
"""

from __future__ import annotations

import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import TYPE_CHECKING, Dict, Literal, Tuple

from quadraui.app import (
    App,
    Breadcrumbs,
    Column as VStack,
    IconGrid,
    Menu,
    MenuBar,
    MenuItem,
    MenuSeparator,
    Node as AppNode,
    SidebarPanel,
    Split,
    StatusBar,
    Tab,
    Table,
    Tabs,
    TextDisplay,
    TextField,
    Toolbar,
    TreeTable,
    key_name,
)

if TYPE_CHECKING:
    from quadraui.wire import (
        Color,
        Column,
        Crumb,
        DataRow,
        Icon,
        IconGridItem,
        Key,
        StatusBarSegment,
        StyledText,
        ToolbarButton,
        TreeTableControllerNode,
        UiEvent,
    )

ViewMode = Literal["table", "icons"]


@dataclass
class Node:
    """One filesystem entry in the lazily-scanned model -- see
    `file_manager.py`'s own `Node` for `children is None`'s meaning. No
    `expanded` field: which branches are open is kept by the tree pane's
    own `TreeTable` node, keyed by `str(path)` (see `tree_node`), and
    mirrored onto `FileManager.expanded`."""

    name: str
    path: Path
    is_dir: bool
    size_bytes: int | None = None
    parent: "Node | None" = field(default=None, repr=False)
    children: list["Node"] | None = None
    load_error: bool = False

    def subdirs(self) -> list["Node"]:
        return [c for c in (self.children or ()) if c.is_dir]


def _safe_size(path: Path) -> int | None:
    try:
        return path.stat().st_size
    except OSError:
        return None


def _sort_key(node: Node) -> tuple[bool, str]:
    return (not node.is_dir, node.name.lower())


def load_children(node: Node) -> None:
    if not node.is_dir:
        return
    try:
        entries = [c for c in node.path.iterdir() if not c.name.startswith(".")]
    except OSError:
        node.children = []
        node.load_error = True
        return
    kids = [
        Node(
            name=child.name,
            path=child,
            is_dir=child.is_dir(),
            size_bytes=None if child.is_dir() else _safe_size(child),
            parent=node,
        )
        for child in entries
    ]
    kids.sort(key=_sort_key)
    node.children = kids
    node.load_error = False


def ensure_loaded(node: Node) -> None:
    if node.is_dir and node.children is None:
        load_children(node)


def build_root(root_path: Path) -> Node:
    root = Node(name=root_path.name or str(root_path), path=root_path, is_dir=root_path.is_dir())
    ensure_loaded(root)
    return root

# Resent unchanged every frame, so the body split's ratio resolves as
# uncontrolled from the second frame on -- see `Split`'s own doc.
BODY_SPLIT_RATIO = 0.3

# Untitled -- the details table on the right already has its own "Name"
# header, and giving the tree pane the same title would make a header
# click ambiguous about which pane it means. The header row itself still
# paints (as a blank row) and is still clickable -- it sorts the tree,
# same as any other `TreeTable` header.
TREE_COLUMNS: "list[Column]" = [{"title": "", "width": {"Flex": 1.0}}]
FOLDER_ICON: "Icon" = {"glyph": "\U0001f4c1", "fallback": "/", "color": None}
FILE_ICON: "Icon" = {"glyph": "\U0001f4c4", "fallback": " ", "color": None}


def _styled_text(text: str) -> "StyledText":
    return {"spans": [{"text": text, "fg": None, "bg": None}]}


def _node_id(node: Node) -> str:
    """`node`'s own `TreeTableControllerNode` id: its absolute path,
    which is already the stable, app-chosen key `TreeTable` wants."""
    return str(node.path)


def tree_node(node: Node, by_id: Dict[str, Node], name_filter: str = "") -> "TreeTableControllerNode":
    """`node` as a `TreeTableControllerNode`, recording it (and every
    descendant this call reaches) into `by_id` so a later callback can
    resolve the id a `TreeTable` event names back to its own `Node`. A
    folder whose own `children` have not been read yet (`None`) is a lazy
    branch with no `children` key of its own -- expanding it for the
    first time is what fires `on_children_requested` below.

    `name_filter`, lower-cased, hides a subfolder whose own name doesn't
    contain it -- the live filter the `fm:filter` `TextField` above the
    tree pane drives through `FileManager._on_filter_change`. It applies
    at every depth (each recursive call passes it on), so a non-matching
    folder hides its whole subtree, matching descendants included, and an
    expanded matching folder still hides any of its own children that
    don't match. It never hides `node` itself, only its children, so
    filtering the root's own subfolders can't make the tree pane empty
    outright."""
    by_id[_node_id(node)] = node
    payload: "TreeTableControllerNode" = {
        "id": _node_id(node),
        "cells": [_styled_text(node.name)],
        "icon": FOLDER_ICON,
    }
    if node.children is None:
        payload["has_children"] = True
    else:
        subdirs = [c for c in node.subdirs() if not name_filter or name_filter in c.name.lower()]
        if subdirs:
            payload["has_children"] = True
            payload["children"] = [tree_node(child, by_id, name_filter) for child in subdirs]
    return payload

_SIZE_UNITS = ("B", "KB", "MB", "GB", "TB")


def _human_size(n: int | None) -> str:
    if n is None:
        return ""
    size = float(n)
    i = 0
    while size >= 1024 and i < len(_SIZE_UNITS) - 1:
        size /= 1024
        i += 1
    return f"{int(size)} {_SIZE_UNITS[i]}" if i == 0 else f"{size:.1f} {_SIZE_UNITS[i]}"


# A details table's sort: `(column, ascending)`. Column 0 keeps folders
# ahead of files in either direction, the way a file manager lists them.
DetailsSort = Tuple[int, bool]
DEFAULT_SORT: DetailsSort = (0, True)


def sorted_children(folder: Node, sort: DetailsSort = DEFAULT_SORT) -> list[Node]:
    """`folder`'s children in the order its details table shows them."""
    col, ascending = sort
    children = list(folder.children or [])
    if col == 1:
        children.sort(key=lambda c: (c.size_bytes or 0, c.name.lower()), reverse=not ascending)
    elif col == 2:
        children.sort(key=lambda c: (c.is_dir, c.name.lower()), reverse=not ascending)
    else:
        dirs = sorted((c for c in children if c.is_dir), key=lambda c: c.name.lower(), reverse=not ascending)
        files = sorted((c for c in children if not c.is_dir), key=lambda c: c.name.lower(), reverse=not ascending)
        children = dirs + files
    return children


def details_rows(folder: Node, sort: DetailsSort = DEFAULT_SORT) -> list["DataRow"]:
    """The data_table rows for one opened folder's contents, in `sort`
    order (subfolders first by default), a trailing "/" marking a
    navigable row."""
    children = sorted_children(folder, sort)
    if not children:
        note = "(unreadable)" if folder.load_error else "(empty folder)"
        return [{"cells": [_styled_text(note), _styled_text(""), _styled_text("")]}]
    rows: list["DataRow"] = []
    for child in children:
        name = f"{child.name}/" if child.is_dir else child.name
        kind = "folder" if child.is_dir else "file"
        size = "" if child.is_dir else _human_size(child.size_bytes)
        rows.append({"cells": [_styled_text(name), _styled_text(size), _styled_text(kind)]})
    return rows


def icon_grid_tiles(folder: Node, sort: DetailsSort = DEFAULT_SORT) -> list["IconGridItem"]:
    """`details_rows`' own contents, as `IconGrid` tiles instead of table
    rows -- the same `sorted_children` order, folder icon vs. file icon,
    and empty/unreadable placeholder."""
    children = sorted_children(folder, sort)
    if not children:
        note = "(unreadable)" if folder.load_error else "(empty folder)"
        return [{"id": "fm:icons:empty", "icon": FILE_ICON, "label": _styled_text(note)}]
    tiles: list["IconGridItem"] = []
    for child in children:
        name = f"{child.name}/" if child.is_dir else child.name
        tile: "IconGridItem" = {
            "id": _node_id(child),
            "icon": FOLDER_ICON if child.is_dir else FILE_ICON,
            "label": _styled_text(name),
        }
        if not child.is_dir:
            tile["detail"] = _styled_text(_human_size(child.size_bytes))
        tiles.append(tile)
    return tiles


def details_footer(folder: Node) -> "DataRow":
    """The pinned totals row under a details table."""
    children = folder.children or []
    files = [c for c in children if not c.is_dir]
    total = sum(c.size_bytes or 0 for c in files)
    count = f"{len(children)} item{'s' if len(children) != 1 else ''}"
    return {"cells": [_styled_text(count), _styled_text(_human_size(total) if files else ""), _styled_text("")]}

DETAILS_COLUMNS: "list[Column]" = [
    {"title": "Name", "width": {"Flex": 2.0}, "align": "Left"},
    {"title": "Size", "width": {"Flex": 1.0}, "align": "Right"},
    {"title": "Kind", "width": {"Flex": 1.0}, "align": "Left"},
]

_TOOLBAR_BUTTONS: "list[ToolbarButton]" = [
    {"Action": {"id": "fm:k:move", "label": "↑↓ Move"}},
    {"Action": {"id": "fm:k:expand", "label": "→ Expand"}},
    {"Action": {"id": "fm:k:collapse", "label": "← Collapse"}},
    {"Action": {"id": "fm:k:open", "label": "↵ Open"}},
    {"Action": {"id": "fm:k:refresh", "label": "r Refresh"}},
    {"Action": {"id": "fm:k:view", "label": "v View"}},
]
TOOLBAR = Toolbar(id="fm:toolbar", buttons=_TOOLBAR_BUTTONS)

_STATUS_FG: "Color" = {"r": 220, "g": 220, "b": 230, "a": 255}
_STATUS_BG: "Color" = {"r": 30, "g": 32, "b": 48, "a": 255}
_STATUS_ACCENT: "Color" = {"r": 245, "g": 224, "b": 138, "a": 255}


def _segment(text: str, *, accent: bool = False, bold: bool = False) -> "StatusBarSegment":
    return {"text": text, "fg": _STATUS_ACCENT if accent else _STATUS_FG, "bg": _STATUS_BG, "bold": bold}


class FileManager:
    """Holds the lazily-scanned model and the live UI state `view`/the
    node callbacks below share. Build one, then call `run_*` for a real
    backend or drive it headlessly with `push_event`/`step`."""

    def __init__(self, root_path: Path, width: int = 100, height: int = 30):
        self.root = build_root(root_path)
        self.height = height
        self.cursor: Node = self.root
        self.open: list[Node] = []
        self.message = ""
        # Live, lower-cased substring filter on the tree pane's own
        # subfolder names -- `fm:filter`'s `TextField` below.
        self.filter = ""
        self.sort: DetailsSort = DEFAULT_SORT
        self.column_widths: list[float | None] = [None] * len(DETAILS_COLUMNS)
        self.detail_cursor: dict[Path, int] = {}
        # Which widget each open tab's contents render as -- `v` toggles it;
        # both share `self.detail_cursor` for the cursor tile/row, since
        # they index the same `sorted_children(folder, self.sort)` list.
        self.view_mode: ViewMode = "table"
        self._by_id: Dict[str, Node] = {}
        # Pinned onto the tree's own `expanded` field every render -- see
        # the module docstring. Starts with the root open so the pane
        # doesn't start on a single collapsed row.
        self.expanded: set[str] = {_node_id(self.root)}
        self.app = App(width, height, view=self._view, on_event=self._on_event)
        self.actions = self.app.actions
        self._focus_tree()

    # --- navigation helpers --------------------------------------------------

    def _focus_tree(self) -> None:
        """Keyboard focus starts nowhere; a real terminal gives the tree
        its first click or Tab before a key does anything, but a plain
        top-level key the headless harness (and `_run_headless` below)
        sends has no such gesture in front of it -- so the tree pane
        starts focused the same way a mouse click would leave it."""
        self.app.push_event({"FocusChanged": "fm:tree"})
        self.app.step()

    def _reveal(self, node: Node) -> None:
        """Expand every ancestor of `node` so its own row is visible in
        the tree pane the next render -- what drilling into a subfolder
        from the details pane calls."""
        parent = node.parent
        while parent is not None:
            self.expanded.add(_node_id(parent))
            parent = parent.parent

    def _open(self, node: Node | None = None) -> None:
        """Open `node` (default: the cursor) as a details tab, expanding it;
        focus its tab if already open. A file just reports itself."""
        node = node or self.cursor
        if not node.is_dir:
            self.message = f"{node.name} ({_human_size(node.size_bytes)})"
            return
        ensure_loaded(node)
        for i, existing in enumerate(self.open):
            if existing.path == node.path:
                self.actions.apply_tab_activated("fm:tabs", i)
                return
        self.open.append(node)
        self.actions.apply_tab_activated("fm:tabs", len(self.open) - 1)

    def _refresh(self) -> None:
        node = self.cursor
        if node.is_dir:
            node.children = None
            ensure_loaded(node)
            self.message = f"reloaded {node.name}"

    def _close_tab(self, index: int) -> None:
        if 0 <= index < len(self.open):
            del self.open[index]

    def _reorder_tab(self, from_index: int, to_index: int) -> None:
        """A tab drag completed: keep `self.open` -- the order the next
        render's `Tabs(...)` walks to build its tab list -- in sync with
        the strip's own already-applied reorder."""
        if 0 <= from_index < len(self.open) and 0 <= to_index < len(self.open):
            folder = self.open.pop(from_index)
            self.open.insert(to_index, folder)

    def _on_tree_children_requested(self, node_id: str) -> None:
        """A lazy branch (`has_children` with no `children` of its own) was
        expanded for the first time: read its real subfolders and resend
        them on the next render -- `TreeTable` paints a placeholder row
        until then."""
        node = self._by_id.get(node_id)
        if node is not None:
            ensure_loaded(node)

    def _on_tree_select(self, node_id: str) -> None:
        node = self._by_id.get(node_id)
        if node is not None:
            self.cursor = node
            self.message = ""

    def _on_tree_activate(self, node_id: str) -> None:
        node = self._by_id.get(node_id)
        if node is not None:
            self.cursor = node
            self._open(node)

    def _on_filter_change(self, value: str) -> None:
        self.filter = value

    def _on_filter_cancel(self) -> None:
        """Escape while the filter box is focused: clear it, rather than
        the default quit keys this layer would otherwise read it as (the
        box has already claimed the key either way -- see `TextField`'s
        own doc on why Escape needs an explicit `on_cancel` here)."""
        self.filter = ""

    def _on_tree_toggle_expand(self, node_id: str, expand: bool) -> None:
        """Mirror the user's own chevron/key expand/collapse into
        `self.expanded`, so the next render's `expanded=` keeps pinning
        every branch the app already knows is open -- not just the root
        -- rather than resending a stale value that would snap an
        unrelated branch back to however it last was."""
        if expand:
            self.expanded.add(node_id)
        else:
            self.expanded.discard(node_id)

    def _activate_detail(self, folder: Node, idx: int) -> None:
        """A details-table row was activated (double-click or Enter): drill
        into a subfolder, or report a file's size. Bound to `folder`
        directly by `_details_pane`'s own closure -- no id parsing needed
        to recover which tab this came from. Drilling in moves the
        tracked cursor (and the tree's pinned `selected_id`) and reveals
        the subfolder's own row by expanding its ancestors (`_reveal`) --
        it does not expand the subfolder itself, the same as clicking its
        chevron would leave it."""
        children = sorted_children(folder, self.sort)
        if not (0 <= idx < len(children)):
            return
        child = children[idx]
        if child.is_dir:
            ensure_loaded(child)
            self.cursor = child
            self._reveal(child)
            self._open(child)
        else:
            self.message = f"{child.name} ({_human_size(child.size_bytes)})"

    # --- view + global keys ---------------------------------------------------

    def _details_pane(self) -> AppNode:
        if not self.open:
            return TextDisplay(
                [{"spans": [{"text": "Select a folder and press Enter to open it.", "fg": None, "bg": None}]}],
                id="fm:empty",
            )

        tabs = [
            Tab(self._details_view(i, folder), title=folder.name, closable=True)
            for i, folder in enumerate(self.open)
        ]
        return Tabs(tabs, id="fm:tabs", closable=True, on_close=self._close_tab, on_reorder=self._reorder_tab)

    def _details_view(self, index: int, folder: Node) -> AppNode:
        """One details tab's contents, as whichever widget `self.view_mode`
        currently names."""
        if self.view_mode == "icons":
            return self._details_grid(index, folder)
        return self._details_table(index, folder)

    def _toggle_view_mode(self) -> None:
        self.view_mode = "icons" if self.view_mode == "table" else "table"

    def _details_table(self, index: int, folder: Node) -> AppNode:
        """One details tab's table. Each callback closes over `folder`, so
        no id parsing is needed to recover which tab an event came from."""

        def on_activate(idx: int) -> None:
            self._activate_detail(folder, idx)

        def on_select(idx: int) -> None:
            self.detail_cursor[folder.path] = idx

        def on_context_menu(idx: int, _position: object) -> None:
            children = sorted_children(folder, self.sort)
            if 0 <= idx < len(children):
                self.detail_cursor[folder.path] = idx
                self.message = f"menu: {children[idx].name}"

        return Table(
            DETAILS_COLUMNS,
            details_rows(folder, self.sort),
            id=f"fm:grid:{index}",
            selected=self.detail_cursor.get(folder.path),
            sort=self.sort,
            striped=True,
            column_overrides=self.column_widths,
            footer=details_footer(folder),
            on_activate=on_activate,
            on_select=on_select,
            on_sort=self._on_sort,
            on_column_resized=self._on_column_resized,
            on_context_menu=on_context_menu,
        )

    def _details_grid(self, index: int, folder: Node) -> AppNode:
        """The icon-view counterpart of `_details_table`: the same
        contents, as a 2D grid of icon/label tiles. A distinct id
        (`fm:icons:{index}`, not `_details_table`'s `fm:grid:{index}`) --
        the widgets are different kinds, so each keeps its own
        engine-held selection/scroll state even though both read and
        write the same `self.detail_cursor` entry."""

        def on_activate(idx: int) -> None:
            self._activate_detail(folder, idx)

        def on_select(idx: int) -> None:
            self.detail_cursor[folder.path] = idx

        def on_context_menu(idx: int, _position: object) -> None:
            children = sorted_children(folder, self.sort)
            if 0 <= idx < len(children):
                self.detail_cursor[folder.path] = idx
                self.message = f"menu: {children[idx].name}"

        return IconGrid(
            icon_grid_tiles(folder, self.sort),
            id=f"fm:icons:{index}",
            selected=self.detail_cursor.get(folder.path),
            on_activate=on_activate,
            on_select=on_select,
            on_context_menu=on_context_menu,
        )

    def _on_sort(self, col: int, ascending: bool) -> None:
        """A header click: re-sort every details table, dropping each
        table's cursor since its row no longer means the same entry."""
        self.sort = (col, ascending)
        self.detail_cursor.clear()

    def _on_column_resized(self, col: int, overrides: list[float | None]) -> None:
        """`overrides` is the complete, reciprocal-resized
        `column_overrides` -- the dragged column `col` and the one it
        traded space with -- so it replaces `column_widths` wholesale
        rather than writing just `overrides[col]`."""
        if len(overrides) == len(self.column_widths):
            self.column_widths = overrides
        # A length mismatch means the event is stale for a table whose
        # columns have since changed shape; drop it rather than risk
        # applying widths to the wrong columns.

    def _on_menu_activate(self, item_id: str) -> None:
        """The one `MenuBar(..., on_activate=...)` callback, naming the
        item by id -- the same actions `o`/`r`/`v`/`q` already bind, so
        the menu bar is a second route to each rather than its own logic."""
        if item_id == "menu:file:open":
            self._open()
        elif item_id == "menu:file:refresh":
            self._refresh()
        elif item_id == "menu:file:quit":
            self.app.quit()
        elif item_id == "menu:view:toggle":
            self._toggle_view_mode()

    def _menu_bar(self) -> AppNode:
        return MenuBar(
            [
                Menu(
                    "&File",
                    [
                        MenuItem("Open", id="menu:file:open", key_equivalent="Enter"),
                        MenuItem("Refresh", id="menu:file:refresh", key_equivalent="r"),
                        MenuSeparator(),
                        MenuItem("Quit", id="menu:file:quit", key_equivalent="q"),
                    ],
                    id="menu:file",
                ),
                Menu(
                    "&View",
                    [
                        MenuItem(
                            "Toggle Table/Icons",
                            id="menu:view:toggle",
                            key_equivalent="v",
                            checked=self.view_mode == "icons",
                        ),
                    ],
                    id="menu:view",
                ),
            ],
            id="fm:menu_bar",
            on_activate=self._on_menu_activate,
        )

    def _crumb_chain(self, node: Node) -> list[Node]:
        """`node`'s own ancestors, root first, `node` itself last -- the
        order `_breadcrumbs_pane` renders as one `Crumb` per folder."""
        chain = []
        current: Node | None = node
        while current is not None:
            chain.append(current)
            current = current.parent
        chain.reverse()
        return chain

    def _breadcrumbs_pane(self) -> AppNode:
        """An Explorer-style address bar naming every ancestor of
        `self.cursor`, with no raw `breadcrumbs` dict. Clicking a crumb
        (`on_click`) moves the cursor straight to that ancestor and
        reveals it in the tree pane, the same "jump to a folder" `_open`'s
        own tab-activation path already does for a double-click.
        `on_edit_request` -- a click on the bar's own empty trailing
        space -- and `on_crumb_menu` -- a right-click on a crumb -- both
        just report themselves in the status bar; a real "Go to Folder"
        text field is one more `TextField` away but adds nothing to this
        port's own point."""
        chain = self._crumb_chain(self.cursor)
        crumbs: "list[Crumb]" = [{"text": node.name or str(node.path)} for node in chain]

        def on_click(index: int) -> None:
            if 0 <= index < len(chain):
                target = chain[index]
                self.cursor = target
                self._reveal(target)
                self.message = ""

        def on_edit_request() -> None:
            self.message = "Go to Folder…"

        def on_crumb_menu(index: int, _position: object) -> None:
            if 0 <= index < len(chain):
                self.message = f"menu: {chain[index].name}"

        return Breadcrumbs(
            crumbs,
            id="fm:breadcrumbs",
            on_click=on_click,
            on_edit_request=on_edit_request,
            on_crumb_menu=on_crumb_menu,
            size="content",
        )

    def _status_leaf(self) -> AppNode:
        node = self.cursor
        count_text = "unopened" if node.children is None else f"{len(node.children)} items"
        left = [_segment(f" {node.name} ", accent=True, bold=True), _segment(f" {count_text} ")]
        if self.message:
            left.append(_segment(f" {self.message} "))
        open_n = len(self.open)
        right = [_segment(f" {open_n} tab{'s' if open_n != 1 else ''} ")] if open_n else [_segment(" no tabs ")]
        return StatusBar(left, right, id="fm:status")

    def _view(self) -> AppNode:
        by_id: Dict[str, Node] = {}
        nodes = [tree_node(self.root, by_id, self.filter.lower())]
        self._by_id = by_id
        tree = TreeTable(
            TREE_COLUMNS,
            nodes,
            id="fm:tree",
            selected_id=_node_id(self.cursor),
            expanded=sorted(self.expanded),
            has_focus=True,
            on_children_requested=self._on_tree_children_requested,
            on_select=self._on_tree_select,
            on_activate=self._on_tree_activate,
            on_toggle_expand=self._on_tree_toggle_expand,
        )
        filter_field = TextField(
            self.filter,
            id="fm:filter",
            placeholder="Filter folders…",
            on_change=self._on_filter_change,
            on_cancel=self._on_filter_cancel,
            size="content",
        )
        tree_pane = VStack(filter_field, tree)
        body = Split(tree_pane, self._details_pane(), id="fm:split", ratio=BODY_SPLIT_RATIO)
        chrome = SidebarPanel(body, id="fm:chrome", toolbar=TOOLBAR)
        # Two rows above this split are now the menu bar's and the
        # breadcrumbs address bar's own (`VStack`'s first two children
        # below), so the ratio aims for exactly one row of
        # `self.height - 2`, not `self.height` -- the same "status bar
        # gets exactly one row" target the original (menu-bar-less) ratio
        # had, just rebased onto the smaller remainder.
        h = max(self.height - 2, 2)
        outer = Split(
            chrome,
            self._status_leaf(),
            id="fm:outer",
            orientation="vertical",
            ratio=(h - 1) / h,
            first_min=3.0,
            second_min=1.0,
        )
        return VStack(self._menu_bar(), self._breadcrumbs_pane(), outer)

    def _on_event(self, event: "UiEvent") -> None:
        """Only truly global input lands here: row navigation, expand and
        collapse are the tree's own key handling now (claimed before this
        is ever reached), and every click/row-activation the view's own
        node callbacks above already claim never reaches this at all
        (`App._dispatch` returns `True` for those). `o` is this app's own
        extra "open" shortcut (`Enter` already opens through
        `on_activate`); `r` refreshes the cursored folder; `v` toggles the
        details pane between `Table` and `IconGrid`."""
        name = key_name(event)
        if name is None:
            return
        if name == "o":
            self.message = ""
            self._open()
        elif name == "r":
            self.message = ""
            self._refresh()
        elif name == "v":
            self.message = ""
            self._toggle_view_mode()


class _Quit(Exception):
    """Raised from `_on_event` to unwind out of `run_tui()`/`run_native()`."""


def _wrap_quit(fm: FileManager) -> None:
    inner = fm._on_event

    def on_event(event: "UiEvent") -> None:
        if key_name(event) in ("q", "Escape"):
            raise _Quit
        inner(event)

    # `set_on_event` adds to the handler chain; clear it first so `inner`
    # runs once, through this wrapper, rather than also on its own.
    fm.app.set_on_event(None)
    fm.app.set_on_event(on_event)

UP_KEY: "Key" = {"Named": "Up"}
DOWN_KEY: "Key" = {"Named": "Down"}
LEFT_KEY: "Key" = {"Named": "Left"}
RIGHT_KEY: "Key" = {"Named": "Right"}
ENTER_KEY: "Key" = {"Named": "Enter"}
VIEW_KEY: "Key" = {"Char": "v"}


def _key_event(key: "Key") -> "UiEvent":
    return {"KeyPressed": {"key": key, "modifiers": {"shift": False, "ctrl": False, "alt": False, "cmd": False}, "repeat": False}}


def _run_headless(fm: FileManager) -> None:
    """Expand a folder, open it as a tab, drill into a subfolder from its
    details table, then print the final screen -- and, below that, the
    same tab's `v`-toggled icon view."""
    steps: "list[UiEvent]" = [
        _key_event(DOWN_KEY),
        _key_event(RIGHT_KEY),
        _key_event(ENTER_KEY),
        {"DataTable": ("fm:grid:0", {"RowDoubleClicked": {"idx": 0}})},
    ]
    for event in steps:
        fm.app.push_event(event)
        fm.app.step()
    print(fm.app.screen())
    fm.app.push_event(_key_event(VIEW_KEY))
    fm.app.step()
    print("\n--- icon view (v) ---\n")
    print(fm.app.screen())
    open_names = [n.name for n in fm.open]
    split_state = fm.app.widget_state("fm:split") or {}
    tabs_state = fm.app.widget_state("fm:tabs") or {}
    print(
        f"\ncursor={fm.cursor.name}  open_tabs={open_names}  "
        f"active_tab={tabs_state.get('active_tab')}  "
        f"split_ratio={split_state.get('ratio')}  "
        f"tree_expanded={sorted(Path(n).name or n for n in fm.expanded)}"
    )


if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    flags = {a for a in sys.argv[1:] if a.startswith("--")}
    root = Path(args[0]) if args else Path.cwd()

    fm = FileManager(root.resolve())

    if "--tui" in flags:
        _wrap_quit(fm)
        try:
            fm.app.run_tui()
        except _Quit:
            pass
    elif "--native" in flags:
        _wrap_quit(fm)
        try:
            fm.app.run_native(title="quadraui file manager")
        except _Quit:
            pass
    else:
        _run_headless(fm)
