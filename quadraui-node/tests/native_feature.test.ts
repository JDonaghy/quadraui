// Black-box coverage for `scripts/native_feature.ts`'s platform -> Cargo
// feature table -- the mapping `npm run build:native` (`scripts/
// build_native.ts`) drives `napi build --features <feature>` with. Pure
// data, no native addon needed, so this runs even against a checkout with
// no `.node` file built yet (unlike every other file under `tests/`, which
// `npm test`'s own `pretest` hook builds `dist/` for first).
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { nativeFeatureForPlatform } = require("../scripts/native_feature.ts");

test("darwin maps to the macos feature", () => {
  assert.equal(nativeFeatureForPlatform("darwin"), "macos");
});

test("win32 maps to the win feature", () => {
  assert.equal(nativeFeatureForPlatform("win32"), "win");
});

// Linux has no default feature here: GTK needs `libgtk-4-dev` installed
// and, to actually open a window, a display -- neither is guaranteed on
// every build host, so it stays an explicit `--features gtk`/`gtk-ext`
// rather than something this table picks silently. Every other
// `NodeJS.Platform` (`aix`, `freebsd`, `openbsd`, `sunos`, ...) has no
// native backend in this crate at all, so it falls into the same `null`
// bucket as `linux`.
for (const platform of ["linux", "aix", "freebsd", "openbsd", "sunos"]) {
  test(`${platform} has no default native feature`, () => {
    assert.equal(nativeFeatureForPlatform(platform), null);
  });
}
