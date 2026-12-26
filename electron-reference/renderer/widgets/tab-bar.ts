import "./tab-bar.css";
import { icon } from "../icons";

/** Stands in for quadraui's `TabBar` (the child widget `Workspace`
 * composes). Supports press-drag-release reordering, a close button
 * per tab, and a "modified" dot instead of the close button while a
 * tab has unsaved changes and isn't hovered. */
export interface TabBarTab {
  id: string;
  title: string;
  modified: boolean;
}

export interface TabBarOptions {
  tabs: TabBarTab[];
  activeId: string;
  onActivate: (id: string) => void;
  onClose: (id: string) => void;
  onReorder: (id: string, toIndex: number) => void;
  onNewTab: () => void;
}

const DRAG_THRESHOLD = 4;

export class TabBar {
  readonly el: HTMLElement;
  private opts: TabBarOptions;
  private dragId: string | null = null;
  private dragStartX = 0;
  private dragOverIndex: number | null = null;

  constructor(opts: TabBarOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "tab-bar";
    this.render();
  }

  update(opts: Partial<TabBarOptions>) {
    this.opts = { ...this.opts, ...opts };
    this.render();
  }

  private render() {
    this.el.innerHTML = "";
    const strip = document.createElement("div");
    strip.className = "tab-bar__strip";

    this.opts.tabs.forEach((tab, index) => {
      const tabEl = document.createElement("div");
      tabEl.className = "tab-bar__tab";
      tabEl.draggable = false;
      if (tab.id === this.opts.activeId) tabEl.classList.add("tab-bar__tab--active");
      if (this.dragId === tab.id) tabEl.classList.add("tab-bar__tab--dragging");
      if (this.dragOverIndex === index && this.dragId && this.dragId !== tab.id) {
        tabEl.classList.add("tab-bar__tab--drop-before");
      }

      const title = document.createElement("span");
      title.className = "tab-bar__title";
      title.textContent = tab.title;
      tabEl.appendChild(title);

      const trailing = document.createElement("span");
      trailing.className = "tab-bar__trailing";
      trailing.innerHTML = tab.modified
        ? icon("dot", "svg-icon svg-icon--sm tab-bar__dot")
        : "";
      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "tab-bar__close";
      closeBtn.innerHTML = icon("close", "svg-icon svg-icon--sm");
      closeBtn.title = "Close";
      closeBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        this.opts.onClose(tab.id);
      });
      tabEl.appendChild(trailing);
      tabEl.appendChild(closeBtn);

      tabEl.addEventListener("mousedown", (e) => this.beginDrag(e, tab.id));
      tabEl.addEventListener("click", () => {
        if (this.dragId === null) this.opts.onActivate(tab.id);
      });

      strip.appendChild(tabEl);
    });

    this.el.appendChild(strip);

    const newTabBtn = document.createElement("button");
    newTabBtn.type = "button";
    newTabBtn.className = "tab-bar__new";
    newTabBtn.title = "New Query (Ctrl+T)";
    newTabBtn.innerHTML = icon("plus", "svg-icon svg-icon--sm");
    newTabBtn.addEventListener("click", () => this.opts.onNewTab());
    this.el.appendChild(newTabBtn);
  }

  private beginDrag(e: MouseEvent, id: string) {
    const startX = e.clientX;
    let dragging = false;

    const onMove = (ev: MouseEvent) => {
      if (!dragging && Math.abs(ev.clientX - startX) > DRAG_THRESHOLD) {
        dragging = true;
        this.dragId = id;
      }
      if (!dragging) return;
      const tabs = Array.from(this.el.querySelectorAll<HTMLElement>(".tab-bar__tab"));
      let overIndex = tabs.length;
      for (let i = 0; i < tabs.length; i++) {
        const rect = tabs[i].getBoundingClientRect();
        if (ev.clientX < rect.left + rect.width / 2) {
          overIndex = i;
          break;
        }
      }
      if (overIndex !== this.dragOverIndex) {
        this.dragOverIndex = overIndex;
        this.render();
      }
    };

    const onUp = () => {
      document.removeEventListener("mousemove", onMove);
      document.removeEventListener("mouseup", onUp);
      if (dragging && this.dragOverIndex !== null) {
        const fromIndex = this.opts.tabs.findIndex((t) => t.id === id);
        let toIndex = this.dragOverIndex;
        if (fromIndex < toIndex) toIndex -= 1;
        if (toIndex !== fromIndex) this.opts.onReorder(id, toIndex);
      }
      this.dragId = null;
      this.dragOverIndex = null;
      this.render();
    };

    document.addEventListener("mousemove", onMove);
    document.addEventListener("mouseup", onUp);
  }
}
