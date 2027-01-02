// Hand-maintained facade over the native napi-rs addon this package builds
// at `../index.js`/`../index.d.ts`/`../*.node` (via `npm run build`, which
// runs `napi build --platform --release` -- see package.json's `build`
// script). Those three are generated build artifacts, not checked in; a
// consumer's import path never names the generated loader directly, and
// any future TS-only ergonomics (overloads, a narrower public type) have
// exactly one place to be added without touching the generated file.
//
// `npm run build:dist` (also the `prepack` hook) compiles every module
// under `js/` with `tsconfig.build.json` into `dist/`: CommonJS JavaScript
// plus a generated `.d.ts` for each one. Every `exports` entry in
// `package.json` points into `dist/`, so the root entry and the app layer
// load this one compiled module and share one set of error classes. The
// in-repo tests and examples import the package by its own name and run
// against that same `dist/` build.
declare function require(id: string): unknown;

import type { Chat, ChatEvent, ShellConfigDescriptor, StyledText, Workspace, WorkspaceEvent } from "./wire";
import * as host from "./app/host";

type NativeModule = typeof import("../index.js");

/**
 * On the `linux-x64-gnu` platform package only, tries the GTK-enabled addon
 * variant before falling back to `../index.js`'s own generated loader --
 * mirrors `quadraui-py/python/quadraui/_ext.py`'s `_quadraui_gtk` /
 * `_quadraui` load-with-fallback (see `quadraui-py/docs/
 * LINUX_NATIVE_WHEELS.md`). `@quadraui/node-linux-x64-gnu` ships two
 * addons: the generated loader's own `quadraui-node.linux-x64-gnu.node`
 * (no native feature -- always loadable, `startTui`/the headless driver
 * only) and `quadraui-node-gtk.linux-x64-gnu.node` (the `gtk-ext` feature --
 * `startNative` opens a real GTK 4 window), dynamically linked against the
 * system `libgtk-4.so.1`. Loading the GTK build fails -- caught below -- on
 * a host missing that library, or whose GTK is older than 4.10.
 *
 * Tried first as a local file (the dev-build layout `npm run build:debug
 * -- --features gtk-ext` produces), then inside the installed
 * `@quadraui/node-linux-x64-gnu` package -- the same two places
 * `../index.js`'s own `requireNative()` tries its GTK-free sibling, in the
 * same order. Every other platform, and a `linux-x64-gnu` host where both
 * GTK candidates are absent or fail to load, reaches `../index.js`
 * unchanged.
 *
 * Only one of the two addons is ever loaded into this process -- each
 * carries its own copy of every class this crate exports, so loading both
 * would break `instanceof` across them. In a dev checkout, a stale local
 * `quadraui-node-gtk.linux-x64-gnu.node` from an earlier `--features
 * gtk-ext` build silently wins over a freshly rebuilt GTK-free addon;
 * remove it, or set `QUADRAUI_DISABLE_GTK` below, to test the fallback.
 *
 * `QUADRAUI_DISABLE_GTK=1` (any value but `""`/`"0"`) skips the GTK
 * candidates entirely, mirroring `quadraui-py`'s own env var of the same
 * name (`_ext.py`) -- for a process that never calls `startNative()` and
 * would rather not pay for loading the larger, GTK-linked addon, or a test
 * runner that wants every spawned process on the small, dependency-free
 * addon rather than racing GTK app registration on one shared display. Set
 * on `quadraui-node-build.yml`'s own `npm test` step for that reason; the
 * dedicated GTK smoke job later in the same workflow leaves it unset.
 */
function loadNative(): NativeModule {
  const disableGtk = host.getEnv("QUADRAUI_DISABLE_GTK");
  const gtkDisabled = disableGtk !== undefined && disableGtk !== "" && disableGtk !== "0";
  if (!gtkDisabled && host.platform() === "linux" && host.arch() === "x64") {
    for (const candidate of [
      "../quadraui-node-gtk.linux-x64-gnu.node",
      "@quadraui/node-linux-x64-gnu/quadraui-node-gtk.linux-x64-gnu.node",
    ]) {
      try {
        return require(candidate) as NativeModule;
      } catch {
        // Not present at this candidate (wrong platform/arch, a dev build
        // with no `gtk-ext` feature, or no `@quadraui/node-linux-x64-gnu`
        // installed at all), or present but failed to load (missing
        // `libgtk-4.so.1`, a GTK older than 4.10) -- try the next
        // candidate, then fall through to the GTK-free loader below.
      }
    }
  }
  return require("../index.js") as NativeModule;
}

const native = loadNative();

// ─── Error subclasses ───────────────────────────────────────────────────
//
// napi-rs has no custom-exception-class mechanism at the FFI boundary the
// way PyO3's `create_exception!` does, so the native addon only ever
// throws a plain `Error` whose `message` is tagged with one of the names
// below (e.g. `"InvalidDescriptorError: slot 0 already holds a
// descriptor"` -- see `quadraui-node/src/lib.rs`'s module doc's
// "Descriptor decode adapter" section). The classes below give a JS/TS
// caller the same `instanceof`-based catch ergonomics `quadraui-py`'s real
// exception subclasses have: `wrapNativeErrors` replaces every writable,
// configurable method `native.QuiApp`/`QuiShellApp`/`QuiAppWaker`/
// `QuiAppActions`/`RenderCtx` exposes with a wrapper that recognizes that
// tag on a caught `Error` and re-throws the matching subclass instance
// instead.
// `.message` keeps the original tagged text verbatim, so an
// `assert.throws(fn, /TagName/)` check written against the untyped native
// error keeps passing unchanged against the typed one.
//
// `QuiApp.runShell` is the one static method the native addon exports that
// this section does not reach: napi-rs registers it as a non-writable,
// non-configurable property, so `wrapNativeErrors` (which only ever
// replaces a writable+configurable function property) silently leaves it
// alone rather than throwing at module load. A caller that wants a typed
// subclass out of a `runShell` validation failure (zero width/height, a
// malformed `ShellConfig`) can still pass the caught error through
// `toQuadrauiError` itself.

/**
 * Base class every subclass below extends. A bare
 * `catch (err) { if (err instanceof QuadrauiError) ... }` matches any of
 * them regardless of which specific subclass was thrown -- the napi-rs
 * analog of `quadraui-py`'s own `QuadrauiError` (see that package's
 * `src/lib.rs`).
 */
export class QuadrauiError extends Error {
  constructor(message: string) {
    super(message);
    // `new.target` reflects the subclass actually being constructed even
    // through this `super(message)` call, so every subclass below gets
    // its own `name` for free without repeating this constructor.
    this.name = new.target.name;
  }
}

/**
 * A descriptor/event shape this binding's decode adapter rejected --
 * mirrors `quadraui-py`'s `InvalidDescriptorError`. Every
 * `quadraui_binding_core::DecodeError` variant raises one of the six
 * subclasses below instead of this base class directly, chosen on the
 * Rust side by matching the enum, never by parsing this exception's own
 * message.
 *
 * `path` holds the dotted path into the layout tree the underlying
 * `DecodeError::path` named (e.g. `"render › split#body › panel#chrome"`),
 * set by `toQuadrauiError` after construction -- the napi-rs analog of
 * `quadraui-py`'s own `path` instance attribute. Only present when this
 * instance came from an actual `DecodeError` (every raise through
 * `decode_error_to_js` on the Rust side); a plain `InvalidDescriptorError`
 * raised directly for a non-`DecodeError` failure (e.g. "render callback
 * must return a dict") leaves it `undefined`.
 */
export class InvalidDescriptorError extends QuadrauiError {
  declare path?: string;
}

/** A descriptor dict was missing a field this decoder requires -- mirrors `quadraui_binding_core::DecodeError::MissingField` (and `quadraui-py`'s `MissingFieldError`). `code` is `"missing_field"`. */
export class MissingFieldError extends InvalidDescriptorError {
  readonly code = "missing_field";
}

/** A field held a value outside the specific set this decoder accepts -- mirrors `quadraui_binding_core::DecodeError::UnknownVariant` (and `quadraui-py`'s `UnknownVariantError`). `code` is `"unknown_variant"`. */
export class UnknownVariantError extends InvalidDescriptorError {
  readonly code = "unknown_variant";
}

/** A field held a value of the wrong JSON shape -- mirrors `quadraui_binding_core::DecodeError::TypeMismatch` (and `quadraui-py`'s `TypeMismatchError`). `code` is `"type_mismatch"`. */
export class TypeMismatchError extends InvalidDescriptorError {
  readonly code = "type_mismatch";
}

/** A dict carried a key this decoder does not recognize there -- mirrors `quadraui_binding_core::DecodeError::UnknownKey` (and `quadraui-py`'s `UnknownKeyError`). `code` is `"unknown_key"`. */
export class UnknownKeyError extends InvalidDescriptorError {
  readonly code = "unknown_key";
}

/** A render callback's `"wire_version"` is newer than this host understands -- mirrors `quadraui_binding_core::DecodeError::VersionMismatch` (and `quadraui-py`'s `VersionMismatchError`). `code` is `"version_mismatch"`. */
export class VersionMismatchError extends InvalidDescriptorError {
  readonly code = "version_mismatch";
}

/** A decode failure none of the subclasses above names -- a bespoke cross-field validation this crate's own decoders perform (a duplicate leaf id, an out-of-range ratio), or a lower-level `serde` error neither of them diagnosed further -- mirrors `quadraui_binding_core::DecodeError::Borrow` (and `quadraui-py`'s `DecodeFailedError`). `code` is `"decode_failed"`. */
export class DecodeFailedError extends InvalidDescriptorError {
  readonly code = "decode_failed";
}

/** A zero width/height, or a byte buffer whose length does not match the width/height it is supposed to encode -- mirrors `quadraui-py`'s `InvalidDimensionsError`. */
export class InvalidDimensionsError extends QuadrauiError {}

/** A `pushKeyEvent` code point that is not a valid Unicode scalar value -- mirrors `quadraui-py`'s `InvalidCharError`. */
export class InvalidCharError extends QuadrauiError {}

/** A Rust panic caught at this app's `guarded` boundary -- mirrors `quadraui-py`'s `PanicError`. The app is poisoned afterwards; every later call raises {@link PoisonedError} instead. */
export class PanicError extends QuadrauiError {}

/** Raised by every method on an app an earlier caught panic poisoned -- mirrors `quadraui-py`'s `PoisonedError`. */
export class PoisonedError extends QuadrauiError {}

/** A failure internal to this binding rather than caused by caller input -- mirrors `quadraui-py`'s `InternalError`. */
export class InternalError extends QuadrauiError {}

/** A `role` string `measureText` does not recognize -- mirrors `quadraui-py`'s `InvalidFontRoleError`. */
export class InvalidFontRoleError extends QuadrauiError {}

/** A `RenderCtx`'s `measureText`/`lineHeight`/`charWidth` was called after the render call that handed it out already returned -- mirrors `quadraui-py`'s `StaleRenderCtxError`. */
export class StaleRenderCtxError extends QuadrauiError {}

/**
 * One of `QuiApp`'s methods restricted to top-level script code (the ones
 * with a matching `QuiAppActions` method -- `showOverlay`,
 * `setTitle`, ...) called re-entrantly, from inside this same app's own
 * registered event/tick/render callback. napi-rs's own per-instance
 * native-borrow tracking rejects the underlying call at the FFI boundary,
 * before any of this package's own code -- including this class -- ever
 * runs, with a generic message untagged with a method name or an
 * actionable next step ("the same native value cannot be borrowed
 * mutably while another borrow is active"); `wrapNativeErrors` recognizes
 * that exact rejection for each restricted method and rethrows this
 * instead. Mirrors `quadraui-py`'s own `ReentrantCallError`, which
 * recognizes PyO3's own equally generic `RuntimeError: Already borrowed`
 * the same way, via `guard_against_reentrant_call`.
 */
export class ReentrantCallError extends QuadrauiError {}

/** A `QuiApp` method called while `startTui`/`startNative` is live. */
export class LiveRunnerActiveError extends QuadrauiError {}

/** `step`/`run` called after a live `startTui`/`startNative` session this app once held has already ended. */
export class LiveRunnerExitedError extends QuadrauiError {}

/** `startNative` called on a binary built with none of the `gtk`/`macos`/`win` features -- there is no native runner to open a window with. */
export class NoNativeBackendError extends QuadrauiError {}

/** `startNative` on the `gtk` feature found no display to open a window on (no `DISPLAY`/`WAYLAND_DISPLAY`) -- mirrors `quadraui-py`'s `NoDisplayError`. */
export class NoDisplayError extends QuadrauiError {}

/** `startNative` on the `gtk` feature was given an `appId` that is not a valid `GApplication` id -- mirrors `quadraui-py`'s `InvalidAppIdError`. */
export class InvalidAppIdError extends QuadrauiError {}

/** A `quadraui_binding_core::services` call (`checkForUpdate`, `setLoginItem`, `setDockMenu`, `setJumpList`, ...) this backend has no implementation for at all -- distinct from {@link InternalError}, which `setTrayIcon`/`setTrayMenu`/`setDocumentEdited`/`setRepresentedFilename` raise instead for the same "no implementation" reason (their own `WindowControl`/`TrayService` seam reports it differently), and from `setCursor`, which raises neither and instead returns `false` -- mirrors `quadraui-py`'s `UnsupportedError`. */
export class UnsupportedError extends QuadrauiError {}

/**
 * Every subclass above, keyed by both its own name and the tag its native
 * `Error.message` prefix carries (the two always match -- see
 * `toQuadrauiError` below). Exported as `ERROR_CLASSES` so a
 * `test_public_api.py`-style check can enumerate every subclass this
 * module promises to export without hardcoding the list a second time;
 * see `tests/public_api.test.ts`.
 */
const ERROR_CLASSES_BY_TAG: Record<string, new (message: string) => QuadrauiError> = {
  InvalidDescriptorError,
  MissingFieldError,
  UnknownVariantError,
  TypeMismatchError,
  UnknownKeyError,
  VersionMismatchError,
  DecodeFailedError,
  InvalidDimensionsError,
  InvalidCharError,
  PanicError,
  PoisonedError,
  InternalError,
  InvalidFontRoleError,
  StaleRenderCtxError,
  ReentrantCallError,
  LiveRunnerActiveError,
  LiveRunnerExitedError,
  NoNativeBackendError,
  NoDisplayError,
  InvalidAppIdError,
  UnsupportedError,
};
export const ERROR_CLASSES = Object.freeze({ ...ERROR_CLASSES_BY_TAG });

const ERROR_TAG_PATTERN = /^([A-Za-z]+Error): /;

/**
 * Separates a `decode_error_to_js`-tagged message's visible text from the
 * `DecodeError::path` suffix Rust appends after a NUL byte -- see that
 * function's own doc. Absent from every other tagged message (every other
 * `Error::from_reason` call site in `quadraui-node/src/lib.rs` never
 * appends this), so `indexOf` returning `-1` is the common case.
 */
const PATH_SUFFIX_MARKER = "\u0000";

/**
 * Converts a value caught from a native call into the {@link QuadrauiError}
 * subclass its message is tagged with, preserving the original message
 * and stack trace. Returns `err` unchanged if it is already a
 * `QuadrauiError`, or is not an `Error` carrying a recognized tag -- a
 * registered handler/tick/render callback can throw anything, and that
 * value must pass through unchanged rather than being coerced into a
 * `QuadrauiError` it has nothing to do with.
 *
 * When the native message carries a {@link PATH_SUFFIX_MARKER}-separated
 * `DecodeError::path` suffix, it is stripped back off before constructing
 * the typed subclass -- so `.message` carries only the visible text -- and
 * set as that instance's `.path` instead (only reachable on an
 * {@link InvalidDescriptorError} subclass; no other tag ever carries this
 * suffix). The same rewrite is applied to `.stack`'s first line, so the
 * marker and path suffix never leak into either.
 */
export function toQuadrauiError(err: unknown): unknown {
  if (!(err instanceof Error) || err instanceof QuadrauiError) {
    return err;
  }
  const markerIndex = err.message.indexOf(PATH_SUFFIX_MARKER);
  const message = markerIndex === -1 ? err.message : err.message.slice(0, markerIndex);
  const path = markerIndex === -1 ? undefined : err.message.slice(markerIndex + 1);
  const match = ERROR_TAG_PATTERN.exec(message);
  const ErrorClass = match && ERROR_CLASSES_BY_TAG[match[1]];
  if (!ErrorClass) {
    return err;
  }
  const wrapped = new ErrorClass(message);
  wrapped.stack =
    markerIndex === -1 || err.stack === undefined
      ? err.stack
      : err.stack.replace(err.message, message);
  if (path !== undefined && wrapped instanceof InvalidDescriptorError) {
    wrapped.path = path;
  }
  return wrapped;
}

/**
 * `QuiApp` methods restricted to top-level script code -- the ones with a
 * matching `QuiAppActions` method, see that class's own doc for the full
 * list -- keyed by their JS (camelCase) name. `wrapNativeErrors` checks
 * this set before translating {@link NATIVE_BORROW_CONFLICT_PATTERN}: a
 * reentrant call to one of these gets {@link ReentrantCallError}'s own
 * tailored message naming the method and `actions()`; a reentrant call to
 * anything else (`screen`, `pushEvent`, ...) still surfaces napi-rs's
 * own generic rejection unchanged, since there is no `actions()`
 * counterpart to point a caller at.
 */
const REENTRANT_RESTRICTED_METHODS: ReadonlySet<string> = new Set([
  "showOverlay",
  "dismissOverlay",
  "sendNotification",
  "openPath",
  "revealInFileManager",
  "showFileOpenDialog",
  "showFileSaveDialog",
  "showFolderDialog",
  "moveToTrash",
  "restoreFromTrash",
  "setDocumentEdited",
  "setRepresentedFilename",
  "setTrayIcon",
  "setTrayTooltip",
  "setTrayMenu",
  "setCursor",
  "setFocus",
  "setTheme",
  "defineStyle",
  "addRecentDocument",
  "clearRecentDocuments",
  "setDockMenu",
  "setJumpList",
  "setLoginItem",
  "setAsDefaultProtocolClient",
  "removeAsDefaultProtocolClient",
  "beginDragOut",
  "endPowerSaveBlock",
  "applyOnQuit",
  "viewport",
]);

/**
 * napi-rs's own native-borrow-conflict rejection: "The same native value
 * cannot be borrowed mutably while another borrow is active" -- the
 * generic message every reentrant call into a `#[napi]` instance method
 * raises, regardless of which method, before any of this package's own
 * code runs. Anchored on the full sentence (not just "cannot be
 * borrowed") so a user's own handler error that happens to contain that
 * shorter substring, and gets propagated out of a restricted method
 * unchanged, isn't misread as this rejection and rethrown with the wrong
 * "can't be called from inside a handler" advice. See
 * {@link REENTRANT_RESTRICTED_METHODS}'s doc for which methods
 * `wrapNativeErrors` translates this into {@link ReentrantCallError} for.
 */
const NATIVE_BORROW_CONFLICT_PATTERN = /the same native value cannot be borrowed/i;

/**
 * Replaces every own, writable, configurable function-valued property on
 * `target` (a native addon prototype, or a constructor used for its
 * static methods) with a wrapper that converts a thrown native `Error`
 * through {@link toQuadrauiError} before rethrowing. `"constructor"` is
 * always skipped (nothing to convert on a prototype's own back-reference
 * to its constructor); a property napi-rs registers as non-writable/
 * non-configurable is left alone the same way, which is what keeps
 * `QuiApp.runShell` (see this file's own "Error subclasses" section doc)
 * from needing special-case handling here.
 *
 * `restrictedMethods`, when given, additionally recognizes
 * {@link NATIVE_BORROW_CONFLICT_PATTERN} on a property whose key is in
 * that set and rethrows {@link ReentrantCallError} instead of the generic
 * native rejection -- see {@link REENTRANT_RESTRICTED_METHODS}'s own doc
 * for why this can't just be another `toQuadrauiError` tag: the
 * rejection this recognizes comes from napi-rs itself, at the FFI
 * boundary, before this crate's own Rust code -- which is what would
 * otherwise tag it -- ever runs.
 */
function wrapNativeErrors(target: object, restrictedMethods?: ReadonlySet<string>): void {
  for (const key of Object.getOwnPropertyNames(target)) {
    if (key === "constructor") continue;
    const descriptor = Object.getOwnPropertyDescriptor(target, key);
    if (
      !descriptor ||
      typeof descriptor.value !== "function" ||
      !descriptor.writable ||
      !descriptor.configurable
    ) {
      continue;
    }
    const original = descriptor.value as (...args: unknown[]) => unknown;
    (target as Record<string, unknown>)[key] = function (this: unknown, ...args: unknown[]) {
      try {
        return original.apply(this, args);
      } catch (err) {
        if (
          restrictedMethods?.has(key) &&
          err instanceof Error &&
          NATIVE_BORROW_CONFLICT_PATTERN.test(err.message)
        ) {
          throw new ReentrantCallError(
            `app.${key} can't be called from inside a handler; use the actions() handle passed to / available in the handler`,
          );
        }
        throw toQuadrauiError(err);
      }
    };
  }
}

wrapNativeErrors(native.QuiApp.prototype, REENTRANT_RESTRICTED_METHODS);
wrapNativeErrors(native.QuiShellApp.prototype);
wrapNativeErrors(native.QuiAppWaker.prototype);
wrapNativeErrors(native.QuiAppActions.prototype);
wrapNativeErrors(native.QuiShellControl.prototype);
wrapNativeErrors(native.RenderCtx.prototype);

// ─── Module-level platform-services functions ──────────────────────────
//
// The five app-less seams `quadraui_binding_core` exposes with no live app
// needed at all -- mirrors `quadraui-py`'s own module-level `app_path`/
// `set_app_identifier`/`install_crash_handler`/`icon_for_path`/
// `thumbnail_for_path` functions. `wrapNativeErrors` only reaches object
// prototypes, not these bare `native.*` functions, so each gets its own
// `toQuadrauiError` wrapper here, the same shape the `QuiApp` constructor
// above needs for the same reason.

/**
 * The standard, per-app filesystem location named by `kind` (one of
 * `"user_data"`, `"app_config"`, `"app_cache"`, `"logs"`, `"temp"`,
 * `"downloads"`, `"documents"`, `"home"`), as a path string. Every
 * app-scoped kind (everything but `"temp"`/`"downloads"`/`"documents"`/
 * `"home"`) is resolved relative to whatever identifier
 * {@link setAppIdentifier} last set, and raises {@link UnsupportedError}
 * until one has been.
 */
export function appPath(kind: string): string {
  try {
    return native.appPath(kind);
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * Sets the app identifier scoping {@link appPath}'s app-scoped kinds. A
 * process-global setting, not per-`QuiApp`.
 */
export function setAppIdentifier(identifier: string): void {
  try {
    native.setAppIdentifier(identifier);
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * Installs a crash handler that writes a crash record on an uncaught
 * panic, decoding `cfg` into a crash-reporter config. `cfg` is a plain
 * object keyed by the underlying Rust shape's own `snake_case` field
 * names -- `app_version`/`upload_endpoint`/`metadata`/`log_dir`, every
 * key optional (a camelCase `appVersion`/`uploadEndpoint`/`metadata`/
 * `logDir` key is silently ignored, not an error, since this decodes with
 * no `camelCase` remap). No live `QuiApp` is needed: this installs a
 * process-global Rust panic hook.
 */
export function installCrashHandler(cfg: unknown): void {
  try {
    native.installCrashHandler(cfg);
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * The OS's own by-type icon for `path`, as PNG bytes, square edge length
 * `sizePx` device-independent pixels. Resolves to `null` rather than
 * rejecting when this platform has no icon for the file: "nothing to
 * show" is this call's ordinary outcome, not an error a caller needs to
 * catch separately from "here it is".
 *
 * No live `QuiApp` is needed, and unlike every other function here this
 * returns a `Promise`, resolved off napi's own libuv thread pool rather
 * than blocking the calling thread: on macOS and Linux this shells out to
 * `qlmanage`/`gio` and may touch disk, and there is no app-bound way to
 * run that off Node's event-loop thread (a napi class instance belongs to
 * its own JS environment and can't be handed to `worker_threads`).
 *
 * Declared `Buffer` rather than the more portable `Uint8Array` (`Buffer`
 * is itself a `Uint8Array` subclass, so every byte-level consumer already
 * works unchanged) because this is this package's own public return type:
 * narrowing it would drop every `Buffer`-only method (`.toString("base64")`,
 * ...) a caller's existing code may already use.
 */
export async function iconForPath(
  path: string,
  sizePx: number,
): Promise<Buffer | null> {
  try {
    return (await native.iconForPath(path, sizePx)) as Buffer | null;
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * A content preview of `path`, as PNG bytes. Same `null`-on-"nothing
 * available" shape and the same app-less, `Promise`-returning story as
 * {@link iconForPath}.
 */
export async function thumbnailForPath(
  path: string,
  sizePx: number,
): Promise<Buffer | null> {
  try {
    return (await native.thumbnailForPath(path, sizePx)) as Buffer | null;
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * The {@link RenderCtx} for whichever `render`/`view` callback is currently
 * executing on this thread, or `null` outside of one -- including from a
 * tick/event-handler callback, which paints no frame of its own, and from
 * any call before the first render. `quadraui-node/js/app/runtime.ts`'s
 * `App` calls this once per render and forwards the result to the script's
 * own `view(ctx)` positionally; a script using `QuiApp.setRender` directly
 * (bypassing the `App` wrapper) calls this itself instead. See the native
 * binding's own doc comment (`quadraui-node/src/lib.rs`'s "Render context
 * for script widgets" module section) for the full contract.
 */
export function getCurrentCtx(): RenderCtx | null {
  try {
    return native.getCurrentCtx() ?? null;
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * Wraps `measure`/`paint`/`onEvent`/`a11y` -- plain JS functions, each
 * called with a single packed argument -- in a script-defined widget and
 * registers it against `id`, so the very next `"scripted_widget"` leaf
 * whose payload (`{"id": id, "props": ...}`) names that same `id` the
 * current render callback's own return value
 * decodes into picks it up. Must be called synchronously from inside a
 * running render/event-handler callback -- see the native binding's own
 * doc comment (`quadraui-node/src/lib.rs`'s "Script widgets" module
 * section) for the full contract. `quadraui-node/js/app/widget.ts`'s
 * `defineWidget` is the ergonomic, typed way to reach this; call it
 * directly only when bypassing that wrapper entirely (a raw
 * `QuiApp.setRender` script, say).
 */
export function registerScriptedWidget(
  id: string,
  measure: (packed: unknown) => unknown,
  paint: (packed: unknown) => unknown,
  onEvent: (packed: unknown) => unknown,
  a11y: (packed: unknown) => unknown,
  focusable: boolean,
): void {
  try {
    native.registerScriptedWidget(id, measure, paint, onEvent, a11y, focusable);
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * Stores one `ChatEvent` a `chat` reported onto its descriptor and returns
 * the updated descriptor (the library's own `Chat::apply`). A chat paints
 * exactly the fields it is sent, so an app keeps the descriptor and runs each
 * write-back event through this; {@link ChatModel} (`@quadraui/node/app`)
 * does that for you.
 */
export function chatApply(chat: Chat, event: ChatEvent): Chat {
  try {
    return native.chatApply(chat, event) as Chat;
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * Stores one `WorkspaceEvent` a `workspace` reported onto its descriptor
 * and returns `[workspace, followUpEvents]` (the library's own
 * `Workspace::apply`). `followUpEvents` is every `WorkspaceEvent` the
 * library's own close-neighbour/reorder rules produced, in order -- a
 * `Closed` on the active document is followed by the `Activated` for the
 * neighbour `Workspace::close` picks. A workspace paints exactly the
 * fields it is sent, so an app keeps the descriptor, runs each reported
 * event through this, and replays `followUpEvents` through the same
 * callbacks it wires to {@link Workspace}'s `onActivate`/`onClose`/etc.
 * rather than re-deriving what they'd report.
 */
export function workspaceApply(workspace: Workspace, event: WorkspaceEvent): [Workspace, WorkspaceEvent[]] {
  try {
    return native.workspaceApply(workspace, event) as [Workspace, WorkspaceEvent[]];
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * Renders `markdown` into a {@link StyledText} object (the library's own
 * `render_markdown_to_styled`, the same adapter
 * `quadraui::compose::Chat::push_turn_markdown` uses). Headings,
 * bold/italic, inline code, bullet/numbered lists and fenced code blocks
 * all keep their formatting; the result is exactly the shape
 * {@link ChatModel.pushTurn} (`@quadraui/node/app`) accepts as a turn's
 * `text`, so an app can show a markdown-formatted AI reply in a chat
 * transcript without losing its formatting. `theme` is an optional
 * `Theme` override object (the same shape `app.theme()`/`app.setTheme()`
 * use); omitted, it renders against the library's default theme.
 */
export function markdownToStyled(markdown: string, theme?: Record<string, unknown>): StyledText {
  try {
    return native.markdownToStyled(markdown, theme) as StyledText;
  } catch (err) {
    throw toQuadrauiError(err);
  }
}

/**
 * Render-time capabilities a script `render`/`view` callback needs from
 * the live backend painting this frame -- real text measurement
 * (`measureText`/`lineHeight`/`charWidth`), cell-grid-vs-pixel surface
 * facts (`cellGrid`/`scale`), and read-only theme/style token lookup by
 * name (`themeToken`/`styleToken`) -- mirroring what a Rust widget already
 * gets through its own `Backend` parameter. Only reachable via
 * {@link getCurrentCtx}; never constructed directly from JS. See the
 * native binding's own doc comment (`quadraui-node/src/lib.rs`'s
 * `RenderCtx`) for the full method list.
 */
export type RenderCtx = InstanceType<typeof native.RenderCtx>;

/**
 * A headless quadraui app, driven entirely from JavaScript/TypeScript.
 *
 * Construct it with a `width`/`height` cell grid, call `setRender` with a
 * callback that returns a layout tree of inline leaves, and inspect the
 * rendered frame with `screen()`/`screenContains()`. See the native
 * binding's own doc comment (`quadraui-node/src/lib.rs`'s `QuiApp`) for the
 * full method list and panic/poison behaviour.
 *
 * A thin subclass of the native constructor rather than a bare re-export:
 * every other method is already wrapped in place on
 * `native.QuiApp.prototype` (this subclass inherits that prototype
 * unchanged), but a constructor call never goes through an instance's own
 * prototype method lookup the way every other wrapped call does, so the
 * zero-width/zero-height constructor check needs its own
 * {@link toQuadrauiError} call here. `static runShell` is inherited
 * unchanged -- see this file's own "Error subclasses" section doc for why
 * it stays unwrapped.
 */
export class QuiApp extends native.QuiApp {
  constructor(width: number, height: number, shell?: ShellConfigDescriptor) {
    try {
      super(width, height, shell);
    } catch (err) {
      throw toQuadrauiError(err);
    }
  }

  /**
   * Narrows `native.QuiApp.prototype.widgetState`'s napi-generated
   * `unknown` return type to {@link WidgetState} -- the shape
   * `QuiApp::widget_state` (`quadraui-node/src/lib.rs`) actually encodes,
   * one layer up from napi's own type erasure at the native boundary. A
   * thin override, not a reimplementation: delegates straight to the
   * inherited native method, same as every other wrapped call on this
   * class's own prototype.
   */
  widgetState(id: string): WidgetState | null {
    return super.widgetState(id) as WidgetState | null;
  }
}

/**
 * The resolved widget-state shape `QuiApp.widgetState(id)` returns -- a
 * `Tree`/`List`/`DataTable`'s cursor + scroll, a `Split`'s ratio, a
 * `TabBar`'s active tab index, or a `Tree`'s expanded row paths, whichever
 * apply to the widget `id` names. `id` names exactly one widget kind in
 * practice, so only one group of fields is ever non-`null` on a given
 * result. Every field defaults to `null` rather than being omitted, so a
 * caller can destructure without an `in` check.
 */
export interface WidgetState {
  /** A focused `Tree`'s selected row path, or `null` if none/not a tree. */
  selectedPath: number[] | null;
  /** A focused `List`/`DataTable`'s selected row index, or `null`. */
  selectedIndex: number | null;
  /** A `Tree`/`List`/`DataTable`'s first visible row index, or `null`. */
  scrollOffset: number | null;
  /**
   * A `Split`'s resolved divider ratio (`0.0`-`1.0`), or `null`. Crosses
   * the native boundary as an `f32` widened to JS's own `f64` number type
   * (via `serde_json::to_value`), so an exact-looking value like `0.3`
   * can arrive as `0.30000001192092896` -- compare with an epsilon, not
   * `===`.
   */
  splitRatio: number | null;
  /** A `TabBar`'s resolved active tab index, or `null`. */
  activeTab: number | null;
  /** A `Tree`'s expanded row paths, sorted, or `null`. */
  expanded: number[][] | null;
}

/**
 * A headless `ShellApp`/`ShellConfig`-backed app: a ShellView (activity bar
 * + sidebar + optional bottom-panel tab strip) around JS-registered
 * content and event handlers. Built by `QuiApp.runShell(width, height,
 * config, ...)`, not constructed directly. See the native binding's own
 * doc comment (`quadraui-node/src/lib.rs`'s `QuiShellApp`) for the full
 * method list.
 */
export type QuiShellApp = InstanceType<typeof native.QuiShellApp>;

/**
 * A thread-safe handle, returned by `QuiApp.waker()`, that a background
 * thread calls `post`/`wake`/`postAfter` on to deliver a value into the
 * owning `QuiApp`'s event stream. See the native binding's own doc comment
 * (`quadraui-node/src/lib.rs`'s `QuiAppWaker`) for the full method list.
 */
export type QuiAppWaker = InstanceType<typeof native.QuiAppWaker>;
/** The shell control handle `QuiApp.shellControl()` returns -- see `ShellApp.shell`. */
export type QuiShellControl = InstanceType<typeof native.QuiShellControl>;

/**
 * A `QuiApp.actions()` handle -- the sanctioned way to open a dialog/
 * toast/context menu/... from inside a render/event/tick callback, where
 * the matching `QuiApp` method itself would raise `ReentrantCallError`
 * (see {@link REENTRANT_RESTRICTED_METHODS} above for the full method
 * list this mirrors). See the native binding's own doc comment
 * (`quadraui-node/src/lib.rs`'s `QuiAppActions`, `showOverlay`/
 * `dismissOverlay` in `quadraui-node/src/overlays.rs`) for the full
 * method list; `app/runtime.ts`'s `App.confirm`/`App.alert` build on
 * `showOverlay` through this type.
 */
export type QuiAppActions = InstanceType<typeof native.QuiAppActions>;

/**
 * A persistent `quadraui::app::EditorWidget` session (vim/VS Code keymap
 * engine, undo, the built-in `:`/`/`/`?` command line) — the native state
 * `@quadraui/node/app`'s `Document`/`CodeEditor` wrap. Unlike every other
 * handle above, it is constructed directly (`new CodeEditorHandle(text,
 * keymap, language)`), not handed out by a live `QuiApp`: it has no
 * dependency on the render/dispatch pipeline at all. See the native
 * binding's own doc comment (`quadraui-node/src/code_editor.rs`) for the
 * full method list.
 */
export const CodeEditorHandle = native.CodeEditorHandle;
export type CodeEditorHandle = InstanceType<typeof native.CodeEditorHandle>;

/**
 * A handle returned by `pump()`: stops the `setInterval` loop it started.
 * Calling `stop()` more than once, or after the loop already stopped
 * itself (because `step()` reported the app exited), is a harmless no-op --
 * `clearInterval` on an already-cleared handle does nothing.
 */
export interface PumpHandle {
  stop(): void;
}

/**
 * Drives `app.step()` repeatedly on a fixed timer, cooperatively yielding to
 * the rest of Node's event loop between calls instead of looping
 * synchronously -- the JS-side half of the non-blocking run-loop contract
 * `startTui`/`startNative`/`step` establish on the Rust side (see
 * `quadraui-node/src/lib.rs`'s module doc's "Live run loop" section).
 * `step()` itself never blocks (`startTui`/`startNative` each move this app
 * onto a non-blocking runner `step()`, and the headless path was always
 * non-blocking), so a `setInterval` cadence here never starves a
 * concurrent timer/microtask/I/O callback the way a tight synchronous loop
 * calling `step()` forever would. Works unchanged for a `startNative`
 * session -- it drives the same `step()`/`stopLive()` surface as a
 * `startTui` one.
 *
 * {@link run} is the default entry point now -- it drives the same
 * `step()`/`stopLive()` surface wake-driven instead of on a fixed interval,
 * so an idle session makes far fewer `step()` calls. `pump` stays exported
 * as the documented fallback for two cases `run` doesn't (yet) cover as
 * well: a session that needs every real native keypress/click observed at
 * the full `intervalMs` cadence regardless of idle-CPU cost (see `run`'s own
 * doc for why its `fallbackIntervalMs` default trades that latency away by
 * default), and a caller that wants `step()` called at a perfectly steady
 * cadence with no dependency on `armWakeNotify`/`disarmWakeNotify` existing
 * on `app` at all.
 *
 * Stops automatically once `step()` reports the app has exited (returns
 * `false`), or earlier if the returned handle's `stop()` is called.
 * `intervalMs` defaults to 16 (roughly 60Hz); pass a larger value to trade
 * input latency for CPU.
 *
 * If `step()` itself throws (a registered handler threw, or a callback
 * raised a pending error `step()` surfaces), this stops the interval and,
 * if `app` is a live `startTui`/`startNative` session (has a `stopLive`
 * method), calls it to tear the session down (terminal: raw mode off,
 * leave alternate screen; native: destroy the window, where the runner
 * supports it) before rethrowing -- otherwise an uncaught exception inside
 * `setInterval`'s callback would tear the process down with the session
 * left exactly as `startTui`/`startNative` last left it, since the
 * Rust-side live runner's own cleanup never runs on an abrupt process
 * exit.
 */
export function pump(
  app: { step(): boolean; stopLive?(): boolean },
  intervalMs = 16,
): PumpHandle {
  const handle = setInterval(() => {
    try {
      if (!app.step()) {
        clearInterval(handle);
      }
    } catch (err) {
      clearInterval(handle);
      app.stopLive?.();
      throw err;
    }
  }, intervalMs);
  return {
    stop(): void {
      clearInterval(handle);
    },
  };
}

/** The type of {@link pump} -- lets a TS consumer `import type { PumpFn }` to name it, since `pump` itself is exported only at runtime (see this file's own doc comment on why this module has no runtime `export`). */
export type PumpFn = typeof pump;

/** An `app` {@link run} can drive -- `pump`'s own app shape plus the two native-side hooks `run` arms/disarms (see `quadraui-node/src/lib.rs`'s module doc's "Wake-driven stepping" section for what fires the armed callback). */
export interface RunnableApp {
  step(): boolean;
  stopLive?(): boolean;
  armWakeNotify(callback: () => void): void;
  disarmWakeNotify(): void;
}

/** A handle returned by {@link run}: stops the wake-driven loop it started. Calling `stop()` more than once, or after the loop already stopped itself (because `step()` reported the app exited), is a harmless no-op. */
export interface RunHandle {
  stop(): void;
  /**
   * Resolves once this run loop has stopped -- whether `stop()` was called
   * by hand or `step()` reported the app already exited -- so an owner of a
   * timer, a poll loop or a server that must not outlive the session can
   * `await handle.done` and clean up right there instead of `unref()`ing
   * every such handle up front. Never rejects: a `step()` throw still
   * stops the loop (see {@link run}'s own doc) and resolves this the same
   * as any other stop, with the error itself still thrown from `step()`'s
   * own caller, not surfaced here.
   */
  readonly done: Promise<void>;
}

/**
 * The `run()` fallback interval for a `startNative` session: one frame at
 * 60Hz. Native input has no wake primitive, so this timer is the only thing
 * that picks up a mouse move or click; at `run()`'s 250ms default a hover
 * highlight trails the pointer by up to a quarter second. Costs ~1% CPU on
 * an idle window.
 */
export const NATIVE_INPUT_POLL_MS = 16;

/**
 * Drives `app.step()` wake-driven instead of on a fixed interval -- the
 * default entry point `startTui`/`startNative` sessions should reach for
 * instead of `pump` (see that function's own doc for when `pump` is still
 * the better choice). Arms `app`'s native `armWakeNotify` hook with a
 * callback that calls `step()` immediately, so a background thread's
 * `waker().post()`/`.wake()`/`.postAfter()`/`.wakeAfter()` is observed the
 * instant it fires rather than on `pump`'s next interval tick, and a session
 * with no pending waker/timer work in between makes zero `step()` calls at
 * all -- unlike `pump`, which calls `step()` on every tick regardless of
 * whether there is anything to do.
 *
 * That wake-notify hook only covers two of the three things a live session
 * can be waiting on -- a background thread's wake, and a scheduled
 * `postAfter`/`wakeAfter` timer -- not real native input (a keypress, a
 * click) arriving on an idle `startNative` window: no backend today exposes
 * a way to observe that without the window's own thread polling for it (see
 * `quadraui-node/src/lib.rs`'s module doc's "Wake-driven stepping" section).
 * `fallbackIntervalMs` is this function's safety net for that gap -- `step()`
 * is also called on this plain timer, same as `pump`'s own `intervalMs`,
 * at a coarse 250ms default. That default suits a `startTui` session; a
 * `startNative` session's every mouse move and click arrives only on this
 * timer, so it must pass {@link NATIVE_INPUT_POLL_MS} instead (as
 * `App.runNative` does) until a backend grows a real wake primitive for
 * native input.
 *
 * Calls `step()` once immediately (synchronously, before this function
 * returns) so the first frame renders without waiting on either the wake
 * notify or the fallback timer. Stops automatically once `step()` reports
 * the app has exited, or earlier if the returned handle's `stop()` is
 * called -- either way disarms the wake-notify hook, clears the fallback
 * timer, and resolves the returned handle's {@link RunHandle.done}. On
 * `step()` throwing, mirrors `pump`'s own cleanup-then-rethrow contract
 * (see that function's own doc) exactly -- `done` still resolves (it never
 * rejects), with the error itself thrown from this `stepOnce` call, same as
 * always.
 */
export function run(app: RunnableApp, fallbackIntervalMs = 250): RunHandle {
  let stopped = false;
  let fallback: ReturnType<typeof setInterval> | undefined;
  let resolveDone: () => void;
  const done = new Promise<void>((resolve) => {
    resolveDone = resolve;
  });

  const stop = (): void => {
    if (stopped) return;
    stopped = true;
    if (fallback !== undefined) {
      clearInterval(fallback);
      fallback = undefined;
    }
    app.disarmWakeNotify();
    resolveDone();
  };

  const stepOnce = (): void => {
    if (stopped) return;
    try {
      if (!app.step()) {
        stop();
      }
    } catch (err) {
      stop();
      app.stopLive?.();
      throw err;
    }
  };

  app.armWakeNotify(stepOnce);
  fallback = setInterval(stepOnce, fallbackIntervalMs);
  stepOnce();

  return { stop, done };
}

/** The type of {@link run} -- lets a TS consumer `import type { RunFn }` to name it, since `run` itself is exported only at runtime (see this file's own doc comment on why this module has no runtime `export`). */
export type RunFn = typeof run;

// ─── Wire types ───────────────────────────────────────────────────────────
//
// Re-exported from `./wire` (`wire.d.ts`, generated by
// `scripts/gen_wire_types.py`) so a consumer names every layout-tree/
// leaf-descriptor/`UiEvent` shape through this package's own entry point
// instead of reaching into `wire.d.ts` directly. `export type * from` is
// erasable, same as the bare `export type` lines above -- no runtime cost,
// no runtime dependency on `./wire` resolving at all.
export type * from "./wire";
