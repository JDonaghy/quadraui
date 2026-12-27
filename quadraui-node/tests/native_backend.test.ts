// Black-box coverage for `QuiApp.nativeBackend()`'s build-report surface and
// the one error boundary it decides: `startNative` raises
// `NoNativeBackendError` exactly when no native feature is compiled in.
//
// `tests/live_runner.test.ts` already covers the "no feature" side of that
// boundary (and that the headless app stays usable afterwards), and
// `tests/live_runner_{gtk,macos,win}.test.ts` each cover a live session on
// their own backend -- this file is the one place that explicitly asserts
// the *other* side of the boundary for whichever native feature a build
// happens to carry, without opening a real window: that `startNative`
// does not raise `NoNativeBackendError` once a native feature is enabled,
// no matter which of the three it is or what platform it is running on
// (a `macos`/`win` feature enabled on the "wrong" `target_os` -- a
// cross-feature typecheck build -- raises `InternalError` instead, which
// this file's assertion also has to tolerate).
//
// Runs unconditionally (no `{ skip }}`): every one of the three prebuilts
// `@quadraui/node` ships, plus a plain source build with none of
// `gtk`/`macos`/`win` enabled, lands in exactly one of this file's two
// `test()` blocks below.
//
// The second block's real `startNative()` call runs in its own spawned
// child process (`node -e`), exactly the way `tests/live_runner_win.test.ts`/
// `tests/live_runner_macos.test.ts`/`tests/live_runner_gtk.test.ts` each
// isolate their own live sessions -- see those files' own header docs for
// why: a backend/OS-level failure down in `WinRunner`/`MacRunner` (a real
// window, a real render target) can abort the process outright rather than
// unwind as a catchable JS exception, and this file's own process is the
// one `node --test` keeps every *other* test file's result in. Isolating
// it here means that kind of failure surfaces as this one test failing
// with a clear exit status instead of silently taking the rest of this
// `node --test` run down with it.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { QuiApp, NoNativeBackendError } = require("@quadraui/node");

const nativeBackend: string | null = QuiApp.nativeBackend();

test("nativeBackend() reports one of the known native features, or none", () => {
  assert.ok(
    nativeBackend === null || ["gtk", "macos", "win"].includes(nativeBackend),
    `nativeBackend() reported an unrecognized value: ${JSON.stringify(nativeBackend)}`,
  );
});

test(
  "startNative raises NoNativeBackendError when no native feature is compiled in",
  { skip: nativeBackend !== null && `built with the ${nativeBackend} native feature` },
  () => {
    const app = new QuiApp(10, 5);
    assert.throws(
      () => app.startNative(),
      (err: unknown) => err instanceof NoNativeBackendError,
    );
  },
);

// On macOS/Windows the message names the exact feature this host could
// build with (`macos`/`win`) and the `build:native` script that passes
// it, rather than the generic three-feature list every other platform's
// message still uses -- see `src/lib.rs`'s `start_native`'s own doc.
test(
  "NoNativeBackendError names the macos/win feature and build:native on macOS/Windows",
  {
    skip:
      (nativeBackend !== null && `built with the ${nativeBackend} native feature`) ||
      (process.platform !== "darwin" &&
        process.platform !== "win32" &&
        `not darwin/win32 (${process.platform})`),
  },
  () => {
    const app = new QuiApp(10, 5);
    const expectedFeature = process.platform === "darwin" ? "macos" : "win";
    try {
      app.startNative();
      assert.fail("startNative did not raise");
    } catch (err) {
      assert.ok(err instanceof NoNativeBackendError);
      assert.match((err as Error).message, /build:native/);
      assert.match((err as Error).message, new RegExp(`\\b${expectedFeature}\\b`));
    }
  },
);

const indexPath = require.resolve("@quadraui/node");

test(
  "startNative does not raise NoNativeBackendError once a native feature is compiled in",
  { skip: nativeBackend === null && "built with no gtk/macos/win feature" },
  () => {
    // The spawned script below reports the caught error by its
    // constructor name rather than returning it: an `Error` instance
    // never crosses the process boundary `spawnSync` draws, only the
    // `stdout` text it prints.
    const body = `
      const { QuiApp } = require(${JSON.stringify(indexPath)});
      const app = new QuiApp(10, 5);
      try {
        app.startNative();
        console.log("THREW:none");
      } catch (err) {
        console.log("THREW:" + (err && err.constructor && err.constructor.name));
      } finally {
        // Harmless no-op if \`startNative\` above never actually opened a
        // live session (e.g. the \`InternalError\` cross-feature-typecheck
        // arm) -- see \`QuiApp.stopLive\`'s own doc.
        app.stopLive();
      }
    `;
    const result = spawnSync(process.execPath, ["-e", body], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 30_000,
    });
    const stdout = result.stdout ?? "";
    assert.equal(
      result.status,
      0,
      `script did not exit cleanly (status ${result.status}, signal ${result.signal}): ` +
        `stdout=${stdout} stderr=${result.stderr ?? ""}`,
    );
    assert.doesNotMatch(
      stdout,
      /THREW:NoNativeBackendError/,
      `startNative raised NoNativeBackendError even though nativeBackend() reported ${JSON.stringify(nativeBackend)}`,
    );
  },
);
