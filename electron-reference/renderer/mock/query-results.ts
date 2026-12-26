/**
 * Static mock query results. Rows mirror `rows_for` in the quadraui
 * reference port — small, deterministic sample data, no query engine.
 */

export const TABLE_ROWS: Record<string, string[][]> = {
  users: [
    ["1", "Ada Lovelace", "ada@example.com", "2024-01-03"],
    ["2", "Grace Hopper", "grace@example.com", "2024-01-09"],
    ["3", "Alan Turing", "alan@example.com", "2024-02-14"],
  ],
  orders: [
    ["101", "1", "4299", "2024-03-01"],
    ["102", "2", "1500", "2024-03-02"],
  ],
  products: [
    ["1", "SKU-100", "Keyboard", "7999"],
    ["2", "SKU-200", "Mouse", "2999"],
  ],
  events: [
    ["1", "page_view", "1", "09:00:01"],
    ["2", "click", "1", "09:00:04"],
  ],
  sessions: [["1", "1", "08:59:50", "612"]],
};

export function rowsFor(table: string): string[][] {
  return TABLE_ROWS[table] ?? [];
}

/** Deterministic mock timing, scaled by result size, so repeat runs on
 * the same table don't visibly jitter. */
export function mockQueryMs(rowCount: number): number {
  return 4 + rowCount * 3;
}

export function defaultQueryFor(table: string): string {
  return `SELECT * FROM ${table} LIMIT 100;`;
}
