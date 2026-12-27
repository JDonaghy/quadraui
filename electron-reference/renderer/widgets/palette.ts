import "./palette.css";
import { icon } from "../icons";

/** Stands in for quadraui's `Palette` primitive: the Ctrl+K "go to
 * anywhere" overlay — a search box over a filtered command/table list,
 * on the same translucent backdrop treatment as the New Connection
 * dialog (dim, don't blank). */
export interface PaletteItem {
  id: string;
  label: string;
  detail?: string;
}

export interface PaletteOptions {
  title: string;
  items: PaletteItem[];
  onSelect: (item: PaletteItem) => void;
  onDismiss: () => void;
}

export class Palette {
  readonly el: HTMLElement;
  private opts: PaletteOptions;
  private query = "";
  private activeIndex = 0;
  private listEl: HTMLElement;
  private inputEl: HTMLInputElement;

  constructor(opts: PaletteOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "palette-backdrop";

    const box = document.createElement("div");
    box.className = "palette-box";

    const searchRow = document.createElement("div");
    searchRow.className = "palette-box__search-row";
    searchRow.innerHTML = icon("search", "svg-icon palette-box__search-icon");
    this.inputEl = document.createElement("input");
    this.inputEl.type = "text";
    this.inputEl.className = "palette-box__input";
    this.inputEl.placeholder = opts.title;
    searchRow.appendChild(this.inputEl);
    box.appendChild(searchRow);

    this.listEl = document.createElement("div");
    this.listEl.className = "palette-box__list";
    box.appendChild(this.listEl);

    this.el.appendChild(box);

    this.inputEl.addEventListener("input", () => {
      this.query = this.inputEl.value;
      this.activeIndex = 0;
      this.renderList();
    });
    this.inputEl.addEventListener("keydown", (e) => {
      const filtered = this.filteredItems();
      if (e.key === "ArrowDown") {
        e.preventDefault();
        this.activeIndex = Math.min(this.activeIndex + 1, filtered.length - 1);
        this.renderList();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        this.activeIndex = Math.max(this.activeIndex - 1, 0);
        this.renderList();
      } else if (e.key === "Enter") {
        e.preventDefault();
        const item = filtered[this.activeIndex];
        if (item) this.opts.onSelect(item);
      } else if (e.key === "Escape") {
        this.opts.onDismiss();
      }
    });
    this.el.addEventListener("mousedown", (e) => {
      if (e.target === this.el) this.opts.onDismiss();
    });

    this.renderList();
  }

  focus() {
    this.inputEl.focus();
  }

  destroy() {
    this.el.remove();
  }

  private filteredItems(): PaletteItem[] {
    const needle = this.query.toLowerCase().trim();
    if (!needle) return this.opts.items;
    return this.opts.items.filter(
      (item) =>
        item.label.toLowerCase().includes(needle) ||
        (item.detail ?? "").toLowerCase().includes(needle),
    );
  }

  private renderList() {
    const items = this.filteredItems();
    this.listEl.innerHTML = "";
    if (items.length === 0) {
      const empty = document.createElement("div");
      empty.className = "palette-box__empty";
      empty.textContent = "No matching commands";
      this.listEl.appendChild(empty);
      return;
    }
    items.forEach((item, i) => {
      const row = document.createElement("div");
      row.className = "palette-box__item";
      if (i === this.activeIndex) row.classList.add("palette-box__item--active");
      row.innerHTML = `
        ${icon("command", "svg-icon svg-icon--sm palette-box__item-icon")}
        <span class="palette-box__item-label">${escapeHtml(item.label)}</span>
        ${item.detail ? `<span class="palette-box__item-detail">${escapeHtml(item.detail)}</span>` : ""}
      `;
      row.addEventListener("mouseenter", () => {
        this.activeIndex = i;
        this.renderList();
      });
      row.addEventListener("click", () => this.opts.onSelect(item));
      this.listEl.appendChild(row);
    });
  }
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
