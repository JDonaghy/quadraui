"""A Beekeeper-Studio-style SQL client built on `quadraui.app`: the reference
for building a large quadraui app in Python.

The same app exists for Rust (`quadraui/examples/common/db_client_app.rs`)
and Node (`quadraui-node/examples/db_client_app.ts`); every construct here
maps one to one onto the Node version, with snake_case names and `on_*`
callbacks. What is where:

* **Shell chrome** -- `ShellApp` paints the activity bar, sidebar, bottom
  panel (Output / Terminal) and the title and status bars around `view()`.
  `shell=` carries the config and one view callable per region.
* **Sidebar** -- a `ComboBox` plus a connection -> schema -> table `Tree`,
  or an `IconGrid` of connection cards. The tree's expansion and cursor are
  app state (`collapsed`, `tree_cursor`), sent back on every render. A
  second sidebar panel hosts the AI assistant (`Chat` over a `ChatModel`).
* **Query tab** -- `ToolbarStrip`, a `TabBar` of open tables, and a `Split`
  of a `CodeEditor` over a `Table`.
* **Workspace tabs** -- the schema diff, the performance chart, the ER
  diagram, a terminal and a multi-statement result view each open as their
  own closable tab in the `TabBar` (the toolbar, editor and results are
  hidden while one is active).
* **Panes** -- Settings, New Connection, the export wizard and the palette
  are shown while `self.pane` names them.
* **Typed leaves** -- `Palette`, `CommandCenter`, `DiffView`, `Chart`,
  `Terminal` and `Progress` report through callbacks like any other node.
* **Time** -- `App(on_tick=)` drives the toast auto-dismiss, the export
  progress bar, the benchmark run and the AI reply delay.
* **ER diagram** -- a `Widget` subclass: raw pointer and wheel events pan
  and zoom a diagram it paints from `Canvas` draw ops.

State lives on `DbClientApp`; `view()` rebuilds the whole node tree from it
on every frame. Callbacks mutate that state and never touch the app handle
(it is mid-borrow while they run); side effects that cannot wait a frame go
through `self.app.actions`.

Run headless (prints a screen), in a terminal, or in a native window:

    python -m quadraui.examples.db_client_app [--tui|--native]

Keys: Ctrl+K opens the command palette; Ctrl+T/S/W/B are the File and View
menu shortcuts; Up/Down/Left/Right/Enter walk the schema tree; `q` or Escape
quit when no text field has focus.
"""

from __future__ import annotations

import math
import sys
from dataclasses import dataclass, replace
from functools import partial
from pathlib import Path
from typing import TYPE_CHECKING, Any, Callable, Dict, List, Literal, Optional, Tuple, cast

from quadraui import markdown_to_styled
from quadraui.app import (
    Button,
    Chart,
    Chat,
    ChatModel,
    CodeEditor,
    Column,
    ComboBox,
    CommandCenter,
    Component,
    DiffView,
    Document,
    Form,
    IconGrid,
    key_name,
    Menu,
    MenuBar,
    MenuItem,
    MenuSeparator,
    MsvSection,
    MultiSectionView,
    Node,
    NumberField,
    Palette,
    PasswordField,
    Progress,
    RadioField,
    Row,
    SelectField,
    ShellApp,
    Split,
    StatusBar,
    TabBar,
    Table,
    TableBody,
    Terminal,
    Text,
    TextAreaField,
    TextField,
    TextInputField,
    ToggleField,
    ToolbarStrip,
    Tree,
    Widget,
)

if TYPE_CHECKING:
    from quadraui.wire import (
        Color,
        Column as WireColumn,
        DataRow,
        DiffHunk,
        DiffPane,
        DiffRow,
        Icon,
        PaletteItem,
        StatusBarSegment,
        StyledText,
        TerminalCell,
        TreeRow,
        TreeStyle,
    )

# --- design tokens -----------------------------------------------------------

ACCENT: "Color" = {"r": 0, "g": 120, "b": 212, "a": 255}
TOOLBAR_BG: "Color" = {"r": 45, "g": 45, "b": 45, "a": 255}
FG: "Color" = {"r": 204, "g": 204, "b": 204, "a": 255}
FG_MUTED: "Color" = {"r": 157, "g": 157, "b": 157, "a": 255}

# The reference's chrome colours, pinned so no widget falls back to a default
# hue. `tab_bar_bg` is shared by the activity bar and the tab bar;
# `separator` also strokes the command-center box.
APP_THEME = {
    "background": "#090909",
    "surface_bg": "#191919",
    "input_bg": "#090909",
    "border_fg": "#3a3a3a",
    "accent_fg": "#0078d4",
    "accent_bg": "#0078d4",
    "tab_bar_bg": "#191919",
    "separator": "#3a3a3a",
}

SEPARATOR = "#3a3a3a"
SIDEBAR_HEADER_PX_HEIGHT = 30
# The sidebar header's view-toggle buttons: a fixed pill height, shorter than the header row
# itself, centred in it via `Button`'s own `height`/`valign` rather than stretching full height.
SIDEBAR_HEADER_BUTTON_PX_HEIGHT = 22
# Inset of the sidebar header label and the connection picker's value from their edges.
SIDEBAR_INSET_PX = 8
TOOLBAR_PX_HEIGHT = 35
TOOLBAR_PX_BUTTON_HEIGHT = 28
TOOLBAR_PX_BUTTON_PADDING = 6
COMMAND_CENTER_PX_HEIGHT = 34
TICK_SECONDS = 0.1
TOAST_SECONDS = 4.0
COMPLETIONS_ID = "db:completions"
COMPLETION_LIMIT = 8
COMPLETION_KEYWORDS = ["SELECT", "FROM", "WHERE", "ORDER", "LIMIT"]
# Approximate top-left of the editor text area, in the host's own units (cells on a terminal).
COMPLETIONS_ORIGIN = (30, 4)
EXPORT_PROGRESS_STEP_PCT = 10
BENCHMARK_SECONDS = 1.0
AI_THINKING_SECONDS = 1.0

# Ctrl+letter shortcuts the menus advertise, mapped to the item each stands
# for. A terminal never delivers a menu's key equivalent, so the app routes
# these itself.
CTRL_SHORTCUTS = {
    "t": "menu:file:new-query",
    "s": "menu:file:save",
    "w": "menu:file:close-tab",
    "b": "menu:view:toggle-sidebar",
}

# The toolbar's actions as (id, label): also the overflow menu's items.
TOOLBAR_ACTIONS = [
    ("db:save", "Save"),
    ("db:run", "Run"),
    ("db:autorun", "Auto-run"),
    ("db:format", "Format"),
    ("db:new-conn", "New Conn"),
    ("db:export", "Export"),
]

OUTPUT_MAX_LINES = 200
TERMINAL_MAX_LINES = 200

PANEL_CONNECTIONS = "panel:connections"
PANEL_SEARCH = "panel:search"
PANEL_HISTORY = "panel:history"
PANEL_EXTENSIONS = "panel:extensions"
PANEL_AI = "panel:ai"
SETTINGS_ITEM = "panel:settings"
BOTTOM_OUTPUT_TAB = "bottom:output"
BOTTOM_TERMINAL_TAB = "bottom:terminal"


ER_TAB_ID = "er"
PERF_TAB_ID = "perf"
TERM_TAB_ID = "term"


def tab_kind_of(tab_id: str) -> str:
    """A tab's kind, derived from its id: a bare table name is a query tab."""
    if tab_id.startswith("diff:"):
        return "diff"
    if tab_id.startswith("mq:"):
        return "mq"
    return {ER_TAB_ID: "er", PERF_TAB_ID: "perf", TERM_TAB_ID: "term"}.get(tab_id, "query")


def tab_label(tab_id: str) -> str:
    kind = tab_kind_of(tab_id)
    if kind == "diff":
        return f"Diff: {tab_id[len('diff:'):]}"
    return {
        "er": "ER Diagram",
        "perf": "Performance",
        "mq": "Multi-statement Query",
        "term": "Terminal",
    }.get(kind, tab_id)


def plain(text: str) -> "StyledText":
    return {"spans": [{"text": text, "fg": None, "bg": None}]}


def status_segment(text: str, *, accent: bool = False, muted: bool = False) -> "StatusBarSegment":
    fg = ACCENT if accent else FG_MUTED if muted else FG
    return {"text": text, "fg": fg, "bg": TOOLBAR_BG, "bold": accent}


class LiveContent(Component):
    """Dialog content that is rebuilt on every render: `show_dialog` walks
    a plain `Node` as it was built, so a dialog whose body changes (the
    export wizard's steps) hands it this instead."""

    def __init__(self, build: Callable[[], Node]) -> None:
        super().__init__()
        self.build = build

    def view(self, state: Dict[str, Any]) -> Node:
        return self.build()


# --- connections and mock query results ----------------------------------------


@dataclass
class Connection:
    name: str
    conn_type: str
    schema: str
    tables: List[str]
    ssl: bool = False


CONNECTIONS = [
    Connection("Local Postgres", "Postgres", "public", ["users", "orders", "products"]),
    Connection("Analytics (read-only)", "Postgres", "analytics", ["events", "sessions"], ssl=True),
]

COLUMNS: Dict[str, List[Tuple[str, str]]] = {
    "users": [("id", "INTEGER PK"), ("name", "TEXT"), ("email", "TEXT"), ("created_at", "TIMESTAMP")],
    "orders": [("id", "INTEGER PK"), ("user_id", "INTEGER FK"), ("total_cents", "INTEGER"), ("placed_at", "TIMESTAMP")],
    "products": [("id", "INTEGER PK"), ("sku", "TEXT"), ("name", "TEXT"), ("price_cents", "INTEGER")],
    "events": [("id", "INTEGER PK"), ("name", "TEXT"), ("user_id", "INTEGER"), ("occurred_at", "TIMESTAMP")],
    "sessions": [("id", "INTEGER PK"), ("user_id", "INTEGER"), ("started_at", "TIMESTAMP"), ("duration_s", "INTEGER")],
}

ROWS: Dict[str, List[List[str]]] = {
    "users": [
        ["1", "Ada Lovelace", "ada@example.com", "2024-01-03"],
        ["2", "Grace Hopper", "grace@example.com", "2024-01-09"],
        ["3", "Alan Turing", "alan@example.com", "2024-02-14"],
    ],
    "orders": [["101", "1", "4299", "2024-03-01"], ["102", "2", "1500", "2024-03-02"]],
    "products": [["1", "SKU-100", "Keyboard", "7999"], ["2", "SKU-200", "Mouse", "2999"]],
    "events": [["1", "page_view", "1", "09:00:01"], ["2", "click", "1", "09:00:04"]],
    "sessions": [["1", "1", "08:59:50", "612"]],
}


def columns_for(table: str) -> List[Tuple[str, str]]:
    return COLUMNS.get(table, [])


def rows_for(table: str) -> List[List[str]]:
    return ROWS.get(table, [])


KEYWORDS = {
    "select", "from", "where", "order", "by", "limit", "insert", "into", "values", "update", "set",
    "delete", "join", "on", "group", "having", "and", "or", "not", "null", "as",
}


def format_sql(sql: str) -> str:
    """Upper-cases SQL keywords and collapses whitespace runs, line by line."""
    lines = []
    for line in sql.split("\n"):
        words = []
        for word in line.split():
            bare = word.lower().rstrip(";")
            words.append(bare.upper() + word[len(bare):] if bare in KEYWORDS else word)
        lines.append(" ".join(words))
    return "\n".join(lines)


# --- schema diff: a deterministic transform of `columns_for(table)` -------------------


def schema_columns_modified(table: str) -> List[Tuple[str, str]]:
    """The "proposed" schema: type-change the first non-PK column, drop the
    last, add `updated_at TIMESTAMPTZ` and `metadata JSONB`."""
    cols = list(columns_for(table))
    if not cols:
        return []
    for i, (name, ty) in enumerate(cols):
        if "PK" not in ty:
            new_ty = "VARCHAR(255)" if ty == "TEXT" else "TIMESTAMPTZ" if ty == "TIMESTAMP" else f"{ty} NOT NULL"
            cols[i] = (name, new_ty)
            break
    cols.pop()
    return cols + [("updated_at", "TIMESTAMPTZ"), ("metadata", "JSONB")]


def format_column(name: str, ty: str) -> str:
    return f"{name:<16}{ty}"


def build_schema_diff(table: str) -> Tuple[str, str, List["DiffHunk"]]:
    """`(left_text, right_text, hunks)` comparing a table's columns with
    their proposed version, matched by name: removed, changed, same, added."""
    left_cols = columns_for(table)
    if not left_cols:
        return "", "", []
    right_cols = schema_columns_modified(table)
    right_by_name = dict(right_cols)
    rows: List["DiffRow"] = []
    for name, ty in left_cols:
        right_ty = right_by_name.get(name)
        if right_ty is None:
            rows.append({"kind": "Removed", "left": format_column(name, ty), "right": None})
        else:
            kind: Literal["Same", "Changed"] = "Same" if right_ty == ty else "Changed"
            rows.append({"kind": kind, "left": format_column(name, ty), "right": format_column(name, right_ty)})
    left_names = {name for name, _ in left_cols}
    for name, ty in right_cols:
        if name not in left_names:
            rows.append({"kind": "Added", "left": None, "right": format_column(name, ty)})
    left = "\n".join(format_column(*c) for c in left_cols)
    right = "\n".join(format_column(*c) for c in right_cols)
    return left, right, [{"left_start": 1, "right_start": 1, "rows": rows}]


# --- performance tab: mock query-timing runs --------------------------------------------

PERF_INITIAL_RUN_MS = [42, 58, 39, 71, 64, 47, 83, 55]
PERF_MAX_RUNS = 10


@dataclass
class PerfRun:
    id: int
    ms: int


def mock_next_run_ms(history: List[PerfRun]) -> int:
    """Loosely orbits the trailing average, deterministic in the history length."""
    avg = sum(r.ms for r in history) / len(history) if history else 55
    jitter = (math.sin(len(history) * 1.37) + 1) * 0.5
    return max(1, math.floor(avg * (0.7 + jitter * 0.6) + 0.5))


# --- terminal: canned psql-style responses -----------------------------------------------


def fake_terminal_response(command: str) -> List[str]:
    trimmed = command.strip()
    lower = trimmed.lower()
    if not trimmed:
        return []
    if lower == "help":
        return [
            "You are using psql, the command-line interface to PostgreSQL.",
            "Type:  \\copyright for distribution terms",
            "       \\h for help with SQL commands",
            "       \\q to quit",
        ]
    if lower == "\\dt":
        return [
            "          List of relations",
            " Schema |   Name   | Type  |  Owner",
            "--------+----------+-------+----------",
            " public | users    | table | postgres",
            " public | orders   | table | postgres",
            " public | products | table | postgres",
            "(3 rows)",
        ]
    if lower in ("\\q", "exit"):
        return ["(this mock session stays open -- close the panel instead)"]
    if lower.startswith("select"):
        return [
            " id |     name      |      email        ",
            "----+---------------+--------------------",
            "  1 | Ada Lovelace  | ada@example.com",
            "  2 | Grace Hopper  | grace@example.com",
            "(2 rows)",
        ]
    if lower.startswith(("insert", "update", "delete")):
        return ["INSERT 0 1" if lower.startswith("insert") else "UPDATE 1" if lower.startswith("update") else "DELETE 1"]
    first_word = trimmed.split()[0]
    if not trimmed.endswith(";") and (trimmed[0].isalpha() or trimmed[0] == "\\"):
        return [f"psql: error: {first_word}: command not found"]
    return [f'ERROR:  syntax error at or near "{first_word}"']


# --- multi-statement query tab: three independent result sets -------------------------------

MULTI_QUERY_SQL = (
    "SELECT id, name, email FROM users LIMIT 3;\n"
    "SELECT id, user_id, total_cents FROM orders LIMIT 2;\n"
    "SELECT sku, name, price_cents FROM products;"
)

MULTI_QUERY_RESULT_SETS = [
    ("Result Set 1 — users", ["id", "name", "email"],
     [["1", "Ada Lovelace", "ada@example.com"], ["2", "Grace Hopper", "grace@example.com"],
      ["3", "Alan Turing", "alan@example.com"]]),
    ("Result Set 2 — orders", ["id", "user_id", "total_cents"], [["101", "1", "4299"], ["102", "2", "1500"]]),
    ("Result Set 3 — products", ["sku", "name", "price_cents"],
     [["SKU-100", "Keyboard", "7999"], ["SKU-200", "Mouse", "2999"]]),
]


# --- AI assistant: scripted replies ----------------------------------------------------------

AI_GREETING = (
    "Hi! I'm a scripted demo assistant — ask me about slow queries, indexes, or the schema "
    "and I'll show a canned, SQL-flavored reply."
)


@dataclass
class AiChip:
    """A suggested query offered under a reply; clicking it loads `sql`."""

    label: str
    sql: str


def craft_ai_reply(user_text: str) -> Tuple[str, List[AiChip]]:
    """A scripted reply matched loosely against the user's message."""
    needle = user_text.lower()
    if any(k in needle for k in ("slow", "index", "perf", "speed")):
        return (
            "That query is probably doing a sequential scan. A few things to check:\n"
            "- Is there an index on the column in your WHERE clause?\n"
            "- Does EXPLAIN ANALYZE show a Seq Scan instead of an Index Scan?\n"
            "- Are you filtering on a function result (e.g. lower(email)), which needs a matching expression index?\n"
            "Try one of these next:",
            [
                AiChip("CREATE INDEX idx_orders_user_id",
                       "CREATE INDEX CONCURRENTLY idx_orders_user_id ON orders (user_id);"),
                AiChip("EXPLAIN ANALYZE SELECT ...", "EXPLAIN ANALYZE SELECT * FROM orders WHERE user_id = 1;"),
            ],
        )
    if "join" in needle:
        return (
            "For joining orders to users, the usual shape is:\n"
            "- Join on orders.user_id = users.id\n"
            "- Filter early, before the join, when you can\n"
            "- Alias both tables (o, u) so the query reads cleanly\n"
            "Here's a chip with the exact query:",
            [AiChip("SELECT u.name, o.total_cents ...",
                    "SELECT u.name, o.total_cents FROM orders o JOIN users u ON u.id = o.user_id;")],
        )
    if any(k in needle for k in ("schema", "table", "column")):
        return (
            "This connection has users, orders, and products in public. Want a closer look?\n"
            "- Open the ER diagram tab to see how they relate\n"
            "- Or use Compare schema... to diff two versions",
            [AiChip("SELECT * FROM information_schema.columns",
                    "SELECT * FROM information_schema.columns WHERE table_schema = 'public';")],
        )
    return ("I'm a scripted demo, so I only know a few canned topics — try asking about a slow query, a join, or the schema.", [])


# --- settings and the new-connection draft -------------------------------------

ROW_LIMIT_OPTIONS = [50, 100, 250, 500, 1000]


@dataclass
class AppSettings:
    row_limit: int = ROW_LIMIT_OPTIONS[1]
    auto_complete: bool = True
    word_wrap: bool = False
    line_numbers: bool = True
    conn_string_template: str = "postgres://{user}:{password}@{host}:{port}/{database}"


CONNECTION_TYPE_LABELS = ["SQLite", "Postgres", "MySQL"]


@dataclass
class NewConnectionDraft:
    name: str = ""
    type_idx: int = 1
    host: str = "localhost"
    port: int = 5432
    user: str = ""
    password: str = ""
    ssl: bool = False

    def label(self) -> str:
        """`Name (Type user@host:port, SSL, auth)`."""
        user = self.user.strip()
        who = f"{user}@" if user else ""
        return (
            f"{self.name.strip()} ({CONNECTION_TYPE_LABELS[self.type_idx]} {who}{self.host.strip()}:{self.port}"
            f"{', SSL' if self.ssl else ''}{', auth' if self.password else ''})"
        )


@dataclass
class ExportState:
    step: str = "Format"  # Format -> Destination -> Progress
    format_idx: int = 0
    include_headers: bool = True
    overwrite: bool = False
    destination: str = "~/Downloads"
    progress_pct: int = 0


# --- the schema tree -----------------------------------------------------------

TABLE_ICON: "Icon" = {"codicon": "table", "fallback": "TBL"}
CONNECTION_ICON: "Icon" = {"codicon": "database", "fallback": "DB"}
SCHEMA_ICON: "Icon" = {"codicon": "folder", "fallback": "DIR"}
TREE_STYLE: "TreeStyle" = {"indent": 2, "show_chevrons": True, "chevron_expanded": "▾", "chevron_collapsed": "▸"}


@dataclass
class RowTarget:
    """What a sidebar row stands for: a connection or schema (`table` is
    None) or one of its tables."""

    conn: int
    table: Optional[str]


def connection_rows(
    connections: List[Connection], collapsed: "set[str]", active_table: Optional[str]
) -> Tuple[List["TreeRow"], List[RowTarget]]:
    """connection -> schema -> tables for every connection, as `Tree` rows
    plus an index-aligned `RowTarget` list. A path is expanded unless its
    `"0,1"`-style key is in `collapsed`; the active table carries a `*`."""
    rows: List["TreeRow"] = []
    targets: List[RowTarget] = []
    for ci, conn in enumerate(connections):
        conn_open = str(ci) not in collapsed
        rows.append(
            {"path": [ci], "indent": 0, "icon": CONNECTION_ICON, "text": plain(conn.name), "badge": None,
             "is_expanded": conn_open, "decoration": "Header"}
        )
        targets.append(RowTarget(ci, None))
        if not conn_open:
            continue
        schema_open = f"{ci},0" not in collapsed
        rows.append(
            {"path": [ci, 0], "indent": 1, "icon": SCHEMA_ICON, "text": plain(conn.schema), "badge": None,
             "is_expanded": schema_open}
        )
        targets.append(RowTarget(ci, None))
        if not schema_open:
            continue
        for ti, table in enumerate(conn.tables):
            rows.append(
                {"path": [ci, 0, ti], "indent": 2, "icon": TABLE_ICON,
                 "text": plain(f"{table} *" if table == active_table else table), "badge": None,
                 "is_expanded": None}
            )
            targets.append(RowTarget(ci, table))
    return rows, targets


# --- ER diagram -----------------------------------------------------------------------------
#
# A fixed layout on an abstract design canvas (ER_DESIGN_WIDTH x
# ER_DESIGN_HEIGHT) that `er_base_scale` fits to whatever rect the widget is
# given, so one layout reads as both a pixel canvas and a terminal cell grid.

ER_HEADER_H = 28
ER_ROW_H = 22
ER_PADDING_BOTTOM = 8
ER_MARKER_GUTTER = 20
ER_PIXEL_BASE_SCALE_FLOOR = 0.7
ER_DESIGN_WIDTH = 940
ER_DESIGN_HEIGHT = 520
ER_DEFAULT_PAN = 4
ER_MIN_ZOOM = 0.4
ER_MAX_ZOOM = 2.5
ER_PAN_STEP = 2
ER_NAME_TYPE_GAP_CHARS = 2
ER_SIDE_PAD_CHARS = 1
ER_MARKER_GUTTER_CHARS = 3
ER_MAX_CARD_WIDTH = 400
ER_BG: "Color" = {"r": 30, "g": 30, "b": 30, "a": 255}
ER_FK_COLOR: "Color" = {"r": 158, "g": 106, "b": 3, "a": 255}
ER_PK_COLOR: "Color" = {"r": 77, "g": 170, "b": 252, "a": 255}


@dataclass
class ErColumn:
    name: str
    type: str
    flag: str = ""  # "pk", "fk" or ""


@dataclass
class ErTable:
    name: str
    x: float
    y: float
    width: float
    columns: List[ErColumn]

    def design_height(self) -> float:
        return ER_HEADER_H + len(self.columns) * ER_ROW_H + ER_PADDING_BOTTOM


ER_TABLES = [
    ErTable("users", 40, 40, 190, [ErColumn("id", "INTEGER", "pk"), ErColumn("name", "TEXT"),
                                    ErColumn("email", "TEXT"), ErColumn("created_at", "TIMESTAMP")]),
    ErTable("orders", 360, 40, 200, [ErColumn("id", "INTEGER", "pk"), ErColumn("user_id", "INTEGER", "fk"),
                                      ErColumn("total_cents", "INTEGER"), ErColumn("placed_at", "TIMESTAMP")]),
    ErTable("order_items", 360, 280, 210, [ErColumn("id", "INTEGER", "pk"), ErColumn("order_id", "INTEGER", "fk"),
                                            ErColumn("product_id", "INTEGER", "fk"), ErColumn("quantity", "INTEGER")]),
    ErTable("products", 700, 280, 190, [ErColumn("id", "INTEGER", "pk"), ErColumn("sku", "TEXT"),
                                         ErColumn("name", "TEXT"), ErColumn("price_cents", "INTEGER")]),
]

# (from_table, from_col, to_table, to_col)
ER_EDGES = [
    ("orders", "user_id", "users", "id"),
    ("order_items", "order_id", "orders", "id"),
    ("order_items", "product_id", "products", "id"),
]


@dataclass
class ErView:
    """The ER diagram's pan and zoom, owned by the app. `base_scale` is
    written by the widget on every paint, so a wheel zoom can anchor the
    point under the cursor."""

    pan_x: float = ER_DEFAULT_PAN
    pan_y: float = ER_DEFAULT_PAN
    zoom: float = 1.0
    base_scale: float = 1.0
    def reset(self) -> None:
        self.pan_x = self.pan_y = ER_DEFAULT_PAN
        self.zoom = 1.0

    @property
    def scale(self) -> float:
        return max(self.base_scale * self.zoom, 0.01)

    def pan(self, dx: float, dy: float) -> None:
        self.pan_x += dx
        self.pan_y += dy

    def zoom_by(self, factor: float) -> None:
        self.zoom = max(ER_MIN_ZOOM, min(ER_MAX_ZOOM, self.zoom * factor))

    def zoom_at(self, wheel_dy: float, x: float, y: float) -> None:
        """Zooms by a wheel turn, keeping the widget-local point `(x, y)`
        fixed: the design point under it before the zoom is under it after."""
        old_scale = self.scale
        world_x, world_y = (x - self.pan_x) / old_scale, (y - self.pan_y) / old_scale
        self.zoom_by(max(0.85, min(1.15, 1 + wheel_dy * 0.08)))
        self.pan_x = x - world_x * self.scale
        self.pan_y = y - world_y * self.scale


def er_base_scale(width: float, height: float, char_w: float) -> float:
    """Scale that fits the design canvas into `width` x `height`; a pixel
    host never goes below a legible floor, a terminal below a sliver."""
    if width <= 0 or height <= 0:
        return 1.0
    pixel_floor = ER_PIXEL_BASE_SCALE_FLOOR if char_w > 2 else 0.0
    return max(min(width / ER_DESIGN_WIDTH, height / ER_DESIGN_HEIGHT), pixel_floor, 0.1)


def er_card_width(table: ErTable, scale: float, char_w: float) -> float:
    """The design width scaled, but never narrower than its widest
    name/type pair needs."""
    max_name = max((len(c.name) for c in table.columns), default=0)
    max_type = max((len(c.type) for c in table.columns), default=0)
    needed = ER_SIDE_PAD_CHARS * 2 + ER_MARKER_GUTTER_CHARS + max_name + ER_NAME_TYPE_GAP_CHARS + max_type
    return max(table.width * scale, min(needed * char_w, ER_MAX_CARD_WIDTH))


def er_row_metrics(scale: float, cell_grid: bool) -> Tuple[float, float, float]:
    """`(header_h, row_h, pad_top)`: one cell per row on a cell grid,
    proportional units otherwise."""
    header_h = 1 if cell_grid else ER_HEADER_H * scale
    row_h = 1 if cell_grid else ER_ROW_H * scale
    pad_top = max(4 * scale, 1 if cell_grid else 0)
    return header_h, row_h, pad_top


def er_card_height(table: ErTable, scale: float, cell_grid: bool) -> float:
    header_h, row_h, pad_top = er_row_metrics(scale, cell_grid)
    return header_h + pad_top + len(table.columns) * row_h + (1 if cell_grid else ER_PADDING_BOTTOM * scale)


def er_column_row_center(table: ErTable, col_name: str, scale: float, cell_grid: bool) -> float:
    idx = next((i for i, c in enumerate(table.columns) if c.name == col_name), 0)
    header_h, row_h, pad_top = er_row_metrics(scale, cell_grid)
    return header_h + pad_top + idx * row_h + row_h / 2


def snap_to_whole_cells(r: Dict[str, float]) -> Dict[str, float]:
    """Rounds a rect's edges to whole cells: a rect on cell boundaries paints
    as real cell backgrounds on a terminal, anything fractional falls back to
    braille dithering."""
    x0, y0 = round(r["x"]), round(r["y"])
    x1, y1 = round(r["x"] + r["width"]), round(r["y"] + r["height"])
    return {"x": x0, "y": y0, "width": max(0, x1 - x0), "height": max(0, y1 - y0)}


def clip_to_canvas(r: Dict[str, float], w: float, h: float) -> Optional[Dict[str, float]]:
    x0, y0 = max(r["x"], 0), max(r["y"], 0)
    x1, y1 = min(r["x"] + r["width"], w), min(r["y"] + r["height"], h)
    if x1 <= x0 or y1 <= y0:
        return None
    return {"x": x0, "y": y0, "width": x1 - x0, "height": y1 - y0}


def truncate_to_width(text: str, width: float, char_w: float) -> str:
    if char_w <= 0:
        return text
    max_chars = max(0, int(width // char_w))
    if len(text) <= max_chars:
        return text
    if max_chars <= 1:
        return text[:max_chars]
    return text[: max_chars - 1] + "…"


class ErDiagram(Widget):
    """The ER diagram: a `Widget` painted from `Canvas` draw ops. A drag pans
    it, the wheel zooms at the cursor, and arrows and +/- do the same from
    the keyboard once it has focus. Pan, zoom and the drag in progress are
    the app's `ErView`."""

    def __init__(self, view: ErView, *, id: str) -> None:
        super().__init__(id=id, focusable=True)
        self.view = view

    def measure(self, ctx: Dict[str, Any], constraints: Dict[str, Any]) -> Dict[str, float]:
        return {"width": constraints.get("max_width") or 80, "height": constraints.get("max_height") or 24}

    def paint(self, ctx: Dict[str, Any], props: Dict[str, Any], rect: Dict[str, float]) -> Dict[str, Any]:
        char_w, w, h = ctx["char_width"], rect["width"], rect["height"]
        cell_grid = ctx["line_height"] <= 1.5
        view = self.view
        view.base_scale = er_base_scale(w, h, char_w)
        scale = view.scale
        tables = {t.name: t for t in ER_TABLES}

        def to_local(x: float, y: float) -> Dict[str, float]:
            return {"x": x * scale + view.pan_x, "y": y * scale + view.pan_y}

        # Full-bounds fill first: on a terminal an unfilled cell would show
        # the frame-clear colour around braille-degraded lines.
        ops: List[Dict[str, Any]] = [
            {"Rect": {"rect": snap_to_whole_cells({"x": 0, "y": 0, "width": w, "height": h}), "color": ER_BG}}
        ]
        for edge in ER_EDGES:
            ops += self._edge_ops(tables[edge[0]], edge[1], tables[edge[2]], edge[3], scale, char_w, cell_grid, to_local)
        for table in ER_TABLES:
            ops += self._card_ops(table, scale, char_w, cell_grid, to_local(table.x, table.y), w, h)
        return {"ops": ops, "regions": []}

    @staticmethod
    def _edge_ops(src: ErTable, src_col: str, dst: ErTable, dst_col: str, scale: float, char_w: float,
                  cell_grid: bool, to_local: Callable[[float, float], Dict[str, float]]) -> List[Dict[str, Any]]:
        """A Bezier from one card's FK row to the other's PK row, with a dot
        at each end. It leaves a card's side when the cards sit side by side
        and its top or bottom when they are stacked."""
        so, do = to_local(src.x, src.y), to_local(dst.x, dst.y)
        sw, dw = er_card_width(src, scale, char_w), er_card_width(dst, scale, char_w)
        sh, dh = er_card_height(src, scale, cell_grid), er_card_height(dst, scale, cell_grid)
        dx = dst.x + dst.width / 2 - (src.x + src.width / 2)
        dy = dst.y + dst.design_height() / 2 - (src.y + src.design_height() / 2)
        if abs(dx) >= abs(dy):
            sy = so["y"] + er_column_row_center(src, src_col, scale, cell_grid)
            ty = do["y"] + er_column_row_center(dst, dst_col, scale, cell_grid)
            if dx >= 0:
                a, b = {"x": so["x"] + sw, "y": sy}, {"x": do["x"], "y": ty}
            else:
                a, b = {"x": so["x"], "y": sy}, {"x": do["x"] + dw, "y": ty}
        else:
            sx, tx = so["x"] + sw / 2, do["x"] + dw / 2
            if dy >= 0:
                a, b = {"x": sx, "y": so["y"] + sh}, {"x": tx, "y": do["y"]}
            else:
                a, b = {"x": sx, "y": so["y"]}, {"x": tx, "y": do["y"] + dh}
        mid_x = (a["x"] + b["x"]) / 2
        r = max(3 * scale, 1)
        return [
            {"Bezier": {"from": a, "control1": {"x": mid_x, "y": a["y"]}, "control2": {"x": mid_x, "y": b["y"]},
                        "to": b, "color": {"r": 90, "g": 90, "b": 90, "a": 255}, "stroke_width": max(1.5 * scale, 1)}},
            {"Ellipse": {"center": a, "radius_x": r, "radius_y": r, "color": ER_FK_COLOR}},
            {"Ellipse": {"center": b, "radius_x": r, "radius_y": r, "color": ER_PK_COLOR}},
        ]

    @staticmethod
    def _card_ops(table: ErTable, scale: float, char_w: float, cell_grid: bool, origin: Dict[str, float],
                  w: float, h: float) -> List[Dict[str, Any]]:
        card = {"x": origin["x"], "y": origin["y"], "width": er_card_width(table, scale, char_w),
                "height": er_card_height(table, scale, cell_grid)}
        card_vis = clip_to_canvas(card, w, h)
        if card_vis is None:
            return []
        header_h = min(1 if cell_grid else ER_HEADER_H * scale, card["height"])
        header = {"x": card["x"], "y": card["y"], "width": card["width"], "height": header_h}
        body = {"x": card["x"], "y": card["y"] + header_h, "width": card["width"],
                "height": max(card["height"] - header_h, 0)}
        ops: List[Dict[str, Any]] = [
            {"RoundedRect": {"rect": snap_to_whole_cells(card_vis), "radius": max(6 * scale, 1),
                             "color": {"r": 31, "g": 31, "b": 31, "a": 255}}}
        ]
        # The border wraps the body only: a box-drawing line through a solid
        # header reads as a seam in a character grid.
        body_vis = clip_to_canvas(body, w, h)
        if body_vis:
            ops.append({"StrokeRect": {"rect": snap_to_whole_cells(body_vis),
                                       "color": {"r": 60, "g": 60, "b": 60, "a": 255}, "stroke_width": 1}})
        header_vis = clip_to_canvas(header, w, h)
        if header_vis:
            ops.append({"Rect": {"rect": snap_to_whole_cells(header_vis), "color": ACCENT}})
        ops.append({"StyledTextRun": {
            "rect": {"x": header["x"] + 8 * scale, "y": header["y"], "width": max(header["width"] - 16 * scale, 1),
                     "height": header["height"]},
            "text": table.name, "color": {"r": 255, "g": 255, "b": 255, "a": 255}, "role": "Chrome",
            "italic": False, "size": None}})
        _, row_h, pad_top = er_row_metrics(scale, cell_grid)
        gutter_w = ER_MARKER_GUTTER * scale
        for i, col in enumerate(table.columns):
            row_y = body["y"] + pad_top + i * row_h
            if i % 2 == 1:
                ops.append({"Rect": {"rect": snap_to_whole_cells(
                    {"x": card["x"] + 1, "y": row_y, "width": max(card["width"] - 2, 0), "height": row_h}),
                    "color": {"r": 255, "g": 255, "b": 255, "a": 5}}})
            marker = "\U0001f511" if col.flag == "pk" else "\u21b3" if col.flag == "fk" else ""
            name_color = ER_PK_COLOR if col.flag == "pk" else ER_FK_COLOR if col.flag == "fk" else FG
            if marker:
                ops.append({"TextRun": {"rect": {"x": card["x"] + 8 * scale, "y": row_y, "width": gutter_w, "height": row_h},
                                        "text": marker, "color": name_color}})
            name_w = max(card["width"] * 0.6 - 8 * scale - gutter_w, 1)
            ops.append({"TextRun": {"rect": {"x": card["x"] + 8 * scale + gutter_w, "y": row_y, "width": name_w, "height": row_h},
                                    "text": truncate_to_width(col.name, name_w, char_w), "color": name_color}})
            type_w = max(card["width"] * 0.4 - 8 * scale, 1)
            ops.append({"TextRun": {"rect": {"x": card["x"] + card["width"] * 0.6, "y": row_y, "width": type_w, "height": row_h},
                                    "text": truncate_to_width(col.type, type_w, char_w), "color": FG_MUTED}})
        return ops

    def on_event(self, event: Dict[str, Any], props: Dict[str, Any], state: Dict[str, Any]) -> bool:
        view = self.view
        pointer = event.get("Pointer")
        if pointer is not None:
            if pointer["phase"] == "Down":
                if pointer["button"] != "Left":
                    return False
                state["drag_last"] = (pointer["x"], pointer["y"])
            elif pointer["phase"] == "Move" and state.get("drag_last") is not None:
                last_x, last_y = state["drag_last"]
                view.pan(pointer["x"] - last_x, pointer["y"] - last_y)
                state["drag_last"] = (pointer["x"], pointer["y"])
            elif pointer["phase"] == "Up":
                state["drag_last"] = None
            return True
        wheel = event.get("Wheel")
        if wheel is not None:
            view.zoom_at(wheel["dy"], wheel["x"], wheel["y"])
            return True
        if "Key" in event:
            name = key_name({"KeyPressed": {"key": event["Key"]}})
            pans = {"Up": (0, ER_PAN_STEP), "Down": (0, -ER_PAN_STEP), "Left": (ER_PAN_STEP, 0), "Right": (-ER_PAN_STEP, 0)}
            if name in pans:
                view.pan(*pans[name])
                return True
            if name in ("+", "="):
                view.zoom_by(1.15)
                return True
            if name == "-":
                view.zoom_by(1 / 1.15)
                return True
        return False


# --- the app --------------------------------------------------------------------


def shell_config(pixel_host: bool) -> Dict[str, Any]:
    """Chrome recipe: title bar (menu bar + command center), activity bar,
    sidebar, tabbed Output/Terminal panel and status bar. The title bar is
    one cell row taller than the menu bar on a terminal, and holds the
    command center alone on macOS (the OS draws the menu bar)."""
    title_bar_lh = 2 if not pixel_host else 1.5 if sys.platform == "darwin" else 2.5
    return {
        "has_title_bar": True,
        "title_bar_height_lh": title_bar_lh,
        "has_status_bar": True,
        "title": "quadraui SQL",
        "panels": [
            {"id": PANEL_CONNECTIONS, "icon": {"codicon": "database", "fallback": "D"},
             "tooltip": "Database Explorer", "title": "EXPLORER"},
            {"id": PANEL_AI, "icon": {"codicon": "sparkle", "fallback": "A"},
             "tooltip": "AI Assistant", "title": "AI ASSISTANT"},
            {"id": PANEL_SEARCH, "icon": {"codicon": "search", "fallback": "F"},
             "tooltip": "Search", "title": "SEARCH"},
            {"id": PANEL_HISTORY, "icon": {"codicon": "history", "fallback": "H"},
             "tooltip": "Query History", "title": "QUERY HISTORY"},
            {"id": PANEL_EXTENSIONS, "icon": {"codicon": "extensions", "fallback": "E"},
             "tooltip": "Extensions", "title": "EXTENSIONS"},
        ],
        "bottom_items": [
            {"id": SETTINGS_ITEM, "icon": {"codicon": "settings-gear", "fallback": "S"},
             "tooltip": "Settings", "title": "SETTINGS"},
        ],
        "bottom_panel": {
            "tabs": [
                {"id": BOTTOM_OUTPUT_TAB, "label": "OUTPUT"},
                {"id": BOTTOM_TERMINAL_TAB, "label": "TERMINAL"},
            ],
            "active_tab_id": BOTTOM_OUTPUT_TAB,
            "height_fraction": 0.3,
        },
    }


class DbClientApp:
    """The whole app: state, `view()` and every callback."""

    def __init__(self, width: int = 100, height: int = 30, *, pixel_host: bool = False) -> None:
        self.pixel_host = pixel_host

        # Connections and the schema tree.
        self.connections = list(CONNECTIONS)
        self.connection_idx = 0
        self.combo_text = CONNECTIONS[0].name
        self.combo_open = False
        self.combo_highlighted: Optional[int] = None
        self.collapsed: "set[str]" = set()
        self.tree_cursor = [0, 0, 0]
        self.selected_table: Optional[str] = None
        self.sidebar_view_mode = "Tree"  # "Tree" or "Grid"

        # The query tab.
        self.doc = Document("SELECT * FROM users;", keymap="vscode", language="sql")
        # The (label, detail) candidates behind the open completions popup, indexed like its rows.
        self.completion_items: List[Tuple[str, str]] = []
        # True while an accepted completion edits the document, so its own edits don't reopen the popup.
        self.accepting_completion = False
        self.query_columns: List["WireColumn"] = []
        self.query_rows: List["DataRow"] = []
        self.results_selected = 0
        self.column_overrides: List[Optional[float]] = []
        self.auto_run = False
        # GAP: no `Workspace` wire kind in the bindings (open/activate/close
        # events, Ctrl-Tab document cycling), so the app keeps the open-tab
        # list, the active index and the close-neighbour logic itself. Each
        # entry is a tab id; `tab_kind_of` derives its kind from the prefix.
        self.open_tabs: List[str] = []
        self.active_tab_idx = 0
        self.multi_query_seq = 0

        # Settings and the other forms.
        self.settings = AppSettings()
        self.settings_draft = AppSettings()
        self.new_conn = NewConnectionDraft()

        # Which full-body pane (palette, settings, export, new connection) is
        # up over the active tab.
        self.pane: Optional[str] = None

        self.export = ExportState()

        # Schema diff, performance, ER diagram, terminal.
        self.ticks = 0
        self.toast_generation = 0
        self.scheduled: List[Tuple[int, Callable[[], None]]] = []
        self.benchmark_running = False
        self.ai_thinking = False
        self.multi_collapsed = [False] * len(MULTI_QUERY_RESULT_SETS)
        self.diff_scroll_offset = 0
        self.diff_focused_pane = "Left"
        self.last_run_ms = 13
        self.perf_runs = [PerfRun(i + 1, ms) for i, ms in enumerate(PERF_INITIAL_RUN_MS)]
        self.er = ErView()
        self.terminal_lines: List[Tuple[str, bool]] = []  # (text, is_command)
        self.terminal_input = ""

        # AI assistant.
        self.ai_chat = ChatModel(
            status=plain("AI Assistant"),
            submit_on_enter=True,
            hint=plain("Enter to send · Shift+Enter for a newline"),
        )
        self.ai_chat.push_turn("Assistant", AI_GREETING)
        self.ai_chips: List[AiChip] = []

        # Command palette.
        self.palette_query = ""
        self.palette_selected = 0

        # Shell chrome.
        self.active_panel = PANEL_CONNECTIONS
        self.bottom_tab = BOTTOM_OUTPUT_TAB
        self.output_log: List[str] = []
        self._message = ""

        self.app = ShellApp(
            width,
            height,
            view=self.view,
            on_event=self.on_event,
            shell={
                "config": shell_config(pixel_host),
                "title_bar_view": self.title_bar_view,
                "status_bar_view": self.status_bar_view,
                "sidebar_view": self.sidebar_view,
                "bottom_panel_view": self.bottom_panel_view,
                "on_shell_event": self.on_shell_event,
                "on_bottom_panel_event": self.on_bottom_panel_event,
            },
            on_tick=self.on_tick,
        )
        self.app.qui.set_theme(APP_THEME)
        self.open_table("users", move_cursor=False)

    def enable_nerd_fonts_guess(self) -> "DbClientApp":
        """Opts into Nerd Font glyphs where terminals commonly carry a
        patched font. Off by default so headless tests see the plain
        fallback labels."""
        self.app.qui.set_nerd_fonts(sys.platform != "win32")
        return self

    # --- status line ---------------------------------------------------------------

    @property
    def message(self) -> str:
        return self._message

    @message.setter
    def message(self, value: str) -> None:
        """The status line's text; every non-empty message is also logged to
        the Output tab."""
        self._message = value
        if value:
            self.output_log.append(value)
            del self.output_log[:-OUTPUT_MAX_LINES]

    @property
    def connection(self) -> Connection:
        return self.connections[self.connection_idx]

    def on_tick(self) -> None:
        """Runs every `TICK_SECONDS`: advances the export progress bar and
        fires whatever `after` scheduled that is now due."""
        self.ticks += 1
        if self.export.step == "Progress" and self.export.progress_pct < 100:
            self.export.progress_pct = min(100, self.export.progress_pct + EXPORT_PROGRESS_STEP_PCT)
        due = [fn for at, fn in self.scheduled if at <= self.ticks]
        self.scheduled = [(at, fn) for at, fn in self.scheduled if at > self.ticks]
        for fn in due:
            fn()

    def after(self, seconds: float, fn: Callable[[], None]) -> None:
        """Runs `fn` from `on_tick` once `seconds` have passed."""
        self.scheduled.append((self.ticks + max(1, math.ceil(seconds / TICK_SECONDS)), fn))

    def push_toast(self, title: str, severity: str) -> None:
        """Shows a toast, dismissed after `TOAST_SECONDS`. `severity` is
        Info, Success, Warning or Error. The toast has a fixed id, so a new
        one replaces the last (and the older one's dismissal is skipped)."""
        self.toast_generation += 1
        generation = self.toast_generation
        self.app.actions.show_overlay("toast", {"id": "db:toast", "title": title, "severity": severity}, None)
        self.after(TOAST_SECONDS, lambda: self.dismiss_toast(generation))

    def dismiss_toast(self, generation: int) -> None:
        if generation == self.toast_generation:
            self.app.actions.dismiss_overlay("db:toast")

    def show_context_menu(self, items: List[Tuple[str, str]], position: Dict[str, float]) -> None:
        """Opens a context menu of `(id, label)` items at `position`. The
        chosen id arrives as a top-level `ContextMenuItemActivated` event."""
        anchor = (position["x"], position["y"], 0.0, 0.0)
        self.app.actions.show_overlay(
            "context_menu", {"items": [{"id": i, "label": plain(label)} for i, label in items]}, anchor
        )

    # --- schema tree and tables --------------------------------------------------

    def rows(self) -> Tuple[List["TreeRow"], List[RowTarget]]:
        return connection_rows(self.connections, self.collapsed, self.selected_table)

    def select_connection(self, name: str) -> None:
        """Makes `name` the active connection, opens its first table and
        announces it."""
        self.combo_text = name
        self.combo_open = False
        idx = next((i for i, c in enumerate(self.connections) if c.name == name), None)
        if idx is None:
            return
        self.connection_idx = idx
        self.tree_cursor = [idx, 0, 0]
        tables = self.connection.tables
        self.open_table(tables[0] if tables else None, move_cursor=False)
        self.message = f"switched to {name}"
        self.push_toast(f"Connected: {name}", "Success")

    def toggle_expand(self, path: List[int]) -> None:
        if len(path) >= 3:
            return
        key = ",".join(map(str, path))
        self.collapsed.symmetric_difference_update({key})

    def open_table_at_path(self, path: List[int]) -> None:
        """Enter or double-click on a tree row: a table opens, a connection
        or schema row expands or collapses."""
        if len(path) < 3:
            self.toggle_expand(path)
            return
        conn = self.connections[path[0]]
        if path[2] >= len(conn.tables):
            return
        if path[0] != self.connection_idx:
            self.connection_idx = path[0]
            self.combo_text = conn.name
        self.open_table(conn.tables[path[2]], move_cursor=True)

    def open_table(self, table: Optional[str], *, move_cursor: bool) -> None:
        """Loads `table`'s rows and its SELECT, reusing its tab if open."""
        self.selected_table = table
        if table is None:
            self.query_columns, self.query_rows = [], []
            return
        if table in self.open_tabs:
            self.active_tab_idx = self.open_tabs.index(table)
        else:
            self.open_tabs.append(table)
            self.active_tab_idx = len(self.open_tabs) - 1
        self.query_columns = [{"title": name.upper(), "width": {"Flex": 1.0}} for name, _ in columns_for(table)]
        self.query_rows = [{"cells": [plain(cell) for cell in row]} for row in rows_for(table)]
        self.results_selected = 0
        self.column_overrides = [None] * len(self.query_columns)
        self.doc.set_text(f"SELECT * FROM {table} LIMIT {self.settings.row_limit};")
        if move_cursor and table in self.connection.tables:
            self.tree_cursor = [self.connection_idx, 0, self.connection.tables.index(table)]
        self.message = f"opened {table}"

    @property
    def active_tab_kind(self) -> str:
        if 0 <= self.active_tab_idx < len(self.open_tabs):
            return tab_kind_of(self.open_tabs[self.active_tab_idx])
        return "query"

    def open_workspace_tab(self, tab_id: str) -> None:
        """Opens the tab `tab_id`, or activates it when it is already open."""
        if tab_id in self.open_tabs:
            self.active_tab_idx = self.open_tabs.index(tab_id)
        else:
            self.open_tabs.append(tab_id)
            self.active_tab_idx = len(self.open_tabs) - 1

    def land_on(self, index: int) -> None:
        """Makes the tab at `index` active; only a query tab reloads a table."""
        self.active_tab_idx = index
        tab_id = self.open_tabs[index]
        if tab_kind_of(tab_id) == "query":
            self.open_table(tab_id, move_cursor=False)

    def activate_tab(self, index: int) -> None:
        if 0 <= index < len(self.open_tabs):
            self.land_on(index)

    def close_tab(self, index: int) -> None:
        """Closes a tab; the active one hands over to its left neighbour."""
        if not 0 <= index < len(self.open_tabs):
            return
        active = self.open_tabs[self.active_tab_idx] if self.active_tab_idx < len(self.open_tabs) else None
        del self.open_tabs[index]
        if not self.open_tabs:
            self.active_tab_idx = 0
            self.open_table(None, move_cursor=False)
        elif active in self.open_tabs:
            self.active_tab_idx = self.open_tabs.index(active)
        else:
            self.land_on(max(0, index - 1))

    def reorder_tab(self, from_index: int, to_index: int) -> None:
        if not 0 <= from_index < len(self.open_tabs):
            return
        active = self.open_tabs[self.active_tab_idx]
        self.open_tabs.insert(max(0, min(len(self.open_tabs) - 1, to_index)), self.open_tabs.pop(from_index))
        self.active_tab_idx = self.open_tabs.index(active)

    def move_tree_cursor(self, delta: int) -> None:
        rows, _ = self.rows()
        paths = [r["path"] for r in rows]
        i = paths.index(self.tree_cursor) if self.tree_cursor in paths else 0
        self.tree_cursor = paths[max(0, min(len(paths) - 1, i + delta))]

    def expand_cursor(self) -> None:
        if len(self.tree_cursor) < 3:
            self.collapsed.discard(",".join(map(str, self.tree_cursor)))

    def collapse_cursor(self) -> None:
        """Left collapses an open row; on a closed row or a leaf it goes to
        the parent."""
        path = self.tree_cursor
        key = ",".join(map(str, path))
        if len(path) < 3 and key not in self.collapsed:
            self.collapsed.add(key)
        elif len(path) > 1:
            self.tree_cursor = path[:-1]

    # --- running and editing queries ----------------------------------------------

    def run_query(self) -> None:
        if self.selected_table is not None:
            self.last_run_ms = mock_next_run_ms(self.perf_runs)
            self.message = f"ran query against {self.selected_table} ({len(self.query_rows)} rows)"

    def on_editor_change(self, _text: str) -> None:
        """The editor's own text changed (typing or pasting)."""
        if self.auto_run:
            self.run_query()
        if not self.accepting_completion:
            self.refresh_completions()

    # --- completions popup: the untyped "completions" overlay, driven from the
    # editor's change callback (`db_client_app.rs`'s `completion_candidates`,
    # `refresh_completions` and `accept_completion`).

    def current_word(self) -> str:
        """The identifier characters ending at the cursor."""
        before = self.doc.get_text()[: self.doc.get_cursor_offset()]
        end = len(before)
        start = end
        while start > 0 and (before[start - 1].isascii() and (before[start - 1].isalnum() or before[start - 1] == "_")):
            start -= 1
        return before[start:end]

    def completion_candidates(self) -> List[Tuple[str, str]]:
        """Up to `COMPLETION_LIMIT` identifiers that extend the current word, each with its kind."""
        word = self.current_word()
        if not word:
            return []
        needle = word.lower()
        everything: List[Tuple[str, str]] = [(k, "keyword") for k in COMPLETION_KEYWORDS]
        for conn in CONNECTIONS:
            for table in conn.tables:
                everything.append((table, "table"))
                everything.extend((col, "column") for col, _ in columns_for(table))
        # A column shared by several tables is offered once.
        seen: "set[str]" = set()
        out: List[Tuple[str, str]] = []
        for label, detail in everything:
            if label in seen or not label.lower().startswith(needle) or label.lower() == needle:
                continue
            seen.add(label)
            out.append((label, detail))
        return out[:COMPLETION_LIMIT]

    def refresh_completions(self) -> None:
        self.completion_items = self.completion_candidates() if self.app._focused_id == "db:editor" else []
        if not self.completion_items:
            # GAP: `dismiss_overlay` closes a completions popup only by the kind
            # sentinel; its documented "descriptor id" form is a no-op here.
            self.app.actions.dismiss_overlay("completions")
            return
        head = self.doc.get_selection()["head"]
        # GAP: the app cannot read the editor's painted rect or a caret rect, and
        # `char_width`/`line_height` are not callable from an event handler, so the
        # popup sits at a fixed offset from the window origin plus the caret's
        # line/column in assumed cell metrics rather than beside the real caret.
        cw, lh = (8, 16) if self.pixel_host else (1, 1)
        x = COMPLETIONS_ORIGIN[0] * cw + head["col"] * cw
        y = COMPLETIONS_ORIGIN[1] * lh + (head["line"] + 1) * lh
        # GAP: no typed `Completions`/`CompletionItem` descriptor in the bindings,
        # so the overlay descriptor is an untyped mapping.
        self.app.actions.show_overlay(
            "completions",
            {
                "id": COMPLETIONS_ID,
                "selected_idx": 0,
                "items": [
                    {"label": plain(label), "detail": plain(detail)}
                    for label, detail in self.completion_items
                ],
            },
            (x, y, 0.0, 0.0),
        )

    def accept_completion(self, idx: int) -> None:
        """Replaces the typed prefix with candidate `idx` and a trailing space."""
        item = self.completion_items[idx] if 0 <= idx < len(self.completion_items) else None
        self.completion_items = []
        if item is None:
            return
        label = item[0]
        # GAP: `Document` has no replace-range, so the prefix is deleted with one
        # synthesized Backspace per character before the replacement is pasted.
        self.accepting_completion = True
        try:
            backspace = {
                "KeyPressed": {
                    "key": {"Named": "Backspace"},
                    "modifiers": {"shift": False, "ctrl": False, "alt": False, "cmd": False},
                    "repeat": False,
                }
            }
            for _ in range(len(self.current_word())):
                self.doc.handle_key(backspace)
            self.doc.paste(label + " ")
        finally:
            self.accepting_completion = False
        self.message = f"inserted {label}"
        self.on_editor_change(self.doc.get_text())

    def format_query(self) -> None:
        self.doc.set_text(format_sql(self.doc.get_text()))
        self.message = "formatted SQL"

    # --- the query toolbar ---------------------------------------------------------

    def toolbar_view(self) -> Node:
        """Save, Run, Auto-run and Format, a separator, then New Conn and
        Export; folds into a menu when narrow."""

        def action(id: str, label: str, tooltip: str, *, variant: str = "Ghost", icon: Optional["Icon"] = None, **extra: Any) -> Dict[str, Any]:
            shown = label
            # The icon rides on the spec: a spec-backed action paints from the spec alone.
            spec: Dict[str, Any] = {"label": shown, "variant": variant}
            if icon is not None:
                spec["icon"] = icon
            return {"Action": {"id": id, "label": shown, "tooltip": tooltip, "spec": spec, **extra}}

        buttons: List[Any] = [
            action("db:save", "Save", "Save query"),
            action("db:run", "Run", "Run the current query", variant="Primary",
                   icon={"codicon": "play", "fallback": "\u25b6"}),
            action("db:autorun", "Auto-run \u2713" if self.auto_run else "Auto-run",
                   "Run automatically on every edit", is_active=self.auto_run),
            action("db:format", "Format", "Format the SQL"),
            "Separator",
            action("db:new-conn", "New Conn", "Add a connection"),
            action("db:export", "Export", "Export the results", icon={"codicon": "arrow-down", "fallback": "v"}),
        ]
        strip = ToolbarStrip(
            buttons,
            id="db:toolbar",
            overflow="Menu",
            bg=cast("Dict[str, int]", TOOLBAR_BG),
            # Pixel hosts get the theme's toolbar height; a terminal keeps one row.
            size=TOOLBAR_PX_HEIGHT if self.pixel_host else "content",
            valign="Center" if self.pixel_host else None,
            button_height=TOOLBAR_PX_BUTTON_HEIGHT if self.pixel_host else None,
            button_padding=TOOLBAR_PX_BUTTON_PADDING if self.pixel_host else None,
            on_click=lambda id, _active: self.toolbar_action(id),
            on_overflow=lambda _id, rect: self.show_context_menu(
                [(f"db:ctx:toolbar:{id}", label) for id, label in TOOLBAR_ACTIONS],
                {"x": rect["x"], "y": rect["y"] + rect["height"]},
            ),
        )
        return strip

    def toolbar_action(self, id: str) -> None:
        """Runs a toolbar action from its button or from the overflow menu."""
        if id == "db:save":
            self.message = "query saved"
        elif id == "db:run":
            self.run_query()
        elif id == "db:autorun":
            self.auto_run = not self.auto_run
        elif id == "db:format":
            self.format_query()
        elif id == "db:new-conn":
            self.open_new_connection()
        elif id == "db:export":
            self.open_export_wizard()

    # --- panes ----------------------------------------------------------------------

    WORKSPACE_PANES = {"schema_diff", "performance", "er_diagram", "terminal", "multi_query"}

    def open_pane(self, name: Optional[str]) -> None:
        """Shows the pane `name`: a workspace tab for the diff, performance, ER,
        terminal and multi-query views, otherwise a pane over the active tab
        (`None` closes the pane)."""
        if name in self.WORKSPACE_PANES:
            self.pane = None
            if name == "schema_diff":
                self.open_workspace_tab(f"diff:{self.selected_table}")
            elif name == "performance":
                self.open_workspace_tab(PERF_TAB_ID)
            elif name == "er_diagram":
                self.open_workspace_tab(ER_TAB_ID)
            elif name == "terminal":
                self.open_workspace_tab(TERM_TAB_ID)
            else:
                self.multi_query_seq += 1
                self.open_workspace_tab(f"mq:{self.multi_query_seq}")
            return
        self.pane = name

    def close_pane(self) -> None:
        self.open_pane(None)

    # --- settings ---------------------------------------------------------------------

    def open_settings(self) -> None:
        self.settings_draft = replace(self.settings)
        self.pane = "settings"
        self.app.show_dialog(
            self.settings_form(),
            title="Settings",
            buttons=[
                {"id": "cancel", "label": "Cancel", "is_cancel": True},
                {"id": "save", "label": "Save", "is_default": True},
            ],
            on_close=self.on_settings_closed,
            width=560 if self.pixel_host else None,
            height=340 if self.pixel_host else None,
        )

    def on_settings_closed(self, button_id: str) -> None:
        self.pane = None
        if button_id == "save":
            self.save_settings()
        else:
            self.message = "settings discarded"

    def save_settings(self) -> None:
        self.settings = replace(self.settings_draft)
        self.message = "settings saved"
        self.push_toast("Settings saved", "Success")
        if self.selected_table is not None:
            self.open_table(self.selected_table, move_cursor=False)

    def settings_form(self) -> Node:
        d = self.settings_draft
        form = Form(
            [
                SelectField(
                    [plain(str(n)) for n in ROW_LIMIT_OPTIONS],
                    ROW_LIMIT_OPTIONS.index(d.row_limit) if d.row_limit in ROW_LIMIT_OPTIONS else 0,
                    id="db:settings:row-limit",
                    label="Row limit",
                    on_change=lambda idx: setattr(d, "row_limit", ROW_LIMIT_OPTIONS[idx]),
                ),
                ToggleField(d.auto_complete, id="db:settings:auto-complete", label="Auto-complete",
                            on_change=lambda v: setattr(d, "auto_complete", v)),
                ToggleField(d.word_wrap, id="db:settings:word-wrap", label="Word wrap",
                            on_change=lambda v: setattr(d, "word_wrap", v)),
                ToggleField(d.line_numbers, id="db:settings:line-numbers", label="Line numbers",
                            on_change=lambda v: setattr(d, "line_numbers", v)),
                TextAreaField(d.conn_string_template, id="db:settings:conn-string",
                              label="Connection string template", visible_rows=2,
                              on_change=lambda v: setattr(d, "conn_string_template", v)),
            ],
            id="db:settings:form",
            has_focus=True,
            label_position="Left",
            label_align="End",
            label_width=170 if self.pixel_host else 22,
            size="content",
        )
        return Column(Text("Editor and results preferences.", size=28 if self.pixel_host else "content"), form)

    # --- new connection ----------------------------------------------------------------

    def open_new_connection(self) -> None:
        self.new_conn = NewConnectionDraft()
        self.show_new_connection_dialog()

    def show_new_connection_dialog(self) -> None:
        """Opens the form as a modal overlay: the app layer dims the window
        behind it and traps focus, and the Cancel/Connect row is the dialog's
        own footer."""
        self.pane = "new_connection"
        self.app.show_dialog(
            self.new_connection_form(),
            title="New Connection",
            buttons=[
                {"id": "cancel", "label": "Cancel", "is_cancel": True},
                {"id": "connect", "label": "Connect", "is_default": True},
            ],
            on_close=self.on_new_connection_closed,
            width=520 if self.pixel_host else None,
            height=400 if self.pixel_host else None,
        )

    def on_new_connection_closed(self, button_id: str) -> None:
        self.pane = None
        if button_id == "connect":
            self.connect_new_connection()

    def connect_new_connection(self) -> None:
        d = self.new_conn
        if not d.name.strip():
            self.push_toast("Connection needs a name", "Error")
            self.show_new_connection_dialog()
            return
        label = d.label()
        self.connections.append(Connection(label, CONNECTION_TYPE_LABELS[d.type_idx], "public", [], d.ssl))
        self.select_connection(label)

    def new_connection_form(self) -> Node:
        d = self.new_conn
        px = self.pixel_host
        form = Form(
            [
                TextInputField(d.name, id="db:newconn:name", label="Name", placeholder="My database",
                               on_change=lambda v: setattr(d, "name", v)),
                RadioField([{"id": f"conn-type:{label.lower()}", "label": label} for label in CONNECTION_TYPE_LABELS],
                           d.type_idx, id="db:newconn:type", label="Type", inline=True,
                           on_change=lambda i: setattr(d, "type_idx", i)),
                TextInputField(d.host, id="db:newconn:host", label="Host", on_change=lambda v: setattr(d, "host", v)),
                NumberField(d.port, 1, 65535, id="db:newconn:port", label="Port", step=1, precision=0,
                            on_change=lambda v: setattr(d, "port", int(v))),
                TextInputField(d.user, id="db:newconn:user", label="User", placeholder="postgres",
                               on_change=lambda v: setattr(d, "user", v)),
                PasswordField(d.password, id="db:newconn:password", label="Password",
                              on_change=lambda v: setattr(d, "password", v)),
                ToggleField(d.ssl, id="db:newconn:ssl", label="Use SSL", on_change=lambda v: setattr(d, "ssl", v)),
            ],
            id="db:newconn:form",
            has_focus=True,
            label_position="Left",
            label_align="End",
            label_width=96 if px else 10,
            spacing={"row_gap": 14, "padding": 16} if px else None,
            size="content",
        )
        return Column(Text("Configure a new database connection.", size=28 if px else "content"), form)

    # --- export wizard -----------------------------------------------------------------

    EXPORT_FORMATS = [("CSV", "csv"), ("JSON", "json"), ("SQL", "sql")]

    def open_export_wizard(self) -> None:
        """Starts the wizard, or says why it cannot (nothing to export)."""
        if self.selected_table is None:
            self.push_toast("Run a query with results first", "Info")
            return
        self.export = ExportState()
        self.pane = "export"
        self.app.show_dialog(
            cast("Node", LiveContent(self.export_view)),
            title="Export results",
            on_close=lambda _id: setattr(self, "pane", None),
            width=520 if self.pixel_host else None,
            height=300 if self.pixel_host else None,
        )

    @property
    def export_filename(self) -> str:
        return f"{self.selected_table or 'results'}.{self.EXPORT_FORMATS[self.export.format_idx][1]}"

    @property
    def export_destination_preview(self) -> str:
        return f"{self.export.destination.rstrip('/')}/{self.export_filename}"

    def close_export(self) -> None:
        self.pane = None
        self.app.close_dialog()

    def cancel_export(self) -> None:
        self.close_export()
        self.message = "export cancelled"

    def start_export(self) -> None:
        """Starts the progress bar; `on_tick` fills it."""
        self.export.step = "Progress"
        self.export.progress_pct = 0

    def browse_export_destination(self) -> None:
        """Opens the platform's folder picker (a `FolderPicker` overlay on a
        terminal) and puts the chosen directory in the destination field."""

        def chosen(path: Optional[str]) -> None:
            if path is not None:
                self.export.destination = path

        self.app.show_folder_dialog("Export destination", on_result=chosen)

    def finish_export(self) -> None:
        rows = len(self.query_rows)
        self.close_export()
        self.message = f"exported {rows} rows to {self.export_filename}"
        self.push_toast(f"Exported {rows} rows to {self.export_filename}", "Success")

    def export_view(self) -> Node:
        ex = self.export
        rows = len(self.query_rows)
        summary = f' Export {rows} row{"" if rows == 1 else "s"} from "{self.selected_table or "results"}". '

        def line(text: str, id: str, **kwargs: Any) -> Node:
            return StatusBar([status_segment(text, **kwargs)], [], id=id, size="content")

        def buttons(*specs: Tuple[str, str, Callable[[], None]]) -> Node:
            last = len(specs) - 1
            return Row(
                *[Button(label, id=id, on_click=fn, size="content", variant="Primary" if i == last else "Secondary")
                  for i, (label, id, fn) in enumerate(specs)],
                gap=8 if self.pixel_host else 1,
                size="content",
            )

        def go(step: str) -> Callable[[], None]:
            return lambda: setattr(ex, "step", step)

        if ex.step == "Format":
            body = [
                line(summary, "db:export:format-summary"),
                Form(
                    [
                        SelectField([plain(label) for label, _ in self.EXPORT_FORMATS], ex.format_idx,
                                    id="db:export:format", label="Format",
                                    on_change=lambda idx: setattr(ex, "format_idx", idx)),
                        ToggleField(ex.include_headers, id="db:export:headers", label="Include column headers",
                                    on_change=lambda v: setattr(ex, "include_headers", v)),
                        ToggleField(ex.overwrite, id="db:export:overwrite", label="Overwrite if exists",
                                    on_change=lambda v: setattr(ex, "overwrite", v)),
                    ],
                    id="db:export:form",
                    has_focus=True,
                ),
            ]
            actions = buttons(("Cancel", "db:export:cancel", self.cancel_export), ("Next", "db:export:next", go("Destination")))
        elif ex.step == "Destination":
            body = [
                line(summary, "db:export:dest-summary-1"),
                Row(
                    TextField(ex.destination, id="db:export:destination", size="content",
                              on_change=lambda v: setattr(ex, "destination", v)),
                    Button("Browse...", id="db:export:browse", on_click=self.browse_export_destination, size="content"),
                    gap=8 if self.pixel_host else 1,
                    size="content",
                ),
                line(f" Destination: {self.export_destination_preview} ", "db:export:dest-summary-2"),
            ]
            actions = buttons(("Back", "db:export:back", go("Format")), ("Export", "db:export:start", self.start_export))
        else:
            body = [
                line(f" Format: {self.EXPORT_FORMATS[ex.format_idx][0]} ", "db:export:progress-summary-1"),
                line(f" Destination: {self.export_destination_preview} ", "db:export:progress-summary-2"),
                Progress(ex.progress_pct / 100, id="db:export:progress", label=f"Exporting... {ex.progress_pct}%"),
            ]
            actions = buttons(("Done" if ex.progress_pct >= 100 else "Exporting...", "db:export:finish", self.finish_export))
        return Column(
            Text("Write the current results to a file.", size=28 if self.pixel_host else "content"),
            *body,
            actions,
        )

    # --- menu bar, command center, palette ----------------------------------------

    def menu_bar_view(self) -> Node:
        menus = [
            Menu(
                "&File",
                [
                    MenuItem("New Query", id="menu:file:new-query", key_equivalent="Ctrl+T"),
                    MenuItem("Save Query", id="menu:file:save", key_equivalent="Ctrl+S"),
                    MenuSeparator(),
                    MenuItem("Close Tab", id="menu:file:close-tab", key_equivalent="Ctrl+W"),
                    MenuSeparator(),
                    MenuItem("Quit", id="menu:file:quit"),
                ],
                id="menu:file",
            ),
            Menu(
                "&Edit",
                [
                    MenuItem("Undo", id="menu:edit:undo"),
                    MenuItem("Redo", id="menu:edit:redo"),
                    MenuSeparator(),
                    MenuItem("Cut", id="menu:edit:cut"),
                    MenuItem("Copy", id="menu:edit:copy"),
                    MenuItem("Paste", id="menu:edit:paste"),
                    MenuSeparator(),
                    MenuItem("Select All", id="menu:edit:select-all"),
                ],
                id="menu:edit",
            ),
            Menu(
                "&Query",
                [
                    MenuItem("Run Query", id="menu:query:run", key_equivalent="Ctrl+Enter"),
                    MenuSeparator(),
                    MenuItem("Command Palette...", id="menu:query:palette", key_equivalent="Ctrl+K"),
                    MenuSeparator(),
                    MenuItem("Compare Schema...", id="menu:query:schema-diff"),
                    MenuItem("Performance", id="menu:query:performance"),
                    MenuItem("ER Diagram", id="menu:query:er-diagram"),
                    MenuItem("Terminal", id="menu:query:terminal"),
                    MenuItem("Multi-Statement Results", id="menu:query:multi-query"),
                    MenuSeparator(),
                    MenuItem("Export Results...", id="menu:query:export"),
                ],
                id="menu:query",
            ),
            Menu(
                "&View",
                [
                    MenuItem("Toggle Sidebar", id="menu:view:toggle-sidebar", key_equivalent="Ctrl+B"),
                    MenuItem("Toggle Bottom Panel", id="menu:view:toggle-bottom"),
                    MenuItem("Toggle AI Assistant", id="menu:view:toggle-ai"),
                    MenuSeparator(),
                    MenuItem("Show Output", id="menu:view:show-output"),
                    MenuItem("Show Terminal Panel", id="menu:view:show-terminal"),
                ],
                id="menu:view",
            ),
            Menu(
                "&Help",
                [MenuItem("Documentation", id="menu:help:docs"), MenuItem("About", id="menu:help:about")],
                id="menu:help",
            ),
        ]
        # macOS installs the menu bar into the OS menu bar; the painted leaf
        # would still reserve a blank row, so a pixel host there gives it none.
        size = 0 if self.pixel_host and sys.platform == "darwin" else "content"
        return MenuBar(menus, id="db:menu-bar", size=size, on_activate=self.on_menu_activate)

    def on_menu_activate(self, item_id: str) -> None:
        handler = self.menu_actions().get(item_id)
        if handler is None:
            self.message = f"{item_id} (not wired)"
        else:
            handler()

    def menu_actions(self) -> Dict[str, Callable[[], object]]:
        shell = self.app.shell
        return {
            "menu:file:save": lambda: setattr(self, "message", "query saved"),
            "menu:file:quit": self.app.quit,
            "menu:file:close-tab": lambda: self.close_tab(self.active_tab_idx),
            "menu:edit:undo": self.doc.undo,
            "menu:edit:redo": self.doc.redo,
            "menu:edit:cut": self.edit_cut,
            "menu:edit:copy": self.edit_copy,
            "menu:edit:paste": self.edit_paste,
            "menu:edit:select-all": self.doc.select_all,
            "menu:query:run": self.run_query,
            "menu:query:palette": self.open_palette,
            "menu:query:schema-diff": self.open_schema_diff,
            "menu:query:performance": lambda: self.open_pane("performance"),
            "menu:query:er-diagram": self.open_er_diagram,
            "menu:query:terminal": lambda: self.open_pane("terminal"),
            "menu:query:multi-query": lambda: self.open_pane("multi_query"),
            "menu:query:export": self.open_export_wizard,
            "menu:view:toggle-sidebar": shell.toggle_sidebar,
            "menu:view:toggle-bottom": shell.toggle_bottom_panel,
            "menu:view:toggle-ai": self.toggle_ai_panel,
            "menu:view:show-output": lambda: self.show_bottom_tab(BOTTOM_OUTPUT_TAB),
            "menu:view:show-terminal": lambda: self.show_bottom_tab(BOTTOM_TERMINAL_TAB),
        }

    def edit_copy(self) -> None:
        """Copies the editor's selection to the system clipboard."""
        text = self.doc.selected_text()
        if text:
            self.doc.copy()
            self.app.actions.clipboard_write_text(text)

    def edit_cut(self) -> None:
        self.edit_copy()
        self.doc.cut()

    def edit_paste(self) -> None:
        """Reads the system clipboard and hands its text to the editor."""
        text = self.app.actions.clipboard_read_text()
        if text:
            self.doc.paste(text)

    def show_bottom_tab(self, tab_id: str) -> None:
        self.bottom_tab = tab_id
        self.app.shell.show_bottom_tab(tab_id)

    def command_center_view(self) -> Node:
        # `CommandCenter` reports a height only in cells, so a pixel host
        # needs it sized to a title-bar row explicitly.
        return CommandCenter(
            id="db:command-center",
            back_enabled=True,
            forward_enabled=True,
            search_label=f"{self.connection.name} / {self.selected_table or 'query'}",
            on_back=lambda: setattr(self, "message", "Back (no tab history)"),
            on_forward=lambda: setattr(self, "message", "Forward (no tab history)"),
            on_search=self.open_palette,
            size=COMMAND_CENTER_PX_HEIGHT if self.pixel_host else "content",
        )

    def palette_actions(self) -> List[Tuple[str, Callable[[], None]]]:
        """The palette's `(label, action)` list, in display order: the
        commands, then every table of every connection."""
        actions: List[Tuple[str, Callable[[], None]]] = []
        if self.selected_table is not None:
            actions.append(("Run query", self.run_query))
        actions += [
            ("Format SQL", self.format_query),
            ("New connection", self.open_new_connection),
            ("Compare schema...", self.open_schema_diff),
            ("Open ER diagram", self.open_er_diagram),
            ("New Query (multi-statement)", lambda: self.open_pane("multi_query")),
            ("Open Performance tab", lambda: self.open_pane("performance")),
            ("Export results...", self.open_export_wizard),
            ("Toggle AI Assistant", self.toggle_ai_panel),
            ("Open Terminal", lambda: self.open_pane("terminal")),
        ]
        seen: "set[str]" = set()
        for conn in CONNECTIONS:
            for table in conn.tables:
                if table not in seen:
                    seen.add(table)
                    actions.append((table, partial(self.open_table, table, move_cursor=True)))
        return actions

    def filtered_palette_actions(self) -> List[Tuple[str, Callable[[], None]]]:
        q = self.palette_query.lower()
        return [a for a in self.palette_actions() if q in a[0].lower()]

    def open_palette(self) -> None:
        self.open_pane("palette")
        self.palette_query = ""
        self.palette_selected = 0
        # Give the palette's input keyboard focus. The handle is mid-borrow
        # here, so the focus move goes through the deferred actions.
        self.app.actions.set_focus("db:palette")

    def palette_view(self) -> Node:
        items: List["PaletteItem"] = [{"text": plain(label)} for label, _ in self.filtered_palette_actions()]
        selected = max(0, min(len(items) - 1, self.palette_selected)) if items else 0
        return Palette(
            items,
            id="db:palette",
            title="Go to anywhere",
            has_focus=True,
            query=self.palette_query,
            selected_idx=selected,
            on_query_change=self.on_palette_query,
            on_select=lambda idx: setattr(self, "palette_selected", idx),
            on_confirm=self.on_palette_confirm,
            on_close=self.close_pane,
        )

    def on_palette_query(self, value: str) -> None:
        self.palette_query = value
        self.palette_selected = 0

    def on_palette_confirm(self, idx: int) -> None:
        actions = self.filtered_palette_actions()
        self.pane = None
        if 0 <= idx < len(actions):
            actions[idx][1]()

    # --- shell regions --------------------------------------------------------------

    def title_bar_view(self) -> Node:
        return Column(self.menu_bar_view(), self.command_center_view())

    def cursor_line_col(self) -> Tuple[int, int]:
        """The editor caret as 1-based (line, column)."""
        before = self.doc.get_text()[: self.doc.get_cursor_offset()]
        return before.count("\n") + 1, len(before) - (before.rfind("\n") + 1) + 1

    def status_bar_view(self) -> Node:
        left = [status_segment(f" {self.connection.name} ", accent=True)]
        if self.message:
            left.append(status_segment(f" {self.message} ", muted=True))
        line, col = self.cursor_line_col()
        right = [status_segment(f" {len(self.query_rows)} rows | {self.last_run_ms}ms | Ln {line}, Col {col} ")]
        return StatusBar(left, right, id="db:status")

    def on_shell_event(self, event: Dict[str, Any]) -> None:
        if "PanelChanged" in event:
            self.active_panel = event["PanelChanged"]["panel_id"]
        elif "BottomItemClicked" in event and event["BottomItemClicked"]["id"] == SETTINGS_ITEM:
            self.open_settings()

    def on_bottom_panel_event(self, event: Dict[str, Any]) -> None:
        if "TabActivated" in event:
            self.bottom_tab = event["TabActivated"]

    def sidebar_view(self) -> Node:
        """The body of whichever sidebar panel the activity bar selected."""
        if self.active_panel == PANEL_CONNECTIONS:
            return self.connections_sidebar()
        if self.active_panel == PANEL_AI:
            return self.ai_view()
        label = {
            PANEL_SEARCH: "Search across queries",
            PANEL_HISTORY: "Recent queries",
            PANEL_EXTENSIONS: "Installed extensions",
        }.get(self.active_panel, self.active_panel)
        return Column(Text(f" {label}"), Text(" (nothing here yet)"))

    def bottom_panel_view(self) -> Node:
        """Under the bottom panel's tab strip: the Output log, or the terminal."""
        if self.bottom_tab == BOTTOM_TERMINAL_TAB:
            return self.terminal_view("db:bottom-terminal")
        lines = self.output_log[-20:] or ["(no output yet)"]
        return Column(*[Text(f" {line}") for line in lines])

    def connections_sidebar(self) -> Node:
        px = self.pixel_host

        def view_button(mode: str, id: str, label: str, icon: "Icon", tooltip: str) -> Node:
            # Icon-only on a pixel host; a terminal keeps a text label (icons need a Nerd Font).
            # `height`/`valign` keep the pill at SIDEBAR_HEADER_BUTTON_PX_HEIGHT, centred in the
            # taller header row, rather than stretching to the row's own SIDEBAR_HEADER_PX_HEIGHT.
            return Button("" if px else label, id=id, icon=icon, tooltip=tooltip, size="content",
                          variant="Primary" if self.sidebar_view_mode == mode else "Secondary",
                          height=SIDEBAR_HEADER_BUTTON_PX_HEIGHT if px else None,
                          valign="Center" if px else None,
                          on_click=lambda: setattr(self, "sidebar_view_mode", mode))

        buttons = [
            view_button("Tree", "db:sidebar:view:tree", "List", {"codicon": "list-unordered", "fallback": "L"}, "List view"),
            view_button("Grid", "db:sidebar:view:grid", "Grid", {"codicon": "table", "fallback": "G"}, "Grid view"),
        ]
        # The label and the two view toggles share one row on a pixel host, as in the reference.
        # The label is inset from the sidebar edge and centred in the fixed-height header.
        toggle = (
            Row(
                Text("CONNECTIONS", padding={"x": SIDEBAR_INSET_PX}, valign="Center", size=None),
                *buttons,
                size=SIDEBAR_HEADER_PX_HEIGHT,
            )
            if px
            else Column(Text("CONNECTIONS", padding={"x": SIDEBAR_INSET_PX}), Row(*buttons, size="content"))
        )
        if self.sidebar_view_mode == "Grid":
            grid = IconGrid(
                [
                    {
                        "id": f"db:conngrid:{i}",
                        "icon": CONNECTION_ICON,
                        "image": None,
                        "label": plain(f"{c.name} — {len(c.tables)} {'table' if len(c.tables) == 1 else 'tables'}"),
                        "detail": None,
                        "decoration": "Normal",
                    }
                    for i, c in enumerate(self.connections)
                ],
                id="db:conngrid",
                selected=self.connection_idx,
                has_focus=True,
                on_select=lambda i: self.select_connection(self.connections[i].name),
                on_activate=lambda i: self.select_connection(self.connections[i].name),
            )
            return Column(toggle, grid)

        rows, targets = self.rows()
        combo = ComboBox(
            [c.name for c in self.connections],
            self.combo_text,
            id="db:connection",
            size="content",
            # Native units: pixels inside the field on a pixel host; the TUI border already insets it.
            padding_x=SIDEBAR_INSET_PX if px else None,
            committed=self.connection.name,
            open=self.combo_open,
            highlighted=self.combo_highlighted,
            on_text_change=self.on_combo_text,
            on_highlight_change=lambda i: setattr(self, "combo_highlighted", i),
            on_commit=self.select_connection,
            on_cancel=self.on_combo_cancel,
        )

        def on_click(path: List[int], _button: str) -> None:
            self.tree_cursor = path
            if len(path) < 3:
                self.toggle_expand(path)

        def on_context_menu(path: List[int], position: Dict[str, float]) -> None:
            paths = [r["path"] for r in rows]
            table = targets[paths.index(path)].table if path in paths else None
            if table is not None:
                self.show_context_menu(
                    [(f"db:ctx:open:{table}", f"Open {table}"), (f"db:ctx:copy:{table}", "Copy table name")],
                    position,
                )

        tree = Tree(
            rows,
            id="db:tree",
            selected_path=self.tree_cursor,
            has_focus=True,
            style=TREE_STYLE,
            on_click=on_click,
            on_toggle_expand=self.toggle_expand,
            on_activate=self.open_table_at_path,
            on_context_menu=on_context_menu,
        )
        return Column(combo, toggle, tree)

    def on_combo_text(self, text: str) -> None:
        self.combo_text = text
        self.combo_open = True

    def on_combo_cancel(self) -> None:
        self.combo_text = self.connection.name
        self.combo_open = False

    # --- the query tab -----------------------------------------------------------

    def tab_bar_view(self) -> Node:
        return TabBar(
            [
                {"label": tab_label(tab_id), "is_active": i == self.active_tab_idx, "is_closable": True}
                for i, tab_id in enumerate(self.open_tabs)
            ],
            id="db:tabs",
            active_accent=ACCENT,
            size="content",
            on_activate=self.activate_tab,
            on_close=self.close_tab,
            on_reorder=self.reorder_tab,
        )

    def editor_view(self) -> Node:
        return CodeEditor(self.doc, id="db:editor", line_numbers=self.settings.line_numbers, on_change=self.on_editor_change)

    def results_view(self) -> Node:
        def on_context_menu(idx: int, position: Dict[str, float]) -> None:
            self.show_context_menu([(f"db:ctx:copy-row:{idx}", "Copy row")], position)

        return Table(
            self.query_columns,
            self.query_rows,
            id="db:results",
            bordered=True,
            striped=True,
            # Breathing room in a pixel window; one cell of inset on a
            # terminal, where a wider inset would eat a narrow column.
            row_height=28,
            cell_padding_x=8 if self.pixel_host else 1,
            selected=self.results_selected if self.query_rows else None,
            on_select=lambda idx: setattr(self, "results_selected", idx),
            column_overrides=self.column_overrides,
            on_column_resized=lambda _col, overrides: setattr(self, "column_overrides", overrides),
            on_context_menu=on_context_menu,
        )

    def columns_view(self) -> Node:
        """The Columns inspector: the active table's column names and types."""
        columns = columns_for(self.selected_table) if self.selected_table else []
        return Table(
            [{"title": "COLUMNS", "width": {"Flex": 1.0}}, {"title": "", "width": {"Flex": 1.0}}],
            [{"cells": [plain(name), plain(ty)]} for name, ty in columns],
            id="db:columns",
            row_height=28,
            cell_padding_x=8 if self.pixel_host else 1,
        )

    def query_tab_view(self) -> Node:
        results = Split(
            self.results_view(), self.columns_view(), id="db:results-split", orientation="horizontal", ratio=0.78
        )
        editor_and_results = Split(
            self.editor_view(), results, id="db:body-split", orientation="vertical", ratio=0.4
        )
        return Column(self.tab_bar_view(), self.toolbar_view(), editor_and_results)

    def view(self) -> Node:
        if self.pane == "palette":
            return self.palette_view()
        build = self.workspace_tab_builders().get(self.active_tab_kind)
        # A workspace tab replaces the toolbar, editor and results.
        return Column(self.tab_bar_view(), build()) if build else self.query_tab_view()

    def workspace_tab_builders(self) -> Dict[str, Callable[[], Node]]:
        return {
            "diff": self.schema_diff_view,
            "perf": self.performance_view,
            "er": self.er_diagram_view,
            "term": lambda: self.terminal_view("db:terminal"),
            "mq": self.multi_query_view,
        }

    # --- schema diff ------------------------------------------------------------------------

    def open_schema_diff(self) -> None:
        if self.selected_table is None:
            self.message = "open a table before comparing its schema"
            return
        self.open_pane("schema_diff")

    def schema_diff_view(self) -> Node:
        active_id = self.open_tabs[self.active_tab_idx] if self.open_tabs else ""
        table = active_id[len("diff:"):] if active_id.startswith("diff:") else (self.selected_table or self.connection.tables[0])
        left, right, hunks = build_schema_diff(table)
        diff = DiffView(
            left,
            right,
            hunks,
            id="db:schema-diff",
            left_label=f"{self.connection.name} (current)",
            right_label="proposed",
            scroll_offset=self.diff_scroll_offset,
            focused_pane=cast("DiffPane", self.diff_focused_pane),
            has_focus=True,
            on_scroll=lambda offset: setattr(self, "diff_scroll_offset", offset),
            on_pane_focus=lambda pane: setattr(self, "diff_focused_pane", pane),
        )
        return diff

    # --- performance ------------------------------------------------------------------------

    def run_benchmark(self) -> None:
        """Starts one simulated run; it lands after `BENCHMARK_SECONDS`."""
        if self.benchmark_running:
            return
        self.benchmark_running = True
        self.message = "running benchmark..."
        self.after(BENCHMARK_SECONDS, self.finish_benchmark)

    def finish_benchmark(self) -> None:
        """Appends the run, evicting the oldest past the cap."""
        self.benchmark_running = False
        ms = mock_next_run_ms(self.perf_runs)
        self.perf_runs.append(PerfRun(self.perf_runs[-1].id + 1, ms))
        del self.perf_runs[:-PERF_MAX_RUNS]
        self.message = f"benchmark run complete: {ms}ms"

    def performance_view(self) -> Node:
        runs = self.perf_runs
        avg = sum(r.ms for r in runs) // len(runs) if runs else 0
        last = runs[-1].ms if runs else 0
        chart = Chart(
            "Bar",
            [{"label": "Query timing", "data": [r.ms for r in runs], "color": ACCENT, "fill": False}],
            id="db:perf-chart",
            x_label="Run",
            y_label="ms",
            x_range=(runs[0].id if runs else 1, runs[-1].id if runs else 1),
            x_ticks=max(1, len(runs) - 1),
            y_ticks=4,
            show_grid=True,
            on_point_click=lambda series_idx, data_idx: setattr(
                self, "message", f"run {data_idx + 1} (series {series_idx}) clicked"
            ),
        )
        band = Row(
            Button("Run benchmark", id="db:perf-run", on_click=self.run_benchmark, size="content"),
            StatusBar([status_segment(f" {len(runs)} runs · avg {avg}ms · last {last}ms ", muted=True)], [],
                      id="db:perf-summary", size="content"),
            size="content",
        )
        return Column(band, chart)

    # --- ER diagram -----------------------------------------------------------------------------

    def open_er_diagram(self) -> None:
        self.er.reset()
        self.open_pane("er_diagram")

    def er_diagram_view(self) -> Node:
        band = Row(
            Button("Reset view", id="er:reset-view", variant="Secondary", on_click=self.er.reset, size="content"),
            StatusBar([status_segment(" Drag pans · wheel zooms · or arrows and +/- ", muted=True)], [],
                      id="db:er-hint", size="content"),
            size="content",
        )
        return Column(band, ErDiagram(self.er, id="db:er-diagram"))

    # --- terminal ---------------------------------------------------------------------------------

    def terminal_view(self, id: str) -> Node:
        """A mocked psql session painted into a `Terminal`: the app fills the
        cell grid itself, one cell per character, and the canned responses of
        `fake_terminal_response` stand in for a real shell."""
        bg: "Color" = {"r": 10, "g": 10, "b": 10, "a": 255}

        def row(text: str, is_command: bool) -> List["TerminalCell"]:
            return [{"text": ch, "fg": FG if is_command else FG_MUTED, "bg": bg} for ch in text]

        rows = [row(f"=# {text}" if is_command else text, is_command) for text, is_command in self.terminal_lines]
        rows.append(row(f"=# {self.terminal_input}", True))
        return Terminal(rows, id=id)

    def terminal_submit(self) -> None:
        command, self.terminal_input = self.terminal_input, ""
        self.terminal_lines.append((command, True))
        self.terminal_lines += [(line, False) for line in fake_terminal_response(command)]
        del self.terminal_lines[:-TERMINAL_MAX_LINES]

    def on_terminal_key(self, key: Dict[str, Any]) -> bool:
        """Typing into the terminal; every key is swallowed so it cannot leak
        to tree navigation or the quit keys."""
        if isinstance(key.get("Char"), str):
            self.terminal_input += key["Char"]
        elif key.get("Named") == "Backspace":
            self.terminal_input = self.terminal_input[:-1]
        elif key.get("Named") == "Enter":
            self.terminal_submit()
        return True

    # --- multi-statement results ---------------------------------------------------------------------

    def multi_query_view(self) -> Node:
        """Three result sets as collapsible, resizable `MultiSectionView`
        sections, under the statements that produced them. Each section is
        a `TableBody`."""
        sections = [
            MsvSection(
                f"db:multiquery:section:{i}",
                f"{label} \u00b7 {len(rows)} {'row' if len(rows) == 1 else 'rows'}",
                TableBody(
                    [{"title": c.upper(), "width": {"Flex": 1.0}} for c in columns],
                    [{"cells": [plain(cell) for cell in row]} for row in rows],
                    id=f"db:multiquery:table:{i}", striped=True, bordered=True,
                ),
                collapsed=self.multi_collapsed[i],
            )
            for i, (label, columns, rows) in enumerate(MULTI_QUERY_RESULT_SETS)
        ]
        sections_view = MultiSectionView(
            sections, id="db:multiquery:sections", allow_resize=True,
            on_collapse=self.on_multi_collapse,
        )
        sql_lines = [
            StatusBar([{"text": f" {line}", "fg": FG_MUTED, "bg": {"r": 25, "g": 25, "b": 25, "a": 255},
                        "bold": False, "action_id": None}], [], id=f"db:multiquery:sql:{i}", size="content")
            for i, line in enumerate(MULTI_QUERY_SQL.split("\n"))
        ]
        return Column(*sql_lines, sections_view)

    def on_multi_collapse(self, section: int, collapsed: bool) -> None:
        self.multi_collapsed[section] = collapsed

    # --- AI assistant ------------------------------------------------------------------------------------

    def toggle_ai_panel(self) -> None:
        """Shows the AI panel in the sidebar, or goes back to the explorer."""
        self.active_panel = PANEL_CONNECTIONS if self.active_panel == PANEL_AI else PANEL_AI
        self.app.shell.set_sidebar_visible(True)
        self.app.shell.show_panel(self.active_panel)

    def on_ai_submit(self, text: str) -> None:
        """Shows the question and a spinner, then the reply after
        `AI_THINKING_SECONDS`. The reply is rendered from markdown."""
        if self.ai_thinking:
            return
        self.ai_thinking = True
        self.ai_chat.push_turn("User", text)
        self.ai_chat.clear_input()
        self.ai_chat.fields["busy"] = True
        self.after(AI_THINKING_SECONDS, partial(self.finish_ai_reply, text))

    def finish_ai_reply(self, text: str) -> None:
        reply, self.ai_chips = craft_ai_reply(text)
        self.ai_chat.push_turn("Assistant", markdown_to_styled(reply))
        self.ai_chat.fields["busy"] = False
        self.ai_thinking = False

    def load_chip(self, chip: AiChip) -> None:
        self.doc.set_text(chip.sql)
        self.message = f"loaded: {chip.label}"

    def ai_view(self) -> Node:
        chips = [
            Button(chip.label, id=f"db:ai-chip:{i}", on_click=partial(self.load_chip, chip), size="content")
            for i, chip in enumerate(self.ai_chips)
        ]
        return Column(Chat(self.ai_chat, id="db:ai-chat", on_submit=self.on_ai_submit), *chips)

    # --- dropped files ------------------------------------------------------------------------------------

    def load_sql_file(self, path: str) -> None:
        try:
            self.doc.set_text(Path(path).read_text())
            self.message = f"loaded {path}"
        except OSError as err:
            self.message = f"failed to load {path}: {err}"

    def on_files_dropped(self, paths: List[str]) -> None:
        """Loads the first dropped `.sql` file into the editor; other files
        are ignored."""
        sql = next((p for p in paths if p.lower().endswith(".sql")), None)
        if sql is not None:
            self.load_sql_file(sql)

    # --- events not claimed by a node callback ------------------------------------

    def on_event(self, event: Any) -> bool:
        """Global input: shortcuts, raw wire events for the leaves with no
        typed callbacks, and text entry into the editor. Returning True
        claims the event, which also keeps a typed `q` from quitting the app.
        """
        if not isinstance(event, dict):
            return False

        if "KeyPressed" in event:
            if self.on_shortcut(event["KeyPressed"]):
                return True

        if "FilesDropped" in event:
            self.on_files_dropped(event["FilesDropped"]["paths"])
            return True

        if "KeyPressed" in event and (self.active_tab_kind == "term" or self.bottom_tab == BOTTOM_TERMINAL_TAB):
            key_event = event["KeyPressed"]
            key_mods = key_event.get("modifiers") or {}
            if not (key_mods.get("ctrl") or key_mods.get("cmd")):
                return self.on_terminal_key(key_event["key"])

        if "CompletionItemActivated" in event:
            widget_id, idx = event["CompletionItemActivated"]
            if widget_id == COMPLETIONS_ID:
                self.accept_completion(idx)
            return True

        if "ContextMenuItemActivated" in event:
            self.on_context_menu_item(event["ContextMenuItemActivated"])
            return True

        if "KeyPressed" in event and self.app._focused_id == "db:editor":
            # The editor takes every key it is focused for.
            self.doc.handle_key(event)
            return True

        name = key_name(event)
        if name is None:
            return False
        if self.pane is not None or self.active_tab_kind != "query":
            return True
        self.message = ""
        if name == "Down":
            self.move_tree_cursor(1)
        elif name == "Up":
            self.move_tree_cursor(-1)
        elif name == "Right":
            self.expand_cursor()
        elif name == "Left":
            self.collapse_cursor()
        elif name == "Enter":
            self.open_table_at_path(self.tree_cursor)
        else:
            return False
        return True

    def on_shortcut(self, key_event: Dict[str, Any]) -> bool:
        """Ctrl+K and the menus' Ctrl+letter shortcuts."""
        key, mods = key_event["key"], key_event.get("modifiers") or {}
        char = key.get("Char") if isinstance(key, dict) else None
        # Cmd answers like Ctrl: the runtime does not fold one into the other.
        if not (mods.get("ctrl") or mods.get("cmd")) or char is None:
            return False
        if char == "k":
            self.open_palette()
            return True
        item = CTRL_SHORTCUTS.get(char)
        if item is None:
            return False
        self.on_menu_activate(item)
        return True

    def on_context_menu_item(self, item_id: str) -> None:
        if item_id.startswith("db:ctx:open:"):
            self.open_table(item_id[len("db:ctx:open:"):], move_cursor=True)
        elif item_id.startswith("db:ctx:copy:"):
            self.message = f'copied "{item_id[len("db:ctx:copy:"):]}"'
        elif item_id.startswith("db:ctx:toolbar:"):
            self.toolbar_action(item_id[len("db:ctx:toolbar:"):])
        elif item_id.startswith("db:ctx:copy-row:"):
            self.message = f"copied row {item_id[len('db:ctx:copy-row:'):]}"


def _run_headless(db: DbClientApp) -> None:
    """Moves the tree cursor down one row, opens that table, prints the screen."""
    for key in ("Down", "Enter"):
        db.app.push_event(
            {"KeyPressed": {"key": {"Named": key}, "modifiers": {"shift": False, "ctrl": False, "alt": False, "cmd": False}, "repeat": False}}
        )
        db.app.step()
    print(db.app.screen())
    print(f"\nselected_table={db.selected_table}  rows={len(db.query_rows)}  message={db.message}")


if __name__ == "__main__":
    flags = set(sys.argv[1:])
    db = DbClientApp(pixel_host="--native" in flags)
    # `--open=<pane>` starts on a pane (new_connection, settings, export, ...), handy for screenshots.
    for flag in flags:
        if flag.startswith("--open="):
            pane = flag.split("=", 1)[1]
            if pane == "new_connection":
                db.open_new_connection()
            else:
                db.open_pane(pane)
    if "--tui" in flags:
        db.enable_nerd_fonts_guess().app.run_tui()
    elif "--native" in flags:
        db.app.run_native(title="quadraui db client", width=1360, height=860)
    else:
        _run_headless(db)
