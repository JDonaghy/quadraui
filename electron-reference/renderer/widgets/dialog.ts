import "./dialog.css";

/** Stands in for quadraui's `Dialog`/`FormDialog` primitives: a centered
 * modal box over a translucent backdrop (dims the rest of the window
 * without blanking it — an opaque wash reads as broken, per the lesson
 * already learned on the quadraui side of this showcase). */
export interface DialogButtonSpec {
  id: string;
  label: string;
  isDefault?: boolean;
  isCancel?: boolean;
  onClick: () => void;
}

export interface DialogOptions {
  title: string;
  body?: string;
  buttons: DialogButtonSpec[];
  onDismiss: () => void;
}

export class Dialog {
  readonly el: HTMLElement;
  readonly contentSlot: HTMLElement;
  private opts: DialogOptions;

  constructor(opts: DialogOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = "dialog-backdrop";

    const box = document.createElement("div");
    box.className = "dialog-box";
    box.setAttribute("role", "dialog");
    box.setAttribute("aria-modal", "true");

    const header = document.createElement("div");
    header.className = "dialog-box__header";
    header.textContent = opts.title;
    box.appendChild(header);

    const body = document.createElement("div");
    body.className = "dialog-box__body";
    if (opts.body) {
      const p = document.createElement("p");
      p.className = "dialog-box__intro";
      p.textContent = opts.body;
      body.appendChild(p);
    }
    this.contentSlot = document.createElement("div");
    this.contentSlot.className = "dialog-box__content";
    body.appendChild(this.contentSlot);
    box.appendChild(body);

    const footer = document.createElement("div");
    footer.className = "dialog-box__footer";
    for (const btn of opts.buttons) {
      const el = document.createElement("button");
      el.type = "button";
      el.className = `dialog-box__btn ${btn.isDefault ? "dialog-box__btn--default" : ""}`;
      el.textContent = btn.label;
      el.addEventListener("click", btn.onClick);
      footer.appendChild(el);
    }
    box.appendChild(footer);

    this.el.appendChild(box);

    this.el.addEventListener("mousedown", (e) => {
      if (e.target === this.el) this.opts.onDismiss();
    });
    // Escape is handled centrally by the host's own keydown listener
    // (`App.installGlobalShortcuts`), which knows which overlay is
    // actually open; a second, redundant listener here would double-fire
    // dismissal and complicate keeping overlays mutually exclusive.
  }

  destroy() {
    this.el.remove();
  }
}
