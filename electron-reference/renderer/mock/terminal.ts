/** Canned responses for the mock psql-style Terminal tab. Scrollback
 * only — no real command parsing, just enough pattern-matching to feel
 * like a live session. */
export const TERMINAL_WELCOME = [
  'psql (14.9, mock session)',
  'Type "help" for help.',
  "",
];

export function fakeResponseFor(command: string): string[] {
  const trimmed = command.trim();
  const lower = trimmed.toLowerCase();

  if (trimmed.length === 0) return [];

  if (lower === "help") {
    return [
      "You are using psql, the command-line interface to PostgreSQL.",
      "Type:  \\copyright for distribution terms",
      "       \\h for help with SQL commands",
      "       \\q to quit",
    ];
  }
  if (lower === "\\dt") {
    return [
      "          List of relations",
      " Schema |   Name   | Type  |  Owner",
      "--------+----------+-------+----------",
      " public | users    | table | postgres",
      " public | orders   | table | postgres",
      " public | products | table | postgres",
      "(3 rows)",
    ];
  }
  if (lower === "\\q" || lower === "exit") {
    return ["(this mock session stays open — close the panel instead)"];
  }
  if (lower.startsWith("select")) {
    return [
      " id |     name      |      email        ",
      "----+---------------+--------------------",
      "  1 | Ada Lovelace  | ada@example.com",
      "  2 | Grace Hopper  | grace@example.com",
      "(2 rows)",
    ];
  }
  if (lower.startsWith("insert") || lower.startsWith("update") || lower.startsWith("delete")) {
    return [lower.startsWith("insert") ? "INSERT 0 1" : lower.startsWith("update") ? "UPDATE 1" : "DELETE 1"];
  }
  if (!trimmed.endsWith(";") && /^[a-z\\]/i.test(trimmed)) {
    return [`psql: error: ${trimmed.split(/\s+/)[0]}: command not found`];
  }
  return [`ERROR:  syntax error at or near "${trimmed.split(/\s+/)[0]}"`];
}
