import "./toast.css";

/** Stands in for quadraui's `Toast` primitive: a transient, self-dismissing
 * confirmation banner stacked in a corner — used here for "Saved",
 * "Connected", and query-run confirmations. */
export type ToastTone = "info" | "success" | "danger";

export interface ToastOptions {
  message: string;
  tone?: ToastTone;
  durationMs?: number;
}

export class ToastHost {
  readonly el: HTMLElement;

  constructor() {
    this.el = document.createElement("div");
    this.el.className = "toast-host";
  }

  show(opts: ToastOptions) {
    const toast = document.createElement("div");
    toast.className = `toast toast--${opts.tone ?? "info"}`;
    toast.textContent = opts.message;
    this.el.appendChild(toast);

    requestAnimationFrame(() => toast.classList.add("toast--visible"));

    const duration = opts.durationMs ?? 2400;
    const remove = () => {
      toast.classList.remove("toast--visible");
      setTimeout(() => toast.remove(), 180);
    };
    const timer = setTimeout(remove, duration);
    toast.addEventListener("click", () => {
      clearTimeout(timer);
      remove();
    });
  }
}
