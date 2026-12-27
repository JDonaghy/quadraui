/**
 * Static mock connection list. Shape matches `CONNECTIONS` in the
 * quadraui reference port (`db_client_app.rs`): two connections, each
 * with one schema and a fixed table list. New connections created via
 * the "New Connection" dialog are appended at runtime (see `app.ts`),
 * same as the Rust app's `connect_new_connection`; nothing here ever
 * reaches a real network.
 */

export type ConnectionType = "sqlite" | "postgres" | "mysql";

export interface ConnectionDef {
  id: string;
  name: string;
  type: ConnectionType;
  schema: string;
  tables: string[];
  host: string;
  port: number;
  user: string;
  ssl: boolean;
}

export const CONNECTIONS: ConnectionDef[] = [
  {
    id: "local-postgres",
    name: "Local Postgres",
    type: "postgres",
    schema: "public",
    tables: ["users", "orders", "products"],
    host: "localhost",
    port: 5432,
    user: "postgres",
    ssl: false,
  },
  {
    id: "analytics-ro",
    name: "Analytics (read-only)",
    type: "postgres",
    schema: "analytics",
    tables: ["events", "sessions"],
    host: "analytics.internal",
    port: 5432,
    user: "readonly",
    ssl: true,
  },
];

export function allTableNames(): string[] {
  return CONNECTIONS.flatMap((c) => c.tables);
}

export function connectionTypeLabel(type: ConnectionType): string {
  switch (type) {
    case "sqlite":
      return "SQLite";
    case "postgres":
      return "Postgres";
    case "mysql":
      return "MySQL";
  }
}
