import "./text-input.css";
import { icon } from "../icons";

/** Stands in for quadraui's `TextInput` primitive, configured as the
 * multi-line SQL editor: a textarea with a synced line-number gutter,
 * monospace type, and a focus treatment that is a thin top-edge accent
 * rule rather than a full border — the editor is focused by default for
 * most of a session, so a loud permanent accent box would read as more
 * emphasis than this chrome wants. Also the one real HTML5
 * drag-and-drop target in the app: dropping a `.sql` file while the
 * buffer is empty loads its contents, same affordance a new query tab
 * would offer in a real client. */
export interface TextInputOptions {
  value: string;
  placeholder?: string;
  onChange: (value: string) => void;
  onCursorChange: (line: number, col: number) => void;
  onRunShortcut: () => void;
}

export class SqlEditor {
  readonly el: HTMLElement;
  private textarea: HTMLTextAreaElement;
  private gutter: HTMLElement;
  private dropZone: HTMLElement;
  private opts: TextInputOptions;

  constructor(opts: TextInputOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "sql-editor";

    this.gutter = document.createElement("div");
    this.gutter.className = "sql-editor__gutter";

    this.textarea = document.createElement("textarea");
    this.textarea.className = "sql-editor__textarea";
    this.textarea.spellcheck = false;
    this.textarea.placeholder = opts.placeholder ?? "";
    this.textarea.value = opts.value;
    this.textarea.wrap = "off";

    this.el.appendChild(this.gutter);
    this.el.appendChild(this.textarea);

    this.dropZone = document.createElement("div");
    this.dropZone.className = "sql-editor__drop-zone";
    this.dropZone.innerHTML = `
      ${icon("format", "svg-icon")}
      <span>Drop a <strong>.sql</strong> file here to load it</span>
    `;
    this.el.appendChild(this.dropZone);

    this.textarea.addEventListener("input", () => {
      this.opts.onChange(this.textarea.value);
      this.renderGutter();
      this.reportCursor();
      this.updateDropZoneVisibility();
    });
    this.textarea.addEventListener("scroll", () => {
      this.gutter.scrollTop = this.textarea.scrollTop;
    });
    this.textarea.addEventListener("click", () => this.reportCursor());
    this.textarea.addEventListener("keyup", () => this.reportCursor());
    this.textarea.addEventListener("focus", () => this.el.classList.add("sql-editor--focused"));
    this.textarea.addEventListener("blur", () => this.el.classList.remove("sql-editor--focused"));
    this.textarea.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
        e.preventDefault();
        this.opts.onRunShortcut();
      }
      if (e.key === "Tab") {
        e.preventDefault();
        const start = this.textarea.selectionStart;
        const end = this.textarea.selectionEnd;
        this.textarea.value = `${this.textarea.value.slice(0, start)}  ${this.textarea.value.slice(end)}`;
        this.textarea.selectionStart = this.textarea.selectionEnd = start + 2;
        this.opts.onChange(this.textarea.value);
        this.renderGutter();
      }
    });

    this.el.addEventListener("dragenter", (e) => this.onDragEnter(e));
    this.el.addEventListener("dragover", (e) => this.onDragOver(e));
    this.el.addEventListener("dragleave", (e) => this.onDragLeave(e));
    this.el.addEventListener("drop", (e) => this.onDrop(e));

    this.renderGutter();
    this.updateDropZoneVisibility();
  }

  setValue(value: string) {
    this.textarea.value = value;
    this.renderGutter();
    this.reportCursor();
    this.updateDropZoneVisibility();
  }

  focus() {
    this.textarea.focus();
  }

  setWordWrap(wrap: boolean) {
    this.textarea.wrap = wrap ? "soft" : "off";
    this.textarea.style.whiteSpace = wrap ? "pre-wrap" : "pre";
  }

  setGutterVisible(visible: boolean) {
    this.gutter.style.display = visible ? "" : "none";
  }

  private isEmpty(): boolean {
    return this.textarea.value.trim().length === 0;
  }

  private updateDropZoneVisibility() {
    this.el.classList.toggle("sql-editor--empty", this.isEmpty());
  }

  private onDragEnter(e: DragEvent) {
    if (!this.isEmpty()) return;
    e.preventDefault();
    this.el.classList.add("sql-editor--drag-over");
  }

  private onDragOver(e: DragEvent) {
    if (!this.isEmpty()) return;
    e.preventDefault();
  }

  private onDragLeave(e: DragEvent) {
    if (e.target === this.el || !this.el.contains(e.relatedTarget as Node)) {
      this.el.classList.remove("sql-editor--drag-over");
    }
  }

  private onDrop(e: DragEvent) {
    e.preventDefault();
    this.el.classList.remove("sql-editor--drag-over");
    if (!this.isEmpty()) return;
    const file = e.dataTransfer?.files?.[0];
    if (!file || !file.name.toLowerCase().endsWith(".sql")) return;
    const reader = new FileReader();
    reader.onload = () => {
      const text = typeof reader.result === "string" ? reader.result : "";
      this.setValue(text);
      this.opts.onChange(text);
    };
    reader.readAsText(file);
  }

  private renderGutter() {
    const lineCount = this.textarea.value.split("\n").length;
    this.gutter.innerHTML = Array.from({ length: lineCount }, (_, i) => `<div>${i + 1}</div>`).join(
      "",
    );
  }

  private reportCursor() {
    const pos = this.textarea.selectionStart;
    const before = this.textarea.value.slice(0, pos);
    const lines = before.split("\n");
    const line = lines.length - 1;
    const col = lines[lines.length - 1].length;
    this.opts.onCursorChange(line, col);
  }
}
