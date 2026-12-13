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
