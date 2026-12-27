import "./multi-query-view.css";
import { Split } from "../widgets/split";
import { DataTable, DataTableColumn } from "../widgets/data-table";
import { ResultSetDef } from "../mock/multi-query";

/** A new tab kind: several independent result sets from one
 * multi-statement query, stacked vertically — each its own mini
 * `DataTable`, each independently resizable via the same `Split`
 * primitive the main workspace uses between editor and results. Three
 * panes means two nested two-way splits, not a new N-way primitive. */
export class MultiQueryView {
  readonly el: HTMLElement;

  constructor(sql: string, resultSets: ResultSetDef[]) {
    this.el = document.createElement("div");
    this.el.className = "multi-query";
    this.el.appendChild(this.buildSqlHeader(sql));

    if (resultSets.length === 0) return;
    if (resultSets.length === 1) {
      this.el.appendChild(this.buildPane(resultSets[0]));
      return;
    }

    const outer = new Split({
      direction: "vertical",
      ratio: 1 / resultSets.length,
      firstMinPx: 80,
      secondMinPx: 120,
      onRatioChange: () => {},
    });
    outer.firstPane.appendChild(this.buildPane(resultSets[0]));

    if (resultSets.length === 2) {
      outer.secondPane.appendChild(this.buildPane(resultSets[1]));
    } else {
      const inner = new Split({
        direction: "vertical",
        ratio: 0.5,
        firstMinPx: 80,
        secondMinPx: 80,
        onRatioChange: () => {},
      });
      inner.firstPane.appendChild(this.buildPane(resultSets[1]));
      inner.secondPane.appendChild(this.buildPane(resultSets[2]));
      outer.secondPane.appendChild(inner.el);
    }

    this.el.appendChild(outer.el);
  }

  /** A compact, read-only strip showing the statement that produced
   * every result set below it — unlike a normal query tab, this tab
   * kind has no editor pane of its own, so without this the three
   * stacked tables would show up with no indication of what query ran. */
  private buildSqlHeader(sql: string): HTMLElement {
    const header = document.createElement("div");
    header.className = "multi-query__sql";
    header.textContent = sql;
    return header;
  }

  private buildPane(set: ResultSetDef): HTMLElement {
    const pane = document.createElement("div");
    pane.className = "multi-query__pane";

    const label = document.createElement("div");
    label.className = "multi-query__pane-label";
    label.textContent = `${set.label} · ${set.rows.length} row${set.rows.length === 1 ? "" : "s"}`;
    pane.appendChild(label);

    const tableHost = document.createElement("div");
    tableHost.className = "multi-query__pane-table";
    const columns: DataTableColumn[] = set.columns.map((title) => ({
      title,
      widthOverride: null,
      flexBasis: 1,
    }));
    const table = new DataTable({
      columns,
      rows: set.rows,
      selectedIndex: null,
      onSelect: () => {},
      onColumnResize: () => {},
    });
    tableHost.appendChild(table.el);
    pane.appendChild(tableHost);

    return pane;
  }
}
