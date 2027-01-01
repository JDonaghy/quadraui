# Changelog

All notable changes to the `@quadraui/node` package (`quadraui-node`) are
documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

This file starts now, not retroactively — `quadraui-node` has history
predating it (see `git log -- quadraui-node`); none of it is backfilled
here. `[Unreleased]` is where changelog discipline begins for this package.

Unlike the `quadraui` Rust crate's own `CHANGELOG.md`, entries here are
written directly under `[Unreleased]` — there is no `changelog.d/`
fragment step for this package (that mechanism, and
`tools/changelog_check.py`'s enforcement of it, only covers
`quadraui/src/**`).

## [Unreleased]
### Fixed

- `@quadraui/node/testing` handles a `Tree` with `rowActions` (the
  `row_action_tree` wire kind): `rows`, `rowTexts`, `row()`, `selectedRow`
  and every `Row` verb read and act through its inner tree, under the
  widget's own id. New `Row.actions` lists a row's action ids and
  `Row.pressAction(id)` delivers `TreeEvent::RowAction` (firing
  `onRowAction`), throwing `WidgetNotFoundError` for an id the row lacks.
- `App.showDialog`'s Enter now activates the `is_default` button whenever
  `content` has nothing focusable — before the dialog's first paint and
  after it — instead of being silently swallowed with `onClose` never
  called.
- A built-in quit key (`quitKeys`'s unclaimed `q`/Escape, or Ctrl-C) now
  runs the same `onWindowClose` veto chain a `WindowClose` event does
  before it actually quits, instead of bypassing it — an app confirming
  unsaved work via `AppOptions.onWindowClose`/`App.setOnWindowClose` now
  also covers those keys, not just the window's own close control.
  `App.quit()` stays unconditional (#4156).

## [0.27.0] - 2026-12-31
### Added

- `Table`'s `editing`/`TableOptions.editing` and `onEditRequest`/
  `onEditStart`/`onEditChange`/`onEditCommit`/`onEditCancel`: the `Table`
  node's own inline cell edit, mirroring `CellGrid`'s existing
  `editing`/`onEditStart`/`onEditChange`/`onEditCommit`/`onEditCancel`
  names and argument shape. F2 at the keyboard column cursor fires
  `onEditRequest(row, col)` (`DataTableEvent::CellEditRequested`); unlike
  `CellGrid`, which already knows a cell's own text, `Table` has the host
  answer by setting `editing` to a fresh `CellEditState`. Typing fires
  `onEditChange(row, col, edit)` (`CellEditChanged`); Enter/Tab fires
  `onEditCommit(row, col, text)` (`CellEditCommitted`); Escape fires
  `onEditCancel(row, col)` (`CellEditCancelled`) (#4080).
- `App`'s `AppOptions.onWindowClose` and `App.setOnWindowClose`: an app can
  now veto a `WindowClose` event (returning `true`) to keep the window open
  -- e.g. to confirm via `App.confirm`/`App.showDialog` before calling
  `App.quit()` -- instead of the window always closing regardless of what
  `AppOptions.onEvent` returned for it. With no handler registered the
  window still closes exactly as before (#4085).
- `QuiApp.cellStyle(x, y)` and the test harness's `Harness.cellStyle(x, y)`
  / `Harness.styleOf(text)`: the per-cell colour readback `cellColors`
  already gave, plus the glyph and ratatui's own text modifiers (`bold`,
  `dim`, `italic`, `underline`, `reversed`, `crossedOut`, `slowBlink`,
  `rapidBlink`, `hidden`) it dropped -- so a test can assert a selection
  highlight, a bold header or an italic preview tab actually painted, not
  just that its text is somewhere on screen (#3701).
- The test harness (`@quadraui/node/testing`) makes a `ShellApp`'s activity
  bar addressable: `QuiApp.activityBarWire()` and
  `QuiApp.activityBarItemRect(id)` back a new `activity_bar`/`activity_item`
  region in `Harness`'s widget tree, so `find`/`findAll({ id: "panel:..." })`
  or `{ role: "activity_item", text: "..." }` locates a panel's row by its
  own id, tooltip or title and reads its active/keyboard-selected state --
  previously only the bar's single-cell glyph was reachable, through
  `clickText`. `Harness.clickPanel(id)` switches to a panel through the
  same real click round trip every other click helper uses (#3750).
- `SplitTree(root, options)`, `SplitTreeLeaf(content)` and
  `SplitTreeSplit(first, second, options)`: the app-layer constructor for
  an N-pane `split_tree` wire node, built from a recursive spec (a leaf
  pane or a nested split), matching `quadraui.app`'s own `SplitTree` (#3688).
  `SplitTree`'s and `Split`'s `onResize` now also fire, through the shared
  `SplitDividerDragged` event -- `Split` had no `onResize` option at all
  before this.
- `QuiAppActions.clipboardReadText()`, `clipboardReadPrimarySelection()` and
  `clipboardReadImage()`: the read-side counterparts of the existing
  `clipboardWriteText()`, applied immediately like it rather than queued,
  so a registered handler (e.g. an Edit > Paste menu action) can read the
  system clipboard without the native-borrow error calling `QuiApp`'s own
  clipboard methods directly from inside a handler raises (#3931).
- `ShellOptions.config` (`@quadraui/node/app`) is typed as
  `ShellConfigDescriptor` instead of `Record<string, unknown>`, so a typo'd
  or misspelt field is a compile error instead of a runtime one. `TabSpec`
  (returned by `Tab(...)`) and `progress` (the sanctioned wake for an
  out-of-band state change such as a poller) are now exported from
  `@quadraui/node/app` itself, not only from the deep `@quadraui/node/app/runtime`
  path (#3752).

### Fixed

- The test harness's `Widget.rows`/`rowTexts`/`row()` now work on a
  `tree_table_controller` (`TreeTable`'s hierarchical form): they flatten its
  `nodes` into the expanded node's visible children, the same shape every
  other row-bearing widget already gives, instead of throwing "has no
  rows". `selectedRow` also resolves a `tree_table_controller`'s
  `selected_id` directly, and subtracts a windowed table/list's
  `items_window.start` from `selected_idx`/the engine's tracked selection
  before indexing into the loaded slice, instead of reading past it
  (#3702).
- The shell config's `title` is no longer silently inert on the TUI
  backend: with `has_title_bar: true` and no `titleBarView`, the title
  bar band now shows `title` by default instead of staying blank. A
  `titleBarView` still paints over it exactly as before (#3749).
- `app.actions.showOverlay("popover"/"layout_dialog", ...)` with a
  malformed `float`/`dialog`/`content` descriptor (a missing required
  field, a wrong type, an unknown key) now raises `InvalidDescriptorError`
  from the `showOverlay` call itself, instead of only once a later,
  unrelated `step()` applies the queued action and raises
  `DecodeFailedError` (#3699).
- The test harness's `Tab.title` now also reads a raw `tab_bar` leaf's
  `label` field, falling back to it when `title` is absent, instead of
  always returning an empty string for a `TabItem` wire entry (#3703).

## [0.26.0] - 2026-12-28
### Added

- `QuiApp.actions()`'s handle gains `viewport()`, mirroring `QuiApp.viewport()` for use from inside a registered handler/tick callback, which can't call `QuiApp.viewport()` directly (it needs this app's own `&mut self`, already held for the whole dispatch). It stays correct through a live `startTui`/`startNative` session, not just a headless `step()`-driven app (#3697).
- `app.viewport()` called from a handler now raises the same friendly `ReentrantCallError` naming `actions()` every other restricted method already does, instead of napi-rs's own generic native-borrow rejection (#3697).
- `markdownToStyled(markdown, theme?)`: renders markdown into a `StyledText` object through the library's own `render_markdown_to_styled` adapter (headings, bold/italic, inline code, bullet/numbered lists and fenced code blocks), the same shape `ChatModel.pushTurn` accepts as a turn's `text` -- so an AI chat reply can keep its markdown formatting in the transcript instead of falling back to plain text (#3738).
- `LayoutOptions` gains `style`/`class`: every `app/nodes.ts` node constructor (`Button`, `Column`, `Row`, ...) now accepts the wire's own `"style"` override (a `StyleValue`, keyed by the same snake_case `Theme`/`Style` tokens the wire uses) and `"class"` list (one or more names registered with `App.defineStyle`), carried through as the built wire record's own `style`/`class` sibling keys next to its `size`/`min`/`max`. `Tree` takes the override as `styleOverride`, since its `style` is already the tree's own `TreeStyle` (#3919).

### Fixed

- A `confirm`/`alert` opened over a `showDialog` dialog now stacks on top of it instead of silently closing it: answering the confirm returns to the dialog, with its content, its close callback and `closeDialog()` still working. The same holds for the raw `message_dialog`, `form_dialog` and `layout_dialog` overlays (#3693).
- A context menu opened over a popover, completions list or rich-text popup paints on top of it and takes input first, instead of being hidden underneath (#3693).
- `CodeEditorHandle`/`Document` gain `lineNumbers()`/`setLineNumbers()` and a `lineNumbers` constructor/`CodeEditor` option (default `true`), matching `quadraui-py`'s `Document(line_numbers=)` -- the gutter is now toggleable from Node the same way. `Document.setViewportSize(rows, cols)` and `CodeEditor`'s `size` option tell the session its real rendered viewport so scroll-to-cursor and wrap use the host's actual layout instead of the view's pre-layout default. `handleEvent`'s result also carries `editsComplete`: `false` means a key produced more edits than the session's buffer keeps, so `edits` is missing its oldest entries and a caller applying them incrementally should re-fetch `text()` instead.

### Changed

- `CodeEditorHandle.handleEvent` takes an optional second `includeText` argument (default `true`): `false` carries the key's own `edits` (`{op: "insert"|"delete", ...}`) and the document's new `version` instead of fetching the whole document into `text` on every call, so typing in a very large document no longer marshals it per keystroke. `Document.handleKey` now passes `includeText: false` when no `onChange` handler is registered. `CodeEditorHandle`'s implementation moved to `quadraui-binding-core`, shared with `quadraui-py`; its behaviour is unchanged for an existing `onChange`/`getText()` caller.

### Fixed

- `Document.setText` no longer leaves its whole-document delete-then-insert in the session's last-edits buffer for the next `handleEvent` call to report ahead of that key's own edit.
- `harness.widgets()`/`find()`/`findAll()` no longer drop a node (and its whole subtree) just because its wire record carries a `justify`/`align`/`style`/`class`/`wrap` sibling key alongside its role key -- a `Button`/`TextDisplay` given `valign` or `padding`, or any node with a `style`/`class` override, is listed and findable like any other (#3918).
- `Widget.click()`/`ToolbarButton.click()` now click a button/toolbar item through its own painted rect (`qui.widgetRect`/`qui.toolbarButtonRect`, reading the engine's painted-layout record), instead of `harness.clickText(label)` finding the first place that text appears on screen -- a label that is also a substring of other text above the button (a heading repeating it, say) no longer mislands the click. `harness.clickText` is unchanged for a caller that means "this text" (#3920).

## [0.25.0] - 2026-12-26
### Added

- `@quadraui/node/app`: `Text`/`TextDisplay` take `padding` (a number, `{ x, y }` or per-edge, in the same portable pixels as `Column`'s) and `valign` (`"Top"`/`"Center"`/`"Bottom"`, typed `TextVAlign`) to inset a label and centre it in a taller slot without space characters; `ComboBox` takes `paddingX` to inset its value from the field edge (#3838).
- `Button` takes `height` (fixed pixel height, independent of a taller `Row`'s cross-axis slot), `valign` (`"Top"`/`"Center"`/`"Bottom"`) and `padding`, so an icon-only button stays a compact pill centred in a taller row instead of stretching to the row's own height (#3839).
- `List` and `Tree` take a `window`/`onRowsRequested` option, the same virtualised-collection protocol `Table`/`TreeTable` already follow: `items`/`rows` is the loaded slice `start..` of `total` real items, and the widget asks for more through `onRowsRequested(start, count)` once the loaded slice no longer covers the scroll position (#3670).
- `TreeTable`'s `nodes` can window a single branch's own `children` too: a node's `children_window` (`{ start, total }`) says `children` is the loaded slice `start..` of `total` real children, and the widget asks for more of that one branch through `onChildrenWindowRequested(id, start, count)` -- so a grouped layout's one expanded section with thousands of rows costs no more to send or flatten than the loaded slice itself, instead of every descendant crossing into the wire payload on every frame (#3822).
- `@quadraui/node/testing`: `Harness.clickAt(x, y, { button, clicks, modifiers })` clicks a cell with any mouse button, as a single or double click, and `clickText` takes the same options. New wrappers: `rightClickAt`, `middleClickAt`, `doubleClickAt`, `rightClickText` and `doubleClickText`. A double-click is sent the way a backend reports one: a press and release, then a `DoubleClick` and its release (#3704).
- `Harness.resize(width, height)` and `App.resize(width, height)` resize the headless cell grid and reflow, so a live-resize layout is testable black-box through the documented API instead of booting a fresh app per size (#3705).

- `npm run build:native`/`npm run build:native:debug`: builds the addon with this platform's own native-window feature (`macos` on macOS, `win` on Windows) instead of the headless/TUI-only addon `npm run build`/`build:debug` produce by default. Anything after `--` is forwarded to `napi build`, e.g. `npm run build:native -- --features gtk-ext` on Linux once `libgtk-4-dev` is installed (#3747).
- `RunHandle` (returned by `run()`, `App.runTui`, `App.runNative`) now carries `done: Promise<void>`, resolving once the run loop has stopped -- whether by `stop()` or by `step()` reporting the app already exited -- so a timer, poll loop or server an app owns can `await handle.done` to clean up instead of having to `unref()` every such handle up front (#3748).

- `Tabs()` forwards `scrollOffset`, `focusedIndex`, `chrome` and `showTabClose` onto the `"tabs"` layout wire node, which now accepts a `"chrome"` key (decoded into `TabBar::chrome`, the same slot a standalone `tab_bar` leaf fills) -- an app no longer has to drop to a raw `tab_bar` leaf to request an active-tab frame, a keyboard-focus ring or a scroll position on a `Tabs` strip (#3680).

### Fixed

- A context menu dismissed by an outside click now reports only `ContextMenuDismissed`, matching Escape -- it no longer also emits a stray `{ Palette: ["qui-context-menu", "Closed"] }`, which reached apps that use a real palette with its own id (#3694).
- `Column`/`Row` accept `null`/`undefined` items again, matching `Renderable`'s documented type: `Column([cond ? Text("x") : null])` no longer throws `TypeMismatchError: children[0] must be an object` -- the two constructors now drop a walked array's `null`/`undefined` slots before building the wire instead of forwarding them as-is (#3674).
- `startNative`'s `NoNativeBackendError` on a from-source build with no native feature now names the exact feature and command to fix it on macOS/Windows (`npm run build:native`, or `--features macos`/`--features win` directly) instead of a generic "built with the gtk, macos, or win feature" message (#3747).

## [0.24.0] - 2026-12-23
### Added

- `App.showDialog` takes `width` and `height` options (the dialog box's width and its content slot's height, in host units), matching `quadraui-py`'s `App.show_dialog`. Give both or neither; one alone throws a `RangeError`. Without them the content slot keeps its default of a third of the viewport's height, which clips a tall form and hides its footer buttons.
- `Table`, `List` and `Tree` take `scrollOffset`/`scrollPx` options (forwarded to `DataTable`/`ListView`/`TreeView`'s own wire fields of the same name) and an `onScroll(scrollOffset)` callback, so an app can pin a widget's scroll position from its own state and restore it across a remount -- `Table`/`Tree` map it from their own `ScrollChanged` event, `List` from the generic `ScrollOffsetChanged` every uncontrolled scroll gesture already reported with no typed callback to claim it. Previously `scrollOffset` was readable only through `widgetState(id).scrollOffset`, with no way to set it or be told it changed.
- `RadioField` and `NumberField` form-field node constructors in `@quadraui/node/app`: typed counterparts of `FieldKind::RadioGroup`/`FieldKind::NumberInput`, with `onChange` mapped from `FormEvent::RadioChanged`/`NumberChanged`. Previously reachable only by hand-building the `RadioGroup`/`NumberInput` wire dicts directly, and their events read raw off `AppOptions.onEvent`.
- `CommandCenter`, `Palette`, `Terminal`, `Chart`, `DiffView` and `Progress` node constructors in `@quadraui/node/app`: typed counterparts of `CommandCenter`/`Palette`/`Terminal`/`Chart`/`DiffView`/`ProgressBar`, with `on*` options for each widget's real events (`onBack`/`onForward`/`onSearch` for `CommandCenterActivated`; `onQueryChange`/`onSelect`/`onConfirm`/`onToggleExpand`/`onClose`/`onKey` for `PaletteEvent`; `onSelectStart`/`onSelectExtend`/`onSelectEnd`/`onScroll` for `TerminalEvent`; `onHover`/`onClick`/`onPointClick`/`onLegendClick` for `ChartEvent`; `onScroll`/`onPaneFocus` for `DiffViewEvent`). `Progress` has none -- `ProgressBar` is `non_interactive!`. Previously reachable only by hand-building a wire leaf object directly.

## [0.23.0] - 2026-12-21
## [0.22.0] - 2026-12-20
## [0.21.0] - 2026-12-19
### Added

- `Document(text, keymap, language)` and `CodeEditor(doc, { ..., language })` now attach real tree-sitter highlighting (`quadraui_syntax`) instead of accepting and ignoring the argument: `Document.getLanguage`/`setLanguage` read and swap it directly, and `CodeEditor`'s `language` option swaps it declaratively on render, the same way its `keymap` option already does. An unknown language throws rather than silently painting plain text. The native addon now links every grammar `quadraui-syntax`'s default features ship (~20 languages), growing its binary size accordingly; there is no feature to opt into a smaller grammar set yet (#3488).
- `Chat(model, options)` node and `ChatModel`: the chat panel (status strip, transcript, multi-line composer with Send/Stop) as a node. A chat paints exactly the fields it is sent, so `ChatModel` holds them and stores each write-back event (typing, scroll, focus, folded turns) through the library's own `Chat::apply`, exposed as `chatApply`; the app handles `onSubmit`/`onStop`/`onCancel`/`onKey`/`onTurnClick`/`onChange`. The wire schema now has a `chat` descriptor.

- `ToolbarStrip()`: a standalone toolbar node that routes its clicks to `onClick(id, isActive)`, `onGroupSelect(group, id)`, `onMenu(id)` and `onOverflow(id)`, and takes `orientation`, `overflow`, `itemGap`, `focusedIndex` and `bg`. The existing `Toolbar()` helper is unchanged (it only feeds `SidebarPanel`'s `toolbar` slot). The test harness's `toolbar.buttons` now lists the buttons inside a group (#3482).

- `Table()` takes `rowHeight` and `cellPaddingX`, which set the `DataTable`'s row pitch (pixels; no effect on a terminal) and the horizontal padding inside every cell (pixels, or whole cells on a terminal) (#3377).

- A `defineWidget` component's `onEvent` now receives raw `{ Pointer: { phase: "Down" | "Move" | "Up", button, x, y, mods } }` and `{ Wheel: { dx, dy, x, y, mods } }` events, with `x`/`y` local to the widget. Returning `true` from a `Down` starts a drag: the widget then gets the moves and the release even outside its bounds. A consumed wheel turn does not reach what is behind the widget. The test harness gains `dragAt` and `scrollAt` (#3423).

- `ShellApp` gains `shell: { titleBarView, statusBarView }` (trees painted into the title and status bars) and an `app.shell` control (`showPanel`, `showBottomTab`, `toggleSidebar`, `setSidebarVisible`, `toggleBottomPanel`, `setBottomPanelVisible`) that changes the shell from any callback. `QuiApp` gains `setTitleBarRender`, `setStatusBarRender` and `shellControl` (#3476).
- `ShellApp` (`@quadraui/node/app`): an `App` wrapped in shell chrome (activity bar, sidebar, optional tabbed bottom panel). `view()` paints into the main content; `shell: { config, sidebarView, bottomPanelView, onShellEvent, onBottomPanelEvent }` supplies the chrome and the other regions' node trees. `QuiApp` takes an optional shell config and gains `setSidebarRender`, `setBottomPanelRender`, `setOnShellEvent` and `setOnBottomPanelEvent` (#3424).

## [0.20.0] - 2026-12-14
## [0.19.0] - 2026-12-13
### Added

- `QuiAppActions.showFileOpenDialog`/`showFileSaveDialog`/`showFolderDialog`, the deferred-queue twins of `QuiApp`'s own direct file/folder dialog methods, for use from inside a registered handler/tick callback -- same calling convention as `openPath`/`revealInFileManager`/`moveToTrash`/`restoreFromTrash`, plus a callback argument the dialog's resolved path (or `null` on cancel) is handed to once it opens, right after the current dispatch returns (#3239).

### Changed

- `Table` and `TreeTable`'s `onColumnResized` option now receives `(col, overrides)` instead of `(col, width)`: `overrides` is the complete `columnOverrides`-shaped list produced by the divider drag (the dragged column and the neighbor it traded space with), not just the dragged column's new width. Pass `overrides` straight back as `columnOverrides` (for `Table`) or apply every non-`null` entry to that column's `ColumnDescriptor.width` (for `TreeTable`) (#3390).

## [0.18.0] - 2026-12-10
## [0.17.0] - 2026-12-09
### Added

- `TreeTable(columns, nodes, options)` takes `selectedIds`, `selectionMode`, `striped` and `window` (an `ItemsWindow`), plus `onSelection(ids)` (`SelectionSet`), `onContextMenu(id, position)` (`ContextMenuRequested`), `onColumnResized(col, width)` (`ColumnResized`) and `onRowsRequested(start, count)` (`RowsRequested`) options -- the same `DataTable`-shaped fields and callbacks `Table` already exposes (#3295).

## [0.16.0] - 2026-12-08
### Added

- `MenuBar(menus, options)`, built from `Menu(label, items, options)`, `MenuItem(label, options)` and `MenuSeparator()` instead of a raw `menu_bar` wire object (#3091). `onActivate(itemId)` fires from either the native menu install's own `UiEvent::MenuActivated` or the in-window dropdown's -- one callback covers both. `App` keeps the dropdown's own open/focus state across renders itself, per bar id, so `view()` never has to pattern-match `UiEvent::AppMenu`'s `Changed` payload by hand the way a raw `menu_bar` object still requires.

## [0.15.0] - 2026-12-03
### Added

- `IconGrid(items, options)`, with `onSelect`, `onActivate` and `onContextMenu(idx, position)` options -- the app-layer node over `IconGrid` (#3202).

## [0.14.0] - 2026-12-02
### Added

- The `Table` app-layer node takes every `DataTable` field: `selected`, `sort` (`[col, ascending]`, exported as `TableSort`), `hasFocus`, `striped`, `bordered`, `columnOverrides`, `footer` and `window` (an `ItemsWindow`), plus `onSort(col, ascending)`, `onColumnResized(col, width)` and `onRowsRequested(start, count)` (`RowsRequested`) callbacks (#3087).

## [0.13.1] - 2026-11-30

### Fixed
- Rebuilt on `quadraui` 0.13.1: a focused `TextInput`/`PasswordInput` field
  inside a `Form` now moves focus on `Up`/`Down` and forwards the key to
  `onEvent` as a plain `KeyPressed` once there is no further field, instead
  of swallowing it (quadraui#3185).
- Documented that `Editor` leaves every key unconsumed, so an app can build
  a typed, syntax-highlighted buffer from `Editor` + `onEvent` +
  `App._focusedId` (quadraui#3183).

## [0.13.0] - 2026-11-30
### Added

- `QuiApp.setFocus(id)` moves keyboard focus to the widget `id` names,
  returning whether it actually changed anything, mirroring
  `QuiApp.setCursor`'s own shape; `QuiAppActions.setFocus(id)` queues the
  same move from inside an event/tick callback, the same way as every
  other `QuiAppActions` method. The deferred one is the live-session-safe
  way for application code to move focus during a `startTui`/
  `startNative` session: the direct `QuiApp.setFocus` raises
  `LiveRunnerActiveError` once one is running, same as `QuiApp.pushEvent`
  (#3173).
- The Linux addon (`@quadraui/node-linux-x64-gnu`) ships a second,
  GTK-enabled build alongside its existing GTK-free one: `startNative`
  opens a real GTK 4 window on a host with GTK 4.10 or newer, and the
  loader falls back to the GTK-free addon (headless/`startTui` only,
  `startNative` raises `NoNativeBackendError` naming GTK 4.10) on a host
  missing `libgtk-4.so.1` or running an older GTK (#3143).

### Added
- App layer: `CellGrid(cells, options)` and `Editor(text, options)` node
  builders, exported from `@quadraui/node/app` with their option types.
  `CellGrid` reports navigation and inline-edit start/change/commit/cancel
  through `onNavigate`/`onEditStart`/`onEditChange`/`onEditCommit`/
  `onEditCancel` (plus `onCellsRequested`, `onCursorMove`, `onEditRequest`);
  its cursor, selection and edit are app state passed back as options.
  `Editor` paints `text` with a line-number gutter, takes per-line
  `highlights` spans, and reports `onPointer`/`onScrollbar`/`onWheel`.

### Fixed
- `step()`/`run(n)` now dispatch every event queued by
  `pushEvent`/`pushKeyEvent`, in order, before they return, instead of
  only the oldest one — a queued burst used to sit stranded behind later
  `step()` calls, or get dropped outright if none came (#3167).
- A live TUI session (`startTui`) now re-renders between events when a
  single terminal read hands back more than one (fast typing, a paste,
  key repeat), so each key is applied to the result of the one before it
  instead of all of them editing the same stale value — three key
  presses used to land as one (#3167).

## [0.12.0] - 2026-11-28
### Added

- The Linux addon (`@quadraui/node-linux-x64-gnu`) needs glibc 2.17 or
  newer: it is linked against a glibc 2.17 sysroot, the same floor as the
  `manylinux_2_17` Python wheel, so it installs on Debian 12, Ubuntu 22.04
  and RHEL 9 as well as current distributions. The release workflow's
  Linux build fails if the addon ever needs a newer glibc symbol (#3115).
- `App.quit()` ends the run from any callback or from top-level code; the
  step that ran it, or the next one, returns `false`, and a `runTui()`/
  `runNative()` loop restores the terminal or closes the window and stops
  (#3107).
- Default quit keys on `App`: Ctrl-C unless a focused text field takes it,
  and `q`/Escape when no focused widget consumed the key. `onEvent` sees
  the key first and keeps the app running by returning `true`;
  `quitKeys: false` turns all three off (#3107).
- `new App({ view })`: the size is optional and defaults to 80x24; it only
  sizes a headless run (#3107).
- `Text(text, options)` and the `<text>` JSX intrinsic (`<text>Count:
  {n}</text>`): one unstyled `TextDisplay` line per line of text, sized to
  its content by default (#3107).
- Per-child `size`, `min` and `max` options (and JSX props) on every
  app-layer node except `Slider`: `size` is a number (portable pixels; a
  TUI cell is 8x16), `"N%"`, `"Nfr"`, `"content"` or a raw wire
  `SectionSize`, and sets how much of its parent `Column`/`Row` the node
  takes. New exported types `LayoutOptions` and `SizeSpec` (#3107).
- `scripts/pack_smoke.ts` (`npm run smoke:pack`) packs `@quadraui/node` and
  its three platform packages, installs the root and this host's platform
  tarball into a clean project, and from that `node_modules` `require()`s
  and `import`s every entry point, type-checks a typed `@quadraui/node/app`
  consumer under `tsc --strict --module node16`, and runs the hero counter
  compiled by `tsc` headless and in a live TUI (#3079). CI runs it on every
  push, and the release workflow runs it on Linux, macOS and Windows before
  publishing.
- Multi-select reaches the app (#2551). `data_table` descriptors take
  `selection_mode` (`"Single"`/`"Multi"`) and `selected_indices`; in
  `"Multi"`, Ctrl/Cmd-click, Shift-click, Shift+Up/Down, Ctrl/Cmd+A and
  Ctrl+Space/Insert emit `DataTable.SelectionSet{indices}` and the set
  paints back from `selected_indices`. A `list` emits
  `List.SelectionSet{indices}` for Ctrl/Cmd/Shift clicks, Ctrl/Cmd+A and
  Ctrl+Space/Insert, and a `"Multi"` `tree` emits `Tree.SelectionSet{paths}`
  for Ctrl/Cmd/Shift clicks. App layer: `Table(cols, rows, { selectionMode,
  selectedIndices, onSelection, onContextMenu, onClick })`,
  `List(items, { onSelection, onContextMenu, onClick })` and
  `Tree(rows, { onSelection, onContextMenu })`.
- `TextDisplay(lines, { showScrollbar: true })` paints a scrollbar and makes
  the pane a Tab stop the keyboard can scroll (#3108). Wire descriptors
  gain `Palette.show_mode_badge` (default true; false hides the `[L]`/`[I]`
  badge) and `FindReplacePanel.hidden_toggles` (toggles the panel does not
  offer: no paint, no click, no Alt shortcut) (#3082). A `cell_grid` leaf
  scrolls under the mouse wheel, and while a cell is being edited a click
  on it places the caret and a drag selects (#3082).

- `QuiAppActions.showOverlay(kind, descriptor, anchor)`/
  `.dismissOverlay(id)` -- the same nine `kind`s and anchor semantics as
  `QuiApp.showOverlay`/`QuiApp.dismissOverlay`, callable from inside a
  registered handler (where the `QuiApp` methods themselves raise
  `ReentrantCallError`). `App.confirm`/`App.alert` now queue through
  `showOverlay("message_dialog", ...)` instead of `showMessageDialog`.

- A `"cell_grid"` leaf's navigation/editing/virtualisation outcomes reach
  the registered handler as an ordinary `UiEvent` variant,
  `{"CellGrid": [id, event]}`, rather than the earlier
  `{"CellGridController": [id, event]}` shape: `CellGrid` carries no
  state of its own across frames, so the handler must apply
  `Navigated`/`CellEditStarted`/`CellEditChanged`/`CellEditCommitted`/
  `CellEditCancelled` back onto its own render state before the next
  frame. `CellsRequested` (the two-axis-virtualisation window request)
  still needs no new host call to answer -- re-render with that
  `"cell_grid"` leaf's `cells`/`loaded_row_start`/`loaded_col_start`
  covering the named block, same as any other leaf's per-frame data.
- A `"grid"` layout node: `{grid: {columns: [...], rows: [...], cells:
  [...]}}` lays its cells out row-major across two independent track
  lists, each track one of `{Fixed: px}`/`{Percent: 0.0-1.0}`/`{Weight:
  fr}`/`{Content: px}` (`GridTrack` in `wire.d.ts`), resolved through the
  same `Fixed`/`Content` -> `Percent` -> `Weight` pass order a row/column
  child's `size` key already uses. Takes the usual `padding`/`margin`
  siblings (no `gap`: a grid's tracks carry no gutter). More `cells` than
  `columns x rows` has room for is a decode error rather than a silently
  dropped tile. `wire.d.ts` carries the generated
  `GridTrack`/`LayoutGridPayload`/`LayoutGridNode` types.
- A `"toolbar"` extra's object may now set `overflow` (`"Clip"`/`"Wrap"`/
  `"Menu"`) and `overflow_priorities` (a `{id, priority}[]` list) to opt
  into `ToolbarOverflow`'s wrap/menu-with-drop-priority layouts instead of
  today's Clip-only behaviour. Both keys are optional; a `"toolbar"`
  object with neither renders exactly as before.
- A click on a `"tree_table"` extra's branch-row chevron now resolves to a
  typed `{TreeTable: [id, {ToggleExpanded: {path, expand}}]}` event
  instead of only a raw `MouseDown`; a click elsewhere in the row body
  still falls back to the raw `MouseDown`.
- A `"style"` object (inline on a node, or passed to `defineStyle`) now
  accepts `font_family`/`font_size`/`font_weight` (a string, a number,
  and `"normal"`/`"bold"` respectively) and `hover`/`pressed`/`focus` --
  each a nested `StyleValue` applied over the override's own base tokens
  while the node is in that interaction state. A state branch may itself
  carry colour/metric/font tokens but may not nest a further
  `hover`/`pressed`/`focus` branch. `wire.d.ts`'s `StyleValue` carries the
  six new keys.
- `App.confirm(title, body, buttons, severity?)` and `App.alert(title,
  body, options?)`: queue an in-canvas dialog through `App.actions`
  (never the direct, mid-dispatch-unsafe `QuiApp.showMessageDialog`) and
  resolve a `Promise<string>` with whichever button's id the user picked
  -- a click, or Enter/Escape activating the `is_default`/`is_cancel`
  button. `App.actions` is now typed as `QuiAppActions` (exported from
  both `js/index.ts` and `js/index.d.ts`) instead of `unknown`, so no
  `as any` cast is needed to call a method on it.
- `List(items, options)` (and the `<list>` JSX intrinsic): a typed node for
  a `ListView` leaf, routing `SelectionChanged` to `onSelect` and
  either `ItemDoubleClicked` or `ItemActivated` to `onActivate` -- no raw
  wire object or `"List"` branch in `onEvent` needed to build a selectable
  list.
- `Form(fields, options)` (and the `<form>` JSX intrinsic) plus
  `TextInputField`/`DropdownField`/`ToggleField`/`SliderField`/
  `PasswordField`/`TextAreaField`: typed `FormField` builders,
  each with its own `onChange` (and `onSubmit` where the field supports a
  commit) registered under that field's own resolved id, so a detail form
  needs no raw wire object and no `"Form"` branch in `onEvent`.
- `Checkbox`/`Slider`/`Select`/`Password`/`TextArea` (and their matching
  `<checkbox>`/`<slider>`/`<select>`/`<password>`/`<textarea>` JSX
  intrinsics): standalone leaf siblings of the `Form` field kinds above,
  for the same wire kinds used outside a `Form`.
- `README.md` now documents install (npm vs. from source), build and run
  steps, the CommonJS-vs-ESM `.ts`/`require` constraint the examples and
  tests rely on, and this `CHANGELOG.md` itself.
- `defineWidget({measure, paint, onEvent, a11y})` (`js/app/widget.ts`) and
  the `<widget>` JSX intrinsic: script-authored widgets with their own
  measure/paint/hit-testing/keyboard handling and accessibility, built on
  `quadraui-binding-core`'s generic `ScriptedPrimitive`/`ScriptWidget`
  seam. Typed props flow through the same `.d.ts` generation as any other
  node; local state uses the same keyed-state mechanism `Component` does.
  `js/testing.ts`'s `Widget.press()` now drives a focused scripted
  widget's own key handling directly. See `examples/rating.ts` for a
  runnable 5-star rating control.

- New leaf kinds: `"icon_grid"` (a grid of icon-and-label tiles; a tab
  stop that reports no events of its own), `"context_menu"` (the
  context menu as an inline leaf), `"text_field"` (a single-line field
  that commits on Enter), `"tree_table"`, `"tree_table_controller"`,
  `"cell_grid"` and `"scripted_widget"`. `WidgetKind` in `wire.d.ts`
  lists every leaf kind the decoder accepts.
- New `UiEvent` tags for the widgets that now report their own events:
  `{ SwitchToggled: { widget, value } }`,
  `{ RadioGroupSelectionChanged: { widget, index } }`,
  `{ ButtonActivated: { widget } }`,
  `{ CommandCenterActivated: { widget, target } }` (`target` is
  `"Back"`, `"Forward"` or `"Search"`),
  `{ ScrollbarMoved: { widget, fraction } }` (a fraction of the thumb's
  travel), and the widget-wrapped `[id, event]` tags `AppMenu`, `Board`,
  `Canvas`, `CellGrid`, `DiffView`, `Editor`, `FindReplace`,
  `MessageList`, `Minimap`, `MultiSectionView`, `PipelineView`,
  `ScrollView`, `ShellView` (from `runShell`'s chrome), `TreeTable` and
  `TreeTableController`. `wire.d.ts`'s `UiEvent` also names the Rust
  runtime's `BottomPanel`, `Chat`, `DualModePalette`, `HelpOverlay`,
  `PathPicker`, `Sidebar`, `TabGroup` and `Workspace` tags, which no
  binding leaf emits.
- New variants on existing widget events: `Tree` gains `RowActivated`
  (Enter on the selected row), `ScrollChanged` and
  `ContextMenuRequested` (a right-click on a row); `DataTable` gains
  `ScrollChanged`, `ColumnFocused` (Left/Right move a column cursor) and
  `ContextMenuRequested`; `Chart` gains `DataPointHovered`; `Toolbar`
  gains `GroupSelected`, `FieldChanged`, `FieldCommitted`,
  `FieldCleared`, `MenuRequested` and `OverflowRequested`; `Form` gains
  `DateFocusMoved` and `DateOpenChanged`.
- New descriptor keys, all optional:
  - `"tab_bar"`: `chrome`, `icons` and `glyphs` (the active-tab chrome,
    per-tab icons and close/dirty glyph overrides).
  - `"context_menu"`: `glyphs`, `{ checked: icon, submenu_arrow: icon }`,
    the check mark and submenu arrow the menu paints. A nested submenu
    uses the root menu's set.
  - `"toolbar"`: `orientation`, `valign` and
    `pin_trailing_overflow_to_origin`, beside `overflow`/
    `overflow_priorities`; a toolbar item may be a `Group` (a bordered
    cluster of actions; an `exclusive` group reports `GroupSelected`), a
    `Field` (an embedded search box) or a `MenuButton`.
  - `"date_picker"`: `dropdown` (paint a one-row date field) and `open`
    (show its calendar as a popup; the picker asks with
    `DateOpenChanged`).
  - `"chart"`: `hovered_point` and `crosshair_x`. `"canvas"`: `regions`
    (named hit-testable areas, reported as `{ Canvas: [id, { RegionClicked
    | RegionDoubleClicked | RegionHovered: ... }] }`) and `focusable`.
  - `"list"` and `"data_table"`: `striped`; `"data_table"`: `glyphs`; a
    column width may be `{ Native: n }` (n cells on TUI, n pixels
    elsewhere). A tree's `style` takes `show_scrollbar` and `vim_keys`.
  - `"activity_bar"`: `style`. `"minimap"`: `scale` and `sizing`.
    `"editor"`: `paint_options`. `"command_line"`: `selection`.
    `"find_replace"`: `id`. `"float"` overlays: `transparent`.
  - Every leaf: `a11y`, `{ label, description, live }`, which
    binding-core decodes and records against the leaf's id as its
    accessibility override; and `draggable`/`drop_target`, which arm
    binding-core's drag gesture over the leaf. Neither binding delivers
    the drag-gesture events (`DragGestureWireEvent`) to its handler.
- A `"row"`/`"column"` node takes `wrap: true`: children that would
  overflow the main axis flow onto a new line, and each line resolves
  its own `justify`/`align`.
- A `"style"` object takes every `Theme` colour and `Style` metric under
  its own name (`StyleValue` lists them all), plus
  `status_bar_cell_gap`, `status_bar_cell_overflow` and
  `list_cell_overflow` (`"ellipsis"` or `"clip"`) for cell-grid status
  bars and lists.
- `AppOptions` takes `strict` and `onUnknownKey({ key, path })`, passed
  through to `QuiApp.setStrict`/`setOnUnknownKey`.
- The typed `App` layer stamps `wire_version` (`WIRE_VERSION`, exported
  from the app layer) on every tree its view renders, unless the view
  set one itself, so the native version check (`VersionMismatchError`)
  applies to a typed-layer tree too.
- Every `InvalidDescriptorError` subclass carries a `path` property, the
  decoder's location of the offending node (for example
  `"render › split#body › list#files"`).

### Changed

- `DecodeFailedError.code` is `"decode_failed"` instead of `"borrow"`
  (#2805), in both `js/index.ts` and the published `index.d.ts`. Code that
  compares `err.code` against `"borrow"` must use `"decode_failed"` or
  `instanceof DecodeFailedError` instead.

- Row/column and grid layout resolves through the core crate's one stack
  solver, `quadraui::layout::stack`, the same code a Rust app's layout
  uses, instead of a copy inside the binding; resolved geometry is
  unchanged (#2976).

- Every widget leaf -- `list`, `tree`, `data_table`, `text_display` and
  `tab_bar` included -- is a generic widget driven by its core widget's own
  state and input handling (#2977), with these visible changes:
  - A list, tree, table or text display keeps its own selection, scroll and
    (tree) expansion, and a windowed one asks for rows itself. A descriptor
    value wins only when it changed since the widget last saw it: an app
    that resends the same `scroll_offset`/`selected_idx` every frame leaves
    the widget uncontrolled, and one that sends a new value moves it.
    **Breaking:** before, any non-zero `scroll_offset` pinned the scroll.
    To pin a scroll now, keep it in the app and send each change as a new
    value.
  - **Breaking:** a click on a list item, tree row or table row is the widget's own
    event (`SelectionChanged`, `RowClicked`, `RowSelected`, ...), and a
    click on a tree row selects it. The raw `MouseDown`/`DoubleClick` with
    a per-kind `"hit"` (`tree_row`, `list_item`, `data_table_row`,
    `text_display_line`, ...) is gone: a pointer event on a widget carries
    `"hit": {"kind": "widget_body"}`, and so does an event a widget emits
    from a key. Match the `List`/`Tree`/`DataTable`/`TextDisplay` events
    instead of `hit.kind`.
  - **Breaking:** a focused tree's Up/Down/Home/End/PageUp/PageDown report `Tree
    SelectionChanged` (nothing for a windowed tree's unloaded row) instead
    of a tree-scoped `KeyPressed`; a table's Up/Down come from `DataTable`'s
    own key handling; a Ctrl/Shift click on a list reports `List
    SelectionSet`; the tree wheel reports `Tree ScrollChanged` instead of
    `ScrollOffsetChanged`. Handle those events where the app matched the
    `KeyPressed` or `ScrollOffsetChanged`.
  - A focused text display claims its own PageUp/PageDown/Home/End, so an
    enclosing `scroll` container no longer pages for them.
  - `widget_state(id)` answers for a widget painted this frame under its
    leaf id or its own descriptor id, from the state the widget keeps; a
    tree with branch rows reports `expanded` (`[]` when none is open). The
    returned keys are unchanged.
  - A `TabActivated`/`TabClosed`/`RowToggleExpand` the app dispatches for a
    painted tab bar or tree moves that widget's state as a click would, and
    a tree, list or table whose app moves its selection (`selected_path`,
    `selected_idx`) scrolls the new selection into view, windowed or not,
    unless the app sets a new `scroll_offset` that frame. A windowed tree's
    keyboard cursor moves to a new `selected_path` the app sends, and
    keeps to its row's path when the app re-flattens the rows around it.
  - A tab group's content pane follows the tab its strip activated, and a
    leaf hidden in an unselected tab or scrolled out of a `scroll`
    container keeps its widget state until it shows again.
  - The schema types `ListViewLeaf`, `TreeViewLeaf`, `DataTableLeaf`,
    `TextDisplayLeaf` and `RowsRequestedEvent` are gone from `wire.d.ts`
    (their descriptors carry `items_window`/`scroll_px` themselves, and
    `RowsRequested` is a `UiEvent`), as are the per-kind `HitDetail`
    variants; `RowsRequested`'s wire dict is unchanged.

- `RowsRequested` is now a core `UiEvent` variant, so the typed `UiEvent`
  union in `wire.d.ts` includes `{"RowsRequested": {"id", "start", "count"}}`
  — the same dict a windowed `list`/`tree`/`data_table`/`text_display`
  already delivered (#2977). `items_window` and `scroll_px` are typed
  fields of the `ListView`/`TreeView`/`DataTable`/`TextDisplay` descriptor
  types rather than leaf-only extra keys; the keys and their meaning are
  unchanged.

- A `text_display` leaf inside a layout tree registers its selectable text
  region under the descriptor's own `id`, so `TextSelectionChanged`'s
  `region` names the display rather than its tree-address id (#2977).
- **Breaking:** `Tree(rows, { onClick })` calls `onClick(path, button)`, matching `List`
  and `Table`'s `on_click(idx, button)`, so an app can tell a middle or
  back/forward row press from a left one; `onRowClick` is gone. Migrate
  with a callback that takes the button and ignores it, or acts only on
  `"Left"` (#3080).
- `h.find({ id: "form" }).focus()` in the test harness moves keyboard focus there (a pushed
  `FocusChanged` now moves it), so typed keys reach the form's first field
  instead of the last-clicked widget (#3080).
- The default quit keys are documented as they behave in all three
  languages: `q`/Escape quit unless the focused widget takes the key, and
  Ctrl-C quits unless a focused text field takes it (#3080).
- `App.stopLive()` called inside a callback quits the app (as
  `App.quit()`) instead of throwing a native borrow error (#3107).
- `AppOptions.onEvent` may return `boolean | void`; `true` keeps a default
  quit key from quitting (#3107).
- **Breaking:** every entry point is compiled to `dist/` with a generated
  `.d.ts` (#2801). `@quadraui/node/app`, `/app/*`, `/testing`,
  `/jsx-runtime` and `/jsx-dev-runtime` now load from `node_modules` with
  both `require()` and `import`, and TypeScript sees their real types: `App`,
  `Button` and the rest are no longer `any`, so a wrong argument fails
  `tsc`. The app layer and the root entry load one compiled module and
  share one set of error classes, so `instanceof QuadrauiError` holds across
  them. The `./js/*` export is removed, along with every export that named
  a `.ts` file; `@quadraui/node/wire` (types only) now points at
  `dist/wire.d.ts`. TypeScript consumers need `"module"`/`"moduleResolution"`
  `"node16"`, `"nodenext"` or `"bundler"` for the subpaths to resolve. The
  root tarball no longer carries a `.node` binary; the native addon comes
  from the platform package (or a local `npm run build` in a clone).
- Mouse events changed shape (#3074, #2555). `DoubleClick` carries a
  `button` (`{"DoubleClick": {"button": "Left", "position": ...}}`; a pushed
  `DoubleClick` must now name it), and only the left button folds, so two
  quick right-clicks are two context-menu requests. Two quick clicks on a
  `Button` call `onClick` twice. A right-click on a `DataTable`, `List` or
  `Tree` row emits `ContextMenuRequested{idx|path, position}` instead of a
  selection, and a middle or back/forward press emits
  `DataTable.RowClicked`/`List.ItemClicked{idx, button, modifiers}`;
  `Tree.RowClicked` gains `button`. A header or chevron reacts to the left
  button only.
- Focus renders the same as in Rust (#3108): a `TextDisplay` is not a Tab
  stop unless it shows a scrollbar; the TUI focus ring never covers a
  control's glyphs (a focused button keeps both brackets, underlined at its
  natural width, with accent-coloured brackets; a list's ring steps around
  its rows' text); and a `cell_grid` cursor on a cell filled close to the
  cursor colour paints inverse so it stays visible (#3082).

- A tab bar (the `"tab_bar"` leaf and slot, and a `"tabs"` node's strip)
  is a generic widget routed through the core `TabBar`'s own input
  handling (#2977), with these visible changes:
  - A press on a tab bar carries the `"widget_body"` hit detail; the
    `"tab_bar_tab"`, `"tab_bar_tab_close"`, `"tab_bar_scroll_left"`,
    `"tab_bar_scroll_right"` and `"tab_bar_right_segment"` hit details are
    gone.
  - Keyboard focus walks: each Left/Right moves on from the tab the last
    press reached (before, a bare tab bar started from tab 0 on every
    press), and Enter/Space activate it. While the bar has not moved focus
    yet, a `"tabs"` node's `focused_index` is the starting tab.
  - A key the bar has no use for still reaches the handler once, as the
    bar's `TabBar` `KeyPressed` event and not also as the raw `KeyPressed`.
  - A double-click on a tab reaches the handler as the raw `DoubleClick`
    (before, a second `TabActivated`).

- The four text-entry leaf kinds, `"text_input"`, `"text_field"`,
  `"password"` and `"textarea"`, are the core widgets painted and edited
  through their own state (#2977/#2978), with these visible changes:
  - `"text_input"` is the multi-line core `TextInput`: Enter inserts a line
    break (a `TextInputChanged` with the `\n`) instead of reporting
    `TextInputCommitted`. Use `"text_field"` or `"password"` for a field that
    commits on Enter.
  - A key that only moves the caret or the selection (arrows, Home/End,
    Shift-selection, Ctrl/Cmd+A) is claimed by a focused `"text_input"`,
    and no longer reaches the handler as a raw `KeyPressed`.
  - `"text_field"` now edits: typing, paste, click-to-caret, the clear
    button and Enter (a `TextInputCommitted`) all work, where it used to paint only.
  - `"textarea"` with no `"cursor"` edits from the end of its value
    (it used to start at column 0), and a click on a `"textarea"` or
    `"password"` leaf focuses it without moving the caret. Both now answer
    Ctrl/Cmd+A (select all) and Ctrl/Cmd+C/X (copy and cut, as
    `TextCopied`; a password swallows them), which used to pass through.
  - `"password"` accepts a `"placeholder"`, and a `"textarea"`'s
    `"placeholder"` is a string, no longer nullable; `wire.d.ts` follows.
  - A `"text_input"` leaf's natural height counts its border rows, so
    under a non-`stretch` `align` it sizes to the box it paints.
- `TextArea(value, { placeholder: null })` omits the placeholder
  instead of sending `null`.

- A `"menu_bar"` leaf is the whole application menu (`AppMenu`). A click
  or key that opens a menu or moves a highlight reports
  `{ AppMenu: [id, { Changed: view }] }`. An object that leaves every view
  key out (`open_item`, `focused_item`, `dropdown_selected`,
  `submenu_path`, `submenu_selected`) is uncontrolled: the menu keeps its
  own view, so it opens and closes with no app code, as before. An app
  that merges each `Changed` view back into the `menu_bar` object it
  renders next controls the view instead. An activation
  still reports `{ MenuActivated: itemId }`, now after the `Changed` view
  that closes the menu and with the `hit: { kind: "widget_body" }` every
  generic leaf's event carries. The dropdown is a popup routed to the
  menu: a press on a row activates it, and a press elsewhere or Escape
  closes the menu (as a `Changed` view). The bar is a focus stop, and its
  Alt mnemonics and arrow keys reach it while it holds focus, not
  globally. While a dialog is open the dropdown is hidden and takes no
  input; it is no longer closed by opening the dialog. `wire.d.ts`'s
  `MenuBar`/`MenuBarItem` types are now `AppMenu`/`MenuDef`.
- A `"form"` leaf routes through `Form`'s own widget contract: its events
  carry `hit: { kind: "widget_body" }` like every generic leaf's. Field
  focus the descriptor leaves unset is still the form's own to track; Tab
  inside a focused form walks its fields and moves on to the next stop
  past either end, Up/Down move between fields the focused one has no use
  for, and a wheel notch scrolls it. A form's slider field (`SliderField`)
  moves on a click or drag on its track and on the arrow keys and Home/End
  while focused, firing `onChange`, instead of only through an a11y
  Increment/Decrement. Any open widget popup (a `"combo_box"` list) now
  receives the press that lands on it, instead of the press being dropped.
- **Breaking:** a `"tree_table_controller"` leaf's `nodes` are content
  read every frame (#2978, 0.12 rec 14), no longer a seed read once on
  the leaf's first frame. The widget keeps only what the user does to the
  tree -- expanded branches, the selection, the scroll position and the
  header sort -- keyed by node id. So:
  - lazily loaded children reach the widget as that node's `children` in
    the next render, not through a method call;
  - `selected_id` selects that node whenever the app changes it (between
    changes the user's own selection stands);
  - the new `sort_override: true` says `nodes` already arrive in the
    app's own order for the current sort, so a header click reports
    `SortChanged` and moves the sort indicator but does not re-order the
    rows;
  - `has_focus` paints as sent; keyboard focus no longer forces the
    focused look on.

  Events keep their `{"TreeTableController": [id, event]}` shape and
  variants, and now reach the handler through the ordinary `UiEvent` path,
  so `pushEvent` accepts that shape too. See *Removed* for the migration.
- A generic widget leaf lays out and paints with the `Interactive` state
  its own events left (#2978): binding-core keeps that state in the same
  per-thread store the Rust runtime paints from. A widget whose paint
  reads its state (a caret, a text selection, an open section) now shows
  it in a `quadraui-node` app as it does in a Rust one.
- A `"scripted_widget"` leaf's payload now names the registered widget's
  id: `{ id, scripted_widget: { id, props } }` (#2978). The leaf decodes
  through core's runtime kind registry into a generic widget leaf, so the
  payload carries its id like every other widget kind's does.
  `defineWidget` builds this shape; a raw `registerScriptedWidget` caller
  must add `id` to the leaf it returns. A pointer that enters or leaves a
  script widget reports `MouseEntered`/`MouseLeft` with hit detail
  `{ kind: "widget_body" }` rather than `{ kind: "canvas_region", region }`;
  its `{ Canvas: [id, { RegionHovered }] }` events are unchanged. The
  payload's generated type is no longer named `ScriptedWidgetDescriptor`
  in `wire.d.ts`.

- A `"completions"` overlay (`showOverlay("completions", ...)`) now routes
  pointer input through core `Completions`' own event handling: a click
  on a row reports `{ List: [id, { SelectionChanged: { idx: n } }] }` and
  moves the highlight, and only a double-click reports
  `{ CompletionItemActivated: [id, n] }` and closes the popup (a single
  click used to activate). A press on the popup no longer moves focus to
  it, so the editor underneath keeps receiving keys.
- A wheel notch over an overflowing `"rich_text_popup"` overlay scrolls the
  popup and reports `{ ScrollOffsetChanged: { widget: id, new_offset: n } }`
  instead of reaching whatever is painted behind it.
- `wire.d.ts` (#2979) is generated from a JSON Schema derived from the
  Rust wire types themselves, so every descriptor type is now named
  after its Rust type: the `Descriptor` suffix is gone (`ButtonDescriptor`
  -> `Button`, `TreeViewDescriptor` -> `TreeView`, `ListViewDescriptor` ->
  `ListView`, `ColumnDescriptor` -> `Column`, `ListItemDescriptor` ->
  `ListItem`, `TreeRowDescriptor` -> `TreeRow`, `CanvasDescriptor` ->
  `Canvas`, `PasswordDescriptor` -> `PasswordInput`, `FloatDescriptor` ->
  `Float`, ...). `SplitTreeRecursiveNode` is `SplitTreeNode`,
  `EditorDiffLine` is `DiffLine`, `MsvAxis` is `Axis` and
  `DialogChromeDescriptor` is `DialogChromeWire`. `TreePath` is gone (a
  path is a plain `number[]`), as are `EditorStyle`, `IconGlyph` and
  `IconCodicon` (`Icon` is still the union of both shapes). Optionality
  now matches what the decoder accepts: an `Option<T>` field may be
  omitted (`field?: T | null`) rather than being a required
  nullable key, and field types are the real Rust types (an integer field
  is `number`, an enum field its literal set). A `list`/`tree`/`data_table`
  leaf body is `ListView | ListViewLeaf` (the leaf variant adds
  `scroll_px`/`items_window`), and `WidgetKind` names every leaf kind.
  Doc comments are the Rust types' own first paragraph. New definitions
  describe the leaf `a11y`/`draggable`/`drop_target` keys, every
  `run_shell` config shape and the drag/tree-table/hit wire events.

- `progress`, `spinner`, `scrollbar`, `command_line`, `message_list`,
  `multi_section_view` and `find_replace` leaves decode through the
  generic widget leaf (`quadraui::decode_widget`), like `button` or
  `switch`. A click on one now carries `widget: <id>` and
  `hit: { kind: "widget_body" }` (previously `progress`/`spinner`/
  `scrollbar`/`message_list`/`multi_section_view`/`command_line` attached
  no hit and `find_replace` attached `{ kind: "extra_body" }`). A click on
  `find_replace` is resolved by the panel itself: after the
  `FocusChanged`, the handler receives `{ FindReplace: [id, event] }`
  (e.g. `FieldEdited` placing the caret in the clicked field) instead of
  the raw `MouseDown`. `message_list` drag-select and Ctrl-C copy are
  unchanged.
- `number_input`, `combo_box` and `date_picker` leaves decode through the
  generic widget leaf too, so each widget's own `Interactive::handle`
  produces its events. `number_input` reports a step, an arrow key or a
  commit as `NumberChanged`/`NumberDraftChanged`/`NumberCommitted` with a numeric value, e.g.
  `{ Form: [id, { NumberChanged: { id, value: 43 } }] }` (previously re-shaped into a string-valued
  `{ Form: [id, { TextInputChanged: { id, value: "43" } }] }`). `date_picker` reports
  a click or arrow-key scrub as `{ Form: [id, { DateFocusMoved: ... }] }` (previously
  dropped). `combo_box` reports the first filtered option as
  `ComboBoxHighlightChanged` before each typed `ComboBoxTextChanged`, and
  `Enter` on a closed box opens the list rather than committing.
- `toolbar` decodes through the generic widget leaf (`quadraui::Toolbar`,
  which carries `overflow`/`overflow_priorities` itself). A click on a
  button now parks the bar's keyboard cursor there, so the handler
  receives `{ FocusChanged: "<bar id>" }` before the `Toolbar` event. The bar's
  keyboard cursor is the widget's own state: after Tab focuses the bar,
  the arrow keys move it (the first press parks it on the first button)
  and Enter/Space activate the button under it; the descriptor's
  `focused_index` no longer chooses what Enter activates. The
  `"extra_chrome"` hit kind is removed.
- `tree_table` decodes through the generic widget leaf, so
  `quadraui::TreeTable`'s own `Interactive::handle` resolves every click:
  a click on a row body focuses the table and reports
  `{ TreeTable: [id, { RowSelected: { idx, path } }] }` instead of reaching the
  handler as a raw `MouseDown`. The `"tree_table_chevron"` hit kind is
  removed; a chevron click still reports `ToggleExpanded`.
- A `tree` row mid-rename edits through core's single-line text editor,
  so the rename honours the same keys every text field does: Ctrl/Cmd+A
  selects the whole name, Shift+arrows extend the selection and
  Ctrl/Alt+arrows move by word, each reported as `RowRenameChanged`.
- A tooltip opened with `show_tooltip` is sized by the tooltip's own
  measure, so its box matches the one every other host paints (on a cell
  grid, one column narrower than before).

- Widgets that used to report through `Form` now report their own
  events. A standalone `"switch"` click or Enter/Space reports
  `{ SwitchToggled: { widget: id, value } }` instead of
  `{ Form: [id, { ToggleChanged: ... }] }`. A `"radio_group"` arrow key
  reports `{ RadioGroupSelectionChanged: { widget: id, index } }` instead
  of `{ Form: [id, { SegmentedControlChanged: ... }] }`, and a click now
  selects the option under the pointer. A `"button"` click or
  Enter/Space reports `{ ButtonActivated: { widget: id } }` instead of a
  `MouseDown` with a `"button_body"` hit followed by
  `{ Form: [id, { ButtonClicked: ... }] }`; the app layer's `Button`
  dispatches `onClick` from it. A `Form`'s own fields keep their `Form`
  events.
- A click on these leaves now reaches the handler as the widget's own
  typed event instead of a raw `MouseDown`: `"palette"` (a row reports
  `{ Palette: [id, { SelectionChanged: ... }] }`), `"terminal"`
  (`SelectStart`, then `SelectExtend` while dragging and `SelectEnd` on
  release, and a wheel notch `Scroll`), `"editor"` (`{ Editor: [id,
  { Pointer: ... }] }`), `"minimap"` (`Seek`), `"chart"`
  (`DataPointClicked`/`LegendClicked`/`Clicked`), `"canvas"` regions,
  `"scroll_view"` (`Scrolled`), `"board"`, `"pipeline_view"`,
  `"diff_view"`, `"message_list"` (a wheel notch reports `Scrolled`),
  `"command_center"` (`CommandCenterActivated`) and `"scrollbar"`
  (`ScrollbarMoved` for a thumb drag, a track click or a wheel notch).
  A `"status_bar"` segment reports `SegmentClicked` on release over the
  segment it was pressed on, and a click on an `"activity_bar"` may be
  preceded by a `FocusChanged` onto the rail.
- Hover and press tint toolbar buttons, menu items, palette rows, tabs,
  buttons, switches and radio options from the pointer itself; no
  descriptor key carries hover state. Every generic leaf gets
  `MouseEntered`/`MouseLeft` as the pointer crosses it, and a `"chart"`
  or `"canvas"` also gets the moves inside it, so `DataPointHovered` and
  `RegionHovered` follow the pointer.
- A `"combo_box"` list opens as a popup above every other leaf: a press
  on a row commits it, a press elsewhere or Escape cancels the edit, and
  the press never reaches the leaf the list covers. A standalone
  `"slider"` press maps across its painted track rather than the whole
  leaf width.
- A `"tab_bar"` leaf, a `"tabs"` node's strip and a flat render dict's
  `"tab_bar"` key paint through the core `TabBar` (#2985), so `chrome`, `icons` and
  `glyphs` on the descriptor paint on every backend.

### Removed

- From `wire.d.ts` (#2977): `ListViewLeaf`, `TreeViewLeaf`,
  `DataTableLeaf`, `TextDisplayLeaf`, `RowsRequestedEvent`, and the
  `HitDetail` variants `tree_row`, `tree_chevron`, `list_title`,
  `list_item`, `data_table_header`, `data_table_header_divider`,
  `data_table_row`, `data_table_footer`, `text_display_line`,
  `text_display_scrollbar_*` and `tree_scrollbar_*`. A widget leaf's
  pointer event carries `widget_body`; see Changed.

- The `"extra_body"` hit detail (#2977). Every widget leaf is a generic
  widget now and reports `"widget_body"`; no leaf produced `"extra_body"`
  any more. The `_HitDetailExtraBody` type is gone from `wire.d.ts`.

- The `"canvas_region"` hit detail (#2978): a script widget reports
  `"widget_body"` like every other generic widget, and its region events
  arrive as `{ Canvas: [id, ...] }`.

- `QuiApp.listCharWidth()` and `QuiApp.scrollbarReserve()` (#2979, 0.12
  rec 14), part of the 0.12 binding API cleanup. Budget row text with
  `charWidth()` or `measureText()` instead.

- `QuiApp.setTreeTableChildren(id, nodeId, children)` and
  `QuiApp.setTreeTableSortOverride(id, nodes)` (#2978, 0.12 rec 14).
  Lazily loaded children and a host sort order are
  `"tree_table_controller"` descriptor content now: keep them in the app's
  own model and send them from the render callback. Before:

  ```ts
  app.setHandler((event) => {
    if ("TreeTableController" in event) {
      const [tableId, payload] = event.TreeTableController;
      if ("ChildrenRequested" in payload) pending.push([tableId, payload.ChildrenRequested.id]);
    }
  });
  app.run(1);
  for (const [tableId, nodeId] of pending) app.setTreeTableChildren(tableId, nodeId, load(nodeId));
  ```

  After -- the handler records what the app now knows, and the render
  callback builds the whole tree from it:

  ```ts
  const loaded = new Map<string, Node[]>(); // node id -> children the app has loaded
  let sort: [number, boolean] | null = null; // set when the app sorts rows itself

  app.setHandler((event) => {
    if (!("TreeTableController" in event)) return;
    const payload = event.TreeTableController[1];
    if ("ChildrenRequested" in payload) {
      const id = payload.ChildrenRequested.id;
      loaded.set(id, load(id));
    } else if ("SortChanged" in payload) {
      sort = [payload.SortChanged.col, payload.SortChanged.ascending];
    }
  });

  const wire = (n: Node): object => ({
    id: n.id,
    cells: n.cells,
    ...(n.isBranch ? { has_children: true } : {}),
    // Leave `children` out until loaded: that is a lazy branch.
    ...(loaded.has(n.id) ? { children: myOrder(loaded.get(n.id)!, sort).map(wire) } : {}),
  });

  app.setRender(() => ({
    row: [{ id: "files", tree_table_controller: {
      id: "files", columns, nodes: myOrder(roots, sort).map(wire),
      sort_override: sort !== null, // leave out to keep the built-in text sort
    } }],
  }));
  ```

  An app that is happy with the built-in sort (cell text, branches first
  with `folders_first`) leaves `sort_override` out and ignores
  `SortChanged`.

- `QuiApp.insertButton`/`insertTextDisplay`/`insertList`/`insertTree`/
  `insertDataTable`/`insertTabBar`/`insertProgress`/`insertSpinner`/
  `insertImage`/`insertExtra`/`clearExtra`/`slotClear`: the six fixed
  primitive slots and every additive primitive now reach the screen only
  through a `setRender` callback's descriptor object. `SlotOccupiedError`/
  `UnknownSlotError` are removed with them.
- The 13 legacy per-kind overlay methods on `QuiApp`, and their 5
  duplicates on `QuiAppActions`, now that `showOverlay`/`dismissOverlay`
  cover every kind each one forwarded onto:

  | Removed | `QuiApp` replacement | `QuiAppActions` replacement |
  | --- | --- | --- |
  | `showContextMenu(items, position)` | `showOverlay("context_menu", {items}, position)` | same, via `actions.showOverlay` |
  | `showMessageDialog(title, body, buttons, severity?)` | `showOverlay("message_dialog", {title, body, buttons, severity}, null)` | same, via `actions.showOverlay` |
  | `dismissMessageDialog()` | `dismissOverlay("message_dialog")` | n/a (`QuiAppActions` never had one) |
  | `showToast(toast, corner?)` | `showOverlay("toast", {...toast, corner}, null)` | same, via `actions.showOverlay` |
  | `dismissToast(id)` | `dismissOverlay(id)` | n/a (`QuiAppActions` never had one) |
  | `showTooltip(tooltip, anchor)` | `showOverlay("tooltip", tooltip, anchor)` | same, via `actions.showOverlay` |
  | `hideTooltip()` | `dismissOverlay("tooltip")` | `dismissOverlay("tooltip")` |
  | `showCompletions(completions, cursor)` | `showOverlay("completions", completions, cursor)` | n/a (`QuiAppActions` never had one) |
  | `dismissCompletions()` | `dismissOverlay("completions")` | n/a (`QuiAppActions` never had one) |
  | `showFloat(float, width, height)` | `showOverlay("float", float, {width, height})` | n/a (`QuiAppActions` never had one) |
  | `dismissFloat()` | `dismissOverlay("float")` | n/a (`QuiAppActions` never had one) |
  | `showRichTextPopup(popup, anchor)` | `showOverlay("rich_text_popup", popup, anchor)` | n/a (`QuiAppActions` never had one) |
  | `dismissRichTextPopup()` | `dismissOverlay("rich_text_popup")` | n/a (`QuiAppActions` never had one) |

- The `"panel"` layout node, with its `"panel_title_bar"` and
  `"panel_action"` hit details. Use a `"sidebar_panel"` node whose
  header `Toolbar` carries a `Label` title, a `Spacer` and the action
  buttons.
- The `"sidebar_panel_toolbar_button"` hit detail: a `"sidebar_panel"`
  header button click still reports the same `Toolbar` event.
- The `"button_body"` hit detail: a button reports `ButtonActivated`
  (see *Changed*).

### Fixed

- The test harness's `find({ id })` and `walk()` see a node given `size`, `min`
  or `max`, and everything inside it: those keys hid the node, so a
  content-sized `Row` of buttons or any `Text` could not be found (#3080).
- A content-sized `Row`/`Column` with `padding` keeps its children: its
  measured size now includes the padding, which was then inset from a box
  sized without it, leaving nothing to paint (#3080).
- A plain arrow key on a `List` or `Tree` moves the multi-selection to the
  cursor row, so a following Ctrl-click grows the selection from there, as
  in Rust, instead of from the row clicked before the arrow keys (#3080).
- A `List` or `Tree` the app leaves uncontrolled follows its own clicks
  and arrow keys: a click moves its cursor, the first Down from an untouched
  list goes to row 1, and a `Tree` with no selected path sends none instead
  of an empty path that pinned its cursor (#3080).
- `Text` in a `Row` (sized to its content by default) is as wide as its
  line plus the gutter a `TextDisplay` row reserves, so each label shows
  whole instead of wrapping into an empty one-row slot (#3107).
- A `Column` or `Row` sized `"content"` (`size: "content"`, or
  `<row size="content">`) measures its children (their sizes end to end
  plus the gaps, and the largest across) instead of collapsing to nothing, the same measure the Rust app layer gives a stack (#3107).
- `QuiApp.cellColors`'s declared return type is the
  `[[r, g, b], [r, g, b]] | null` tuple it returns, instead of an undeclared
  `CellColors` name that failed `tsc` for any consumer without
  `skipLibCheck` (#2801).

- While a modal overlay (`showOverlay("message_dialog", ...)` and the
  other modal kinds) is open, a click, pointer move or key it does not use
  no longer reaches the widget painted beside or beneath it.
- Ctrl/Cmd+Z in a `form` text, textarea or password row undoes back past
  the last keystroke: the row keeps its undo history while it holds focus.
  Before, each keystroke started a fresh history, so undo had nothing to
  restore.
- A focused `"text_input"` answers Ctrl+Left/Right (word jump),
  Ctrl+Backspace/Delete (word delete) and Ctrl+Home/End, which used to
  pass through unhandled, and Ctrl/Cmd+Z/Ctrl/Cmd+Shift+Z undo and redo in
  every text-entry leaf, not only `"text_input"`.
- The caret of a text-entry leaf, and of a `"command_line"` or
  `"palette"` query, paints where the widget's own editing put it, not
  where the descriptor's `cursor` says.
- A text-entry leaf inside a layout dialog or popover keeps editing:
  keys and typed text reach it through the same routing as the main tree.
- A double-click or a wheel notch on an open `"completions"` list or
  `"rich_text_popup"` that the overlay itself ignores no longer reaches the
  handler or the widget painted beneath it: an overlay swallows every
  press, double-click and wheel notch that lands on it (#2978). A press on
  a completions list outside its rows no longer dismisses it.

- A layout-tree render keeps the stored state of a subtree that is not
  painted this frame -- an unselected `"tabs"` entry, a `"scroll"` child
  outside the viewport -- instead of dropping it, so switching tabs away
  and back restores a tree's cursor, a nested tab's active index and a
  split's ratio.

- `showOverlay` decodes through binding-core's `decode_overlay`, shared
  with `quadraui-py`; kinds, descriptor shapes, anchors, returned ids and
  `InvalidDescriptorError` for a malformed call are unchanged. The
  `"context_menu"` and `"message_dialog"` descriptors are now typed in
  `wire.d.ts` (`ContextMenuOverlayDescriptor`,
  `MessageDialogOverlayDescriptor`).
- Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z in a focused `find_replace` panel or a
  `tree` row being renamed reach `onEvent` as a key event: neither keeps an
  edit history, and both used to swallow the chord, so the app's own
  undo/redo key never fired (#3116).
- Enter or Space on a focused `"button"` leaf inside a popover or a
  layout dialog activates it.
