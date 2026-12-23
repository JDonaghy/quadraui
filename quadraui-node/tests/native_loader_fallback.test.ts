// Black-box coverage for `js/index.ts`'s `loadNative()`: on the
// `linux-x64-gnu` platform the loader tries a GTK-enabled addon
// (`quadraui-node-gtk.linux-x64-gnu.node`, built with the `gtk-ext`
// feature) before falling back to `../index.js`'s own generated loader,
// which resolves to the GTK-free addon. See that function's own doc
// (`quadraui-node/js/index.ts`) and `quadraui-py/docs/
// LINUX_NATIVE_WHEELS.md` for the Python analog this mirrors.
//
// Runs entirely out of an isolated temp copy of the built package (`dist/
// index.js`, the generated `../index.js`, and the two `.node` files) --
// never the real, checked-out `quadraui-node/quadraui-node-gtk.linux-x64-
// gnu.node` other test files (`tests/native_backend.test.ts`, `tests/
// live_runner_gtk.test.ts`) may be loading for real at the same time:
// `node --test` runs every test file as its own concurrent process by
// default, and this repo's own real GTK addon is one shared file on disk,
// so overwriting it in place here would race whichever of those is
// mid-`dlopen()` on it in a sibling process. Copying it once up front
// means every scenario below mutates only its own private copy.
//
// The fallback target is whatever addon sits at the plain
// `quadraui-node.linux-x64-gnu.node` name. Normally that is the GTK-free
// build (`nativeBackend()` reports `null`), but the release workflow's
// `linux-x64-gnu-gtk` leg builds its GTK addon under that plain name with
// no GTK-free sibling, so there the fallback reports `"gtk"`. The fallback
// scenarios therefore expect whatever the plain addon reports when loaded
// directly, and the "expected null" check runs only when a GTK-free addon
// is actually present.
//
// Runs only on `linux`/`x64` -- the one platform/arch `loadNative()`
// branches on; every other host reaches `../index.js` unconditionally, so
// there is no fallback path to cover there.
const { test, before, after } = require("node:test");
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const skip =
  (process.platform !== "linux" || process.arch !== "x64") &&
  `loadNative()'s GTK-fallback branch only runs on linux-x64 (this host is ${process.platform}-${process.arch})`;

const PKG_ROOT = path.join(__dirname, "..");
const PLAIN_BINARY = path.join(PKG_ROOT, "quadraui-node.linux-x64-gnu.node");

let sandbox: string;
let sandboxGtkCandidate: string;
let plainBackend: string;

// What the plain addon reports when `require()`d directly, bypassing
// `loadNative()` -- the value every fallback scenario must reproduce.
function rawBackendInChildProcess(nodeFile: string): string {
  const result = spawnSync(
    process.execPath,
    ["-e", `console.log(String(require(${JSON.stringify(nodeFile)}).QuiApp.nativeBackend()));`],
    { encoding: "utf8", timeout: 30_000 },
  );
  assert.equal(
    result.status,
    0,
    `loading ${nodeFile} directly failed (status ${result.status}, signal ${result.signal}): ` +
      `stdout=${result.stdout ?? ""} stderr=${result.stderr ?? ""}`,
  );
  return (result.stdout ?? "").trim();
}

before(() => {
  if (skip) return;
  sandbox = fs.mkdtempSync(path.join(os.tmpdir(), "quadraui-node-loader-fallback-"));
  fs.mkdirSync(path.join(sandbox, "dist", "app"), { recursive: true });
  fs.copyFileSync(path.join(PKG_ROOT, "index.js"), path.join(sandbox, "index.js"));
  fs.copyFileSync(path.join(PKG_ROOT, "dist", "index.js"), path.join(sandbox, "dist", "index.js"));
  // `dist/index.js` requires `./app/host` (see `js/index.ts`'s own doc on
  // why platform/env lookups route through there) -- its one real,
  // non-type-only dependency under `dist/app/`.
  fs.copyFileSync(path.join(PKG_ROOT, "dist", "app", "host.js"), path.join(sandbox, "dist", "app", "host.js"));
  fs.copyFileSync(PLAIN_BINARY, path.join(sandbox, "quadraui-node.linux-x64-gnu.node"));
  sandboxGtkCandidate = path.join(sandbox, "quadraui-node-gtk.linux-x64-gnu.node");
  plainBackend = rawBackendInChildProcess(PLAIN_BINARY);
});

after(() => {
  if (sandbox) fs.rmSync(sandbox, { recursive: true, force: true });
});

function nativeBackendInChildProcess(): string {
  const entry = path.join(sandbox, "dist", "index.js");
  const result = spawnSync(
    process.execPath,
    ["-e", `console.log(String(require(${JSON.stringify(entry)}).QuiApp.nativeBackend()));`],
    { encoding: "utf8", timeout: 30_000 },
  );
  assert.equal(
    result.status,
    0,
    `child process did not exit cleanly (status ${result.status}, signal ${result.signal}): ` +
      `stdout=${result.stdout ?? ""} stderr=${result.stderr ?? ""}`,
  );
  return (result.stdout ?? "").trim();
}

test(
  "loadNative() falls back to the GTK-free addon when the GTK candidate fails to load",
  { skip },
  () => {
    fs.writeFileSync(sandboxGtkCandidate, "this is not a native addon\n");
    const reported = nativeBackendInChildProcess();
    assert.equal(
      reported,
      plainBackend,
      `nativeBackend() reported ${JSON.stringify(reported)}; expected the fallback addon (${plainBackend}) once the GTK candidate fails to load`,
    );
  },
);

test(
  "loadNative() falls back to the GTK-free addon when the GTK candidate is simply absent",
  { skip },
  () => {
    fs.rmSync(sandboxGtkCandidate, { force: true });
    const reported = nativeBackendInChildProcess();
    assert.equal(reported, plainBackend);
  },
);

test(
  "loadNative() falls back to the GTK-free addon when the GTK candidate is an empty file",
  { skip },
  () => {
    // An empty file still exists (`fs.existsSync` is true), so this
    // exercises a different `require()` failure mode than the corrupt
    // non-addon content above (an empty ELF has nothing to `dlopen`).
    fs.writeFileSync(sandboxGtkCandidate, Buffer.alloc(0));
    const reported = nativeBackendInChildProcess();
    assert.equal(reported, plainBackend);
  },
);

const realGtkBinary = path.join(PKG_ROOT, "quadraui-node-gtk.linux-x64-gnu.node");
const hasRealGtkBinary = !skip && fs.existsSync(realGtkBinary);

test(
  "loadNative() loads the GTK candidate (not the fallback) when it is a real addon",
  { skip: skip || (!hasRealGtkBinary && "no quadraui-node-gtk.linux-x64-gnu.node built locally (npm run build:debug -- --features gtk-ext)") },
  () => {
    // Only ever *reads* the real, shared addon (into this test's own
    // sandbox copy) -- never writes to it -- so this has none of the
    // race this file's own header doc describes for the fallback
    // scenarios above, which do write to their sandbox's copy.
    fs.copyFileSync(realGtkBinary, sandboxGtkCandidate);
    const reported = nativeBackendInChildProcess();
    assert.equal(reported, "gtk");
  },
);

test(
  "the plain linux-x64-gnu addon is the GTK-free fallback when a GTK sibling ships beside it",
  {
    skip:
      skip ||
      (!hasRealGtkBinary &&
        "no quadraui-node-gtk.linux-x64-gnu.node beside the plain addon, so the plain addon may itself be the GTK build"),
  },
  () => {
    assert.equal(plainBackend, "null");
  },
);
