// Black-box coverage for `scripts/build_native.ts`'s `buildArgs` --
// the pure assembly of the `napi build` argv `npm run build:native`
// drives. Exercises the debug/release switch, this platform's own
// feature injection, and the override rule: a caller-supplied
// `--features`/`-F`/`--all-features` must be the only one cargo sees,
// never combined with this platform's default (`@napi-rs/cli` passes
// every `--features` occurrence through to cargo instead of keeping
// only the last one).
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { buildArgs } = require("../scripts/build_native.ts");

test("release build on darwin adds --release and the macos feature", () => {
  const args = buildArgs([], "darwin");
  assert.deepEqual(args, ["build", "--platform", "--release", "--features", "macos"]);
});

test("--debug skips --release but still adds the platform feature", () => {
  const args = buildArgs(["--debug"], "darwin");
  assert.deepEqual(args, ["build", "--platform", "--features", "macos"]);
});

test("a platform with no default feature warns and adds no --features", () => {
  const warnings: string[] = [];
  const args = buildArgs([], "linux", (message: string) => warnings.push(message));
  assert.deepEqual(args, ["build", "--platform", "--release"]);
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /no default native feature for linux/);
});

for (const overrideFlag of ["--features", "-F", "--features=gtk", "-F=gtk", "--all-features"]) {
  test(`a caller --features override (${overrideFlag}) suppresses this platform's own feature`, () => {
    const extra = overrideFlag.includes("=") ? [overrideFlag] : [overrideFlag, "gtk"];
    const args = buildArgs(extra, "darwin");
    assert.equal(
      args.filter((arg: string) => arg === "--features" || arg === "-F").length,
      extra.filter((arg: string) => arg === "--features" || arg === "-F").length,
    );
    assert.deepEqual(args, ["build", "--platform", "--release", ...extra]);
  });
}

test("extra forwarded args land after the platform's own --features", () => {
  const args = buildArgs(["--target", "x86_64-pc-windows-msvc"], "darwin");
  assert.deepEqual(args, [
    "build",
    "--platform",
    "--release",
    "--features",
    "macos",
    "--target",
    "x86_64-pc-windows-msvc",
  ]);
});
