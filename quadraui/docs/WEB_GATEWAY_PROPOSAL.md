# quadraui-node apps in the browser through a private-network gateway

A way to run a **quadraui-node app** (TypeScript app logic, Rust
rendering) in a browser tab, after an OAuth2/OIDC login, against
databases and APIs that only a server inside a private network can
reach. The app should feel the same as its desktop build.

Status: **proposal, not decided.** If accepted, it reopens D-030 for
this one consumer shape. D-030 rejected a browser backend because
nothing needed one. This doc names a case that does. A new decision
entry is needed before any work is queued.

---

## TL;DR

- **The use case.** A Beekeeper-Studio-style SQL client or a
  Bruno-style API client, built on quadraui-node, runs in a browser
  behind an OIDC login. It runs the same queries and requests as the
  desktop app against targets the browser can't reach (a database or
  API inside a VNet). MongoDB Compass in front of a private Atlas
  cluster is the reference experience.
- **The shape.** The app's TypeScript runs in the tab unchanged. The
  Rust half (`quadraui-binding-core` plus a canvas `PaintSurface`)
  compiles to `wasm32` as a new `quadraui-wasm` package with the same
  JS API as `quadraui-node`. The app's I/O goes through TypeScript
  service interfaces. The desktop build uses the local implementation.
  The browser build uses a remote implementation that calls a Node
  **gateway** running that same local implementation inside the private
  network.
- **Why this and not streaming the painting from a server.** All
  interaction (hover, typing, scrolling, layout) stays local in the
  tab, so it feels like the desktop app. Only data calls cross the
  network. The gateway also sees each query and request as a typed call,
  so it can authorize and audit it.
- **Scope.** Only quadraui-node apps. Rust `AppLogic` apps and
  quadraui-py apps are out of scope.
- **Measured starting point (2026-12-21).** `quadraui` with no features
  already type-checks for `wasm32-unknown-unknown`. `quadraui-binding-core`
  does not, because it forces the `tui` feature, which bundles native
  platform services (`arboard`, `trash`, `keyring`, `libc`,
  `directories`). Separating those from the paint path is the first
  concrete piece of work (§6.2).

---

## 1. Use case

1. A user opens `https://<gateway>/`, is redirected to the
   organisation's identity provider, and logs in.
2. The app loads in the tab and looks like the desktop build: same
   layout, same widgets, same keyboard behaviour.
3. The user picks a connection they're authorized for: a Postgres
   instance in an Azure VNet, or an internal HTTP API. They run a
   query or send a request and get results back, streamed when large.
4. The browser never holds network access to the target, and
   preferably never holds its credentials either.

The same app also ships as a normal desktop build that connects
directly. It can also point at a gateway, for users outside the
network who still want the desktop app.

### Prior art: MongoDB Compass

Compass has a browser build (`@mongodb-js/compass-web`, "Compass
packaged for the browser environment"). Atlas's Data Explorer is
browser-based, and a community project (`haohanyang/compass-web`) wraps
the package in a Node server started with fixed connection strings.
That confirms the product shape: the same client UI, in a tab, with a
server that owns the connections. How Compass's browser build carries
driver traffic (a proxied socket or a service API) was not confirmed
while writing this. §4 covers both options regardless.

---

## 2. Architecture

```
Browser tab                                   Gateway (Node, inside the private network)
───────────                                   ─────────────────────────────────────────
app TS (unchanged)                            OIDC token check → user identity
  │ service interfaces                         │
  ├─ RemoteDbService ──┐                       ├─ authorize(user, connection, op)
  └─ RemoteHttpService ┤ one authenticated     ├─ LocalDbService   (pg/mysql/… drivers)
                       └─ WebSocket ──────────▶├─ LocalHttpService (fetch, host allowlist)
quadraui-wasm (JS API = quadraui-node)         ├─ audit log
  binding-core (wasm32)                        └─ serves the static bundle (+ .wasm)
  WasmBackend: PaintSurface → Canvas2D
                                                          │
                                                          ▼
                                              private Postgres / internal API

Desktop build: app TS + quadraui-node (napi) + LocalDbService/LocalHttpService
               (or the Remote* implementations pointed at a gateway)
```

### 2.1 How a build gets each half

There is one codebase and no runtime "am I in a browser" checks in the
app. The bundler picks each half through `package.json` conditional
exports:

- `quadraui` resolves to the napi addon under `"node"` and to
  `quadraui-wasm` under `"browser"`. Both packages expose the same JS
  API, including the shared `app/` runtime (§6.3).
- The app's own `services` module does the same. Under `"node"` it
  exports the local implementations, and under `"browser"` the remote
  ones. On the desktop, a setting can swap in the remote ones so the
  native app uses a gateway.

That gives three artifacts:

| Build | Contains |
|---|---|
| Desktop | app TS + `quadraui-node` + local services |
| Gateway | local services + RPC endpoint + OIDC + static web bundle |
| Web | app TS + `quadraui-wasm` + remote services |

### 2.2 The app-side change

The one change these apps need: **every piece of I/O sits behind a
service interface, and it is all async.** Electron apps are usually
built along this line already. The main process owns drivers and the
filesystem, the renderer owns UI, and IPC connects them. So for a fork
of an Electron app, the boundary probably already exists. That needs
checking in each app's source before the fork starts.

```ts
export interface DbService {
  connections(): Promise<ConnectionSummary[]>;        // only those the user may use
  open(connectionId: string): Promise<SessionId>;
  query(s: SessionId, sql: string, opts?: QueryOpts): AsyncIterable<ResultChunk>;
  cancel(s: SessionId, queryId: string): Promise<void>;
  close(s: SessionId): Promise<void>;
}
```

The interface works on **connection ids, not connection strings**.
Connection definitions and credentials live where the local
implementation runs: on the desktop in a keychain, and on the gateway in
its own config or vault. The browser asks for "connection 7" and never
sees a password.

quadraui-node already supports async app logic. `async` callbacks
re-step and re-render when they settle (`quadraui-node/js/app/runtime.ts`),
so streamed result chunks flow into the view without a new mechanism.

---

## 3. The gateway

The gateway's main job is security. Running drivers is the easy part.

### 3.1 Authentication

- OIDC authorization-code flow with PKCE. The gateway checks tokens
  itself, so it knows the user's identity on every call. It needs that
  for authorization and audit.
- Running `oauth2-proxy` in front is acceptable for a first version,
  provided the gateway reads the identity headers it forwards and trusts
  them only from the proxy.
- The WebSocket is authenticated at upgrade (session cookie, same
  origin) and closed when the session expires.

### 3.2 Authorization

- Per user or group, per connection: which connections are visible,
  and read-only vs read/write.
- Preferably, **map the user's identity to a DB identity** so the
  database enforces permissions itself: Azure AD (Entra) authentication
  for Azure Database for PostgreSQL and Azure SQL, or IAM auth on AWS
  RDS. The gateway then holds no shared DB superuser, and "read-only"
  is a database fact rather than a gateway rule the gateway has to get
  right.
- Where that isn't available, the gateway uses a per-connection service
  account and enforces read-only itself (a read-only transaction or
  role, never parsing SQL to decide).

### 3.3 HTTP targets (Bruno-style apps): SSRF

A gateway that sends arbitrary HTTP requests on a user's behalf from
inside a private network is a server-side request forgery (SSRF) tool by
design. Rules:

- Targets come from an explicit allowlist (host plus port, per
  environment), configured on the gateway, never from the request.
- Check the resolved IP, not just the hostname, and don't follow
  redirects outside the allowlist.
- Block cloud metadata endpoints (`169.254.169.254` and friends)
  unconditionally.
- Pre-request scripts run on the gateway in a sandbox with no network
  beyond the same allowlist, or are disabled in the web build.

### 3.4 Audit and sessions

- Log every query and request with user, connection, time, duration and
  row/byte counts. Statement text is logged by default and configurable.
- Each user session holds its own DB connections. They close on logout,
  token expiry or an idle timeout, and running queries are cancelled when
  the socket drops.

---

## 4. Alternative considered: tunnel the socket

Instead of a service split, run the Node DB drivers **in the browser**,
with a `net`/`tls` shim that tunnels TCP over a WebSocket to a relay on
the gateway.

| | Service split (proposed) | Socket tunnel |
|---|---|---|
| App changes | Interfaces around I/O (often already there in an Electron app) | Almost none |
| Credentials | Stay on the gateway, or are replaced by user→DB identity | Reach the browser |
| Gateway sees | Typed operations: authorize, audit, cancel | Opaque bytes |
| HTTP clients (Bruno) | Same pattern | Doesn't apply: browser `fetch` still hits CORS |
| Bundle | App + quadraui-wasm | Plus Node polyfills and full drivers |

The tunnel is closer to "no code changes," but it gives up the reasons
to have a gateway at all (authorization, audit, keeping secrets server
side) and doesn't help HTTP clients. **Rejected in favour of the
service split.**

---

## 5. Transport

Both ends are TypeScript, so Rust gRPC (tonic) doesn't fit.

- **Proposed:** typed messages over one authenticated WebSocket per
  session, with message types generated from (or checked against) the
  service interfaces in the tRPC style. That gives request/response,
  streamed results, cancellation and server push (a session expiring, a
  connection dropping) on one channel.
- **If a non-TypeScript client is wanted later** (a CLI, other tools),
  Connect-RPC with protobuf-es gives a language-neutral schema, runs in
  browsers without a gRPC-Web proxy, and supports server streaming.
  This is the fallback, not the default.
- Plain gRPC-Web is not proposed. It adds a proxy or `grpc-web` layer
  and only supports unary and server streaming.

Result sets stream in chunks (row batches with column metadata up
front), so a large query renders progressively and can be cancelled.

The transport and the RPC endpoint belong to a **reference gateway
template** (§7), not to quadraui itself. quadraui provides the browser
runtime. Each app owns its service interfaces.

---

## 6. quadraui work (Rust and the node package)

### 6.1 `WasmBackend`

This is `WASM_BACKEND_PROPOSAL.md` §§2–3 unchanged: a `PaintSurface`
implementation on `CanvasRenderingContext2D`, plus browser platform
services. Since that doc was written, the widget contract (D-031) has
finished: `Backend` is 66 platform methods and no backend knows a
widget. So this is one rasteriser plus platform services. It is not
a per-widget port.

Browser platform services:
- Clipboard through `navigator.clipboard`. It is async and needs a secure
  context, which an OIDC-fronted gateway already has (HTTPS).
- Open and save become upload and download.
- App storage goes to IndexedDB or OPFS.
- Trash, keyring, tray and global shortcuts return `Unsupported`, which
  is correct here: they don't exist in a browser.

### 6.2 `quadraui-binding-core` on `wasm32`

Measured 2026-12-21:

- `cargo check -p quadraui --no-default-features --target wasm32-unknown-unknown`
  succeeds.
- `cargo check -p quadraui-binding-core --target wasm32-unknown-unknown`
  fails in `arboard` and `trash`. binding-core forces
  `quadraui/tui`, and the `tui` feature bundles native platform
  services (`arboard`, `trash`, `keyring`, `libc`, `directories`)
  alongside the cell renderer.

The work:
- Split `tui` so the platform services sit behind their own feature, or
  are target-gated.
- Make binding-core's paint path not require the TUI backend.
  binding-core uses `ratatui::buffer::Buffer` in `ScriptedPrimitive::paint_cells`,
  and ratatui's buffer types are expected to compile for wasm32, but
  that hasn't been checked yet.
- `quadraui-node`'s `syntax` feature pulls in tree-sitter grammars (C).
  Compiling those for `wasm32-unknown-unknown` needs a C toolchain that
  targets wasm (clang plus a sysroot). Ship the first web build without
  `syntax`, or with a plain-text fallback, and treat highlighting as its
  own step.

### 6.3 The `quadraui-wasm` package

- A `wasm-bindgen` leaf over binding-core, the same relationship
  `quadraui-node` (napi) and `quadraui-py` (PyO3) have to it
  (`docs/decisions/BINDING_STRATEGY.md`).
- **Shares quadraui-node's JS `app/` runtime** (`quadraui-node/js/app/`)
  instead of copying it. The runtime talks to the native module through
  one narrow interface. Pull that interface out so both the napi module
  and the wasm module satisfy it.
- Runtime shims:
  - `setImmediate` (Node only, used in `runtime.ts`) becomes
    `queueMicrotask`/`MessageChannel`.
  - The `runNative()` loop becomes a `requestAnimationFrame`-driven
    `step()` that the waker can trigger.
- Version-locked to `quadraui-node` (`BINDING_VERSION_POLICY.md`
  precedent).

### 6.4 Canvas gaps that matter for "feels the same"

These are D-030's objections. The app-shipping case makes them
real requirements:

- **Text input and IME.** A hidden `<textarea>` follows the caret and
  receives composition events. Needs the focused widget's caret rect at
  paint time.
- **Accessibility.** Every widget implements `A11yPrimitive`. Send that
  tree each frame and mirror it as hidden ARIA DOM (Flutter web's
  semantics-tree approach).
- **Fonts.** Bundle the UI and monospace fonts and load them with
  `FontFace` before first paint, so `surface_measure_text` (synchronous,
  backed by `measureText`) gives stable widths.
- **Selection and copy.** In-widget selection already exists
  (`text_selection.rs`). Copy goes through the clipboard service.
  Browser-native find-in-page won't work over canvas. The app's own
  find is the substitute.

---

## 7. Phases

0. **Decision.** A DECISIONS.md entry that accepts this proposal and
   reopens D-030 for this consumer shape. Nothing below is queued until
   it exists.
1. **Spike.** Split `tui` so binding-core builds for `wasm32`, add a
   minimal `WasmBackend` (paint only), and render one `quadraui-node`
   example in a tab. Measure the gzipped bundle size.
2. **`quadraui-wasm`.** Shared `app/` runtime, pointer and key input,
   IME textarea, resize and DPI, clipboard. A quadraui-node example
   becomes fully interactive in the browser.
3. **Reference gateway template.** OIDC login, sessions, the WebSocket
   transport, audit log, SSRF allowlist. Then the service split in the
   first fork (Beekeeper-style or Bruno-style, one of them first).
4. **Polish.** ARIA mirror, font and fidelity work, `syntax` on wasm.

Following the repo rules, each phase splits into one seam issue (with a
headless test) plus one issue per backend: `wasm` becomes a backend
target in its own right.

---

## 8. Open questions

- **Q1. Where do Bruno-style collections live in the web build?** On the
  gateway's disk (shared, team-owned), or in the browser's OPFS or
  IndexedDB (personal) behind the same storage interface? Possibly
  both, chosen per deployment.
- **Q2. User→DB identity mapping.** Which targets support it (Entra
  for Azure Postgres/SQL, IAM for RDS), and is a service account plus
  gateway-enforced read-only acceptable everywhere else?
- **Q3. Bundle size.** binding-core plus quadraui on wasm, gzipped. No
  number yet. Phase 1 measures it.
- **Q4. Does `wasm` live in-tree as a feature or in its own repo?**
  Precedent exists for both (`WASM_BACKEND_PROPOSAL.md` Q3). Decide
  after the spike shows its size.
- **Q5. How does Compass's browser build carry driver traffic?** Worth
  reading `@mongodb-js/compass-web`'s source before phase 3, as a check
  on §4.

---

## 9. References

- `docs/WASM_BACKEND_PROPOSAL.md`: the canvas `PaintSurface` design
  reused in §6.1.
- `docs/WEB_BACKEND_PROPOSAL.md`: the shelved server-rendered HTML
  design (D-015). It solves a different problem.
- `docs/decisions/DECISIONS.md`: D-015, D-030 (the rejection this would
  reopen for one consumer), D-031 (`Backend` = platform methods).
- `docs/decisions/BINDING_STRATEGY.md`, `BINDING_VERSION_POLICY.md`:
  the per-language leaf pattern `quadraui-wasm` follows.
- `quadraui-node/js/app/runtime.ts`: the JS runtime to share.
- `quadraui/src/paint_surface.rs`, `quadraui/src/a11y/tree.rs`.
