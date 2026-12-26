import "@fontsource/jetbrains-mono/400.css";
import "./styles/tokens.css";
import "./styles/base.css";
import "./app.css";

import { ActivityBar, ActivityBarItem } from "./shell/activity-bar";
import { Sidebar } from "./shell/sidebar";
import { Workspace } from "./shell/workspace";
import { StatusBar } from "./shell/status-bar";
import { CommandCenter } from "./shell/command-center";
import { AiPanel } from "./shell/ai-panel";
import { BottomPanelTab } from "./shell/bottom-panel";
import { Dialog, DialogButtonSpec } from "./widgets/dialog";
import { Form, FormField } from "./widgets/form";
import { Palette, PaletteItem } from "./widgets/palette";
import { ToastHost } from "./widgets/toast";
import { ExportWizard, ExportWizardData, defaultExportWizardData, extensionFor } from "./widgets/export-wizard";
import { CONNECTIONS, ConnectionDef, connectionTypeLabel } from "./mock/connections";
import { columnsFor } from "./mock/schema";
import { rowsFor, mockQueryMs, defaultQueryFor } from "./mock/query-results";
import { AiMessage, AiChip, initialMessages, userMessage, craftReply, chipSql } from "./mock/ai-chat";
import { multiQueryResultSets, MULTI_QUERY_SQL, ResultSetDef } from "./mock/multi-query";

export interface QueryTab {
  kind: "query";
  id: string;
  title: string;
  table: string | null;
  sql: string;
  modified: boolean;
  results: { columns: string[]; rows: string[][] } | null;
  columnWidths: (number | null)[];
  selectedRowIndex: number | null;
  queryMs: number;
}

export interface SchemaDiffTab {
  kind: "schema-diff";
  id: string;
  title: string;
  table: string;
  leftLabel: string;
  rightLabel: string;
}

export interface ErDiagramTab {
  kind: "er-diagram";
  id: string;
  title: string;
}

export interface MultiQueryTab {
  kind: "multi-query";
  id: string;
  title: string;
  sql: string;
  resultSets: ResultSetDef[];
}

export interface PerformanceTab {
  kind: "performance";
  id: string;
  title: string;
}

export type WorkspaceTab = QueryTab | SchemaDiffTab | ErDiagramTab | MultiQueryTab | PerformanceTab;

export interface NewConnectionDraft {
  name: string;
  typeIndex: number;
  host: string;
  port: number;
  user: string;
  password: string;
  ssl: boolean;
}

export interface AppSettings {
  rowLimit: number;
  autoComplete: boolean;
  wordWrap: boolean;
  showGutter: boolean;
  connectionStringTemplate: string;
}

export interface AiState {
  open: boolean;
  messages: AiMessage[];
  draft: string;
  pending: boolean;
}

export interface ExportWizardState {
  open: boolean;
  tabId: string | null;
  data: ExportWizardData;
}

export interface AppState {
  connections: ConnectionDef[];
  activeConnectionIndex: number;
  expandedOverrides: Map<string, boolean>;
  tabs: WorkspaceTab[];
  activeTabId: string;
  activeTable: string | null;
  mainSplitRatio: number;
  resultsSplitRatio: number;
  autoRun: boolean;
  dialogOpen: boolean;
  paletteOpen: boolean;
  bottomPanelOpen: boolean;
  bottomPanelTab: BottomPanelTab;
  logLines: string[];
  cursorLine: number;
  cursorCol: number;
  navHistory: string[];
  navIndex: number;
  newConn: NewConnectionDraft;
  settings: AppSettings;
  settingsDraft: AppSettings;
  settingsOpen: boolean;
  ai: AiState;
  exportWizard: ExportWizardState;
}

export interface AppActions {
  onActivateTab: (id: string) => void;
  onCloseTab: (id: string) => void;
  onReorderTab: (id: string, toIndex: number) => void;
  onNewTab: () => void;
  onEditorChange: (value: string) => void;
  onCursorChange: (line: number, col: number) => void;
  onRunQuery: () => void;
  onSave: () => void;
  onToggleAutoRun: () => void;
  onFormatSql: () => void;
  onOpenNewConnectionDialog: () => void;
  onSelectRow: (index: number) => void;
  onColumnResize: (index: number, width: number) => void;
  onMainSplitRatioChange: (ratio: number) => void;
  onResultsSplitRatioChange: (ratio: number) => void;
  onToggleBottomPanel: () => void;
  onSelectBottomTab: (tab: BottomPanelTab) => void;
  onOpenExportWizard: (tabId: string) => void;
}

let tabSeq = 0;
function nextTabId(): string {
  tabSeq += 1;
  return `tab-${tabSeq}`;
}

function makeQueryTab(table: string | null): QueryTab {
  const sql = table ? defaultQueryFor(table) : "";
  return {
    kind: "query",
    id: nextTabId(),
    title: table ?? "New Query",
    table,
    sql,
    modified: false,
    results: null,
    columnWidths: [],
    selectedRowIndex: null,
    queryMs: 0,
  };
}

function makeSchemaDiffTab(table: string, leftLabel: string, rightLabel: string): SchemaDiffTab {
  return {
    kind: "schema-diff",
    id: nextTabId(),
    title: `Diff: ${table}`,
    table,
    leftLabel,
    rightLabel,
  };
}

function makeErDiagramTab(): ErDiagramTab {
  return { kind: "er-diagram", id: nextTabId(), title: "ER Diagram" };
}

function makeMultiQueryTab(): MultiQueryTab {
  return {
    kind: "multi-query",
    id: nextTabId(),
    title: "Multi-statement Query",
    sql: MULTI_QUERY_SQL,
    resultSets: multiQueryResultSets(),
  };
}

function makePerformanceTab(): PerformanceTab {
  return { kind: "performance", id: nextTabId(), title: "Performance" };
}

/** Root orchestrator: owns the one `AppState`, mounts every shell
 * region, and re-renders them after each state change — the
 * hand-rolled `render()`-per-widget model this whole app uses in place
 * of a UI framework. */
export class App {
  private state: AppState;
  private root: HTMLElement;
  private activityBar: ActivityBar;
  private sidebar: Sidebar;
  private workspace: Workspace;
  private statusBar: StatusBar;
  private commandCenter: CommandCenter;
  private aiPanel: AiPanel;
  private toastHost: ToastHost;
  private overlayHost: HTMLElement;
  private activeDialog: Dialog | null = null;
  private activePalette: Palette | null = null;
  private activeExportDialog: Dialog | null = null;
  private activeExportWizard: ExportWizard | null = null;
  private activeSettingsDialog: Dialog | null = null;
  private sidebarVisible = true;

  constructor(root: HTMLElement) {
    this.root = root;
    const firstTab = makeQueryTab("users");
    const initialSettings: AppSettings = {
      rowLimit: 100,
      autoComplete: true,
      wordWrap: false,
      showGutter: true,
      connectionStringTemplate: "postgres://{user}:{password}@{host}:{port}/{database}",
    };
    this.state = {
      connections: [...CONNECTIONS],
      activeConnectionIndex: 0,
      expandedOverrides: new Map(),
      tabs: [firstTab],
      activeTabId: firstTab.id,
      activeTable: "users",
      mainSplitRatio: 0.45,
      resultsSplitRatio: 0.74,
      autoRun: false,
      dialogOpen: false,
      paletteOpen: false,
      bottomPanelOpen: false,
      bottomPanelTab: "output",
      logLines: ["ready"],
      cursorLine: 0,
      cursorCol: 0,
      navHistory: ["users"],
      navIndex: 0,
      newConn: { name: "", typeIndex: 1, host: "localhost", port: 5432, user: "", password: "", ssl: false },
      settings: initialSettings,
      settingsDraft: { ...initialSettings },
      settingsOpen: false,
      ai: { open: false, messages: initialMessages(), draft: "", pending: false },
      exportWizard: { open: false, tabId: null, data: defaultExportWizardData() },
    };
    this.runQuery(firstTab, true);

    const actions: AppActions = {
      onActivateTab: (id) => this.activateTab(id),
      onCloseTab: (id) => this.closeTab(id),
      onReorderTab: (id, toIndex) => this.reorderTab(id, toIndex),
      onNewTab: () => this.newTab(),
      onEditorChange: (value) => this.onEditorChange(value),
      onCursorChange: (line, col) => this.onCursorChange(line, col),
      onRunQuery: () => this.onRunQueryClicked(),
      onSave: () => this.onSave(),
      onToggleAutoRun: () => this.toggleAutoRun(),
      onFormatSql: () => this.formatSql(),
      onOpenNewConnectionDialog: () => this.openNewConnectionDialog(),
      onSelectRow: (index) => this.selectRow(index),
      onColumnResize: (index, width) => this.resizeColumn(index, width),
      onMainSplitRatioChange: (ratio) => {
        this.state.mainSplitRatio = ratio;
      },
      onResultsSplitRatioChange: (ratio) => {
        this.state.resultsSplitRatio = ratio;
      },
      onToggleBottomPanel: () => this.toggleBottomPanel(),
      onSelectBottomTab: (tab) => this.selectBottomTab(tab),
      onOpenExportWizard: (tabId) => this.openExportWizard(tabId),
    };

    this.root.innerHTML = "";
    const shell = document.createElement("div");
    shell.className = "app-shell";

    const titleBar = document.createElement("div");
    titleBar.className = "app-shell__titlebar";
    this.commandCenter = new CommandCenter({
      backEnabled: false,
      forwardEnabled: false,
      breadcrumb: "",
      onBack: () => this.navigateBack(),
      onForward: () => this.navigateForward(),
      onOpenSearch: () => this.openPalette(),
    });
    titleBar.appendChild(this.commandCenter.el);
    shell.appendChild(titleBar);

    const body = document.createElement("div");
    body.className = "app-shell__body";

    const activityBarItems: ActivityBarItem[] = [
      { id: "explorer", iconName: "database", tooltip: "Database Explorer" },
      { id: "ai", iconName: "sparkle", tooltip: "AI Assistant" },
      { id: "search", iconName: "search", tooltip: "Search" },
      { id: "history", iconName: "history", tooltip: "Query History" },
      { id: "extensions", iconName: "extensions", tooltip: "Extensions" },
    ];
    this.activityBar = new ActivityBar({
      items: activityBarItems,
      bottomItems: [{ id: "settings", iconName: "settings-gear", tooltip: "Settings" }],
      activeIds: ["explorer"],
      onSelect: (id) => this.onActivitySelect(id),
    });
    body.appendChild(this.activityBar.el);

    this.sidebar = new Sidebar({
      onConnectionChange: (index) => this.selectConnection(index),
      onToggleExpand: (path) => this.toggleExpand(path),
      onOpenTable: (table) => this.openTable(table, true),
      onCompareSchema: (table) => this.openSchemaDiffTab(table),
    });
    body.appendChild(this.sidebar.el);

    this.workspace = new Workspace(actions);
    body.appendChild(this.workspace.el);

    this.aiPanel = new AiPanel({
      messages: this.state.ai.messages,
      pending: this.state.ai.pending,
      draft: this.state.ai.draft,
      onDraftChange: (value) => this.onAiDraftChange(value),
      onSend: () => this.sendAiMessage(),
      onChipSelect: (chip) => this.onAiChipSelect(chip),
    });
    this.aiPanel.el.style.display = "none";
    body.appendChild(this.aiPanel.el);

    shell.appendChild(body);

    this.statusBar = new StatusBar(this.statusBarOptions());
    shell.appendChild(this.statusBar.el);

    this.overlayHost = document.createElement("div");
    this.overlayHost.className = "app-shell__overlay-host";
    shell.appendChild(this.overlayHost);

    this.toastHost = new ToastHost();
    shell.appendChild(this.toastHost.el);

    this.root.appendChild(shell);

    this.installGlobalShortcuts();
    this.installMenuBridge();
    this.render();
  }

  // ── Rendering ──────────────────────────────────────────────────────

  private render() {
    this.sidebar.render(this.state);
    this.workspace.render(this.state);
    this.statusBar.update(this.statusBarOptions());

    const activeTab = this.activeTab();
    const crumb =
      activeTab && activeTab.kind === "query"
        ? activeTab.table ?? "query"
        : activeTab
          ? activeTab.title
          : "query";
    this.commandCenter.update({
      backEnabled: this.state.navIndex > 0,
      forwardEnabled: this.state.navIndex < this.state.navHistory.length - 1,
      breadcrumb: `${this.state.connections[this.state.activeConnectionIndex].name} / ${crumb}`,
    });

    const activeIds: string[] = [];
    if (this.sidebarVisible) activeIds.push("explorer");
    if (this.state.ai.open) activeIds.push("ai");
    this.activityBar.update({ activeIds });

    this.aiPanel.el.style.display = this.state.ai.open ? "" : "none";
    this.aiPanel.update({
      messages: this.state.ai.messages,
      pending: this.state.ai.pending,
      draft: this.state.ai.draft,
    });

    this.renderDialog();
    this.renderPalette();
    this.renderExportWizard();
    this.renderSettingsDialog();
  }

  private activeTab(): WorkspaceTab | undefined {
    return this.state.tabs.find((t) => t.id === this.state.activeTabId);
  }

  private statusBarOptions() {
    const tab = this.activeTab();
    const queryTab = tab?.kind === "query" ? tab : undefined;
    const conn = this.state.connections[this.state.activeConnectionIndex];
    return {
      connectionName: conn.name,
      isQueryTab: queryTab !== undefined,
      rowCount: queryTab?.results?.rows.length ?? 0,
      queryMs: queryTab?.queryMs ?? 0,
      line: this.state.cursorLine + 1,
      col: this.state.cursorCol + 1,
      ssl: conn.ssl,
    };
  }

  private log(message: string) {
    this.state.logLines.push(message);
    if (this.state.logLines.length > 200) this.state.logLines.shift();
  }

  private toast(message: string, tone: "info" | "success" | "danger" = "info") {
    this.toastHost.show({ message, tone });
  }

  // ── Sidebar / connections ───────────────────────────────────────────

  private selectConnection(index: number) {
    this.state.activeConnectionIndex = index;
    this.render();
  }

  private toggleExpand(path: string) {
    const current = this.state.expandedOverrides.get(path) ?? true;
    this.state.expandedOverrides.set(path, !current);
    this.render();
  }

  private onActivitySelect(id: string) {
    if (id === "explorer") {
      this.toggleSidebarVisibility();
      return;
    }
    if (id === "ai") {
      this.toggleAiPanel();
      return;
    }
    if (id === "settings") {
      this.openSettingsDialog();
      return;
    }
    this.toast(`"${id}" isn't wired up in this reference pass`, "info");
  }

  // ── Tables / tabs ────────────────────────────────────────────────

  private openTable(table: string, runNow: boolean, pushHistory = true) {
    const existing = this.state.tabs.find((t): t is QueryTab => t.kind === "query" && t.table === table);
    let tab: QueryTab;
    if (existing) {
      tab = existing;
    } else {
      tab = makeQueryTab(table);
      this.state.tabs.push(tab);
    }
    this.state.activeTabId = tab.id;
    this.state.activeTable = table;

    if (pushHistory) {
      this.state.navHistory = this.state.navHistory.slice(0, this.state.navIndex + 1);
      this.state.navHistory.push(table);
      this.state.navIndex = this.state.navHistory.length - 1;
    }

    if (runNow) this.runQuery(tab, true);
    this.log(`opened ${table}`);
    this.render();
  }

  private navigateBack() {
    if (this.state.navIndex <= 0) return;
    this.state.navIndex -= 1;
    this.openTable(this.state.navHistory[this.state.navIndex], true, false);
  }

  private navigateForward() {
    if (this.state.navIndex >= this.state.navHistory.length - 1) return;
    this.state.navIndex += 1;
    this.openTable(this.state.navHistory[this.state.navIndex], true, false);
  }

  private activateTab(id: string) {
    this.state.activeTabId = id;
    const tab = this.activeTab();
    this.state.activeTable = tab?.kind === "query" ? tab.table : null;
    this.render();
  }

  private closeTab(id: string) {
    const index = this.state.tabs.findIndex((t) => t.id === id);
    if (index === -1) return;
    this.state.tabs.splice(index, 1);
    if (this.state.tabs.length === 0) {
      this.state.tabs.push(makeQueryTab(null));
    }
    if (this.state.activeTabId === id) {
      const next = this.state.tabs[Math.min(index, this.state.tabs.length - 1)];
      this.state.activeTabId = next.id;
      this.state.activeTable = next.kind === "query" ? next.table : null;
    }
    this.render();
  }

  private reorderTab(id: string, toIndex: number) {
    const from = this.state.tabs.findIndex((t) => t.id === id);
    if (from === -1) return;
    const [tab] = this.state.tabs.splice(from, 1);
    this.state.tabs.splice(toIndex, 0, tab);
    this.log(`moved ${tab.title} to position ${toIndex + 1}`);
    this.render();
  }

  private newTab() {
    const tab = makeQueryTab(null);
    this.state.tabs.push(tab);
    this.state.activeTabId = tab.id;
    this.state.activeTable = null;
    this.render();
  }

  // ── New tab kinds ────────────────────────────────────────────────

  private openSchemaDiffTab(table: string) {
    const localConn = this.state.connections[0];
    const compareConn = this.state.connections[1] ?? this.state.connections[0];
    const existing = this.state.tabs.find(
      (t): t is SchemaDiffTab => t.kind === "schema-diff" && t.table === table,
    );
    const tab = existing ?? makeSchemaDiffTab(table, localConn.name, compareConn.name);
    if (!existing) this.state.tabs.push(tab);
    this.state.activeTabId = tab.id;
    this.log(`comparing schema for ${table}`);
    this.render();
  }

  private openErDiagramTab() {
    const existing = this.state.tabs.find((t): t is ErDiagramTab => t.kind === "er-diagram");
    const tab = existing ?? makeErDiagramTab();
    if (!existing) this.state.tabs.push(tab);
    this.state.activeTabId = tab.id;
    this.render();
  }

  private openMultiQueryTab() {
    const tab = makeMultiQueryTab();
    this.state.tabs.push(tab);
    this.state.activeTabId = tab.id;
    this.render();
  }

  private openPerformanceTab() {
    const existing = this.state.tabs.find((t): t is PerformanceTab => t.kind === "performance");
    const tab = existing ?? makePerformanceTab();
    if (!existing) this.state.tabs.push(tab);
    this.state.activeTabId = tab.id;
    this.render();
  }

  // ── Editor ───────────────────────────────────────────────────────

  private onEditorChange(value: string) {
    const tab = this.activeTab();
    if (!tab || tab.kind !== "query") return;
    tab.sql = value;
    tab.modified = true;
    if (this.state.autoRun) this.runQuery(tab, false);
    this.render();
  }

  private onCursorChange(line: number, col: number) {
    this.state.cursorLine = line;
    this.state.cursorCol = col;
    this.statusBar.update(this.statusBarOptions());
  }

  private tableNamedInQuery(sql: string): string | null {
    const lower = sql.toLowerCase();
    for (const conn of this.state.connections) {
      for (const table of conn.tables) {
        if (lower.includes(table)) return table;
      }
    }
    return null;
  }

  private runQuery(tab: QueryTab, announce: boolean) {
    const table = this.tableNamedInQuery(tab.sql) ?? tab.table ?? "users";
    const cols = columnsFor(table);
    const rows = rowsFor(table).slice(0, this.state.settings.rowLimit);
    tab.table = table;
    tab.title = table;
    tab.results = { columns: cols.map((c) => c.name), rows };
    tab.columnWidths = cols.map(() => null);
    tab.selectedRowIndex = rows.length > 0 ? 0 : null;
    tab.queryMs = mockQueryMs(rows.length);
    if (tab.id === this.state.activeTabId) this.state.activeTable = table;
    if (announce) {
      this.log(`ran query on ${table}: ${rows.length} rows in ${tab.queryMs}ms`);
    }
  }

  private onRunQueryClicked() {
    const tab = this.activeTab();
    if (!tab || tab.kind !== "query") return;
    this.runQuery(tab, true);
    this.toast(`Ran query — ${tab.results?.rows.length ?? 0} rows in ${tab.queryMs}ms`, "success");
    this.render();
  }

  private onSave() {
    const tab = this.activeTab();
    if (!tab || tab.kind !== "query") return;
    tab.modified = false;
    this.toast(`Saved "${tab.title}"`, "success");
    this.render();
  }

  private toggleAutoRun() {
    this.state.autoRun = !this.state.autoRun;
    this.render();
  }

  private formatSql() {
    const tab = this.activeTab();
    if (!tab || tab.kind !== "query") return;
    const keywords = [
      "select", "from", "where", "order", "by", "limit", "insert", "into", "values",
      "update", "set", "delete", "join", "on", "group", "having", "and", "or", "not", "null", "as",
    ];
    tab.sql = tab.sql
      .split("\n")
      .map((line) =>
        line
          .split(/(\s+)/)
          .map((word) => {
            const bare = word.replace(/;$/, "").toLowerCase();
            return keywords.includes(bare) ? word.toUpperCase() : word;
          })
          .join(""),
      )
      .join("\n");
    this.workspace.syncEditorText(tab.sql);
    this.log("formatted SQL");
    this.toast("Formatted SQL", "info");
    this.render();
  }

  private selectRow(index: number) {
    const tab = this.activeTab();
    if (!tab || tab.kind !== "query") return;
    tab.selectedRowIndex = index;
    this.render();
  }

  private resizeColumn(index: number, width: number) {
    const tab = this.activeTab();
    if (!tab || tab.kind !== "query") return;
    tab.columnWidths[index] = width;
  }

  private toggleBottomPanel() {
    this.state.bottomPanelOpen = !this.state.bottomPanelOpen;
    this.render();
  }

  private selectBottomTab(tab: BottomPanelTab) {
    this.state.bottomPanelTab = tab;
    this.render();
  }

  // ── AI assistant panel ───────────────────────────────────────────

  private toggleAiPanel() {
    this.state.ai.open = !this.state.ai.open;
    this.render();
  }

  private onAiDraftChange(value: string) {
    this.state.ai.draft = value;
    // A lightweight update, not a full `render()`: keeps the Send
    // button's disabled state in sync with every keystroke without
    // re-rendering the rest of the shell on each one.
    this.aiPanel.update({ draft: value });
  }

  private sendAiMessage() {
    const text = this.state.ai.draft.trim();
    if (!text || this.state.ai.pending) return;
    this.state.ai.messages.push(userMessage(text));
    this.state.ai.draft = "";
    this.state.ai.pending = true;
    this.render();
    setTimeout(() => {
      this.state.ai.messages.push(craftReply(text));
      this.state.ai.pending = false;
      this.render();
    }, 700);
  }

  private onAiChipSelect(chip: AiChip) {
    const sql = chipSql(chip);
    const activeTab = this.activeTab();
    if (activeTab && activeTab.kind === "query") {
      // Same mechanism `formatSql` uses: mutate the tab's buffer, then
      // force the editor's DOM text to follow even though the active tab
      // id didn't change (the only thing `Workspace.render`'s tab-switch
      // guard otherwise re-syncs on).
      activeTab.sql = sql;
      activeTab.modified = true;
      this.workspace.syncEditorText(sql);
      if (this.state.autoRun) this.runQuery(activeTab, false);
      this.log(`inserted suggested query into "${activeTab.title}"`);
      this.toast("Inserted into query tab", "info");
    } else {
      // No sensible query tab to land the suggestion in (an ER diagram,
      // schema diff, or performance tab is active, or there's no active
      // tab at all) — open a fresh one seeded with the suggestion, same
      // as any other "run this" action that needs a tab of its own.
      const tab = makeQueryTab(null);
      tab.sql = sql;
      this.state.tabs.push(tab);
      this.state.activeTabId = tab.id;
      this.state.activeTable = null;
      this.log("opened a new query tab with the suggested query");
      this.toast("Opened in a new tab", "info");
    }
    this.render();
  }

  // ── Overlay mutual exclusion ─────────────────────────────────────

  /** `dialogOpen`, `settingsOpen`, and `exportWizard.open` each gate their
   * own modal `Dialog`, but there is only ever one modal surface: every
   * `open*` method below calls this first, so opening any one of the three
   * always closes whichever of the other two was already open instead of
   * stacking a second `.dialog-backdrop` on top. */
  private closeOtherOverlays() {
    this.state.dialogOpen = false;
    this.state.settingsOpen = false;
    if (this.state.exportWizard.open) {
      this.state.exportWizard = { open: false, tabId: null, data: defaultExportWizardData() };
    }
  }

  // ── New Connection dialog ────────────────────────────────────────

  private openNewConnectionDialog() {
    this.closeOtherOverlays();
    this.state.newConn = {
      name: "",
      typeIndex: 1,
      host: "localhost",
      port: 5432,
      user: "",
      password: "",
      ssl: false,
    };
    this.state.dialogOpen = true;
    this.render();
  }

  private renderDialog() {
    if (this.activeDialog) {
      this.activeDialog.destroy();
      this.activeDialog = null;
    }
    if (!this.state.dialogOpen) return;

    const draft = this.state.newConn;
    const fields: FormField[] = [
      { id: "name", label: "Name", kind: { type: "text", value: draft.name, placeholder: "My database" } },
      {
        id: "type",
        label: "Type",
        kind: { type: "radio", options: ["SQLite", "Postgres", "MySQL"], selectedIndex: draft.typeIndex },
      },
      { id: "host", label: "Host", kind: { type: "text", value: draft.host, placeholder: "localhost" } },
      { id: "port", label: "Port", kind: { type: "number", value: draft.port, min: 1, max: 65535 } },
      { id: "user", label: "User", kind: { type: "text", value: draft.user, placeholder: "postgres" } },
      { id: "password", label: "Password", kind: { type: "password", value: draft.password } },
      { id: "ssl", label: "", kind: { type: "checkbox", checked: draft.ssl, checkboxLabel: "Use SSL" } },
    ];

    const form = new Form({
      fields,
      onChange: (id, kind) => {
        if (id === "name" && kind.type === "text") draft.name = kind.value;
        if (id === "host" && kind.type === "text") draft.host = kind.value;
        if (id === "user" && kind.type === "text") draft.user = kind.value;
        if (id === "password" && kind.type === "password") draft.password = kind.value;
        if (id === "port" && kind.type === "number") draft.port = kind.value;
        if (id === "type" && kind.type === "radio") draft.typeIndex = kind.selectedIndex;
        if (id === "ssl" && kind.type === "checkbox") draft.ssl = kind.checked;
      },
    });

    this.activeDialog = new Dialog({
      title: "New Connection",
      body: "Configure a new database connection.",
      buttons: [
        { id: "cancel", label: "Cancel", isCancel: true, onClick: () => this.closeDialog() },
        { id: "connect", label: "Connect", isDefault: true, onClick: () => this.connectNewConnection() },
      ],
      onDismiss: () => this.closeDialog(),
    });
    this.activeDialog.contentSlot.appendChild(form.el);
    this.overlayHost.appendChild(this.activeDialog.el);
    form.focusFirst();
  }

  private closeDialog() {
    this.state.dialogOpen = false;
    this.render();
  }

  private connectNewConnection() {
    const draft = this.state.newConn;
    if (draft.name.trim().length === 0) {
      this.toast("Connection needs a name", "danger");
      return;
    }
    const typeLabels = ["sqlite", "postgres", "mysql"] as const;
    const type = typeLabels[draft.typeIndex] ?? "postgres";
    const userPrefix = draft.user.trim() ? `${draft.user.trim()}@` : "";
    const sslSuffix = draft.ssl ? ", SSL" : "";
    const authSuffix = draft.password ? ", auth" : "";
    const label = `${draft.name.trim()} (${connectionTypeLabel(type)} ${userPrefix}${draft.host}:${draft.port}${sslSuffix}${authSuffix})`;

    const newConnection: ConnectionDef = {
      id: `conn-${this.state.connections.length}`,
      name: label,
      type,
      schema: "public",
      tables: [],
      host: draft.host,
      port: draft.port,
      user: draft.user,
      ssl: draft.ssl,
    };
    this.state.connections.push(newConnection);
    this.state.activeConnectionIndex = this.state.connections.length - 1;
    this.state.dialogOpen = false;
    this.log(`connected: ${label}`);
    this.toast(`Connected: ${label}`, "success");
    this.render();
  }

  // ── Export wizard ────────────────────────────────────────────────

  private openExportWizard(tabId: string) {
    const tab = this.state.tabs.find((t) => t.id === tabId);
    if (!tab || tab.kind !== "query" || !tab.results || tab.results.rows.length === 0) {
      this.toast("Run a query with results first", "info");
      return;
    }
    this.closeOtherOverlays();
    this.state.exportWizard = { open: true, tabId, data: defaultExportWizardData() };
    this.render();
  }

  /** Cancel, Escape, and an outside/backdrop click all route here — the
   * same "nothing to dismiss mid-export" guard `renderExportWizard`'s
   * `onDismiss` already applied inline, now shared with the central
   * Escape handler in `installGlobalShortcuts`. */
  private dismissExportWizard() {
    if (this.state.exportWizard.data.step !== 3) this.closeExportWizard();
  }

  private updateExportWizard(patch: Partial<ExportWizardData>) {
    if (!this.state.exportWizard.open) return;
    this.state.exportWizard = {
      ...this.state.exportWizard,
      data: { ...this.state.exportWizard.data, ...patch },
    };
    this.render();
  }

  private exportWizardNext() {
    this.updateExportWizard({ step: 2 });
  }

  private exportWizardBack() {
    this.updateExportWizard({ step: 1 });
  }

  private exportWizardStart() {
    this.updateExportWizard({ step: 3, progress: 0 });
    this.runExportProgress();
  }

  private runExportProgress() {
    const tick = () => {
      if (!this.state.exportWizard.open) return;
      const next = Math.min(100, this.state.exportWizard.data.progress + 12 + Math.round(Math.random() * 10));
      this.state.exportWizard = {
        ...this.state.exportWizard,
        data: { ...this.state.exportWizard.data, progress: next },
      };
      this.render();
      if (next >= 100) {
        setTimeout(() => this.finishExportWizard(), 300);
      } else {
        setTimeout(tick, 140);
      }
    };
    setTimeout(tick, 140);
  }

  private finishExportWizard() {
    const ew = this.state.exportWizard;
    const tab = this.state.tabs.find((t) => t.id === ew.tabId);
    const rowCount = tab && tab.kind === "query" ? tab.results?.rows.length ?? 0 : 0;
    const tableName = tab && tab.kind === "query" ? tab.table ?? "results" : "results";
    const filename = `${tableName}.${extensionFor(ew.data.format)}`;
    this.state.exportWizard = { open: false, tabId: null, data: defaultExportWizardData() };
    this.log(`exported ${rowCount} rows to ${filename}`);
    this.toast(`Exported ${rowCount} rows to ${filename}`, "success");
    this.render();
  }

  private closeExportWizard() {
    this.state.exportWizard = { open: false, tabId: null, data: defaultExportWizardData() };
    this.render();
  }

  private renderExportWizard() {
    if (this.activeExportDialog) {
      this.activeExportDialog.destroy();
      this.activeExportDialog = null;
    }
    if (this.activeExportWizard) {
      this.activeExportWizard.destroy();
      this.activeExportWizard = null;
    }
    const ew = this.state.exportWizard;
    if (!ew.open) return;

    const tab = this.state.tabs.find((t) => t.id === ew.tabId);
    const rowCount = tab && tab.kind === "query" ? tab.results?.rows.length ?? 0 : 0;
    const tableName = tab && tab.kind === "query" ? tab.table ?? "results" : "results";

    const wizard = new ExportWizard({
      data: ew.data,
      tableName,
      rowCount,
      onChange: (patch) => this.updateExportWizard(patch),
    });
    this.activeExportWizard = wizard;

    let buttons: DialogButtonSpec[];
    if (ew.data.step === 1) {
      buttons = [
        { id: "cancel", label: "Cancel", isCancel: true, onClick: () => this.closeExportWizard() },
        { id: "next", label: "Next", isDefault: true, onClick: () => this.exportWizardNext() },
      ];
    } else if (ew.data.step === 2) {
      buttons = [
        { id: "back", label: "Back", onClick: () => this.exportWizardBack() },
        { id: "export", label: "Export", isDefault: true, onClick: () => this.exportWizardStart() },
      ];
    } else {
      buttons = [
        {
          id: "exporting",
          label: ew.data.progress >= 100 ? "Done" : "Exporting...",
          onClick: () => {},
        },
      ];
    }

    this.activeExportDialog = new Dialog({
      title: "Export results",
      buttons,
      onDismiss: () => this.dismissExportWizard(),
    });
    this.activeExportDialog.contentSlot.appendChild(wizard.el);
    this.overlayHost.appendChild(this.activeExportDialog.el);
  }

  // ── Settings dialog ──────────────────────────────────────────────

  private openSettingsDialog() {
    this.closeOtherOverlays();
    // Fresh draft copy, same convention as `openNewConnectionDialog`
    // resetting `state.newConn`: every control below edits this copy, and
    // real app state is untouched until Save commits it.
    this.state.settingsDraft = { ...this.state.settings };
    this.state.settingsOpen = true;
    this.render();
  }

  /** Cancel, Escape, and an outside/backdrop click (`Dialog`'s own
   * `onDismiss`) all route here: the draft is simply dropped, since
   * nothing ever wrote it back into `state.settings`. */
  private closeSettingsDialog() {
    this.state.settingsOpen = false;
    this.render();
  }

  private saveSettingsDialog() {
    this.state.settings = { ...this.state.settingsDraft };
    this.state.settingsOpen = false;
    this.toast("Settings saved", "success");
    this.render();
  }

  private renderSettingsDialog() {
    if (this.activeSettingsDialog) {
      this.activeSettingsDialog.destroy();
      this.activeSettingsDialog = null;
    }
    if (!this.state.settingsOpen) return;

    const d = this.state.settingsDraft;
    const fields: FormField[] = [
      {
        id: "rowLimit",
        label: "Row limit",
        kind: {
          type: "select",
          value: String(d.rowLimit),
          options: [50, 100, 250, 500, 1000].map((n) => ({ value: String(n), label: `${n} rows` })),
        },
      },
      { id: "autoComplete", label: "Auto-complete", kind: { type: "switch", checked: d.autoComplete } },
      {
        id: "wordWrap",
        label: "Word wrap",
        kind: { type: "checkbox", checked: d.wordWrap, checkboxLabel: "Wrap long lines in the SQL editor" },
      },
      {
        id: "showGutter",
        label: "Line numbers",
        kind: { type: "checkbox", checked: d.showGutter, checkboxLabel: "Show the editor's line-number gutter" },
      },
      {
        id: "connString",
        label: "Connection string",
        kind: {
          type: "textarea",
          value: d.connectionStringTemplate,
          placeholder: "postgres://{user}:{password}@{host}:{port}/{database}",
          rows: 2,
        },
      },
    ];

    // Same convention as the New Connection dialog's form `onChange`: mutate
    // the draft in place and leave it there, with no `this.render()` call,
    // so a keystroke never destroys+rebuilds this Dialog+Form and loses
    // focus/caret position. The native controls (text/number/checkbox/
    // select/textarea) already reflect the user's own input without any
    // help; the one non-native control, the "switch" button, needs its
    // visual state nudged directly — the same kind of targeted DOM patch
    // the AI composer's `needsSync` update uses instead of a full re-render.
    const form = new Form({
      fields,
      onChange: (id, kind) => {
        if (id === "rowLimit" && kind.type === "select") d.rowLimit = Number(kind.value);
        if (id === "autoComplete" && kind.type === "switch") {
          d.autoComplete = kind.checked;
          const switchEl = form.el.querySelector<HTMLButtonElement>("#field-autoComplete");
          if (switchEl) {
            switchEl.classList.toggle("form__switch--on", kind.checked);
            switchEl.setAttribute("aria-checked", String(kind.checked));
          }
        }
        if (id === "wordWrap" && kind.type === "checkbox") d.wordWrap = kind.checked;
        if (id === "showGutter" && kind.type === "checkbox") d.showGutter = kind.checked;
        if (id === "connString" && kind.type === "textarea") d.connectionStringTemplate = kind.value;
      },
    });

    this.activeSettingsDialog = new Dialog({
      title: "Settings",
      body: "Changes take effect when you save.",
      buttons: [
        { id: "cancel", label: "Cancel", isCancel: true, onClick: () => this.closeSettingsDialog() },
        { id: "save", label: "Save", isDefault: true, onClick: () => this.saveSettingsDialog() },
      ],
      onDismiss: () => this.closeSettingsDialog(),
    });
    this.activeSettingsDialog.contentSlot.appendChild(form.el);
    this.overlayHost.appendChild(this.activeSettingsDialog.el);
  }

  // ── Palette (Ctrl+K) ─────────────────────────────────────────────

  private openPalette() {
    this.state.paletteOpen = true;
    this.render();
  }

  /** The table "Compare schema..." should diff when invoked with no more
   * specific context (the palette, not a table's own right-click menu,
   * which already knows exactly which table it was opened on): the
   * active query tab's table when there is one, else a sensible
   * default. */
  private activeTableContext(): string {
    const tab = this.activeTab();
    if (tab && tab.kind === "query" && tab.table) return tab.table;
    return "users";
  }

  private paletteItems(): PaletteItem[] {
    const items: PaletteItem[] = [
      { id: "run", label: "Run query", detail: "⌃⏎" },
      { id: "format", label: "Format SQL" },
      { id: "new-connection", label: "New connection", detail: "⌃N" },
      { id: "compare-schema", label: "Compare schema...", detail: this.activeTableContext() },
      { id: "er-diagram", label: "Open ER diagram" },
      { id: "multi-query", label: "New Query (multi-statement)" },
      { id: "performance", label: "Open Performance tab" },
      { id: "export", label: "Export results..." },
      { id: "toggle-ai", label: "Toggle AI Assistant" },
      { id: "open-terminal", label: "Open Terminal" },
    ];
    for (const conn of this.state.connections) {
      for (const table of conn.tables) {
        items.push({ id: `table:${table}`, label: table, detail: "table" });
      }
    }
    return items;
  }

  private renderPalette() {
    if (this.activePalette) {
      this.activePalette.destroy();
      this.activePalette = null;
    }
    if (!this.state.paletteOpen) return;

    this.activePalette = new Palette({
      title: "Go to anywhere",
      items: this.paletteItems(),
      onSelect: (item) => this.runPaletteAction(item),
      onDismiss: () => this.closePalette(),
    });
    this.overlayHost.appendChild(this.activePalette.el);
    this.activePalette.focus();
  }

  private closePalette() {
    this.state.paletteOpen = false;
    this.render();
  }

  private runPaletteAction(item: PaletteItem) {
    if (item.id === "run") this.onRunQueryClicked();
    else if (item.id === "format") this.formatSql();
    else if (item.id === "new-connection") this.openNewConnectionDialog();
    else if (item.id === "compare-schema") this.openSchemaDiffTab(this.activeTableContext());
    else if (item.id === "er-diagram") this.openErDiagramTab();
    else if (item.id === "multi-query") this.openMultiQueryTab();
    else if (item.id === "performance") this.openPerformanceTab();
    else if (item.id === "export") {
      const tab = this.activeTab();
      if (tab) this.openExportWizard(tab.id);
    } else if (item.id === "toggle-ai") this.toggleAiPanel();
    else if (item.id === "open-terminal") {
      this.state.bottomPanelOpen = true;
      this.state.bottomPanelTab = "terminal";
    } else if (item.id.startsWith("table:")) this.openTable(item.id.slice(6), true);
    this.state.paletteOpen = false;
    this.render();
  }

  // ── Keyboard shortcuts + menu bridge ────────────────────────────

  private installGlobalShortcuts() {
    window.addEventListener("keydown", (e) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        this.state.paletteOpen ? this.closePalette() : this.openPalette();
      } else if (mod && e.key.toLowerCase() === "s") {
        e.preventDefault();
        this.onSave();
      } else if (mod && e.key.toLowerCase() === "n") {
        e.preventDefault();
        this.openNewConnectionDialog();
      } else if (mod && e.key.toLowerCase() === "t") {
        e.preventDefault();
        this.newTab();
      } else if (e.key === "Escape") {
        // Central dismissal logic for every modal surface — the only
        // place Escape is handled; `Dialog` itself no longer has its own
        // document-level keydown listener, so there is exactly one
        // decision about which overlay (if any) is open and should close.
        if (this.state.paletteOpen) this.closePalette();
        else if (this.state.dialogOpen) this.closeDialog();
        else if (this.state.settingsOpen) this.closeSettingsDialog();
        else if (this.state.exportWizard.open) this.dismissExportWizard();
      }
    });
  }

  private installMenuBridge() {
    const api = (window as unknown as { api?: { onMenuCommand?: (cb: (cmd: string) => void) => void } })
      .api;
    api?.onMenuCommand?.((command) => {
      switch (command) {
        case "new-query":
          this.newTab();
          break;
        case "save":
          this.onSave();
          break;
        case "close-tab":
          this.closeTab(this.state.activeTabId);
          break;
        case "run-query":
          this.onRunQueryClicked();
          break;
        case "format-sql":
          this.formatSql();
          break;
        case "new-connection":
          this.openNewConnectionDialog();
          break;
        case "command-palette":
          this.openPalette();
          break;
        case "toggle-sidebar":
          this.toggleSidebarVisibility();
          break;
        case "toggle-output":
          this.toggleBottomPanel();
          break;
        case "toggle-ai":
          this.toggleAiPanel();
          break;
        case "open-terminal":
          this.state.bottomPanelOpen = true;
          this.state.bottomPanelTab = "terminal";
          this.render();
          break;
        case "documentation":
          this.toast("Documentation isn't included in this visual reference build.", "info");
          break;
        default:
          break;
      }
    });
  }

  private toggleSidebarVisibility() {
    this.sidebarVisible = !this.sidebarVisible;
    this.sidebar.el.style.display = this.sidebarVisible ? "" : "none";
    this.render();
  }
}

function boot() {
  const root = document.getElementById("app");
  if (!root) throw new Error("#app root element not found");
  new App(root);
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", boot);
} else {
  boot();
}
