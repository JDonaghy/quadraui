import "./combo-box.css";
import { icon } from "../icons";

/** Stands in for quadraui's `ComboBox` primitive: a single-select,
 * type-to-filter-free dropdown field. Used here as the sidebar's
 * active-connection picker. */
export interface ComboBoxOptions {
  options: string[];
  value: string;
  onChange: (value: string, index: number) => void;
}

export class ComboBox {
  readonly el: HTMLElement;
  private opts: ComboBoxOptions;
  private open = false;
  private fieldEl!: HTMLButtonElement;
  private listEl!: HTMLElement;
  private outsideHandler = (e: MouseEvent) => {
    if (!this.el.contains(e.target as Node)) this.setOpen(false);
  };

  constructor(opts: ComboBoxOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "combo-box";
    this.render();
  }

  update(opts: Partial<ComboBoxOptions>) {
    this.opts = { ...this.opts, ...opts };
    this.render();
  }

  private render() {
    this.el.innerHTML = "";
    this.el.classList.toggle("combo-box--open", this.open);

    this.fieldEl = document.createElement("button");
    this.fieldEl.type = "button";
    this.fieldEl.className = "combo-box__field";
    this.fieldEl.innerHTML = `
      ${icon("database", "svg-icon svg-icon--sm combo-box__icon")}
      <span class="combo-box__value">${escapeHtml(this.opts.value)}</span>
      ${icon("chevron-down", "svg-icon svg-icon--sm combo-box__chevron")}
    `;
    this.fieldEl.addEventListener("click", () => this.setOpen(!this.open));
    this.el.appendChild(this.fieldEl);

    this.listEl = document.createElement("div");
    this.listEl.className = "combo-box__list";
    this.listEl.setAttribute("role", "listbox");
    this.opts.options.forEach((opt, i) => {
      const item = document.createElement("div");
      item.className = "combo-box__item";
      item.setAttribute("role", "option");
      if (opt === this.opts.value) item.classList.add("combo-box__item--selected");
      item.textContent = opt;
      item.addEventListener("click", () => {
        this.setOpen(false);
        this.opts.onChange(opt, i);
      });
      this.listEl.appendChild(item);
    });
    this.el.appendChild(this.listEl);
  }

  private setOpen(open: boolean) {
    this.open = open;
    this.el.classList.toggle("combo-box--open", open);
    if (open) {
      document.addEventListener("mousedown", this.outsideHandler);
    } else {
      document.removeEventListener("mousedown", this.outsideHandler);
    }
  }
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
