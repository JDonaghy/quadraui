import "./export-wizard.css";
import { icon } from "../icons";

/** Content builder for the "Export results" wizard, mounted into a
 * `Dialog`'s `contentSlot` the same way `Form` is for New Connection.
 * The dialog itself is rebuilt fresh on every `App.render()` (same
 * pattern as the New Connection dialog), so all of this widget's state
 * — including step and the mock browse-menu open flag — lives in
 * `ExportWizardData`, not inside this class instance. */
export type ExportFormat = "csv" | "json" | "sql";

export interface ExportWizardData {
  step: 1 | 2 | 3;
  format: ExportFormat;
  destination: string;
  browseMenuOpen: boolean;
  includeHeaders: boolean;
  overwrite: boolean;
  progress: number;
}

export function defaultExportWizardData(): ExportWizardData {
  return {
    step: 1,
    format: "csv",
    destination: "~/Downloads",
    browseMenuOpen: false,
    includeHeaders: true,
    overwrite: false,
    progress: 0,
  };
}

export const BROWSE_FOLDER_OPTIONS = ["~/Downloads", "~/Documents", "~/Desktop"];

export function extensionFor(format: ExportFormat): string {
  return format === "csv" ? "csv" : format === "json" ? "json" : "sql";
}

export interface ExportWizardOptions {
  data: ExportWizardData;
  tableName: string;
  rowCount: number;
  onChange: (patch: Partial<ExportWizardData>) => void;
}

export class ExportWizard {
  readonly el: HTMLElement;
  private opts: ExportWizardOptions;
  private outsideClickHandler: ((e: MouseEvent) => void) | null = null;
  private outsideClickAttachTimer: number | null = null;
  private positionMenuFrame: number | null = null;

  constructor(opts: ExportWizardOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "export-wizard";
    this.render();
  }

  /** Tears down the Browse dropdown's outside-click listener, if one is
   * pending or attached. The host (`App.renderExportWizard`) calls this on
   * every instance before discarding it — the same convention `Dialog`
   * uses for its own document-level keydown listener — so a listener from
   * a prior render can never leak or double-fire across re-renders. */
  destroy() {
    this.cancelOutsideClickListener();
    this.cancelPositionMenuFrame();
  }

  private render() {
    this.cancelOutsideClickListener();
    this.cancelPositionMenuFrame();
    this.el.innerHTML = "";
    this.el.appendChild(this.buildStepIndicator());
    if (this.opts.data.step === 1) this.el.appendChild(this.buildStep1());
    else if (this.opts.data.step === 2) this.el.appendChild(this.buildStep2());
    else this.el.appendChild(this.buildStep3());
  }

  private buildStepIndicator(): HTMLElement {
    const row = document.createElement("div");
    row.className = "export-wizard__steps";
    const labels = ["Format", "Destination", "Export"];
    labels.forEach((_, i) => {
      const stepNum = i + 1;
      const dot = document.createElement("div");
      dot.className = "export-wizard__step-dot";
      if (stepNum === this.opts.data.step) dot.classList.add("export-wizard__step-dot--active");
      else if (stepNum < this.opts.data.step) dot.classList.add("export-wizard__step-dot--done");
      dot.textContent = String(stepNum);
      row.appendChild(dot);
      if (stepNum < labels.length) {
        const sep = document.createElement("div");
        sep.className = "export-wizard__step-sep";
        row.appendChild(sep);
      }
    });
    return row;
  }

  private buildStep1(): HTMLElement {
    const wrap = document.createElement("div");
    const hint = document.createElement("p");
    hint.className = "export-wizard__hint";
    hint.textContent = `Export ${this.opts.rowCount} row${this.opts.rowCount === 1 ? "" : "s"} from "${this.opts.tableName}".`;
    wrap.appendChild(hint);

    const field = document.createElement("div");
    field.className = "export-wizard__field";
    const label = document.createElement("label");
    label.className = "export-wizard__field-label";
    label.textContent = "Format";
    field.appendChild(label);

    const select = document.createElement("select");
    select.className = "form__select";
    (["csv", "json", "sql"] as ExportFormat[]).forEach((fmt) => {
      const option = document.createElement("option");
      option.value = fmt;
      option.textContent = fmt.toUpperCase();
      option.selected = fmt === this.opts.data.format;
      select.appendChild(option);
    });
    select.addEventListener("change", () =>
      this.opts.onChange({ format: select.value as ExportFormat }),
    );
    field.appendChild(select);
    wrap.appendChild(field);
    return wrap;
  }

  private buildStep2(): HTMLElement {
    const wrap = document.createElement("div");

    const field = document.createElement("div");
    field.className = "export-wizard__field";
    const label = document.createElement("label");
    label.className = "export-wizard__field-label";
    label.textContent = "Destination";
    field.appendChild(label);

    const pickerRow = document.createElement("div");
    pickerRow.className = "export-wizard__picker-row";
    pickerRow.innerHTML = `
      <span class="export-wizard__picker-icon">${icon("folder", "svg-icon svg-icon--sm")}</span>
      <span class="export-wizard__picker-path">${escapeHtml(this.opts.data.destination)}/${escapeHtml(
      this.opts.tableName,
    )}.${extensionFor(this.opts.data.format)}</span>
    `;
    const browseBtn = document.createElement("button");
    browseBtn.type = "button";
    browseBtn.className = "export-wizard__browse-btn";
    browseBtn.textContent = "Browse...";
    browseBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      this.opts.onChange({ browseMenuOpen: !this.opts.data.browseMenuOpen });
    });
    pickerRow.appendChild(browseBtn);

    if (this.opts.data.browseMenuOpen) {
      const menu = document.createElement("div");
      menu.className = "export-wizard__browse-menu";
      BROWSE_FOLDER_OPTIONS.forEach((folder) => {
        const item = document.createElement("div");
        item.className = "export-wizard__browse-item";
        item.innerHTML = `${icon("folder", "svg-icon svg-icon--sm")}<span>${escapeHtml(folder)}</span>`;
        item.addEventListener("click", () =>
          this.opts.onChange({ destination: folder, browseMenuOpen: false }),
        );
        menu.appendChild(item);
      });
      pickerRow.appendChild(menu);
      this.scheduleOutsideClickListener(pickerRow);
      this.schedulePositionMenu(pickerRow, menu);
    }
    field.appendChild(pickerRow);
    wrap.appendChild(field);

    const headersRow = document.createElement("label");
    headersRow.className = "export-wizard__checkbox-row";
    const headersInput = document.createElement("input");
    headersInput.type = "checkbox";
    headersInput.checked = this.opts.data.includeHeaders;
    headersInput.addEventListener("change", () =>
      this.opts.onChange({ includeHeaders: headersInput.checked }),
    );
    headersRow.appendChild(headersInput);
    headersRow.appendChild(document.createTextNode("Include column headers"));
    wrap.appendChild(headersRow);

    const overwriteRow = document.createElement("label");
    overwriteRow.className = "export-wizard__checkbox-row";
    const overwriteInput = document.createElement("input");
    overwriteInput.type = "checkbox";
    overwriteInput.checked = this.opts.data.overwrite;
    overwriteInput.addEventListener("change", () =>
      this.opts.onChange({ overwrite: overwriteInput.checked }),
    );
    overwriteRow.appendChild(overwriteInput);
    overwriteRow.appendChild(document.createTextNode("Overwrite if file exists"));
    wrap.appendChild(overwriteRow);

    return wrap;
  }

  private buildStep3(): HTMLElement {
    const wrap = document.createElement("div");

    const summary = document.createElement("div");
    summary.className = "export-wizard__summary";
    summary.innerHTML = `
      <div><span>Format</span><span>${this.opts.data.format.toUpperCase()}</span></div>
      <div><span>Destination</span><span>${escapeHtml(this.opts.data.destination)}/${escapeHtml(
      this.opts.tableName,
    )}.${extensionFor(this.opts.data.format)}</span></div>
      <div><span>Rows</span><span>${this.opts.rowCount}</span></div>
    `;
    wrap.appendChild(summary);

    const track = document.createElement("div");
    track.className = "export-wizard__progress-track";
    const fill = document.createElement("div");
    fill.className = "export-wizard__progress-fill";
    fill.style.width = `${this.opts.data.progress}%`;
    track.appendChild(fill);
    wrap.appendChild(track);

    const label = document.createElement("div");
    label.className = "export-wizard__progress-label";
    label.textContent =
      this.opts.data.progress >= 100 ? "Done" : `Exporting... ${this.opts.data.progress}%`;
    wrap.appendChild(label);

    return wrap;
  }

  /** `menu` is `position: fixed`, so it needs its `top`/`right` set in
   * viewport coordinates rather than CSS's own `top: 100%` trick. `pickerRow`
   * isn't laid out yet the instant this runs (this element may not even be
   * attached to the document yet, mid-`render()`), so the measurement is
   * deferred one frame — same reasoning as `scheduleOutsideClickListener`
   * deferring by one tick, just against layout instead of event bubbling. */
  private schedulePositionMenu(anchor: HTMLElement, menu: HTMLElement) {
    this.positionMenuFrame = window.requestAnimationFrame(() => {
      this.positionMenuFrame = null;
      const rect = anchor.getBoundingClientRect();
      menu.style.top = `${rect.bottom + 4}px`;
      menu.style.right = `${window.innerWidth - rect.right}px`;
    });
  }

  private cancelPositionMenuFrame() {
    if (this.positionMenuFrame !== null) {
      window.cancelAnimationFrame(this.positionMenuFrame);
      this.positionMenuFrame = null;
    }
  }

  /** Attaches a `document`-level click listener that closes the dropdown
   * when the click lands outside `dropdownEl`. Attaching is deferred to
   * the next tick so the very click that just opened the dropdown — still
   * bubbling up to `document` when this runs synchronously — isn't itself
   * seen by the freshly-added listener and misread as an outside click. */
  private scheduleOutsideClickListener(dropdownEl: HTMLElement) {
    this.outsideClickAttachTimer = window.setTimeout(() => {
      this.outsideClickAttachTimer = null;
      this.outsideClickHandler = (e: MouseEvent) => {
        if (!dropdownEl.contains(e.target as Node)) {
          this.opts.onChange({ browseMenuOpen: false });
        }
      };
      document.addEventListener("click", this.outsideClickHandler);
    }, 0);
  }

  private cancelOutsideClickListener() {
    if (this.outsideClickAttachTimer !== null) {
      window.clearTimeout(this.outsideClickAttachTimer);
      this.outsideClickAttachTimer = null;
    }
    if (this.outsideClickHandler) {
      document.removeEventListener("click", this.outsideClickHandler);
      this.outsideClickHandler = null;
    }
  }
}

function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}
