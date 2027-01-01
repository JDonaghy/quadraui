// A Node/TypeScript port of `quadraui/examples/common/db_client_app.rs`'s
// "ready-to-port core" tier -- see `/Users/john/.claude/plans/keen-petting-lemur.md`
// Phase 3, step 1. Matches the Electron reference app's shape (schema tree +
// connection combo box in the sidebar, a toolbar, a SQL editor over a result
// table, a status bar, right-click context menus, and a Settings panel with
// the same field set: row-limit dropdown, auto-complete toggle, word-wrap/
// line-numbers toggles, a connection-string-template text area) using only
// quadraui-node primitives that have a real, working `js/app/nodes.ts`
// constructor today -- no raw wire descriptors, no workarounds.
//
// The AI assistant is a `Chat` over a `ChatModel` in a second sidebar
// panel, with scripted markdown replies and suggestion chips.
//
// Left out of this port (permanently blocked -- see the plan): the
// export wizard's embedded destination picker (no
// embeddable PathPicker descriptor, filed as quadraui#3422) -- the real
// OS-native folder dialog is the wizard's sanctioned replacement for that
// step, not a lesser stand-in (see Phase 3 step 3 below).
//
// Phase 3 step 2 batch (a) adds the top menu bar (`MenuBar`/`Menu`/
// `MenuItem`/`MenuSeparator`) plus a `Palette` (Ctrl+K) and
// `CommandCenter` leaf, both typed `nodes.ts` constructors. The
// `&File`/`&Edit`/`&Query`/`&Help` menus and the palette's own action set
// are trimmed to what this tier's app actually does -- no `&View` menu
// (its Rust targets -- sidebar/output-panel/AI toggle, terminal -- don't
// exist in this port yet) and no export-wizard palette entry, for the
// same reason.
//
// Phase 3 step 2 batch (b) adds a schema diff tab (a typed `DiffView`), a
// performance tab (a typed `Chart`, `kind: "Bar"`), and an ER diagram tab
// (`ErDiagram`, a real `defineWidget` component -- see `examples/rating.ts`
// for the pattern this follows). Each is reachable from the `&Query` menu
// and the palette, and swaps the body to a second pane with a "Back"
// button, the same shape Settings/Palette already use.
//
// Phase 3 step 2 batch (d) -- the last batch of step 2 -- adds real toast
// notifications and a connections grid. Toast is reachable only via
// `app.actions.showOverlay("toast", descriptor, null)` with an untyped
// descriptor (confirmed: no `Toast` interface in `js/wire.d.ts`); wired at
// exactly the two call sites `db_client_app.rs`'s own `push_toast` uses for
// features this port actually has -- "Connected: {name}" on a connection
// switch and "Settings saved" -- and nowhere else (Save Query and closing
// a tab get no toast on the Rust side either, confirmed by reading its
// source, so neither invents one here). The connections grid is a real
// `IconGrid()` (a ready, constructor-backed primitive, unlike every raw
// leaf above), a card per connection with a "List"/"Grid" toggle above the
// sidebar tree, same shape as the Rust port's `SidebarViewMode`.
//
// Phase 3 step 3 adds the export wizard: format select + two checkboxes
// (`Form`/`DropdownField`/`ToggleField`, ready tier) -> destination, via
// the real OS-native folder dialog (`app.actions.showFolderDialog`, the
// deferred, handler-safe twin of `QuiApp::showFolderDialog` -- calling the
// latter straight from a dispatch handler raises `ReentrantCallError`) --
// -> progress (a typed `Progress`) -> a real completion toast via
// `_pushToast`. Reachable from the `&Query` menu and the palette
// ("Export results...", matching `db_client_app.rs`'s own
// `EXPORT_PALETTE_LABEL`), guarded the same way Rust's own
// `try_open_export_wizard` is ("Run a query with results first", via a
// real toast, ported verbatim).
//
// Four real, worth-naming divergences from the Rust port, all because of
// how this binding's App/`js/app/nodes.ts` layer actually works (not
// workarounds -- the sanctioned shape for each):
//
//  1. The SQL editor is a `CodeEditor` over a `Document`, which owns the
//     buffer, cursor, selection and undo history; the Edit menu's Undo,
//     Redo, Cut, Copy and Select All drive that `Document`, and `_onKey`
//     hands the focused editor every key through `Document.handleKey`.
//  2. New Connection is a real floating modal, via `App.showDialog` (its
//     content walked through the same callback-registration pass as the
//     main tree on every render, so the `Form`'s per-field callbacks and
//     the footer `Connect`/`Cancel` `Button`s dispatch exactly like they
//     would in the main tree). Settings and the Palette stay a second
//     full pane the gear button / Ctrl+K swap the body to instead -- the
//     same shape `examples/settings_app.ts` already uses for an inline
//     settings form: neither needs a modal's focus trap (each already
//     owns the whole screen while open), so the plain body-swap shape
//     already in use for every other pane here is deliberately left in
//     place rather than migrated too.
//  3. `CommandCenter`'s `onBack`/`onForward`/`onSearch` options and
//     `Palette`'s `onQueryChange`/`onSelect`/`onConfirm`/`onClose` route
//     every gesture through the node's own callbacks now, the same as
//     `Chart`'s `onPointClick` and `DiffView`'s `onScroll`/`onPaneFocus`;
//     none of the four needs its own top-level `UiEvent` branch below.
//  4. The ER diagram pans by dragging and zooms with the scroll wheel
//     (anchored at the cursor), as the Rust port does, through the raw
//     `Pointer`/`Wheel` events a `defineWidget` component receives; arrows
//     and +/- still work from the keyboard. The pan/zoom transform is
//     hand-rolled in the app (the missing helper is quadraui#3403).
//
// Time-driven behaviour runs off `App`'s `onTick` hook at
// `DB_TICK_INTERVAL` (100ms, the Rust port's `AI_TICK_INTERVAL`), stepping
// the same counters `db_client_app.rs`'s own `tick` does: a toast
// auto-dismisses after `TOAST_TICKS`, the export wizard's Progress bar
// climbs over `EXPORT_RUN_TICKS`, and a benchmark run spins a `Spinner`
// for `PERF_RUN_TICKS` before its bar lands.
//
// Run headless (default), `--tui`, or `--native`:
//
//     node examples/db_client_app.ts [--tui|--native]
//
// Interactive keys: Up/Down move the schema tree cursor, Right expands a
// table's columns, Left collapses, Enter opens the cursored table (loads
// its mock rows into the result table and its `SELECT` into the editor).
// Typing while the editor is focused edits its document; the
// toolbar's Run button (or Query > Run Query) re-runs the current table's query. `q`/Escape
// quits a live session.

const nodeFs = require("node:fs");
const appModule = require("@quadraui/node/app");
const { markdownToStyled } = require("@quadraui/node");
const {
  App,
  ShellApp,
  Button,
  Chart,
  Chat,
  ChatModel,
  Column,
  ComboBox,
  CommandCenter,
  Component,
  DiffView,
  DropdownField,
  CodeEditor,
  Document,
  Form,
  IconGrid,
  Menu,
  MenuBar,
  MenuItem,
  MenuSeparator,
  MultiSectionView,
  Palette,
  Progress,
  Row,
  Split,
  StatusBar,
  Terminal,
  Text,
  Table,
  TableBody,
  PasswordField,
  TextAreaField,
  TextInputField,
  ToggleField,
  ToolbarStrip,
  Tree,
  keyName,
} = appModule;

import type { ComponentLike, FormFieldSpec } from "@quadraui/node/app/nodes";
import type {
  WidgetConstraints,
  WidgetEvent,
  WidgetLayoutCtx,
  WidgetOptions,
  WidgetPaint,
  WidgetRect,
  WidgetSize,
  WidgetSpec,
} from "@quadraui/node/app/widget";
import type { Node, Renderable } from "@quadraui/node/app";
import type {
  Color,
  Column as ColumnDescriptor,
  DataRow,
  DiffHunk,
  DiffRow,
  Icon,
  IconGridItem,
  StatusBarSegment,
  StyledText,
  ToolbarButton as ToolbarButtonDescriptor,
  TreeRow,
  TreeStyle,
} from "@quadraui/node/wire";

/** `../js/app/index.ts`'s own `defineWidget` re-export, typed by hand -- same reason `examples/rating.ts` does this (`require`'s result is otherwise `any`, and TS rejects a type argument on an untyped call). */
const defineWidget: <P extends object, S = Record<string, unknown>>(
  spec: WidgetSpec<P, S>,
) => (options: WidgetOptions<P>) => ComponentLike = appModule.defineWidget;

// --- a hand-built leaf for a wire-typed primitive with no `nodes.ts`
// constructor (`Spinner`, used for the performance tab's running
// indicator). `payload` must already be in wire shape (snake_case field
// names); `id` is merged in last so an explicit `id` field in `payload`
// can't collide with the tree-resolved one. `contentSized: true` marks it
// `"Content"`-sized (its own natural height) as a `Column`/`Row` child,
// the same default `MenuBar`'s own `nodes.ts` constructor carries,
// instead of claiming an equal share of the stack. -------------------------

function rawLeaf(
  kind: string,
  id: string,
  payload: Record<string, unknown>,
  contentSized = false,
  fixedSize?: number,
): Node {
  const node: Node = {
    kind,
    id,
    callbacks: {},
    children: {},
    build: (nodeId: string) => ({ id: nodeId, [kind]: { ...payload, id: nodeId } }),
  };
  if (fixedSize !== undefined) return { ...node, layout: { size: { Fixed: fixedSize } } };
  return contentSized ? { ...node, layout: { size: "Content" } } : node;
}

// `App.showDialog` re-walks its stored `content` on every render but never
// re-invokes a plain builder function to get a fresh tree -- only a
// `Component`'s own `view()` gets called again each time. Wrapping a
// builder closure in this `Component` is what gives `_newConnectionLeaf`'s
// dialog the same freshness `_view()` already gives every other
// swapped-body pane in this file: the New Connection form rebuilt from
// `this.newConn`'s current fields, not a one-shot snapshot taken at
// `showDialog`'s own call.
type TabKind = "query" | "diff" | "er" | "perf" | "mq" | "term";
const ER_TAB_ID = "er";
const PERF_TAB_ID = "perf";
const TERM_TAB_ID = "term";

/** A tab's kind, derived from its id: a bare table name is a query tab. */
function tabKindOf(id: string): TabKind {
  if (id.startsWith("diff:")) return "diff";
  if (id.startsWith("mq:")) return "mq";
  if (id === ER_TAB_ID) return "er";
  if (id === PERF_TAB_ID) return "perf";
  if (id === TERM_TAB_ID) return "term";
  return "query";
}

function tabLabel(id: string): string {
  switch (tabKindOf(id)) {
    case "diff":
      return `Diff: ${id.slice("diff:".length)}`;
    case "er":
      return "ER Diagram";
    case "perf":
      return "Performance";
    case "mq":
      return "Multi-statement Query";
    case "term":
      return "Terminal";
    default:
      return id;
  }
}

class DialogView extends Component {
  private readonly render: () => Renderable;

  constructor(render: () => Renderable) {
    super();
    this.render = render;
  }

  view(): Renderable {
    return this.render();
  }
}

// --- design tokens, matching the Electron reference + the Rust port's own
// `ACCENT_COLOR`/`TOOLBAR_BG`/`DIVIDER_COLOR` (`db_client_app.rs`) ---------

// The Electron reference's `--color-accent` (`#0078d4`), the same `ACCENT_COLOR` the Rust port uses.
const ACCENT: Color = { r: 0, g: 120, b: 212, a: 255 };
const TOOLBAR_BG: Color = { r: 45, g: 45, b: 45, a: 255 };

/** `Style::toolbar_height`'s default, in portable pixels. */
const TOOLBAR_PX_HEIGHT = 35;
/** A toolbar pill's own height, centred in the strip, and the padding inside it, in portable pixels. */
const TOOLBAR_PX_BUTTON_HEIGHT = 28;
const TOOLBAR_PX_BUTTON_PADDING = 6;
/** The sidebar header row, the view-toggle pills inside it, and the inset of its label and the connection picker. */
const SIDEBAR_HEADER_PX_HEIGHT = 30;
const SIDEBAR_HEADER_BUTTON_PX_HEIGHT = 22;
const SIDEBAR_INSET_PX = 8;

/**
 * Requested native window size, in pixels: roomy enough for the sidebar,
 * editor and results grid side by side, passed to `runNative` as the
 * window's initial size.
 */
const DB_CLIENT_NATIVE_WIDTH = 1280;
const DB_CLIENT_NATIVE_HEIGHT = 800;

/** Ctrl+letter shortcuts the menus advertise, mapped to the menu item each one stands for. */
const CTRL_SHORTCUTS: Record<string, string> = {
  t: "menu:file:new-query",
  s: "menu:file:save",
  w: "menu:file:close-tab",
  b: "menu:view:toggle-sidebar",
};

/** The toolbar's actions as `[id, label]`, the overflow menu's items. */
const TOOLBAR_ACTIONS: Array<[string, string]> = [
  ["db:save", "Save"],
  ["db:run", "Run"],
  ["db:autorun", "Auto-run"],
  ["db:format", "Format"],
  ["db:new-conn", "New Conn"],
  ["db:export", "Export"],
];
const FG: Color = { r: 204, g: 204, b: 204, a: 255 };
const FG_MUTED: Color = { r: 157, g: 157, b: 157, a: 255 };

function plain(text: string): StyledText {
  return { spans: [{ text, fg: null, bg: null }] };
}

// --- mock schema/connections, trimmed from `db_client_app.rs`'s own fixtures ---

interface ConnectionDef {
  name: string;
  connType: string;
  schema: string;
  tables: string[];
  ssl: boolean;
}

const CONNECTIONS: ConnectionDef[] = [
  { name: "Local Postgres", connType: "Postgres", schema: "public", tables: ["users", "orders", "products"], ssl: false },
  { name: "Analytics (read-only)", connType: "Postgres", schema: "analytics", tables: ["events", "sessions"], ssl: true },
];

function columnsFor(table: string): [string, string][] {
  switch (table) {
    case "users":
      return [["id", "INTEGER PK"], ["name", "TEXT"], ["email", "TEXT"], ["created_at", "TIMESTAMP"]];
    case "orders":
      return [["id", "INTEGER PK"], ["user_id", "INTEGER FK"], ["total_cents", "INTEGER"], ["placed_at", "TIMESTAMP"]];
    case "products":
      return [["id", "INTEGER PK"], ["sku", "TEXT"], ["name", "TEXT"], ["price_cents", "INTEGER"]];
    case "events":
      return [["id", "INTEGER PK"], ["name", "TEXT"], ["user_id", "INTEGER"], ["occurred_at", "TIMESTAMP"]];
    case "sessions":
      return [["id", "INTEGER PK"], ["user_id", "INTEGER"], ["started_at", "TIMESTAMP"], ["duration_s", "INTEGER"]];
    default:
      return [];
  }
}

function rowsFor(table: string): string[][] {
  switch (table) {
    case "users":
      return [
        ["1", "Ada Lovelace", "ada@example.com", "2024-01-03"],
        ["2", "Grace Hopper", "grace@example.com", "2024-01-09"],
        ["3", "Alan Turing", "alan@example.com", "2024-02-14"],
      ];
    case "orders":
      return [
        ["101", "1", "4299", "2024-03-01"],
        ["102", "2", "1500", "2024-03-02"],
      ];
    case "products":
      return [
        ["1", "SKU-100", "Keyboard", "7999"],
        ["2", "SKU-200", "Mouse", "2999"],
      ];
    case "events":
      return [
        ["1", "page_view", "1", "09:00:01"],
        ["2", "click", "1", "09:00:04"],
      ];
    case "sessions":
      return [["1", "1", "08:59:50", "612"]];
    default:
      return [];
  }
}

// --- schema diff: a deterministic transform of `columnsFor(table)` itself
// (one type change, one dropped column, two added columns), matching
// `db_client_app.rs`'s own `schema_ddl_modified` shape -- since the right
// side is generated FROM the left by this same function, the diff rows
// below are computed directly from that transform instead of a generic
// line-diff algorithm, and are still a real, correct diff of real content. ---

function fmtCol([name, ty]: [string, string]): string {
  return `${name.padEnd(16)}${ty}`;
}

/** `db_client_app.rs`'s `schema_columns_modified`: type-change the first non-PK column, drop the last, add two. */
function schemaColumnsModified(table: string): [string, string][] {
  const cols = columnsFor(table);
  if (cols.length === 0) return [];
  const right = cols.map(([n, t]): [string, string] => [n, t]);
  const idx = right.findIndex(([, ty]) => !ty.includes("PK"));
  if (idx >= 0) {
    const [name, ty] = right[idx];
    right[idx] = [name, ty === "TEXT" ? "VARCHAR(255)" : ty === "TIMESTAMP" ? "TIMESTAMPTZ" : `${ty} NOT NULL`];
  }
  right.pop();
  right.push(["updated_at", "TIMESTAMPTZ"], ["metadata", "JSONB"]);
  return right;
}

function buildSchemaDiff(table: string): { left: string; right: string; hunks: DiffHunk[] } {
  const leftCols = columnsFor(table);
  if (leftCols.length === 0) return { left: "", right: "", hunks: [] };
  const rightCols = schemaColumnsModified(table);
  const rightByName = new Map(rightCols);
  const leftNames = new Set(leftCols.map(([n]) => n));
  const rows: DiffRow[] = leftCols.map(([name, ty]): DiffRow => {
    const rightTy = rightByName.get(name);
    if (rightTy === undefined) return { kind: "Removed", left: fmtCol([name, ty]), right: null };
    if (rightTy !== ty) return { kind: "Changed", left: fmtCol([name, ty]), right: fmtCol([name, rightTy]) };
    return { kind: "Same", left: fmtCol([name, ty]), right: fmtCol([name, rightTy]) };
  });
  for (const [name, ty] of rightCols) {
    if (!leftNames.has(name)) rows.push({ kind: "Added", left: null, right: fmtCol([name, ty]) });
  }
  const left = leftCols.map(fmtCol).join("\n");
  const right = rightCols.map(fmtCol).join("\n");
  return { left, right, hunks: [{ left_start: 1, right_start: 1, rows }] };
}

// --- performance tab: mock query-timing runs, `ChartKind::Bar` -- same
// shape as `db_client_app.rs`'s own `PerfRun`/`build_perf_chart`. ---------

interface PerfRun {
  id: number;
  ms: number;
}

/** `mock/performance.ts::initialRuns`, as `db_client_app.rs`'s `PERF_INITIAL_RUN_MS`. */
const PERF_INITIAL_RUN_MS = [42, 58, 39, 71, 64, 47, 83, 55];
const PERF_MAX_RUNS = 10;

/** `onTick` cadence, in seconds -- `db_client_app.rs`'s `AI_TICK_INTERVAL`. */
const DB_TICK_INTERVAL = 0.1;
/** Ticks the scripted assistant "thinks" before replying (~1s). */
const AI_THINKING_TICKS = 10;
const AI_GREETING =
  "Hi! I'm a scripted demo assistant \u2014 ask me about slow queries, indexes, or the schema " +
  "and I'll show a canned, SQL-flavored reply.";

/** A suggested query offered under a reply; clicking it loads `sql` into the editor. */
interface AiChip {
  label: string;
  sql: string;
}

/** A scripted reply (markdown) matched loosely against the user's message. */
function craftAiReply(userText: string): { reply: string; chips: AiChip[] } {
  const needle = userText.toLowerCase();
  if (["slow", "index", "perf", "speed"].some((k) => needle.includes(k))) {
    return {
      reply:
        "That query is probably doing a sequential scan. A few things to check:\n" +
        "- Is there an index on the column in your WHERE clause?\n" +
        "- Does EXPLAIN ANALYZE show a Seq Scan instead of an Index Scan?\n" +
        "- Are you filtering on a function result (e.g. lower(email)), which needs a matching expression index?\n" +
        "Try one of these next:",
      chips: [
        {
          label: "CREATE INDEX idx_orders_user_id",
          sql: "CREATE INDEX CONCURRENTLY idx_orders_user_id ON orders (user_id);",
        },
        {
          label: "EXPLAIN ANALYZE SELECT ...",
          sql: "EXPLAIN ANALYZE SELECT * FROM orders WHERE user_id = 1;",
        },
      ],
    };
  }
  if (needle.includes("join")) {
    return {
      reply:
        "For joining orders to users, the usual shape is:\n" +
        "- Join on orders.user_id = users.id\n" +
        "- Filter early, before the join, when you can\n" +
        "- Alias both tables (o, u) so the query reads cleanly\n" +
        "Here's a chip with the exact query:",
      chips: [
        {
          label: "SELECT u.name, o.total_cents ...",
          sql: "SELECT u.name, o.total_cents FROM orders o JOIN users u ON u.id = o.user_id;",
        },
      ],
    };
  }
  if (["schema", "table", "column"].some((k) => needle.includes(k))) {
    return {
      reply:
        "This connection has users, orders, and products in public. Want a closer look?\n" +
        "- Open the ER diagram tab to see how they relate\n" +
        "- Or use Compare schema... to diff two versions",
      chips: [
        {
          label: "SELECT * FROM information_schema.columns",
          sql: "SELECT * FROM information_schema.columns WHERE table_schema = 'public';",
        },
      ],
    };
  }
  return {
    reply:
      "I'm a scripted demo, so I only know a few canned topics \u2014 try asking about a slow query, a join, or the schema.",
    chips: [],
  };
}

/** Ticks a toast stays up before auto-dismissing (~2.4s) -- the Rust port's `TOAST_TICKS`. */
const TOAST_TICKS = 24;
/** Ticks the export wizard's Progress bar takes to reach 100% -- the Rust port's `EXPORT_RUN_TICKS`. */
const EXPORT_RUN_TICKS = 5;
/** Ticks a benchmark run spins before its result lands -- the Rust port's `PERF_RUN_TICKS`. */
const PERF_RUN_TICKS = 7;
/** The single toast id every `_pushToast` call shows (a newer toast replaces the open one). */
const TOAST_ID = "db:toast";
const COMPLETIONS_ID = "db:completions";
const COMPLETION_LIMIT = 8;
const COMPLETION_KEYWORDS = ["SELECT", "FROM", "WHERE", "ORDER", "LIMIT"];
/** Approximate top-left of the editor text area, in the host's own units (cells on a terminal). */
const COMPLETIONS_ORIGIN = { x: 30, y: 4 };

interface CompletionCandidate {
  label: string;
  detail: "keyword" | "table" | "column";
}

/** `mock_next_run_ms`: loosely orbits the trailing average, deterministic in the history length. */
function mockNextRunMs(history: PerfRun[]): number {
  const avg = history.length === 0 ? 55 : history.reduce((sum, r) => sum + r.ms, 0) / history.length;
  const jitter = (Math.sin(history.length * 1.37) + 1) * 0.5;
  return Math.max(1, Math.round(avg * (0.7 + jitter * 0.6)));
}

// --- terminal tab: canned psql-style responses, ported 1:1 from
// `db_client_app.rs`'s own `fake_terminal_response` (same rules, same
// canned text, checked in the same order -- itself a direct port of the
// Electron reference's `mock/terminal.ts::fakeResponseFor`). --------------

function fakeTerminalResponse(command: string): string[] {
  const trimmed = command.trim();
  const lower = trimmed.toLowerCase();
  if (trimmed === "") return [];
  if (lower === "help") {
    return [
      "You are using psql, the command-line interface to PostgreSQL.",
      "Type:  \\copyright for distribution terms",
      "       \\h for help with SQL commands",
      "       \\q to quit",
    ];
  }
  if (lower === "\\dt") {
    return [
      "          List of relations",
      " Schema |   Name   | Type  |  Owner",
      "--------+----------+-------+----------",
      " public | users    | table | postgres",
      " public | orders   | table | postgres",
      " public | products | table | postgres",
      "(3 rows)",
    ];
  }
  if (lower === "\\q" || lower === "exit") {
    return ["(this mock session stays open -- close the panel instead)"];
  }
  if (lower.startsWith("select")) {
    return [
      " id |     name      |      email        ",
      "----+---------------+--------------------",
      "  1 | Ada Lovelace  | ada@example.com",
      "  2 | Grace Hopper  | grace@example.com",
      "(2 rows)",
    ];
  }
  if (lower.startsWith("insert") || lower.startsWith("update") || lower.startsWith("delete")) {
    return [lower.startsWith("insert") ? "INSERT 0 1" : lower.startsWith("update") ? "UPDATE 1" : "DELETE 1"];
  }
  const firstWord = trimmed.split(/\s+/)[0] ?? "";
  const startsAlphaOrBackslash = /^[a-zA-Z\\]/.test(trimmed);
  if (!trimmed.endsWith(";") && startsAlphaOrBackslash) {
    return [`psql: error: ${firstWord}: command not found`];
  }
  return [`ERROR:  syntax error at or near "${firstWord}"`];
}

const TERMINAL_MAX_LINES = 200;

// --- multi-statement query tab: three independent result sets, matching
// `db_client_app.rs`'s own `MULTI_QUERY_SQL`/`MULTI_QUERY_RESULT_SETS`
// exactly (itself a direct port of the Electron reference's
// `mock/multi-query.ts`). --------------------------------------------------

interface MultiQueryResultSet {
  label: string;
  columns: string[];
  rows: string[][];
}

const MULTI_QUERY_SQL =
  "SELECT id, name, email FROM users LIMIT 3;\n" +
  "SELECT id, user_id, total_cents FROM orders LIMIT 2;\n" +
  "SELECT sku, name, price_cents FROM products;";

const MULTI_QUERY_RESULT_SETS: MultiQueryResultSet[] = [
  {
    label: "Result Set 1 — users",
    columns: ["id", "name", "email"],
    rows: [
      ["1", "Ada Lovelace", "ada@example.com"],
      ["2", "Grace Hopper", "grace@example.com"],
      ["3", "Alan Turing", "alan@example.com"],
    ],
  },
  {
    label: "Result Set 2 — orders",
    columns: ["id", "user_id", "total_cents"],
    rows: [
      ["101", "1", "4299"],
      ["102", "2", "1500"],
    ],
  },
  {
    label: "Result Set 3 — products",
    columns: ["sku", "name", "price_cents"],
    rows: [
      ["SKU-100", "Keyboard", "7999"],
      ["SKU-200", "Mouse", "2999"],
    ],
  },
];

// --- ER diagram: the Electron reference's `mock/er-diagram.ts` layout,
// the same hand-placed design-space tables/edges `db_client_app.rs`'s own
// `ER_TABLES`/`ER_EDGES` carry (users, orders, order_items, products) --
// a fixed layout on an abstract 0..ER_DESIGN_WIDTH x 0..ER_DESIGN_HEIGHT
// canvas that `erBaseScale` fits to whatever rect the widget paints into,
// so one layout reads sensibly as both a pixel canvas and a TUI cell grid.

interface ErColumn {
  name: string;
  type: string;
  pk: boolean;
  fk: boolean;
}

interface ErTable {
  name: string;
  x: number;
  y: number;
  width: number;
  columns: ErColumn[];
}

interface ErEdge {
  fromTable: string;
  fromCol: string;
  toTable: string;
  toCol: string;
}

const ER_HEADER_H = 28;
const ER_ROW_H = 22;
const ER_PADDING_BOTTOM = 8;
const ER_MARKER_GUTTER = 20;
const ER_PIXEL_BASE_SCALE_FLOOR = 0.7;
const ER_DESIGN_WIDTH = 940;
const ER_DESIGN_HEIGHT = 520;
const ER_DEFAULT_PAN = 4;
const ER_MIN_ZOOM = 0.4;
const ER_MAX_ZOOM = 2.5;
const ER_PAN_STEP = 2;
const ER_NAME_TYPE_GAP_CHARS = 2;
const ER_SIDE_PAD_CHARS = 1;
const ER_MARKER_GUTTER_CHARS = 3;
const ER_MAX_CARD_WIDTH = 400;

function erCol(name: string, type: string, flag: "pk" | "fk" | "" = ""): ErColumn {
  return { name, type, pk: flag === "pk", fk: flag === "fk" };
}

const ER_TABLES: ErTable[] = [
  {
    name: "users", x: 40, y: 40, width: 190,
    columns: [erCol("id", "INTEGER", "pk"), erCol("name", "TEXT"), erCol("email", "TEXT"), erCol("created_at", "TIMESTAMP")],
  },
  {
    name: "orders", x: 360, y: 40, width: 200,
    columns: [erCol("id", "INTEGER", "pk"), erCol("user_id", "INTEGER", "fk"), erCol("total_cents", "INTEGER"), erCol("placed_at", "TIMESTAMP")],
  },
  {
    name: "order_items", x: 360, y: 280, width: 210,
    columns: [erCol("id", "INTEGER", "pk"), erCol("order_id", "INTEGER", "fk"), erCol("product_id", "INTEGER", "fk"), erCol("quantity", "INTEGER")],
  },
  {
    name: "products", x: 700, y: 280, width: 190,
    columns: [erCol("id", "INTEGER", "pk"), erCol("sku", "TEXT"), erCol("name", "TEXT"), erCol("price_cents", "INTEGER")],
  },
];

const ER_EDGES: ErEdge[] = [
  { fromTable: "orders", fromCol: "user_id", toTable: "users", toCol: "id" },
  { fromTable: "order_items", fromCol: "order_id", toTable: "orders", toCol: "id" },
  { fromTable: "order_items", fromCol: "product_id", toTable: "products", toCol: "id" },
];

/** A card's design-space height, used only to decide which side an edge leaves from. */
function erTableDesignHeight(t: ErTable): number {
  return ER_HEADER_H + t.columns.length * ER_ROW_H + ER_PADDING_BOTTOM;
}

/** The narrowest already-scaled width that fits every column's name/type pair at `charW` (`er_min_card_width`). */
function erMinCardWidth(t: ErTable, charW: number): number {
  const maxName = Math.max(0, ...t.columns.map((c) => [...c.name].length));
  const maxType = Math.max(0, ...t.columns.map((c) => [...c.type].length));
  const needed = ER_SIDE_PAD_CHARS * 2 + ER_MARKER_GUTTER_CHARS + maxName + ER_NAME_TYPE_GAP_CHARS + maxType;
  return Math.min(needed * charW, ER_MAX_CARD_WIDTH);
}

function erCardWidth(t: ErTable, scale: number, charW: number): number {
  return Math.max(t.width * scale, erMinCardWidth(t, charW));
}

function erCardHeight(t: ErTable, scale: number, cellGrid: boolean): number {
  const headerH = cellGrid ? 1 : ER_HEADER_H * scale;
  const rowH = cellGrid ? 1 : ER_ROW_H * scale;
  const padTop = Math.max(4 * scale, cellGrid ? 1 : 0);
  const bottom = cellGrid ? 1 : ER_PADDING_BOTTOM * scale;
  return headerH + padTop + t.columns.length * rowH + bottom;
}

function erColumnRowCenter(t: ErTable, colName: string, scale: number, cellGrid: boolean): number {
  const idx = Math.max(0, t.columns.findIndex((c) => c.name === colName));
  const headerH = cellGrid ? 1 : ER_HEADER_H * scale;
  const rowH = cellGrid ? 1 : ER_ROW_H * scale;
  const padTop = Math.max(4 * scale, cellGrid ? 1 : 0);
  return headerH + padTop + idx * rowH + rowH / 2;
}

// --- helpers `db_client_app.rs` carries for the TUI Canvas painter's
// whole-cell fast path: a rect whose four edges land on cell boundaries
// and sit fully inside the clip paints as real cell backgrounds/borders;
// anything fractional falls back to braille dithering. ----------------------

interface Rect4 { x: number; y: number; width: number; height: number }

function snapRectToWholeCells(r: Rect4): Rect4 {
  const x0 = Math.round(r.x);
  const y0 = Math.round(r.y);
  const x1 = Math.round(r.x + r.width);
  const y1 = Math.round(r.y + r.height);
  return { x: x0, y: y0, width: Math.max(0, x1 - x0), height: Math.max(0, y1 - y0) };
}

function clipToCanvas(r: Rect4, w: number, h: number): Rect4 | null {
  const x0 = Math.max(r.x, 0);
  const y0 = Math.max(r.y, 0);
  const x1 = Math.min(r.x + r.width, w);
  const y1 = Math.min(r.y + r.height, h);
  if (x1 <= x0 || y1 <= y0) return null;
  return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
}

function truncateToWidth(text: string, width: number, charW: number): string {
  if (charW <= 0) return text;
  const maxChars = Math.max(0, Math.floor(width / charW));
  const chars = [...text];
  if (chars.length <= maxChars) return text;
  if (maxChars === 0) return "";
  if (maxChars === 1) return chars[0];
  return chars.slice(0, maxChars - 1).join("") + "…";
}

// --- Settings, field-for-field the same as `db_client_app.rs`'s own `AppSettings` ---

const ROW_LIMIT_OPTIONS = [50, 100, 250, 500, 1000];

interface AppSettings {
  rowLimit: number;
  autoComplete: boolean;
  wordWrap: boolean;
  lineNumbers: boolean;
  connStringTemplate: string;
}

/** `db_client_app.rs`'s `app_theme()`: the reference's chrome colours, pinned so no widget falls back to a default hue. */
const APP_THEME = {
  background: "#090909",
  surface_bg: "#191919",
  input_bg: "#090909",
  border_fg: "#3a3a3a",
  accent_fg: "#0078d4",
  accent_bg: "#0078d4",
  // One shared chrome shade (the reference's `--color-chrome-bg`): the tab
  // bar / activity bar paint `tab_bar_bg`, which would otherwise fall back
  // to the default blue-grey. `separator` also strokes the command-center
  // search box, so it gets the same neutral seam tone as every divider.
  tab_bar_bg: "#191919",
  separator: "#3a3a3a",
};

const COMMAND_CENTER_PX_HEIGHT = 34;

const CONNECTION_TYPE_LABELS = ["SQLite", "Postgres", "MySQL"];

interface NewConnDraft {
  name: string;
  typeIdx: number;
  host: string;
  port: number;
  user: string;
  password: string;
  ssl: boolean;
}

function defaultNewConn(): NewConnDraft {
  return { name: "", typeIdx: 1, host: "localhost", port: 5432, user: "", password: "", ssl: false };
}

function defaultSettings(): AppSettings {
  return {
    rowLimit: ROW_LIMIT_OPTIONS[1],
    autoComplete: true,
    wordWrap: false,
    lineNumbers: true,
    connStringTemplate: "postgres://{user}:{password}@{host}:{port}/{database}",
  };
}

// --- schema tree ----------------------------------------------------------

type TreePath = number[];

const TABLE_ICON: Icon = { codicon: "table", fallback: "TBL" };
const CONNECTION_ICON: Icon = { codicon: "database", fallback: "DB" };

const SCHEMA_ICON: Icon = { codicon: "folder", fallback: "DIR" };

/** What a sidebar row stands for: a connection (`table` null, path length 1), its schema (length 2) or a table. */
interface RowTarget {
  conn: number;
  table: string | null;
}

/**
 * connection -> schema -> tables for every connection. Rows are expanded
 * unless their path is in `collapsed`; the active table carries a trailing
 * `*`. `targets` is index-aligned with the rows.
 */
function connectionRows(
  conns: ConnectionDef[],
  collapsed: Set<string>,
  activeTable: string | null,
): [TreeRow[], RowTarget[]] {
  const rows: TreeRow[] = [];
  const targets: RowTarget[] = [];
  conns.forEach((conn, ci) => {
    const connOpen = !collapsed.has(String(ci));
    rows.push({ path: [ci], indent: 0, icon: CONNECTION_ICON, text: plain(conn.name), badge: null, is_expanded: connOpen, decoration: "Header" });
    targets.push({ conn: ci, table: null });
    if (!connOpen) return;
    const schemaOpen = !collapsed.has(`${ci},0`);
    rows.push({ path: [ci, 0], indent: 1, icon: SCHEMA_ICON, text: plain(conn.schema), badge: null, is_expanded: schemaOpen });
    targets.push({ conn: ci, table: null });
    if (!schemaOpen) return;
    conn.tables.forEach((table, ti) => {
      rows.push({
        path: [ci, 0, ti],
        indent: 2,
        icon: TABLE_ICON,
        text: plain(table === activeTable ? `${table} *` : table),
        badge: null,
        is_expanded: null,
      });
      targets.push({ conn: ci, table });
    });
  });
  return [rows, targets];
}

function pathsEqual(a: TreePath, b: TreePath): boolean {
  return a.length === b.length && a.every((v, i) => v === b[i]);
}

const TREE_STYLE: TreeStyle = {
  indent: 2,
  show_chevrons: true,
  chevron_expanded: "▾",
  chevron_collapsed: "▸",
};

// --- toolbar / status bar --------------------------------------------------
//
// `js/app/nodes.ts`'s own `Toolbar()` returns a raw, non-interactive
// `ToolbarDescriptor` -- its own doc says plainly "the bindings don't yet
// route toolbar button clicks to an event" (`Button`'s `onClick` is the
// sanctioned way to get a real click). A `Row` of real `Button` nodes is
// the toolbar here for that reason, not a stand-in for one.

function statusSegment(text: string, opts: { accent?: boolean; muted?: boolean } = {}): StatusBarSegment {
  const fg = opts.accent ? ACCENT : opts.muted ? FG_MUTED : FG;
  return { text, fg, bg: TOOLBAR_BG, bold: opts.accent ?? false };
}

// --- ER diagram canvas: a `defineWidget` script widget (real precedent:
// `examples/rating.ts`), not a plain `canvas` leaf -- a script widget's
// own `WidgetEvent` carries region clicks, raw pointer drags, wheel turns
// and key presses: drag pans, the wheel zooms at the cursor, and arrows
// and +/- do the same from the keyboard. The app owns the
// pan/zoom transform and every coordinate goes through `erToLocal`, same
// model as `db_client_app.rs`'s own `er_to_local`. ---------------------------

interface ErDiagramProps {
  panX: number;
  panY: number;
  zoom: number;
  onPan?: (dx: number, dy: number) => void;
  onZoom?: (factor: number) => void;
  /** Wheel zoom anchored at a widget-local point; `wheelDy` is the wheel's own delta (positive = up). */
  onZoomAt?: (wheelDy: number, x: number, y: number) => void;
}

/** The pointer position of the drag in progress, in widget-local coordinates. */
type ErDragState = { last: { x: number; y: number } | null };

/** The base scale the widget last painted at, so an anchored wheel zoom can fix the point under the cursor. */
let erLastBaseScale = 1;

const ER_BG: Color = { r: 30, g: 30, b: 30, a: 255 };
const ER_FK_COLOR: Color = { r: 158, g: 106, b: 3, a: 255 };
const ER_PK_COLOR: Color = { r: 77, g: 170, b: 252, a: 255 };

function erBaseScale(rect: { width: number; height: number }, charW: number): number {
  if (rect.width <= 0 || rect.height <= 0) return 1;
  const pixelFloor = charW > 2 ? ER_PIXEL_BASE_SCALE_FLOOR : 0;
  return Math.max(Math.min(rect.width / ER_DESIGN_WIDTH, rect.height / ER_DESIGN_HEIGHT), pixelFloor, 0.1);
}

const erDiagramSpec: WidgetSpec<ErDiagramProps, ErDragState> = {
  initialState: () => ({ last: null }),
  measure(_ctx: WidgetLayoutCtx, _props: ErDiagramProps, constraints: WidgetConstraints): WidgetSize {
    return { width: constraints.maxWidth ?? 80, height: constraints.maxHeight ?? 24 };
  },

  paint(ctx: WidgetLayoutCtx, props: ErDiagramProps, rect: WidgetRect): WidgetPaint {
    const charW = ctx.charWidth;
    const cellGrid = ctx.lineHeight <= 1.5;
    erLastBaseScale = erBaseScale(rect, charW);
    const scale = Math.max(erLastBaseScale * props.zoom, 0.01);
    const toLocal = (x: number, y: number) => ({ x: x * scale + props.panX, y: y * scale + props.panY });
    const W = rect.width;
    const H = rect.height;
    const op = (o: unknown) => o as WidgetPaint["ops"][number];
    const ops: WidgetPaint["ops"] = [];
    const byName = new Map(ER_TABLES.map((t) => [t.name, t]));

    // Full-bounds fill first: on TUI an unfilled shape cell would show the
    // frame-clear colour around braille-degraded lines (a visible seam).
    ops.push(op({ Rect: { rect: snapRectToWholeCells({ x: 0, y: 0, width: W, height: H }), color: ER_BG } }));

    for (const edge of ER_EDGES) {
      const from = byName.get(edge.fromTable);
      const to = byName.get(edge.toTable);
      if (!from || !to) continue;
      const fo = toLocal(from.x, from.y);
      const to_ = toLocal(to.x, to.y);
      const fw = erCardWidth(from, scale, charW);
      const tw = erCardWidth(to, scale, charW);
      const fh = erCardHeight(from, scale, cellGrid);
      const th = erCardHeight(to, scale, cellGrid);
      const dx = to.x + to.width / 2 - (from.x + from.width / 2);
      const dy = to.y + erTableDesignHeight(to) / 2 - (from.y + erTableDesignHeight(from) / 2);
      let a: { x: number; y: number };
      let b: { x: number; y: number };
      if (Math.abs(dx) >= Math.abs(dy)) {
        const fy = fo.y + erColumnRowCenter(from, edge.fromCol, scale, cellGrid);
        const ty = to_.y + erColumnRowCenter(to, edge.toCol, scale, cellGrid);
        [a, b] = dx >= 0 ? [{ x: fo.x + fw, y: fy }, { x: to_.x, y: ty }] : [{ x: fo.x, y: fy }, { x: to_.x + tw, y: ty }];
      } else {
        const fx = fo.x + fw / 2;
        const tx = to_.x + tw / 2;
        [a, b] = dy >= 0 ? [{ x: fx, y: fo.y + fh }, { x: tx, y: to_.y }] : [{ x: fx, y: fo.y }, { x: tx, y: to_.y + th }];
      }
      const midX = (a.x + b.x) / 2;
      ops.push(op({
        Bezier: {
          from: a, control1: { x: midX, y: a.y }, control2: { x: midX, y: b.y }, to: b,
          color: { r: 90, g: 90, b: 90, a: 255 }, stroke_width: Math.max(1.5 * scale, 1),
        },
      }));
      const r = Math.max(3 * scale, 1);
      ops.push(op({ Ellipse: { center: a, radius_x: r, radius_y: r, color: ER_FK_COLOR } }));
      ops.push(op({ Ellipse: { center: b, radius_x: r, radius_y: r, color: ER_PK_COLOR } }));
    }

    for (const table of ER_TABLES) {
      const tl = toLocal(table.x, table.y);
      const card = { x: tl.x, y: tl.y, width: erCardWidth(table, scale, charW), height: erCardHeight(table, scale, cellGrid) };
      if (!clipToCanvas(card, W, H)) continue;
      const headerH = cellGrid ? Math.min(1, card.height) : Math.min(ER_HEADER_H * scale, card.height);
      const header = { x: card.x, y: card.y, width: card.width, height: headerH };
      const body = { x: card.x, y: card.y + headerH, width: card.width, height: Math.max(card.height - headerH, 0) };

      const cardVis = clipToCanvas(card, W, H);
      if (cardVis) {
        ops.push(op({ RoundedRect: { rect: snapRectToWholeCells(cardVis), radius: Math.max(6 * scale, 1), color: { r: 31, g: 31, b: 31, a: 255 } } }));
      }
      // The border wraps the body only: a box-drawing line through a solid
      // header reads as a seam in a character grid.
      const bodyVis = clipToCanvas(body, W, H);
      if (bodyVis) {
        ops.push(op({ StrokeRect: { rect: snapRectToWholeCells(bodyVis), color: { r: 60, g: 60, b: 60, a: 255 }, stroke_width: 1 } }));
      }
      const headerVis = clipToCanvas(header, W, H);
      if (headerVis) {
        ops.push(op({ Rect: { rect: snapRectToWholeCells(headerVis), color: { r: 0, g: 120, b: 212, a: 255 } } }));
      }
      ops.push(op({
        StyledTextRun: {
          rect: { x: header.x + 8 * scale, y: header.y, width: Math.max(header.width - 16 * scale, 1), height: header.height },
          text: table.name, color: { r: 255, g: 255, b: 255, a: 255 }, role: "Chrome", italic: false, size: null,
        },
      }));

      const rowH = cellGrid ? 1 : ER_ROW_H * scale;
      const gutterW = ER_MARKER_GUTTER * scale;
      const padTop = Math.max(4 * scale, cellGrid ? 1 : 0);
      table.columns.forEach((col, i) => {
        const rowY = body.y + padTop + i * rowH;
        if (i % 2 === 1) {
          ops.push(op({
            Rect: {
              rect: snapRectToWholeCells({ x: card.x + 1, y: rowY, width: Math.max(card.width - 2, 0), height: rowH }),
              color: { r: 255, g: 255, b: 255, a: 5 },
            },
          }));
        }
        const marker = col.pk ? "\u{1f511}" : col.fk ? "\u{21b3}" : "";
        const nameColor = col.pk ? ER_PK_COLOR : col.fk ? ER_FK_COLOR : { r: 204, g: 204, b: 204, a: 255 };
        if (marker) {
          ops.push(op({ TextRun: { rect: { x: card.x + 8 * scale, y: rowY, width: gutterW, height: rowH }, text: marker, color: nameColor } }));
        }
        const nameX = card.x + 8 * scale + gutterW;
        const nameW = Math.max(card.width * 0.6 - 8 * scale - gutterW, 1);
        ops.push(op({
          TextRun: { rect: { x: nameX, y: rowY, width: nameW, height: rowH }, text: truncateToWidth(col.name, nameW, charW), color: nameColor },
        }));
        const typeW = Math.max(card.width * 0.4 - 8 * scale, 1);
        ops.push(op({
          TextRun: {
            rect: { x: card.x + card.width * 0.6, y: rowY, width: typeW, height: rowH },
            text: truncateToWidth(col.type, typeW, charW), color: { r: 157, g: 157, b: 157, a: 255 },
          },
        }));
      });
    }
    return { ops };
  },

  onEvent(event: WidgetEvent, props: ErDiagramProps, state: ErDragState): boolean {
    if ("Pointer" in event) {
      const p = event.Pointer;
      if (p.phase === "Down") {
        if (p.button !== "Left") return false;
        state.last = { x: p.x, y: p.y };
        return true;
      }
      if (p.phase === "Move" && state.last !== null) {
        props.onPan?.(p.x - state.last.x, p.y - state.last.y);
        state.last = { x: p.x, y: p.y };
        return true;
      }
      if (p.phase === "Up") state.last = null;
      return true;
    }
    if ("Wheel" in event) {
      props.onZoomAt?.(event.Wheel.dy, event.Wheel.x, event.Wheel.y);
      return true;
    }
    if ("Key" in event) {
      const name = keyName({ KeyPressed: { key: event.Key } });
      if (name === "Up") return (props.onPan?.(0, ER_PAN_STEP), true);
      if (name === "Down") return (props.onPan?.(0, -ER_PAN_STEP), true);
      if (name === "Left") return (props.onPan?.(ER_PAN_STEP, 0), true);
      if (name === "Right") return (props.onPan?.(-ER_PAN_STEP, 0), true);
      if (name === "+" || name === "=") return (props.onZoom?.(1.15), true);
      if (name === "-") return (props.onZoom?.(1 / 1.15), true);
    }
    return false;
  },
};

const ErDiagram = defineWidget<ErDiagramProps, ErDragState>(erDiagramSpec);

// --- the app ----------------------------------------------------------------

const OUTPUT_MAX_LINES = 200;
const PANEL_CONNECTIONS = "panel:connections";
const PANEL_AI = "panel:ai";
const PANEL_SEARCH = "panel:search";
const PANEL_HISTORY = "panel:history";
const PANEL_EXTENSIONS = "panel:extensions";
const SETTINGS_ITEM = "panel:settings";
const BOTTOM_OUTPUT_TAB = "bottom:output";
const BOTTOM_TERMINAL_TAB = "bottom:terminal";

/**
 * Chrome recipe: title bar (menu bar + command center), activity bar,
 * sidebar, tabbed Output/Terminal panel and status bar. The title bar holds
 * the command center alone on macOS (the OS draws the menu bar), the menu bar
 * row plus the command center on other pixel hosts, and two cell rows on a
 * terminal.
 */
function shellConfig(pixelHost: boolean) {
  const titleBarLh = !pixelHost ? 2 : process.platform === "darwin" ? 1.5 : 2.5;
  return {
  has_title_bar: true,
  title_bar_height_lh: titleBarLh,
  has_status_bar: true,
  title: "quadraui SQL",
  panels: [
    { id: PANEL_CONNECTIONS, icon: { codicon: "database", fallback: "D" }, tooltip: "Database Explorer", title: "EXPLORER" },
    { id: PANEL_AI, icon: { codicon: "sparkle", fallback: "A" }, tooltip: "AI Assistant", title: "AI ASSISTANT" },
    { id: PANEL_SEARCH, icon: { codicon: "search", fallback: "F" }, tooltip: "Search", title: "SEARCH" },
    { id: PANEL_HISTORY, icon: { codicon: "history", fallback: "H" }, tooltip: "Query History", title: "QUERY HISTORY" },
    { id: PANEL_EXTENSIONS, icon: { codicon: "extensions", fallback: "E" }, tooltip: "Extensions", title: "EXTENSIONS" },
  ],
  bottom_items: [{ id: SETTINGS_ITEM, icon: { codicon: "settings-gear", fallback: "S" }, tooltip: "Settings", title: "SETTINGS" }],
  bottom_panel: {
    tabs: [
      { id: BOTTOM_OUTPUT_TAB, label: "OUTPUT" },
      { id: BOTTOM_TERMINAL_TAB, label: "TERMINAL" },
    ],
    active_tab_id: BOTTOM_OUTPUT_TAB,
    height_fraction: 0.3,
  },
  };
}

class DbClientApp {
  connections: ConnectionDef[] = [...CONNECTIONS];
  connectionIdx = 0;
  comboText = CONNECTIONS[0].name;
  comboOpen = false;
  comboHighlighted: number | null = null;
  collapsedPaths = new Set<string>();
  treeCursor: TreePath = [0, 0, 0];
  selectedTable: string | null = null;
  sidebarViewMode: "Tree" | "Grid" = "Tree";

  doc = new Document("SELECT * FROM users;", "vscode", "sql");
  /** The candidates behind the open completions popup, indexed like its rows. */
  completionItems: CompletionCandidate[] = [];
  /** True while an accepted completion edits the document, so its own edits don't reopen the popup. */
  private acceptingCompletion = false;
  /** Whether each multi-statement section is collapsed. */
  multiCollapsed: boolean[] = MULTI_QUERY_RESULT_SETS.map(() => false);

  queryColumns: ColumnDescriptor[] = [];
  queryRows: DataRow[] = [];
  resultsSelected = 0;
  columnOverrides: (number | null)[] = [];

  autoRun = false;
  /** True once `runNative` has been asked for: sizes the command center / menu bar for a pixel host. */
  pixelHost = false;

  newConnOpen = false;
  newConn = defaultNewConn();

  settingsOpen = false;
  settings: AppSettings = defaultSettings();
  settingsDraft: AppSettings = defaultSettings();

  paletteOpen = false;
  paletteQuery = "";
  paletteSelectedIdx = 0;

  diffScrollOffset = 0;
  diffFocusedPane: "Left" | "Right" = "Left";
  perfRuns: PerfRun[] = PERF_INITIAL_RUN_MS.map((ms, i) => ({ id: i + 1, ms }));
  perfRunSeq = PERF_INITIAL_RUN_MS.length;
  /** Ticks left before the pending benchmark run lands; non-zero while it spins. */
  perfPendingTicks = 0;
  /** The assistant's transcript and input; the `Chat` stores its own write-back events on it. */
  aiChat = new ChatModel({
    status: { spans: [{ text: "AI Assistant" }] },
    submit_on_enter: true,
    hint: { spans: [{ text: "Enter to send \u00b7 Shift+Enter for a newline" }] },
  });
  /** Suggested queries under the latest reply. */
  aiChips: AiChip[] = [];
  /** Ticks left until the pending scripted reply lands; 0 when idle. */
  aiThinkingTicks = 0;
  aiPendingText = "";
  /** The benchmark `Spinner`'s `frame_idx`, advanced once per tick while a run is pending. */
  perfSpinnerFrame = 0;
  erPanX = ER_DEFAULT_PAN;
  erPanY = ER_DEFAULT_PAN;
  erZoom = 1;

  // GAP: no `Workspace` wire kind in the bindings (open/activate/close events,
  // Ctrl-Tab document cycling), so the app keeps the open-tab list, the active
  // index and the close-neighbour logic itself. Each entry is a tab id; its
  // kind comes from the id prefix (see `tabKindOf`).
  openTabs: string[] = [];
  activeTabIdx = 0;
  private _multiQuerySeq = 0;

  get activeTabKind(): TabKind {
    const id = this.openTabs[this.activeTabIdx];
    return id === undefined ? "query" : tabKindOf(id);
  }
  get schemaDiffOpen(): boolean {
    return this.activeTabKind === "diff";
  }
  get performanceOpen(): boolean {
    return this.activeTabKind === "perf";
  }
  get erDiagramOpen(): boolean {
    return this.activeTabKind === "er";
  }
  get terminalOpen(): boolean {
    return this.activeTabKind === "term";
  }
  get multiQueryOpen(): boolean {
    return this.activeTabKind === "mq";
  }

  terminalLines: { text: string; isCommand: boolean }[] = [];
  terminalInput = "";

  exportWizardOpen = false;
  exportStep: "Format" | "Destination" | "Progress" = "Format";
  exportFormatIdx = 0;
  exportIncludeHeaders = true;
  exportOverwrite = false;
  exportDestination = "~/Downloads";
  exportProgressPct = 0;
  /** Ticks left before the export's Progress bar reaches 100%. */
  exportPendingTicks = 0;
  /** Ticks left before the open toast auto-dismisses; 0 when none is showing. */
  toastTicksLeft = 0;

  /** Last status line; every change is also appended to the Output tab. */
  private _message = "";
  outputLog: string[] = [];
  get message(): string {
    return this._message;
  }
  set message(value: string) {
    this._message = value;
    if (value !== "") {
      this.outputLog.push(value);
      if (this.outputLog.length > OUTPUT_MAX_LINES) this.outputLog.splice(0, this.outputLog.length - OUTPUT_MAX_LINES);
    }
  }
  /** Sidebar panel the activity bar has selected. */
  activePanel: string = PANEL_CONNECTIONS;
  /** Bottom-panel tab the tab strip has selected. */
  bottomTab: string = BOTTOM_OUTPUT_TAB;
  app: InstanceType<typeof App>;

  constructor(width = 100, height = 30, options: { pixelHost?: boolean } = {}) {
    this.pixelHost = options.pixelHost ?? false;
    this.aiChat.pushTurn("Assistant", AI_GREETING);
    this.app = new ShellApp(width, height, {
      view: () => this._view(),
      onEvent: (event: unknown) => this.onEvent(event),
      onTick: () => this._onTick(),
      tickInterval: DB_TICK_INTERVAL,
      shell: {
        config: shellConfig(this.pixelHost),
        titleBarView: () => Column([this._menuBarLeaf(), this._commandCenterLeaf()]),
        statusBarView: () => this._statusLeaf(),
        sidebarView: () => this._sidebarView(),
        bottomPanelView: () => this._bottomPanelView(),
        onShellEvent: (event: unknown) => this._onShellEvent(event),
        onBottomPanelEvent: (event: unknown) => this._onBottomPanelEvent(event),
      },
    });
    this.app.qui.setTheme(APP_THEME);
    this._openTable("users", false);
  }

  /**
   * Opt into guessing Nerd Font availability from the OS, like the Rust
   * port's `with_os_nerd_fonts_guess`: Linux/macOS terminals commonly carry
   * a patched font, Windows terminal fonts don't. Opt-in and off by default
   * so headless tests keep asserting on the plain fallback labels.
   */
  enableNerdFontsGuess(): this {
    this.app.qui.setNerdFonts(process.platform !== "win32");
    return this;
  }

  private get _connection(): ConnectionDef {
    return this.connections[this.connectionIdx];
  }

  // --- schema tree ----------------------------------------------------------

  private _rows(): [TreeRow[], RowTarget[]] {
    return connectionRows(this.connections, this.collapsedPaths, this.selectedTable);
  }

  private _selectConnection(name: string): void {
    this.comboText = name;
    this.comboOpen = false;
    const idx = this.connections.findIndex((c) => c.name === name);
    if (idx === -1) return;
    this.connectionIdx = idx;
    this.treeCursor = [idx, 0, 0];
    this._openTable(this._connection.tables[0] ?? null, false);
    this.message = `switched to ${name}`;
    this._pushToast(`Connected: ${name}`, "Success");
  }

  // Toast content/severity matches db_client_app.rs's own `push_toast`
  // call sites exactly -- only "Connected: {label}" (on a connection
  // switch) and "Settings saved" apply to features this port actually
  // has; Save Query and closing a tab do NOT get a toast on the Rust
  // side either (both just set `last_event`), so neither does here.
  //
  // Each toast auto-dismisses after `TOAST_TICKS` ticks (`_onTick`), the
  // Rust port's `ActiveToast::ticks_left`; a newer toast replaces the open
  // one (same fixed id) and restarts the countdown.
  private _pushToast(title: string, severity: "Info" | "Success" | "Warning" | "Error"): void {
    this.app.actions.showOverlay("toast", { id: TOAST_ID, title, severity }, null);
    this.toastTicksLeft = TOAST_TICKS;
  }

  /**
   * `App`'s `onTick`, every `DB_TICK_INTERVAL` -- steps the same counters
   * `db_client_app.rs`'s own `tick` does: the pending benchmark run (and
   * its spinner), the export's progress bar, and the open toast's
   * lifetime.
   */
  private _onTick(): void {
    if (this.perfPendingTicks > 0) {
      this.perfPendingTicks -= 1;
      this.perfSpinnerFrame += 1;
      if (this.perfPendingTicks === 0) this._finishPerfRun();
    }
    if (this.aiThinkingTicks > 0) {
      this.aiThinkingTicks -= 1;
      if (this.aiThinkingTicks === 0) this._finishAiReply();
    }
    if (this.exportPendingTicks > 0) {
      this.exportPendingTicks -= 1;
      const done = EXPORT_RUN_TICKS - this.exportPendingTicks;
      this.exportProgressPct = Math.floor((done * 100) / EXPORT_RUN_TICKS);
    }
    if (this.toastTicksLeft > 0) {
      this.toastTicksLeft -= 1;
      if (this.toastTicksLeft === 0) this.app.actions.dismissOverlay(TOAST_ID);
    }
  }

  /** Shows the AI panel in the sidebar, or goes back to the explorer. */
  private _toggleAiPanel(): void {
    this.activePanel = this.activePanel === PANEL_AI ? PANEL_CONNECTIONS : PANEL_AI;
    this.app.shell?.setSidebarVisible(true);
    this.app.shell?.showPanel(this.activePanel);
  }

  /** Shows the question and a spinner; the reply (rendered from markdown) lands after `AI_THINKING_TICKS`. */
  private _onAiSubmit(text: string): void {
    if (this.aiThinkingTicks > 0) return;
    this.aiChat.pushTurn("User", text);
    this.aiChat.clearInput();
    this.aiChat.fields.busy = true;
    this.aiPendingText = text;
    this.aiThinkingTicks = AI_THINKING_TICKS;
  }

  private _finishAiReply(): void {
    const { reply, chips } = craftAiReply(this.aiPendingText);
    this.aiChips = chips;
    this.aiChat.pushTurn("Assistant", markdownToStyled(reply));
    this.aiChat.fields.busy = false;
  }

  private _aiView(): Renderable {
    const chips = this.aiChips.map((chip, i) =>
      Button(chip.label, {
        id: `db:ai-chip:${i}`,
        size: "content",
        onClick: () => {
          this.doc.setText(chip.sql);
          this.message = `loaded: ${chip.label}`;
        },
      }),
    );
    return Column([Chat(this.aiChat, { id: "db:ai-chat", onSubmit: (t: string) => this._onAiSubmit(t) }), ...chips]);
  }

  private _toggleExpand(path: TreePath): void {
    if (path.length >= 3) return;
    const key = path.join(",");
    if (this.collapsedPaths.has(key)) this.collapsedPaths.delete(key);
    else this.collapsedPaths.add(key);
  }

  private _openTableAtPath(path: TreePath): void {
    if (path.length < 3) {
      this._toggleExpand(path);
      return;
    }
    const conn = this.connections[path[0]];
    const table = conn?.tables[path[2]];
    if (table === undefined) return;
    if (path[0] !== this.connectionIdx) {
      this.connectionIdx = path[0];
      this.comboText = conn.name;
    }
    this._openTable(table, true);
  }

  private _openTable(table: string | null, moveCursor: boolean): void {
    this.selectedTable = table;
    if (table === null) {
      this.queryColumns = [];
      this.queryRows = [];
      return;
    }
    // A table opened via the tree/context-menu/palette reuses its existing
    // tab if one's already open, same as every editor's "reveal if open,
    // else open a new tab" convention.
    const existing = this.openTabs.indexOf(table);
    if (existing === -1) {
      this.openTabs.push(table);
      this.activeTabIdx = this.openTabs.length - 1;
    } else {
      this.activeTabIdx = existing;
    }
    this.queryColumns = columnsFor(table).map(([name]) => ({ title: name.toUpperCase(), width: { Flex: 1.0 } }));
    this.queryRows = rowsFor(table).map((cells) => ({ cells: cells.map(plain) }));
    this.resultsSelected = 0;
    this.columnOverrides = this.queryColumns.map(() => null);
    const sql = `SELECT * FROM ${table} LIMIT ${this.settings.rowLimit};`;
    this.doc.setText(sql);
    if (moveCursor) {
      const i = this._connection.tables.indexOf(table);
      if (i !== -1) this.treeCursor = [this.connectionIdx, 0, i];
    }
    this.message = `opened ${table}`;
  }

  // --- tab bar: one closable, reorderable tab per opened table (real
  // `TabBar`/`TabBarEvent`, hand-built via `rawLeaf` -- wire-typed, no
  // `nodes.ts` constructor). -----------------------------------------------

  private _openWorkspaceTab(id: string): void {
    const existing = this.openTabs.indexOf(id);
    if (existing === -1) {
      this.openTabs.push(id);
      this.activeTabIdx = this.openTabs.length - 1;
    } else {
      this.activeTabIdx = existing;
    }
  }

  /** Lands on the tab at `index`; only a query tab reloads a table. */
  private _landOn(index: number): void {
    this.activeTabIdx = index;
    const id = this.openTabs[index];
    if (id !== undefined && tabKindOf(id) === "query") this._openTable(id, false);
  }

  private _activateTab(index: number): void {
    if (this.openTabs[index] !== undefined) this._landOn(index);
  }

  private _closeTab(index: number): void {
    if (index < 0 || index >= this.openTabs.length) return;
    const wasActive = this.openTabs[this.activeTabIdx];
    this.openTabs.splice(index, 1);
    if (this.openTabs.length === 0) {
      this.activeTabIdx = 0;
      this._openTable(null, false);
      return;
    }
    const stillOpenIdx = this.openTabs.indexOf(wasActive);
    if (stillOpenIdx !== -1) {
      this.activeTabIdx = stillOpenIdx;
    } else {
      // The active tab was the one just closed -- land on its left
      // neighbour, or the new first tab if it was the first.
      this._landOn(Math.max(0, index - 1));
    }
  }

  private _reorderTab(fromIndex: number, toIndex: number): void {
    if (fromIndex < 0 || fromIndex >= this.openTabs.length) return;
    const activeId = this.openTabs[this.activeTabIdx];
    const [moved] = this.openTabs.splice(fromIndex, 1);
    this.openTabs.splice(Math.max(0, Math.min(this.openTabs.length, toIndex)), 0, moved);
    this.activeTabIdx = this.openTabs.indexOf(activeId);
  }

  private _tabBarLeaf(): Renderable {
    return rawLeaf(
      "tab_bar",
      "db:tabs",
      {
        tabs: this.openTabs.map((id, i) => ({
          label: tabLabel(id),
          is_active: i === this.activeTabIdx,
          is_closable: true,
        })),
        // The active tab's accent indicator (TUI underline, pixel top bar).
        active_accent: ACCENT,
      },
      true,
    );
  }

  private _runQuery(): void {
    if (this.selectedTable === null) return;
    this.message = `ran query against ${this.selectedTable} (${this.queryRows.length} rows)`;
  }

  // --- SQL editor: a `Document` behind a `CodeEditor`, which owns the buffer,
  // the cursor, the selection and the undo history. ----------------------

  private _afterEdit(): void {
    if (this.autoRun) this._runQuery();
    if (!this.acceptingCompletion) this._refreshCompletions();
  }

  // --- completions popup: the untyped "completions" overlay, driven from the
  // editor's change callback. `db_client_app.rs`'s `completion_candidates`,
  // `refresh_completions` and `accept_completion`.

  /** The identifier characters ending at the cursor. */
  private _currentWord(): string {
    const before = this.doc.getText().slice(0, this.doc.getCursorOffset());
    const m = /[A-Za-z0-9_]+$/.exec(before);
    return m === null ? "" : m[0];
  }

  /** Up to `COMPLETION_LIMIT` identifiers that extend the current word, each with its kind. */
  private _completionCandidates(): CompletionCandidate[] {
    const word = this._currentWord();
    if (word === "") return [];
    const needle = word.toLowerCase();
    const all: CompletionCandidate[] = COMPLETION_KEYWORDS.map((label) => ({ label, detail: "keyword" }));
    for (const conn of CONNECTIONS) {
      for (const table of conn.tables) {
        all.push({ label: table, detail: "table" });
        for (const [col] of columnsFor(table)) all.push({ label: col, detail: "column" });
      }
    }
    // A column shared by several tables is offered once.
    const seen = new Set<string>();
    return all
      .filter((c) => !seen.has(c.label) && seen.add(c.label))
      .filter((c) => c.label.toLowerCase().startsWith(needle) && c.label.toLowerCase() !== needle)
      .slice(0, COMPLETION_LIMIT);
  }

  private _refreshCompletions(): void {
    this.completionItems = this.app._focusedId === "db:editor" ? this._completionCandidates() : [];
    if (this.completionItems.length === 0) {
      // GAP: `dismissOverlay` closes a completions popup only by the kind
      // sentinel; its documented "descriptor id" form is a no-op here.
      this.app.actions.dismissOverlay("completions");
      return;
    }
    const head = this.doc.getSelection().head;
    // GAP: the app cannot read the editor's painted rect or a caret rect, and
    // `charWidth`/`lineHeight` are not callable from an event handler, so the
    // popup sits at a fixed offset from the window origin plus the caret's
    // line/column in assumed cell metrics rather than beside the real caret.
    const [cw, lh] = this.pixelHost ? [8, 16] : [1, 1];
    const anchor = {
      x: COMPLETIONS_ORIGIN.x * cw + head.col * cw,
      y: COMPLETIONS_ORIGIN.y * lh + (head.line + 1) * lh,
    };
    // GAP: no typed `Completions`/`CompletionItem` descriptor in the bindings,
    // so the overlay descriptor is an untyped object.
    this.app.actions.showOverlay(
      "completions",
      {
        id: COMPLETIONS_ID,
        selected_idx: 0,
        items: this.completionItems.map((c) => ({
          label: { spans: [{ text: c.label, fg: null, bg: null }] },
          detail: { spans: [{ text: c.detail, fg: null, bg: null }] },
        })),
      },
      anchor,
    );
  }

  /** Replaces the typed prefix with candidate `idx` and a trailing space. */
  private _acceptCompletion(idx: number): void {
    const item = this.completionItems[idx];
    this.completionItems = [];
    if (item === undefined) return;
    // GAP: `Document` has no replace-range, so the prefix is deleted with one
    // synthesized Backspace per character before the replacement is pasted.
    this.acceptingCompletion = true;
    try {
      const backspace = { KeyPressed: { key: { Named: "Backspace" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } };
      for (let n = this._currentWord().length; n > 0; n--) this.doc.handleKey(backspace);
      this.doc.paste(item.label + " ");
    } finally {
      this.acceptingCompletion = false;
    }
    this.message = `inserted ${item.label}`;
    this._afterEdit();
  }

  /** `db_client_app.rs`'s `format_sql`: upper-case SQL keywords, collapse whitespace runs. */
  /** Loads a dropped `.sql` file's text into the editor; the first `.sql` path wins. */
  private _loadSqlFile(filePath: string): void {
    try {
      const contents: string = nodeFs.readFileSync(filePath, "utf8");
      this.doc.setText(contents.replace(/\r\n/g, "\n").replace(/\n$/, ""));
      this.message = `loaded ${filePath}`;
    } catch (err) {
      this.message = `failed to load ${filePath}: ${(err as Error).message}`;
    }
  }

  private _formatSql(): void {
    const KEYWORDS = new Set([
      "select", "from", "where", "order", "by", "limit", "insert", "into", "values", "update", "set",
      "delete", "join", "on", "group", "having", "and", "or", "not", "null", "as",
    ]);
    const text: string = this.doc.getText();
    this.doc.setText(
      text
        .split("\n")
        .map((line) =>
          line
            .split(/\s+/)
            .filter((w) => w.length > 0)
            .map((word) => {
              const lower = word.toLowerCase();
              const bare = lower.replace(/;+$/, "");
              return KEYWORDS.has(bare) ? bare.toUpperCase() + lower.slice(bare.length) : word;
            })
            .join(" "),
        )
        .join("\n"),
    );
    this.message = "formatted SQL";
  }

  // --- new connection pane: the Rust port's dialog, a real floating modal
  // here too (`App.showDialog`), rather than a body swap. -------------------

  private _openNewConnection(): void {
    this._closeAllPanes();
    this.newConn = defaultNewConn();
    this.newConnOpen = true;
    this.app.showDialog(new DialogView(() => this._newConnectionLeaf()), { title: "New connection" });
  }

  private _cancelNewConnection(): void {
    this.newConnOpen = false;
    this.app.closeDialog();
  }

  private _connectNewConnection(): void {
    const d = this.newConn;
    if (d.name.trim() === "") {
      this._pushToast("Connection needs a name", "Error");
      return;
    }
    const type = CONNECTION_TYPE_LABELS[d.typeIdx] ?? "Postgres";
    const user = d.user.trim();
    const label =
      `${d.name.trim()} (${type} ${user === "" ? "" : `${user}@`}${d.host.trim()}:${Math.round(d.port)}` +
      `${d.ssl ? ", SSL" : ""}${d.password === "" ? "" : ", auth"})`;
    this.newConnOpen = false;
    this.app.closeDialog();
    this.connections = [...this.connections, { name: label, connType: type, schema: "public", tables: [], ssl: d.ssl }];
    this._selectConnection(label);
  }

  private _newConnectionLeaf(): Renderable {
    const d = this.newConn;
    const radio: FormFieldSpec = {
      id: "db:newconn:type",
      callbacks: {},
      build: (fieldId: string) => ({
        id: fieldId,
        label: plain("Type"),
        kind: {
          RadioGroup: {
            id: fieldId,
            options: CONNECTION_TYPE_LABELS.map((label) => ({ id: `conn-type:${label.toLowerCase()}`, label })),
            selected: d.typeIdx,
            inline: true,
          },
        },
      }),
    };
    const port: FormFieldSpec = {
      id: "db:newconn:port",
      callbacks: {},
      build: (fieldId: string) => ({
        id: fieldId,
        label: plain("Port"),
        kind: { NumberInput: { id: fieldId, value: d.port, min: 1, max: 65535, step: 1, precision: 0 } },
      }),
    };
    const form = Form(
      [
        TextInputField("Name", d.name, {
          id: "db:newconn:name",
          placeholder: "My database",
          onChange: (v: string) => (this.newConn.name = v),
        }),
        radio,
        TextInputField("Host", d.host, { id: "db:newconn:host", onChange: (v: string) => (this.newConn.host = v) }),
        port,
        TextInputField("User", d.user, { id: "db:newconn:user", onChange: (v: string) => (this.newConn.user = v) }),
        PasswordField("Password", d.password, { id: "db:newconn:password", onChange: (v: string) => (this.newConn.password = v) }),
        ToggleField("SSL", d.ssl, { id: "db:newconn:ssl", onChange: (v: boolean) => (this.newConn.ssl = v) }),
      ],
      { id: "db:newconn:form", hasFocus: true },
    );
    const buttons = Row(
      [
        Button("Connect", { id: "db:newconn:connect", size: "content", onClick: () => this._connectNewConnection() }),
        Button("Cancel", { id: "db:newconn:cancel", size: "content", onClick: () => this._cancelNewConnection() }),
      ],
      { size: "content" },
    );
    return Column([form, buttons]);
  }

  private _onNewConnFormEvent(fieldId: string, ev: Record<string, unknown>): void {
    if ("RadioChanged" in ev) this.newConn.typeIdx = (ev.RadioChanged as { selected: number }).selected;
    else if ("NumberChanged" in ev) this.newConn.port = (ev.NumberChanged as { value: number }).value;
    else if ("NumberCommitted" in ev) this.newConn.port = (ev.NumberCommitted as { value: number }).value;
  }

  // --- settings pane ----------------------------------------------------

  private _openSettings(): void {
    this._closeAllPanes();
    this.settingsDraft = { ...this.settings };
    this.settingsOpen = true;
  }

  private _saveSettings(): void {
    this.settings = { ...this.settingsDraft };
    this.settingsOpen = false;
    this.message = "settings saved";
    this._pushToast("Settings saved", "Success");
    if (this.selectedTable !== null) this._openTable(this.selectedTable, false);
  }

  private _cancelSettings(): void {
    this.settingsOpen = false;
    this.message = "settings discarded";
  }

  // --- palette (Ctrl+K): trimmed to what this tier's app actually does --
  // "Run query" (only once a table is open), every table name, "Save
  // query" -- the same subset of `db_client_app.rs`'s own
  // `palette_actions()` that maps onto features this port has today. -----

  private _paletteActions(): { label: string; run: () => void }[] {
    const actions: { label: string; run: () => void }[] = [];
    if (this.selectedTable !== null) actions.push({ label: "Run query", run: () => this._runQuery() });
    actions.push({ label: "Format SQL", run: () => this._formatSql() });
    actions.push({ label: "New connection", run: () => this._openNewConnection() });
    actions.push({ label: "Compare schema...", run: () => this._openSchemaDiff() });
    actions.push({ label: "Open ER diagram", run: () => this._openErDiagram() });
    actions.push({ label: "New Query (multi-statement)", run: () => this._openMultiQuery() });
    actions.push({ label: "Open Performance tab", run: () => this._openPerformance() });
    actions.push({ label: "Export results...", run: () => this._openExportWizard() });
    actions.push({ label: "Toggle AI Assistant", run: () => this._toggleAiPanel() });
    actions.push({ label: "Open Terminal", run: () => this._openTerminal() });
    // Every table of every connection, like the Rust port's palette.
    const seen = new Set<string>();
    for (const conn of CONNECTIONS) {
      for (const table of conn.tables) {
        if (seen.has(table)) continue;
        seen.add(table);
        actions.push({ label: table, run: () => this._openTable(table, true) });
      }
    }
    return actions;
  }

  private _filteredPaletteActions(): { label: string; run: () => void }[] {
    const q = this.paletteQuery.toLowerCase();
    return this._paletteActions().filter((a) => a.label.toLowerCase().includes(q));
  }

  private _openPalette(): void {
    this._closeAllPanes();
    this.paletteOpen = true;
    this.paletteQuery = "";
    this.paletteSelectedIdx = 0;
    this.app.actions.setFocus("db:palette");
  }

  private _onPaletteQueryChange(value: string): void {
    this.paletteQuery = value;
    this.paletteSelectedIdx = 0;
  }

  private _onPaletteSelect(idx: number): void {
    this.paletteSelectedIdx = idx;
  }

  private _onPaletteConfirm(idx: number): void {
    const action = this._filteredPaletteActions()[idx];
    this.paletteOpen = false;
    if (action) action.run();
  }

  private _onPaletteClose(): void {
    this.paletteOpen = false;
  }

  // --- schema diff / performance / ER diagram: each a second pane the
  // Query menu / palette swap the body to, same shape as Settings/Palette
  // above -- `rawLeaf` for DiffView/Chart (wire-typed, no `nodes.ts`
  // constructor, no existing example), `ErDiagram` (a real `defineWidget`
  // component) for the ER diagram. ----------------------------------------

  private _closeAllPanes(): void {
    this.settingsOpen = false;
    this.paletteOpen = false;
    this.exportWizardOpen = false;
    this.newConnOpen = false;
  }

  private _openSchemaDiff(): void {
    if (this.selectedTable === null) {
      this.message = "open a table before comparing its schema";
      return;
    }
    this._closeAllPanes();
    this._openWorkspaceTab(`diff:${this.selectedTable}`);
  }

  private _openPerformance(): void {
    this._closeAllPanes();
    this._openWorkspaceTab(PERF_TAB_ID);
  }

  private _openErDiagram(): void {
    this._closeAllPanes();
    this._openWorkspaceTab(ER_TAB_ID);
    this._resetErView();
  }

  private _resetErView(): void {
    this.erPanX = ER_DEFAULT_PAN;
    this.erPanY = ER_DEFAULT_PAN;
    this.erZoom = 1;
  }

  // --- terminal tab: mocked psql session, a `terminal` `rawLeaf` (no
  // real PTY -- the app fills `cells` directly for each canned response,
  // same idea as `db_client_app.rs`'s own terminal tab). -------------------

  private _openTerminal(): void {
    this._closeAllPanes();
    this._openWorkspaceTab(TERM_TAB_ID);
  }

  private _terminalSubmit(): void {
    const command = this.terminalInput;
    this.terminalInput = "";
    this.terminalLines.push({ text: command, isCommand: true });
    for (const line of fakeTerminalResponse(command)) {
      this.terminalLines.push({ text: line, isCommand: false });
    }
    if (this.terminalLines.length > TERMINAL_MAX_LINES) {
      this.terminalLines.splice(0, this.terminalLines.length - TERMINAL_MAX_LINES);
    }
  }

  // `TerminalCell.text` is one grapheme cluster -- a single display
  // column, not a whole line (confirmed in `js/wire.d.ts`'s own doc) --
  // so every line is split into one cell per character.
  private _terminalRow(line: string, isCommand: boolean): { text: string; fg: Color; bg: Color }[] {
    const fg = isCommand ? FG : FG_MUTED;
    const bg: Color = { r: 10, g: 10, b: 10, a: 255 };
    return Array.from(line).map((ch) => ({ text: ch, fg, bg }));
  }

  private _terminalLeaf(): Renderable {
    const rows = [
      ...this.terminalLines.map((l) => this._terminalRow(l.isCommand ? `=# ${l.text}` : l.text, l.isCommand)),
      this._terminalRow(`=# ${this.terminalInput}`, true),
    ];
    return Terminal(rows, { id: "db:terminal" });
  }

  // --- multi-statement query tab: three collapsible, resizable
  // `MultiSectionView` sections, each a `TableBody` over a result set, under
  // the statements that produced them. -------------------------------------

  private _openMultiQuery(): void {
    this._closeAllPanes();
    this._multiQuerySeq += 1;
    this._openWorkspaceTab(`mq:${this._multiQuerySeq}`);
  }

  private _multiQueryLeaf(): Renderable {
    const sections = MULTI_QUERY_RESULT_SETS.map((set, i) => ({
      id: `db:multiquery:section:${i}`,
      title: `${set.label} \u00b7 ${set.rows.length} ${set.rows.length === 1 ? "row" : "rows"}`,
      body: TableBody(
        set.columns.map((name) => ({ title: name.toUpperCase(), width: { Flex: 1.0 } })),
        set.rows.map((cells) => ({ cells: cells.map(plain) })),
        { id: `db:multiquery:table:${i}`, striped: true, bordered: true },
      ),
      collapsed: this.multiCollapsed[i],
    }));
    const sectionsView = MultiSectionView(sections, {
      id: "db:multiquery:sections",
      allowResize: true,
      onCollapse: (section: number, collapsed: boolean) => {
        this.multiCollapsed[section] = collapsed;
      },
    });
    const sqlLines = MULTI_QUERY_SQL.split("\n").map((line, i) => ({
      left_segments: [{ text: ` ${line}`, fg: FG_MUTED, bg: { r: 25, g: 25, b: 25, a: 255 }, bold: false, action_id: null }],
      right_segments: [],
      id: `db:multiquery:sql:${i}`,
    }));
    return Column([
      ...sqlLines.map((bar) => StatusBar(bar.left_segments, bar.right_segments, { id: bar.id, size: "content" })),
      sectionsView,
    ]);
  }

  // --- export wizard: format select + checkboxes (ready-tier `Form`/
  // `DropdownField`/`ToggleField`, no raw wire assembly needed) ->
  // destination (the real OS-native folder dialog, since embedded
  // `PathPicker`/`FolderPicker` has no wire descriptor at all -- filed as
  // quadraui#3422, permanently blocked -- the native dialog is the
  // sanctioned replacement, not a lesser stand-in) -> progress (a typed
  // `Progress`) -> toast on completion, reusing `_pushToast`. Matches
  // `db_client_app.rs`'s own `ExportStep`/`try_open_export_wizard` shape;
  // guard wording ("Run a query with results first") is ported verbatim. -

  private _exportExtension(): string {
    return this.exportFormatIdx === 0 ? "csv" : this.exportFormatIdx === 1 ? "json" : "sql";
  }

  private _exportFormatLabel(idx: number): string {
    return idx === 0 ? "CSV" : idx === 1 ? "JSON" : "SQL";
  }

  private _exportFilename(): string {
    return `${this.selectedTable ?? "results"}.${this._exportExtension()}`;
  }

  private _exportDestinationPreview(): string {
    return `${this.exportDestination.replace(/\/+$/, "")}/${this._exportFilename()}`;
  }

  private _openExportWizard(): void {
    if (this.selectedTable === null) {
      this._pushToast("Run a query with results first", "Info");
      return;
    }
    this._closeAllPanes();
    this.exportWizardOpen = true;
    this.exportStep = "Format";
    this.exportFormatIdx = 0;
    this.exportIncludeHeaders = true;
    this.exportOverwrite = false;
    this.exportProgressPct = 0;
  }

  private _cancelExportWizard(): void {
    this.exportWizardOpen = false;
    this.message = "export cancelled";
  }

  // `QuiApp::showFolderDialog` raises `ReentrantCallError` if called
  // straight from a dispatch handler -- `app.actions.showFolderDialog`
  // is the deferred, handler-safe twin, same reentrancy rule
  // `_pushToast`'s own `showOverlay` call already follows.
  private _browseExportDestination(): void {
    this.app.actions.showFolderDialog("Choose export destination", this.exportDestination, (result: unknown) => {
      if (typeof result === "string") this.exportDestination = result;
    });
  }

  private _startExportRun(): void {
    this.exportStep = "Progress";
    // `_onTick` climbs the bar to 100% over `EXPORT_RUN_TICKS` ticks.
    this.exportProgressPct = 0;
    this.exportPendingTicks = EXPORT_RUN_TICKS;
  }

  private _finishExportWizard(): void {
    if (this.exportProgressPct < 100) return;
    const filename = this._exportFilename();
    const rowCount = this.queryRows.length;
    this.exportWizardOpen = false;
    this.message = `exported ${rowCount} rows to ${filename}`;
    this._pushToast(`Exported ${rowCount} rows to ${filename}`, "Success");
  }

  private _exportWizardLeaf(): Renderable {
    const plural = this.queryRows.length === 1 ? "" : "s";
    const table = this.selectedTable ?? "results";
    let body: Renderable[];
    let buttons: Renderable;
    if (this.exportStep === "Format") {
      const form = Form(
        [
          DropdownField(
            "Format",
            ["CSV", "JSON", "SQL"].map(plain),
            this.exportFormatIdx,
            {
              id: "db:export:format",
              onChange: (idx: number) => {
                this.exportFormatIdx = idx;
              },
            },
          ),
          ToggleField("Include column headers", this.exportIncludeHeaders, {
            id: "db:export:headers",
            onChange: (value: boolean) => {
              this.exportIncludeHeaders = value;
            },
          }),
          ToggleField("Overwrite if exists", this.exportOverwrite, {
            id: "db:export:overwrite",
            onChange: (value: boolean) => {
              this.exportOverwrite = value;
            },
          }),
        ],
        { id: "db:export:form", hasFocus: true },
      );
      body = [StatusBar([statusSegment(` Export ${this.queryRows.length} row${plural} from "${table}". `)], [], {
        id: "db:export:format-summary",
        size: "content",
      }), form];
      buttons = Row(
        [
          Button("Cancel", { id: "db:export:cancel", size: "content", onClick: () => this._cancelExportWizard() }),
          Button("Next", { id: "db:export:next", size: "content", onClick: () => (this.exportStep = "Destination") }),
        ],
        { size: "content" },
      );
    } else if (this.exportStep === "Destination") {
      body = [
        StatusBar(
          [statusSegment(` Export ${this.queryRows.length} row${plural} from "${table}". `)],
          [],
          { id: "db:export:dest-summary-1", size: "content" },
        ),
        StatusBar(
          [statusSegment(` Destination: ${this._exportDestinationPreview()} `)],
          [],
          { id: "db:export:dest-summary-2", size: "content" },
        ),
        Row([Button("Browse...", { id: "db:export:browse", size: "content", onClick: () => this._browseExportDestination() })], {
          size: "content",
        }),
      ];
      buttons = Row(
        [
          Button("Back", { id: "db:export:back", size: "content", onClick: () => (this.exportStep = "Format") }),
          Button("Export", { id: "db:export:start", size: "content", onClick: () => this._startExportRun() }),
        ],
        { size: "content" },
      );
    } else {
      body = [
        StatusBar([statusSegment(` Format: ${this._exportFormatLabel(this.exportFormatIdx)} `)], [], {
          id: "db:export:progress-summary-1",
          size: "content",
        }),
        StatusBar([statusSegment(` Destination: ${this._exportDestinationPreview()} `)], [], {
          id: "db:export:progress-summary-2",
          size: "content",
        }),
        Progress(this.exportProgressPct / 100, {
          id: "db:export:progress",
          label: `Exporting... ${this.exportProgressPct}%`,
        }),
      ];
      buttons = Row(
        [
          Button(this.exportProgressPct >= 100 ? "Done" : "Exporting...", {
            size: "content",
            id: "db:export:finish",
            onClick: () => this._finishExportWizard(),
          }),
        ],
        { size: "content" },
      );
    }
    return Column([
      StatusBar([statusSegment(" Export results ", { accent: true })], [], {
        id: "db:export:title",
        size: "content",
      }),
      ...body,
      buttons,
    ]);
  }

  private _schemaDiffLeaf(): Renderable {
    const activeId = this.openTabs[this.activeTabIdx] ?? "";
    const table = activeId.startsWith("diff:") ? activeId.slice("diff:".length) : (this.selectedTable ?? this._connection.tables[0]);
    const { left, right, hunks } = buildSchemaDiff(table);
    return DiffView(left, right, hunks, {
      id: "db:schema-diff",
      leftLabel: `${this._connection.name} (current)`,
      rightLabel: "proposed",
      mode: "SideBySide",
      editability: "ReadOnly",
      scrollOffset: this.diffScrollOffset,
      focusedPane: this.diffFocusedPane,
      hasFocus: true,
      onScroll: (scrollOffset: number) => {
        this.diffScrollOffset = scrollOffset;
      },
      onPaneFocus: (pane: "Left" | "Right") => {
        this.diffFocusedPane = pane;
      },
    });
  }

  /** Whether a benchmark run is pending (its spinner showing, the button disabled). */
  get perfRunning(): boolean {
    return this.perfPendingTicks > 0;
  }

  /** Starts a simulated run: `_onTick` lands it after `PERF_RUN_TICKS` ticks (`start_perf_run`). */
  private _runBenchmark(): void {
    if (this.perfRunning) return;
    this.perfPendingTicks = PERF_RUN_TICKS;
    this.perfSpinnerFrame = 0;
  }

  /** Appends one simulated run and evicts the oldest past `PERF_MAX_RUNS` (`finish_perf_run`). */
  private _finishPerfRun(): void {
    const ms = mockNextRunMs(this.perfRuns);
    this.perfRunSeq += 1;
    this.perfRuns.push({ id: this.perfRunSeq, ms });
    if (this.perfRuns.length > PERF_MAX_RUNS) this.perfRuns.shift();
    this.message = `benchmark run complete: ${ms}ms`;
  }

  private _performanceLeaf(): Renderable {
    const runs = this.perfRuns;
    const data = runs.map((r) => r.ms);
    const avg = runs.length === 0 ? 0 : Math.floor(runs.reduce((sum, r) => sum + r.ms, 0) / runs.length);
    const last = runs.length === 0 ? 0 : runs[runs.length - 1].ms;
    const chart = Chart("Bar", [{ label: "Query timing", data, color: ACCENT, fill: false }], {
      id: "db:perf-chart",
      xLabel: "Run",
      yLabel: "ms",
      xRange: [runs[0]?.id ?? 1, runs[runs.length - 1]?.id ?? 1],
      xTicks: Math.max(1, runs.length - 1),
      yTicks: 4,
      showGrid: true,
      showLegend: false,
      onPointClick: (seriesIdx: number, dataIdx: number) => {
        this.message = `run ${dataIdx + 1} (series ${seriesIdx}) clicked`;
      },
    });
    const band = Row(
      [
        Button(this.perfRunning ? "Running..." : "Run benchmark", {
          id: "db:perf-run",
          size: "content",
          disabled: this.perfRunning,
          onClick: () => this._runBenchmark(),
        }),
        ...(this.perfRunning ? [rawLeaf("spinner", "db:perf-spinner", { label: "", frame_idx: this.perfSpinnerFrame }, false, 3)] : []),
        StatusBar(
          [statusSegment(` ${runs.length} runs \u00b7 avg ${avg}ms \u00b7 last ${last}ms `, { muted: true })],
          [],
          { id: "db:perf-summary", size: "content" },
        ),
      ],
      { size: "content" },
    );
    return Column([band, chart]);
  }

  private _erDiagramLeaf(): Renderable {
    return ErDiagram({
      id: "db:er-diagram",
      focusable: true,
      panX: this.erPanX,
      panY: this.erPanY,
      zoom: this.erZoom,
      onPan: (dx: number, dy: number) => {
        this.erPanX += dx;
        this.erPanY += dy;
      },
      onZoom: (factor: number) => {
        this.erZoom = Math.max(ER_MIN_ZOOM, Math.min(ER_MAX_ZOOM, this.erZoom * factor));
      },
      onZoomAt: (wheelDy: number, x: number, y: number) => this._erZoomAt(wheelDy, x, y),
    });
  }

  /** Zooms by `wheelDy` anchored at the widget-local point `(x, y)`: the point under the cursor stays fixed, as `db_client_app.rs`'s `zoom_er_at`. */
  private _erZoomAt(wheelDy: number, x: number, y: number): void {
    const oldScale = Math.max(erLastBaseScale * this.erZoom, 0.01);
    const worldX = (x - this.erPanX) / oldScale;
    const worldY = (y - this.erPanY) / oldScale;
    const factor = Math.max(0.85, Math.min(1.15, 1 + wheelDy * 0.08));
    this.erZoom = Math.max(ER_MIN_ZOOM, Math.min(ER_MAX_ZOOM, this.erZoom * factor));
    const newScale = Math.max(erLastBaseScale * this.erZoom, 0.01);
    this.erPanX = x - worldX * newScale;
    this.erPanY = y - worldY * newScale;
  }

  /** The "Reset view" button + the pan/zoom hint, like `db_client_app.rs`'s own ER band. */
  private _erBand(): Renderable {
    return Row(
      [
        Button("Reset view", { id: "er:reset-view", size: "content", variant: "Secondary", onClick: () => this._resetErView() }),
        StatusBar([statusSegment(" Drag pans \u00b7 wheel zooms \u00b7 or arrows and +/- ", { muted: true })], [], { id: "db:er-hint", size: "content" }),
      ],
      { size: "content" },
    );
  }

  /** Copies the editor's selection to the system clipboard. */
  private _editCopy(): void {
    const text: string | null = this.doc.selectedText();
    if (text) {
      this.doc.copy();
      this.app.actions.clipboardWriteText(text);
    }
  }

  /** Pastes the system clipboard's text into the editor. */
  private _editPaste(): void {
    const text: string | null = this.app.actions.clipboardReadText();
    if (text) this.doc.paste(text);
  }

  private _onMenuActivate(itemId: string): void {
    switch (itemId) {
      case "menu:file:save":
        this.message = "query saved";
        break;
      case "menu:file:quit":
        this.app.stopLive();
        break;
      case "menu:file:close-tab":
        this._closeTab(this.activeTabIdx);
        break;
      case "menu:edit:undo":
        this.doc.undo();
        break;
      case "menu:edit:redo":
        this.doc.redo();
        break;
      case "menu:edit:cut":
        this._editCopy();
        this.doc.cut();
        break;
      case "menu:edit:copy":
        this._editCopy();
        break;
      case "menu:edit:paste":
        this._editPaste();
        break;
      case "menu:edit:select-all":
        this.doc.selectAll();
        break;
      case "menu:query:run":
        this._runQuery();
        break;
      case "menu:query:palette":
        this._openPalette();
        break;
      case "menu:query:schema-diff":
        this._openSchemaDiff();
        break;
      case "menu:query:performance":
        this._openPerformance();
        break;
      case "menu:query:er-diagram":
        this._openErDiagram();
        break;
      case "menu:query:terminal":
        this._openTerminal();
        break;
      case "menu:query:multi-query":
        this._openMultiQuery();
        break;
      case "menu:query:export":
        this._openExportWizard();
        break;
      case "menu:view:toggle-sidebar":
        this.app.shell?.toggleSidebar();
        break;
      case "menu:view:toggle-bottom":
        this.app.shell?.toggleBottomPanel();
        break;
      case "menu:view:toggle-ai":
        this._toggleAiPanel();
        break;
      case "menu:view:show-output":
        this.bottomTab = BOTTOM_OUTPUT_TAB;
        this.app.shell?.showBottomTab(BOTTOM_OUTPUT_TAB);
        break;
      case "menu:view:show-terminal":
        this.bottomTab = BOTTOM_TERMINAL_TAB;
        this.app.shell?.showBottomTab(BOTTOM_TERMINAL_TAB);
        break;
      default:
        // No tab/connection-dialog/doc system in this tier yet -- honest
        // placeholder rather than a fake action.
        this.message = `${itemId} (not wired yet in this tier)`;
    }
  }

  // --- top menu bar + command center --------------------------------------

  private _menuBarLeaf(): Renderable {
    const menus = [
      Menu(
        "&File",
        [
          MenuItem("New Query", { id: "menu:file:new-query", keyEquivalent: "Ctrl+T" }),
          MenuItem("Save Query", { id: "menu:file:save", keyEquivalent: "Ctrl+S" }),
          MenuSeparator(),
          MenuItem("Close Tab", { id: "menu:file:close-tab", keyEquivalent: "Ctrl+W" }),
          MenuSeparator(),
          MenuItem("Quit", { id: "menu:file:quit" }),
        ],
        { id: "menu:file" },
      ),
      Menu(
        "&Edit",
        [
          MenuItem("Undo", { id: "menu:edit:undo" }),
          MenuItem("Redo", { id: "menu:edit:redo" }),
          MenuSeparator(),
          MenuItem("Cut", { id: "menu:edit:cut" }),
          MenuItem("Copy", { id: "menu:edit:copy" }),
          MenuItem("Paste", { id: "menu:edit:paste" }),
          MenuSeparator(),
          MenuItem("Select All", { id: "menu:edit:select-all" }),
        ],
        { id: "menu:edit" },
      ),
      Menu(
        "&Query",
        [
          MenuItem("Run Query", { id: "menu:query:run", keyEquivalent: "Ctrl+Enter" }),
          MenuSeparator(),
          MenuItem("Command Palette...", { id: "menu:query:palette", keyEquivalent: "Ctrl+K" }),
          MenuSeparator(),
          MenuItem("Compare Schema...", { id: "menu:query:schema-diff" }),
          MenuItem("Performance", { id: "menu:query:performance" }),
          MenuItem("ER Diagram", { id: "menu:query:er-diagram" }),
          MenuItem("Terminal", { id: "menu:query:terminal" }),
          MenuItem("Multi-Statement Results", { id: "menu:query:multi-query" }),
          MenuSeparator(),
          MenuItem("Export Results...", { id: "menu:query:export" }),
        ],
        { id: "menu:query" },
      ),
      Menu(
        "&View",
        [
          MenuItem("Toggle Sidebar", { id: "menu:view:toggle-sidebar", keyEquivalent: "Ctrl+B" }),
          MenuItem("Toggle Bottom Panel", { id: "menu:view:toggle-bottom" }),
          MenuItem("Toggle AI Assistant", { id: "menu:view:toggle-ai" }),
          MenuSeparator(),
          MenuItem("Show Output", { id: "menu:view:show-output" }),
          MenuItem("Show Terminal Panel", { id: "menu:view:show-terminal" }),
        ],
        { id: "menu:view" },
      ),
      Menu(
        "&Help",
        [MenuItem("Documentation", { id: "menu:help:docs" }), MenuItem("About", { id: "menu:help:about" })],
        { id: "menu:help" },
      ),
    ];
    // macOS installs the menu bar into the OS menu bar; the painted leaf
    // would still reserve a blank row, so a pixel host on macOS gives it none.
    const size = this.pixelHost && process.platform === "darwin" ? 0 : "content";
    return MenuBar(menus, { id: "db:menu-bar", size, onActivate: (itemId: string) => this._onMenuActivate(itemId) });
  }

  private _commandCenterLeaf(): Renderable {
    return CommandCenter({
      id: "db:command-center",
      backEnabled: true,
      forwardEnabled: true,
      searchLabel: `${this._connection.name} / ${this.selectedTable ?? "query"}`,
      onBack: () => {
        this.message = "Back (no tab history in this tier yet)";
      },
      onForward: () => {
        this.message = "Forward (no tab history in this tier yet)";
      },
      onSearch: () => this._openPalette(),
      // `CommandCenter::measure` reports no height on a pixel host ("a pixel
      // host sizes the strip to its own title-bar row"), so Content would
      // collapse it there; give it a title-bar-sized row instead.
      size: this.pixelHost ? COMMAND_CENTER_PX_HEIGHT : "content",
    });
  }

  private _paletteLeaf(): Renderable {
    const items = this._filteredPaletteActions().map((a) => ({ text: plain(a.label) }));
    const selected = Math.max(0, Math.min(items.length - 1, this.paletteSelectedIdx));
    return Palette(items, {
      id: "db:palette",
      title: "Go to anywhere",
      hasFocus: true,
      query: this.paletteQuery,
      selectedIdx: items.length === 0 ? 0 : selected,
      onQueryChange: (value: string) => this._onPaletteQueryChange(value),
      onSelect: (idx: number) => this._onPaletteSelect(idx),
      onConfirm: (idx: number) => this._onPaletteConfirm(idx),
      onClose: () => this._onPaletteClose(),
    });
  }

  // --- view -------------------------------------------------------------

  // Card per connection -- name + table count only, since this port's own
  // `ConnectionDef` (unlike the Rust port's richer `CONNECTIONS` struct)
  // carries no host/ssl/type fields to fold in; a real IconGrid of real,
  // if sparser, content rather than inventing fields this port's data
  // model doesn't have.
  private _connectionsGridItems(): IconGridItem[] {
    return this.connections.map((c, i) => {
      const noun = c.tables.length === 1 ? "table" : "tables";
      return {
        id: `db:conngrid:${i}`,
        icon: CONNECTION_ICON,
        image: null,
        label: plain(`${c.name} — ${c.tables.length} ${noun}`),
        detail: null,
        decoration: "Normal",
      };
    });
  }

  /**
   * The "CONNECTIONS" label and the List/Grid view toggles. On a pixel host
   * they share one fixed-height header row, the label inset from the edge and
   * centred, the icon-only pills kept at their own height and centred; a
   * terminal stacks the label over text-labelled buttons.
   */
  private _viewToggleRow(): Renderable {
    const px = this.pixelHost;
    const viewButton = (mode: "Tree" | "Grid", id: string, label: string, icon: Icon, tooltip: string) =>
      Button(px ? "" : label, {
        id,
        icon,
        tooltip,
        size: "content",
        variant: this.sidebarViewMode === mode ? "Primary" : "Secondary",
        height: px ? SIDEBAR_HEADER_BUTTON_PX_HEIGHT : undefined,
        valign: px ? "Center" : undefined,
        onClick: () => (this.sidebarViewMode = mode),
      });
    const buttons = [
      viewButton("Tree", "db:sidebar:view:tree", "List", { codicon: "list-unordered", fallback: "L" }, "List view"),
      viewButton("Grid", "db:sidebar:view:grid", "Grid", { codicon: "table", fallback: "G" }, "Grid view"),
    ];
    return px
      ? Row(
          [Text("CONNECTIONS", { padding: { x: SIDEBAR_INSET_PX }, valign: "Center", size: "EqualShare" }), ...buttons],
          { size: SIDEBAR_HEADER_PX_HEIGHT },
        )
      : Column([Text("CONNECTIONS", { padding: { x: SIDEBAR_INSET_PX } }), Row(buttons, { size: "content" })]);
  }

  // --- shell chrome -----------------------------------------------------------

  private _onShellEvent(event: unknown): void {
    const obj = event as Record<string, unknown>;
    if ("PanelChanged" in obj) {
      this.activePanel = (obj.PanelChanged as { panel_id: string }).panel_id;
    } else if ("BottomItemClicked" in obj) {
      if ((obj.BottomItemClicked as { id: string }).id === SETTINGS_ITEM) this._openSettings();
    }
  }

  private _onBottomPanelEvent(event: unknown): void {
    const obj = event as Record<string, unknown>;
    if ("TabActivated" in obj) this.bottomTab = obj.TabActivated as string;
  }

  /** Body of the sidebar panel the activity bar selected. */
  private _sidebarView(): Renderable {
    if (this.activePanel === PANEL_CONNECTIONS) return this._sidebarLeaf();
    if (this.activePanel === PANEL_AI) return this._aiView();
    const label: Record<string, string> = {
      [PANEL_SEARCH]: "Search across queries",
      [PANEL_HISTORY]: "Recent queries",
      [PANEL_EXTENSIONS]: "Installed extensions",
    };
    return Column([Text(` ${label[this.activePanel] ?? this.activePanel}`), Text(" (nothing here yet)")]);
  }

  /** Body of the bottom-panel tab the tab strip selected. */
  private _bottomPanelView(): Renderable {
    if (this.bottomTab === BOTTOM_TERMINAL_TAB) return this._terminalLeaf();
    const lines = this.outputLog.length === 0 ? ["(no output yet)"] : this.outputLog;
    return Column(lines.slice(-20).map((line) => Text(` ${line}`)));
  }

  private _sidebarLeaf(): Renderable {
    const toggle = this._viewToggleRow();
    if (this.sidebarViewMode === "Grid") {
      const grid = IconGrid(this._connectionsGridItems(), {
        id: "db:conngrid",
        selected: this.connectionIdx,
        hasFocus: true,
        onSelect: (idx: number) => this._selectConnection(this.connections[idx].name),
        onActivate: (idx: number) => this._selectConnection(this.connections[idx].name),
      });
      return Column([toggle, grid]);
    }
    const [rows, targets] = this._rows();
    const connectionNames = this.connections.map((c) => c.name);
    const combo = ComboBox(connectionNames, this.comboText, {
      id: "db:connection",
      size: "content",
      // Native units: pixels inside the field on a pixel host; the TUI border already insets it.
      paddingX: this.pixelHost ? SIDEBAR_INSET_PX : undefined,
      committed: this._connection.name,
      open: this.comboOpen,
      highlighted: this.comboHighlighted,
      onTextChange: (text: string) => {
        this.comboText = text;
        this.comboOpen = true;
      },
      onHighlightChange: (index: number) => {
        this.comboHighlighted = index;
      },
      onCommit: (value: string) => this._selectConnection(value),
      onCancel: () => {
        this.comboText = this._connection.name;
        this.comboOpen = false;
      },
    });
    const tree = Tree(rows, {
      id: "db:tree",
      selectedPath: this.treeCursor,
      hasFocus: true,
      style: TREE_STYLE,
      onClick: (path: TreePath) => {
        this.treeCursor = path;
        if (path.length < 3) this._toggleExpand(path);
      },
      onToggleExpand: (path: TreePath) => this._toggleExpand(path),
      onActivate: (path: TreePath) => this._openTableAtPath(path),
      onContextMenu: (path: TreePath, position: { x: number; y: number }) => {
        const table = targets[this._rowIndex(rows, path)]?.table;
        if (table === null || table === undefined) return;
        this.app.actions.showOverlay(
          "context_menu",
          {
            items: [
              { id: `db:ctx:open:${table}`, label: plain(`Open ${table}`) },
              { id: `db:ctx:copy:${table}`, label: plain("Copy table name") },
            ],
          },
          position,
        );
      },
    });
    return Column([toggle, combo, tree]);
  }

  private _rowIndex(rows: TreeRow[], path: TreePath): number {
    return rows.findIndex((r) => pathsEqual(r.path, path));
  }

  /**
   * The query toolbar: Save, Run, Auto-run and Format, a separator, then
   * New Conn and Export, overflowing into a menu when narrow. On a pixel
   * host each pill is `TOOLBAR_PX_BUTTON_HEIGHT` tall, padded and centred
   * in the strip.
   */
  private _toolbarLeaf(): Renderable {
    const action = (id: string, label: string, tooltip: string, extra: Record<string, unknown> = {}, variant = "Ghost", icon?: Icon) => ({
      // The icon rides on the spec: a spec-backed action paints from the spec alone.
      Action: { id, label, tooltip, spec: { label, variant, ...(icon !== undefined ? { icon } : {}) }, ...extra },
    });
    return ToolbarStrip(
      [
        action("db:save", "Save", "Save query"),
        action("db:run", "Run", "Run the current query", {}, "Primary", { codicon: "play", fallback: "\u25b6" }),
        action("db:autorun", this.autoRun ? "Auto-run \u2713" : "Auto-run", "Run automatically on every edit", {
          is_active: this.autoRun,
        }),
        action("db:format", "Format", "Format the SQL"),
        "Separator",
        action("db:new-conn", "New Conn", "Add a connection"),
        action("db:export", "Export", "Export the results"),
      ] as ToolbarButtonDescriptor[],
      {
        id: "db:toolbar",
        overflow: "Menu",
        bg: TOOLBAR_BG,
        // Pixel hosts get the theme's toolbar height (the Rust app uses
        // `Style::toolbar_height`, 35); a terminal keeps one row.
        size: this.pixelHost ? TOOLBAR_PX_HEIGHT : "content",
        valign: this.pixelHost ? "Center" : undefined,
        buttonHeight: this.pixelHost ? TOOLBAR_PX_BUTTON_HEIGHT : undefined,
        buttonPadding: this.pixelHost ? TOOLBAR_PX_BUTTON_PADDING : undefined,
        onClick: (id: string) => this._toolbarAction(id),
        // The menu opens under the overflow chevron.
        onOverflow: (_id: string, rect: { x: number; y: number; width: number; height: number }) =>
          this.app.actions.showOverlay(
            "context_menu",
            { items: TOOLBAR_ACTIONS.map(([id, label]) => ({ id: `db:ctx:toolbar:${id}`, label: plain(label) })) },
            { x: rect.x, y: rect.y + rect.height },
          ),
      },
    );
  }

  /** Runs the toolbar action `id`, from a click on its button or from the overflow menu. */
  private _toolbarAction(id: string): void {
    if (id === "db:save") this.message = "query saved";
    else if (id === "db:run") this._runQuery();
    else if (id === "db:autorun") this.autoRun = !this.autoRun;
    else if (id === "db:format") this._formatSql();
    else if (id === "db:new-conn") this._openNewConnection();
    else if (id === "db:export") this._openExportWizard();
  }

  private _editorLeaf(): Renderable {
    return CodeEditor(this.doc, {
      id: "db:editor",
      lineNumbers: this.settings.lineNumbers,
      onChange: () => this._afterEdit(),
    });
  }

  private _resultsLeaf(): Renderable {
    return Table(this.queryColumns, this.queryRows, {
      id: "db:results",
      bordered: true,
      striped: true,
      // Breathing room in a pixel window; one cell of inset on a terminal,
      // where a row is a cell tall and a wider inset would eat a narrow column.
      rowHeight: 28,
      cellPaddingX: this.pixelHost ? 8 : 1,
      selected: this.queryRows.length === 0 ? undefined : this.resultsSelected,
      onSelect: (idx: number) => (this.resultsSelected = idx),
      columnOverrides: this.columnOverrides,
      onColumnResized: (_col: number, overrides: (number | null)[]) => {
        this.columnOverrides = overrides;
      },
      onContextMenu: (idx: number, position: { x: number; y: number }) => {
        this.app.actions.showOverlay(
          "context_menu",
          { items: [{ id: `db:ctx:copy-row:${idx}`, label: plain("Copy row") }] },
          position,
        );
      },
    });
  }

  /** The Columns inspector: the active table's column names and types. */
  private _columnsLeaf(): Renderable {
    const columns = this.selectedTable !== null ? columnsFor(this.selectedTable) : [];
    return Table(
      [
        { title: "COLUMNS", width: { Flex: 1.0 } },
        { title: "", width: { Flex: 1.0 } },
      ],
      columns.map(([name, ty]) => ({ cells: [plain(name), plain(ty)] })),
      {
        id: "db:columns",
        rowHeight: 28,
        cellPaddingX: this.pixelHost ? 8 : 1,
      },
    );
  }

  private _statusLeaf(): Renderable {
    const left = [
      statusSegment(` ${this._connection.name} `, { accent: true }),
      statusSegment(` ${this.selectedTable ?? "no table"} `),
    ];
    if (this.message) left.push(statusSegment(` ${this.message} `, { muted: true }));
    const right = [statusSegment(` ${this.queryRows.length} rows `)];
    return StatusBar(left, right, { id: "db:status" });
  }

  private _settingsLeaf(): Renderable {
    const d = this.settingsDraft;
    const dropdownChoices = ROW_LIMIT_OPTIONS.map((n) => plain(String(n)));
    const selectedIdx = ROW_LIMIT_OPTIONS.indexOf(d.rowLimit);
    const form = Form(
      [
        DropdownField("Row limit", dropdownChoices, selectedIdx === -1 ? 0 : selectedIdx, {
          id: "db:settings:row-limit",
          onChange: (idx: number) => {
            this.settingsDraft.rowLimit = ROW_LIMIT_OPTIONS[idx];
          },
        }),
        ToggleField("Auto-complete", d.autoComplete, {
          id: "db:settings:auto-complete",
          onChange: (value: boolean) => {
            this.settingsDraft.autoComplete = value;
          },
        }),
        ToggleField("Word wrap", d.wordWrap, {
          id: "db:settings:word-wrap",
          onChange: (value: boolean) => {
            this.settingsDraft.wordWrap = value;
          },
        }),
        ToggleField("Line numbers", d.lineNumbers, {
          id: "db:settings:line-numbers",
          onChange: (value: boolean) => {
            this.settingsDraft.lineNumbers = value;
          },
        }),
        TextAreaField("Connection string template", d.connStringTemplate, {
          id: "db:settings:conn-string",
          visibleRows: 2,
          onChange: (value: string) => {
            this.settingsDraft.connStringTemplate = value;
          },
        }),
      ],
      { id: "db:settings:form", hasFocus: true },
    );
    const buttons = Row(
      [
        Button("Save", { id: "db:settings:save", size: "content", onClick: () => this._saveSettings() }),
        Button("Cancel", { id: "db:settings:cancel", size: "content", onClick: () => this._cancelSettings() }),
      ],
      { size: "content" },
    );
    return Column([form, buttons]);
  }

  private _view(): Renderable {
    let body: Renderable;
    if (this.paletteOpen) {
      body = this._paletteLeaf();
    } else if (this.settingsOpen) {
      body = this._settingsLeaf();
    } else if (this.exportWizardOpen) {
      body = this._exportWizardLeaf();
    } else if (this.activeTabKind !== "query") {
      // A workspace tab replaces the toolbar, editor and results; closing the
      // tab returns to the previous one.
      let tabBody: Renderable;
      switch (this.activeTabKind) {
        case "diff":
          tabBody = this._schemaDiffLeaf();
          break;
        case "perf":
          tabBody = this._performanceLeaf();
          break;
        case "er":
          tabBody = Column([this._erBand(), this._erDiagramLeaf()]);
          break;
        case "term":
          tabBody = this._terminalLeaf();
          break;
        default:
          tabBody = this._multiQueryLeaf();
      }
      body = Column([this._tabBarLeaf(), tabBody]);
    } else {
      const results = Split(this._resultsLeaf(), this._columnsLeaf(), {
        id: "db:results-split",
        orientation: "horizontal",
        ratio: 0.78,
      });
      const editorAndResults = Split(this._editorLeaf(), results, {
        id: "db:body-split",
        orientation: "vertical",
        ratio: 0.4,
      });
      const main = Column([this._toolbarLeaf(), this._tabBarLeaf(), editorAndResults]);
      body = main;
    }
    return body;
  }

  // --- events -------------------------------------------------------------

  // Returns `true` whenever this method has itself consumed `event` --
  // required by `App`'s own contract (`js/app/runtime.ts`'s `_handle`):
  // the framework's default quit-key check only fires when `onEvent`
  // returns anything other than `true`. The editor and the terminal are
  // host-owned text buffers (see this file's header doc) that see every
  // unconsumed `KeyPressed` directly, so a bare, unclaimed `void` return
  // here -- even right after inserting a character -- used to let a
  // typed "q" both land in the buffer *and* quit the live session, the
  // same bug this app's own `fake_terminal_response`/editor-buffer model
  // on the Rust side is designed to avoid (`db_client_app.rs`: "a
  // character that happens to collide with a global shortcut ... types
  // into the mock session instead of firing it, the same way a real
  // terminal would never let typing 'q' quit the host application").
  onEvent(event: unknown): boolean {
    if (typeof event !== "object" || event === null) return false;
    const obj = event as Record<string, unknown>;

    if ("FilesDropped" in obj) {
      const { paths } = obj.FilesDropped as { paths: string[] };
      const sql = paths.find((f) => f.toLowerCase().endsWith(".sql"));
      if (sql !== undefined) this._loadSqlFile(sql);
      return true;
    }

    // Ctrl+K opens the palette globally -- "Palette, not CommandCenter" is
    // the Rust port's own module doc for why this isn't routed through
    // `CommandCenterTarget::Search` alone.
    if ("KeyPressed" in obj) {
      const kp = (obj as { KeyPressed: { key: { Char?: string }; modifiers?: { ctrl?: boolean; cmd?: boolean } } }).KeyPressed;
      // Cmd answers like Ctrl: the runtime does not fold one into the other.
      const accel = kp.modifiers?.ctrl === true || kp.modifiers?.cmd === true;
      if (kp.key.Char === "k" && accel) {
        this._openPalette();
        return true;
      }
      // The menus' advertised Ctrl shortcuts, handled here so they work in a
      // terminal, where a menu's `keyEquivalent` is only a label. (Ctrl+Enter
      // is not here: a terminal sends it as a plain Enter.)
      const menuId = accel && kp.key.Char !== undefined ? CTRL_SHORTCUTS[kp.key.Char] : undefined;
      if (menuId !== undefined) {
        this._onMenuActivate(menuId);
        return true;
      }
    }

    if (this.newConnOpen && "Form" in obj) {
      const [fieldId, formEvent] = (obj as { Form: [string, Record<string, unknown>] }).Form;
      this._onNewConnFormEvent(fieldId, formEvent);
    }

    if ("TabBar" in obj) {
      const [, tabEvent] = (obj as { TabBar: [string, Record<string, unknown>] }).TabBar;
      if ("TabActivated" in tabEvent) this._activateTab((tabEvent.TabActivated as { index: number }).index);
      else if ("TabClosed" in tabEvent) this._closeTab((tabEvent.TabClosed as { index: number }).index);
      else if ("TabReordered" in tabEvent) {
        const { from_index, to_index } = tabEvent.TabReordered as { from_index: number; to_index: number };
        this._reorderTab(from_index, to_index);
      }
      return true;
    }

    if ((this.terminalOpen || this.bottomTab === BOTTOM_TERMINAL_TAB) && "KeyPressed" in obj) {
      const kp = (obj as { KeyPressed: { key: { Char?: string; Named?: string }; modifiers?: { ctrl?: boolean; cmd?: boolean } } })
        .KeyPressed;
      const key = kp.key;
      // A chord (Ctrl/Cmd+letter) that is not a shortcut is not text.
      if (typeof key.Char === "string" && kp.modifiers?.ctrl !== true && kp.modifiers?.cmd !== true) {
        this.terminalInput += key.Char;
        return true;
      }
      if (key.Named === "Backspace") {
        this.terminalInput = this.terminalInput.slice(0, -1);
        return true;
      }
      if (key.Named === "Enter") {
        this._terminalSubmit();
        return true;
      }
      // Terminal is open but this key isn't one of the above (an arrow
      // key, Tab, ...) -- still swallow it so it can't leak through to
      // tree navigation or the default quit-key check.
      return true;
    }

    if ("CompletionItemActivated" in obj) {
      const [id, idx] = obj.CompletionItemActivated as [string, number];
      if (id === COMPLETIONS_ID) this._acceptCompletion(idx);
      return true;
    }

    if ("ContextMenuItemActivated" in (event as Record<string, unknown>)) {
      const id = (event as { ContextMenuItemActivated: string }).ContextMenuItemActivated;
      if (id.startsWith("db:ctx:open:")) this._openTable(id.slice("db:ctx:open:".length), true);
      else if (id.startsWith("db:ctx:copy:")) this.message = `copied "${id.slice("db:ctx:copy:".length)}"`;
      else if (id.startsWith("db:ctx:toolbar:")) this._toolbarAction(id.slice("db:ctx:toolbar:".length));
      else if (id.startsWith("db:ctx:copy-row:")) this.message = `copied row ${id.slice("db:ctx:copy-row:".length)}`;
      return true;
    }

    if (this.app._focusedId === "db:editor" && "KeyPressed" in (event as Record<string, unknown>)) {
      // The editor takes every key it is focused for.
      this.doc.handleKey(event);
      return true;
    }

    const name = keyName(event);
    if (name === null) return false;
    if (
      this.settingsOpen ||
      this.newConnOpen ||
      this.paletteOpen ||
      this.schemaDiffOpen ||
      this.performanceOpen ||
      this.erDiagramOpen ||
      this.terminalOpen ||
      this.multiQueryOpen ||
      this.exportWizardOpen
    )
      return true;
    this.message = "";
    if (name === "Down") { this._moveCursor(1); return true; }
    else if (name === "Up") { this._moveCursor(-1); return true; }
    else if (name === "Right") { this._expandCursor(); return true; }
    else if (name === "Left") { this._collapseCursor(); return true; }
    else if (name === "Enter") { this._openTableAtPath(this.treeCursor); return true; }
    return false;
  }

  private _moveCursor(delta: number): void {
    const [rows] = this._rows();
    const i = rows.findIndex((r) => pathsEqual(r.path, this.treeCursor));
    const next = rows[Math.max(0, Math.min(rows.length - 1, i + delta))];
    if (next) this.treeCursor = next.path;
  }

  private _expandCursor(): void {
    if (this.treeCursor.length < 3) this.collapsedPaths.delete(this.treeCursor.join(","));
  }

  private _collapseCursor(): void {
    const path = this.treeCursor;
    if (path.length < 3 && !this.collapsedPaths.has(path.join(","))) this.collapsedPaths.add(path.join(","));
    else if (path.length > 1) this.treeCursor = path.slice(0, -1);
  }
}

function runHeadless(db: DbClientApp): void {
  db.app.pushEvent({ KeyPressed: { key: { Named: "Down" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } });
  db.app.step();
  db.app.pushEvent({ KeyPressed: { key: { Named: "Enter" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } });
  db.app.step();
  console.log(db.app.screen());
  console.log(`\nselected_table=${db.selectedTable}  rows=${db.queryRows.length}  message=${db.message}`);
}

exports.DbClientApp = DbClientApp;
exports.CONNECTIONS = CONNECTIONS;
exports.APP_THEME = APP_THEME;
exports.columnsFor = columnsFor;
exports.rowsFor = rowsFor;
exports.defaultSettings = defaultSettings;
exports.connectionRows = connectionRows;

if (require.main === module) {
  const flags = new Set(process.argv.slice(2));
  const db = new DbClientApp(undefined, undefined, { pixelHost: flags.has("--native") });

  if (flags.has("--tui")) {
    db.enableNerdFontsGuess().app.runTui();
  } else if (flags.has("--native")) {
    db.app.runNative(
      "quadraui db client",
      undefined,
      undefined,
      undefined,
      DB_CLIENT_NATIVE_WIDTH,
      DB_CLIENT_NATIVE_HEIGHT,
    );
  } else {
    runHeadless(db);
  }
}
