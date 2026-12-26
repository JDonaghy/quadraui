import "./sidebar.css";
import { ComboBox } from "../widgets/combo-box";
import { Tree, TreeRow } from "../widgets/tree";
import { showContextMenu } from "../widgets/context-menu";
import { icon } from "../icons";
import { connectionTypeLabel, ConnectionDef } from "../mock/connections";
import type { AppState } from "../app";

export interface SidebarCallbacks {
  onConnectionChange: (index: number) => void;
  onToggleExpand: (path: string) => void;
  onOpenTable: (table: string) => void;
  onCompareSchema: (table: string) => void;
}

type ViewMode = "tree" | "grid";

/** The sidebar panel: an active-connection `ComboBox` header strip
 * above either a tree ("CONNECTIONS") of connections → schema → tables,
 * or a card-grid view of the same connections — toggled by the
 * list/grid control next to the section label. The view-mode toggle is
 * UI state the sidebar owns for itself, the same way `ComboBox` owns
 * its own open/closed state, rather than something `AppState` tracks. */
export class Sidebar {
  readonly el: HTMLElement;
  private comboBox: ComboBox;
  private tree: Tree;
  private connectionsHost: HTMLElement;
  private viewToggle: HTMLElement;
  private cb: SidebarCallbacks;
  private viewMode: ViewMode = "tree";
  private lastState: AppState | null = null;

  constructor(cb: SidebarCallbacks) {
    this.cb = cb;
    this.el = document.createElement("div");
    this.el.className = "sidebar";

    const title = document.createElement("div");
    title.className = "sidebar__title";
    title.textContent = "EXPLORER";
    this.el.appendChild(title);

    const comboHost = document.createElement("div");
    comboHost.className = "sidebar__combo-host";
    this.comboBox = new ComboBox({
      options: [],
      value: "",
      onChange: (_value, index) => this.cb.onConnectionChange(index),
    });
    comboHost.appendChild(this.comboBox.el);
    this.el.appendChild(comboHost);

    const divider = document.createElement("div");
    divider.className = "sidebar__divider";
    this.el.appendChild(divider);

    const sectionRow = document.createElement("div");
    sectionRow.className = "sidebar__section-row";
    const sectionLabel = document.createElement("div");
    sectionLabel.className = "sidebar__section-label";
    sectionLabel.textContent = "CONNECTIONS";
    sectionRow.appendChild(sectionLabel);

    this.viewToggle = document.createElement("div");
    this.viewToggle.className = "sidebar__view-toggle";
    sectionRow.appendChild(this.viewToggle);
    this.el.appendChild(sectionRow);

    this.connectionsHost = document.createElement("div");
    this.connectionsHost.className = "sidebar__connections-host";
    this.el.appendChild(this.connectionsHost);

    this.tree = new Tree({
      rows: [],
      onToggle: (path) => this.cb.onToggleExpand(path),
      onActivate: (row) => this.cb.onOpenTable(row.label.replace(/ \*$/, "")),
      onContextMenu: (row, x, y) => {
        if (row.expandable) return;
        showContextMenu(x, y, [
          {
            id: "compare-schema",
            label: "Compare schema...",
            iconName: "format",
            onSelect: () => this.cb.onCompareSchema(row.label),
          },
        ]);
      },
    });
    this.connectionsHost.appendChild(this.tree.el);

    this.renderViewToggle();
  }

  render(state: AppState) {
    this.lastState = state;
    const connections = state.connections;

    this.comboBox.update({
      options: connections.map((c) => c.name),
      value: connections[state.activeConnectionIndex]?.name ?? "",
    });

    if (this.viewMode === "tree") {
      this.renderTree(state, connections);
    } else {
      this.renderGrid(state, connections);
    }
  }

  private renderViewToggle() {
    this.viewToggle.innerHTML = "";
    const modes: { mode: ViewMode; iconName: Parameters<typeof icon>[0]; tooltip: string }[] = [
      { mode: "tree", iconName: "list", tooltip: "List view" },
      { mode: "grid", iconName: "grid", tooltip: "Grid view" },
    ];
    for (const m of modes) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "sidebar__view-btn";
      btn.classList.toggle("sidebar__view-btn--active", this.viewMode === m.mode);
      btn.title = m.tooltip;
      btn.innerHTML = icon(m.iconName, "svg-icon svg-icon--sm");
      btn.addEventListener("click", () => {
        this.viewMode = m.mode;
        this.connectionsHost.classList.toggle("sidebar__connections-host--grid", m.mode === "grid");
        this.renderViewToggle();
        if (this.lastState) this.render(this.lastState);
      });
      this.viewToggle.appendChild(btn);
    }
  }

  private renderTree(state: AppState, connections: ConnectionDef[]) {
    if (this.tree.el.parentElement !== this.connectionsHost) {
      this.connectionsHost.innerHTML = "";
      this.connectionsHost.appendChild(this.tree.el);
    }
    const isExpanded = (path: string) => state.expandedOverrides.get(path) ?? true;

    const rows: TreeRow[] = [];
    connections.forEach((conn, connIndex) => {
      const connPath = conn.id;
      const connExpanded = isExpanded(connPath);
      rows.push({
        path: connPath,
        depth: 0,
        label: conn.name,
        iconName: "database",
        expandable: true,
        expanded: connExpanded,
        isHeader: true,
      });
      if (!connExpanded) return;

      const schemaPath = `${connPath}.${conn.schema}`;
      const schemaExpanded = isExpanded(schemaPath);
      rows.push({
        path: schemaPath,
        depth: 1,
        label: conn.schema,
        iconName: "folder",
        expandable: true,
        expanded: schemaExpanded,
      });
      if (!schemaExpanded) return;

      conn.tables.forEach((table) => {
        rows.push({
          path: `${schemaPath}.${table}`,
          depth: 2,
          label: table,
          iconName: "table",
          expandable: false,
          active: state.activeTable === table && connIndex === state.activeConnectionIndex,
        });
      });
    });

    this.tree.update({ rows });
  }

  private renderGrid(state: AppState, connections: ConnectionDef[]) {
    this.connectionsHost.innerHTML = "";
    const grid = document.createElement("div");
    grid.className = "connections-grid";
    connections.forEach((conn, index) => {
      const card = document.createElement("button");
      card.type = "button";
      card.className = "connection-card";
      card.classList.toggle("connection-card--active", index === state.activeConnectionIndex);
      card.innerHTML = `
        <div class="connection-card__icon">${icon("database", "svg-icon")}</div>
        <div class="connection-card__name">${escapeHtml(conn.name)}</div>
        <div class="connection-card__type">${connectionTypeLabel(conn.type)}</div>
        <div class="connection-card__stat">${conn.tables.length} table${conn.tables.length === 1 ? "" : "s"} · ${
          conn.ssl ? "SSL" : "No SSL"
        }</div>
      `;
      card.addEventListener("click", () => this.cb.onConnectionChange(index));
      grid.appendChild(card);
    });
    this.connectionsHost.appendChild(grid);
  }
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
