import "./workspace.css";
import { TabBar } from "../widgets/tab-bar";
import { Toolbar, ToolbarItem } from "../widgets/toolbar";
import { Split } from "../widgets/split";
import { SqlEditor } from "../widgets/text-input";
import { DataTable, DataTableColumn } from "../widgets/data-table";
import { columnsFor } from "../mock/schema";
import { BottomPanel } from "./bottom-panel";
import { SchemaDiffView } from "../views/schema-diff-view";
import { ErDiagramView } from "../views/er-diagram-view";
import { MultiQueryView } from "../views/multi-query-view";
import { PerformanceView } from "../views/performance-view";
import type { AppState, AppActions, WorkspaceTab, QueryTab } from "../app";

interface CachedView {
  kind: WorkspaceTab["kind"];
  el: HTMLElement;
  destroy?: () => void;
}

/** The main content area: query tab strip, toolbar, a vertical `Split`
 * pairing the SQL editor with a horizontal `Split` of the results table
 * and its column-info side panel, plus a collapsible output drawer at
 * the bottom. Stands in for the quadraui port's `Workspace` + `Toolbar`
 * + `Split` + `DataTable` composition.
 *
 * Non-query tab kinds (schema diff, ER diagram, multi-result, perf)
 * each get their own view, mounted into `extraHost` instead of the
 * query split. One instance per tab id is cached across renders —
 * `Workspace.render` is called on essentially every app state change,
 * not just when that tab is active, so rebuilding the view every time
 * would silently reset its own state (ER diagram pan/zoom, the perf
 * chart's run history, a multi-query split's ratios). */
export class Workspace {
  readonly el: HTMLElement;
  private tabBar: TabBar;
  private toolbar: Toolbar;
  private toolbarHost: HTMLElement;
  private mainSplit: Split;
  private resultsSplit: Split;
  private editor: SqlEditor;
  private table: DataTable;
  private infoPanel: HTMLElement;
  private extraHost: HTMLElement;
  private bottomPanel: BottomPanel;
  private actions: AppActions;
  private editorTabId: string | null = null;
  private tabViews: Map<string, CachedView> = new Map();

  constructor(actions: AppActions) {
    this.actions = actions;
    this.el = document.createElement("div");
    this.el.className = "workspace";

    const tabBarHost = document.createElement("div");
    tabBarHost.className = "workspace__tabbar-host";
    this.tabBar = new TabBar({
      tabs: [],
      activeId: "",
      onActivate: actions.onActivateTab,
      onClose: actions.onCloseTab,
      onReorder: actions.onReorderTab,
      onNewTab: actions.onNewTab,
    });
    tabBarHost.appendChild(this.tabBar.el);
    this.el.appendChild(tabBarHost);

    this.toolbarHost = document.createElement("div");
    this.toolbarHost.className = "workspace__toolbar-host";
    this.toolbar = new Toolbar([]);
    this.toolbarHost.appendChild(this.toolbar.el);
    this.el.appendChild(this.toolbarHost);

    const body = document.createElement("div");
    body.className = "workspace__body";

    this.mainSplit = new Split({
      direction: "vertical",
      ratio: 0.45,
      firstMinPx: 80,
      secondMinPx: 120,
      onRatioChange: actions.onMainSplitRatioChange,
    });

    this.editor = new SqlEditor({
      value: "",
      placeholder: "-- type a SQL query",
      onChange: actions.onEditorChange,
      onCursorChange: actions.onCursorChange,
      onRunShortcut: actions.onRunQuery,
    });
    this.mainSplit.firstPane.appendChild(this.editor.el);

    this.resultsSplit = new Split({
      direction: "horizontal",
      ratio: 0.74,
      firstMinPx: 160,
      secondMinPx: 140,
      onRatioChange: actions.onResultsSplitRatioChange,
    });

    this.table = new DataTable({
      columns: [],
      rows: [],
      selectedIndex: null,
      onSelect: actions.onSelectRow,
      onColumnResize: actions.onColumnResize,
    });
    this.resultsSplit.firstPane.appendChild(this.table.el);

    this.infoPanel = document.createElement("div");
    this.infoPanel.className = "workspace__info-panel";
    this.resultsSplit.secondPane.appendChild(this.infoPanel);

    this.mainSplit.secondPane.appendChild(this.resultsSplit.el);

    body.appendChild(this.mainSplit.el);

    this.extraHost = document.createElement("div");
    this.extraHost.className = "workspace__extra-host";
    this.extraHost.style.display = "none";
    body.appendChild(this.extraHost);

    this.el.appendChild(body);

    this.bottomPanel = new BottomPanel({
      open: false,
      activeTab: "output",
      lines: [],
      onToggle: actions.onToggleBottomPanel,
      onSelectTab: actions.onSelectBottomTab,
    });
    this.el.appendChild(this.bottomPanel.el);
  }

  render(state: AppState) {
    const activeTab = state.tabs.find((t) => t.id === state.activeTabId) ?? state.tabs[0];
    this.pruneTabViews(new Set(state.tabs.map((t) => t.id)));

    this.tabBar.update({
      tabs: state.tabs.map((t) => ({
        id: t.id,
        title: t.title,
        modified: t.kind === "query" && t.modified,
      })),
      activeId: state.activeTabId,
    });

    const isQuery = activeTab?.kind === "query";
    this.toolbarHost.classList.toggle("workspace__toolbar-host--hidden", !isQuery);
    this.mainSplit.el.style.display = isQuery ? "" : "none";
    this.extraHost.style.display = isQuery ? "none" : "";

    if (isQuery && activeTab) {
      this.renderQuery(state, activeTab as QueryTab);
    } else if (activeTab) {
      const viewEl = this.getOrCreateTabView(activeTab);
      if (this.extraHost.firstElementChild !== viewEl) this.extraHost.replaceChildren(viewEl);
    }

    this.editor.setWordWrap(state.settings.wordWrap);
    this.editor.setGutterVisible(state.settings.showGutter);

    this.bottomPanel.update({
      open: state.bottomPanelOpen,
      activeTab: state.bottomPanelTab,
      lines: state.logLines,
    });
  }

  focusEditor() {
    this.editor.focus();
  }

  /** Forces the editor's DOM buffer to match `value` even when the
   * active tab id hasn't changed — used after a programmatic edit
   * (Format SQL) that didn't come from the textarea's own `input`
   * event, which `render()`'s tab-switch guard would otherwise skip. */
  syncEditorText(value: string) {
    this.editor.setValue(value);
  }

  private renderQuery(state: AppState, activeTab: QueryTab) {
    this.toolbar.update(this.buildToolbarItems(state, activeTab));
    this.mainSplit.setRatio(state.mainSplitRatio);
    this.resultsSplit.setRatio(state.resultsSplitRatio);

    if (this.editorTabId !== activeTab.id) {
      // Switching tabs replaces the editor's buffer outright.
      this.editor.setValue(activeTab.sql);
      this.editorTabId = activeTab.id;
    }

    const results = activeTab.results;
    const columns: DataTableColumn[] = (results?.columns ?? []).map((title, i) => ({
      title,
      widthOverride: activeTab.columnWidths[i] ?? null,
      flexBasis: 1,
    }));
    this.table.update({
      columns,
      rows: results?.rows ?? [],
      selectedIndex: activeTab.selectedRowIndex ?? null,
    });

    this.renderInfoPanel(activeTab.table);
  }

  private getOrCreateTabView(tab: WorkspaceTab): HTMLElement {
    const cached = this.tabViews.get(tab.id);
    if (cached && cached.kind === tab.kind) return cached.el;
    if (cached?.destroy) cached.destroy();

    let el: HTMLElement;
    let destroy: (() => void) | undefined;

    if (tab.kind === "schema-diff") {
      const view = new SchemaDiffView({
        table: tab.table,
        leftLabel: tab.leftLabel,
        rightLabel: tab.rightLabel,
      });
      el = view.el;
    } else if (tab.kind === "er-diagram") {
      const view = new ErDiagramView();
      el = view.el;
      destroy = () => view.destroy();
    } else if (tab.kind === "multi-query") {
      const view = new MultiQueryView(tab.sql, tab.resultSets);
      el = view.el;
    } else {
      const view = new PerformanceView();
      el = view.el;
      destroy = () => view.destroy();
    }

    this.tabViews.set(tab.id, { kind: tab.kind, el, destroy });
    return el;
  }

  private pruneTabViews(currentIds: Set<string>) {
    for (const [id, cached] of this.tabViews) {
      if (!currentIds.has(id)) {
        cached.destroy?.();
        this.tabViews.delete(id);
      }
    }
  }

  private renderInfoPanel(table: string | null) {
    const cols = table ? columnsFor(table) : [];
    this.infoPanel.innerHTML = `
      <div class="workspace__info-header">COLUMNS</div>
      <div class="workspace__info-rows">
        ${cols
          .map(
            (c) =>
              `<div class="workspace__info-row"><span class="workspace__info-name">${c.name}</span><span class="workspace__info-type">${c.type}</span></div>`,
          )
          .join("")}
      </div>
    `;
  }

  private buildToolbarItems(state: AppState, activeTab: QueryTab): ToolbarItem[] {
    return [
      {
        kind: "group",
        items: [
          {
            id: "toolbar:save",
            label: "Save",
            variant: "secondary",
            onClick: this.actions.onSave,
          },
          {
            id: "toolbar:run",
            label: "Run",
            iconName: "play",
            variant: "primary",
            onClick: this.actions.onRunQuery,
          },
          {
            id: "toolbar:autorun",
            label: "Auto-run",
            variant: "secondary",
            active: state.autoRun,
            onClick: this.actions.onToggleAutoRun,
          },
          {
            id: "toolbar:format",
            label: "Format",
            variant: "secondary",
            onClick: this.actions.onFormatSql,
          },
        ],
      },
      { kind: "separator" },
      {
        kind: "action",
        plain: true,
        action: {
          id: "toolbar:new-connection",
          label: "New Conn",
          onClick: this.actions.onOpenNewConnectionDialog,
        },
      },
      {
        kind: "action",
        plain: true,
        action: {
          id: "toolbar:export",
          label: "Export",
          iconName: "download",
          onClick: () => this.actions.onOpenExportWizard(activeTab.id),
        },
      },
    ];
  }
}
