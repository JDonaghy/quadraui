# db_client port parity: Rust → Node → Python

Running record of what the Rust `db_client_app.rs` (`quadraui/examples/common/`) has and where
each binding port stands. The Node port is `examples/db_client_app.ts` in `@quadraui/node`; the
Python port is `quadraui/examples/db_client_app.py` in the wheel. Use this file to find which
quadraui feature each part of the app exercises, instead of re-deriving the list.

The UI is modelled on an Electron SQL client kept in the repository at `electron-reference/`
(not published in any package).

Status key: **done** = in the port; **gap** = blocked on a binding/library gap; **todo** =
reachable today, not done yet.

## 1. Data and content (copy verbatim, they drive every view)

| Item | Node | Notes for Python |
|---|---|---|
| Connections: `Local Postgres` (public: users, orders, products), `Analytics (read-only)` (analytics: events, sessions); `conn_type`, `schema`, `ssl` | done | Not `local_postgres`/`staging_mysql`. |
| `columns_for`: 4 columns per table with `INTEGER PK` / `INTEGER FK` / `TEXT` / `TIMESTAMP` types | done | Types are upper-case and carry PK/FK. |
| `rows_for`: Ada Lovelace / Grace Hopper / Alan Turing, orders 101-102, products SKU-100/200, events, sessions | done | |
| Default query `SELECT * FROM <t> LIMIT 100;`; row-limit options `[50, 100, 250, 500, 1000]` | done | Index 1 (100) is the default. |
| Schema diff: type-change first non-PK column, drop last, add `updated_at TIMESTAMPTZ` + `metadata JSONB` | done | `schema_columns_modified`, match columns by name. |
| Multi-statement tab: 3 statements, 3 result sets | done | |
| Performance: 8 initial runs `[42,58,39,71,64,47,83,55]`, cap 10, `mock_next_run_ms` | done | Summary text ` N runs · avg Xms · last Yms `. A run spins a `Spinner` for `PERF_RUN_TICKS` (`onTick`) before it lands. |
| ER layout: users/orders/order_items/products at fixed design-space coordinates, 3 FK edges | done | Design space 940x520, base scale fits it, pixel floor 0.7, TUI floor 0.1, default pan 4. |
| Palette actions, in order: Run query, Format SQL, New connection, Compare schema..., Open ER diagram, New Query (multi-statement), Open Performance tab, Export results..., Toggle AI Assistant, Open Terminal, then every table of every connection | done | |

## 2. Visual / theme quick wins

| Item | Node | Notes |
|---|---|---|
| Accent `#0078d4` (not `#3498db`) for `accent_fg`/`accent_bg` and app-drawn accents | done | |
| `tab_bar_bg = #191919` (same as `surface_bg`) so activity bar / tab bar are one chrome shade; `separator = #3a3a3a` so the command-center box border is neutral | done | `APP_THEME` constant. |
| Active-tab accent (`Workspace.active_accent` in Rust; `active_accent` on the tab bar) | done | TUI underline, pixel top bar. |
| Nerd-font opt-in on the TUI runner only (`with_os_nerd_fonts_guess`), off for headless tests | done | `enableNerdFontsGuess()`; `qui.setNerdFonts(platform != win32)`. |
| Codicon icons with TUI fallback labels (`database`/`DB`, `folder`/`DIR`, `table`/`TBL`) | done | Use `{codicon, fallback}`. Only bundled names work (`codicon_names.rs`); `symbol-field` is not one, `list-unordered` is. |
| Button variants: `Ghost` for Save/Auto-run/Format/New Conn/Export, `Primary` Run, `Secondary` Reset view | done | Content-size buttons in a Row or pixel hosts stretch them to equal widths. |
| Results table: bordered, striped, first row selected, upper-case column titles | done | `Column.title` upper-cased in the app (a `text_transform` style would also upper-case row data). |
| Line-number gutter driven by the Settings "Line numbers" switch | done | See gotcha: gutter text has no trailing space. |
| Results grid cell padding / row height (`row_height`, `cell_padding_x`) | done | `Table()` takes `rowHeight` / `cellPaddingX` (Python `row_height` / `cell_padding_x`); the results grid uses 28 px rows and 8 px padding on a pixel host, 1 cell on a terminal. |
| Toolbar: pills, separator, overflow to `»` | done | `ToolbarStrip()` (Python `ToolbarStrip`) is a toolbar node that routes clicks (`onClick`, `onGroupSelect`, `onMenu`, `onOverflow`). On a pixel host `valign`, `buttonHeight` and `buttonPadding` keep each pill 28 px tall, padded and centred in the 35 px strip. The overflow menu lists every toolbar action and opens under the chevron, from the `rect` the event carries (Rust lists only the dropped items). |
| SQL editor in a neutral-bordered box | gap | The Node layout has no bordered container (`Column`/`Row`/`Scroll` take padding, not a border) and `Editor` has no `bordered` option; the Split dividers already hairline it top and bottom. Needs a library-side container border or `Editor.bordered`. |
| Sidebar: EXPLORER title, combo, CONNECTIONS label, connection → schema → table tree over every connection; active table starred; tables are leaves | done | Expansion is a `collapsed` path set (default expanded). Right/Left expand/collapse, Left on a leaf goes to its parent; Enter on a table of another connection switches connection. Labels are `Text` rows, not shell panel titles. |
| Columns inspector panel next to the results | done | As in Rust, it is the second pane of a horizontal results `Split` (`db:results-split`, ratio 0.78) holding a Table of the active table's column names and types, not a shell zone: the framework has no shell inspector zone. |
| Drop shadows on combo dropdown / rich-text popup | n/a | Library-side, nothing to do in the app. |

## 3. Behaviour

| Item | Node | Notes |
|---|---|---|
| Toolbar: Save, Run, Auto-run (toggle, re-runs on edit), Format (`format_sql`), New Conn, Export | done | Settings gear moved to the sidebar header (stands in for the activity-bar gear). |
| New Connection dialog: Name, inline Type radio (SQLite/Postgres/MySQL, default Postgres), Host, Port stepper, User, Password, SSL; label `Name (Type user@host:port, SSL, auth)`; empty name → error toast | done | As a body pane, not a dialog. Radio and number events are not mapped to field callbacks in `runtime.ts`; read `{Form:[id,{RadioChanged}]}` / `NumberChanged` raw in `onEvent`. |
| Settings: row limit, auto-complete, word wrap, line numbers, connection-string template | done | |
| Export wizard: format, headers, overwrite, destination (OS folder dialog), progress, toast | done | Progress climbs over `EXPORT_RUN_TICKS` via `App`'s `onTick`. |
| Toasts: only "Connected: X", "Settings saved", "Connection needs a name", "Run a query with results first" | done | Auto-dismiss after `TOAST_TICKS` via `App`'s `onTick`. |
| Edit menu wired through injected key events (`take_injected_events`) | done | Undo, Redo, Cut, Copy, Select All and Paste drive the editor's `Document` (Python `Document.undo()` etc.); Cut/Copy write the system clipboard and Paste reads it via `actions.clipboard_read_text` into `Document.paste`. |
| Cmd+key answers like Ctrl+key on macOS | done | No binding-level fold; the example accepts ctrl or cmd. |
| View menu / Toggle AI Assistant / bottom panel toggles | done | View menu has Toggle Sidebar, Toggle Bottom Panel, Toggle AI Assistant, Show Output, Show Terminal Panel (via `app.shell`). |
| ER pan by drag, zoom by scroll anchored at the cursor | done | A `defineWidget` component receives raw `Pointer` (down/move/up) and `Wheel` events; arrows and +/- still work. The transform is hand-rolled in the app (helper: #3403). |
| Drop a `.sql` file to load it | done | `FilesDropped` arrives in the global `onEvent`; first `.sql` path is read into the editor, others ignored, read failure goes to the status line. |
| Completions popup | partial | Typing opens the untyped `"completions"` overlay from the editor's change callback (same candidate rules as Rust: prefix match, exact match excluded, 8 max, keywords then tables then columns; a column shared by tables is listed once). `CompletionItemActivated` replaces the typed prefix and adds a space. Gaps: no typed `Completions` descriptor; `Document` has no replace-range (prefix deleted with synthesized Backspaces, then `paste`); no caret rect or editor rect and `charWidth`/`lineHeight` are not callable from a handler, so the popup anchors at a fixed offset; `dismissOverlay("<descriptor id>")` does not close it, only the `"completions"` sentinel; the popup is not dismissed when the editor loses focus without an edit. |
| Tab drag-reorder | done | |
| Real Workspace tabs for diff/ER/performance/multi-query/terminal (toolbar hidden on non-query tabs) | partial | Node and Python open each as a closable, reorderable `TabBar` tab (`Diff: <table>`, `ER Diagram`, `Performance`, `Multi-statement Query`, `Terminal`); the toolbar, editor and results are hidden on them and the Back band is gone. Gap: the `Workspace` compose type (open/activate/close events, Ctrl-Tab document cycling) has no wire kind, so each app keeps the open-tab list, active index and close-neighbour logic itself. |
| App shell: activity bar, side panels, bottom panel (Output/Terminal) | partial | Done: title bar (menu bar + command center via `titleBarView`), activity bar (Explorer/AI/Search/History/Extensions + bottom Settings gear), sidebar body per panel (`sidebarView`), tabbed Output/Terminal bottom panel (`bottomPanelView`; status messages feed Output, Terminal tab takes keystrokes), status bar (`statusBarView`), and app control of the shell (`app.shell`: show/hide/toggle sidebar and bottom panel, switch panel/tab). Bridge: `new ShellApp({view, shell:{config, titleBarView, sidebarView, bottomPanelView, statusBarView, onShellEvent, onBottomPanelEvent}})`. The Search/History/Extensions panels are placeholders, matching Rust's reference, which has no content for them either (it toasts and reverts). The framework has no shell inspector zone; the columns inspector is a results-split pane (see above). Python has the same bridge (`quadraui.app.ShellApp`); the Python db client can start on it. |
| AI assistant panel (`Chat`) | done | A second activity-bar panel hosts `Chat(model, {onSubmit})` over a `ChatModel`. A question shows a busy state for `AI_THINKING_TICKS` ticks, then a scripted reply rendered with `markdownToStyled`, plus chips under the chat that load a query into the editor. |
| Embedded export destination picker | gap | #3422 (the native folder dialog replaces it). |

## 4. Gotchas found while porting (apply to Python too)

1. **`CommandCenter` has no height on a pixel host.** `measure` reports a height only in cells; a
   `Content`-sized strip collapses to zero on macOS/GTK/Win. Give it a fixed title-bar-sized row
   on a pixel host (Node uses 34 px) and keep `Content` on TUI.
2. **A painted `MenuBar` still reserves its row on macOS**, where the menu is installed into the OS
   menu bar. Size it 0 there.
3. **Editor gutter text must be the bare number** (`"1"`, `"  42"`), not `"1 "`. The pixel painter
   right-aligns it and keeps its own one-column gap, so a trailing space pushes the number
   off-pane and it clips. Fixed in Node's `Editor()` constructor; check `quadraui-py`'s equivalent.
   The Rust `app::editor` formats `"{:>digits$} "` and may have the same problem on macOS (not tested).
4. **Row of buttons on a pixel host splits equally.** Pass `size="content"` to each button in a band.
5. **Cell-snapped canvas ops.** For the ER diagram on TUI, snap `Rect`/`StrokeRect` to whole cells and clip
   them to the canvas first, or the painter falls back to braille dithering. Fill the full canvas background
   first. Use `StyledTextRun` for the header, `Bezier` + `Ellipse` for edges.
6. **Card size from content.** Card width is `max(design_width * scale, chars * char_w)`; height uses one
   cell per row on a cell grid (`line_height <= 1.5`), proportional units otherwise.
7. **Pixel dumps without noise.** `screencapture -x -o -l <window-id>` captures just the app window (find
   the id with `CGWindowListCopyWindowInfo`); a full-screen capture picks up unrelated windows. The macOS
   window opens behind the terminal when launched from tmux.
8. **Addon features.** `npm run build:debug` has no native backend; build with
   `npx napi build --platform --features macos` to get `--native`. A stale `.node` after a `develop` pull
   fails `build:dist` and several tests (`CodeEditorHandle`, `showFolderDialog`), so rebuild first.
9. **Codicons:** unknown names fail the whole render with a decode error naming `codicon_names::NAMES`.

## 5. How the comparison was made (reusable for Python)

- TUI: dump the Rust screens with a scratch `TuiDriver` test (`driver_with_shell`, 100x30, open each view
  from the Ctrl+K palette by label, click + Enter) and the Node/Python screens with the harness; diff by eye.
- macOS: run the Rust `macos_db_client` example and the binding's `--native`, capture each window by id.

### Verification pass

The Node app was run in a real terminal (tmux, with real SGR mouse and key bytes) and in the native macOS window.

Checked and working: shell chrome in a terminal (menu bar, command center, grouped toolbar, activity bar, bottom-panel tabs, status bar); the File dropdown and the palette stacking above the chrome; ER drag-pan and anchored wheel zoom with real mouse events; live resize (toolbar folds to `[ » ]` when narrow and returns when wide); the overflow menu running an action; the View menu's toggles.

Found and fixed:
- **The palette opened without keyboard focus.** After Ctrl+K typing and arrows did nothing until the input was clicked; the headless tests focus the input themselves, which hid it. The app now moves focus to the palette (`app.actions.setFocus`).
- **Menu shortcuts were labels only.** Ctrl+T/S/W and Ctrl+B were advertised in the menus but handled nowhere (only Ctrl+K worked). They are now handled; Ctrl+Enter is not, because a terminal sends it as a plain Enter.
- **The toolbar was squashed on a pixel host** (one text line tall, Run had lost its icon). It now takes the theme's toolbar height there and the play icon rides on the button spec.

Known and not fixed here:
- The TUI draws Nerd Font icon glyphs when the OS guess says fonts are available (as the Rust app does); a terminal without a Nerd Font shows blanks where icons go.
- Buttons inside a toolbar group have no gap between them on a pixel host ("Run" butts against "Auto-run"), and the play icon sits tight against its pill's edge: the library has no inter-item spacing (#3394).
- The overflow menu is anchored at the top of the main content, not under the chevron (the event carries no position).
- The Python shell and the ER drag were not run in a real window; only the Node app was.

## 6. Python-specific things to check first

- `quadraui-py` examples: `appshell_demo.py`, `file_manager_app.py` (verify they are representative, the
  plan flags `appshell_demo.py` as possibly mis-named).
- Does `quadraui-py` expose `RadioGroup`/`NumberInput` field helpers and a form event callback for them?
  (Node does not.) Toolbar click routing is settled: both bindings have `ToolbarStrip`.
- `Tabs` empty state: #1746 (tab layout node rejects an empty tabs list).
- Gutter text trailing space, and `CommandCenter`/`MenuBar` sizing on pixel hosts (gotchas 1-3).
- Python parity for window control / screen / native menu: #2237.
