// Black-box coverage for `./host.ts`'s own promise: every other file under
// `js/app/` is meant to run unmodified against a future `quadraui-wasm`
// facade (`quadraui/docs/WEB_GATEWAY_PROPOSAL.md` §6.3), so none of them may
// reach for a Node global directly -- scheduling (`setImmediate`), binary
// data (`Buffer`), platform/env (`process`), or a `node:`-scheme import,
// all of which route through `./host.ts` instead. `./hotReload.ts` is the
// one file excluded by name -- it is Node-only by design (`require()`s and
// `fs.stat()`s real files), never meant to run anywhere else.
//
// Scans the checked-in TypeScript source (`js/app/*.ts`), not the compiled
// `dist/` output, so this catches a regression as soon as it is written,
// with no build step required first.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const APP_DIR = path.join(__dirname, "..", "js", "app");
const EXCLUDED = new Set(["host.ts", "hotReload.ts"]);

const sharedFiles = fs
  .readdirSync(APP_DIR)
  .filter((name: string) => name.endsWith(".ts") && !EXCLUDED.has(name));

/** Strips `//...` and `/*...*\/` comments, so a token only mentioned in prose (this file's own doc comments included) never counts as a reference. */
function stripComments(source: string): string {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
}

const FORBIDDEN: ReadonlyArray<{ name: string; pattern: RegExp }> = [
  { name: "setImmediate", pattern: /\bsetImmediate\s*\(/ },
  { name: "Buffer", pattern: /\bBuffer\b/ },
  { name: "process", pattern: /\bprocess\s*\./ },
  { name: 'a "node:" import/require', pattern: /\bnode:[a-z/]+/ },
];

assert.ok(sharedFiles.length > 0, `no shared files found under ${APP_DIR}`);

for (const file of sharedFiles) {
  test(`${file} does not reference a Node global directly`, () => {
    const source = stripComments(fs.readFileSync(path.join(APP_DIR, file), "utf8"));
    for (const { name, pattern } of FORBIDDEN) {
      assert.ok(
        !pattern.test(source),
        `js/app/${file} references ${name} directly; route it through ./host.ts instead`,
      );
    }
  });
}
