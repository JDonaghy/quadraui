import "./toolbar.css";
import { icon } from "../icons";

/** Stands in for quadraui's `Toolbar` primitive. Items pack into a
 * bordered `group` cluster (the primitive's own grouping, not an
 * ad-hoc div) with a separator marking the one real boundary before
 * New Connection — not every button separated by a divider. */
export type ToolbarItem =
  | {
      kind: "group";
      items: ToolbarAction[];
    }
  | { kind: "separator" }
  | { kind: "action"; action: ToolbarAction; plain?: boolean };

export interface ToolbarAction {
  id: string;
  label: string;
  iconName?: Parameters<typeof icon>[0];
  keyHint?: string;
  variant?: "primary" | "secondary" | "plain";
  active?: boolean;
  onClick: () => void;
}

export class Toolbar {
  readonly el: HTMLElement;
  private items: ToolbarItem[];

  constructor(items: ToolbarItem[]) {
    this.items = items;
    this.el = document.createElement("div");
    this.el.className = "toolbar";
    this.render();
  }

  update(items: ToolbarItem[]) {
    this.items = items;
    this.render();
  }

  private render() {
    this.el.innerHTML = "";
    for (const item of this.items) {
      if (item.kind === "separator") {
        const sep = document.createElement("div");
        sep.className = "toolbar__separator";
        this.el.appendChild(sep);
      } else if (item.kind === "group") {
        const group = document.createElement("div");
        group.className = "toolbar__group";
        item.items.forEach((action) => group.appendChild(this.buildButton(action)));
        this.el.appendChild(group);
      } else {
        this.el.appendChild(this.buildButton(item.action, item.plain));
      }
    }
  }

  private buildButton(action: ToolbarAction, plain = false): HTMLElement {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `toolbar__btn toolbar__btn--${plain ? "plain" : action.variant ?? "secondary"}`;
    btn.classList.toggle("toolbar__btn--active", !!action.active);
    btn.title = action.keyHint ? `${action.label} (${action.keyHint})` : action.label;
    btn.innerHTML = `${action.iconName ? icon(action.iconName, "svg-icon svg-icon--sm") : ""}<span>${action.label}</span>${
      action.keyHint ? `<kbd class="toolbar__keyhint">${action.keyHint}</kbd>` : ""
    }`;
    btn.addEventListener("click", action.onClick);
    return btn;
  }
}
