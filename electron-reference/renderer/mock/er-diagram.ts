/**
 * Static mock ER diagram layout: four tables with fixed canvas
 * positions and a short column list each, plus the FK edges between
 * them. No layout algorithm — positions are hand-placed, same spirit
 * as the rest of this app's mocked data.
 */
export interface ErColumn {
  name: string;
  type: string;
  pk?: boolean;
  fk?: boolean;
}

export interface ErTable {
  id: string;
  title: string;
  x: number;
  y: number;
  width: number;
  columns: ErColumn[];
}

export interface ErEdge {
  from: { table: string; column: string };
  to: { table: string; column: string };
}

export const ER_TABLES: ErTable[] = [
  {
    id: "users",
    title: "users",
    x: 40,
    y: 40,
    width: 190,
    columns: [
      { name: "id", type: "INTEGER", pk: true },
      { name: "name", type: "TEXT" },
      { name: "email", type: "TEXT" },
      { name: "created_at", type: "TIMESTAMP" },
    ],
  },
  {
    id: "orders",
    title: "orders",
    x: 360,
    y: 40,
    width: 200,
    columns: [
      { name: "id", type: "INTEGER", pk: true },
      { name: "user_id", type: "INTEGER", fk: true },
      { name: "total_cents", type: "INTEGER" },
      { name: "placed_at", type: "TIMESTAMP" },
    ],
  },
  {
    id: "order_items",
    title: "order_items",
    x: 360,
    y: 280,
    width: 210,
    columns: [
      { name: "id", type: "INTEGER", pk: true },
      { name: "order_id", type: "INTEGER", fk: true },
      { name: "product_id", type: "INTEGER", fk: true },
      { name: "quantity", type: "INTEGER" },
    ],
  },
  {
    id: "products",
    title: "products",
    x: 700,
    y: 280,
    width: 190,
    columns: [
      { name: "id", type: "INTEGER", pk: true },
      { name: "sku", type: "TEXT" },
      { name: "name", type: "TEXT" },
      { name: "price_cents", type: "INTEGER" },
    ],
  },
];

export const ER_EDGES: ErEdge[] = [
  { from: { table: "orders", column: "user_id" }, to: { table: "users", column: "id" } },
  { from: { table: "order_items", column: "order_id" }, to: { table: "orders", column: "id" } },
  { from: { table: "order_items", column: "product_id" }, to: { table: "products", column: "id" } },
];
