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
const { test } = require("node:test");
const assert = require("node:assert/strict");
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

test(
  "startNative does not raise NoNativeBackendError once a native feature is compiled in",
  { skip: nativeBackend === null && "built with no gtk/macos/win feature" },
  () => {
    const app = new QuiApp(10, 5);
    try {
      app.startNative();
    } catch (err) {
      assert.ok(
        !(err instanceof NoNativeBackendError),
        `startNative raised NoNativeBackendError even though nativeBackend() reported ${JSON.stringify(nativeBackend)}`,
      );
    } finally {
      // Harmless no-op if `startNative` above never actually opened a live
      // session (e.g. the `InternalError` cross-feature-typecheck arm) --
      // see `QuiApp.stopLive`'s own doc.
      app.stopLive();
    }
  },
);
