// `npm run build`/`npm run build:debug` (`napi build --platform
// [--release]`, no `--features`) always produce the headless/TUI-only
// addon -- none of `gtk`/`macos`/`win` is a Cargo `default` feature (see
// `Cargo.toml`'s own comment), so `QuiApp.startNative` on that addon
// raises `NoNativeBackendError` even on a host that could open a real
// window. This script is the fix a from-source build (a git-pinned
// consumer, or a local checkout) runs instead, to get a real window on
// this host with no feature name to look up first:
//
//     npm run build:native         # release build, this platform's own feature
//     npm run build:native:debug   # unoptimized, faster iteration
//
// `scripts/native_feature.ts`'s `nativeFeatureForPlatform` is the
// platform -> feature table this reads (`macos` on `darwin`, `win` on
// `win32`); any extra argument after `--` (e.g. `-- --features gtk-ext`
// once Linux's own GTK dev headers are installed, or a cross-compile
// `--target`) is forwarded to `napi build` verbatim, after the feature
// flag this script already added -- napi-rs's own CLI takes the last
// `--features` it sees, so a caller that wants a different feature than
// this platform's default passes its own and it wins.
const { spawnSync } = require("node:child_process");
const { nativeFeatureForPlatform } = require("./native_feature.ts");

function main(argv: string[]): number {
  const debug = argv.includes("--debug");
  const extra = argv.filter((arg) => arg !== "--debug");
  const feature = nativeFeatureForPlatform(process.platform);

  const args = ["build", "--platform"];
  if (!debug) args.push("--release");
  if (feature) {
    args.push("--features", feature);
  } else {
    console.warn(
      `build:native: no default native feature for ${process.platform} -- this build will ` +
        "stay headless/TUI-only unless you pass one yourself, e.g.\n" +
        "  npm run build:native -- --features gtk-ext\n" +
        "(needs libgtk-4-dev >= 4.10 and, to actually open a window, a display). " +
        "See README.md's \"From source\" section.",
    );
  }
  args.push(...extra);

  // `npm run build`/`npm run build:debug` invoke `napi` directly (no
  // `npx`) for the same reason -- an `npm run` script's PATH already has
  // `node_modules/.bin` (this package's own `@napi-rs/cli` devDependency)
  // prepended, so there is no registry lookup to accidentally trigger the
  // way a bare `npx napi` can when npm's local cache has nothing cached
  // for it yet.
  const result = spawnSync("napi", args, {
    stdio: "inherit",
    shell: process.platform === "win32",
  });
  if (result.error) throw result.error;
  return result.status ?? 1;
}

if (require.main === module) {
  process.exit(main(process.argv.slice(2)));
}

module.exports = { main };
