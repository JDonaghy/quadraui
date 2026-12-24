// The platform -> Cargo feature mapping `scripts/build_native.ts` drives
// `napi build` with, and the one `tests/native_feature.test.ts` asserts
// against directly (no native addon needed -- this is pure data, not a
// build step). Mirrors `.github/workflows/quadraui-node-build.yml`'s own
// `BUILD_ARGS` matrix expression and `quadraui-node-release.yml`'s
// `build_matrix` (`--features macos` on `darwin-arm64`, `--features win`
// on `win32-x64-msvc`) -- this is that same per-platform choice, callable
// from a local `npm run build:native` instead of only from CI's own
// hardcoded per-leg `env:`.
//
// Linux has no entry: GTK (`gtk`/`gtk-ext`) needs `libgtk-4-dev` installed
// and, to actually open a window rather than just type-check, a display --
// neither is guaranteed on every Linux build host, so opting in stays an
// explicit `--features gtk`/`gtk-ext` rather than a silent default. See
// `README.md`'s "From source" section.
function nativeFeatureForPlatform(platform: NodeJS.Platform): string | null {
  if (platform === "darwin") return "macos";
  if (platform === "win32") return "win";
  return null;
}

module.exports = { nativeFeatureForPlatform };
