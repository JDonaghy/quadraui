import "./tree.css";
import { icon } from "../icons";

/** Stands in for quadraui's `TreeView` primitive: an indented, expandable
 * row list. Used here for the connection → schema → table explorer tree. */
export interface TreeRow {
  path: string; // stable id, e.g. "local-postgres" / "local-postgres.public" / "local-postgres.public.users"
  depth: number;
  label: string;
  iconName: "database" | "folder" | "folder-open" | "table";
  expandable: boolean;
  expanded?: boolean;
  active?: boolean;
  isHeader?: boolean;
}

export interface TreeOptions {
  rows: TreeRow[];
  onToggle: (path: string) => void;
  onActivate: (row: TreeRow) => void;
  onContextMenu?: (row: TreeRow, x: number, y: number) => void;
}

export class Tree {
  readonly el: HTMLElement;
  private opts: TreeOptions;

  constructor(opts: TreeOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "tree";
    this.el.setAttribute("role", "tree");
    this.render();
  }

  update(opts: Partial<TreeOptions>) {
    this.opts = { ...this.opts, ...opts };
    this.render();
  }

  private render() {
    this.el.innerHTML = "";
    for (const row of this.opts.rows) {
      const rowEl = document.createElement("div");
      rowEl.className = "tree-row";
      rowEl.setAttribute("role", "treeitem");
      if (row.isHeader) rowEl.classList.add("tree-row--header");
      if (row.active) rowEl.classList.add("tree-row--active");
      rowEl.style.paddingLeft = `${8 + row.depth * 16}px`;

      const twisty = document.createElement("span");
      twisty.className = "tree-row__twisty";
      if (row.expandable) {
        twisty.innerHTML = icon("chevron-right-small", "svg-icon svg-icon--sm");
        twisty.classList.toggle("tree-row__twisty--open", !!row.expanded);
      }
      rowEl.appendChild(twisty);

      const iconEl = document.createElement("span");
      iconEl.className = "tree-row__icon";
      const iconName = row.iconName === "folder" && row.expanded ? "folder-open" : row.iconName;
      iconEl.innerHTML = icon(iconName, "svg-icon svg-icon--sm");
      rowEl.appendChild(iconEl);

      const label = document.createElement("span");
      label.className = "tree-row__label";
      label.textContent = row.label;
      rowEl.appendChild(label);

      if (row.active) {
        const dot = document.createElement("span");
        dot.className = "tree-row__active-dot";
        rowEl.appendChild(dot);
      }

      rowEl.addEventListener("click", () => {
        if (row.expandable) this.opts.onToggle(row.path);
        else this.opts.onActivate(row);
      });
      rowEl.addEventListener("dblclick", () => {
        if (!row.expandable) this.opts.onActivate(row);
      });
      if (this.opts.onContextMenu) {
        rowEl.addEventListener("contextmenu", (e) => {
          e.preventDefault();
          this.opts.onContextMenu?.(row, e.clientX, e.clientY);
        });
      }

      this.el.appendChild(rowEl);
    }
  }
}
