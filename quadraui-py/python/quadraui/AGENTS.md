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
methods. `app.set_on_event(handler)` *adds* another fallback after it
(handlers run in order until one returns `True`) and returns an
unsubscribe function; `set_on_event(None)` clears the whole chain.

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
- **Large collections: windowing, not full materialization.** `Table`,
  `TreeTable`, `List` and `Tree` take `window={"start":..., "total":...}`
  plus `on_rows_requested` — answer only the requested range; the widget
  decides what to materialize. A `TreeTable` node can window its own
  children through `children_window`, answered by
  `on_children_window_requested(id, start, count)`.
- **Scroll position is uncontrolled unless pinned.** `Table`, `TreeTable`,
  `List` and `Tree` report every scroll through `on_scroll(offset)`; pass
  `scroll_offset=` only to drive it (e.g. restoring it after a remount).
  `Table`/`TreeTable` scroll sideways with `min_total_width` + `h_scroll`.
- **Tabs:** `active_index` pins the active tab (omit for uncontrolled),
  `focused_index`/`scroll_offset`/`chrome`/`show_tab_close` shape the
  strip, and `on_context_menu`/`on_middle_click` (also on `TabBar`)
  report right- and middle-clicks on a tab.
- **Layouts:** `Split(on_resize=...)` reports divider drags; `SplitTree`
  (built from `SplitTreeLeaf`/`SplitTreeSplit`) tiles N panes.
  `TabGroup` has no layout-node wire kind, so there is no typed node
  for it. Toasts and popovers are overlays, not tree nodes: open them
  with `app.actions.show_overlay("toast" | "popover", ...)`.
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
  ad hoc internal state. `quadraui.testing.harness(app)` adds
  `click_text`/`right_click_text`/`double_click_text`, `click_at(button=,
  clicks=)`, `resize(w, h)` and `style_at(x, y)` for painted colours.

## Reference app: a full SQL client

The same Beekeeper-Studio-shaped SQL client exists for Rust
(`quadraui` crate, `examples/common/db_client_app.rs`), Node
(`@quadraui/node`, `examples/db_client_app.ts`) and Python
(`quadraui/examples/db_client_app.py`, shipped inside this wheel — find it
with `python -c "import quadraui.examples.db_client_app as m; print(m.__file__)"`
and run it with `python -m quadraui.examples.db_client_app [--tui|--native]`;
with no flag it prints one screen and exits). Read it before designing a
large Python app: it uses `ShellApp` chrome (codicon activity bar), a pill
`ToolbarStrip` with an overflow menu, a `CodeEditor` over a `Document`, a
`Table`, `MultiSectionView` with `TableBody` sections, `Chat`/`ChatModel`
with markdown replies (`markdown_to_styled`), a `Widget` subclass for the ER
diagram (raw pointer and wheel events), forms, a palette and an export
wizard. Query execution and AI replies are mocked. Python names are
snake_case with `on_*` callbacks; each construct maps one-to-one to the
Node version.

Recipes, found by name in the file:

- **Pill toolbar on a pixel host:** `ToolbarStrip(..., valign="Center",
  button_height=, button_padding=)`; put actions directly in the strip, not
  in a `Group` (group children ignore `button_padding`). `on_overflow(id,
  rect)` gives the chevron's bounds: open the menu at `rect.x, rect.y +
  rect.height`.
- **Padded, centred text and buttons:** `Text(s, padding={"x": n},
  valign="Center")`, `Button(..., height=, valign=)`, `ComboBox(...,
  padding_x=)`.
- **Editable text and the Edit menu:** `CodeEditor(doc, ...)` over a
  `Document`; `doc.undo()/redo()/select_all()/cut()/copy()`. In a handler,
  write the clipboard with `app.actions.clipboard_write_text`, not
  `app.qui` (it is borrowed mid-dispatch and raises `Already borrowed`).
- **Known gap:** a handler cannot read the clipboard, so Paste is disabled
  (marked `GAP:`).

Every place the Python binding lacked something is marked `# GAP:` in the
file. Check those before assuming a capability is missing or present:
some of them predate typed nodes that now exist — `Palette`,
`CommandCenter`, `DiffView`, `Chart`, `Terminal`, `Progress`, `RadioField`,
`NumberField`, `Widget` local `state`, and `App(on_tick=...)` for timers
are all available, so prefer them over the example's raw-leaf helpers.
`CodeEditor` still cannot hide its gutter.

Pixel-host traps: `CommandCenter` has no height (give it a fixed row); a
painted `MenuBar` reserves a row on macOS; a row of buttons splits equally
unless each is content-sized; give the palette keyboard focus explicitly
with `app.actions.set_focus(...)`; use `ToolbarStrip`, not `Toolbar`, when
you need click callbacks.
