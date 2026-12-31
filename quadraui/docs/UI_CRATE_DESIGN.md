# quadraui design: goals, non-goals and invariants

What quadraui is for, what it deliberately is not, and the architectural
invariants every change has to preserve. Individual decisions, with dates
and the reasoning behind each, are in
[`decisions/DECISIONS.md`](decisions/DECISIONS.md); the rules a single
widget follows are in [`PRIMITIVE_RULES.md`](PRIMITIVE_RULES.md).

---

## 1. Vision

A Rust UI toolkit for building rich, fast, keyboard-driven applications
that run **both in a terminal and as a native desktop window** from one
codebase.

Backends, each behind a Cargo feature:

- **TUI** (`tui`): ratatui + crossterm.
- **Linux** (`gtk`): GTK4 + Cairo + Pango.
- **macOS** (`macos`): Core Graphics + Core Text.
- **Windows** (`win`): Direct2D + DirectWrite.

**Ambition:** someone can write a SQL client, a Kubernetes dashboard, a
log viewer or a package-manager UI once and get all four backends. Apps
should **feel native** (platform fonts, accent colour, menus, keybinding
conventions) without **being native**: there is no `gtk::TreeView`, no
`NSOutlineView`, no Win32 common control. The app writes once; quadraui
draws everywhere.

**Stress test:** [vimcode](https://github.com/JDonaghy/vimcode), a
Vim-compatible editor with dozens of panels, complex text editing,
drag-to-split panes, trees, forms, modals, a command palette and dialogs.

---

## 2. Non-goals

- **Not a general-purpose GUI framework** like GTK, Qt, Iced, Slint or
  egui — precisely: `quadraui::layout` resolves flex and grid box layout
  only. It has no cross-widget baseline alignment (no shared text-baseline
  row keeping independently-sized widgets' text aligned, the way a form
  label and its control line up in a native toolkit) and no general
  constraint-based layout solver (an Auto Layout/cassowary-style
  `NSLayoutConstraint` relationship between arbitrary widgets). See D-040
  for the container/variant limit this also implies, and the "Not a
  general animation framework" non-goal below for the same kind of limit
  on tweening. quadraui is biased toward keyboard-driven productivity
  apps: IDEs, database tools, devops consoles. Apps built around heavy
  custom drawing (games, video editors, Figma) are out of scope.
- **Not a web-tech shim** like Tauri or Electron. No WebView, no
  HTML/CSS, no JavaScript runtime.
  **This rejects Electron's *implementation*, not its *capability bar*.**
  See the root [`GOAL.md`](../../GOAL.md). What an app can do from
  Electron's main process (dialogs, clipboard, notifications, menus, tray,
  custom title bar, drag-and-drop) is a fair benchmark for quadraui;
  "Electron exposes this and we don't" is on its own a valid basis for an
  issue, provided the capability isn't web-specific. It is the browser
  runtime and the web surfaces (`webContents`, `session`, cookies) we
  don't want.
- **Not a pixel-perfect platform-widget mimic.** Widgets look
  *consistent* with each platform's conventions (font, accent, spacing)
  but do not try to reproduce `NSButton` exactly.
- **Not a retained-mode DOM.** No virtual DOM and no diffing: the app
  describes its UI again every frame (§3.1).
- **Not a general animation framework.** Apps cannot tween arbitrary
  properties. Chrome transitions are in scope on GUI backends (hover and
  press fades, toast slide-in, smooth scrolling, caret blink), and the
  TUI snaps to the end state. See `GOAL.md` § The visual target.

---

## 3. Architecture

### 3.1 Rendering model: describe the UI every frame

Each frame:

1. The app builds plain-data **widget descriptors** from its own state
   (`StatusBar { … }`, `TabBar { … }`) and pushes them into a
   `ScreenLayout` as `Surface::Widget` entries.
2. quadraui lays each widget out and paints it on the active backend.
3. Input comes back as events. The runtime routes pointer and keyboard
   input to the widgets the app listed in its `FrameTree`; each widget
   turns what it handled into a semantic `UiEvent` for the app.
4. The app updates its state, and the next frame's descriptors show the
   result.

**Who owns which state.** Content (which rows exist, what a label says)
is descriptor data the app sends every frame. A widget keeps what it
needs between events (hover, a pressed segment, an in-progress drag, a
caret, its own selection, scroll, expansion or active tab) in its
`Interactive::State`, which the runtime stores per `WidgetId` in
`WidgetStateStore` so it survives the descriptor being rebuilt. A widget
whose id stops appearing loses that state. Selection-like descriptor
fields (`selected_idx`, `scroll_offset`, an `AppMenu`'s `view`) are
controlled only when the app changes them: a value the app keeps
resending unchanged leaves the widget to resolve it from its own state,
and a new value moves the widget (D-035). Each move is still reported
as the widget's event, so an app that wants to own the value can. The binding layer keeps the
same store per binding host, so a widget painted from Python or Node.js
remembers its caret or highlight the same way (§5).

**Collections larger than a frame.** `ListView`, `TreeView`,
`DataTable` and `TextDisplay` take `items_window: Option<ItemsWindow>`:
the descriptor carries a slice of rows plus where it sits in the whole
collection (`start`, `total`). The widget lays out and paints only a
viewport-sized band, sizes its scrollbar from `total`, paints
placeholders for rows outside the slice, and after input that reaches
them reports `UiEvent::RowsRequested { id, start, count }` through
`Interactive::data_requested`. `behaviour::row_window` holds the band
arithmetic and the request latch, so a range is asked for once.

**The app layer.** `quadraui::app` is a model-view-update layer over the
same frame: an app implements `View` (`view` builds a `Node<Msg>` tree of
`column`/`row` containers and leaves, `update` applies a message), and
`Run` adapts it to `AppLogic`. It lays the tree out through the core
stack solver, so the Python (`quadraui.app`) and Node
(`@quadraui/node/app`) app layers, which build the same tree through
binding-core, size and focus it the same way.

**Why not retained mode with diffing (React, Relm)?** A simpler mental
model, no stale-widget or identity-mismatch bugs, and far less work per
backend. vimcode shows that rebuilding the description every frame
scales to dozens of panels.

### 3.2 The widget contract

A widget is **one Rust type with one implementation**, used unchanged on
every backend:

- **`Primitive`** ([`src/primitive.rs`](../src/primitive.rs)), the paint
  half. `layout(ctx, rect)` resolves every coordinate once into
  `Self::Layout`; `paint(layout, surface, env)` draws onto a pixel
  `PaintSurface`, and `paint_cells(layout, cells, env)` draws onto the
  TUI's `CellSurface`. `PaintEnv` carries the theme, style, row height,
  hover and press, and the widget's own persistent state. Optional hooks
  cover intrinsic size (`measure`), paint outside the rect (`paint_bleed`),
  the zone a structural test sees (`paint_zone`) and platform presentation
  (`native_presentation`, which installs a `MenuBar` as the macOS global
  menu instead of painting it).
- **`Interactive`** ([`src/interactive.rs`](../src/interactive.rs)), the
  behaviour half. `focus` declares the widget's focus stops,
  `sub_regions` names its addressable parts, `handle` reacts to a
  `RoutedEvent` against the same `Layout` paint used, `State` is what it
  remembers between events, and `popups` (with `OPENS_POPUPS`) declares
  dropdowns, calendars and submenus that paint and hit-test above the
  frame. Defaulted hooks cover content the widget needs loaded
  after an input (`data_requested`), a summary of the state it resolved
  (`state_summary`), an app event that names it (`follow_event`) and
  state a layout settled before paint (`settle`). A widget with no
  behaviour uses `non_interactive!`.

Text editing is one shared core, not per-widget code.
`behaviour::text_edit` ([`src/behaviour/text_edit.rs`](../src/behaviour/text_edit.rs))
maps a key to an `EditOp` and applies it through `EditView` (lines plus
caret) or `apply_flat_edit_op` (a flat `String`); `EditHistory` serves
undo and redo. `TextInput`, `TextField`, `CommandLine`, `TextArea`,
`PasswordInput`, `Palette`, `FindReplace` and a `Form`'s text fields all
edit through it, so caret movement, word motion, selection and undo
behave the same in every one of them.

`DynWidget` is the type-erased view of any `Interactive` widget, provided
by a blanket impl. `Surface::Widget` and `DrawsPrimitives::draw_dyn`
paint it; `FrameTree` routes events to it. Because paint and hit-testing
read the same resolved `Layout`, a click cannot drift from what is on
screen.

A widget defined outside this crate implements the same two traits and
needs no change anywhere else.

### 3.3 Events

Input reaches a widget as a `RoutedEvent`: a pointer gesture in
widget-local coordinates with the `SubTarget` under it, a key, committed
text, an accessibility action, focus in or out, or an event on one of its
popups. A widget reports outcomes through its `Action` type, whose
`WidgetAction::into_ui_event` turns it into a `UiEvent` carrying the
widget's `WidgetId` (for example
`UiEvent::TabBar(id, TabBarEvent::TabActivated { index })`). The app
routes on that id.

**Compose controllers** (`quadraui::compose`) coordinate several widgets
or an app-level flow (an application shell, a menu system, a form
dialog) and also report semantic events. A single widget's own input
handling belongs in its `Interactive` impl, not in a controller.

### 3.4 Backends: platform services and rasterisers

A backend implements the `Backend` trait, which holds platform services
only: the viewport and frame lifecycle, theme, style and fonts, text and
cell measurement, input (event polling, the waker, accelerators, text
regions and hit zones), native menus and context menus, window drag,
resize and cursor, the modal and drag stacks, the focus tree and focus
ring, clipping, frame capture and screenshots, and the `services()`,
`window()` and `tray()` handles behind which clipboard, file and message
dialogs, notifications, secret storage and OS file drop live. It also
supplies a drawing surface through `paint_surface()` or `cell_surface()`:
a pixel backend implements `PaintSurface` (fill, stroke, text runs and
lines, images, clips, shadows), and the TUI backend supplies a
`CellSurface` (glyphs, styles, borders, cursor, inline graphics). A
widget reaches the terminal only through `CellSurface` verbs; the
terminal library's own buffer is not part of the public API.

**A widget never needs a `Backend` method.** The trait has no
`draw_<widget>` or `<widget>_layout` method, and no backend module has a
per-widget file, so adding a widget touches no backend and adding a
backend touches no widget. When a widget needs a drawing operation no
surface offers, the fix is a new backend-neutral `PaintSurface` or
`CellSurface` verb that every backend implements.
`tests/source_guards/backend_method_ratchet.rs` pins the trait at its 66 platform
methods and fails on any widget-shaped one, and
`tests/source_guards/per_backend_file_ratchet.rs` fails on a per-widget backend file.

`BackendCaps` reports what the running backend can do. Where a terminal
cannot do something (a tray icon, a native dialog) the backend degrades
and says so rather than silently doing nothing.

### 3.5 Fully drawn, not native widgets

Every widget is drawn through the backend's 2D or cell API.

**Benefits:**

- The same behaviour on every platform, from one code path for selection,
  scrolling and keyboard navigation.
- Testable: paint and hit-testing are platform-agnostic, so the same
  scenario runs headlessly against every backend.

**Costs, and where they stand:**

- **Accessibility.** There is no free accessibility tree. Each widget
  reports accessibility information through `A11yPrimitive::a11y_info`
  (a supertrait of `Primitive`) and its supported actions through
  `Interactive::a11y_actions`, and the `a11y` feature converts these to
  AccessKit types. Accessibility comes from those trait methods, not
  from annotation fields on descriptors: no primitive has any such field
  (`a11y_role`, `a11y_label`). No backend yet publishes the tree to UI
  Automation, NSAccessibility or AT-SPI (quadraui#1309).
- **IME and composition.** CJK input needs platform IME integration in
  each backend. Not implemented; the design is
  [`IME_INPUT_PROPOSAL.md`](IME_INPUT_PROPOSAL.md), the backend work
  quadraui#900.
- **Right-to-left text.** East-Asian width is handled; RTL, bidi and
  complex shaping are out of scope.
- **Platform context menus, kinetic scrolling, drag-and-drop between
  apps.** quadraui reimplements these per backend, or uses the native
  service where one exists (`ContextMenuController` shows a native menu
  where the platform has one).

These costs are acceptable for keyboard-driven productivity tools. They
would be dealbreakers for a mass-market app framework.

### 3.6 Native feel without native widgets

- **Colours** come from `Theme`, never hardcoded hex values in a widget.
  `Theme::from_vscode_json` loads a VS Code theme file.
- **Sizes** come from `Style` tokens (row height, activity bar width,
  radii), so a backend or app can retune them in one place.
- **Accelerators** are declared once: `KeyBinding::Save` renders as `⌘S`
  on macOS and `Ctrl+S` elsewhere ([`src/accelerator.rs`](../src/accelerator.rs)).
- **Menus:** `MenuBar` becomes the macOS global menu through
  `native_presentation`, and paints in-window on the other backends.

---

## 4. Widget coverage against target apps

The widget set is checked against three kinds of app: each needs to be
expressible from shipped widgets alone. The full list of shipped widgets
is the root `README.md`'s "What's in the box".

| App | Widgets it needs |
|---|---|
| **vimcode** (editor) | `ShellView` (activity bar, sidebar, panels), `Editor` in `TabBar`/`SplitTree` panes, `TreeView` for explorer and source control, `Form` for settings, `Palette`, `Completions`, `Tooltip`, `FindReplace`, `Dialog`, `Terminal`, `StatusBar` |
| **SQL client** | `TreeView` of connections and schemas, `Editor` for queries over a `DataTable` of results in a `Split`, `Dialog` with a `Form` for connection settings, `ListView` for history, `ProgressBar` and `Toast` for long-running queries |
| **Kubernetes dashboard** | `TreeView` of clusters and namespaces, `DataTable` or `TreeTable` resource lists, `TextDisplay` for YAML and logs, `Terminal` for a shell, `Dialog` for confirmations, `Palette` for switching context |

Two pressures from this exercise shaped the design: a data grid with
sortable, resizable columns (`DataTable`, and `TreeTable` for
hierarchical rows), and content that streams in while on screen (logs,
command output), which the rebuild-every-frame model handles by having
the app own the buffer and describe only the visible window.

---

## 5. Invariants for plugin- and binding-driven UI

These hold for every widget and every public API. Each one is what makes
scripted UI (vimcode's Lua extensions) and the Python and Node.js
bindings possible; breaking one would break them.

1. **`WidgetId` is allocatable at runtime.** `WidgetId::new` takes any
   string, so a plugin or binding can mint ids; it serialises as its
   string label.
2. **Events are plain data.** A widget emits a `UiEvent` carrying its
   `WidgetId`; the app routes on the id. No closure crosses the API.
3. **Descriptors are serialisable.** Every widget descriptor under
   `src/primitives/` implements `Serialize` and `Deserialize`, so a
   descriptor can be built from JSON, a Lua table or a Python dict.
   `quadraui::decode_widget(kind, value)` turns a kind name and a value
   into a `Box<dyn DynWidget>` through the `widget_kinds!` table.
4. **Ids can be namespaced.** An app can reserve a prefix per plugin
   (`"plugin:my-ext:send"`) so plugin ids never collide with its own.
5. **No global handlers.** Every event names the widget it came from.
6. **Descriptors own their data.** A widget struct does not borrow from
   app state, so a plugin or binding can hand over owned data.
7. **One implementation per widget.** A widget paints and behaves through
   its `Primitive` and `Interactive` impls on every backend; no backend
   has widget-specific code (§3.4).
8. **Paint and hit-test share one layout.** `handle` and `sub_regions`
   read the same `Layout` that `paint` and `paint_cells` draw from.
9. **Bindings use the same widgets.** `quadraui-binding-core`, which the
   Python and Node.js packages share, decodes a widget leaf into a
   generic `LeafDescriptor::Widget` and paints, hit-tests and routes it
   through the widget's own `Primitive` and `Interactive` impls, with no
   per-kind paint or event code; `LeafDescriptor::Widget` is the only leaf
   variant, and a render frame carries one map of widgets. A kind
   is either in the static `WIDGET_KINDS` table or registered at runtime
   with `register_widget_kind`, so a binding or a crate linking
   binding-core adds a kind with no table edit. Each widget's
   `Interactive::State` lives in one `WidgetStateStore` per
   `InteractionEngine` (`with_widget_states`), and
   `paint_with_widget_state` installs it for the paint pass, so a widget
   paints from the state its own event handling walked.

---

## 6. Decisions still in force

The full log is [`decisions/DECISIONS.md`](decisions/DECISIONS.md). The
ones that shape everything above:

- **Describe every frame, no diffing** (§3.1).
- **One widget, one implementation**, through `Primitive` + `Interactive`
  (§3.2); backends are platform services and rasterisers (§3.4).
- **The editor consumes a description.** `Editor` paints a viewport the
  app describes each frame. The text engine (rope, syntax highlighting,
  LSP) stays in the app; it is not part of quadraui.
- **Native menu bars:** global on macOS, in-window elsewhere (§3.6).
- **One crate, backends behind features:** `tui`, `gtk`, `macos`, `win`,
  plus optional `tui-images`, `terminal`, `a11y`, `control` and `schema`.
  None is on by default.
- **Python wheels carry the native backend on every desktop OS.** The
  Linux wheels (x86_64 and aarch64) come in two tags: a
  `manylinux_2_39` wheel with both a TUI-only and a GTK build of the
  extension, which loads the GTK build when the host has GTK 4.10 or
  newer and falls back to the TUI-only build when it does not, and a
  TUI-only `manylinux_2_17` wheel for older hosts.
- **Rust 2021.** `rust-version` in `quadraui/Cargo.toml` is the real
  dependency floor, not a fixed offset from the latest stable; see that
  field's own comment and D-019 rule 7 in `DECISIONS.md`.
- **License:** MIT OR Apache-2.0.

**Not yet built:** multiple windows per process (quadraui#1120), IME
(§3.5) and platform accessibility wiring (§3.5).
