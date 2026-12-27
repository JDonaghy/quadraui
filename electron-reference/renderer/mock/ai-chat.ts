/** Scripted AI assistant replies — no real model call anywhere in this
 * app. A small set of SQL-flavored canned responses, matched loosely
 * against the user's message, plus a default fallback. */
export interface AiChip {
  label: string;
  title: string;
  body: string;
  /** The exact statement to insert into the editor when this chip is
   * clicked. Always stored explicitly here rather than parsed out of
   * `body`'s prose — `body` is popover display copy and may legitimately
   * contain several inline `<code>` fragments that aren't the full
   * query, so it is never a reliable source for what to insert. */
  sql: string;
}

export interface AiMessage {
  id: string;
  role: "user" | "assistant";
  markdown: string;
  chips?: AiChip[];
}

let seq = 0;
function nextId(): string {
  seq += 1;
  return `msg-${seq}`;
}

export function initialMessages(): AiMessage[] {
  return [
    {
      id: nextId(),
      role: "assistant",
      markdown:
        "Hi! I'm a **scripted** demo assistant — ask me about slow queries, indexes, or the schema and I'll show a canned, SQL-flavored reply.",
    },
  ];
}

export function userMessage(text: string): AiMessage {
  return { id: nextId(), role: "user", markdown: text };
}

/** The actual SQL a chip should insert when clicked — always `chip.sql`,
 * the explicit full statement stored on the chip definition itself. */
export function chipSql(chip: AiChip): string {
  return chip.sql;
}

const RULES: { test: RegExp; reply: () => AiMessage }[] = [
  {
    test: /slow|index|perf|speed/i,
    reply: () => ({
      id: nextId(),
      role: "assistant",
      markdown:
        "That query is probably doing a sequential scan. A few things to check:\n\n" +
        "- Is there an index on the column in your `WHERE` clause?\n" +
        "- Does `EXPLAIN ANALYZE` show a **Seq Scan** instead of an **Index Scan**?\n" +
        "- Are you filtering on a function result (e.g. `lower(email)`), which needs a matching expression index?\n\n" +
        "Try one of these next:",
      chips: [
        {
          label: "CREATE INDEX idx_orders_user_id",
          title: "Suggested index",
          body: "Speeds up lookups and joins filtered by <code>user_id</code> on <code>orders</code>. Safe to run online on Postgres with <code>CONCURRENTLY</code>.",
          sql: "CREATE INDEX CONCURRENTLY idx_orders_user_id ON orders (user_id);",
        },
        {
          label: "EXPLAIN ANALYZE SELECT ...",
          title: "Explain the plan",
          body: "Shows the real execution plan and timing so you can confirm whether an index is actually being used.",
          sql: "EXPLAIN ANALYZE SELECT * FROM orders WHERE user_id = 1;",
        },
      ],
    }),
  },
  {
    test: /join/i,
    reply: () => ({
      id: nextId(),
      role: "assistant",
      markdown:
        "For joining `orders` to `users`, the usual shape is:\n\n" +
        "- Join on `orders.user_id = users.id`\n" +
        "- Filter early, before the join, when you can\n" +
        "- Alias both tables (`o`, `u`) so the query reads cleanly\n\n" +
        "Here's a chip with the exact query:",
      chips: [
        {
          label: "SELECT u.name, o.total_cents ...",
          title: "Suggested query",
          body: "<code>SELECT u.name, o.total_cents FROM orders o JOIN users u ON u.id = o.user_id;</code>",
          sql: "SELECT u.name, o.total_cents FROM orders o JOIN users u ON u.id = o.user_id;",
        },
      ],
    }),
  },
  {
    test: /schema|table|column/i,
    reply: () => ({
      id: nextId(),
      role: "assistant",
      markdown:
        "This connection has `users`, `orders`, and `products` in `public`. Want a closer look?\n\n" +
        "- Open the **ER diagram** tab to see how they relate\n" +
        "- Or use **Compare schema...** from a table's right-click menu to diff two versions",
      chips: [
        {
          label: "SELECT * FROM information_schema.columns",
          title: "List columns",
          body: "A real Postgres client would run this against <code>information_schema</code> to list every column and type for the current schema.",
          sql: "SELECT * FROM information_schema.columns WHERE table_schema = 'public';",
        },
      ],
    }),
  },
];

const DEFAULT_REPLY = () => ({
  id: nextId(),
  role: "assistant" as const,
  markdown:
    "I'm a scripted demo, so I only know a few canned topics — try asking about a **slow query**, a **join**, or the **schema**.",
});

export function craftReply(userText: string): AiMessage {
  for (const rule of RULES) {
    if (rule.test.test(userText)) return rule.reply();
  }
  return DEFAULT_REPLY();
}
