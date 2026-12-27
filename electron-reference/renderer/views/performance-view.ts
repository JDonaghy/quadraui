import "./performance-view.css";
import { PerfRun, initialRuns, mockNextRunMs, appendRun } from "../mock/performance";

/** A new tab kind: a bar chart (real inline SVG, not styled divs) of
 * mock query-timing runs, with a "Run benchmark" button that shows a
 * brief spinner before appending a new mock timing. */
export class PerformanceView {
  readonly el: HTMLElement;
  private runs: PerfRun[];
  private running = false;
  private chartHost: HTMLElement;
  private runBtn: HTMLButtonElement;
  private summaryEl: HTMLElement;
  private resizeObserver: ResizeObserver;

  constructor() {
    this.runs = initialRuns();
    this.el = document.createElement("div");
    this.el.className = "perf-view";

    const toolbar = document.createElement("div");
    toolbar.className = "perf-view__toolbar";

    this.runBtn = document.createElement("button");
    this.runBtn.type = "button";
    this.runBtn.className = "perf-view__run-btn";
    this.runBtn.addEventListener("click", () => this.runBenchmark());
    toolbar.appendChild(this.runBtn);

    this.summaryEl = document.createElement("div");
    this.summaryEl.className = "perf-view__summary";
    toolbar.appendChild(this.summaryEl);

    this.el.appendChild(toolbar);

    this.chartHost = document.createElement("div");
    this.chartHost.className = "perf-view__chart-host";
    this.el.appendChild(this.chartHost);

    this.resizeObserver = new ResizeObserver(() => this.renderChart());
    this.resizeObserver.observe(this.chartHost);

    this.renderToolbar();
    requestAnimationFrame(() => this.renderChart());
  }

  destroy() {
    this.resizeObserver.disconnect();
  }

  private runBenchmark() {
    if (this.running) return;
    this.running = true;
    this.renderToolbar();
    setTimeout(() => {
      const ms = mockNextRunMs(this.runs);
      this.runs = appendRun(this.runs, ms);
      this.running = false;
      this.renderToolbar();
      this.renderChart();
    }, 650);
  }

  private renderToolbar() {
    this.runBtn.disabled = this.running;
    this.runBtn.innerHTML = this.running
      ? `<span class="perf-view__spinner"></span><span>Running...</span>`
      : `<span>Run benchmark</span>`;

    const avg = Math.round(this.runs.reduce((a, r) => a + r.ms, 0) / Math.max(1, this.runs.length));
    const last = this.runs[this.runs.length - 1];
    this.summaryEl.textContent = `${this.runs.length} runs · avg ${avg}ms · last ${last ? last.ms : 0}ms`;
  }

  private renderChart() {
    const rect = this.chartHost.getBoundingClientRect();
    const width = Math.max(200, rect.width);
    const height = Math.max(120, rect.height);
    const padLeft = 36;
    const padBottom = 24;
    const padTop = 16;
    const chartW = width - padLeft - 8;
    const chartH = height - padBottom - padTop;

    const maxMs = Math.max(10, ...this.runs.map((r) => r.ms)) * 1.15;
    const barGap = 10;
    const barW = Math.max(8, chartW / this.runs.length - barGap);

    const gridLines: string[] = [];
    const gridSteps = 4;
    for (let i = 0; i <= gridSteps; i++) {
      const y = padTop + (chartH / gridSteps) * i;
      const value = Math.round(maxMs * (1 - i / gridSteps));
      gridLines.push(
        `<line class="perf-gridline" x1="${padLeft}" y1="${y}" x2="${width - 8}" y2="${y}" />` +
          `<text class="perf-bar-label" x="${padLeft - 6}" y="${y + 3}" text-anchor="end">${value}</text>`,
      );
    }

    const bars = this.runs
      .map((run, i) => {
        const x = padLeft + i * (barW + barGap) + barGap / 2;
        const barH = (run.ms / maxMs) * chartH;
        const y = padTop + chartH - barH;
        return `
          <rect class="perf-bar" x="${x}" y="${y}" width="${barW}" height="${barH}" rx="3" fill="var(--color-accent)" />
          <text class="perf-bar-value" x="${x + barW / 2}" y="${y - 6}" text-anchor="middle">${run.ms}</text>
          <text class="perf-bar-label" x="${x + barW / 2}" y="${height - 6}" text-anchor="middle">${run.id}</text>
        `;
      })
      .join("");

    this.chartHost.innerHTML = `
      <svg viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" role="img" aria-label="Query timing per run">
        ${gridLines.join("")}
        ${bars}
      </svg>
    `;
  }
}
