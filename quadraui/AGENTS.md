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

## Reference app: a full SQL client (read this before building a large app)

`examples/common/db_client_app.rs` is a complete, Beekeeper-Studio-shaped
SQL client written against quadraui — the one worked example of a
chrome-rich, multi-tab, dialog-heavy app. If you are building anything
larger than a single screen, read it before designing yours. One
`AppLogic`/`ShellApp` there drives every backend; the per-backend files
(`tui_db_client.rs`, `gtk_db_client.rs`, `macos_db_client.rs`,
`win_db_client.rs`) are ~10-line runners. Run it:
`cargo run --example tui_db_client --features tui`.

Its module doc (`//!` at the top of the file) explains each choice. Find
the recipe you need by feature:

| You are building | Look for in `db_client_app.rs` |
|---|---|
| Menu bar, title-bar command center, Ctrl+K palette | `build_app_menu`, `MENU_*`, `PALETTE_ID` |
| Sidebar tree of connections -> schemas -> tables, with a list/grid toggle | `rebuild_sidebar_rows`, `build_connections_grid` |
| Query tabs with drag-reorder, plus non-query tabs (diff, ER, perf) | `TabKind`, `open_*_tab`, `record_workspace` |
| Toolbar with a button group, toggle and overflow | `TOOLBAR_*`, "Toolbar row" in the module doc |
| Editor + completions popup + results table in resizable splits | `MAIN_SPLIT_ID`, `refresh_completions`, `TABLE_ID` |
| Multi-step wizard dialog (export), settings form, new-connection form | `EXPORT_*`, `SETTINGS_*`, `FIELD_*` |
| Pan/zoom canvas diagram (the app owns the transform) | `ER_*`, `er_to_local` |
| Schema diff view, multi-result tab (`SplitTree` + `MultiSectionView`) | `open_schema_diff_tab`, `build_multiquery_tree` |
| Output/terminal bottom panel, AI chat panel, toasts | `BOTTOM_PANEL_*`, `AI_*`, `ActiveToast` |
| Loading a dropped file | `UiEvent::FilesDropped` handler |

The Node and Python ports of the same app are the cross-language
reference: `@quadraui/node` ships `examples/db_client_app.ts`, and the
`quadraui` Python wheel ships `quadraui/examples/db_client_app.py` (see
those packages' `AGENTS.md`). `docs/DB_CLIENT_PORT_PARITY.md` in this
crate lists, feature by feature, what each port does and which quadraui
construct it uses. Query execution, SQL formatting and AI replies are
mocked on purpose; the UI structure is what to copy.
