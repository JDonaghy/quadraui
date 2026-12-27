/**
 * Static mock table schema. Mirrors `columns_for` in the quadraui
 * reference port (`quadraui/examples/common/db_client_app.rs`) so this
 * Electron app and the quadraui port show the same shape — no network
 * calls, no real SQL engine anywhere in this app.
 */

export interface ColumnDef {
  name: string;
  type: string;
}

export const TABLE_COLUMNS: Record<string, ColumnDef[]> = {
  users: [
    { name: "id", type: "INTEGER PK" },
    { name: "name", type: "TEXT" },
    { name: "email", type: "TEXT" },
    { name: "created_at", type: "TIMESTAMP" },
  ],
  orders: [
    { name: "id", type: "INTEGER PK" },
    { name: "user_id", type: "INTEGER FK" },
    { name: "total_cents", type: "INTEGER" },
    { name: "placed_at", type: "TIMESTAMP" },
  ],
  products: [
    { name: "id", type: "INTEGER PK" },
    { name: "sku", type: "TEXT" },
    { name: "name", type: "TEXT" },
    { name: "price_cents", type: "INTEGER" },
  ],
  events: [
    { name: "id", type: "INTEGER PK" },
    { name: "name", type: "TEXT" },
    { name: "user_id", type: "INTEGER" },
    { name: "occurred_at", type: "TIMESTAMP" },
  ],
  sessions: [
    { name: "id", type: "INTEGER PK" },
    { name: "user_id", type: "INTEGER" },
    { name: "started_at", type: "TIMESTAMP" },
    { name: "duration_s", type: "INTEGER" },
  ],
};

export function columnsFor(table: string): ColumnDef[] {
  return TABLE_COLUMNS[table] ?? [];
}
