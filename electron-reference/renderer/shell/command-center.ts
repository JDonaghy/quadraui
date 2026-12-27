import "./command-center.css";
import { icon } from "../icons";

export interface CommandCenterOptions {
  backEnabled: boolean;
  forwardEnabled: boolean;
  breadcrumb: string;
  onBack: () => void;
  onForward: () => void;
  onOpenSearch: () => void;
}

/** The title-bar strip: back/forward history chevrons plus a clickable
 * breadcrumb "Connection / Table" search box that opens the same Ctrl+K
 * overlay as the keyboard shortcut — stands in for quadraui's
 * `CommandCenter` primitive. */
export class CommandCenter {
  readonly el: HTMLElement;
  private opts: CommandCenterOptions;
  private breadcrumbEl!: HTMLElement;

  constructor(opts: CommandCenterOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "command-center";
    this.render();
  }

  update(opts: Partial<CommandCenterOptions>) {
    this.opts = { ...this.opts, ...opts };
    this.render();
  }

  private render() {
    this.el.innerHTML = "";

    const nav = document.createElement("div");
    nav.className = "command-center__nav";
    const back = document.createElement("button");
    back.type = "button";
    back.className = "command-center__nav-btn";
    back.disabled = !this.opts.backEnabled;
    back.title = "Back";
    back.innerHTML = icon("chevron-left", "svg-icon svg-icon--sm");
    back.addEventListener("click", () => this.opts.onBack());
    const fwd = document.createElement("button");
    fwd.type = "button";
    fwd.className = "command-center__nav-btn";
    fwd.disabled = !this.opts.forwardEnabled;
    fwd.title = "Forward";
    fwd.innerHTML = icon("chevron-right", "svg-icon svg-icon--sm");
    fwd.addEventListener("click", () => this.opts.onForward());
    nav.appendChild(back);
    nav.appendChild(fwd);
    this.el.appendChild(nav);

    const search = document.createElement("button");
    search.type = "button";
    search.className = "command-center__search";
    search.innerHTML = `
      ${icon("search", "svg-icon svg-icon--sm command-center__search-icon")}
      <span class="command-center__breadcrumb">${escapeHtml(this.opts.breadcrumb)}</span>
      <kbd class="command-center__kbd">Ctrl K</kbd>
    `;
    search.addEventListener("click", () => this.opts.onOpenSearch());
    this.el.appendChild(search);

    const spacer = document.createElement("div");
    spacer.className = "command-center__spacer";
    this.el.appendChild(spacer);
  }
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
