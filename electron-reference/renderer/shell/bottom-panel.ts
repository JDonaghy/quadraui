import "./bottom-panel.css";
import { icon } from "../icons";
import { Terminal } from "../widgets/terminal";

export type BottomPanelTab = "output" | "terminal";

export interface BottomPanelOptions {
  open: boolean;
  activeTab: BottomPanelTab;
  lines: string[];
  onToggle: () => void;
  onSelectTab: (tab: BottomPanelTab) => void;
}

/** A collapsible drawer docked under the workspace, with two sub-tabs:
 * "Output" (the query-run log) and "Terminal" (a mock `psql` CLI).
 * Clicking a tab label both selects it and opens the drawer if it was
 * closed; the chevron on the right only opens/closes without changing
 * which tab is selected — the same split VS Code's own panel uses. */
export class BottomPanel {
  readonly el: HTMLElement;
  private opts: BottomPanelOptions;
  private tabsRow!: HTMLElement;
  private outputBodyEl!: HTMLElement;
  private terminal: Terminal;
  private terminalHost!: HTMLElement;

  constructor(opts: BottomPanelOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "bottom-panel";
    this.terminal = new Terminal();
    this.render();
  }

  update(opts: Partial<BottomPanelOptions>) {
    const tabChangedToTerminal = opts.activeTab === "terminal" && this.opts.activeTab !== "terminal";
    this.opts = { ...this.opts, ...opts };
    this.render();
    if (tabChangedToTerminal && this.opts.open) this.terminal.focus();
  }

  private render() {
    this.el.innerHTML = "";
    this.el.classList.toggle("bottom-panel--open", this.opts.open);

    const handle = document.createElement("div");
    handle.className = "bottom-panel__handle";

    this.tabsRow = document.createElement("div");
    this.tabsRow.className = "bottom-panel__tabs";
    (
      [
        { id: "output" as const, label: "OUTPUT" },
        { id: "terminal" as const, label: "TERMINAL" },
      ]
    ).forEach((tab) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "bottom-panel__tab";
      btn.classList.toggle("bottom-panel__tab--active", this.opts.activeTab === tab.id);
      btn.textContent = tab.label;
      btn.addEventListener("click", () => {
        this.opts.onSelectTab(tab.id);
        if (!this.opts.open) this.opts.onToggle();
      });
      this.tabsRow.appendChild(btn);
    });
    handle.appendChild(this.tabsRow);

    const chevronBtn = document.createElement("button");
    chevronBtn.type = "button";
    chevronBtn.className = "bottom-panel__chevron-btn";
    chevronBtn.title = this.opts.open ? "Collapse panel" : "Expand panel";
    chevronBtn.innerHTML = icon("chevron-down", "svg-icon svg-icon--sm bottom-panel__chevron");
    chevronBtn.addEventListener("click", () => this.opts.onToggle());
    handle.appendChild(chevronBtn);

    this.el.appendChild(handle);

    const body = document.createElement("div");
    body.className = "bottom-panel__body";

    this.outputBodyEl = document.createElement("div");
    this.outputBodyEl.className = "bottom-panel__output";
    this.outputBodyEl.style.display = this.opts.activeTab === "output" ? "" : "none";
    this.opts.lines.forEach((line) => {
      const row = document.createElement("div");
      row.className = "bottom-panel__line";
      row.textContent = line;
      this.outputBodyEl.appendChild(row);
    });
    body.appendChild(this.outputBodyEl);
    this.outputBodyEl.scrollTop = this.outputBodyEl.scrollHeight;

    this.terminalHost = document.createElement("div");
    this.terminalHost.className = "bottom-panel__terminal-host";
    this.terminalHost.style.display = this.opts.activeTab === "terminal" ? "" : "none";
    this.terminalHost.appendChild(this.terminal.el);
    body.appendChild(this.terminalHost);

    this.el.appendChild(body);
  }
}
