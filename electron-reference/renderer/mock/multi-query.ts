/** Mock multi-statement query: three independent result sets, as if a
 * single "Run" had executed three `SELECT`s back to back. */
export interface ResultSetDef {
  label: string;
  columns: string[];
  rows: string[][];
}

export const MULTI_QUERY_SQL = `SELECT id, name, email FROM users LIMIT 3;
SELECT id, user_id, total_cents FROM orders LIMIT 2;
SELECT sku, name, price_cents FROM products;`;

export function multiQueryResultSets(): ResultSetDef[] {
  return [
    {
      label: "Result Set 1 — users",
      columns: ["id", "name", "email"],
      rows: [
        ["1", "Ada Lovelace", "ada@example.com"],
        ["2", "Grace Hopper", "grace@example.com"],
        ["3", "Alan Turing", "alan@example.com"],
      ],
    },
    {
      label: "Result Set 2 — orders",
      columns: ["id", "user_id", "total_cents"],
      rows: [
        ["101", "1", "4299"],
        ["102", "2", "1500"],
      ],
    },
    {
      label: "Result Set 3 — products",
      columns: ["sku", "name", "price_cents"],
      rows: [
        ["SKU-100", "Keyboard", "7999"],
        ["SKU-200", "Mouse", "2999"],
      ],
    },
  ];
}
