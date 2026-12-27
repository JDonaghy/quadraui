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
// `--target`) is forwarded to `napi build` verbatim. `@napi-rs/cli`
// declares `--features`/`-F` as an array option and passes every
// occurrence through to cargo, so a second `--features` does not replace
// the first one -- it adds to it. This script therefore skips adding its
// own platform feature whenever the caller already passed `--features`,
// `-F` or `--all-features`, so the caller's choice is the only one cargo
// sees instead of being combined with this platform's default.
const { spawnSync } = require("node:child_process");
const { nativeFeatureForPlatform } = require("./native_feature.ts");

function hasFeaturesOverride(args: string[]): boolean {
  return args.some(
    (arg) =>
      arg === "--features" ||
      arg === "-F" ||
      arg.startsWith("--features=") ||
      arg.startsWith("-F=") ||
      arg === "--all-features",
  );
}

// Pure assembly of the `napi build` argv, split out from `main` so the
// debug/release, feature-injection and override rules are unit-testable
// without spawning `napi`. `warn` receives the no-default-feature message
// instead of calling `console.warn` directly, so a test can assert on it.
function buildArgs(
  argv: string[],
  platform: NodeJS.Platform,
  warn: (message: string) => void = console.warn,
): string[] {
  const debug = argv.includes("--debug");
  const extra = argv.filter((arg) => arg !== "--debug");
  const feature = nativeFeatureForPlatform(platform);
  const callerOverridesFeatures = hasFeaturesOverride(extra);

  const args = ["build", "--platform"];
  if (!debug) args.push("--release");
  if (callerOverridesFeatures) {
    // Caller already named its own `--features`/`-F`/`--all-features`;
    // adding this platform's feature too would not replace it, it would
    // combine with it, so leave it out entirely.
  } else if (feature) {
    args.push("--features", feature);
  } else {
    warn(
      `build:native: no default native feature for ${platform} -- this build will ` +
        "stay headless/TUI-only unless you pass one yourself, e.g.\n" +
        "  npm run build:native -- --features gtk-ext\n" +
        "(needs libgtk-4-dev >= 4.10 and, to actually open a window, a display). " +
        "See README.md's \"From source\" section.",
    );
  }
  args.push(...extra);
  return args;
}

function main(argv: string[]): number {
  const args = buildArgs(argv, process.platform);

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

module.exports = { main, buildArgs, hasFeaturesOverride };
