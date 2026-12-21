# quadraui — agent guide (Python)

For an agent building a Python app on these bindings (not modifying
quadraui itself — see the main repo's `CLAUDE.md` for that). Ships inside
the installed package (`site-packages/quadraui/AGENTS.md`), unlike the
rest of the repo's agent docs.

**Rule: survey before you compose.** No training-data footprint — check a
type's real doc comment / constructor signature before assuming a shape
or hand-rolling around a missing one. See the Rust crate's own
`AGENTS.md` for the concrete incident this comes from; the same instinct
(assume, don't check) causes the same bugs here.

**Shape:** wrap `quadraui.app.App(width, height, view=self._render,
on_event=self._handle)` — `view()` rebuilds the layout tree fresh every
frame (read-only), `on_event(event)` is the fallback for anything no
typed node callback claimed. Not inheritance; `App` takes two bound
methods.

**The one rule that will bite you: never call back into `QuiApp` (or
whatever holds your `App`'s underlying handle) from inside `view()` or an
event handler.** It holds an exclusive borrow during that call and
rejects the reentrant call with an error. Mutate your own Python state
instead and let the next `view()` reflect it; for an OS-ish side effect
(focus, overlay, theme, cursor) that can't wait a frame, use the
app's deferred action handle (`app.actions.set_focus(...)`,
`.show_overlay(...)`, `.dismiss_overlay(...)`) from inside a handler —
direct calls into the app handle are only safe before the run loop
starts.

Other patterns worth knowing before you reinvent them:

- **Typed node callbacks over raw event dispatch.** A node like
  `Table`/`TreeTable` takes `on_select`/`on_activate`/`on_sort`/
  `on_column_resized`/`on_rows_requested`/`on_context_menu` directly —
  register the callback on the node, don't pattern-match the event
  string in your own handler.
- **Large collections: windowing, not full materialization.** Pass
  `window={"start":..., "total":...}` plus `on_rows_requested` and answer
  only the requested range — the widget's job, not yours, to decide what
  to materialize.
- **A builder with no parameter for something you need:** set it on
  `.layout` after construction (e.g. `node.layout["gap"] = ...`) — but
  only on a real `Node` object. A bare dict nested inside another node is
  never walked/resolved.
- **Descriptors are immutable once inserted.** There's no "update a
  slot" call — clear and re-insert with new fields.
- **No backend branches in your render path.** The same `view()` runs on
  every backend; only the final `run_tui()`/`run_native()` call differs.
- **Test by driving the headless TUI backend and asserting on its
  rendered screen** (`screen()`/`screen_contains()`), not by asserting
  ad hoc internal state.

## Reference app: a full SQL client

The same Beekeeper-Studio-shaped SQL client exists for Rust
(`quadraui` crate, `examples/common/db_client_app.rs`), Node
(`@quadraui/node`, `examples/db_client_app.ts`) and Python
(`examples/db_client_app.py` in the quadraui repo,
https://github.com/JDonaghy/quadraui/tree/main/quadraui-py/examples — not
inside the wheel). Read it before designing a large Python app: it uses
`ShellApp` chrome, `ToolbarStrip`, `CodeEditor` + `Table` in `Split`s,
`Chat`/`ChatModel`, a `Widget` subclass for the ER diagram (raw pointer and
wheel events), forms, a palette and an export wizard. Query execution and AI
replies are mocked. Python names are snake_case with `on_*` callbacks; each
construct maps one-to-one to the Node version.

Every place the Python binding lacked something is marked `# GAP:` in the
file. Check those before assuming a capability is missing or present:
no typed nodes for `Palette`/`CommandCenter`/`DiffView`/`Chart`/`Terminal`/
`Progress` (the example builds them with a small raw-leaf helper); no
`RadioGroup`/`NumberInput` form fields; `Widget.on_event` state does not
persist between events (keep drag state on your own object); no timer hook
on `App` (so no toast auto-dismiss); `CodeEditor` cannot hide its gutter.

Pixel-host traps: `CommandCenter` has no height (give it a fixed row); a
painted `MenuBar` reserves a row on macOS; a row of buttons splits equally
unless each is content-sized; give the palette keyboard focus explicitly
with `app.actions.set_focus(...)`; use `ToolbarStrip`, not `Toolbar`, when
you need click callbacks.
