// The one place `js/app/*` is allowed to touch a Node global. Every other
// file under `js/app/` that is meant to run unmodified against a future
// `quadraui-wasm` facade (see `quadraui/docs/WEB_GATEWAY_PROPOSAL.md` §6.3)
// -- `runtime.ts` chief among them -- goes through the functions here
// instead of calling `setImmediate`/`process.env`/`process.platform`/
// `process.arch` directly, so swapping this one module for a browser-safe
// equivalent (`queueMicrotask`/`MessageChannel` for scheduling, a
// build-time define or `navigator`-derived guess for platform/env) is the
// only change a non-Node host needs.
//
// `./hotReload.ts` is the one exception in this directory: it is Node-only
// by nature (it `require()`s and `fs.stat()`s real files on disk) and is
// never meant to run anywhere else, so it keeps using `node:fs`/`require`
// directly rather than routing through here.

/**
 * Runs `fn` on the next turn of the event loop, after any I/O callback
 * already queued but before a `setTimeout(fn, 0)` would -- `setImmediate`'s
 * own scheduling guarantee. Used where something must coalesce a burst of
 * same-tick calls to the last one and then deliver once, not before this
 * tick finishes.
 */
export function scheduleImmediate(fn: () => void): void {
  setImmediate(fn);
}

/**
 * `process.env[name]`, or `undefined` when unset -- the one way a shared
 * file reads an environment variable.
 */
export function getEnv(name: string): string | undefined {
  return process.env[name];
}

/** `process.platform` ("linux", "darwin", "win32", ...). */
export function platform(): string {
  return process.platform;
}

/** `process.arch` ("x64", "arm64", ...). */
export function arch(): string {
  return process.arch;
}
