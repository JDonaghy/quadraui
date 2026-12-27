import "./split.css";

/** Stands in for quadraui's `Split` primitive: two panes divided by a
 * draggable gutter, at a given ratio with minimum sizes for each side. */
export interface SplitOptions {
  direction: "vertical" | "horizontal"; // vertical = divider is horizontal, stacking panes top/bottom
  ratio: number;
  firstMinPx: number;
  secondMinPx: number;
  onRatioChange: (ratio: number) => void;
}

export class Split {
  readonly el: HTMLElement;
  readonly firstPane: HTMLElement;
  readonly secondPane: HTMLElement;
  private gutter: HTMLElement;
  private opts: SplitOptions;

  constructor(opts: SplitOptions) {
    this.opts = opts;
    this.el = document.createElement("div");
    this.el.className = `split split--${opts.direction}`;

    this.firstPane = document.createElement("div");
    this.firstPane.className = "split__pane split__pane--first";

    this.gutter = document.createElement("div");
    this.gutter.className = "split__gutter";
    this.gutter.addEventListener("mousedown", (e) => this.beginDrag(e));

    this.secondPane = document.createElement("div");
    this.secondPane.className = "split__pane split__pane--second";

    this.el.appendChild(this.firstPane);
    this.el.appendChild(this.gutter);
    this.el.appendChild(this.secondPane);

    this.applyRatio();
  }

  setRatio(ratio: number) {
    this.opts.ratio = ratio;
    this.applyRatio();
  }

  private applyRatio() {
    const pct = Math.min(0.92, Math.max(0.08, this.opts.ratio)) * 100;
    this.firstPane.style.flexBasis = `${pct}%`;
    this.secondPane.style.flexBasis = `${100 - pct}%`;
  }

  private beginDrag(e: MouseEvent) {
    e.preventDefault();
    const rect = this.el.getBoundingClientRect();
    const total = this.opts.direction === "vertical" ? rect.height : rect.width;
    document.body.classList.add(
      this.opts.direction === "vertical" ? "row-resize-cursor" : "col-resize-cursor",
    );

    const onMove = (ev: MouseEvent) => {
      const pos =
        this.opts.direction === "vertical" ? ev.clientY - rect.top : ev.clientX - rect.left;
      let ratio = pos / total;
      const minFirst = this.opts.firstMinPx / total;
      const minSecond = this.opts.secondMinPx / total;
      ratio = Math.min(1 - minSecond, Math.max(minFirst, ratio));
      this.opts.ratio = ratio;
      this.applyRatio();
    };
    const onUp = () => {
      document.removeEventListener("mousemove", onMove);
      document.removeEventListener("mouseup", onUp);
      document.body.classList.remove("row-resize-cursor", "col-resize-cursor");
      this.opts.onRatioChange(this.opts.ratio);
    };
    document.addEventListener("mousemove", onMove);
    document.addEventListener("mouseup", onUp);
  }
}
