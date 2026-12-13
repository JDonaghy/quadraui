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
// Left out of this tier (later Phase 3 batches, or permanently blocked --
// see the plan): the AI assistant panel (Chat -- no constructible wire
// descriptor, filed as quadraui#3421), the export wizard's embedded
// destination picker (no embeddable PathPicker descriptor, filed as
// quadraui#3422), Palette/CommandCenter, AppMenu/shell assembly, schema
// diff, ER diagram, multi-statement tab, performance tab, terminal tab,
// tab drag-reorder, toasts, and the connections grid view.
//
// Two real, worth-naming divergences from the Rust port, both because of
// how this binding's App/`js/app/nodes.ts` layer actually works (not
// workarounds -- the sanctioned shape for each):
//
//  1. `Editor` leaves every key unconsumed (see
//     `tests/app_cellgrid_editor.test.ts`'s own test of this): the app
//     tracks its own buffer/cursor and feeds the edited text back to
//     `Editor` on the next render, the same way `CellGrid`'s in-progress
//     edit is host state. This app's `_onKey` does exactly that for the
//     SQL editor.
//  2. The App/nodes.ts layer has no `Dialog`/`Popover` node and no
//     sanctioned way to route a `Form`'s per-field callbacks through
//     `actions.showOverlay("layout_dialog", ...)` (that overlay's content
//     must already be a built wire tree, and nothing walks a `Form` node's
//     `extraCallbacks` into `App._registry` for you). Settings is instead
//     a second full pane the Settings toolbar button swaps the body to --
//     the same shape `examples/settings_app.ts` already uses for an
//     inline settings form, not a floating modal. The Settings *fields*
//     are the real ready-tier capability under test here; the container
//     is deliberately the plain, fully-supported shape instead of an
//     unsupported one.
//
// Run headless (default), `--tui`, or `--native`:
//
//     node examples/db_client_app.ts [--tui|--native]
//
// Interactive keys: Up/Down move the schema tree cursor, Right expands a
// table's columns, Left collapses, Enter opens the cursored table (loads
// its mock rows into the result table and its `SELECT` into the editor).
// Typing while the editor is focused edits its buffer; Ctrl+Enter (or the
// toolbar's Run button) re-runs the current table's query. `q`/Escape
// quits a live session.

const {
  App,
  Button,
  Column,
  ComboBox,
  DropdownField,
  Editor,
  Form,
  Row,
  Split,
  StatusBar,
  Table,
  TextAreaField,
  ToggleField,
  Tree,
  keyName,
} = require("@quadraui/node/app");

import type { Renderable } from "../js/app/index";
import type {
  Color,
  Column as ColumnDescriptor,
  DataRow,
  Icon,
  StatusBarSegment,
  StyledText,
  TreeRow,
  TreeStyle,
} from "../js/wire";

// --- design tokens, matching the Electron reference + the Rust port's own
// `ACCENT_COLOR`/`TOOLBAR_BG`/`DIVIDER_COLOR` (`db_client_app.rs`) ---------

const ACCENT: Color = { r: 52, g: 152, b: 219, a: 255 };
const TOOLBAR_BG: Color = { r: 45, g: 45, b: 45, a: 255 };
const FG: Color = { r: 204, g: 204, b: 204, a: 255 };
const FG_MUTED: Color = { r: 157, g: 157, b: 157, a: 255 };

function plain(text: string): StyledText {
  return { spans: [{ text, fg: null, bg: null }] };
}

// --- mock schema/connections, trimmed from `db_client_app.rs`'s own fixtures ---

interface ConnectionDef {
  name: string;
  tables: string[];
}

const CONNECTIONS: ConnectionDef[] = [
  { name: "local_postgres", tables: ["users", "orders", "products"] },
  { name: "staging_mysql", tables: ["users", "sessions"] },
];

function columnsFor(table: string): [string, string][] {
  switch (table) {
    case "users":
      return [
        ["id", "int"],
        ["email", "text"],
        ["created_at", "timestamp"],
      ];
    case "orders":
      return [
        ["id", "int"],
        ["user_id", "int"],
        ["total_cents", "int"],
      ];
    case "products":
      return [
        ["id", "int"],
        ["name", "text"],
        ["price_cents", "int"],
      ];
    case "sessions":
      return [
        ["token", "text"],
        ["user_id", "int"],
        ["expires_at", "timestamp"],
      ];
    default:
      return [];
  }
}

function rowsFor(table: string): string[][] {
  switch (table) {
    case "users":
      return [
        ["1", "alice@example.com", "2026-01-02 10:00:00"],
        ["2", "bob@example.com", "2026-01-03 11:00:00"],
        ["3", "cleo@example.com", "2026-01-04 12:00:00"],
      ];
    case "orders":
      return [
        ["1", "1", "4200"],
        ["2", "2", "1999"],
      ];
    case "products":
      return [
        ["1", "Widget", "999"],
        ["2", "Gadget", "2999"],
      ];
    case "sessions":
      return [
        ["tok_a", "1", "2026-02-01 00:00:00"],
        ["tok_b", "2", "2026-02-02 00:00:00"],
      ];
    default:
      return [];
  }
}

// --- Settings, field-for-field the same as `db_client_app.rs`'s own `AppSettings` ---

const ROW_LIMIT_OPTIONS = [100, 500, 1000, 5000];

interface AppSettings {
  rowLimit: number;
  autoComplete: boolean;
  wordWrap: boolean;
  lineNumbers: boolean;
  connStringTemplate: string;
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

const TABLE_ICON: Icon = { glyph: "\u{1F4CB}", fallback: "T" };
const COLUMN_ICON: Icon = { glyph: "\u{1F539}", fallback: "c" };

/** One row per table, one child row per column -- index-aligned with `tableNames`/`columnOf`. */
function schemaRows(tableNames: string[], expanded: Set<number>): [TreeRow[], (string | null)[]] {
  const rows: TreeRow[] = [];
  const owningTable: (string | null)[] = [];
  tableNames.forEach((table, i) => {
    const isExpanded = expanded.has(i);
    rows.push({
      path: [i],
      indent: 0,
      icon: TABLE_ICON,
      text: plain(table),
      badge: null,
      is_expanded: isExpanded,
    });
    owningTable.push(null);
    if (isExpanded) {
      columnsFor(table).forEach(([name, type], j) => {
        rows.push({
          path: [i, j],
          indent: 1,
          icon: COLUMN_ICON,
          text: plain(`${name}  ${type}`),
          badge: null,
          is_expanded: false,
        });
        owningTable.push(table);
      });
    }
  });
  return [rows, owningTable];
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

// --- the app ----------------------------------------------------------------

class DbClientApp {
  connections = CONNECTIONS;
  connectionIdx = 0;
  comboText = CONNECTIONS[0].name;
  comboOpen = false;
  comboHighlighted: number | null = null;
  expandedTables = new Set<number>([0]);
  treeCursor: TreePath = [0];
  selectedTable: string | null = null;

  sqlLines: string[] = ["SELECT * FROM users;"];
  cursorLine = 0;
  cursorCol = 21;

  queryColumns: ColumnDescriptor[] = [];
  queryRows: DataRow[] = [];
  columnOverrides: (number | null)[] = [];

  settingsOpen = false;
  settings: AppSettings = defaultSettings();
  settingsDraft: AppSettings = defaultSettings();

  message = "";
  app: InstanceType<typeof App>;

  constructor(width = 100, height = 30) {
    this.app = new App(width, height, {
      view: () => this._view(),
      onEvent: (event: unknown) => this.onEvent(event),
    });
    this.app.qui.setTheme({
      background: "#090909",
      surface_bg: "#191919",
      input_bg: "#090909",
      border_fg: "#3a3a3a",
      accent_fg: "#3498db",
      accent_bg: "#3498db",
      separator: "#3a3a3a",
    });
    this._openTable("users", false);
  }

  private get _connection(): ConnectionDef {
    return this.connections[this.connectionIdx];
  }

  // --- schema tree ----------------------------------------------------------

  private _rows(): [TreeRow[], (string | null)[]] {
    return schemaRows(this._connection.tables, this.expandedTables);
  }

  private _selectConnection(name: string): void {
    this.comboText = name;
    this.comboOpen = false;
    const idx = this.connections.findIndex((c) => c.name === name);
    if (idx === -1) return;
    this.connectionIdx = idx;
    this.expandedTables = new Set([0]);
    this.treeCursor = [0];
    this._openTable(this._connection.tables[0] ?? null, false);
    this.message = `switched to ${name}`;
  }

  private _toggleExpand(path: TreePath): void {
    if (path.length !== 1) return;
    const [i] = path;
    if (this.expandedTables.has(i)) this.expandedTables.delete(i);
    else this.expandedTables.add(i);
  }

  private _openTableAtPath(path: TreePath): void {
    const table = this._connection.tables[path[0]];
    if (table !== undefined) this._openTable(table, true);
  }

  private _openTable(table: string | null, moveCursor: boolean): void {
    this.selectedTable = table;
    if (table === null) {
      this.queryColumns = [];
      this.queryRows = [];
      return;
    }
    this.queryColumns = columnsFor(table).map(([name]) => ({ title: name, width: { Flex: 1.0 } }));
    this.queryRows = rowsFor(table).map((cells) => ({ cells: cells.map(plain) }));
    this.columnOverrides = this.queryColumns.map(() => null);
    const sql = `SELECT * FROM ${table} LIMIT ${this.settings.rowLimit};`;
    this.sqlLines = [sql];
    this.cursorLine = 0;
    this.cursorCol = sql.length;
    if (moveCursor) {
      const i = this._connection.tables.indexOf(table);
      if (i !== -1) this.treeCursor = [i];
    }
    this.message = `opened ${table}`;
  }

  private _runQuery(): void {
    if (this.selectedTable === null) return;
    this.message = `ran query against ${this.selectedTable} (${this.queryRows.length} rows)`;
  }

  // --- SQL editor: host-owned buffer, per `Editor`'s own "leaves keys
  // unconsumed" contract (`tests/app_cellgrid_editor.test.ts`). -----------

  private _editorInsert(ch: string): void {
    const line = this.sqlLines[this.cursorLine];
    this.sqlLines[this.cursorLine] = line.slice(0, this.cursorCol) + ch + line.slice(this.cursorCol);
    this.cursorCol += 1;
  }

  private _editorBackspace(): void {
    if (this.cursorCol === 0) return;
    const line = this.sqlLines[this.cursorLine];
    this.sqlLines[this.cursorLine] = line.slice(0, this.cursorCol - 1) + line.slice(this.cursorCol);
    this.cursorCol -= 1;
  }

  private _editorMove(delta: number): void {
    const line = this.sqlLines[this.cursorLine];
    this.cursorCol = Math.max(0, Math.min(line.length, this.cursorCol + delta));
  }

  // --- settings pane ----------------------------------------------------

  private _openSettings(): void {
    this.settingsDraft = { ...this.settings };
    this.settingsOpen = true;
  }

  private _saveSettings(): void {
    this.settings = { ...this.settingsDraft };
    this.settingsOpen = false;
    this.message = "settings saved";
    if (this.selectedTable !== null) this._openTable(this.selectedTable, false);
  }

  private _cancelSettings(): void {
    this.settingsOpen = false;
    this.message = "settings discarded";
  }

  // --- view -------------------------------------------------------------

  private _sidebarLeaf(): Renderable {
    const [rows, owningTable] = this._rows();
    const connectionNames = this.connections.map((c) => c.name);
    const combo = ComboBox(connectionNames, this.comboText, {
      id: "db:connection",
      size: "content",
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
        if (owningTable[this._rowIndex(rows, path)] === null) this._toggleExpand(path);
      },
      onToggleExpand: (path: TreePath) => this._toggleExpand(path),
      onActivate: (path: TreePath) => this._openTableAtPath(path),
      onContextMenu: (path: TreePath, position: { x: number; y: number }) => {
        const table = owningTable[this._rowIndex(rows, path)] ?? this._connection.tables[path[0]];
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
    return Column([combo, tree]);
  }

  private _rowIndex(rows: TreeRow[], path: TreePath): number {
    return rows.findIndex((r) => pathsEqual(r.path, path));
  }

  private _toolbarLeaf(): Renderable {
    return Row(
      [
        Button("▶ Run", { id: "db:run", onClick: () => this._runQuery() }),
        Button("\u{1F4BE} Save", { id: "db:save", onClick: () => (this.message = "query saved") }),
        Button("⚙ Settings", { id: "db:settings", onClick: () => this._openSettings() }),
      ],
      { size: "content" },
    );
  }

  private _editorLeaf(): Renderable {
    return Editor(this.sqlLines.join("\n"), {
      id: "db:editor",
      cursor: { line: this.cursorLine, col: this.cursorCol },
    });
  }

  private _resultsLeaf(): Renderable {
    return Table(this.queryColumns, this.queryRows, {
      id: "db:results",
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
        Button("Save", { id: "db:settings:save", onClick: () => this._saveSettings() }),
        Button("Cancel", { id: "db:settings:cancel", onClick: () => this._cancelSettings() }),
      ],
      { size: "content" },
    );
    return Column([form, buttons]);
  }

  private _view(): Renderable {
    if (this.settingsOpen) {
      return Split(this._settingsLeaf(), this._statusLeaf(), {
        id: "db:settings-outer",
        orientation: "vertical",
        ratio: 0.9,
        firstMin: 3.0,
        secondMin: 1.0,
      });
    }
    const editorAndResults = Split(this._editorLeaf(), this._resultsLeaf(), {
      id: "db:body-split",
      orientation: "vertical",
      ratio: 0.4,
    });
    const body = Column([this._toolbarLeaf(), editorAndResults]);
    const main = Split(this._sidebarLeaf(), body, { id: "db:main-split", ratio: 0.25 });
    return Split(main, this._statusLeaf(), {
      id: "db:outer",
      orientation: "vertical",
      ratio: 0.93,
      firstMin: 3.0,
      secondMin: 1.0,
    });
  }

  // --- events -------------------------------------------------------------

  onEvent(event: unknown): void {
    if (typeof event !== "object" || event === null) return;

    if ("ContextMenuItemActivated" in (event as Record<string, unknown>)) {
      const id = (event as { ContextMenuItemActivated: string }).ContextMenuItemActivated;
      if (id.startsWith("db:ctx:open:")) this._openTable(id.slice("db:ctx:open:".length), true);
      else if (id.startsWith("db:ctx:copy:")) this.message = `copied "${id.slice("db:ctx:copy:".length)}"`;
      else if (id.startsWith("db:ctx:copy-row:")) this.message = `copied row ${id.slice("db:ctx:copy-row:".length)}`;
      return;
    }

    if (this.app._focusedId === "db:editor" && "KeyPressed" in (event as Record<string, unknown>)) {
      const key = (event as { KeyPressed: { key: { Char?: string; Named?: string } } }).KeyPressed.key;
      if (typeof key.Char === "string") {
        this._editorInsert(key.Char);
        return;
      }
      if (key.Named === "Backspace") {
        this._editorBackspace();
        return;
      }
      if (key.Named === "Left") {
        this._editorMove(-1);
        return;
      }
      if (key.Named === "Right") {
        this._editorMove(1);
        return;
      }
      if (key.Named === "Enter") {
        this._runQuery();
        return;
      }
    }

    const name = keyName(event);
    if (name === null) return;
    if (this.settingsOpen) return;
    this.message = "";
    if (name === "Down") this._moveCursor(1);
    else if (name === "Up") this._moveCursor(-1);
    else if (name === "Right") this._expandCursor();
    else if (name === "Left") this._collapseCursor();
    else if (name === "Enter") this._openTableAtPath(this.treeCursor);
  }

  private _moveCursor(delta: number): void {
    const [rows] = this._rows();
    const i = rows.findIndex((r) => pathsEqual(r.path, this.treeCursor));
    const next = rows[Math.max(0, Math.min(rows.length - 1, i + delta))];
    if (next) this.treeCursor = next.path;
  }

  private _expandCursor(): void {
    if (this.treeCursor.length === 1 && !this.expandedTables.has(this.treeCursor[0])) {
      this.expandedTables.add(this.treeCursor[0]);
    }
  }

  private _collapseCursor(): void {
    if (this.treeCursor.length === 1 && this.expandedTables.has(this.treeCursor[0])) {
      this.expandedTables.delete(this.treeCursor[0]);
    } else if (this.treeCursor.length === 2) {
      this.treeCursor = [this.treeCursor[0]];
    }
  }
}

function installQuitKey(db: DbClientApp): void {
  const inner = db.onEvent.bind(db);
  db.app.setOnEvent((event: unknown) => {
    const name = keyName(event);
    if (name === "q" || name === "Escape") {
      db.app.stopLive();
      return;
    }
    inner(event);
  });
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
exports.columnsFor = columnsFor;
exports.rowsFor = rowsFor;
exports.defaultSettings = defaultSettings;
exports.schemaRows = schemaRows;
exports.installQuitKey = installQuitKey;

if (require.main === module) {
  const flags = new Set(process.argv.slice(2));
  const db = new DbClientApp();

  if (flags.has("--tui")) {
    installQuitKey(db);
    db.app.runTui();
  } else if (flags.has("--native")) {
    installQuitKey(db);
    db.app.runNative("quadraui db client");
  } else {
    runHeadless(db);
  }
}
