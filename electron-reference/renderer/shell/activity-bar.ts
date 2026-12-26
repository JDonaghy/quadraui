import "./activity-bar.css";
import { icon } from "../icons";

export interface ActivityBarItem {
  id: string;
  iconName: Parameters<typeof icon>[0];
  tooltip: string;
}

export interface ActivityBarOptions {
  items: ActivityBarItem[];
  bottomItems: ActivityBarItem[];
  activeIds: string[];
  onSelect: (id: string) => void;
}

/** The left-edge icon strip (`PanelDefinition`'s own chrome in the
 * quadraui port's `ShellConfig`): each icon toggles the dock panel it
 * names (sidebar, AI assistant, ...), with an active-rail indicator on
 * the left edge for every panel currently open — not a single radio
 * selection, since more than one dock can be open at once. */
export class ActivityBar {
  readonly el: HTMLElement;
  private opts: ActivityBarOptions;

  constructor(opts: ActivityBarOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "activity-bar";
    this.render();
  }

  update(opts: Partial<ActivityBarOptions>) {
    this.opts = { ...this.opts, ...opts };
    this.render();
  }

  private render() {
    this.el.innerHTML = "";
    const top = document.createElement("div");
    top.className = "activity-bar__group";
    this.opts.items.forEach((item) => top.appendChild(this.buildButton(item)));
    this.el.appendChild(top);

    const spacer = document.createElement("div");
    spacer.className = "activity-bar__spacer";
    this.el.appendChild(spacer);

    const bottom = document.createElement("div");
    bottom.className = "activity-bar__group";
    this.opts.bottomItems.forEach((item) => bottom.appendChild(this.buildButton(item)));
    this.el.appendChild(bottom);
  }

  private buildButton(item: ActivityBarItem): HTMLElement {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "activity-bar__btn";
    btn.classList.toggle("activity-bar__btn--active", this.opts.activeIds.includes(item.id));
    btn.title = item.tooltip;
    btn.innerHTML = icon(item.iconName, "svg-icon");
    btn.addEventListener("click", () => this.opts.onSelect(item.id));
    return btn;
  }
}
