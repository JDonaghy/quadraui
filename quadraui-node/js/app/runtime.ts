// `App`: wraps a `QuiApp` so `view()` returns `Node`/`Component` trees
// instead of raw wire objects, and event dispatch goes through the `on*`
// callbacks those trees carried on their last render instead of one big
// `handle(event)` switch.
//
// Walking the tree (`walk`) does three things in the same pass: resolves
// every `Node`'s wire id (explicit `id`, or a stable auto-id derived from
// the node's position in the tree -- see `autoId`), expands every
// `Component` into whatever its own `view(state)` returns (creating that
// component's state slot from `initialState()` the first time its
// `key`/position is seen, and threading the *same* object back in on every
// later render), and records each node's `callbacks` into a fresh
// id -> {eventName: callback} registry. `App.handle` looks a dispatched
// event's own widget id up in that registry (rebuilt by the render this
// event's own `step()` just triggered) and calls whichever callback matches
// the event's shape -- see `CONTAINER_EVENT_MAP` for the event-shape ->
// callback-name table, `FORM_FIELD_EVENT_MAP` for the `Form`-field/
// standalone-leaf equivalent (looked up by the *payload's* own id rather
// than the event's outer one -- see its own doc for why), and `Button`'s
// own doc (`./nodes.ts`) for why its `onClick` needs its own two-path
// dispatch instead of a table entry.
// `App.render` swaps in only the component-state keys seen during that
// same pass, so a component that stops being rendered (a closed tab, a
// removed list row) drops its state slot instead of leaving it behind for
// a future, unrelated component to inherit.
//
// A callback mutating app/component state needs no explicit "please
// redraw" call: `QuiApp` already repaints once per `step()` whenever a
// render callback is registered (see `../index.ts`'s own `run`/`pump`
// doc), so the mutation a callback makes is already visible by the time
// that same `step()` returns. An `async` `on*` callback already runs to
// its first `await` inline (JS, unlike `quadraui-py`'s own coroutines,
// needs no explicit scheduling step for that part), but the mutation it
// makes *after* that `await` only renders once something steps again --
// `App._invokeCallback` tracks the promise it returns so `App.drain` can
// wait for exactly that, and wakes the owning `QuiApp` so a live
// `runTui()`/`runNative()` session re-steps and renders it without
// waiting on its own fallback poll.

import type { Node, Renderable, ComponentLike } from "./nodes";
import type {
  RenderCtx,
  WidgetState,
  RunnableApp,
  RunHandle,
  QuiApp,
  QuiAppActions,
  QuiShellControl,
} from "../index";
import type { Poller, ReboundPrototypes, Watcher } from "./hotReload";
import type { Anchor, Color, ShellConfigDescriptor } from "../wire";

import { _setCurrentMenuViews } from "./nodes";
import * as hr from "./hotReload";
import * as host from "./host";

type AnyCallback = (...args: unknown[]) => unknown;
type Registry = Record<string, Record<string, AnyCallback>>;

// ─── The native app seam ────────────────────────────────────────────────
//
// `App` drives one `NativeApp` -- render/handle/tick registration, the
// live-run surface (`startTui`/`startNative`/`step`/`stopLive`), and the
// two companion handles (`NativeAppActions`, `NativeAppWaker`) a callback
// reaches for dialogs/toasts and cross-thread wakes. Every call this file
// itself makes goes through that narrow shape, never the napi-generated
// `QuiApp` class directly, so `App`'s own internals run unmodified against
// any implementation of it -- `@quadraui/node`'s own napi binding today
// (wired in by `./index.ts`'s `setNativeAppFactory` call), a hand-written
// stub in a test, or (per `quadraui/docs/WEB_GATEWAY_PROPOSAL.md` §6.3) a
// future `quadraui-wasm` facade.
//
// `App`'s own public `qui`/`actions`/`shell` fields are the one exception:
// they keep the full `QuiApp`/`QuiAppActions`/`QuiShellControl` napi types
// (imported `type`-only above, so importing this module never loads the
// addon) rather than these narrower interfaces, so an existing caller that
// reaches past `App` for a method this seam doesn't name (`qui.setFocus`,
// `qui.cellColors`, ...) keeps compiling. The one `as QuiApp` cast in the
// constructor is the seam's only unchecked point: a stub registered through
// `setNativeAppFactory` only has to satisfy `NativeApp`, not the full napi
// surface, so a test (or a future `quadraui-wasm` facade) backing `App`
// with one must stick to calling this file's own methods on `qui`/
// `actions`/`shell`, never one of the extra napi-only ones a real binding
// adds past this seam.

/** Exactly the methods `App` calls on the app it wraps. */
export interface NativeApp {
  setOnShellEvent(callback: (event: unknown) => unknown): void;
  setOnBottomPanelEvent(callback: (event: unknown) => unknown): void;
  setRender(callback: () => unknown): void;
  setSidebarRender(callback: () => unknown): void;
  setBottomPanelRender(callback: () => unknown): void;
  setTitleBarRender(callback: () => unknown): void;
  setStatusBarRender(callback: () => unknown): void;
  setHandler(handler: (event: unknown) => unknown): void;
  setTickHandler(handler: () => unknown): void;
  setStrict(strict: boolean): void;
  setOnUnknownKey(callback: (info: unknown) => unknown): void;
  actions(): NativeAppActions;
  waker(): NativeAppWaker;
  shellControl(): NativeShellControl;
  screen(): string;
  screenContains(needle: string): boolean;
  step(): boolean;
  run(maxSteps?: number): boolean;
  pushEvent(descriptor: unknown): void;
  pushKeyEvent(ch: number): void;
  widgetState(id: string): WidgetState | null;
  startTui(mouse?: boolean): void;
  startNative(
    title?: string,
    appId?: string,
    iconName?: string,
    singleInstance?: boolean,
    width?: number,
    height?: number,
  ): void;
  stopLive(): boolean;
  armWakeNotify(callback: () => void): void;
  disarmWakeNotify(): void;
  resize(width: number, height: number): void;
}

/** A `NativeApp.actions()` handle -- queued dialog/toast/overlay/focus calls safe to make from inside a callback. */
export interface NativeAppActions {
  showOverlay(kind: string, descriptor: unknown, anchor?: unknown): string;
  dismissOverlay(id: string): void;
  setLayoutDialogContent(content: unknown): void;
  /** Queues a focus move to widget `id`, applied once the current dispatch returns -- see `LayoutOptions.autoFocus` (`./nodes.ts`) for `_renderOnce`'s own call site. */
  setFocus(id: string): void;
}

/** A `NativeApp.waker()` handle -- delivers a value into the owning app's event stream from any thread. */
export interface NativeAppWaker {
  post(value: unknown): void;
  postAfter(delayMs: number, value: unknown): void;
}

/** A `NativeApp.shellControl()` handle -- see `App.shell`'s own doc. */
export interface NativeShellControl {
  showPanel(id: string): void;
  showBottomTab(id: string): void;
  toggleSidebar(): void;
  setSidebarVisible(visible: boolean): void;
  toggleBottomPanel(): void;
  setBottomPanelVisible(visible: boolean): void;
}

/**
 * Builds a {@link NativeApp} and supplies the two app-less native calls
 * `App` needs alongside it (`getCurrentCtx`, and a wake-driven `run` loop
 * sized for this implementation's own input-polling story). Registered via
 * {@link setNativeAppFactory}, or (see {@link defaultNativeAppFactory})
 * built lazily from the napi binding the first time an `App`'s constructor
 * needs one and none has been registered yet.
 */
export interface NativeAppFactory {
  createApp(width: number, height: number, shellConfig?: ShellConfigDescriptor): NativeApp;
  /** See `../index.ts`'s own `getCurrentCtx` doc. */
  getCurrentCtx(): RenderCtx | null;
  /** See `../index.ts`'s own `run` doc. */
  run(app: RunnableApp, fallbackIntervalMs?: number): RunHandle;
  /** The `fallbackIntervalMs` {@link App.runNative} passes to `run` -- see `../index.ts`'s own `NATIVE_INPUT_POLL_MS` doc for why a `startNative` session needs a tighter one than `run`'s own default. */
  nativeInputPollMs: number;
}

let nativeAppFactory: NativeAppFactory | null = null;

/**
 * Registers the implementation every later `new App(...)`/`new ShellApp(...)`
 * call builds on. `@quadraui/node/app`'s own entry point (`./index.ts`) calls
 * this with the napi binding the moment it's imported, so a plain
 * `new App(...)` keeps working exactly as before; a test (or a future
 * `quadraui-wasm` facade) that imports this module directly, bypassing that
 * entry point, calls this itself with a stub/alternate implementation
 * instead -- with no napi addon ever loaded. Replaces whatever was
 * registered before.
 */
export function setNativeAppFactory(factory: NativeAppFactory): void {
  nativeAppFactory = factory;
}

/**
 * The {@link NativeAppFactory} `requireNativeAppFactory` falls back to when
 * nothing has called {@link setNativeAppFactory} yet -- the napi binding,
 * loaded with a lazy `require("../index")` rather than a static import, so
 * importing this module (directly, bypassing `./index.ts`) never loads the
 * addon on its own; only actually constructing an `App`/`ShellApp` with no
 * factory registered does. Mirrors `./index.ts`'s own `setNativeAppFactory`
 * call exactly -- that module's static import just reaches the same
 * binding eagerly, as a side effect of being imported at all, instead of
 * this lazily. Same dynamic-`require` pattern as `./nodes.ts`'s own
 * `chatApply`.
 */
function defaultNativeAppFactory(): NativeAppFactory {
  const native = require("../index") as typeof import("../index");
  return {
    createApp: (width, height, shellConfig) => new native.QuiApp(width, height, shellConfig),
    getCurrentCtx: native.getCurrentCtx,
    run: native.run,
    nativeInputPollMs: native.NATIVE_INPUT_POLL_MS,
  };
}

/**
 * Returns whichever {@link NativeAppFactory} `new App(...)`/`new
 * ShellApp(...)` builds on: whatever {@link setNativeAppFactory} last
 * registered, or (the first time none has been) {@link
 * defaultNativeAppFactory}'s napi binding -- so a plain `new App(...)`, with
 * no `@quadraui/node/app` import in sight, keeps working exactly like it did
 * before this seam existed. A `setNativeAppFactory` call made before this
 * runs first (a test, or a future `quadraui-wasm` facade's own entry point)
 * still wins, and the addon is never loaded in that case.
 */
function requireNativeAppFactory(): NativeAppFactory {
  if (nativeAppFactory === null) {
    nativeAppFactory = defaultNativeAppFactory();
  }
  return nativeAppFactory;
}

/** Whether `value` is a promise (or any other thenable) -- the signal `App._invokeCallback`/`progress` use to tell an `async` callback's return value apart from a plain one. */
function isPromiseLike(value: unknown): value is PromiseLike<unknown> {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as { then?: unknown }).then === "function"
  );
}

/**
 * Resolves `true` once any one of `promises` settles, or `false` once
 * `timeoutMs` elapses first -- the race `App.drain` runs on each of its
 * own iterations. Clears its timer either way, so a `drain` call that
 * keeps looping (the common case: several promises outstanding, most
 * finishing well inside the deadline) never leaves a stray `setTimeout`
 * running past the point its own result stopped mattering.
 */
function raceAgainstTimeout(promises: ReadonlyArray<Promise<unknown>>, timeoutMs: number): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    const timer = setTimeout(() => resolve(false), timeoutMs);
    Promise.race(promises).then(
      () => {
        clearTimeout(timer);
        resolve(true);
      },
      () => {
        clearTimeout(timer);
        resolve(true);
      },
    );
  });
}

/**
 * A thread-safe-in-spirit, coalescing reporter for a worker that posts
 * many values in quick succession -- a byte count, a row index, a percent
 * complete -- where rendering every single one would flood the event loop
 * with a `step()`/render per value. Mirrors `quadraui-py`'s own
 * `quadraui.aio.progress(waker, cb)`; see that function's own doc for the
 * full coalescing contract ("at most one delivery in flight; a report
 * that lands before the pending one has run just overwrites the value it
 * will deliver").
 *
 * In Node there is no separate OS thread sharing this process's memory the
 * way a Python background thread does -- the idiomatic equivalent is a
 * `worker_threads.Worker`'s `postMessage`, which already lands on this
 * (the main) thread's own event loop by the time anything here runs. The
 * returned `report` is what a `"message"` handler for that worker (or any
 * other source of frequent values already running on this event loop)
 * calls; it still coalesces a burst of same-tick calls to the last one,
 * delivering through `host.scheduleImmediate` -- the next turn of the
 * event loop, same granularity `quadraui-py`'s own `call_soon_threadsafe`
 * delivers at.
 *
 * `cb` may itself be `async`; a rejection it raises is reported to
 * `console.error` rather than propagated (there is nothing left on the
 * stack to catch it by the time it rejects) or silently dropped. Each
 * delivery posts {@link PROGRESS_WAKE} afterwards so a live
 * `runTui()`/`runNative()` session re-steps and renders the value `cb`
 * just applied.
 */
export function progress<T>(waker: NativeAppWaker, cb: (value: T) => unknown): (value: T) => void {
  let pending: { value: T } | null = null;
  let scheduled = false;

  const deliver = (): void => {
    const slot = pending;
    pending = null;
    scheduled = false;
    if (slot === null) {
      return;
    }
    const result = cb(slot.value);
    if (isPromiseLike(result)) {
      Promise.resolve(result).catch((error: unknown) => {
        console.error("exception in a quadraui.aio progress callback", error);
      });
    }
    waker.post(PROGRESS_WAKE);
  };

  return (value: T): void => {
    pending = { value };
    if (scheduled) {
      return;
    }
    scheduled = true;
    host.scheduleImmediate(deliver);
  };
}
type ComponentStates = Map<unknown, Record<string, unknown>>;

/**
 * A stable id for a `Node` that didn't give its own: deterministic for a
 * given structural position, as long as the shape of the tree above it
 * (how many siblings, which slot names) doesn't change between renders --
 * the same assumption an array index or object key relies on anywhere
 * else.
 */
function autoId(path: ReadonlyArray<string | number>): string {
  return "auto:" + path.join(".");
}

/**
 * Mirrors `quadraui_binding_core::WIRE_VERSION` -- every tree
 * this layer renders carries it as a `"wire_version"` sibling key (see
 * `_renderOnce`), so the host's own version gate
 * (`quadraui_binding_core::wire::check_wire_version`) applies to a
 * typed-layer tree exactly the way it already does to a hand-built wire
 * object passed to `QuiApp.setRender` directly. This constant has no
 * runtime link to the Rust one (the Node package can't read a Rust crate
 * constant at import time), so it needs a matching bump by hand if that
 * constant ever changes.
 *
 * A `let`, not a `const`: the CommonJS build reads it back through
 * `exports.WIRE_VERSION` at stamping time below, so a test can force a
 * mismatch by reassigning `WIRE_VERSION` on the `@quadraui/node/app/runtime`
 * module -- the same trick `quadraui-py`'s own test suite plays on its
 * module-level `WIRE_VERSION`.
 */
export let WIRE_VERSION = 1;

function isNode(value: unknown): value is Node {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as Node).build === "function" &&
    typeof (value as Node).children === "object"
  );
}

function isComponentLike(value: unknown): value is ComponentLike {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as ComponentLike).view === "function" &&
    typeof (value as ComponentLike).initialState === "function"
  );
}

/**
 * The state a surviving slot carries into the first render after a hot
 * reload: the component's own `migrateState` if it defines one, otherwise
 * every existing value plus any key the current `initialState()` added.
 */
function migrateComponentState(
  component: ComponentLike,
  state: Record<string, unknown>,
): Record<string, unknown> {
  if (component.migrateState !== undefined) {
    return component.migrateState(state);
  }
  for (const [name, value] of Object.entries(component.initialState())) {
    if (!(name in state)) {
      state[name] = value;
    }
  }
  return state;
}

function stampVersion(wire: unknown): unknown {
  if (typeof wire === "object" && wire !== null && !Array.isArray(wire) && !("wire_version" in (wire as object))) {
    return { ...(wire as Record<string, unknown>), wire_version: WIRE_VERSION };
  }
  return wire;
}

function walk(
  value: Renderable,
  path: ReadonlyArray<string | number>,
  registry: Registry,
  oldStates: ComponentStates,
  newStates: ComponentStates,
  migrate = false,
  autoFocusIds: string[] = [],
): unknown {
  if (value === null || value === undefined) {
    return null;
  }
  if (Array.isArray(value)) {
    return value.map((item, i) => walk(item, [...path, i], registry, oldStates, newStates, migrate, autoFocusIds));
  }
  if (isComponentLike(value)) {
    const stateKey = value.key !== undefined ? value.key : JSON.stringify(path);
    let state = newStates.get(stateKey);
    if (state === undefined) {
      const surviving = oldStates.get(stateKey);
      if (surviving === undefined) {
        state = value.initialState();
      } else {
        state = migrate ? migrateComponentState(value, surviving) : surviving;
      }
      newStates.set(stateKey, state);
    }
    const child = value.view(state);
    return walk(child, [...path, "component"], registry, oldStates, newStates, migrate, autoFocusIds);
  }
  if (isNode(value)) {
    const nodeId = value.id ?? autoId(path);
    const childrenWire: Record<string, unknown> = {};
    for (const [slot, child] of Object.entries(value.children)) {
      childrenWire[slot] = walk(child, [...path, slot], registry, oldStates, newStates, migrate, autoFocusIds);
    }
    if (Object.keys(value.callbacks).length > 0) {
      registry[nodeId] = value.callbacks;
    }
    if (value.extraCallbacks !== undefined) {
      for (const [extraId, callbacks] of Object.entries(value.extraCallbacks(nodeId))) {
        if (Object.keys(callbacks).length > 0) {
          registry[extraId] = callbacks;
        }
      }
    }
    if (value.autoFocus === true) {
      autoFocusIds.push(nodeId);
    }
    const wire = value.build(nodeId, childrenWire);
    return value.layout === undefined ? wire : { ...wire, ...value.layout };
  }
  if (typeof value === "object") {
    return value;
  }
  throw new TypeError(`not a renderable node: ${JSON.stringify(value)}`);
}

/**
 * Canonical name of a raw `Key`: a plain top-level `KeyPressed` carries a
 * tagged object (`{Named: "Down"}`/`{Char: "o"}`/`{Named: {F: 2}}`); a
 * focus-scoped leaf event carries the already-stringified name. Both
 * collapse to the name (a function key becomes `"F2"`).
 */
function rawKeyName(key: unknown): string | null {
  if (typeof key === "string") {
    return key;
  }
  if (typeof key !== "object" || key === null) {
    return null;
  }
  const obj = key as Record<string, unknown>;
  if (typeof obj.Char === "string") {
    return obj.Char;
  }
  const named = obj.Named;
  if (named === undefined || named === null) {
    return null;
  }
  if (typeof named === "object") {
    return `F${(named as Record<string, unknown>).F}`;
  }
  return named as string;
}

/**
 * The canonical key name out of a key event in any shape a backend
 * delivers one: a plain top-level `KeyPressed`, or a focus-scoped
 * `{"<Tree/List/TabBar/...>": [id, {KeyPressed: ...}]}` -- the focus
 * manager rewrites a focused leaf's own keys into that shape before this
 * layer ever sees them. Returns `null` for anything else, including a
 * bare-string event.
 */
export function keyName(event: unknown): string | null {
  if (typeof event !== "object" || event === null) {
    return null;
  }
  const obj = event as Record<string, unknown>;
  if ("KeyPressed" in obj) {
    const payload = obj.KeyPressed as { key: unknown };
    return rawKeyName(payload.key);
  }
  for (const inner of Object.values(obj)) {
    if (Array.isArray(inner) && inner.length === 2) {
      const [, activation] = inner as [unknown, unknown];
      if (activation && typeof activation === "object" && "KeyPressed" in (activation as object)) {
        return rawKeyName((activation as Record<string, { key: unknown }>).KeyPressed.key);
      }
    }
  }
  return null;
}

/** A `KeyPressed` event's modifier flags, read from the wire's `Modifiers` shape. */
export interface KeyModifiers {
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
  cmd: boolean;
}

/**
 * {@link keyName}'s key name plus the modifiers and routing shape
 * {@link isQuitKey} already reads off a `KeyPressed` event, exported so an
 * app can do its own modifier-aware chord matching (e.g. Ctrl-W) without
 * hand-parsing either event shape itself. `bare` is `true` for a plain
 * top-level `KeyPressed` and `false` for one arriving scoped inside a
 * focused widget's own event (see {@link keyName}'s own doc for both
 * shapes). `null` for anything that is not a `KeyPressed` event.
 */
export interface KeyInfo {
  key: string | null;
  modifiers: KeyModifiers;
  bare: boolean;
}

/**
 * The `KeyPressed` payload out of a key event in either shape {@link keyName}
 * accepts, and whether it arrived bare (`true`) or focus-scoped inside a
 * focused widget's own event (`false`). `null` for anything else.
 */
function keyPressed(event: unknown): [Record<string, unknown>, boolean] | null {
  if (typeof event !== "object" || event === null) {
    return null;
  }
  const obj = event as Record<string, unknown>;
  if ("KeyPressed" in obj) {
    return [obj.KeyPressed as Record<string, unknown>, true];
  }
  for (const inner of Object.values(obj)) {
    if (Array.isArray(inner) && inner.length === 2) {
      const activation = inner[1] as unknown;
      if (activation && typeof activation === "object" && "KeyPressed" in (activation as object)) {
        return [(activation as Record<string, Record<string, unknown>>).KeyPressed, false];
      }
    }
  }
  return null;
}

/**
 * {@link KeyInfo} for any key event {@link keyName} would also read, so an
 * app's own chord matching (e.g. Ctrl-W) reads one modifier shape no matter
 * which widget's focus the key routed through.
 */
export function keyInfo(event: unknown): KeyInfo | null {
  const found = keyPressed(event);
  if (found === null) {
    return null;
  }
  const [payload, bare] = found;
  const rawModifiers = (payload.modifiers ?? {}) as Record<string, unknown>;
  return {
    key: rawKeyName(payload.key),
    modifiers: {
      shift: Boolean(rawModifiers.shift),
      ctrl: Boolean(rawModifiers.ctrl),
      alt: Boolean(rawModifiers.alt),
      cmd: Boolean(rawModifiers.cmd),
    },
    bare,
  };
}

/**
 * Ctrl-C in any key shape that reaches the app (a focused text field
 * consumes it, so it never arrives); `q` or Escape only as a bare `KeyPressed`, which
 * no focused widget claimed (a focused widget's keys arrive wrapped in its
 * own event, and a focused text field turns `q` into an edit).
 */
function isQuitKey(event: unknown): boolean {
  const found = keyInfo(event);
  if (found === null || found.key === null) {
    return false;
  }
  const { key: name, modifiers, bare } = found;
  if (modifiers.ctrl && (name === "c" || name === "C")) {
    return true;
  }
  if (!bare || modifiers.ctrl || modifiers.alt || modifiers.cmd) {
    return false;
  }
  return name === "q" || name === "Escape";
}

/** The `User` payload {@link App.quit} posts when it is called outside a dispatch, so the next step's handler call sees it and ends the run. */
const QUIT_WAKE = "quadraui.app:quit";

/**
 * The `User` payload {@link App._armTickWake} schedules through
 * `_quitWaker.postAfter` to get `_tick` called again at exactly the next
 * due `tickInterval` boundary, rather than waiting for `AppLogic::tick`'s
 * own idle-poll fallback (see {@link DEFAULT_TICK_INTERVAL}'s own doc) or
 * whichever native-event batch happens to arrive first. `_handleEvent`
 * recognizes and swallows it the same way it already does
 * {@link QUIT_WAKE}/`hr.HOT_RELOAD_WAKE` -- it carries no payload of its
 * own; the step it triggers calls `_tick` again regardless. Exported (like
 * {@link PROGRESS_WAKE}) so a test can assert a scheduled wake carries it,
 * without hardcoding the literal.
 */
export const TICK_WAKE = "quadraui.app:tick_wake";

/**
 * `AppOptions.tickInterval`'s own default (seconds): how often `onTick`
 * actually runs. `QuiApp.setTickHandler`'s underlying `AppLogic::tick` fires
 * far more often than this -- after every native-event batch, and at most
 * once per `quadraui::runtime::IDLE_POLL_CEILING` (250ms) while idle, neither
 * of which lands anywhere near a sub-250ms `tickInterval` on its own -- so
 * `App._tick` both throttles those extra wakes down to this cadence and, via
 * {@link App._armTickWake}, schedules a {@link TICK_WAKE} through
 * `_quitWaker.postAfter` for the next due boundary, the Node-level stand-in
 * for `Reaction::RedrawAfter`/`Backend::requestFrameIn` (neither reachable
 * from here) that keeps a live `runTui()`/`runNative()` session on cadence
 * instead of only the idle-poll fallback's coarser one.
 */
const DEFAULT_TICK_INTERVAL = 0.1;

/**
 * {@link App.showDialog}'s own fixed `layout_dialog` chrome id (passed as
 * the `dialog.id` wire key) and `walk` path prefix: there is only ever one
 * `showDialog`-opened dialog at a time (the same single-slot contract
 * `confirm`/`alert` already document), so a fixed id/path, rather than one
 * derived per call, is enough to keep every render's re-walk of
 * `App._dialogContent` resolving the same node ids as the original
 * `showOverlay` call that painted it.
 */
const DIALOG_ID = "dialog:app";

/**
 * {@link App.closeDialog}'s own dismiss id: `showOverlay`/`dismissOverlay`'s
 * `"layout_dialog"` *kind* sentinel, not a popover's/layout-dialog's own
 * chrome id (that id is only `showOverlay`'s *return* value, for a caller
 * that wants to tell two of its own popovers apart -- not meaningful here,
 * with only one `showDialog` dialog ever open at a time).
 */
const DIALOG_KIND = "layout_dialog";

const DIALOG_PATH: ReadonlyArray<string | number> = ["dialog"];

/**
 * {@link App.showPopover}'s own fixed `"popover"`-kind float id and `walk`
 * path prefix -- the popover counterpart of {@link DIALOG_ID}/
 * {@link DIALOG_PATH}, same single-slot reasoning: only one
 * `showPopover`-opened popover is ever open at a time.
 */
const POPOVER_ID = "popover:app";

/**
 * {@link App.closePopover}'s own dismiss id, and the `kind` every
 * `showPopover`/`PopoverDismissed` wire shape carries -- the popover
 * counterpart of {@link DIALOG_KIND}.
 */
const POPOVER_KIND = "popover";

const POPOVER_PATH: ReadonlyArray<string | number> = ["popover"];

/**
 * The `User` payload `App._invokeCallback` posts once an `async` node
 * callback's returned promise settles, so a live `runTui()`/`runNative()`
 * session (driven by `../index.ts`'s own wake-driven `run`) re-steps and
 * renders whatever mutation it made after its own `await` without waiting
 * on `run`'s fallback poll. `_handleEvent` recognizes and swallows it the
 * same way it already does {@link QUIT_WAKE} -- it carries no payload of
 * its own; the step this triggers renders current state regardless.
 */
const ASYNC_CALLBACK_WAKE = "quadraui.app:async-callback";

/**
 * {@link progress}'s own `User` wake, posted after each coalesced
 * delivery for the same reason {@link ASYNC_CALLBACK_WAKE} is -- so a live
 * session re-steps and renders the value its `cb` just applied.
 */
export const PROGRESS_WAKE = "quadraui.aio:progress";

const ACTIVATE_KEY_NAMES = new Set(["Enter", " "]);

function isActivateKey(name: string | null): boolean {
  return name !== null && ACTIVATE_KEY_NAMES.has(name);
}

/**
 * Maps a container-event wrapper's own key (`event.Tree`, `event.DataTable`,
 * ...) to `{variantName: [callbackName, argsFromPayload]}` -- the shape
 * every typed leaf node constructor's own `on*` option documents.
 */
const CONTAINER_EVENT_MAP: Record<
  string,
  Record<string, [string, (payload: Record<string, unknown>) => unknown[]]>
> = {
  Tree: {
    RowClicked: ["on_click", (p) => [p.path, p.button]],
    RowToggleExpand: ["on_toggle_expand", (p) => [p.path]],
    RowDoubleClicked: ["on_activate", (p) => [p.path]],
    SelectionChanged: ["on_select", (p) => [p.path]],
    SelectionSet: ["on_selection", (p) => [p.paths]],
    ContextMenuRequested: ["on_context_menu", (p) => [p.path, p.position]],
    ScrollChanged: ["on_scroll", (p) => [p.scroll_offset]],
    RowAction: ["on_row_action", (p) => [p.path, p.action_id]],
  },
  DataTable: {
    // `RowDoubleClicked`/`RowActivated` are dispatched by `_dispatch`'s own
    // `DataTable` block above this map, not here -- they need the last
    // `ColumnFocused` column as a trailing `onActivate` argument, which
    // this table's flat per-variant payload alone can't supply.
    RowSelected: ["on_select", (p) => [p.idx]],
    HeaderClicked: ["on_header_click", (p) => [p.col]],
    ColumnResized: ["on_column_resized", (p) => [p.col, p.overrides]],
    SelectionSet: ["on_selection", (p) => [p.indices]],
    // `col` is the column under the pointer ([`DataTableLayout::column_hit`]
    // on the Rust side), `None`/`null` when the press landed outside every
    // column -- same shape `RowClicked`'s own `col` below carries.
    ContextMenuRequested: ["on_context_menu", (p) => [p.idx, p.position, p.col]],
    RowClicked: ["on_click", (p) => [p.idx, p.button, p.col]],
    ScrollChanged: ["on_scroll", (p) => [p.scroll_offset]],
    // Left/Right moved the keyboard's column cursor, or a press landed on
    // a different column than it was last on -- see `DataTable::
    // focus_column` on the Rust side.
    ColumnFocused: ["on_column_focus", (p) => [p.col]],
    // Inline cell edit, the same request/seed and commit/cancel shape
    // `CellGrid`'s own map below follows.
    CellEditRequested: ["on_edit_request", (p) => [p.row, p.col]],
    CellEditStarted: ["on_edit_start", (p) => [p.row, p.col, p.edit]],
    CellEditChanged: ["on_edit_change", (p) => [p.row, p.col, p.edit]],
    CellEditCommitted: ["on_edit_commit", (p) => [p.row, p.col, p.text]],
    CellEditCancelled: ["on_edit_cancel", (p) => [p.row, p.col]],
  },
  List: {
    SelectionChanged: ["on_select", (p) => [p.idx]],
    ItemDoubleClicked: ["on_activate", (p) => [p.idx]],
    ItemActivated: ["on_activate", (p) => [p.idx]],
    SelectionSet: ["on_selection", (p) => [p.indices]],
    ContextMenuRequested: ["on_context_menu", (p) => [p.idx, p.position]],
    ItemClicked: ["on_click", (p) => [p.idx, p.button]],
  },
  TreeTableController: {
    RowSelected: ["on_select", (p) => [p.id]],
    RowActivated: ["on_activate", (p) => [p.id]],
    ToggleExpand: ["on_toggle_expand", (p) => [p.id, p.expand]],
    ChildrenRequested: ["on_children_requested", (p) => [p.id]],
    ChildrenWindowRequested: ["on_children_window_requested", (p) => [p.id, p.start, p.count]],
    SortChanged: ["on_header_click", (p) => [p.col]],
    SelectionSet: ["on_selection", (p) => [p.ids]],
    ContextMenuRequested: ["on_context_menu", (p) => [p.id, p.position]],
    ColumnResized: ["on_column_resized", (p) => [p.col, p.overrides]],
    ScrollChanged: ["on_scroll", (p) => [p.scroll_offset]],
  },
  IconGrid: {
    SelectionChanged: ["on_select", (p) => [p.idx]],
    ItemActivated: ["on_activate", (p) => [p.idx]],
    ContextMenuRequested: ["on_context_menu", (p) => [p.idx, p.position]],
  },
  TabBar: {
    TabClosed: ["on_close", (p) => [p.index]],
    TabActivated: ["on_activate", (p) => [p.index]],
    TabReordered: ["on_reorder", (p) => [p.from_index, p.to_index]],
    ButtonClicked: ["on_button_click", (p) => [p.id]],
    ContextMenuRequested: ["on_context_menu", (p) => [p.index, p.position]],
    TabMiddleClicked: ["on_middle_click", (p) => [p.index]],
  },
  Workspace: {
    Opened: ["on_open", (p) => [p.id, p.index]],
    Activated: ["on_activate", (p) => [p.id, p.index]],
    Closed: ["on_close", (p) => [p.id, p.index]],
    Reordered: ["on_reorder", (p) => [p.id, p.from, p.to]],
    Promoted: ["on_promote", (p) => [p.id]],
  },
  Toolbar: {
    ButtonClicked: ["on_click", (p) => [p.id, p.is_active]],
    GroupSelected: ["on_group_select", (p) => [p.group, p.id]],
    // `rect` is the clicked pill's/chevron's own painted bounds, surface-
    // absolute -- the same anchor space `show_overlay`'s own anchor
    // argument takes. A callback declared with just `(id)` keeps working
    // unchanged -- JS ignores a positional argument a function didn't
    // declare a parameter for.
    MenuRequested: ["on_menu", (p) => [p.id, p.rect]],
    OverflowRequested: ["on_overflow", (p) => [p.id, p.rect]],
  },
  Chat: {
    Submit: ["on_submit", (p) => [p.text]],
    StopRequested: ["on_stop", () => []],
    Cancelled: ["on_cancel", () => []],
    KeyPressed: ["on_key", (p) => [p.key, p.modifiers]],
    TurnClicked: ["on_turn_click", (p) => [p.turn_idx, p.row_in_turn]],
    InputChanged: ["on_chat_state", (p) => [{ InputChanged: p }]],
    TranscriptScrolled: ["on_chat_state", (p) => [{ TranscriptScrolled: p }]],
    FocusedTurnChanged: ["on_chat_state", (p) => [{ FocusedTurnChanged: p }]],
    TurnCollapsed: ["on_chat_state", (p) => [{ TurnCollapsed: p }]],
  },
  Breadcrumbs: {
    CrumbClicked: ["on_click", (p) => [p.index]],
    EditRequested: ["on_edit_request", () => []],
    CrumbMenuRequested: ["on_crumb_menu", (p) => [p.index, p.position]],
  },
  StatusBar: {
    SegmentClicked: ["on_segment_click", (p) => [p.id]],
  },
  CellGrid: {
    Navigated: ["on_navigate", (p) => [p.cursor, p.selection_anchor ?? null, p.row_scroll, p.col_scroll]],
    CursorMoved: ["on_cursor_move", (p) => [p.row, p.col]],
    CellsRequested: ["on_cells_requested", (p) => [p.row_start, p.col_start, p.rows, p.cols]],
    CellEditRequested: ["on_edit_request", (p) => [p.row, p.col]],
    CellEditStarted: ["on_edit_start", (p) => [p.row, p.col, p.edit]],
    CellEditChanged: ["on_edit_change", (p) => [p.row, p.col, p.edit]],
    CellEditCommitted: ["on_edit_commit", (p) => [p.row, p.col, p.text]],
    CellEditCancelled: ["on_edit_cancel", (p) => [p.row, p.col]],
    CellToggled: ["on_toggle", (p) => [p.row, p.col, p.checked]],
    CellClicked: ["on_cell_click", (p) => [p.row, p.col, p.button]],
  },
  Editor: {
    Pointer: ["on_pointer", (p) => [p.hit, p.col, p.kind, p.mods]],
    Scrollbar: ["on_scrollbar", (p) => [p.axis, p.fraction, p.kind, p.mods]],
    Wheel: ["on_wheel", (p) => [p.dx, p.dy, p.mods]],
  },
  Palette: {
    QueryChanged: ["on_query_change", (p) => [p.value]],
    SelectionChanged: ["on_select", (p) => [p.idx]],
    ItemConfirmed: ["on_confirm", (p) => [p.idx]],
    ExpandToggled: ["on_toggle_expand", (p) => [p.idx, p.expanded]],
    Closed: ["on_close", () => []],
    KeyPressed: ["on_key", (p) => [p.key, p.modifiers]],
  },
  Terminal: {
    SelectStart: ["on_select_start", (p) => [p.row, p.col]],
    SelectExtend: ["on_select_extend", (p) => [p.row, p.col]],
    SelectEnd: ["on_select_end", () => []],
    Scroll: ["on_scroll", (p) => [p.delta]],
  },
  Chart: {
    DataPointHovered: ["on_hover", (p) => [p.point ?? null]],
    Clicked: ["on_click", () => []],
    DataPointClicked: ["on_point_click", (p) => [p.series_idx, p.data_idx]],
    LegendClicked: ["on_legend_click", (p) => [p.series_idx]],
  },
  DiffView: {
    Scrolled: ["on_scroll", (p) => [p.scroll_offset]],
    PaneFocused: ["on_pane_focus", (p) => [p.pane]],
  },
  // `Body` isn't here -- its payload is itself a full `UiEvent`, not a
  // fixed-arity argument tuple, so `_dispatch` special-cases it (right
  // before this map's own loop) by recursing into `_dispatch` with that
  // inner event instead.
  MultiSectionView: {
    HeaderActivated: ["on_header_activate", (p) => [p.section, p.hit]],
    CollapseChanged: ["on_collapse", (p) => [p.section, p.collapsed]],
    SectionResized: ["on_resize", (p) => [p.above, p.above_size, p.below, p.below_size]],
    ScrollChanged: ["on_scroll", (p) => [p.section ?? null, p.offset]],
    AuxActivated: ["on_aux_activate", (p) => [p.section, p.hit]],
    AuxInputChanged: ["on_aux_change", (p) => [p.section, p.text, p.caret]],
    AuxInputSubmitted: ["on_aux_submit", (p) => [p.section, p.text]],
  },
};

/**
 * Maps a `CommandCenterTarget` (the flat `{CommandCenterActivated: {widget:
 * .., target: ..}}` event's own `target`) to the callback name
 * {@link CommandCenter}'s own `onBack`/`onForward`/`onSearch` option
 * documents -- see `_dispatch`'s own handling, right beside the
 * `ButtonActivated` case this event shape otherwise matches (flat, not
 * wrapped under a container key, since `UiEvent::CommandCenterActivated`
 * carries no sub-event enum of its own to key {@link CONTAINER_EVENT_MAP} by).
 */
const COMMAND_CENTER_TARGET_CALLBACK: Record<string, string> = {
  Back: "on_back",
  Forward: "on_forward",
  Search: "on_search",
};

/**
 * Maps a `FormEvent` field-change variant (the `{"Form": [widgetId,
 * {<variant>: <payload>}]}` activation's own key) to `[callbackName,
 * extractArgs]` -- the shape every typed field builder's own
 * `onChange`/`onSubmit` keyword documents, and the one every standalone
 * leaf that reuses this event shape (`Checkbox`, `Slider`, `Select`,
 * `Password`, `TextArea`, `ComboBox` -- see
 * `quadraui_binding_core::extra_paint`'s own doc) shares with it.
 *
 * Unlike {@link CONTAINER_EVENT_MAP}, which is keyed by the event's own
 * wrapper id (one widget per event), `_dispatchFormField` looks this up
 * by the *payload's* own `id` -- a `Form`-embedded field's own id, never
 * the wrapping `Form`'s (the engine's `UiEvent::Form`'s outer id is the
 * `Form`'s; `FormEvent`'s own `id` is the field's). A standalone leaf's
 * payload id and its event's outer id are the same value, so this lookup
 * is correct for both shapes without needing to know which one it's
 * looking at. `ButtonClicked` is not here -- `_dispatchButtonClicked`
 * claims it first, with its own click-vs-activation split.
 *
 * `ComboBox` is a controlled component (see its own doc in `nodes.ts`):
 * every one of its four `FormEvent` variants, including
 * `ComboBoxHighlightChanged` (Up/Down moving the dropdown cursor), maps
 * to a callback here, and the app must apply each one back onto the
 * descriptor for the box to do anything past the first keystroke.
 */
const FORM_FIELD_EVENT_MAP: Record<string, [string, (payload: Record<string, unknown>) => unknown[]]> = {
  ToggleChanged: ["on_change", (p) => [p.value]],
  TextInputChanged: ["on_change", (p) => [p.value]],
  TextInputCommitted: ["on_submit", (p) => [p.value]],
  SliderChanged: ["on_change", (p) => [p.value]],
  DropdownChanged: ["on_change", (p) => [p.selected_idx]],
  ComboBoxTextChanged: ["on_text_change", (p) => [p.value]],
  ComboBoxHighlightChanged: ["on_highlight_change", (p) => [p.index]],
  ComboBoxCommitted: ["on_commit", (p) => [p.value]],
  ComboBoxCancelled: ["on_cancel", () => []],
  NumberChanged: ["on_change", (p) => [p.value]],
  RadioChanged: ["on_change", (p) => [p.selected]],
};

/**
 * One button `App.confirm`/`App.alert` offers -- the same shape
 * `showOverlay`'s own `"message_dialog"` `buttons` field takes. Kept local rather
 * than imported from `../wire`: that generated module has no standalone
 * name for this shape, only `DialogButton`'s `tint`/`spec`
 * extras this layer's own two helpers don't expose.
 */
export interface DialogButton {
  id: string;
  label: string;
  is_default?: boolean;
  is_cancel?: boolean;
}

/** `App.confirm`/`App.alert`'s own `severity` option -- an optional tint on the dialog chrome; has no effect on which button resolves the returned promise. */
export type DialogSeverity = "info" | "question" | "warning" | "error";

/**
 * {@link App.showPopover}'s own options: the size and anchor
 * {@link Float} already supports (`anchor`/`border`/`bg`/`transparent`,
 * re-exported from `../wire` rather than redeclared here), plus `width`/
 * `height` (`FloatMeasure`'s own fields -- the box the popover reserves,
 * border included, same "whole box" contract `Float::layout` documents)
 * and `onClose`. Unlike {@link App.showDialog}'s `width`/`height`, both
 * are required: a popover has no viewport-relative default size to fall
 * back to. `focusable` is omitted on purpose -- the engine forces a
 * content-bearing float's own `focusable` to `true` regardless of what a
 * caller sets, so exposing it here would only be misleading.
 */
export interface PopoverOptions {
  anchor: Anchor;
  width: number;
  height: number;
  border?: boolean;
  bg?: Color | null;
  transparent?: boolean;
  /**
   * Called when the popover closes on its own -- Escape (when nothing in
   * `content` claims it first) or a click outside its bounds -- never for
   * an explicit {@link App.closePopover} call, which already told its own
   * caller.
   */
  onClose?(): unknown;
}

export interface AppOptions {
  /**
   * Builds this frame's tree. `Renderable` permits `null`/`undefined` for
   * a child slot (see that type's own doc), but returning either one
   * here at the top level still throws `InvalidDescriptorError` -- the
   * native `QuiApp.setRender` callback this wraps requires a plain
   * object, the same gate `quadraui-py`'s own `render` callback has
   * always had. Return `{}` (or a `Node`/`Component` tree) for an empty
   * frame instead.
   *
   * `ctx` is this frame's {@link RenderCtx} -- real text measurement
   * (`measureText`/`lineHeight`/`charWidth`), cell-grid-vs-pixel surface
   * facts (`cellGrid`/`scale`), and read-only theme/style token lookup by
   * name (`themeToken`/`styleToken`), answered from the live backend
   * painting this exact frame. A `view` declared with no parameters (every
   * one written before this existed) keeps working unchanged -- JS simply
   * ignores an argument a function never declared.
   */
  view(ctx: RenderCtx): Renderable;
  /**
   * Called for every event this layer's own dispatch doesn't claim (a
   * global key, an unrecognized shape, ...) -- the escape hatch a
   * keyboard-driven app (arrow keys moving a cursor with no single widget
   * "owning" them) still needs; see {@link keyName} for pulling a key name
   * out of whatever shape it arrived in. It sees a default quit key
   * ({@link quitKeys}) before the app quits, and returning `true` keeps
   * the app running. It is the first handler of the chain
   * {@link App.setOnEvent} adds to; returning `true` also stops the event
   * reaching handlers registered there.
   */
  onEvent?(event: unknown): boolean | void;
  /**
   * Called when the window's own close control (an OS close button, Cmd-Q,
   * Alt-F4, ...) is about to close it, and for a built-in quit key
   * ({@link quitKeys}: an unclaimed `q`/Escape, or Ctrl-C) as well -- never
   * for {@link App.quit}, which ends the run unconditionally. Returning
   * `true` vetoes the close (or the quit key) and keeps the app running;
   * returning `undefined` (no explicit `return`, the common case for an app
   * with nothing to confirm) or `false` lets it close, same as with no
   * handler registered at all. An app that wants a confirm returns `true`
   * here, opens {@link App.confirm}/{@link App.showDialog}, and calls
   * {@link App.quit} once the user agrees -- `quit()` called from that later
   * callback (after this handler's own dispatch has already returned) still
   * ends the run. It is the first handler of the chain
   * {@link App.setOnWindowClose} adds to; the first one to return `true`
   * vetoes the close/quit and stops the rest of the chain from running.
   */
  onWindowClose?(): boolean | void;
  /**
   * Runs on the main thread -- between frames, never overlapping a node
   * callback's own dispatch -- at most once every {@link tickInterval}
   * seconds (default {@link DEFAULT_TICK_INTERVAL}, 100ms); a mutation it
   * makes is already visible by the time it returns, the same
   * "no explicit redraw call needed" guarantee any other callback here
   * gets. It is the hook time-driven state -- a toast's countdown, an
   * export's progress bar, a spinner's frame -- animates through, instead
   * of jumping straight to its end state with no frames in between. Driven
   * the same way under `runTui()`/`runNative()` and a headless
   * `step()`/`run()` loop -- a live session is kept on `tickInterval`'s own
   * cadence by {@link App._armTickWake} (see {@link TICK_WAKE}'s own doc),
   * not just whatever cadence `AppLogic::tick`'s idle-poll fallback happens
   * to run at, so a sub-250ms `tickInterval` is actually honoured rather
   * than rounded up to that ceiling. `quadraui.testing.Harness.tick(n)`
   * advances this app's own virtual clock by `n` intervals for a
   * deterministic headless test, with no real sleep (and no `TICK_WAKE`
   * scheduled, since nothing needs to actually wait for one). Call
   * {@link App.quit} from inside it to end the run, the same as from any
   * other callback here -- its own return value is ignored.
   */
  onTick?(): unknown;
  /** How often, in seconds, {@link onTick} actually runs. Defaults to {@link DEFAULT_TICK_INTERVAL} (100ms); ignored when `onTick` is omitted. */
  tickInterval?: number;
  /**
   * `q` or Escape quit unless the focused widget takes the key, and Ctrl-C
   * quits unless a focused text field takes it. `false` turns all three
   * off. Defaults to `true`.
   *
   * A quit key runs the same {@link onWindowClose} veto chain as the
   * window's own close control before it actually quits -- a handler that
   * returns `true` there keeps the app running for `q`/Escape/Ctrl-C too,
   * not just an OS close button or Cmd-Q/Alt-F4.
   */
  quitKeys?: boolean;
  /**
   * Turns an unrecognised optional wire key on `view()`'s returned tree
   * (a misspelt prop, a typo'd slot) into a raised `InvalidDescriptorError`
   * out of the render that found it, instead of the default one-time
   * {@link onUnknownKey} report -- see the wrapped `QuiApp.setStrict`'s own
   * doc. Omit (or pass `false`) to keep the warn-and-continue default.
   */
  strict?: boolean;
  /**
   * Called as `onUnknownKey({key, path})` at most once per distinct `key`
   * for this app's whole lifetime, whenever `view()`'s returned tree
   * carries an unrecognised optional key and {@link strict} hasn't turned
   * that into a raised error instead -- see the wrapped
   * `QuiApp.setOnUnknownKey`'s own doc.
   */
  onUnknownKey?(info: { key: string; path: string }): void;
  /**
   * Wraps the app in shell chrome: an activity bar, a sidebar and an
   * optional bottom panel, with `view()` painted into the main content area
   * instead of the whole viewport. See {@link ShellOptions}.
   */
  shell?: ShellOptions;
}

/**
 * The chrome an {@link App} is wrapped in when `AppOptions.shell` is set.
 * `config` has `QuiApp.runShell`'s `ShellConfig` shape (`title`, `panels`,
 * `bottom_panel`, ...); the two callbacks receive the chrome's own events
 * -- a panel switch, a sidebar or bottom-panel resize or hide -- which
 * never reach `onEvent`.
 */
export interface ShellOptions {
  /** Tree painted into the sidebar body under the active panel's header. */
  sidebarView?: (ctx: RenderCtx) => Renderable;
  /** Tree painted into the title bar (the config needs `has_title_bar`). */
  titleBarView?: (ctx: RenderCtx) => Renderable;
  /** Tree painted into the status bar (the config needs `has_status_bar`). */
  statusBarView?: (ctx: RenderCtx) => Renderable;
  /** Tree painted under the bottom panel's tab strip; read the active tab from `onBottomPanelEvent`. */
  bottomPanelView?: (ctx: RenderCtx) => Renderable;
  config: ShellConfigDescriptor;
  onShellEvent?(event: unknown): void;
  onBottomPanelEvent?(event: unknown): void;
}

export interface HotReloadOptions {
  /**
   * How often (milliseconds) to stat the watched files; `null` checks
   * nothing until {@link App.reloadIfChanged} is called by hand.
   */
  interval?: number | null;
  /** Runs after every successful reload, before the first render with the new code. */
  onReload?(app: App): void;
  /**
   * Objects whose class lives in a watched module: each keeps its identity
   * and its own properties while its prototype is re-pointed at the
   * reloaded class of the same name, so its methods become the new code.
   */
  preserve?: ReadonlyArray<object>;
}

/**
 * A {@link NativeApp} driven by a `view()` callback returning `Node`/
 * `Component` trees, with events dispatched to the `on*` callbacks those
 * trees carried on their last render rather than a hand-written `handle`.
 */
export class App {
  /**
   * The app this wraps. Typed as the full napi {@link QuiApp} (not the
   * narrower {@link NativeApp} this file's own internals drive it
   * through -- see "The native app seam" above) so existing code reaching
   * past `App` for a method this seam doesn't name (`qui.setFocus`,
   * `qui.cellColors`, `qui.queueDialogEvents`, ...) keeps compiling.
   */
  qui: QuiApp;
  /**
   * A {@link QuiAppActions} handle, shared with every render/event/tick
   * callback -- the sanctioned way to open a dialog/toast/context menu/...
   * from inside one instead of calling the matching `qui` method directly
   * (that would raise `ReentrantCallError` mid-dispatch); see
   * `../index.ts`'s own facade doc for the full restricted-method list.
   * `confirm`/`alert` queue through this rather than `qui` for exactly
   * that reason. Typed as the full napi type for the same reason {@link qui}
   * is, even though this file's own internals only ever call the
   * {@link NativeAppActions} subset of it.
   */
  actions: QuiAppActions;
  /**
   * The id -> {eventName: callback} registry the most recent render built
   * -- leading-underscore, not actually private: an own test (or a REPL
   * poking at id-stability/dispatch) reads it directly the same way
   * `quadraui.app`'s own Python test suite reads `App._registry`.
   */
  _registry: Registry = {};
  _componentStates: ComponentStates = new Map();
  _menuViews: Record<string, Record<string, unknown>> = {};
  _focusedId: string | null = null;
  /**
   * Every id a {@link LayoutOptions.autoFocus} node has already applied
   * `actions.setFocus` for, across this app's whole lifetime -- so a node
   * that keeps re-rendering with `autoFocus: true` (a controlled field the
   * view keeps passing the same options to) only ever claims focus once,
   * the first render its id appears in, exactly like a real HTML
   * `autofocus` attribute. An id that later stops rendering and comes back
   * (a closed-then-reopened dialog reusing the same id) is still treated as
   * already seen; a host that wants a fresh claim each time gives that
   * node a fresh id instead.
   */
  private _autoFocusApplied: Set<string> = new Set();
  /**
   * The resolvers waiting on `UiEvent::MessageDialogResolved`, bottom to
   * top: at most one for `confirm`/`alert` and one for `showDialog`, in the
   * order the engine stacks their dialogs. Only the topmost dialog takes
   * input, so an answer always belongs to the last entry. A dialog opened
   * some other way (a raw `actions.showOverlay("message_dialog", ...)`/
   * `qui.showOverlay("message_dialog", ...)` call) has no entry here; with
   * none waiting, its event falls through `_dispatch` to `onEvent` like any
   * other unclaimed one.
   */
  private _pendingDialogs: Array<{
    kind: "message" | "layout";
    resolve: (id: string) => void;
  }> = [];
  /**
   * The content tree {@link showDialog} last opened, or `null` when no
   * `showDialog`-opened dialog is currently open -- see that method's own
   * doc for why `_renderOnce` re-walks it every render.
   */
  private _dialogContent: Renderable = null;
  /**
   * The content tree {@link showPopover} last opened, or `null` when no
   * `showPopover`-opened popover is currently open -- the popover
   * counterpart of {@link _dialogContent}, same "`_renderOnce` re-walks it
   * every render" reasoning.
   */
  private _popoverContent: Renderable = null;
  /** {@link showPopover}'s own `onClose`, remembered until it fires or {@link closePopover} clears it. */
  private _popoverOnClose: (() => unknown) | undefined;
  /**
   * The promise an `async` node callback (`onClick`, `onActivate`, ...)
   * returned, for every one still outstanding -- see
   * {@link _invokeCallback}'s own doc. {@link drain} waits on exactly
   * these.
   */
  private _pendingCallbacks: Set<Promise<unknown>> = new Set();
  /** The exception a failed reload recorded, or `null` after a successful one. */
  reloadError: unknown = null;
  /** How many reloads have succeeded and rendered. */
  reloadCount = 0;
  private _view: (ctx: RenderCtx) => Renderable;
  private _sidebarView: ((ctx: RenderCtx) => Renderable) | undefined;
  private _bottomPanelView: ((ctx: RenderCtx) => Renderable) | undefined;
  private _titleBarView: ((ctx: RenderCtx) => Renderable) | undefined;
  private _statusBarView: ((ctx: RenderCtx) => Renderable) | undefined;
  private _titleBarWire: unknown = null;
  private _statusBarWire: unknown = null;
  /**
   * Changes the shell from app code: show/hide/toggle the sidebar and bottom
   * panel, switch the sidebar panel or bottom-panel tab. Present on a
   * {@link ShellApp}; every call only queues, so it is safe from any callback,
   * and takes effect at the shell's next event or tick. Typed as the full
   * napi {@link QuiShellControl}, for the same reason {@link qui} is.
   */
  shell?: QuiShellControl;
  /** Wire of the shell regions staged by the latest main render, handed to the native side right after it. */
  private _sidebarWire: unknown = null;
  private _bottomPanelWire: unknown = null;
  /**
   * Every registered global `onEvent` handler, in registration order:
   * `AppOptions.onEvent` first, then each {@link setOnEvent} call.
   */
  private _onEventHandlers: Array<(event: unknown) => boolean | void> = [];
  /**
   * Every registered `onWindowClose` handler, in registration order:
   * `AppOptions.onWindowClose` first, then each {@link setOnWindowClose}
   * call -- the `WindowClose`-only counterpart of {@link _onEventHandlers}.
   * Run by {@link _runOnWindowCloseHandlers}, for both a `WindowClose`
   * event and a built-in quit key.
   */
  private _onWindowCloseHandlers: Array<() => boolean | void> = [];
  private _onTick: (() => unknown) | undefined;
  private _tickIntervalMs: number;
  /**
   * `undefined` until `_tick` first runs `onTick` (or `setTestClockMs`
   * resets it -- see that method's own doc): the first tick is always due,
   * so there is no "elapsed since never" case to special-case past this
   * sentinel.
   */
  private _lastTickMs: number | undefined;
  /** `undefined` means "read the real wall clock" (`Date.now`); set by `setTestClockMs` for a deterministic headless test. */
  private _testClockMs: number | undefined;
  /** Whether a {@link TICK_WAKE} is currently outstanding -- see {@link _armTickWake}'s own doc for why at most one is ever scheduled. */
  private _tickWakeArmed = false;
  private _quitKeys: boolean;
  private _quitRequested = false;
  private _dispatching = false;
  private _live = false;
  private _quitWaker: NativeAppWaker;
  /** The {@link NativeAppFactory} this app was built from -- `_renderOnce`'s own `getCurrentCtx` call and `runTui`/`runNative`'s own `run` call go through this rather than a module-level import, so this file depends on no concrete implementation at all. */
  private _native: NativeAppFactory;
  private _watcher: Watcher | null = null;
  private _poller: Poller | null = null;
  private _onReload: ((app: App) => void) | undefined;
  private _preserve: ReadonlyArray<object> = [];
  private _rollback: (() => void) | null = null;
  private _migrateNextRender = false;
  /** Every `DataTable`'s last `ColumnFocused` column, by widget id -- a
   * press or Left/Right move updates this ahead of the row event that
   * follows it (see `_dispatch`'s own `DataTable` block), so
   * `RowDoubleClicked`/`RowActivated`'s `onActivate` can report the column
   * as a trailing argument the same way `ContextMenuRequested`'s own `col`
   * field already does. */
  private _dataTableColumnCursor: Map<string, number> = new Map();

  /**
   * `width`/`height` are the cell grid a headless run (a test, `step()`,
   * `screen()`) renders into, 80x24 when omitted (`new App({view})`);
   * `runTui()`/`runNative()` size to the real terminal or window instead.
   */
  constructor(options: AppOptions);
  constructor(width: number, height: number, options: AppOptions);
  constructor(widthOrOptions: number | AppOptions, height?: number, maybeOptions?: AppOptions) {
    const [width, rows, options] =
      typeof widthOrOptions === "number"
        ? [widthOrOptions, height as number, maybeOptions as AppOptions]
        : [80, 24, widthOrOptions];
    this._view = options.view;
    if (options.onEvent !== undefined) {
      this._onEventHandlers.push(options.onEvent);
    }
    if (options.onWindowClose !== undefined) {
      this._onWindowCloseHandlers.push(options.onWindowClose);
    }
    this._onTick = options.onTick;
    this._tickIntervalMs = Math.max(options.tickInterval ?? DEFAULT_TICK_INTERVAL, 0) * 1000;
    this._quitKeys = options.quitKeys ?? true;
    this._native = requireNativeAppFactory();
    // Only this file's own `NativeApp` seam is guaranteed by
    // `NativeAppFactory.createApp` -- a stub registered through
    // `setNativeAppFactory` satisfies no more than that. The cast to the
    // full napi `QuiApp` type is this seam's one unchecked point; see "The
    // native app seam" above for why `qui`'s own declared type is the
    // wider one regardless.
    this.qui = this._native.createApp(width, rows, options.shell?.config) as QuiApp;
    if (options.shell?.onShellEvent !== undefined) {
      const onShellEvent = options.shell.onShellEvent;
      this.qui.setOnShellEvent((event: unknown) => onShellEvent(event));
    }
    if (options.shell?.onBottomPanelEvent !== undefined) {
      const onBottomPanelEvent = options.shell.onBottomPanelEvent;
      this.qui.setOnBottomPanelEvent((event: unknown) => onBottomPanelEvent(event));
    }
    this.qui.setRender(() => this._render());
    this._sidebarView = options.shell?.sidebarView;
    this._bottomPanelView = options.shell?.bottomPanelView;
    if (this._sidebarView !== undefined) {
      this.qui.setSidebarRender(() => this._sidebarWire);
    }
    if (this._bottomPanelView !== undefined) {
      this.qui.setBottomPanelRender(() => this._bottomPanelWire);
    }
    this._titleBarView = options.shell?.titleBarView;
    this._statusBarView = options.shell?.statusBarView;
    if (this._titleBarView !== undefined) {
      this.qui.setTitleBarRender(() => this._titleBarWire);
    }
    if (this._statusBarView !== undefined) {
      this.qui.setStatusBarRender(() => this._statusBarWire);
    }
    if (options.shell !== undefined) {
      this.shell = this.qui.shellControl();
    }
    this.qui.setHandler((event: unknown) => this._handle(event));
    if (this._onTick !== undefined) {
      this.qui.setTickHandler(() => this._tick());
    }
    if (options.strict !== undefined) {
      this.qui.setStrict(options.strict);
    }
    if (options.onUnknownKey !== undefined) {
      const onUnknownKey = options.onUnknownKey;
      this.qui.setOnUnknownKey((info: unknown) => onUnknownKey(info as { key: string; path: string }));
    }
    this.actions = this.qui.actions();
    this._quitWaker = this.qui.waker();
    // Forces one real native paint immediately, mirroring `quadraui-py`'s
    // own `App.__init__`: its `QuiApp` constructor takes `render` directly
    // and renders eagerly, so a callback is already dispatchable -- and a
    // `MouseDown` is already hit-testable against real painted geometry --
    // before the first explicit `step()`/`screen()` call. `setRender`
    // above only registers the callback; nothing has invoked it yet.
    // `qui.screen()` (not a bare JS-side `this._render()`) is what's
    // needed here: it drives the native engine's own paint pass, which is
    // also what records where each widget actually painted for a later
    // `MouseDown`'s hit-test to find -- a JS-side-only priming call would
    // populate `_registry` but leave that geometry unknown.
    this.qui.screen();
  }

  /**
   * Adds a global `onEvent` fallback handler alongside the one given at
   * construction and any earlier `setOnEvent` registrations -- it never
   * replaces them. Handlers run in registration order (`AppOptions.onEvent`
   * first) for every event the node callbacks don't claim; the first to
   * return `true` claims the event, so later handlers and the default quit
   * keys don't see it. That lets independent regions of an app (a dialog
   * layer, a workspace, a pipeline pane) each install their own key map
   * without a hand-written dispatcher.
   *
   * Returns a function that removes exactly this registration (calling it
   * again is a no-op). Passing `undefined` removes every handler, including
   * `AppOptions.onEvent`, and returns a no-op.
   */
  setOnEvent(onEvent: ((event: unknown) => boolean | void) | undefined): () => void {
    if (onEvent === undefined) {
      this._onEventHandlers = [];
      return () => {};
    }
    // A fresh wrapper per registration, so registering the same function
    // twice yields two independently removable entries.
    const entry = (event: unknown) => onEvent(event);
    this._onEventHandlers.push(entry);
    return () => {
      this._onEventHandlers = this._onEventHandlers.filter((h) => h !== entry);
    };
  }

  /**
   * Adds a global `onWindowClose` handler alongside the one given at
   * construction and any earlier `setOnWindowClose` registrations -- it
   * never replaces them; see {@link AppOptions.onWindowClose}'s own doc for
   * the veto contract. Handlers run in registration order
   * (`AppOptions.onWindowClose` first); the first to return `true` vetoes
   * the close and stops the rest of the chain from running.
   *
   * Returns a function that removes exactly this registration (calling it
   * again is a no-op). Passing `undefined` removes every handler, including
   * `AppOptions.onWindowClose`, and returns a no-op.
   */
  setOnWindowClose(onWindowClose: (() => boolean | void) | undefined): () => void {
    if (onWindowClose === undefined) {
      this._onWindowCloseHandlers = [];
      return () => {};
    }
    // A fresh wrapper per registration, so registering the same function
    // twice yields two independently removable entries.
    const entry = () => onWindowClose();
    this._onWindowCloseHandlers.push(entry);
    return () => {
      this._onWindowCloseHandlers = this._onWindowCloseHandlers.filter((h) => h !== entry);
    };
  }

  /**
   * `tickInterval` (the constructor option) converted to milliseconds --
   * the interval `_tick` throttles `onTick` to. `quadraui/testing`'s own
   * `Harness.tick`'s sanctioned way to read it, instead of reading the
   * private `_tickIntervalMs` field directly.
   */
  get tickIntervalMs(): number {
    return this._tickIntervalMs;
  }

  /**
   * Whether this app was constructed with `onTick` set. `quadraui/testing`'s
   * own `Harness.tick`'s sanctioned way to check, instead of reading the
   * private `_onTick` field directly.
   */
  get hasOnTick(): boolean {
    return this._onTick !== undefined;
  }

  /**
   * Ends the run: the current `step()` (or the next one, when this is
   * called outside a dispatch) returns `false`, and a `runTui()`/
   * `runNative()` session restores the terminal or closes the window and
   * stops its loop. Safe from any callback, including one running inside
   * `step()`, where calling the wrapped `qui.stopLive()` would throw.
   */
  quit(): void {
    this._quitRequested = true;
    if (!this._dispatching) {
      this._quitWaker.post(QUIT_WAKE);
    }
  }

  // --- dialogs --------------------------------------------------------------

  /**
   * Opens an in-canvas confirm/alert/prompt dialog and resolves with
   * whichever button's `id` the user picked -- a click, or Enter/Escape
   * activating the button marked `is_default`/`is_cancel` respectively.
   * Queues through `actions` rather than calling `qui.showOverlay`
   * directly, so this is safe to call from inside a node callback (a
   * `Button`'s `onClick`, say) as well as from top-level script code --
   * see {@link actions}'s own doc for why.
   *
   * Opened over a `showDialog` dialog, it stacks on top: that dialog stays
   * open but inert, and takes input again once this one is answered.
   * Calling `confirm`/`alert` again while an earlier `confirm`/`alert` is
   * still open replaces that one silently: the earlier call's promise is
   * abandoned, never resolved or rejected. Only one `confirm`/`alert` call
   * should be outstanding at a time.
   */
  confirm(
    title: string,
    body: string,
    buttons: ReadonlyArray<DialogButton>,
    severity?: DialogSeverity,
  ): Promise<string> {
    return new Promise<string>((resolve) => {
      this._pushPendingDialog("message", resolve);
      const descriptor: Record<string, unknown> = { title, body, buttons };
      if (severity !== undefined) {
        descriptor.severity = severity;
      }
      this.actions.showOverlay("message_dialog", descriptor, null);
    });
  }

  /**
   * `confirm` with a single button (`"ok"` unless `options.id`
   * overrides it), both `is_default` and `is_cancel` -- Enter, Escape,
   * and a click on it all resolve the same returned promise. `options.label`
   * overrides its text (`"OK"` by default).
   */
  alert(
    title: string,
    body: string,
    options: { id?: string; label?: string; severity?: DialogSeverity } = {},
  ): Promise<string> {
    const id = options.id ?? "ok";
    return this.confirm(
      title,
      body,
      [{ id, label: options.label ?? "OK", is_default: true, is_cancel: true }],
      options.severity,
    );
  }

  /**
   * Opens `content` -- any `Node`/`ComponentLike` tree, typically a
   * `Form` -- as a modal dialog (`showOverlay("layout_dialog", ...)`
   * under the hood): the same focus trap, Tab/Shift-Tab cycling among
   * `content`'s own stops and the dialog's buttons, and Escape/
   * default-button behaviour `confirm`/`alert` already give a fixed
   * message, with `content` painted into the dialog's own body instead.
   *
   * `content` goes through the same `walk` pass as the main tree, both
   * right now (to build the wire this opens the overlay with) and on
   * every later render (see `_renderOnce`'s own dialog-content branch),
   * so a typed node's own callbacks -- a `Form` field's `onChange`, a
   * footer `Button`'s `onClick` -- are registered and dispatched exactly
   * like one in the main tree, for as long as the dialog stays open.
   * Each of those later renders also pushes its freshly-walked wire onto
   * what is actually painted (via `setLayoutDialogContent`), so `content`
   * can be a closure over mutable app/component state -- a radio choice
   * that changes a default, a validation error line, a Save button
   * disabled until a field is valid -- and the dialog repaints it like
   * any other render output, not just a static snapshot taken at this
   * call.
   *
   * `options.buttons` are the dialog chrome's own row, `confirm`'s own
   * shape (`id`/`label`/`is_default`/`is_cancel`): a click, or
   * Enter/Escape activating the default/cancel one, closes the dialog
   * and calls `options.onClose(buttonId)`. `content` supplying its own
   * footer `Button`s (e.g. a `Form`'s own Save/Cancel row) can omit
   * `buttons` and call `closeDialog()` from one of those instead.
   *
   * Opened over a `confirm`/`alert` dialog, it stacks on top and leaves
   * that one waiting beneath. Opening it while an earlier `showDialog`
   * dialog is still open replaces that one silently, abandoning its
   * `onClose`.
   *
   * `options.width` is the dialog box's full width and `options.height`
   * is the content slot's own height (the title/button chrome comes on
   * top), in the host's own units (cells on a terminal, pixels
   * elsewhere). Give both or neither: neither takes the viewport-relative
   * default (half the width, clamped to 30..64 characters, and a third of
   * the height), and one alone throws a `RangeError`.
   */
  showDialog(
    content: Renderable,
    options: {
      title: string;
      buttons?: ReadonlyArray<DialogButton>;
      onClose?: (id: string) => unknown;
      width?: number;
      height?: number;
    },
  ): void {
    const { width, height } = options;
    if ((width === undefined || width === null) !== (height === undefined || height === null)) {
      throw new RangeError("showDialog: pass width and height together, or neither");
    }
    this._dialogContent = content;
    const descriptor: Record<string, unknown> = {
      dialog: { id: DIALOG_ID, title: options.title, buttons: options.buttons ?? [] },
      content: this._buildDialogWire(content),
    };
    const onClose = options.onClose;
    this._pushPendingDialog("layout", (buttonId: string): void => {
      this._dialogContent = null;
      if (onClose !== undefined) {
        this._invokeCallback(onClose as AnyCallback, buttonId);
      }
    });
    const size = width === undefined || width === null ? null : { width, height };
    this.actions.showOverlay("layout_dialog", descriptor, size);
  }

  /**
   * Closes a dialog opened by `showDialog`, without calling `onClose` --
   * the imperative counterpart to a click on one of its own `buttons`
   * (which does call it). A no-op if no `showDialog`-opened dialog is
   * currently open. A `confirm`/`alert` stacked over it stays open and
   * still resolves.
   * Queues through `actions`, so it is safe to call from inside a node
   * callback (`content`'s own footer `Button`, say) as well as from
   * top-level script code.
   */
  closeDialog(): void {
    if (this._dialogContent === null || this._dialogContent === undefined) {
      return;
    }
    this._dialogContent = null;
    this._pendingDialogs = this._pendingDialogs.filter((d) => d.kind !== "layout");
    this.actions.dismissOverlay(DIALOG_KIND);
  }

  /** Puts `resolve` on top of {@link _pendingDialogs}, replacing its own kind. */
  private _pushPendingDialog(kind: "message" | "layout", resolve: (id: string) => void): void {
    this._pendingDialogs = this._pendingDialogs.filter((d) => d.kind !== kind);
    this._pendingDialogs.push({ kind, resolve });
  }

  /**
   * `showDialog`'s own one-shot `walk` of `content`: builds the wire
   * tree its `showOverlay` call opens the dialog with, and registers
   * `content`'s callbacks into `_registry` immediately -- not just at
   * the next `_renderOnce` -- so an event dispatched before that next
   * render (`showDialog` called from top-level script code, with no
   * render having happened yet) still finds them. Any `ComponentLike`
   * state this walk creates is thrown away rather than merged into
   * `_componentStates`: the next `_renderOnce` walks the same `content`
   * value again (see its own dialog-content branch) and creates the
   * real, persisted slot then, identically, since nothing can have
   * mutated it in between.
   */
  private _buildDialogWire(content: Renderable): unknown {
    const registry: Registry = {};
    const throwawayStates: ComponentStates = new Map();
    const wire = walk(content, DIALOG_PATH, registry, this._componentStates, throwawayStates, false);
    Object.assign(this._registry, registry);
    return wire;
  }

  /**
   * Opens `content` -- any `Node`/`ComponentLike` tree -- as a popover: a
   * `Float` anchored and sized per `options`, with `content` laid out and
   * painted into it and nothing else -- no title bar, no button row, no
   * frame beyond the `Float`'s own optional border (`showOverlay("popover",
   * ...)` under the hood).
   *
   * `content` goes through the same `walk` pass as the main tree, both
   * right now (to build the wire this opens the popover with) and on
   * every later render (see `_renderOnce`'s own popover-content branch,
   * which pushes the freshly-walked wire onto what is actually painted via
   * `setPopoverContent`), exactly like {@link showDialog}'s own `content`
   * -- so a typed node's own callbacks (a `TextField`'s `onChange`, a
   * `List`'s `onSelect`) dispatch for as long as the popover stays open,
   * and a closure over mutable app/component state (a filtered list that
   * narrows as the user types) repaints on its own, not just as a static
   * snapshot taken at this call.
   *
   * Escape -- when nothing in `content` claims it first -- and a click
   * outside the popover's own bounds both close it and call
   * `options.onClose`; see {@link PopoverOptions.onClose}'s own doc.
   * Opening a second popover while one is already open replaces it
   * silently, abandoning its `onClose`, the same single-slot behaviour
   * {@link showDialog} documents for a second `showDialog` call.
   */
  showPopover(content: Renderable, options: PopoverOptions): void {
    this._popoverContent = content;
    const descriptor: Record<string, unknown> = {
      float: {
        id: POPOVER_ID,
        anchor: options.anchor,
        border: options.border,
        bg: options.bg,
        transparent: options.transparent,
      },
      content: this._buildPopoverWire(content),
    };
    this._popoverOnClose = options.onClose;
    this.actions.showOverlay("popover", descriptor, { width: options.width, height: options.height });
  }

  /**
   * Closes a popover opened by `showPopover`, without calling `onClose` --
   * the imperative counterpart to Escape/an outside click (which do call
   * it). A no-op if no `showPopover`-opened popover is currently open.
   * Queues through `actions`, so it is safe to call from inside a node
   * callback (`content`'s own close button, say) as well as from
   * top-level script code.
   */
  closePopover(): void {
    if (this._popoverContent === null || this._popoverContent === undefined) {
      return;
    }
    this._popoverContent = null;
    this._popoverOnClose = undefined;
    this.actions.dismissOverlay(POPOVER_KIND);
  }

  /**
   * `showPopover`'s own one-shot `walk` of `content` -- the popover
   * counterpart of {@link _buildDialogWire}, same reasoning: registers
   * `content`'s callbacks into `_registry` immediately so an event
   * dispatched before the next render still finds them, and throws away
   * the `ComponentLike` state this walk creates since the next
   * `_renderOnce` walks the same `content` value again and creates the
   * real, persisted slot then.
   */
  private _buildPopoverWire(content: Renderable): unknown {
    const registry: Registry = {};
    const throwawayStates: ComponentStates = new Map();
    const wire = walk(content, POPOVER_PATH, registry, this._componentStates, throwawayStates, false);
    Object.assign(this._registry, registry);
    return wire;
  }

  // --- hot reload -----------------------------------------------------------

  /**
   * Watches `modules` (resolved file paths, re-required in the order
   * given -- list a dependency before the module importing from it) and
   * re-requires them when their files change, keeping component,
   * app-object and widget state; see `./hotReload.ts` for exactly what
   * survives, and for why the view must call *through* a `preserve`d
   * object or the module exports rather than capture a function.
   *
   * Normally written `app.enableHotReload([require.resolve("./view.ts")],
   * {preserve: [notes]})` so the caller's own module resolution applies.
   * With `interval` an unref'd timer stats the files and wakes the event
   * loop on a change, so a live `runTui()`/`runNative()` session picks an
   * edit up without any input; with `interval: null` nothing is checked
   * until `reloadIfChanged()` is called. Calling this again replaces the
   * watch list.
   */
  enableHotReload(modules: ReadonlyArray<string>, options: HotReloadOptions = {}): void {
    this.disableHotReload();
    const paths = hr.resolveModules(modules);
    this._watcher = new hr.ModuleWatcher(paths);
    this._onReload = options.onReload;
    this._preserve = options.preserve ?? [];
    const interval = options.interval === undefined ? 500 : options.interval;
    if (interval !== null) {
      const waker = this.qui.waker();
      this._poller = new hr.PollTimer(this._watcher, interval, () => waker.post(hr.HOT_RELOAD_WAKE));
    }
  }

  /** Stops watching (and stops the watcher timer, if any). */
  disableHotReload(): void {
    this._poller?.stop();
    this._poller = null;
    this._watcher = null;
  }

  /**
   * Reloads the watched modules if any file changed since the last check;
   * `true` when the re-require succeeded, with the same "not yet
   * rendered" caveat {@link App.reload} documents. Needs
   * `enableHotReload()` first.
   */
  reloadIfChanged(): boolean {
    if (this._watcher === null) {
      throw new Error("enableHotReload() has not been called");
    }
    if (this._watcher.changed().length === 0) {
      return false;
    }
    return this.reload();
  }

  /**
   * Re-requires every watched module now, whether or not it changed, and
   * re-points every `preserve`d object's prototype at the reloaded class
   * of the same name. On failure the previous code stays in place, the
   * exception is stored on `reloadError`, and this returns `false`.
   *
   * `true` means the re-require and the prototype swaps succeeded -- *not*
   * that the new code has rendered, since rendering is driven separately
   * (the next `step()`). A view that throws on that first render is rolled
   * back there instead: `reloadError` becomes that exception and
   * `reloadCount` goes back down, after this call has already returned
   * `true`. Read `reloadError` after the next render, not this return
   * value, to know a reload stuck.
   */
  reload(): boolean {
    if (this._watcher === null) {
      throw new Error("enableHotReload() has not been called");
    }
    const paths = this._watcher.paths;
    this._watcher.snapshot();
    let saved;
    try {
      saved = hr.reloadModules(paths);
    } catch (error) {
      // A broken edit must not take the app down.
      this.reloadError = error;
      return false;
    }
    const rebound: ReboundPrototypes = [];
    const rollback = () => {
      hr.restorePrototypes(rebound);
      hr.restoreModules(saved);
      this._migrateNextRender = false;
    };
    try {
      hr.repointPrototypes(this._preserve, paths, rebound);
      this._onReload?.(this);
    } catch (error) {
      rollback();
      this.reloadError = error;
      return false;
    }
    this._rollback = rollback;
    this._migrateNextRender = true;
    this.reloadError = null;
    this.reloadCount += 1;
    return true;
  }

  // --- async callbacks / drain -----------------------------------------------

  /**
   * Calls a node-registered `on*` callback with `args`. An `async`
   * callback's body already runs to its first `await` inline -- calling
   * it is all JS needs to start it running, unlike a Python coroutine,
   * which needs scheduling on a loop before anything in its body runs at
   * all. What this adds past that plain call: the returned promise is
   * tracked in `_pendingCallbacks` until it settles (so {@link drain} can
   * tell whether a render triggered by one of these is still
   * outstanding), and once it does, `_quitWaker.post(ASYNC_CALLBACK_WAKE)`
   * wakes a live `runTui()`/`runNative()` session so it re-steps and
   * renders whatever mutation the callback made after its own `await`
   * without waiting on that session's own fallback poll. A rejection is
   * reported to `console.error` rather than left an unhandled rejection or
   * propagated into dispatch, which by the time it rejects has long since
   * returned -- the same "no caller left on the stack to catch it" reason
   * `quadraui-py`'s own `schedule_coroutine` gives.
   *
   * A plain (non-`async`) callback's return value is not a promise, so
   * this does nothing past calling it -- no behavioural difference from
   * calling it directly.
   */
  private _invokeCallback(callback: AnyCallback, ...args: unknown[]): void {
    const result = callback(...args);
    if (!isPromiseLike(result)) {
      return;
    }
    const settled: Promise<unknown> = Promise.resolve(result)
      .catch((error: unknown) => {
        console.error("exception in a quadraui.app async on* callback", error);
      })
      .finally(() => {
        this._pendingCallbacks.delete(settled);
        this._quitWaker.post(ASYNC_CALLBACK_WAKE);
      });
    this._pendingCallbacks.add(settled);
  }

  /**
   * Steps this headless app until every promise `_invokeCallback`
   * scheduled has settled and the render its mutation produced has
   * already happened, or `timeoutMs` elapses first -- the deterministic
   * "wait for background work, then check the screen" a headless test
   * needs instead of a hand-rolled retry loop around `step()`.
   *
   * Steps once immediately (so an event already pushed, e.g. by
   * `pushEvent`, dispatches and gets a chance to schedule a promise
   * before this looks at `_pendingCallbacks` at all), then alternates
   * waiting for at least one outstanding promise to settle with another
   * `step()` -- which renders whatever that promise's own mutation left
   * behind -- until none remain. A promise one of those steps goes on to
   * schedule (a callback's own continuation scheduling another, or a
   * fresh event dispatched by that render) is picked up by the next loop
   * iteration, same as the first.
   *
   * Returns `true` once every promise has settled and rendered; `false`
   * if `timeoutMs` elapses first with some still outstanding -- this
   * never rejects on a timeout, so a caller checks the return value
   * rather than catching an exception.
   */
  async drain(timeoutMs = 5000): Promise<boolean> {
    const deadline = Date.now() + timeoutMs;
    this.step();
    while (this._pendingCallbacks.size > 0) {
      const remaining = deadline - Date.now();
      if (remaining <= 0) {
        return false;
      }
      const settledInTime = await raceAgainstTimeout(Array.from(this._pendingCallbacks), remaining);
      if (!settledInTime) {
        return false;
      }
      this.step();
    }
    return true;
  }

  // --- render / dispatch ---------------------------------------------------

  /** Re-runs `view()` through `walk`, rebuilding `_registry`/`_componentStates`, and returns the wire tree. Exposed (not actually private) for the same reason `_registry` is. */
  _render(): unknown {
    if (this._rollback === null) {
      return this._renderOnce();
    }
    // The first render with freshly reloaded code: if it throws, put the
    // last good code back and render that instead, so a broken edit never
    // takes the running app down.
    const rollback = this._rollback;
    this._rollback = null;
    try {
      return this._renderOnce();
    } catch (error) {
      rollback();
      this.reloadError = error;
      this.reloadCount -= 1;
      return this._renderOnce();
    }
  }

  private _renderOnce(): unknown {
    const registry: Registry = {};
    const newStates: ComponentStates = new Map();
    const migrate = this._migrateNextRender;
    this._migrateNextRender = false;
    // Every `autoFocus: true` node's resolved id this render pass walks
    // over, across `view()` and every shell region/dialog sharing this
    // same registry -- see `_autoFocusApplied`'s own doc for why only the
    // ones not already in that set, below, actually claim focus.
    const autoFocusIds: string[] = [];
    let wire;
    try {
      // `getCurrentCtx()` only answers non-`null` while this `setRender`
      // callback's own native call is on the stack -- which it is here,
      // since `_renderOnce` is reached synchronously from
      // `qui.setRender(() => this._render())`, so the cast below is safe
      // -- see `RenderCtx`'s own doc (`../index.ts`) for the staleness
      // contract past that point.
      const ctx = this._native.getCurrentCtx() as RenderCtx;
      _setCurrentMenuViews(this._menuViews);
      try {
        wire = walk(this._view(ctx), [], registry, this._componentStates, newStates, migrate, autoFocusIds);
        // The shell's own regions share this render's registry, so a
        // callback in any of them resolves by its widget id.
        if (this._sidebarView !== undefined) {
          this._sidebarWire = stampVersion(
            walk(this._sidebarView(ctx), ["sidebar"], registry, this._componentStates, newStates, migrate, autoFocusIds),
          );
        }
        if (this._bottomPanelView !== undefined) {
          this._bottomPanelWire = stampVersion(
            walk(this._bottomPanelView(ctx), ["bottom"], registry, this._componentStates, newStates, migrate, autoFocusIds),
          );
        }
        if (this._titleBarView !== undefined) {
          this._titleBarWire = stampVersion(
            walk(this._titleBarView(ctx), ["title"], registry, this._componentStates, newStates, migrate, autoFocusIds),
          );
        }
        if (this._statusBarView !== undefined) {
          this._statusBarWire = stampVersion(
            walk(this._statusBarView(ctx), ["status"], registry, this._componentStates, newStates, migrate, autoFocusIds),
          );
        }
        // A `showDialog`-opened dialog's own content: re-walked every
        // render (not just once, at `showDialog`'s own call) so its
        // callbacks stay in `registry` -- which fully replaces
        // `_registry` below -- for as long as the dialog stays open. The
        // freshly-walked wire is also pushed onto the engine's own
        // painted copy of the dialog, via `setLayoutDialogContent`
        // (applied immediately, before this frame paints, not deferred to
        // the next dispatch like every other action `actions` queues --
        // see its own doc), so a `Form` field's live value, a validation
        // error line, or a Save button this render call just disabled
        // actually shows up.
        if (this._dialogContent !== null && this._dialogContent !== undefined) {
          const dialogWire = walk(
            this._dialogContent,
            DIALOG_PATH,
            registry,
            this._componentStates,
            newStates,
            migrate,
            autoFocusIds,
          );
          this.actions.setLayoutDialogContent(dialogWire);
        }
        // A `showPopover`-opened popover's own content: the same re-walk
        // and live-repaint contract as the `showDialog` branch just
        // above, via `setPopoverContent` instead of
        // `setLayoutDialogContent`.
        if (this._popoverContent !== null && this._popoverContent !== undefined) {
          const popoverWire = walk(
            this._popoverContent,
            POPOVER_PATH,
            registry,
            this._componentStates,
            newStates,
            migrate,
            autoFocusIds,
          );
          this.actions.setPopoverContent(popoverWire);
        }
      } finally {
        _setCurrentMenuViews(null);
      }
    } catch (error) {
      this._migrateNextRender = migrate;
      throw error;
    }
    this._registry = registry;
    this._componentStates = newStates;
    for (const id of autoFocusIds) {
      if (!this._autoFocusApplied.has(id)) {
        this._autoFocusApplied.add(id);
        this.actions.setFocus(id);
      }
    }
    return stampVersion(wire);
  }

  /**
   * Dispatches one event to a node callback, falling back to `onEvent`, and
   * answers the wrapped `QuiApp`'s handler contract: `false` ends the run
   * (after {@link quit} or a default quit key), `undefined` keeps it going,
   * and (the one case this contract treats specially --
   * `window_close_reaction` on the Rust side) `true` vetoes a `WindowClose`
   * that an `onWindowClose` handler claimed. Exposed for driving a
   * focus-scoped event straight through in a test, same as `_render`.
   */
  _handle(event: unknown): true | false | undefined {
    this._dispatching = true;
    let windowCloseVetoed: boolean;
    try {
      windowCloseVetoed = this._handleEvent(event);
    } finally {
      this._dispatching = false;
    }
    if (windowCloseVetoed) {
      return true;
    }
    return this._quitRequested ? false : undefined;
  }

  private _now(): number {
    // The clock `_tick`'s own `tickInterval` throttle reads: the real wall
    // clock (`Date.now`), or `_testClockMs` once `setTestClockMs` has
    // pinned one -- kept separate from `quadraui_binding_core::BindingHost`'s
    // own hover-tooltip clock (there is no JS-side access to that one
    // anyway), since this throttle has nothing to do with that one and a
    // test driving both independently must be able to set them to
    // different values.
    return this._testClockMs ?? Date.now();
  }

  /**
   * Pins the clock `_tick`'s own `tickInterval` throttle reads to `ms`, for
   * a deterministic headless test -- `quadraui.testing.Harness.tick` is the
   * usual caller, not this directly. `undefined` reverts to the real wall
   * clock (as if this had never been called).
   *
   * Resets `_lastTickMs` (the throttle's own "last ran at" anchor) the
   * first time this call actually switches which clock domain is active --
   * real wall-clock milliseconds and a test's own small, app-chosen values
   * are not comparable, so whatever the throttle last recorded in one
   * domain means nothing in the other; without this reset, a test's first
   * `setTestClockMs` call after any real tick had already run could read
   * as a large *negative* elapsed time and leave `onTick` permanently "not
   * due". A later call that stays in the same domain (test-to-test, as
   * every `Harness.tick` call after the first one does) does not reset it,
   * so the throttle still enforces `tickInterval` between two test-clock
   * values exactly like it does between two real ones.
   */
  setTestClockMs(ms: number | undefined): void {
    const wasTestClock = this._testClockMs !== undefined;
    this._testClockMs = ms;
    if (wasTestClock !== (ms !== undefined)) {
      this._lastTickMs = undefined;
    }
  }

  /**
   * `QuiApp`'s tick handler: runs `onTick` (through `_invokeCallback` like
   * any other node callback here, so a `Promise`-returning `onTick` is
   * scheduled the same way) at most once every `tickInterval`, then
   * answers the same `false`-ends-the-run/`undefined`-keeps-going contract
   * `_handle` does -- `onTick`'s own return value is ignored; call `quit()`
   * from inside it instead.
   *
   * `AppLogic::tick` fires far more often than `tickInterval` on its own
   * (every native-event batch, and at most once every backend's idle-poll
   * ceiling while idle -- see `quadraui::AppLogic::tick`'s own doc), so
   * this throttles those extra wakes rather than running `onTick` on each
   * one; the ones it skips still repaint, since a render callback is
   * always registered on `this.qui` and every `AppLogic::tick` return is
   * promoted to a redraw once one is. Past that throttle, {@link _armTickWake}
   * schedules a {@link TICK_WAKE} for the next due boundary, so a live
   * session is actually woken again at `tickInterval`'s own cadence instead
   * of only whenever the next native-event batch or idle-poll fallback
   * happens to call this again -- see that method's own doc.
   */
  private _tick(): false | undefined {
    if (this._onTick !== undefined) {
      const now = this._now();
      const due = this._lastTickMs === undefined || now - this._lastTickMs >= this._tickIntervalMs;
      let remainingMs: number;
      if (due) {
        this._lastTickMs = now;
        this._tickWakeArmed = false;
        this._dispatching = true;
        try {
          this._invokeCallback(this._onTick);
        } finally {
          this._dispatching = false;
        }
        remainingMs = this._tickIntervalMs;
      } else {
        remainingMs = this._tickIntervalMs - (now - (this._lastTickMs as number));
      }
      // Not armed once `quit()` already ended the run from inside `onTick`
      // -- nothing is left to wake for another tick.
      if (!this._quitRequested) {
        this._armTickWake(remainingMs);
      }
    }
    return this._quitRequested ? false : undefined;
  }

  /**
   * Schedules one {@link TICK_WAKE} via `_quitWaker.postAfter`, `remainingMs`
   * from now, unless one is already outstanding ({@link _tickWakeArmed}) or
   * `_testClockMs` is pinned -- `Harness.tick` already drives `_tick`
   * deterministically, by advancing that clock and stepping by hand, with
   * no real wait to schedule.
   *
   * At most one `TICK_WAKE` is ever outstanding: `_tick` clears
   * `_tickWakeArmed` only when a due run actually happens, so a burst of
   * early calls (a fast mouse move also calls `tick` -- see `_tick`'s own
   * doc) between one due run and the next don't each schedule their own
   * redundant timer racing to deliver the same wake.
   */
  private _armTickWake(remainingMs: number): void {
    if (this._testClockMs !== undefined || this._tickWakeArmed || this._tickIntervalMs <= 0) {
      return;
    }
    this._tickWakeArmed = true;
    this._quitWaker.postAfter(Math.max(Math.trunc(remainingMs), 1), TICK_WAKE);
  }

  /**
   * Runs the `onWindowClose` chain (`AppOptions.onWindowClose` first, then
   * each `setOnWindowClose` registration, in registration order) and
   * reports whether any of them vetoed the close by returning `true`. A
   * snapshot, so a handler that registers or unsubscribes another one
   * mid-call changes the chain from the next call on, not this one.
   */
  private _runOnWindowCloseHandlers(): boolean {
    for (const handler of this._onWindowCloseHandlers.slice()) {
      if (handler() === true) {
        return true;
      }
    }
    return false;
  }

  /**
   * Returns `true` only for the one case `_handle` must answer specially:
   * a registered `onWindowClose` handler vetoed a `WindowClose` event. Every
   * other path -- including a `WindowClose` with no handler, or one whose
   * handlers all decline -- returns `false` and leaves `_quitRequested` to
   * carry the rest of `_handle`'s own contract.
   */
  private _handleEvent(event: unknown): boolean {
    if (event === "WindowClose") {
      // Tried first, ahead of `_dispatch`/`onEvent`: a handler here is the
      // only thing that can keep the window open, so nothing else gets a
      // chance to also claim this event. See `AppOptions.onWindowClose`'s
      // own doc for why "anything but true" must fall through to the same
      // path a plain, unclaimed `WindowClose` already took.
      if (this._runOnWindowCloseHandlers()) {
        return true;
      }
    }
    if (typeof event === "object" && event !== null && (event as Record<string, unknown>).User === QUIT_WAKE) {
      this._quitRequested = true;
      return false;
    }
    if (
      typeof event === "object" &&
      event !== null &&
      (event as Record<string, unknown>).User === hr.HOT_RELOAD_WAKE &&
      this._watcher !== null
    ) {
      this.reloadIfChanged();
      return false;
    }
    if (
      typeof event === "object" &&
      event !== null &&
      ((event as Record<string, unknown>).User === ASYNC_CALLBACK_WAKE ||
        (event as Record<string, unknown>).User === PROGRESS_WAKE ||
        (event as Record<string, unknown>).User === TICK_WAKE)
    ) {
      // Carries no payload of its own -- `_handle`'s own caller (`step`)
      // already re-rendered by the time this runs, same as every other
      // event (and, for `TICK_WAKE`, calls `_tick` again right after this,
      // the same "after every native-event batch" cadence that runs it
      // anyway); nothing further to do with it here.
      return false;
    }
    if (typeof event === "object" && event !== null && "FocusChanged" in (event as object)) {
      this._focusedId = (event as Record<string, unknown>).FocusChanged as string | null;
    }
    if (this._dispatch(event)) {
      return false;
    }
    let claimed: boolean | void = undefined;
    // A snapshot, so a handler that registers or unsubscribes another one
    // mid-event changes the chain from the next event on, not this one.
    for (const handler of this._onEventHandlers.slice()) {
      claimed = handler(event);
      if (claimed === true) {
        break;
      }
    }
    if (claimed !== true && this._quitKeys && isQuitKey(event)) {
      // A quit key goes through the same veto as a `WindowClose` -- it
      // quits only once every `onWindowClose` handler declines, so an app
      // confirming unsaved work there also covers `q`/Escape/Ctrl-C, not
      // just the window's own close control. `quit()` itself stays
      // unconditional; this only gates the built-in quit keys.
      if (!this._runOnWindowCloseHandlers()) {
        this._quitRequested = true;
      }
    }
    return false;
  }

  /**
   * The `{"Form": [id, {"ButtonClicked": ...}]}` half of `_dispatch`: the
   * semantic activation a button *embedded in a `form` leaf* emits, for both
   * a pointer click on its body and an Enter/Space while the form holds
   * keyboard focus. A standalone `button` leaf takes the generic
   * `ButtonActivated` route in `_dispatch` instead.
   *
   * Only an activation with no `hit` dict of its own runs `on_click`: one
   * that carries a hit is the semantic twin of a raw press the caller also
   * sees, so keying the callback off the press alone keeps one `on_click`
   * per press where claiming every activation would fire twice for a fast
   * double-click (whose second press arrives as `DoubleClick`, carrying its
   * own activation). Either way the semantic event is claimed rather than
   * left to fall through to `onEvent`, so a button's own activation never
   * reaches the global escape hatch.
   *
   * An id this layer registered no `on_click` for is not one of its `Button`
   * nodes, so its event falls through untouched.
   */
  private _dispatchButtonClicked(obj: Record<string, unknown>): boolean {
    const inner = obj.Form;
    if (!Array.isArray(inner) || inner.length !== 2) {
      return false;
    }
    const [widgetId, activation] = inner as [string, unknown];
    if (typeof activation !== "object" || activation === null || !("ButtonClicked" in activation)) {
      return false;
    }
    const callback = this._registry[widgetId]?.on_click;
    if (callback === undefined) {
      return false;
    }
    if (!("hit" in obj)) {
      this._invokeCallback(callback);
    }
    return true;
  }

  /**
   * The non-`ButtonClicked` half of a `{"Form": [id, activation]}` event:
   * a field (or standalone-leaf) value change, routed to whichever
   * `onChange`/`onSubmit` that field's own id was registered under -- see
   * {@link FORM_FIELD_EVENT_MAP}'s own doc for why the lookup key is the
   * *payload's* `id`, not this event's outer one. Tried only after
   * `_dispatchButtonClicked` has already ruled out `ButtonClicked`.
   */
  private _dispatchFormField(obj: Record<string, unknown>): boolean {
    const inner = obj.Form;
    if (!Array.isArray(inner) || inner.length !== 2) {
      return false;
    }
    const [, activation] = inner as [string, unknown];
    if (typeof activation !== "object" || activation === null) {
      return false;
    }
    const activationObj = activation as Record<string, unknown>;
    for (const [variantName, [callbackName, extractArgs]] of Object.entries(FORM_FIELD_EVENT_MAP)) {
      const payload = activationObj[variantName] as Record<string, unknown> | undefined;
      if (payload === undefined) {
        continue;
      }
      const fieldId = payload.id as string | undefined;
      const callback = fieldId !== undefined ? this._registry[fieldId]?.[callbackName] : undefined;
      if (callback === undefined) {
        return false;
      }
      this._invokeCallback(callback, ...extractArgs(payload));
      return true;
    }
    return false;
  }

  /**
   * Answers the topmost `confirm`/`alert`/`showDialog` dialog with the
   * clicked button's id. `false` (so the event falls through to `onEvent`
   * like any other unclaimed one) when none is waiting -- see
   * {@link _pendingDialogs}.
   */
  private _dispatchMessageDialogResolved(obj: Record<string, unknown>): boolean {
    const pending = this._pendingDialogs.pop();
    if (pending === undefined) {
      return false;
    }
    pending.resolve(obj.MessageDialogResolved as string);
    return true;
  }

  /**
   * Fires `showPopover`'s own `onClose` when `PopoverDismissed` names its
   * popover closing on its own (Escape/an outside click -- see that
   * event's own doc). `false` (so the event falls through to `onEvent`
   * like any other unclaimed one) when no `showPopover`-opened popover is
   * currently open -- it was already closed (by `closePopover`, or by a
   * previous `PopoverDismissed`), or the open one came from a raw
   * `actions.showOverlay("popover", ...)` call this layer never tracked.
   */
  private _dispatchPopoverDismissed(): boolean {
    if (this._popoverContent === null || this._popoverContent === undefined) {
      return false;
    }
    const onClose = this._popoverOnClose;
    this._popoverContent = null;
    this._popoverOnClose = undefined;
    if (onClose !== undefined) {
      this._invokeCallback(onClose);
    }
    return true;
  }

  /**
   * `DragGestureWireEvent`'s own wire shape -- flat and tagged by its own
   * `kind` (`"drag_started"` / `"drag_over"` / `"dropped"` /
   * `"drag_cancelled"`), unlike every {@link CONTAINER_EVENT_MAP} entry's
   * `{"<Container>": [id, {<variant>: ...}]}` shape, since this event's
   * `id` names whichever leaf the gesture currently concerns -- the
   * `draggable=true` source on `"drag_started"`, the `drop_target`
   * leaf the pointer is currently over on `"drag_over"`, or `source_id`/
   * `target_id` on `"dropped"` once the gesture names both ends at once.
   * `onDragStart(indices)` is looked up on `id` (the drag's source);
   * `onDragOver(targetIdx, modifiers)` on `id` again (this time the
   * hovered target -- `"drag_over"` carries no source id of its own, only
   * `GestureDrag`'s internal state remembers which leaf is being
   * dragged); `onDrop(sourceId, indices, targetIdx, modifiers)` on
   * `target_id` -- see {@link DragGestureWireEvent}'s own doc for what
   * each field means.
   * `"drag_cancelled"` has no typed callback yet, so it falls through
   * unclaimed to `onEvent` like any other event with none.
   */
  private _dispatchDragGesture(obj: Record<string, unknown>): boolean {
    const kind = obj.kind;
    if (kind === "drag_started") {
      const callback = this._registry[obj.id as string]?.on_drag_start;
      if (callback === undefined) {
        return false;
      }
      this._invokeCallback(callback, obj.indices);
      return true;
    }
    if (kind === "drag_over") {
      const callback = this._registry[obj.id as string]?.on_drag_over;
      if (callback === undefined) {
        return false;
      }
      this._invokeCallback(callback, obj.target_idx ?? null, obj.modifiers);
      return true;
    }
    if (kind === "dropped") {
      const callback = this._registry[obj.target_id as string]?.on_drop;
      if (callback === undefined) {
        return false;
      }
      this._invokeCallback(callback, obj.source_id, obj.indices, obj.target_idx ?? null, obj.modifiers);
      return true;
    }
    return false;
  }

  /**
   * Tries every node-callback dispatch path in turn; `true` means the event
   * was claimed -- a callback ran, or (see `_dispatchButtonClicked`) it is
   * the semantic twin of one that does -- so `_handle` must not also call
   * `onEvent`.
   */
  private _dispatch(event: unknown): boolean {
    if (typeof event !== "object" || event === null) {
      return false;
    }
    const obj = event as Record<string, unknown>;

    if ("KeyPressed" in obj) {
      const payload = obj.KeyPressed as { key: unknown };
      const name = rawKeyName(payload.key);
      if (this._focusedId !== null) {
        const focusedCallbacks = this._registry[this._focusedId];
        if (isActivateKey(name)) {
          const callback = focusedCallbacks?.on_click;
          if (callback !== undefined) {
            this._invokeCallback(callback);
            return true;
          }
        } else if (name === "Escape") {
          // `TextField` has no Escape behaviour of its own (an unclaimed
          // key bubbles here as a bare `KeyPressed`), so a registered
          // `onCancel` is claimed here, ahead of the default quit keys --
          // see `TextField`'s own doc.
          const callback = focusedCallbacks?.on_cancel;
          if (callback !== undefined) {
            this._invokeCallback(callback);
            return true;
          }
        }
      }
      return false;
    }

    // The semantic activation a standalone `button` leaf's own press
    // resolves to -- it replaces the raw `MouseDown`/`KeyPressed` outright,
    // so this is the only signal `onClick` has for a real pointer click.
    if ("ButtonActivated" in obj) {
      const payload = obj.ButtonActivated as { widget: string };
      const callback = this._registry[payload.widget]?.on_click;
      if (callback !== undefined) {
        this._invokeCallback(callback);
        return true;
      }
      return false;
    }

    // A `CommandCenter`'s back arrow, forward arrow or search box was
    // pressed -- flat, like `ButtonActivated` above, since
    // `UiEvent::CommandCenterActivated` carries no sub-event enum of its
    // own for `CONTAINER_EVENT_MAP` to key by.
    if ("CommandCenterActivated" in obj) {
      const payload = obj.CommandCenterActivated as { widget: string; target: string };
      const callbackName = COMMAND_CENTER_TARGET_CALLBACK[payload.target];
      const callback = callbackName !== undefined ? this._registry[payload.widget]?.[callbackName] : undefined;
      if (callback !== undefined) {
        this._invokeCallback(callback);
        return true;
      }
      return false;
    }

    if ("Form" in obj) {
      if (this._dispatchButtonClicked(obj)) {
        return true;
      }
      return this._dispatchFormField(obj);
    }

    if ("MessageDialogResolved" in obj) {
      return this._dispatchMessageDialogResolved(obj);
    }

    if ("PopoverDismissed" in obj) {
      return this._dispatchPopoverDismissed();
    }

    // `MenuBar`'s own echo of `AppMenuEvent::Changed` -- which menu is
    // open and where the highlight sits -- scoped to a bar id this
    // render actually saw a `MenuBar(...)` node for (seeded into
    // `_menuViews` by that node's own `build`, see `./nodes.ts`'s doc):
    // claimed here so `view()` never has to pattern-match `AppMenu`
    // itself. A `menu_bar` id built from a raw wire object instead (no
    // `MenuBar` node, so never seeded) falls through unclaimed, to
    // whatever `onEvent` logic that app already wrote for it.
    if ("AppMenu" in obj) {
      const inner = obj.AppMenu;
      if (!Array.isArray(inner) || inner.length !== 2) {
        return false;
      }
      const [barId, activation] = inner as [string, unknown];
      if (!(barId in this._menuViews) || typeof activation !== "object" || activation === null) {
        return false;
      }
      const changed = (activation as Record<string, unknown>).Changed as Record<string, unknown> | undefined;
      if (changed === undefined) {
        return false;
      }
      this._menuViews[barId] = changed;
      return true;
    }

    // A menu item was activated -- a native install's own menu or a
    // `menu_bar` leaf's in-window dropdown report the same event (see
    // `MenuBar`'s own doc), so one lookup covers both.
    if ("MenuActivated" in obj) {
      const widget = obj.MenuActivated as string;
      const callback = this._registry[widget]?.on_activate;
      if (callback !== undefined) {
        this._invokeCallback(callback, widget);
        return true;
      }
      return false;
    }

    // `DragGestureWireEvent` is the only event reaching this method tagged
    // by a flat top-level `kind` rather than wrapped under its own
    // container key -- a new event shape that also uses `kind` as a
    // top-level key would collide with this check.
    if (
      "kind" in obj &&
      (obj.kind === "drag_started" || obj.kind === "drag_over" || obj.kind === "dropped")
    ) {
      return this._dispatchDragGesture(obj);
    }

    // A `DataTable` press, double-click or keyboard column move that needs
    // more than its own flat payload: `ColumnFocused` (a press or
    // Left/Right landing on a different column than the table's own
    // `cursor_col`, see `DataTable::focus_column` on the Rust side) latches
    // this table's last-known column, so `RowDoubleClicked`/`RowActivated`
    // -- whose own payload carries no `col` -- can report it to
    // `onActivate` as a trailing argument, the same way
    // `ContextMenuRequested`'s own `col` field already does. Every other
    // `DataTable` variant, including `ColumnFocused` itself, falls through
    // unhandled to `CONTAINER_EVENT_MAP` below.
    if ("DataTable" in obj) {
      const [widgetId, activation] = (obj as { DataTable: [string, unknown] }).DataTable;
      if (typeof activation === "object" && activation !== null) {
        if ("ColumnFocused" in activation) {
          const { col } = (activation as { ColumnFocused: { col: number } }).ColumnFocused;
          this._dataTableColumnCursor.set(widgetId, col);
        } else if ("RowDoubleClicked" in activation || "RowActivated" in activation) {
          const key = "RowDoubleClicked" in activation ? "RowDoubleClicked" : "RowActivated";
          const { idx } = (activation as Record<string, { idx: number }>)[key];
          const callback = this._registry[widgetId]?.on_activate;
          if (callback !== undefined) {
            this._invokeCallback(callback, idx, this._dataTableColumnCursor.get(widgetId));
            return true;
          }
          return false;
        }
      }
    }

    // A windowed widget asking for another slice of its rows: a top-level
    // event keyed by the payload's own widget id.
    if ("RowsRequested" in obj) {
      const payload = obj.RowsRequested as { id: string; start: number; count: number };
      const callback = this._registry[payload.id]?.on_rows_requested;
      if (callback !== undefined) {
        this._invokeCallback(callback, payload.start, payload.count);
        return true;
      }
      return false;
    }

    // A widget whose own event enum has no dedicated scroll variant
    // (`List`, `IconGrid`, a `Scroll`) reports a wheel notch, scrollbar
    // drag/track click, or a selection move into view through this flat,
    // generic `UiEvent::ScrollOffsetChanged` instead -- keyed by the
    // payload's own `widget` id, like `RowsRequested` above. `Table`'s and
    // `Tree`'s own `ScrollChanged` claim the same gesture first, through
    // `CONTAINER_EVENT_MAP`, so this is only ever reached for a widget with
    // no typed scroll event of its own.
    if ("ScrollOffsetChanged" in obj) {
      const payload = obj.ScrollOffsetChanged as { widget: string; new_offset: number };
      const callback = this._registry[payload.widget]?.on_scroll;
      if (callback !== undefined) {
        this._invokeCallback(callback, payload.new_offset);
        return true;
      }
      return false;
    }

    // A `Split`/`SplitTree` divider drag, keyed by the split's own id. The
    // framework has already applied the new ratio; `on_resize` only
    // reports it. `Split`'s own option adapter drops `split_index` (it has
    // one divider), so this always passes both.
    if ("SplitDividerDragged" in obj) {
      const payload = obj.SplitDividerDragged as { tree: string; split_index: number; new_ratio: number };
      const callback = this._registry[payload.tree]?.on_resize;
      if (callback !== undefined) {
        this._invokeCallback(callback, payload.split_index, payload.new_ratio);
        return true;
      }
      return false;
    }

    // A `MultiSectionView` section body's own event, wrapped under
    // `MultiSectionViewEvent::Body(section, Box<UiEvent>)`: recurse into
    // `_dispatch` with that inner `UiEvent` first, so a body built by
    // `TableBody`/... (registered under its own id through
    // `MultiSectionView`'s `extraCallbacks`) dispatches exactly like a
    // standalone node of that same kind would. Falls back to the view's
    // own `onBodyEvent(section, event)` for a body with no callback of
    // its own registered for this event -- a raw `SectionBody` object,
    // or a shape this layer hasn't special-cased. Doesn't `return` for
    // any other `MultiSectionViewEvent` variant, so those still reach
    // `CONTAINER_EVENT_MAP`'s own entry below.
    if ("MultiSectionView" in obj) {
      const [widgetId, activation] = obj.MultiSectionView as [string, unknown];
      if (typeof activation === "object" && activation !== null && "Body" in activation) {
        const [sectionIdx, inner] = (activation as { Body: [number, unknown] }).Body;
        if (this._dispatch(inner)) {
          return true;
        }
        const callback = this._registry[widgetId]?.on_body_event;
        if (callback !== undefined) {
          this._invokeCallback(callback, sectionIdx, inner);
          return true;
        }
        return false;
      }
    }

    for (const [container, variants] of Object.entries(CONTAINER_EVENT_MAP)) {
      if (!(container in obj)) {
        continue;
      }
      const [widgetId, activation] = obj[container] as [string, unknown];
      if (typeof activation === "string") {
        // A unit variant (no payload) arrives as a bare string, e.g.
        // `Breadcrumbs`' own `EditRequested`.
        const entry = variants[activation];
        if (entry === undefined) {
          return false;
        }
        const [callbackName, extractArgs] = entry;
        const callback = this._registry[widgetId]?.[callbackName];
        if (callback !== undefined) {
          this._invokeCallback(callback, ...extractArgs({}));
          return true;
        }
        return false;
      }
      if (typeof activation !== "object" || activation === null) {
        return false;
      }
      const activationObj = activation as Record<string, unknown>;
      for (const [variantName, [callbackName, extractArgs]] of Object.entries(variants)) {
        if (variantName in activationObj) {
          const callback = this._registry[widgetId]?.[callbackName];
          if (callback !== undefined) {
            this._invokeCallback(callback, ...extractArgs(activationObj[variantName] as Record<string, unknown>));
            return true;
          }
          return false;
        }
      }
      return false;
    }

    return false;
  }

  // --- thin passthroughs to the wrapped QuiApp -----------------------------

  step(): boolean {
    const running = this.qui.step();
    if (!running) {
      this._live = false;
    }
    return running;
  }

  run(maxSteps?: number): boolean {
    return this.qui.run(maxSteps);
  }

  pushEvent(event: unknown): void {
    this.qui.pushEvent(event);
  }

  pushKeyEvent(ch: number): void {
    this.qui.pushKeyEvent(ch);
  }

  screen(): string {
    return this.qui.screen();
  }

  /**
   * Resizes the underlying headless cell grid to `width`x`height` and
   * reflows -- the JS-side way to exercise a live-resize layout, since a
   * headless app has no real window whose own resize a dispatched
   * `WindowResized` could observe: nothing here turns one into a grid
   * resize on its own. Raises if either is zero (`QuiApp.resize`'s own
   * validation).
   */
  resize(width: number, height: number): void {
    this.qui.resize(width, height);
    this.step();
  }

  screenContains(needle: string): boolean {
    return this.qui.screenContains(needle);
  }

  widgetState(id: string): WidgetState | null {
    return this.qui.widgetState(id);
  }

  startTui(mouse?: boolean): void {
    this.qui.startTui(mouse);
    this._live = true;
  }

  /**
   * Opens a real native window. `width`/`height` are validated -- pass
   * both or neither (one alone raises `InvalidDimensionsError`) -- and
   * applied as the window's initial size on every native runner (GTK,
   * macOS, win); a zero in either keeps the runner's default size.
   */
  startNative(
    title?: string,
    appId?: string,
    iconName?: string,
    singleInstance?: boolean,
    width?: number,
    height?: number,
  ): void {
    this.qui.startNative(title, appId, iconName, singleInstance, width, height);
    this._live = true;
  }

  /**
   * Starts a real-terminal session and drives it wake-driven via this
   * app's own {@link NativeAppFactory}'s `run` helper, returning the stop
   * handle it returns. Non-blocking, unlike `quadraui-py`'s own `run_tui`
   * -- Node's run loop is cooperative, not something a library call
   * should block synchronously on; the caller's own script keeps running
   * (and the process stays alive) for as long as `run`'s wake-driven loop
   * has work, until the handler quits the app or the returned handle's
   * `stop()` is called.
   */
  runTui(mouse?: boolean): RunHandle {
    this.startTui(mouse);
    return this._native.run(this);
  }

  /**
   * `runTui`'s `startNative` counterpart -- same non-blocking, wake-driven
   * loop, but polled at {@link NativeAppFactory.nativeInputPollMs} since
   * native input arrives only on that fallback timer. `width`/`height` are
   * {@link startNative}'s initial window size.
   */
  runNative(
    title?: string,
    appId?: string,
    iconName?: string,
    singleInstance?: boolean,
    width?: number,
    height?: number,
  ): RunHandle {
    this.startNative(title, appId, iconName, singleInstance, width, height);
    return this._native.run(this, this._native.nativeInputPollMs);
  }

  /**
   * Tears a `startTui`/`startNative` session down now and reports whether
   * one was running. Inside a callback this is {@link quit}: the session
   * ends as soon as the dispatch running that callback returns.
   */
  stopLive(): boolean {
    if (this._dispatching) {
      this.quit();
      return this._live;
    }
    return this.qui.stopLive();
  }

  armWakeNotify(callback: () => void): void {
    this.qui.armWakeNotify(callback);
  }

  disarmWakeNotify(): void {
    this.qui.disarmWakeNotify();
  }
}

/**
 * An {@link App} that is always wrapped in shell chrome: `view()` renders
 * into the main content area, beside an activity bar and sidebar and above
 * an optional bottom panel. The same node constructors, callbacks, overlays
 * and `runTui()`/`runNative()` apply as on a plain `App`.
 */
export class ShellApp extends App {
  declare shell: QuiShellControl;

  constructor(options: AppOptions & { shell: ShellOptions });
  constructor(width: number, height: number, options: AppOptions & { shell: ShellOptions });
  constructor(widthOrOptions: number | (AppOptions & { shell: ShellOptions }), height?: number, maybeOptions?: AppOptions & { shell: ShellOptions }) {
    if (typeof widthOrOptions === "number") {
      super(widthOrOptions, height as number, maybeOptions as AppOptions);
    } else {
      super(widthOrOptions);
    }
  }
}
