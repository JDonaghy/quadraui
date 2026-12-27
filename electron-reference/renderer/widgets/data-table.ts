import "./data-table.css";

/** Stands in for quadraui's `DataTable` primitive: a bordered, striped
 * grid with independently resizable columns (dragging one column's
 * divider never reflows the others — each column keeps an explicit
 * pixel width once touched) and single-row selection. */
export interface DataTableColumn {
  title: string;
  /** `null` until the user drags this column's own divider; once set it
   * is an explicit pixel width that no longer rebalances with the rest. */
  widthOverride: number | null;
  flexBasis: number;
}

export interface DataTableOptions {
  columns: DataTableColumn[];
  rows: string[][];
  selectedIndex: number | null;
  onSelect: (index: number) => void;
  onColumnResize: (index: number, width: number) => void;
}

const MIN_COLUMN_WIDTH = 64;
const DEFAULT_COLUMN_WIDTH = 160;

export class DataTable {
  readonly el: HTMLElement;
  private opts: DataTableOptions;
  private scrollEl!: HTMLElement;
  private headerEl!: HTMLElement;

  constructor(opts: DataTableOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "data-table";
    this.render();
  }

  update(opts: Partial<DataTableOptions>) {
    this.opts = { ...this.opts, ...opts };
    this.render();
  }

  private columnWidth(col: DataTableColumn): number {
    return col.widthOverride ?? DEFAULT_COLUMN_WIDTH * col.flexBasis;
  }

  private render() {
    const scrollTop = this.scrollEl?.scrollTop ?? 0;
    this.el.innerHTML = "";

    const widths = this.opts.columns.map((c) => this.columnWidth(c));
    const totalWidth = widths.reduce((a, b) => a + b, 0);

    const table = document.createElement("div");
    table.className = "data-table__inner";
    table.style.width = `${Math.max(totalWidth, 1)}px`;

    this.headerEl = document.createElement("div");
    this.headerEl.className = "data-table__header";
    this.opts.columns.forEach((col, i) => {
      const cell = document.createElement("div");
      cell.className = "data-table__header-cell";
      cell.style.width = `${widths[i]}px`;
      const label = document.createElement("span");
      label.className = "data-table__header-label";
      label.textContent = col.title;
      cell.appendChild(label);

      // Every column gets a resize handle, including the last.
      const handle = document.createElement("div");
      handle.className = "data-table__resize-handle";
      handle.addEventListener("mousedown", (e) => this.beginResize(e, i));
      cell.appendChild(handle);
      this.headerEl.appendChild(cell);
    });
    table.appendChild(this.headerEl);

    const body = document.createElement("div");
    body.className = "data-table__body";
    this.opts.rows.forEach((row, rowIndex) => {
      const rowEl = document.createElement("div");
      rowEl.className = "data-table__row";
      if (rowIndex % 2 === 1) rowEl.classList.add("data-table__row--odd");
      if (rowIndex === this.opts.selectedIndex) rowEl.classList.add("data-table__row--selected");
      row.forEach((cellText, colIndex) => {
        const cell = document.createElement("div");
        cell.className = "data-table__cell";
        cell.style.width = `${widths[colIndex] ?? DEFAULT_COLUMN_WIDTH}px`;
        cell.textContent = cellText;
        rowEl.appendChild(cell);
      });
      rowEl.addEventListener("click", () => this.opts.onSelect(rowIndex));
      body.appendChild(rowEl);
    });
    table.appendChild(body);

    this.scrollEl = document.createElement("div");
    this.scrollEl.className = "data-table__scroll";
    this.scrollEl.appendChild(table);
    this.el.appendChild(this.scrollEl);
    this.scrollEl.scrollTop = scrollTop;
  }

  private beginResize(e: MouseEvent, index: number) {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    const startWidth = this.columnWidth(this.opts.columns[index]);
    document.body.classList.add("col-resize-cursor");

    const onMove = (ev: MouseEvent) => {
      const delta = ev.clientX - startX;
      const next = Math.max(MIN_COLUMN_WIDTH, startWidth + delta);
      this.opts.columns[index] = { ...this.opts.columns[index], widthOverride: next };
      this.render();
    };
    const onUp = () => {
      document.removeEventListener("mousemove", onMove);
      document.removeEventListener("mouseup", onUp);
      document.body.classList.remove("col-resize-cursor");
      this.opts.onColumnResize(index, this.columnWidth(this.opts.columns[index]));
    };
    document.addEventListener("mousemove", onMove);
    document.addEventListener("mouseup", onUp);
  }
}
