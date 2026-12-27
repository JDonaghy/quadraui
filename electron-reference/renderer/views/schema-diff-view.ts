import "./schema-diff-view.css";
import { buildSchemaDiff, DiffRow, DiffStatus } from "../mock/schema-diff";

export interface SchemaDiffViewOptions {
  table: string;
  leftLabel: string;
  rightLabel: string;
}

const MARKERS: Record<DiffStatus, string> = {
  added: "+",
  removed: "−",
  changed: "~",
  same: " ",
};

/** A new tab kind: a line-level, git-style DDL diff between two mock
 * schema versions of the same table — added/removed/changed columns
 * distinguished by marker + color, not just text. */
export class SchemaDiffView {
  readonly el: HTMLElement;

  constructor(opts: SchemaDiffViewOptions) {
    this.el = document.createElement("div");
    this.el.className = "schema-diff";
    this.render(opts);
  }

  private render(opts: SchemaDiffViewOptions) {
    const diff = buildSchemaDiff(opts.table, opts.leftLabel, opts.rightLabel);

    const header = document.createElement("div");
    header.className = "schema-diff__header";
    header.innerHTML = `Comparing <strong>${escapeHtml(opts.table)}</strong> — <strong>${escapeHtml(
      opts.leftLabel,
    )}</strong> vs <strong>${escapeHtml(opts.rightLabel)}</strong>`;
    this.el.appendChild(header);

    const grid = document.createElement("div");
    grid.className = "schema-diff__grid";

    const leftHead = document.createElement("div");
    leftHead.className = "schema-diff__col-head schema-diff__col-head--left";
    leftHead.textContent = opts.leftLabel;
    grid.appendChild(leftHead);

    const rightHead = document.createElement("div");
    rightHead.className = "schema-diff__col-head";
    rightHead.textContent = opts.rightLabel;
    grid.appendChild(rightHead);

    diff.rows.forEach((row) => grid.appendChild(this.buildRowCells(row)));

    this.el.appendChild(grid);
  }

  private buildRowCells(row: DiffRow): DocumentFragment {
    const fragment = document.createDocumentFragment();
    const rowClass = `schema-diff-row--${row.status}`;

    const left = document.createElement("div");
    left.className = `schema-diff-cell schema-diff-cell--left ${rowClass}`;
    if (row.left) {
      left.innerHTML = `
        <span class="schema-diff-cell__marker">${MARKERS[row.status === "added" ? "same" : row.status]}</span>
        <span class="schema-diff-cell__name">${escapeHtml(row.left.name)}</span>
        <span class="schema-diff-cell__type">${escapeHtml(row.left.type)}</span>
      `;
    } else {
      left.classList.add("schema-diff-cell--empty");
      left.textContent = "—";
    }

    const right = document.createElement("div");
    right.className = `schema-diff-cell schema-diff-cell--right ${rowClass}`;
    if (row.right) {
      right.innerHTML = `
        <span class="schema-diff-cell__marker">${MARKERS[row.status === "removed" ? "same" : row.status]}</span>
        <span class="schema-diff-cell__name">${escapeHtml(row.right.name)}</span>
        <span class="schema-diff-cell__type">${escapeHtml(row.right.type)}</span>
      `;
    } else {
      right.classList.add("schema-diff-cell--empty");
      right.textContent = "—";
    }

    fragment.appendChild(left);
    fragment.appendChild(right);
    return fragment;
  }
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
