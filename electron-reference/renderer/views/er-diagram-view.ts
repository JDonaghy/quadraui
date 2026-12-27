import "./er-diagram-view.css";
import { ER_TABLES, ER_EDGES, ErTable } from "../mock/er-diagram";

const HEADER_H = 28;
const ROW_H = 22;
const PADDING_BOTTOM = 8;
const MIN_SCALE = 0.4;
const MAX_SCALE = 2.5;

function tableHeight(t: ErTable): number {
  return HEADER_H + t.columns.length * ROW_H + PADDING_BOTTOM;
}

function columnRowY(t: ErTable, columnName: string): number {
  const index = Math.max(0, t.columns.findIndex((c) => c.name === columnName));
  return HEADER_H + index * ROW_H + ROW_H / 2;
}

/** A new tab kind: a real `<canvas>`-drawn ER diagram — boxes for each
 * mock table with FK lines between them, panned by dragging and zoomed
 * with the wheel/trackpad. Layout is static (hand-placed positions in
 * `mock/er-diagram.ts`); the pan/zoom viewport transform is the one
 * piece of real interactivity this view needs. */
export class ErDiagramView {
  readonly el: HTMLElement;
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D;
  private scale = 1;
  private offsetX = 60;
  private offsetY = 20;
  private dragging = false;
  private lastX = 0;
  private lastY = 0;
  private resizeObserver: ResizeObserver;

  constructor() {
    this.el = document.createElement("div");
    this.el.className = "er-diagram";

    this.canvas = document.createElement("canvas");
    this.canvas.className = "er-diagram__canvas";
    this.el.appendChild(this.canvas);

    const hint = document.createElement("div");
    hint.className = "er-diagram__hint";
    hint.textContent = "Drag to pan · scroll or pinch to zoom";
    this.el.appendChild(hint);

    const reset = document.createElement("button");
    reset.type = "button";
    reset.className = "er-diagram__reset";
    reset.textContent = "Reset view";
    reset.addEventListener("click", () => this.resetView());
    this.el.appendChild(reset);

    const ctx = this.canvas.getContext("2d");
    if (!ctx) throw new Error("2D canvas context unavailable");
    this.ctx = ctx;

    this.canvas.addEventListener("mousedown", (e) => this.beginPan(e));
    this.canvas.addEventListener("wheel", (e) => this.onWheel(e), { passive: false });

    this.resizeObserver = new ResizeObserver(() => this.resizeCanvas());
    this.resizeObserver.observe(this.el);

    requestAnimationFrame(() => this.resizeCanvas());
    document.fonts?.ready?.then(() => this.draw());
  }

  destroy() {
    this.resizeObserver.disconnect();
  }

  private resetView() {
    this.scale = 1;
    this.offsetX = 60;
    this.offsetY = 20;
    this.draw();
  }

  private resizeCanvas() {
    const dpr = window.devicePixelRatio || 1;
    const rect = this.el.getBoundingClientRect();
    this.canvas.width = Math.max(1, Math.round(rect.width * dpr));
    this.canvas.height = Math.max(1, Math.round(rect.height * dpr));
    this.canvas.style.width = `${rect.width}px`;
    this.canvas.style.height = `${rect.height}px`;
    this.draw();
  }

  private beginPan(e: MouseEvent) {
    this.dragging = true;
    this.lastX = e.clientX;
    this.lastY = e.clientY;
    this.canvas.classList.add("er-diagram__canvas--panning");

    const onMove = (ev: MouseEvent) => {
      if (!this.dragging) return;
      this.offsetX += ev.clientX - this.lastX;
      this.offsetY += ev.clientY - this.lastY;
      this.lastX = ev.clientX;
      this.lastY = ev.clientY;
      this.draw();
    };
    const onUp = () => {
      this.dragging = false;
      this.canvas.classList.remove("er-diagram__canvas--panning");
      document.removeEventListener("mousemove", onMove);
      document.removeEventListener("mouseup", onUp);
    };
    document.addEventListener("mousemove", onMove);
    document.addEventListener("mouseup", onUp);
  }

  private onWheel(e: WheelEvent) {
    e.preventDefault();
    const rect = this.canvas.getBoundingClientRect();
    const cx = e.clientX - rect.left;
    const cy = e.clientY - rect.top;
    const zoomFactor = Math.exp(-e.deltaY * 0.0012);
    const newScale = Math.min(MAX_SCALE, Math.max(MIN_SCALE, this.scale * zoomFactor));

    const worldX = (cx - this.offsetX) / this.scale;
    const worldY = (cy - this.offsetY) / this.scale;
    this.offsetX = cx - worldX * newScale;
    this.offsetY = cy - worldY * newScale;
    this.scale = newScale;
    this.draw();
  }

  private draw() {
    const ctx = this.ctx;
    const dpr = window.devicePixelRatio || 1;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);

    ctx.save();
    ctx.translate(this.offsetX, this.offsetY);
    ctx.scale(this.scale, this.scale);

    for (const edge of ER_EDGES) this.drawEdge(edge);
    for (const table of ER_TABLES) this.drawTable(table);

    ctx.restore();
  }

  private drawTable(t: ErTable) {
    const ctx = this.ctx;
    const h = tableHeight(t);

    ctx.fillStyle = "#1f1f1f";
    ctx.strokeStyle = "#3c3c3c";
    ctx.lineWidth = 1;
    roundRect(ctx, t.x, t.y, t.width, h, 6);
    ctx.fill();
    ctx.stroke();

    ctx.fillStyle = "#0078d4";
    roundRectTop(ctx, t.x, t.y, t.width, HEADER_H, 6);
    ctx.fill();

    ctx.fillStyle = "#ffffff";
    ctx.font = "600 13px -apple-system, system-ui, sans-serif";
    ctx.textBaseline = "middle";
    ctx.fillText(t.title, t.x + 10, t.y + HEADER_H / 2 + 1);

    t.columns.forEach((col, i) => {
      const rowY = t.y + HEADER_H + i * ROW_H;
      if (i % 2 === 1) {
        ctx.fillStyle = "rgba(255,255,255,0.02)";
        ctx.fillRect(t.x + 1, rowY, t.width - 2, ROW_H);
      }
      ctx.fillStyle = col.pk ? "#4daafc" : col.fk ? "#9e6a03" : "#cccccc";
      ctx.font = "12px 'JetBrains Mono', monospace";
      ctx.fillText((col.pk ? "🔑 " : col.fk ? "↳ " : "") + col.name, t.x + 10, rowY + ROW_H / 2 + 1);

      ctx.fillStyle = "#9d9d9d";
      ctx.textAlign = "right";
      ctx.fillText(col.type, t.x + t.width - 10, rowY + ROW_H / 2 + 1);
      ctx.textAlign = "left";
    });
  }

  private drawEdge(edge: { from: { table: string; column: string }; to: { table: string; column: string } }) {
    const from = ER_TABLES.find((t) => t.id === edge.from.table);
    const to = ER_TABLES.find((t) => t.id === edge.to.table);
    if (!from || !to) return;

    const dx = to.x + to.width / 2 - (from.x + from.width / 2);
    const dy = to.y + tableHeight(to) / 2 - (from.y + tableHeight(from) / 2);

    let x1: number, y1: number, x2: number, y2: number;
    if (Math.abs(dx) >= Math.abs(dy)) {
      const fromY = from.y + columnRowY(from, edge.from.column);
      const toY = to.y + columnRowY(to, edge.to.column);
      if (dx >= 0) {
        x1 = from.x + from.width;
        y1 = fromY;
        x2 = to.x;
        y2 = toY;
      } else {
        x1 = from.x;
        y1 = fromY;
        x2 = to.x + to.width;
        y2 = toY;
      }
    } else {
      const fromX = from.x + from.width / 2;
      const toX = to.x + to.width / 2;
      if (dy >= 0) {
        x1 = fromX;
        y1 = from.y + tableHeight(from);
        x2 = toX;
        y2 = to.y;
      } else {
        x1 = fromX;
        y1 = from.y;
        x2 = toX;
        y2 = to.y + tableHeight(to);
      }
    }

    const ctx = this.ctx;
    const midX = (x1 + x2) / 2;
    ctx.strokeStyle = "#5a5a5a";
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.moveTo(x1, y1);
    ctx.bezierCurveTo(midX, y1, midX, y2, x2, y2);
    ctx.stroke();

    ctx.fillStyle = "#9e6a03";
    ctx.beginPath();
    ctx.arc(x1, y1, 3, 0, Math.PI * 2);
    ctx.fill();

    ctx.fillStyle = "#4daafc";
    ctx.beginPath();
    ctx.arc(x2, y2, 3, 0, Math.PI * 2);
    ctx.fill();
  }
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
}

function roundRectTop(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  ctx.beginPath();
  ctx.moveTo(x, y + h);
  ctx.lineTo(x, y + r);
  ctx.arcTo(x, y, x + r, y, r);
  ctx.lineTo(x + w - r, y);
  ctx.arcTo(x + w, y, x + w, y + r, r);
  ctx.lineTo(x + w, y + h);
  ctx.closePath();
}
