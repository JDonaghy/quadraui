/** Mock query-timing history for the Performance tab's bar chart. */
export interface PerfRun {
  id: number;
  label: string;
  ms: number;
}

let seq = 0;
function nextRun(ms: number): PerfRun {
  seq += 1;
  return { id: seq, label: `Run ${seq}`, ms };
}

export function initialRuns(): PerfRun[] {
  seq = 0;
  return [42, 58, 39, 71, 64, 47, 83, 55].map(nextRun);
}

/** Deterministic-feeling but varied next timing, loosely orbiting the
 * trailing average so the chart doesn't look like pure noise. */
export function mockNextRunMs(history: PerfRun[]): number {
  const avg = history.length > 0 ? history.reduce((a, r) => a + r.ms, 0) / history.length : 55;
  const jitter = (Math.sin(history.length * 1.37 + Date.now() / 5000) + 1) * 0.5;
  return Math.round(avg * (0.7 + jitter * 0.6));
}

export function appendRun(history: PerfRun[], ms: number): PerfRun[] {
  const next = [...history, nextRun(ms)];
  return next.length > 10 ? next.slice(next.length - 10) : next;
}
