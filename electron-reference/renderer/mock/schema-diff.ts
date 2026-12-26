import { columnsFor, ColumnDef } from "./schema";

/**
 * Deterministic mock schema diff: takes a table's current column list
 * (the same `columnsFor` the editor/results already use) as the "left"
 * side, and derives a synthetic "modified" column list as the "right"
 * side by applying a fixed set of transformations — a type change on
 * the first non-PK column, a dropped column, and an added column. No
 * two real schemas are compared; this is enough to render a real
 * added/removed/changed diff for any table in the sidebar.
 */
export type DiffStatus = "added" | "removed" | "changed" | "same";

export interface DiffRow {
  status: DiffStatus;
  left: ColumnDef | null;
  right: ColumnDef | null;
}

export interface SchemaDiff {
  table: string;
  leftLabel: string;
  rightLabel: string;
  rows: DiffRow[];
}

export function buildSchemaDiff(table: string, leftLabel: string, rightLabel: string): SchemaDiff {
  const left = columnsFor(table);
  if (left.length === 0) {
    return { table, leftLabel, rightLabel, rows: [] };
  }

  const right: ColumnDef[] = left.map((c) => ({ ...c }));

  // Change the type of the first non-PK column.
  const changeIdx = right.findIndex((c) => !c.type.includes("PK"));
  if (changeIdx >= 0) {
    const current = right[changeIdx];
    right[changeIdx] = {
      ...current,
      type: current.type === "TEXT" ? "VARCHAR(255)" : current.type === "TIMESTAMP" ? "TIMESTAMPTZ" : `${current.type} NOT NULL`,
    };
  }

  // Drop the last column.
  const dropped = right.pop();

  // Add two new columns.
  right.push({ name: "updated_at", type: "TIMESTAMPTZ" });
  right.push({ name: "metadata", type: "JSONB" });

  const rows: DiffRow[] = [];
  const rightByName = new Map(right.map((c) => [c.name, c]));
  const leftNames = new Set(left.map((c) => c.name));

  left.forEach((col, i) => {
    if (dropped && col.name === dropped.name && i === left.length - 1) {
      rows.push({ status: "removed", left: col, right: null });
      return;
    }
    const match = rightByName.get(col.name);
    if (!match) {
      rows.push({ status: "removed", left: col, right: null });
    } else if (match.type !== col.type) {
      rows.push({ status: "changed", left: col, right: match });
    } else {
      rows.push({ status: "same", left: col, right: match });
    }
  });

  right.forEach((col) => {
    if (!leftNames.has(col.name)) {
      rows.push({ status: "added", left: null, right: col });
    }
  });

  return { table, leftLabel, rightLabel, rows };
}
