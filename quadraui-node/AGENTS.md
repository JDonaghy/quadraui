# @quadraui/node — agent guide

For an agent building a TS/JSX app on these bindings (not modifying
quadraui itself — see the main repo's `CLAUDE.md` for that). Ships inside
the published npm package, unlike the rest of the repo's agent docs.

**Rule: survey before you compose.** No training-data footprint — check a
type's real shape in `dist/wire.d.ts` (ships with this package, generated
from the same schema the Rust crate's types come from — same capability
set, same variant names, just TS discriminated unions instead of Rust
enums) before assuming or hand-rolling around a missing one. See the main
`quadraui` crate's own `AGENTS.md` for the concrete incident this comes
from.

**Shape:** `new App({ view: () => node.view() }).runTui()` /
`.runNative(title)`. `view()` returns JSX (`<column>`, `<row>`, `<text>`,
`<button onClick={...}>`, `<list>`, `<form fields={...}>`,
`<statusBar leftSegments={...} rightSegments={...}>`, …) rebuilt fresh
every frame from plain instance state — no binding, no dirty-marking, no
manual redraw.

**A real trap, not a guess:** `Toolbar(buttons, options)` builds a raw
descriptor (for a `SidebarPanel`'s `toolbar` prop or a layout leaf's
`toolbar` key) — it is NOT a `Node` and never passes through the JSX
tree walk. Its own doc comment says plainly: **toolbar button clicks do
not route to a typed callback the way `Button`'s `onClick` does.** Don't
look for an `onClick` on a `ToolbarButton` entry — handle it off the raw
event stream (`FormEvent`'s `ToolbarButtonClicked` variant, in
`wire.d.ts`) in your app's own event handler instead. An agent that
doesn't check this will silently wire an `onClick` that's never called.

Other things worth checking before you build around their absence:

- `Toolbar(...)`'s auto-id falls back to a call-order counter (not
  tree-position, since it isn't a `Node`) — only stable if you build the
  descriptor once (e.g. a module-level constant) rather than fresh inside
  `view()`. Give an explicit `id` if you do construct it inside `view()`.
- A node option with no JSX prop for what you need: check whether it's a
  raw descriptor field settable after construction, the same way the
  Rust/Python bindings expose a `.layout`-style escape hatch — don't
  assume it's unsettable just because there's no prop for it.

## Reference app: a full SQL client

`examples/db_client_app.ts` (shipped in this package, ~2,800 lines) is a
complete Beekeeper-Studio-shaped SQL client — the one worked example of a
chrome-rich app on these bindings: `ShellApp` chrome (menu bar, command
center, activity bar with codicon icons, sidebar panels, Output/Terminal
bottom panel, status bar), a `ToolbarStrip` of pills with an overflow menu,
a `CodeEditor` over a `Document` above a result `Table`, a connection tree,
Ctrl+K palette, new-connection and settings forms, an export wizard, schema
diff, a multi-statement tab (`MultiSectionView` with `TableBody` sections),
a performance chart, an AI assistant (`Chat` over a `ChatModel`, markdown
replies through `markdownToStyled`), and an ER diagram built with
`defineWidget` (the app owns pan/zoom from raw `Pointer`/`Wheel` events).
Read it before designing a large app. It is the same app as the Rust
`examples/common/db_client_app.rs` in the `quadraui` crate and the Python
`quadraui/examples/db_client_app.py`; query execution and AI replies are
mocked. Run it: `node examples/db_client_app.ts [--tui|--native]`.

Recipes it shows, found by name in the file:

- **Pill toolbar on a pixel host:** `ToolbarStrip(..., { valign: "Center",
  buttonHeight, buttonPadding })`; put actions directly in the strip, not in
  a `Group` (group children ignore `buttonPadding`). `onOverflow(id, rect)`
  gives the chevron's bounds — open the menu at `rect.x, rect.y + rect.height`.
- **Padded, centred text and buttons:** `Text(s, { padding: { x }, valign })`,
  `Button(..., { height, valign })`, `ComboBox(..., { paddingX })`.
- **Editable text:** `CodeEditor(doc, { onChange })` over a `Document`;
  route keys to a focused editor with `doc.handleKey(event)`. Edit-menu
  actions are `doc.undo()/redo()/selectAll()/cut()/copy()`; put copied text
  on the clipboard with `app.qui.clipboardWriteText`.
- **Collapsible, resizable result tables:** `MultiSectionView` sections whose
  bodies are `TableBody(...)`.
- **Icons:** `{ codicon: "name", fallback: "X" }`; the fallback is what a
  terminal shows.
- **Timers:** `App({ onTick })`; count ticks instead of using `setTimeout`.
- **Known gap:** a handler cannot read the clipboard, so Paste is disabled
  (marked `GAP:`).

`docs/DB_CLIENT_PORT_PARITY.md` in the `quadraui` crate (or in the
repository under `quadraui/docs/`) maps each part of the app to its
construct in all three languages.

Traps the port hit, so you don't have to:

- **Pixel hosts differ from the terminal.** `CommandCenter` has no height
  on a pixel host (give it a fixed row, ~34 px); a painted `MenuBar` still
  reserves a row on macOS where the OS draws the menu (size it 0); a row of
  buttons splits the width equally unless each is `size="content"`.
- **`Editor` gutter text is the bare number** (`"1"`, `"  42"`) — a trailing
  space clips on pixel hosts.
- **Cell-snap canvas ops on the TUI.** Snap `Rect`/`StrokeRect` to whole
  cells and clip to the canvas, or the painter dithers with braille.
- **Codicon names must be bundled ones.** An unknown name fails the whole
  render with a decode error naming `codicon_names::NAMES`.
- **Give the palette keyboard focus yourself** (`app.actions.setFocus`);
  headless tests that focus the input hide this.
- **`Toolbar` clicks don't route to callbacks; `ToolbarStrip` does** — use
  `ToolbarStrip` for a clickable toolbar.
