# quadraui — agent guide

For an agent consuming this crate as a dependency (not modifying quadraui
itself — see repo-root `CLAUDE.md` for that). Ships inside the published
package, unlike the rest of the repo's agent docs.

**Rule: survey before you compose.** No training-data footprint, so
"I don't recall this having X" is not evidence. Before combining
primitives, read the exact type's doc comment for the capability you
need. Case in point: `Toolbar` already had overflow reflow, a toggle
button, and a dropdown picker; an agent missed all three, hand-built a
checkbox+combobox next to it, and got a row that overlapped at any width
narrower than the one size it was tested at. Don't pattern-match on a
field's name either (`ToolbarButton::Field` = embeds a `TextField`
specifically, not "any widget"). If nothing fits after checking, that's
a real gap — flag it, don't paper over it.

Two app shapes, both backend-generic (one codebase -> tui/gtk/macos/win):

- Simple: `quadraui::prelude::*`, MVU (`View` -> `Node<Msg>`, `update`),
  `run_tui`/`run_native_with`. See `examples/hero/`.
- Chrome-rich (sidebar/tabs/toolbar/status bar): `impl ShellApp`
  (`render_content`, `handle`) + `ShellConfig`, run via
  `{tui,gtk,macos,win}::shell_runner::run_with_shell`.

| Need | Use | Not |
|---|---|---|
| Tab strip | `compose::Workspace` | hand-rolled tab state |
| Multi-section sidebar | `compose::Sidebar` | bare `TreeView` + own switching |
| Form dialog | `compose::form_dialog::FormDialog` + `Form` | raw `Dialog` |
| Toolbar w/ toggle or dropdown | `Toolbar` (see its doc comment) | a widget placed beside it |
| Command palette | `Palette` | hand-rolled filtered popup |
| Full app chrome | `ShellApp` + `ShellConfig` | assembling bands yourself |

Not exhaustive. Same move applies elsewhere: check for an existing
primitive or `compose::*` helper first.

Lookup order: (1) the type's doc comment, ships with crate; (2)
`examples/`, also ships, runnable (`cargo run --example <name> --features
tui`), paired per backend; (3) if you have repo/web access, the
`quadraui-gallery` interactive catalogue (repo-only, not published) and
docs.rs.
