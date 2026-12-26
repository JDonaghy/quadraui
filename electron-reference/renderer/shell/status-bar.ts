import "./status-bar.css";
import { icon } from "../icons";

export interface StatusBarOptions {
  connectionName: string;
  /** Whether the active tab is a query tab — the row count, query time,
   * and cursor position on the right are all query-editor concepts, so
   * they're only meaningful (and only shown) for that tab kind. */
  isQueryTab: boolean;
  rowCount: number;
  queryMs: number;
  line: number;
  col: number;
  ssl: boolean;
}

/** Stands in for quadraui's `StatusBar` primitive: connection name on
 * the left, row count / query time / cursor position on the right —
 * the right-hand segment only for a query tab, since those fields have
 * no meaning for an ER diagram, schema diff, multi-query, or
 * performance tab. */
export class StatusBar {
  readonly el: HTMLElement;

  constructor(opts: StatusBarOptions) {
    this.el = document.createElement("div");
    this.el.className = "status-bar";
    this.update(opts);
  }

  update(opts: StatusBarOptions) {
    this.el.innerHTML = `
      <div class="status-bar__left">
        ${icon("database", "svg-icon svg-icon--sm")}
        <span>${escapeHtml(opts.connectionName)}</span>
        ${opts.ssl ? icon("ssl-lock", "svg-icon svg-icon--sm status-bar__ssl") : ""}
      </div>
      <div class="status-bar__right">
        ${
          opts.isQueryTab
            ? `<span>${opts.rowCount} rows</span>
        <span class="status-bar__sep">|</span>
        <span>${opts.queryMs}ms</span>
        <span class="status-bar__sep">|</span>
        <span>Ln ${opts.line}, Col ${opts.col}</span>`
            : ""
        }
      </div>
    `;
  }
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
