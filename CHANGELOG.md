# Changelog

All notable changes to `quadraui` are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project intends to follow [Semantic Versioning](https://semver.org/)
once it has a first tagged release — see the *Versioning* section below for
what that means in practice pre-1.0.

`quadraui` is a single-crate workspace by publication surface: `kubeui*` are
in-tree demo apps, never published, and are not covered by this file.
Everything here is about the `quadraui` crate itself (`quadraui/Cargo.toml`).

## Scope: this file starts now, not retroactively

quadraui has 1000+ commits of history predating this file (see `git log`);
none of it is backfilled here. `[Unreleased]` below is where changelog
discipline begins — every PR from this point forward that changes `quadraui`'s
public API, in the sense `quadraui/docs/PRIMITIVE_RULES.md` rule 8 defines,
adds a `changelog.d/<issue>.<kind>.md` fragment in the same PR, never a direct
edit here — `scripts/release.py prepare` assembles the fragments into
`[Unreleased]` at release time (see `changelog.d/README.md`). A public-API PR
that skips its fragment is incomplete for the same reason rule 8 already treats
a missing `## Downstream impact` section as incomplete — this file's `Deprecated` /
`Removed` sections are rule 8's two-PR protocol made visible outside a diff:

- **PR 1 of a rule-8 change** (new shape added, old one kept behind
  `#[deprecated]`) adds a `deprecated` fragment naming the old item,
  its replacement, and the tracking issue for PR 2.
- **PR 2** (shim deleted) adds a `removed` fragment with that same wording and
  closes the loop — same line, one section down, so the deprecation's full
  lifecycle reads as two adjacent lines rather than being lost across two disconnected
  PRs.
- A non-breaking addition (new primitive, new optional field, new `Backend`
  method with no default per rule 7) is an `added` fragment.
- A behavior fix with no API shape change is a `fixed` fragment.

See `quadraui/docs/PRIMITIVE_RULES.md` rule 8 for the full lifecycle policy
(what counts as breaking, the deprecation-shim patterns, the two-PR split)
and `CLAUDE.md`'s *Downstream consumers* section for why any of this matters
to `coord-tui` and `vimcode`.

## Versioning

Pre-1.0, per Cargo's own semver convention: a `0.MINOR.PATCH` bump treats
`MINOR` the way `1.0`+ treats `MAJOR` (breaking), and `PATCH` the way `1.0`+
treats `MINOR`/`PATCH` combined (additive or fix). A rule-8 breaking change
bumps `MINOR`; everything else bumps `PATCH`.

A release is a reviewed, CI-green `develop` -> `main` promotion PR (see
`CLAUDE.md`'s *Branching + releases* section), assembled and merged by the
coordinator, not something an individual feature PR does — a feature PR
only ever adds its own entry under `[Unreleased]`. The promotion PR bumps
`quadraui/Cargo.toml`'s version and retitles `[Unreleased]` to
`[X.Y.Z] - YYYY-MM-DD` (adding a fresh empty `[Unreleased]` above it).
Merging that PR to `main` triggers `.github/workflows/release.yml`, which
publishes to crates.io via Trusted Publishing once a reviewer approves the
`release` environment, then creates the GitHub release from the `[X.Y.Z]`
section. A hand-pushed `vX.Y.Z` tag on `develop` no longer does anything —
only a push to `main` runs this workflow.

## [Unreleased]

## [0.27.0] - 2026-12-31
### Added
- `quadraui::shell_adapter::ShellHost` adds `shell_view(&self) -> &ShellView`,
  for a host that needs the chrome's panels/bottom items and active-panel
  state without reaching into backend-specific layout. `quadraui-node`'s
  `QuiApp` uses it for two new napi methods: `activityBarWire()` (a
  wire-shaped JSON snapshot of the activity bar's items, each carrying its
  panel `id`, `tooltip`, `title` and active/keyboard-selected state) and
  `activityBarItemRect(id)` (that item's painted rect, by panel id). The
  Node test harness (`js/testing.ts`) folds the activity bar into the same
  widget tree a sidebar/bottom-panel region already gets, so
  `find`/`findAll({ id: "panel:..." })` locates a panel's activity-bar row
  the same way a sidebar tab already is, and `Harness.clickPanel(id)`
  switches to it through a real click instead of only the single-cell
  glyph `clickText` could reach (#3750).
- `EditorWidget` now paints the `quadraui_editor::decorations` layers
  (diagnostics, gutter signs, spell errors, ghost text, semantic tokens,
  blame annotations, search matches), plus the bracket-match highlight and
  indent guides, through its own descriptor — all shifting correctly with
  edits made above them (#3786). `EditorWidget::decorations`/
  `decorations_mut()` expose the layer set to host apps, and
  `with_indent_width` turns indent guides on. `EditorWidget::set_read_only`
  refuses edits (delete, paste, undo/redo, `:`-command edits) while still
  allowing navigation, selection, search and copy, and sets a
  `"Cannot edit: read-only"` message that clears on the next key — needed by
  viewers and diff panes built on top of the widget.
- `EditorWidget::take_last_edits`/`take_last_edits_overflowed` drain the
  edits the widget's session made since the last call. The widget drains the
  session's own buffer after every input to shift its decorations, so a host
  mirroring the document reads the edits from the widget (#3786).
- `EditorWidget::handle_ui_event`/`handle_ui_event_at` route one `UiEvent`
  plus the rect it was painted at straight to effects, for a host with no
  `View`/`FrameTree` of its own — a key, paste or pointer/wheel gesture
  alike, the same translation `EditorWidget::node` otherwise builds for a
  `View` host (#3793). `EditorWidget::find`/`find_next`/`find_prev`/
  `replace`/`replace_all`/`insert_at_cursor`/`reveal` drive find/replace
  directly against the document, independent of the active keymap, and
  `EditorWidget::run_command` dispatches an id (`undo`, `cut`, `find.next`,
  `keymap.toggle`, …) for a menu or palette to bind with no glue of its own.
- Pixel backends (GTK/macOS/Windows) now paint a `ButtonSize::Large` toolbar `Action` — top-level or inside a `ToolbarButton::Group` — with its icon stacked over its label, sized to the wider of the two; `Toolbar::measure` grows the pixel row by a line for a `Group` with a `Large` child (and one more when it also carries a `caption`, which paints below the stack). New `gtk_toolbar_button_size` example (#3928).
- `Toolbar`'s per-group degrade tiers (`Full` → `IconOnly` → `Flat`) now
  apply on GTK, macOS and Win-GUI, not just the TUI cell grid: a
  `Clip`/`Horizontal` bar with a `ToolbarButton::Group` too wide for its
  pixel-surface slot drops the group's child labels (keeping icons) before
  flattening it into standalone items, mirroring the cell-grid rasteriser's
  existing ladder at the backend's own glyph widths (#3929).
- `Icon::from_image` builds an icon backed by a decoded image
  (`ImageSource::Bytes`/`ImageSource::Path`) instead of a font glyph, for
  an icon outside the bundled codicon font's coverage (#3930). A
  `ButtonSpec`-backed `Button`/`ToolbarButton::Action` paints it through
  `PaintSurface::surface_draw_image` on GTK/macOS/Win.
- `quadraui-vim`: `gq`/`gw` reflow text to `'textwidth'` — with any
  motion or text object (`gqip`, `gqj`, `gqw`), in their line forms
  (`gqq`, `gqgq`, `gww`, `gwgw`, with a count) and from Visual mode
  (`Vgq`, `vjgq`). Lines are joined the way `J` joins them and broken at
  whitespace, blank lines separate paragraphs, and wrapped lines take the
  first line's `'autoindent'` indent. `gq` leaves the cursor on the last
  formatted line; `gw` keeps it where it was. New
  `HostContext::textwidth` (default `0`: the window width less one,
  capped at 79).
- `quadraui-vim`: `]p`/`[p` paste a linewise register reindented to the
  current line (`:h ]p`), `]P`/`[P` the same with `P`'s before-cursor
  landing; a non-linewise register pastes unchanged, same as plain `p`/`P`.
  `gR` enters Virtual Replace mode (`:h gR`): overwriting a `<Tab>`
  expands it to the screen width it occupies at that column first, the
  same way Insert mode's own `<Tab>` does, and `<BS>` collapses the
  expansion back into the `<Tab>` it came from. `r<Tab>` now does the
  same expansion instead of inserting a literal `<Tab>` character.
- `quadraui-vim`: Insert mode's `Ctrl-E`/`Ctrl-Y` copy the character below/
  above the cursor's display column into the buffer (`:h i_CTRL-E`/
  `i_CTRL-Y`); `Ctrl-G u` ends the session's current undo group early and
  reopens a fresh one without leaving Insert mode (`:h i_CTRL-G_u`). New
  `HostContext::smarttab`/`HostContext::softtabstop` fields: with
  `'smarttab'` on, `<Tab>`/`<BS>` round to a `'shiftwidth'` stop while
  every character before the cursor on the line is blank; a non-zero
  `'softtabstop'` rounds to its own stop instead, anywhere on the line,
  taking priority over both `'smarttab'` and `'tabstop'`.
- `quadraui-vim`: horizontal scroll `zh`/`zl` (`count` display columns),
  `zH`/`zL` (half a screen width), and `zs`/`ze` (put the cursor's display
  column at the window's left/right edge), tracked in a new
  `VimEngine::scroll_left` the same way `VimEngine::scroll_top` tracks the
  vertical scroll. Normal mode also binds `<PageUp>`/`<PageDown>` as
  aliases for `Ctrl-B`/`Ctrl-F` and `<Del>` as an alias for `x`.
- `App.showPopover(content, options)`/`App.closePopover()` (`@quadraui/node/app`)
  float any `Node`/`Component` tree with no dialog chrome — a `TextField`
  over a `List`, say — walking `content` on every render like `showDialog`
  does, so its typed nodes' callbacks dispatch and closures over app state
  repaint. `options` takes the size and anchor `Float` already supports.
  Escape and a click outside close it and call `options.onClose`, reported
  by the new `UiEvent::PopoverDismissed(WidgetId)` a binding's engine now
  dispatches when a content-bearing float dismisses itself this way (never
  for a plain chrome-only float, nor an explicit `dismissOverlay` call).
- `DataTable`: `Column::detail` — an optional second, muted part painted
  after a column's `title` with a space between (e.g. "id INTEGER", with
  "INTEGER" dimmed), measured alongside `title` for
  `ColumnWidth::Content` and truncated before `title` when the column is
  too narrow for both. Painted by the shared TUI and pixel-backend
  header painters, and decoded from the Node/Python wire's `Column`
  dict through the same generic `detail` key (#3954).
- `quadraui-vim`: Normal-mode `&` (`[count]&`) and `g&` repeat the last
  substitution by handing `s` / `%s//~/&` to the host as
  `Effect::ExCommand`, and `VimEngine::note_host_undo_step` lets a host
  report an undo step it committed itself so `u` lands where Vim's does.
  `quadraui-editor` runs both through its ex layer as one undo step, with
  a new `Keymap::note_host_undo_step` hook (default no-op) that
  `Editor::run_command_line` calls after a `:` line changes the document
  (#3955).
- Bindings: `Scroll` takes `show_scrollbar` (`showScrollbar` in Node) on
  either axis (#3999). `True` keeps the bar along the scrolling edge and
  makes the pane itself a Tab stop (and click-to-focus target) that the
  arrow keys along its axis, PageUp/PageDown and Home/End scroll, as
  `TextDisplay`'s `show_scrollbar` does; `False` paints no bar and gives its
  gutter back to the content; omitted keeps today's automatic bar.
- `quadraui-editor`'s `ex` layer gains `:k{x}`/`:ma[rk] {x}`, setting a
  named mark on the addressed line (default: the current line) as a
  zero-width `Document::MarkSet` entry; a later `'x` range address
  resolves it back (#4005).
- `quadraui-editor`'s `ex` layer gains `|`-separated command chaining
  (`:s/a/x/|s/b/y/`, each half running as its own command rather than one
  swallowing the rest as literal args — `:g`/`:v`, `:norm[al]` and `:sort`
  still read to the end of the line unsplit, matching vim's own `:h :bar`
  exceptions), `:u[ndo]`/`:red[o]` (a plain `Document::undo`/`Document::redo`
  step), and `:&[&]` (repeats the last `:s`, `&&` also keeping its flags)
  (#4006). `ExState::last_command_line` records the most recently run `:`
  line, and `VimKeymap` now recognizes `@:` as a Normal-mode key, replaying
  it as an `Effect::ExCommand`.
- `EditorWidget`'s built-in `:` command line now supports `Left`/`Right`/
  `Home`/`End` cursor movement, `Ctrl-U` (clear to start) and `Ctrl-W`
  (delete word back), and `Up`/`Down` command/search history (#4008).
  Pressing `:` from Visual mode now opens the prompt pre-filled with
  `'<,'>`, leaving Visual mode once the prompt closes — the same way real
  vim's `:h v_:` does.
- `quadraui-editor`: `Document::close_pending_undo_group()` (#4015) lets a
  host driving a bare `Document` directly, with no `Editor`/`View` of its
  own, flush whatever undo group is currently open before its own
  `begin_undo_group()` call. Without it, that call reused whatever group
  `Document`'s current edit owner was last left pointing at by an `Editor`
  driving the same document elsewhere — a vim Insert session, or a VS Code
  typing burst not yet closed — so undoing the host's own edit afterwards
  could discard more than the host ever wrote.
- `quadraui-py`'s and `quadraui-node`'s `CodeEditorHandle`/`CodeEditor` take
  mouse press, drag, double-click and wheel scroll, alongside the keys they
  already handled (#4023): the `"editor"` wire leaf's own generic
  native-leaf pointer routing resolves a gesture into an `Editor`-tagged
  event, and `EditorWidget::translate_input` turns it into the same
  `EditorInput` a `View`/`FrameTree` host already builds. `CodeEditor`'s
  Python and Node demos show a click/drag-driven selection in their status
  line.
- `quadraui-py`'s and `quadraui-node`'s `CodeEditorHandle`/`CodeEditor` gain
  line wrap and folds (#4024): `get_wrap`/`set_wrap` (`getWrap`/`setWrap`)
  and `define_fold`/`close_fold`/`open_fold`/`open_all_folds`/`fold_at`/
  `toggle_fold` (camelCase on the Node side) reach `quadraui_editor::View`'s
  own wrap and fold state, with a declarative `wrap=`/`wrap` kwarg/option on
  `CodeEditor`. `CodeEditor`'s Python and Node demos pre-fold a function
  body and bind Alt-W/Alt-F to toggle wrap and the fold under the cursor.
- `quadraui-py`'s and `quadraui-node`'s `CodeEditorHandle`/`CodeEditor` gain
  decorations (#4025): `set_diagnostic`/`remove_diagnostic`/`clear_diagnostics`/
  `get_diagnostics`, `set_annotation`/`remove_annotation`/`clear_annotations`/
  `get_annotations`, `get_bracket_match`, and `get_indent_width`/
  `set_indent_width` (camelCase on the Node side, with a declarative
  `indent_width=`/`indentWidth` kwarg/option on `CodeEditor`) reach
  `EditorWidget::decorations`/`decorations_mut`, `bracket_match::find_match`
  and the per-widget indent-guide width. `CodeEditor`'s Python and Node
  demos show a diagnostic, an inline annotation and indent guides.
- `EditorWidget::set_annotation` (replaces a line's existing inline
  annotation), `EditorWidget::bracket_match` (the cursor's bracket pair in
  buffer positions), `EditorWidget::indent_width`/`set_indent_width`,
  `DiagnosticSeverity::name`/`from_name`/`ALL` and
  `DecorationId::into_raw`/`from_raw` (#4025).
- `quadraui-py`'s and `quadraui-node`'s `CodeEditorHandle`/`CodeEditor` gain
  structured find/search and prompt control (#4026): `open_search`/
  `cancel_prompt`/`get_prompt_kind`/`get_prompt_input`/`get_prompt_cursor`
  (`openSearch`/`cancelPrompt`/`getPromptKind`/`getPromptInput`/
  `getPromptCursor` on the Node side) reach
  `EditorWidget::open_search`/`cancel_prompt`/`prompt_kind`/`prompt_input`/
  `prompt_cursor`, so a host can open/close the built-in `:`/`/`/`?` prompt
  and paint its own typed-so-far text and cursor without synthesizing a
  trigger key. `CodeEditor`'s Python and Node demos show a Ctrl-F-triggered
  forward search and the prompt's own line in the status bar.
- `quadraui-py`/`quadraui-node` `CodeEditor`: shared documents and read-only
  mode. `Document.share()` returns a second `Document` on the same buffer
  (its own cursor, mode, folds and decorations; one text and one undo
  history), with `shares_document_with`/`sharesDocumentWith` to test it;
  `get_read_only`/`set_read_only` (`getReadOnly`/`setReadOnly`) and
  `CodeEditor(read_only=)` (`{ readOnly }`) refuse edits while keeping
  navigation, selection, search and copy working. The parity table in
  `docs/CODE_EDITOR_BINDING_PARITY.md` lists these, and a test in each
  binding now also fails when a public `Document` method has no row there
  (#4027).
- `ToolbarButton::Stack { items, rows }`: a `ToolbarButton::Group` child that stacks small buttons into columns of `rows` (2 or 3), so a stack spans exactly the height of a `ButtonSize::Large` button beside it — the Excel ribbon's Cut/Copy/Format Painter column. Each inner button is its own group child (own `ToolbarHit::Button` id, hover/press/focus/active paint, column-major `group_leaves` index order) on TUI and pixel backends; `Toolbar::measure` grows a row per stacked button, and the group degrade ladder applies (icon-only drops the stack's labels, flat splices its buttons into one row). New `group_leaves`, `group_content_rows` and `stack_row_span` helpers, and `tui_toolbar_stack` / `gtk_toolbar_stack` examples (#4029). **Provisional:** frozen at this surface (no new capabilities); it will delegate to a standalone widget once the container work lands (#4114).
- `ToolbarButton::SplitButton` — a ribbon split button (Excel's Paste,
  Sum, Sort & Filter) whose body runs an action and whose `▾` chevron
  opens a menu, sharing one pill, one hover/pressed look and one focus
  stop (#4030). Clicks hit-test to the new `ToolbarHit::SplitButton { id,
  part }` with `ToolbarSplitPart::{Primary, Menu}`; the body reports
  `ToolbarEvent::ButtonClicked` and the chevron `ToolbarEvent::MenuRequested`
  (Alt+Down from the keyboard). Same `Large`/Normal sizes (via `spec`)
  and `Group`/`Stack` placement as an `Action`; paints `[ Paste │▾]` on
  TUI and a pill with a divided trailing `▾` on GTK/macOS/Win-GUI. Also
  adds `ToolbarItemKind::SplitButton`, `split_primary_action`,
  `ToolbarLayout::split_chevron_extent`, and the `tui_toolbar_split` /
  `gtk_toolbar_split` demo.
  **Provisional:** frozen at this surface (no new capabilities); it will
  delegate to a standalone `SplitButton` once the container work lands
  (#4114).
- `ToolbarButton::Combo` — a dropdown combo toolbar item (Excel's Font,
  Size and Number Format boxes) holding a `ComboBox`, with a fixed or
  flex `width`, the current value, a `▾` chevron, optional typing
  (`editable`), and a popup list opened through the bar's own
  `Interactive::popups`, so it paints and routes on every backend. TUI
  paints it as a bracketed `[Calibri ▾]` cell. New `ToolbarEvent`
  variants `ComboOpened`, `ComboChanged`, `ComboHighlighted`,
  `ComboCommitted` and `ComboCancelled` name the item's id, and
  `Toolbar::apply_combo_event` applies them. New `ToolbarHit::Combo` and
  `ToolbarItemKind::Combo`. Demo: `tui_toolbar_combo` / `gtk_toolbar_combo`
  (#4031).
  **Provisional:** frozen at this surface (no new capabilities); it will
  delegate to a standalone combo once the container work lands (#4114).
- `ButtonSpec::indicator` / `Button::indicator`: an optional `Color`
  swatch painted under the icon (#4032) — the Excel-style font-colour/
  fill-colour toolbar button that shows the colour a click would apply.
  On a pixel surface it fills a thin bar flush with the button's bottom
  edge (or, on a stacked `ButtonSize::Large` action, in the reserved gap
  between the icon and label rows); on a cell grid it tints the icon
  glyph's own cell background, since a terminal row has no spare row to
  paint a bar into. `None` by default and suppressed while `disabled`.
  A `ToolbarButton::SplitButton`'s own `spec.indicator` — the colour
  buttons' own shape, since Font colour and Fill colour are split
  buttons with a swatch popup — paints the same way at every size,
  top-level or as a `Group` child, not just the `Large`-stacked form.
- `quadraui-text` adds typed ids beside `Effect`'s string payloads:
  `ModeId` (`Normal`, `Insert`, `Replace`, `Visual`, `VisualLine`,
  `VisualBlock`) and the `CommandId` newtype (with constants for the
  commands the engines emit: `GO_TO_DEFINITION`, `GO_TO_REFERENCES`,
  `WINDOW`, `OPERATOR_FUNC`, `INDENT`, `GO_TO_LINE`, `WRITE`). The
  `Effect::mode_changed`/`Effect::host_command` constructors build the
  existing `ModeChanged`/`HostCommand` variants from them, and
  `Effect::mode_id`/`command_id`/`command_args` read them back. The
  string variants are unchanged. `quadraui-vim` adds `Mode::id` (and
  `From<Mode> for ModeId`), `quadraui-editor` adds
  `KeymapCommand::command_id`/`to_effect`, and the vim, VS Code and ex
  emitters now build their effects through the typed constructors (#4046).
- `DataTable`'s `ColumnFocused` is now reported for a body-cell press (left,
  right or any other button) and a double-click, not just Left/Right —
  resolved from the same `DataTableLayout` paint uses, ahead of the row
  event (`RowSelected`/`RowDoubleClicked`/`ContextMenuRequested`/`RowClicked`)
  so an app can drive a per-cell action without re-deriving the column from
  `position` and the column widths. `@quadraui/node`'s `Table`/`TableBody`
  gained `onColumnFocus(col)`, and `onContextMenu`/`onActivate`/`onClick`
  gained a trailing `col` argument; `quadraui.app.Table`/`TableBody` gained
  the matching `on_column_focus`, with `on_context_menu`/`on_activate`/
  `on_click`'s own trailing `col` accepted only by a callback whose
  signature declares it (#4062).
- `DataTable::editing: Option<Box<CellEditState>>` and five new
  `DataTableEvent` variants (`CellEditRequested`, `CellEditStarted`,
  `CellEditChanged`, `CellEditCommitted`, `CellEditCancelled`) add
  keyboard-triggered inline cell editing to `DataTable`: F2 at the
  keyboard column cursor requests an edit, typing edits the buffer
  through the shared single-line edit session, Enter/Tab commit it,
  Escape cancels. TUI paints the active edit's buffer and caret over the
  cursor cell through the same overlay `CellGrid::editing` uses. A mouse
  double-click into edit, and GTK's own paint, follow in later issues
  (#4063). `DataTableEvent` is now `#[non_exhaustive]`.
- `DataTable`'s inline cell edit (`DataTable::editing`) now paints on GTK/macOS/Win:
  the active edit's buffer, caret and selection paint over the cursor cell,
  clipped to it, through the same pixel overlay `CellGrid::editing` paints
  through. `CellGrid`'s own GTK/macOS/Win paint now shows its inline editor
  too, which had no pixel paint of its own until now (#4064).
- `quadraui_editor::Editor` gained `mappings`/`set_mappings`/`mappings_text`
  accessors for its live `:map`/`:unmap`-maintained `MappingTable`, and
  `app::editor::EditorWidget` gained `mappings_text`/`set_mappings_text`
  mirroring them through the session, so a host can serve `:Keymaps`'
  `KEYMAPS_EDIT_COMMAND` `HostCommand` effect as an editable buffer and
  persist/reload the table across restarts (#4068).
- `DataTable` now opens its inline cell edit on a double-click, not just
  F2: a double-click self-seeds `DataTableEvent::CellEditStarted` with
  the clicked cell's own text and the caret under the pointer, resolved
  through the column `#4062` added to pointer presses — the same mouse
  behaviour `CellGrid`'s own click-to-edit already has. Reported
  alongside the existing `DataTableEvent::RowDoubleClicked`, so a host
  that only listens for "open this row" keeps working unchanged.
- `app::editor::EditorWidget` gained `take_unhandled_keys`, draining every key chord the active keymap declined (vim's `ZZ`/`ZQ`, an unbound key, …) since the last call, the same way `take_host_commands` drains unknown `:`-style commands — an app can now bind `ZZ`/`ZQ` (or any other chord this crate reports no binding for) to its own save/close behaviour (#4089).
- `show_overlay`/`showOverlay`/`show_overlay`'s `"context_menu"` anchor
  argument now also accepts a trigger rect (`{x, y, width, height}` with a
  positive `width`/`height`, or a `(f32, f32, f32, f32)` tuple with a
  positive third/fourth component in Python) in addition to the existing
  point shape (#4093): the menu opens flush against the rect's bottom
  edge, auto-flipping above it when there's no room, via
  `ContextMenuController::open_at`/`InteractionEngine::open_context_menu_at`.
  A point anchor keeps opening unchanged.
- `Syntax` now runs every parse — including the first parse of a new
  buffer — under a time budget (#4115): `Syntax::parse_budget`/
  `set_parse_budget` (`Some(DEFAULT_PARSE_BUDGET)` by default, `None` to
  disable), `Syntax::set_parse_clock` to inject a `ParseClock` (mainly for
  tests, which need a deterministic step count rather than wall time —
  the default `SystemParseClock` works under `wasm32-unknown-unknown` too).
  A parse that runs out of budget is cancelled: `Syntax::text` already
  reflects the edit, `Syntax::tree` stays the previous tree (`tree.edit()`-ed
  for it, not reparsed), `Syntax::is_stale` reports `true`, and
  `SyntaxReparseOutcome::Stale` is returned instead of `Full`/`Incremental`.
  `Syntax::continue_parse` gives a stale parse one more bounded slice,
  resuming exactly where tree-sitter left off, until it finishes with the
  same outcome a fresh unbounded parse would have produced. A further edit
  arriving before that happens folds into the pending parse rather than
  losing the first edit's effect.
- `:set number`/`:set nu`/`:set nonumber`/`:set number!`/`:set number?` and
  the same forms for `:set wrap` no longer answer `E518: Unknown option` —
  `quadraui_editor::ex::execute_line` surfaces each as an
  `quadraui_editor::view_option::ViewOptionCommand`, the same
  `Effect::HostCommand` shape `keymap` already gets (#4116). `EditorWidget`
  applies the change straight to its own line-number gutter and
  `quadraui_editor::View::wrap` (which resets horizontal scroll when wrap
  turns on) through the new `EditorWidget::apply_view_option_command`,
  answers `:set number?`/`:set wrap?` with `number`/`nonumber` or
  `wrap`/`nowrap` as vim does, and still reports every change through
  `EditorWidget::take_host_commands`, so a host with more than one
  `EditorWidget` can mirror the setting onto its other editors or persist
  it. A host using `quadraui-editor` without `EditorWidget` parses the
  `view.number`/`view.wrap` command ids itself with
  `ViewOptionCommand::from_command`.
- `quadraui::Container`: a generic widget holding any `DynWidget` children,
  laid out as a `Row`/`Column` (reusing `layout::stack::stack_rects`) or a
  `Grid` (reusing `layout::resolve_grid_tracks`), nesting to any depth
  (#4118). `Primitive::children`/`DynWidget::children` (defaulted to empty)
  let a caller walk the resolved tree — each child paired with its own
  rect and layout — without a second layout pass.
- `RowActionTree` (`quadraui::compose::row_action_tree`, wire kind
  `row_action_tree`) paints a `TreeView` with per-row `RowAction` buttons
  (an id, an `Icon`, an optional tooltip, and a `RowActionVisibility` of
  `OnHover` or `Always`), keyed by row path in `TreeRowActions` and drawn at
  the row's right edge, before the badge (#4139). A click on one reports
  `TreeEvent::RowAction { path, action_id }` instead of activating,
  selecting, or expanding/collapsing the row, and the row text truncates
  before the reserved action columns. `TreeView` and `TreeRow` are
  unchanged. TUI paints and hit-tests the buttons (`tui_tree_row_actions`
  example). The Node/Python `Tree` nodes take `rowActions`/`row_actions`
  and expose `onRowAction`/`on_row_action`.

### Changed
- `Chat` on a pixel backend now insets its transcript rows by `Style::row_padding_x`, indents turn bodies two columns (`2 × char_width`, not 2px) past their role header, and leaves half of `Style::padding` between the transcript and the hint/input block. TUI layout is unchanged.
- `quadraui` now depends on the 0.2.0 editor-layer crates (`quadraui-text`,
  `quadraui-vim`, `quadraui-edit`, `quadraui-editor`, `quadraui-syntax`),
  their one breaking batch, so `quadraui::app::quadraui_editor` re-exports
  the 0.2 API: `quadraui_text::Modifiers` and `quadraui_editor::ExState`
  are `#[non_exhaustive]` (build them with `Modifiers::CTRL | …`/the
  `with_*` builders and `ExState::new().with_*`), `quadraui_vim::HostContext`
  drops the deprecated `fold_query`/`abbrev_lookup` function pointers (use
  `HostContext::hooks`) and its `autoindent` becomes the `'autoindent'`
  `bool`. Each crate's own `CHANGELOG.md` carries the migration note
  (#4048).
- `CellGrid`'s edit-cell paint helper now takes text, caret and style parameters instead of `&CellGrid`, so other widgets (`DataTable`) can paint an inline edit cell through the same code. No behaviour change for `CellGrid`.
- `Chat` on a pixel backend now leaves half of `Style::padding` between the hint line and the input box below it, and insets the hint text to line up with the input box's own content edge instead of the panel edge. TUI layout is unchanged.
- The markdown renderer (`compose::markdown::render_markdown_to_styled`) now
  renders nested lists (indent + marker per level) and pipe tables (aligned
  columns, bold header row, malformed tables left as text) (#4096). A new
  `wrap_rendered_markdown` re-wraps an already-parsed `RenderedMarkdown`
  without re-parsing its source, and `markdown_rows` wraps it into
  `MarkdownRow`s (spans/scale/indent) for a widget to paint — the shared
  word-wrap seam the TUI and GTK `Markdown` widgets both build on.
- `Markdown`'s TUI story now wraps body text at word boundaries to the
  widget's own width (re-wrapping on resize), renders nested bullet/ordered
  lists and pipe tables in cells instead of raw source, keeps a heading to
  one bold row, and scrolls to the last line of a document that mixes
  headings with wrapped text (#4097). `scroll_offset`, link hits and the
  a11y tree stay in agreement with what's painted; `RenderedMarkdown::links`
  (via `wrap_rendered_markdown`/`render_markdown_to_styled_wrapped`) is now
  remapped onto the wrapped row that still holds each link's text, instead
  of being dropped by wrapping.
- `Markdown`'s GTK story (and, through the same shared painter, macOS and
  Win) now paints headings at their scaled size in rows tall enough for
  them instead of squeezing bigger glyphs into a body-sized row, body text
  in the proportional UI font, and fenced-code-block lines in the editor
  font, with padding between the widget's edge and its text (#4098).
  `MessageList` gained `layout_scaled` (variable row heights) and a
  `MessageRow::font_role` field; its shared pixel painter is the one
  implementation both `Markdown` and `Chat`'s transcript paint scaled rows
  through.

### Fixed
- `quadraui-binding-core`'s `natural_size` now reports a `Tabs` layout
  node's strip height plus its selected tab's own content height instead
  of `NaturalSize::NONE` (#3684), so a `Tabs` with `size: "content"` no
  longer collapses to zero rows.
- `ShellConfig::title` is no longer silently inert on TUI (#3749):
  `has_title_bar: true` with no app-painted title-bar content now shows the
  configured title in the band by default, since TUI has no native window
  to carry it the way GTK/macOS/Win's `RunConfig` does. An app that paints
  its own content into `ShellLayout::title_bar_bounds` (a `render_content`
  override, or `quadraui-node`'s `titleBarView`) still overrides the
  default, as before.
- `quadraui-syntax` highlighting for an `EditorWidget` with
  `with_language` no longer costs `O(document size)` per frame or per
  edit (#3781): `Syntax::visible_line_highlights` queries and caches
  (by edit version) only the buffer lines a frame's own row plan shows,
  instead of `line_highlights` re-extracting captures over the whole
  document on every call; `Syntax::apply_edit`/`reparse_with_edit` no
  longer copy the whole document's text twice per edit; undo/redo feed
  `Document::restore`'s own already-owned text straight into
  `Syntax::reparse_incremental_owned` instead of making a second copy of
  it; and `Document::attach_syntax` leaves a document past
  `Document::SYNTAX_MAX_BYTES` as plain text instead of running a first
  full parse on it.
- `quadraui-editor`'s `:` command line, `:map`/`:unmap` mappings and the
  `/`/`?`/`*`/`#`/`n`/`N`/`gn` search state now live on
  `quadraui_editor::Editor` itself (#3784), reachable through
  `Editor::run_command_line`/`Editor::submit_search`/`Editor::dispatch_key`
  from any L2-only host, not just `quadraui::app::EditorWidget`. This also
  fixes two bugs in the widget: `n`/`N` no longer repeat a stale,
  widget-only copy of the last `/`/`?` search instead of whatever `*`/`#`/
  `gn` last searched for, and `:set sw=2`/`:set ic` and the other options
  the vim and VS Code engines already read now reach the active keymap
  immediately instead of only taking effect after the next keymap swap.
- `EditorWidget` now reads and writes the real Windows clipboard by
  default on a `win` build (#3886): `default_os_clipboard` picks
  `crate::win::services::WinClipboard`, the same way `tui`, `gtk` and
  `macos` already default to their own backend's clipboard, so copy, cut,
  paste and vim's `"+`/`"*` reach the system clipboard on Windows with no
  `install_os_clipboard` call from the host required.
- `runtime::focused_stop_rect` now returns `None` while
  `FocusTree::is_focus_visible` is `false` (#3952): a mouse click focuses a
  widget without showing the ring, matching the VS Code convention
  `FocusTree::set_focus` already documents, but every run loop
  (`tui::run`, `gtk::run`, `win::run`, `macos::run`) painted the ring
  around the whole focused widget anyway. Tab/Shift-Tab still shows the
  ring, and an explicit `set_focus_visible(true)` still forces it.
- New `Backend::set_focus_visible` method, delegating to
  `FocusTree::set_focus_visible` on every backend: the way a host outside
  this crate (the Node/Python bindings' `InteractionEngine`) shows the
  ring again after moving focus by keyboard through `Backend::set_focus`
  alone, which always hides it. `quadraui-binding-core`'s own Tab/Shift-Tab
  out of a per-child-stop widget (`List`, `RadioGroup`, `Form`, …) now
  calls it, so the ring still shows on the stop that move lands on.
  A host's programmatic `focus(id)` (binding-core's deferred `SetFocus`) and
  a directly dispatched `FocusChanged(Some(id))` still go through
  `Backend::set_focus` alone, so they focus without showing the ring, the
  same as a click.
- `quadraui-editor`'s `:s` now records its replacement with `~` already
  expanded (Vim's `regtilde`), so a later `~` or `g&` reuses the text that
  was substituted, and a `&` inside the previous replacement still means
  the new match. The `&` flag with no previous substitution runs with no
  flags, as Vim does, instead of failing with a made-up E35. `:s` also
  reports the cursor's landing spot on the last substituted line's first
  non-blank as a jump, so an `Editor` view's cursor follows it (#3955).
- A binding `Tabs` layout node (`@quadraui/node` `Tabs(...)`, Python `Tabs`)
  sizes its tab strip through the same `Workspace::strip_height` every
  in-tree tab strip (`compose::TabGroup`) sizes against, instead of a
  hard-coded `3.0 * line_height` (#3958): a TUI strip is one row, not
  three, and a pixel backend's strip follows `Style::tab_height` (and a
  `set_style` override) rather than three editor line heights.
- On TUI, the theme now owns the whole frame by default (#3959): any cell no
  widget painted, and any cell painted with `CellStyle { bg: None, .. }`/
  `fg: None`, now shows `Theme::background`/`Theme::foreground` instead of
  the terminal's own default background/foreground (`RatatuiColor::Reset`,
  SGR `49`/`39`). An app that wants the terminal's own default background on
  purpose (e.g. a transparent terminal window) opts out via
  `tui::run::RunConfig::fill_theme_background` (or
  `RunConfig::transparent_background()`), or
  `tui::backend::TuiBackend::set_fill_theme_background` directly.
- `ShellView`'s title bar no longer reserves a blank row under a one-row
  `titleBarView` (e.g. a `MenuBar`) on TUI (#3960): `ShellConfig`'s/
  `ShellView`'s default `title_bar_height_lh` (`1.5`, a pixel-backend value)
  now floors to whole rows on a cell grid instead of rounding, so the
  default lands on one row instead of snapping up to two. Pixel backends
  are unaffected.
- `quadraui-syntax` parses from a chunked text source through
  tree-sitter's own `parse_with` callback (#3972) —
  `Syntax::reparse_with_edits_from_chunks`, fed `RopeBuffer::chunk_at_byte`
  — instead of requiring a `String` already assembled whole; and
  `Document::undo`/`Document::redo` feed the exact `InputEdit`s an undo
  group's own edits recorded (inverted and reversed for undo,
  `Syntax::invert_edit`) straight to the tree, instead of
  `Document::restore` rebuilding the whole document's text and diffing it
  against the previous one. A single-edit or grouped undo/redo on a
  100k-line file no longer costs `O(document size)`.
- `TextDisplay` (and the bindings' `Text`, which paints through it) no
  longer wraps a line that fits its slot (#3977): `content_budget_cols`
  only reserves the wrap-continuation-marker gutter when the line's
  timestamp-less span text doesn't already fit the raw column budget — a
  line narrower than or exactly as wide as its slot renders on one row,
  with no `↳` marker reserved for a continuation row it never draws.
- A hover tooltip for a `Toolbar` button now anchors to what the bar paints
  for that button — its pill on a pixel backend, its label row on a
  terminal — instead of the button's whole hit slot, so a toolbar filling a
  taller band (a `title_bar` leaf in the window's title band) shows the
  tooltip directly below the button, or directly above it when there is no
  room below, wherever in the button the pointer rests. New defaulted
  `Interactive::sub_region_anchor` (and its `DynWidget` counterpart) lets
  any widget name the painted rect a sub-part's popup anchors against.
- `:s` now matches a pattern that spans lines (a literal `\n`, or a
  `\_`-prefixed atom/class) against a multi-line window instead of one
  document line at a time, so `:s/foo\nbar/baz/` and `:s/foo\_sbar/baz/`
  can match and merge the lines they cross (#4007).
- `TextDisplay::measure` reports the row pitch widened for a style
  override's `font_size` (`resolved_row_pitch`), the same pitch
  `Primitive::layout` and the pixel paint path already use (#4012), so a
  display vertically centred in a taller slot is given a box tall enough
  for the row it actually paints, instead of one row silently dropping as
  an overflow of a too-short box.
- A `ToolbarButton::MenuButton` nested in a `Group` paints its label and
  `▾` on every backend and is clickable — reporting
  `ToolbarEvent::MenuRequested` anchored at its own slot — instead of
  painting a blank, inert slot (#3894, #4030). Its a11y node reads as a
  button instead of presentation.
- A `Large` `ToolbarButton::SplitButton` whose slot is only one row tall
  (a 1-row TUI bar, a vertical rail, or a `Group` child with no spare
  row) now still hit-tests its own body as `ToolbarSplitPart::Primary`,
  with only the trailing chevron strip as `ToolbarSplitPart::Menu` —
  every click used to land on `Menu`, so the primary action was
  unreachable by pointer whenever the slot fell back to its single-row
  `[ … ▾]` shape (#4030).
- `RopeBuffer::apply` no longer panics on an `Edit` variant it hasn't been
  taught yet (`Edit` is `#[non_exhaustive]`): it now leaves the buffer
  untouched and returns success instead of hitting `unreachable!` (#4047).
  `EditorWidget::try_set_text` reports a failed whole-buffer replace as a
  `Result` instead of silently dropping it; `EditorWidget::set_text` keeps
  its existing infallible signature and discards the same `Result` itself.
- `DataTable`'s TUI cell painter honours a cell span's `bg`: a cell whose spans all share one `bg` tints its whole column width (padding included, separators excluded), mixed `bg`s tint each span's own glyphs, and selection/hover still win over a cell's `bg`.
- `DataTable`'s pixel cell painter (GTK, macOS, Win) honours a cell span's `bg`: a cell whose spans all share one `bg` tints its whole rect (padding included, separator excluded), mixed `bg`s tint each span's own run, and a selected or hovered row keeps its own row colour instead.
- `app::editor::EditorWidget`'s built-in `/`/`?` search prompt now opens in vim's Visual/VisualLine/VisualBlock modes, not just Normal: typing shows the pattern live, Enter extends the selection to the match and stays in the same Visual mode, and Escape leaves the selection exactly as it was — matching the `:` prompt's own Visual-mode support (#4089).
- `quadraui-syntax` no longer freezes the thread handling a key while
  tree-sitter's error recovery chews on briefly invalid text (#4115): every
  parse, including the first parse of a new buffer, is cancelled once it
  exceeds `Syntax::parse_budget` (8 ms by default), leaving the text current
  and the previous tree's colours moved with the edit until
  `Syntax::continue_parse` finishes it.
- `Syntax::node_at`, `enclosing_scopes`, `children_of_scope`,
  `top_level_scopes` and `fold_range_at` no longer read a stale tree's
  positions against newly edited text while a budgeted parse is still
  pending (#4115): each returns its "nothing parsed yet" value
  (`Err`/empty `Vec`/`None`) until `Syntax::continue_parse` catches the
  tree back up, and highlight spans taken from a stale tree are clamped to
  the current text and to char boundaries, so slicing with them never
  panics.
- `compose::markdown::wrap_rendered_markdown` no longer panics on a wrapped line whose rows aren't verbatim slices of its text (a collapsed whitespace run next to multibyte chars), and a link on such a line maps to a byte range inside its row's own text.
- `Markdown` on a pixel backend (GTK, and through the same shared painter
  macOS and Win) now word-wraps long paragraphs, headings and list items to
  the widget's own padded width, measured through the real font and weight
  instead of a character count (#4140) — a heading or `**bold**` run
  measures wider than its regular weight, so a bold row wraps before it
  would overflow the widget, and a wrapped heading's continuation rows
  keep its own scale instead of shrinking to body size; a pipe table now
  paints in the editor (monospace) font so its columns line up in every
  row, including a bold header, instead of drifting out of alignment on
  the proportional UI font. Fixes a latent `MessageList` bug where an
  editor-role row's cursor advanced by its chrome-font measured width
  instead of its editor-font one, the root cause of the table
  misalignment.

## [0.26.0] - 2026-12-28
### Added
- `ToolbarEvent::MenuRequested`/`OverflowRequested` now carry `rect` — the
  clicked `MenuButton` pill's or `»` overflow affordance's own painted
  bounds, in surface-absolute coordinates — so a host can anchor the
  opened `ContextMenu` without re-deriving the item's position itself
  (#3647). `quadraui-py`'s `ToolbarStrip(on_menu=..., on_overflow=...)`
  and `quadraui-node`'s `ToolbarStrip({ onMenu, onOverflow })` now pass it
  as a second argument; the original single-argument
  `on_menu(id)`/`on_overflow(id)` (Python) shape still works unchanged.
- `EditorWidget::selected_text` is now public, and the Python and Node
  `CodeEditor`/`Document` bindings expose `undo()`, `redo()`, `cut()`,
  `copy()`, `paste(text)`, `select_all()` and `selected_text()`, so a
  host's Edit menu can drive a `CodeEditor` session directly, with no
  key to synthesize.
- `MultiSectionView` sections can now hold a `DataTable` body
  (`SectionBody::Table`), sized and scrolled by the view's own shared
  per-section gutter; the Python and Node bindings gained a
  `MultiSectionView` node constructor plus a `TableBody` section-body
  helper (`quadraui.app.MultiSectionView`/`TableBody`,
  `@quadraui/node`'s `MultiSectionView`/`TableBody`).
- `TreeTableModel` (the `tree_table_controller` wire descriptor) and
  `TreeTableController::set_cell_padding_x` take `cell_padding_x`, forwarded
  to the flattened `DataTable::cell_padding_x` — pixels on GTK/macOS/Win,
  whole cells on TUI — so a right-aligned column keeps a gap before the next
  column's text. The Python `TreeTable(cell_padding_x=...)` node passes it
  through.
- `DataTable`/`TreeTable` context-menu and other-button click events
  (`DataTableEvent`/`TreeTableEvent::ContextMenuRequested`, `RowClicked`,
  and the `TreeTableController`/`TreeTableModel` wire counterparts of
  `ContextMenuRequested`) now carry `col: Option<usize>`, the column
  under the pointer, alongside `idx`/`position` (#3905).
- `ToolbarEvent::OverflowRequested` now carries `hidden: Vec<WidgetId>` --
  every top-level button `ToolbarOverflow::Menu` dropped to make room for
  the `»` affordance, in original bar order (`ToolbarLayout::overflowed_ids`)
  -- and the Python `ToolbarStrip` helper exposes `overflow_priorities`, so
  an app can build a priority-based overflow menu without re-running the
  bar's own width budget (#3907).
- `PaintSurface::surface_draw_text_run_font`/`surface_measure_text_font` paint
  and measure text against a `TextFont` (family/size/weight), defaulting to
  `surface_draw_text_run_styled`/`surface_measure_text_styled` (weight only)
  so every existing backend keeps compiling and painting unchanged.
  `PaintEnv::style_override`/`LayoutCtx::style_override` carry a node's
  resolved `StyleOverride` to paint and layout, and `TextDisplay`'s shared
  pixel painter reads it: a `font_size`/`font_weight` override now paints at
  that size/weight and reserves a tall-enough row for it, on both the pixel
  paint path and `Primitive::layout`. TUI's own story is narrower — a bold
  `font_weight` override paints bold cells, and `font_size`/`font_family` are
  ignored, since a terminal has one font. `style_override::push_ambient_style_override`/
  `pop_ambient_style_override` attach a node's override automatically to every
  `DrawsPrimitives::draw_primitive`/`draw_dyn`/`layout_primitive` call made
  inside the pushed scope, so `quadraui-binding-core`'s wire-decoded `"style"`
  key reaches a `Text` node's paint and layout with no change at the leaf's
  own call site.
- Win-GUI's `run_native(client_side_titlebar=True)` now opts a window into a
  custom caption: `WM_NCCALCSIZE` stops reserving the native caption band,
  and a `"title_bar": true` wire leaf's own bounds register as the reserved
  drag/maximize zone `WinBackend::nc_hit_test` already classified
  `WM_NCHITTEST` against, so a Python app's own title-bar leaf drags and
  maximizes the window on Windows the same way it already does on GTK and
  macOS. The default (`False`) keeps the native Windows caption exactly as
  before.

### Fixed
- A `Row`/`Column` child whose resolved size runs past the container's end (e.g. a wrapped `Text` taller than its column) is now cut at that end by `layout::stack::stack_rects`, so its overflow no longer paints over the widget below it, such as the shell status bar. An `auto_scroll` `TextDisplay` whose last line wraps taller than the viewport now shows that line from its top instead of painting nothing.
- `EditorWidget`'s per-frame `max_col` and `'hlsearch'` highlighting no
  longer cost `O(document size)`/`O(visible lines)` compiles on every
  frame regardless of whether anything changed (#3780): `max_col` reads
  `quadraui_editor::Document::max_line_chars`'s cache, recomputed only
  after an edit that could change which line is longest, and the active
  search pattern is compiled once per frame
  (`quadraui_editor::compile_search`/`line_matches_compiled`) instead of
  once per visible line.
- `quadraui-vim` resolves every Normal-mode motion through one table shared
  by operator-pending and Visual mode, so `v`/`V`/`Ctrl-V` force any motion
  (`dvG`, `dv}`, `dVf{c}`, `dv%`, `dvn`, `dv/pat<CR>`, `dv'a`, …) instead of
  cancelling the operator; `d<C-v>{motion}` no longer overwrites `gv`'s last
  selection or the `'<`/`'>` marks; Visual-mode `gn`/`gN` extend the
  selection to the next/previous match; and Visual `N%`, `[count]ge` and
  `[count]g_` honour their count. An operator over `n`/`N` or an exact mark
  (`` d`a ``, `d'a`) now sets the pcmark (`''`/`` `` ``) the same as the
  equivalent cursor motion does.
- `EditorWidget`'s per-cursor-move, per-insert and per-frame cost no
  longer grows with the document's line count (#3897): `scroll_by`,
  `scroll_to_cursor` and `descriptor` now resolve a cursor's row and
  build only the window a frame actually paints through
  `quadraui-editor`'s new `View::visible_row_count`/
  `View::visible_rows_window`/`View::row_index_for_pos`, instead of
  cloning the whole document's row plan on every call. `Document`'s
  `max_line_chars` (the longest-line bound `EditorWidget` resolves its
  horizontal scroll range from every frame) now stays current in O(1)
  through a single-line edit instead of forcing a full rescan on the
  very next read. `quadraui-vim`'s `it`/`at` text objects no longer
  flatten the whole buffer into one `Vec<char>` before scanning for the
  enclosing tag.
- A view's wrap/fold row-plan cache is now keyed on which document it was
  built for, so a cross-document jump (a vim global mark, the jumplist)
  can no longer serve a view the previous document's row plan just
  because the two happen to share the same edit-revision number.
- macOS: mouse-wheel and trackpad scrolling in engine-handled views
  (`TreeTable`/`DataTable` bodies, and every other scrollable widget) now
  moves content the same direction as Finder and every other Mac app.
  `NSEvent.scrollingDeltaY` already uses quadraui's "positive y = up"
  convention natively, and has the user's natural-scrolling preference
  baked in, but the macOS translator (`macos::events::ns_scroll`) was
  negating it as if it followed GTK/crossterm's opposite "positive = down"
  convention, reversing the scroll direction (#3902).
- `TextDisplay`'s shared native painter (GTK, macOS, Win-GUI) now paints
  `StyledSpan::bold`/`italic`/`underline` through
  `PaintSurface::surface_draw_text_run_styled`, instead of dropping the
  styling and painting every span in the plain weight. Width measurement
  goes through `surface_measure_text_styled` so a bold span's layout
  agrees with what it paints.
- GTK now paints a node's `style` `font_size`, `font_weight` and
  `font_family` (#3917): `GtkBackend` (and its editor-font twin) override
  `PaintSurface::surface_draw_text_run_font`/`surface_measure_text_font`
  with a Pango `FontDescription` derived from the role font, so a
  `style: { font_size: 20 }` heading paints, and lays out, at 20px instead
  of the chrome size.
- `ContextMenuController::open` now snaps its anchor to the nearest whole
  native unit before resolving the menu's placement (#3921): an anchor
  derived from another widget's painted center (a fractional cell row on
  TUI) could register a `ModalStack` hit rect that drifted away from what
  actually painted, so a click on the visibly open menu fell through to
  the shell chrome underneath (the sidebar divider, in the reported case)
  instead of activating the item.
- `DataTable`'s `ColumnWidth::Content { min, max }` now measures a column's
  cells, not just its header title (#3923): the layout's `Content` arm
  measures every sampled cell's text through the same measurer the header
  uses (the first 200 rows the table holds, or the whole materialised band
  for a windowed table) and sizes to whichever is widest, so a column whose
  values are longer than its title paints them in full instead of cutting
  them off at the title's width.

## [0.25.1] - 2026-12-26
### Added
- `quadraui-node`'s `TabOptions` gains an `icon?: Icon` field, and the
  `"tabs"` layout wire node's per-tab entries now accept an `"icon"` key
  (the same `Icon` dict shape every other leaf accepts), threaded onto
  `TabBar::icons` — a per-tab leading icon no longer requires dropping to
  a raw `tab_bar` leaf (#3877).

### Fixed
- `quadraui-vim` fixes a batch of small text and cursor differences from
  Neovim (#3776): `J` no longer adds a stray space onto a blank current
  line or drops the space before a closing `}`; `c}`/`d}` on the buffer's
  last paragraph now takes its final character; `dd`/`yy` land the cursor
  on the display column `'startofline'` expects rather than the character
  column; `Vp`/`vp` with an empty register still deletes the selection the
  way a real put of zero characters does; `u`/`U` restore the cursor to
  where it sat before the specific change being undone (not the edit's own
  `` `[ `` mark), fixing `ddu` and an Insert session's own `u`, and a `@{reg}` or `.` that
  replays several changes counts as one step, so later `u`s stay in line; an arrow
  key mid-Insert now starts a new undo step (`ifoo<Left>bar<Esc>u` undoes
  only `bar`), because `quadraui-editor`'s per-key undo wrap now commits a
  keymap group when it ends instead of holding it open until the key
  returns; blockwise Visual's
  operators (`d`/`y`/`c`/`r`/`<`/`>`/`Ctrl-A`/`I`/`A`) select by display
  column instead of character column, so a tab earlier in a row no longer
  shifts the block onto the wrong characters of that row; and `cc`/`S`
  drop the indent they kept when `<Esc>` closes the session with nothing
  else typed onto the line, matching `'autoindent'`.

## [0.25.0] - 2026-12-26
### Added
- `quadraui-node`'s `Table`/`TreeTable` app nodes gained `minTotalWidth`,
  `hScroll` and (on `Table`) `showScrollbar` options, wired to
  `DataTable::min_total_width`/`h_scroll`/`show_scrollbar`; a narrow
  viewport now scrolls horizontally instead of crushing a `Flex` column to
  one cell. `TreeTableModel`/`TreeTableController` gained the matching
  `min_total_width`/`h_scroll` fields, forwarded to the flattened
  `DataTable` (#3671).
- `quadraui-node`'s `Tabs()` helper forwards `scrollOffset`, `focusedIndex`,
  `chrome` and `showTabClose`, and the `"tabs"` layout wire node now accepts
  a `"chrome"` key (decoded into `TabBar::chrome`, the same slot a standalone
  `"tab_bar"` leaf fills) — the active-tab frame, keyboard-focus ring and
  scroll position a tab strip needs no longer require dropping to a raw
  `tab_bar` leaf (#3680).
- `TabBarEvent::ContextMenuRequested { index, position }` on a right-click and
  `TabBarEvent::TabMiddleClicked { index }` on a middle-click, so a tab's
  context menu and middle-click-to-close carry which tab they landed on
  instead of only reaching an app as `{MouseDown: {button: "Right", ...}}`
  with no tab index (#3681).
- Split dividers can paint in a double (`║`/`═`) or heavy (`┃`/`━`)
  line family on a cell grid, with that family's junction glyphs:
  `Split::divider`, `SplitTree::with_divider`/`SplitTree::divider_lines`,
  an optional `"divider"` key on the `"split"` and `"split_tree"` wire
  nodes, and a `divider` option on `quadraui-node`'s `Split`
  (`"square" | "rounded" | "double" | "heavy"`). `BorderSet` now derives
  `Default` (`Square`) and `Serialize`/`Deserialize` (snake case) (#3687).
- `UiEvent::ToastDismissed(WidgetId)`: clicking an in-canvas `Toast`'s dismiss
  `×` now reports the closed toast's own id, so an app can drop whatever
  record it kept of it (e.g. an auto-expire timer) instead of only ever
  seeing a raw mouse event with no widget (#3696).
- `MessageDialog` buttons answer a keyboard mnemonic: a button whose label ends in a one-character `(x)` hint (e.g. `"Defer (n)"`) is activated by pressing that key, case-insensitively and without Ctrl/Alt/Cmd, exactly like a click. New `DialogButton::mnemonic` and `Dialog::mnemonic_button_id` expose the parse. Reaches `@quadraui/node`/`quadraui-py` `message_dialog` overlays unchanged.
- `quadraui-vim`: read accessors for pending keys and count, the recording register, the last search, marks, the jump list and the last change; global marks and jump-list entries carry a document identity, so `` `A `` and `Ctrl-O` emit an `Effect::Jump` naming another file. `VimEngine::push_jump`, `Keymap::record_jump` and `View::record_jump` let a host record its own jumps. `EditorWidget`'s `/`/`?` searches, `n`/`N` and `:<n>` line jumps now push the jump list, so ` `` ` and `Ctrl-O` return from them.
- `quadraui::app::install_os_clipboard` lets a host install its own
  `Clipboard` (a test's in-memory fake, or a backend's real platform
  service) as the OS leg every `EditorWidget` on the current thread
  reaches through, instead of the one `EditorWidget` defaults to on first
  use. `EditorWidget::take_copied_text` reports the text a keymap-driven
  copy (VS Code's `Ctrl+C`/`Ctrl+X`, vim's `"+`/`"*` yanks) or a menu
  action (`EditorWidget::copy`/`cut`) just left on the clipboard, so a
  host can show its own copy confirmation;
  `EditorWidget::take_copied_event` wraps that same drain as
  `UiEvent::TextCopied` for a host built directly on `AppLogic` to
  dispatch exactly as the runtime's own Ctrl-C interception does for a
  plain text field's copy. `TuiDriver::install_clipboard` swaps the
  backend's system clipboard for an in-memory fake, so a driver test can
  exercise the runtime's Ctrl-C/Ctrl-V interception (#3782).
- `EditorWidget::register`: reads a register's current content (text
  plus its linewise flag) from the active keymap — under vim keys, the
  unnamed register (`"`) after a `y`/`d`, a named one, a numbered one, …
  — for a host reading back what an edit just wrote (#3805).
- `TreeTableController`/`TreeTableControllerDescriptor`: `TreeTableNodeData::children_window`
  (wire `children_window`) windows a single branch's own `children` the same
  way the model's own `items_window` already windows its top-level `nodes`,
  so a branch with far more children than fit on screen (a grouped layout's
  one expanded section, say) costs no more to flatten or send across a
  binding than the loaded slice itself. `TreeTableModelEvent::ChildrenWindowRequested`
  (`quadraui-node`'s `TreeTable`'s `onChildrenWindowRequested`) asks for more
  of that branch's children the same way `RowsRequested`/`onRowsRequested`
  asks for more top-level nodes. The loaded children are padded with at most
  `WINDOW_PAD_ROWS` placeholder rows on each side, so wheel, keyboard and
  scrollbar scrolling reach every child of the branch, and the scroll stays
  on the same child when an answer moves the loaded slice (#3822).
- `ComboBox::padding_x` (`Option<f32>`, serde-defaulted): a horizontal
  inset between the field's edge and its text, in surface-native units
  (pixels on GTK/macOS/Win, whole cells inside the border on TUI), which
  also widens the field's natural width (#3838). `None` keeps today's
  placement.
- `Toolbar` button tooltips now show on hover in the Python/Node bindings
  (#3843): an `Action`'s `tooltip` (or its `spec.tooltip`), top-level or a
  `Group` child, appears after `tooltip_delay_ms` anchored to that button,
  and the synthesized `MouseEntered`/`MouseLeft` over a toolbar carry
  `"hit": {"kind": "widget_part", "part": "<button id>"}` naming the button
  under the pointer. New defaulted `Interactive::sub_region_id` /
  `Interactive::sub_region_tooltip` hooks let any widget name its item
  sub-parts and their tooltips the same way.
- `gtk::RunConfig::with_window_icon(ImageSource)` (and the `window_icon` field) sets a GTK window's icon from PNG/JPEG/SVG bytes or a path, for an app with no icon installed in an icon theme (#3850).
- `quadraui-vim`'s `HostContext::hooks` (a `HostHooks` trait object) lets a host capture its own view/buffer/abbreviation-table state for `fold_query`/`autoindent`/`abbrev_lookup`, where the bare `fn` pointers those three now-deprecated fields held could not (#3856).
- `quadraui-vim`'s `HostHooks` gains `before_insert_char` (an autopairs seam run just before an Insert-mode character lands) and `completion_trigger` (`Ctrl-N`/`Ctrl-P`/`Ctrl-X{sub}`, falling back to the existing `Effect::HostCommand` when no hook claims it) — both edit the buffer directly, inside the same keystroke's own dispatch, so a buffer edit either hook makes folds into dot-repeat (`.`) the same way a typed character does (#3857).
- `quadraui-vim`'s `VimEngine::host_may_open_prompt`/`submit_search_with_registers`/`cancel_prompt` let a host take a `:`/`/`/`?` keypress over and open its own prompt widget instead of this crate's own key-by-key collection, keeping a `d`/`y`/`c` operator already pending (`d` before `/`/`?`) alive for `submit_search`/`submit_search_with_registers` to apply once the host's prompt hands the finished pattern back; `quadraui-editor`'s `Keymap` trait grows the matching `host_may_open_prompt`/`submit_prompt`/`cancel_prompt` methods, implemented by `VimKeymap` (#3858).

### Changed
- **Breaking:** `Split` gained a `divider: BorderSet` field, so a `Split`
  struct literal must now set it (`divider: BorderSet::Square` keeps the
  single-line `│`/`─` divider). Serialized `Split`s without the key still
  deserialize, to `Square` (#3687).
- `quadraui-node`'s `App.setOnEvent` now adds a global `onEvent` handler
  alongside `AppOptions.onEvent` and earlier registrations instead of
  silently replacing them, and returns an unsubscribe function (#3707).
  Handlers run in registration order and the first to return `true` claims
  the event; `setOnEvent(undefined)` still clears every handler. Code that
  wrapped the previous handler before calling `setOnEvent` should drop the
  wrapper, or it will run that handler twice.
Bump `quadraui-editor` to 0.1.3: it gains `Editor::edit_document`, the clamping edit entry point the `app` editor layer now routes through.
- `EditorWidget` under the VS Code keymap no longer intercepts
  `Ctrl+Z`/`Ctrl+Y`/`Ctrl+Shift+Z` itself: they reach `VsCodeKeymap`, so
  typing undoes in word-sized bursts and undo/redo puts every cursor back
  with the text (#3788). `EditorWidget::undo`/`redo` close an open typing
  burst first, and `EditorWidget::can_undo` counts it as a step.

### Deprecated
- `quadraui-vim`'s `HostContext::fold_query`/`HostContext::autoindent`/`HostContext::abbrev_lookup` function-pointer fields are deprecated in favor of `HostContext::hooks` (the `HostHooks` trait); they still work as `hooks`'s fallback until a follow-up shim-removal issue lands (#3856).

### Fixed
- `quadraui-py`: `RenderCtx` (the object `quadraui.current_ctx()` hands a
  `render`/`view` callback) is no longer `unsendable`. A `RenderCtx` trapped in
  a Python reference cycle could only be freed by the cyclic garbage
  collector, which can run on any thread holding the GIL — so any call into
  `quadraui` from a background thread (e.g. `icon_for_path`/`thumbnail_for_path`
  called from a `ThreadPoolExecutor`, as in #3652) could incidentally collect
  a stale `RenderCtx` from a live app's render loop and raise `RuntimeError:
  quadraui_py::RenderCtx is unsendable, but is being dropped on another
  thread`. A live backend access from the wrong thread still raises
  `StaleRenderCtxError`, now via an explicit creation-thread check instead of
  relying on `unsendable`'s own guard (#3652).
- `DataTable`/`TreeTable`'s TUI focus ring no longer overpaints an
  unbordered (`bordered: false`, the default) table's header or first
  column (#3672): `Interactive::focus_ring` now narrows to the selected
  row's own bounds instead of the whole widget, and reports
  `FocusIndicator::Own` (no host ring) when nothing is selected. A
  `bordered: true` table is unaffected — its reserved margin already
  carries the whole-bounds ring safely.
- A `Row`/`Column`'s `EqualShare`/`Weight` children no longer overshoot the
  parent on a cell-grid backend (TUI) when the container's main-axis extent
  doesn't divide evenly: each child's size now snaps to whole cells by
  cumulative rounding across the whole run instead of being rounded
  independently downstream, so an odd-height `Column` of two equal-share
  children (e.g. two bordered `Table`s) sums to exactly the parent's extent
  instead of the last child's bottom border landing one row past it (#3675).
- A `Chart`'s bottom y-tick label (the one at `y_range`'s minimum) no longer
  paints one row below the chart's own rect on TUI: its screen row sat
  exactly on the plot area's lower edge — one row past the last cell row on
  a continuous axis — so it's now clamped into the plot area's own rows
  before painting, matching the horizontal grid line painter's existing
  edge clamp (#3676).
- `DataTable`'s `Primitive::measure` (used by `size: "content"` and other
  content-sizing containers) now reserves the header row, every data row,
  the footer (when set) and the border frame (when `bordered`) — the same
  rows `Primitive::layout` then lays out — instead of just `row_count()`
  rows. A content-sized table used to come up one row short, clipping its
  last data row (#3677).
- `TabBar`'s TUI layout now reserves a column per side and paints a
  `‹`/`›` scroll chevron whenever the tab strip overflows its width,
  instead of silently clipping with no indicator (#3682). A
  pathologically narrow bar (not even the active tab fits alongside the
  two reserved columns) falls back to painting the active tab with no
  arrow reservation at all, as before.
- `TabBar::measure` (`Primitive::measure`) now reports one text row on a
  cell grid instead of a hard-coded three — the pixel-backend "top border,
  labels, bottom border" height never applied to TUI, where
  `cell_paint::paint` only ever fills a single row, so a content-sized
  `TabBar` wasted two extra rows above whatever it was stacked with (#3683).
- `TextDisplay`'s `KeyPressed` event now reports an unclaimed character key
  with the same plain spelling every other widget's `KeyPressed` already
  used (`"w"`) instead of Rust's `Debug` spelling (`"Char('w')"`), so a
  `quadraui-node`/`quadraui-py` app's own key dispatch reads one key-name
  shape no matter which widget has focus (#3689). `quadraui-node`'s
  `@quadraui/node/app` also exports a new `keyInfo(event)` helper
  (`{ key, modifiers, bare }`) alongside `keyName` for an app's own
  modifier-aware chord matching (e.g. Ctrl-W).
- `Form` (TUI): a field's validation message now paints on its own row below
  the control, instead of only the one-character `!`/`⚠` indicator with the
  message text nowhere on screen. A field's `hint` paints on that same row
  when there is no validation message to show instead (#3695).
- `Toast` (TUI): a toast's box no longer clamps to its title's own width
  when its body needs more room to read than that — the box now also
  widens to fit the body wrapped across its usual line cap, so a short
  title ("Hi") with a long body no longer renders a box ten columns wide
  with the body cut short at the title's width (#3696).
- `ToolbarStrip`: a spec-backed `Action` (any variant other than the default,
  or one carrying an icon) now honours `button_padding`, `button_height` and
  `valign` the same way a plain action's highlight pill does — its filled
  chrome paints at the padding/height-resolved pill rect instead of the bare
  slot, so a `Primary` button no longer fills the whole slot and ignores
  `button_height` (#3753).
- `Toolbar`: a `spec`-backed `Action` with an icon is now measured from its
  resolved spec's label, icon width/gap, and the button's own horizontal
  padding, instead of the action's plain `label`/`icon`/`key_hint` fields
  — fixes a Primary action with an icon (e.g. a toolbar's Run button)
  painting into a slot too narrow for its icon, clipping the label against
  the pill's edge (#3757).
- Vim keymap registers are now backed by `Editor`'s own shared
  `Registers` store instead of each `VimKeymap`'s private copy: a `yy` in
  one view's `p` lands in another view's document, and toggling the
  keymap away and back no longer loses a yank, a recording macro, a
  global mark or dot-repeat state (`View` now parks the displaced keymap
  instance and resumes it instead of building a fresh one). Insert-mode
  and command-line `Ctrl-R{reg}` read that same store instead of a host
  callback that always answered empty, so `yiwo<C-r>"<Esc>` and `:<C-r>a`
  now actually insert the register's content. `"+p`/`"*p` call a new
  `Registers::set_clipboard_source` hook on every read, so a host wired
  to the real OS clipboard serves whatever another application just put
  there instead of only what this engine itself last yanked. `"/`, `":`
  are now valid (if still empty) register names instead of silently
  cancelling the `"` prefix, and `"=` reports "no expression evaluator"
  instead of doing the same (#3771).
- `EditorWidget`: an ex `:d`-style delete, `set_text`, `cut`/`copy`/`paste`,
  undo/redo and a sibling view's own edit all now route through
  `quadraui_editor::Editor::edit_document`, which re-maps every other
  view's selections and fold regions by the edit and then clamps every
  view — including the one that made the edit — back inside the
  document's current content; `Document::pending_edits` also caps its own
  growth so a `Document` driven with no `Editor` attached holds bounded
  memory — fixes `G` then `:2,$d<CR>` (or another view's `set_text`)
  leaving the cursor out of range, after which `x`/`ia<Esc>` silently did
  nothing (#3778).
- `EditorWidget` now inserts `UiEvent::ClipboardPaste` (a terminal's
  bracketed paste, the runtime's own Ctrl-V/Cmd-V interception, or a
  GTK/macOS/Win paste menu item) at the cursor as one undo step, in VS
  Code mode and in both of vim's Normal and Insert modes — it was
  previously dropped silently, and while the built-in `:`/`/`/`?` prompt
  is open it now types into the prompt instead of the buffer behind it,
  the same as a typed key already did. VS Code's
  `Ctrl+C`/`Ctrl+X`/`Ctrl+V` and vim's `"+`/`"*` registers, and the
  keymap-neutral `EditorWidget::copy`/`cut`/`paste`, now read and write
  the real OS clipboard on a build with `tui`, `gtk` or `macos` enabled,
  instead of only an in-process mirror no other application could see or
  populate (#3782). That OS leg goes through the crate's own `Clipboard`
  platform service rather than a bare `arboard` client: on `tui` it
  writes through `TuiClipboard`'s OSC 52 and native-tool
  (`wl-copy`/`xclip`/`xsel`) legs too, so a vim `"+yy`, VS Code `Ctrl+C`,
  or a menu/toolbar copy reaches the real clipboard over SSH or inside
  tmux, not just on the local desktop.
- A whole-line copy made in `EditorWidget` (VS Code's `Ctrl+C` with no
  selection) pasted back through `UiEvent::ClipboardPaste` — the
  runtime's own Ctrl-V/Cmd-V interception — or `EditorWidget::paste`
  now lands as a whole line above the cursor's line, as VS Code's own
  paste does, instead of being spliced in mid-line (#3782).
- macOS `icon_for_path`/`thumbnail_for_path` (and the `quadraui-py`
  `quadraui.icon_for_path`/`quadraui.thumbnail_for_path` functions that wrap
  them) no longer block for up to 10 seconds and return nothing on a plain
  folder path: Quick Look has no content generator for a folder, and
  `qlmanage -t` doesn't fail fast on one, it stalls for the full deadline
  every single call -- now short-circuited before `qlmanage` ever runs. A
  package directory (`.app`, `.bundle`, `.rtfd`, an iWork/Photos library,
  …) is not short-circuited: Quick Look does generate icons and
  thumbnails for those. The deadline itself also drops from 10s to 2s,
  bounding the same stall for any other content type with no installed
  Quick Look generator. `quadraui-py`
  adds `QuiAppWaker.request_icon(path, size_px)`/`.request_thumbnail(path,
  size_px)`, which run the lookup on a spawned background thread and deliver
  the result as a `{"path": ..., "bytes": ...}` `User` event, for a caller
  that must never block its own thread on the remaining worst case (#3799).
- Vim macros (`@{reg}`) and dot-repeat (`.`) in `EditorWidget` now carry out
  each replayed key's undo/redo, `:` command line and host command before
  the next replayed key runs, matching Neovim (#3844): a macro containing
  `:s/a/b/<CR>` runs the substitution before its later keys. A macro or
  dot-repeat replay also now commits as one undo step end to end, the way
  Vim's own unsynced execution does, instead of one step per replayed key —
  `u`/`Ctrl-R` reaching a step mid-replay syncs the changes made so far,
  undoes/redoes them, and lets the replay keep accumulating a fresh block
  afterward, so `qqxxq@qu` on `abcdef` undoes the whole macro back to
  `cdef` rather than just its last key. A `:`/`/`/`?` line typed into the
  widget's own prompt while recording is now recorded into the macro too.
  New, additive API for hosts that step the replay themselves:
  `VimEngine::handle_key_stepped`/`has_pending_replay`/`step_replay`/
  `record_keys`, `Keymap::handle_key_stepped`/`has_pending_replay`/
  `step_replay`/`record_keys` (default no-ops), and
  `Editor::handle_key_stepped`/`has_pending_replay`/`step_replay`/
  `record_keys`.

## [0.24.1] - 2026-12-23
### Changed
- `quadraui-vim` 0.1.2 is published to crates.io with `item_search`
  (#3578), Visual modes, blockwise registers, generalized dot-repeat and
  macros, all of which were on `develop` but not in the published 0.1.1
  (#3745). `quadraui` itself has no code changes in this patch release.

## [0.24.0] - 2026-12-23
### Added
- `CellGrid::replace_range_bypassing_keymap` lets a host replace an
  explicit byte range of the active `CellGrid::edit_keymap`-driven
  session's text without going through its `Keymap` — unlike
  `CellGrid::insert_bypassing_keymap`, which always acts on the
  session's current selection, this reaches any span of the edited
  text, e.g. extending a cell reference a formula bar inserted earlier
  once the caret has moved past it. `CellGrid::edit_keymap_mode_label`
  publicly exposes the session's own mode name (`"Insert"`/`"Normal"`
  for the vim keymap) for a host to display next to the edit (#3613).
- `IconGrid` now scrolls with the mouse wheel and paints a vertical
  scrollbar (drag the thumb or click its track to page) once its tiles
  overflow the viewport, the same way `List`/`TreeView` already do;
  moving either reports `UiEvent::ScrollOffsetChanged`. The Python and
  Node `IconGrid` builders gain a matching `scroll_offset`/`scrollOffset`
  option (#3617).
- `App.show_dialog`/`App.close_dialog` (Python) and `App.showDialog`/
  `App.closeDialog` (Node) open any `Node`/`Component` tree as a real
  modal dialog, built on the engine's existing `layout_dialog` overlay:
  content goes through the same callback-registration pass as the main
  tree on every render, so a `Form` field's `on_change`/`onChange` and a
  footer `Button`'s `on_click`/`onClick` dispatch exactly like they would
  in the main tree, and each render's freshly-walked content also repaints
  what the dialog actually shows (`InteractionEngine::set_layout_dialog_content`,
  now callable from a binding's own render pass). Escape/default-button
  behaviour matches `confirm`/`alert`'s existing message dialog (#3623).
- `EditorWidget::set_line_numbers` shows or hides the line-number gutter on
  a widget already in use (the non-consuming form of `with_line_numbers`),
  and `EditorWidget::line_numbers` reports whether it is shown. quadraui-py's
  `Document(..., line_numbers=)`, `Document.set_line_numbers`/
  `get_line_numbers` and `CodeEditor(..., line_numbers=)` expose it, so a
  Python host can drive the gutter from a setting (#3624).
- `gtk::RunConfig::with_initial_size(width, height)` and the
  `RunConfig::initial_size` field: open the GTK window at a chosen size (in
  DIPs) instead of the default 800x600. Default `None` keeps the existing
  size, and a zero dimension is ignored. The Python binding's
  `QuiApp.run_native(width=, height=)` now applies it on the `gtk` build
  (#3631).
- `win::RunConfig::with_initial_size(width, height)` and the
  `RunConfig::initial_size` field: open the Windows window at a chosen size
  (in DIPs) instead of the default 800x600. Default `None` keeps the
  existing size, and a zero dimension is ignored. The Python binding's
  `QuiApp.run_native(width=, height=)` now applies it on the `win` build too
  (#3632).
- `macos::RunConfig::with_initial_size(width, height)` sets the initial window content size (default 800x600), and quadraui-py's `QuiApp.run_native` takes `width`/`height` (#3634).
- App-layer `column`/`row` containers are now addressable and clickable:
  `Node::id`, `Node::on_click` and `Node::on` apply to a container, and a
  press inside it that no widget in it claims (its padding or gaps, or
  passive content such as a `text` label) is reported as the new
  `UiEvent::ContainerClicked { container, button, double_click }` under
  the innermost such container's id. The routing engine reads them from
  the new `FrameTree::push_container` / `FrameTree::container_at` /
  `FrameTreeContainer`, so any `AppLogic` can declare clickable regions
  the same way. New `tui_container_click` example (#3636).
- `quadraui-binding-core`'s wire-decoded `"row"`/`"column"` layout nodes
  accept an optional `"id"` sibling key, making the container clickable: a
  press on its own padding/gap (or on passive content with no narrower hit
  of its own) that no child claims reports `UiEvent::ContainerClicked`
  under the container's id, the same event the native `quadraui` app/node
  path's own clickable containers (#3636) already emit. New
  `PaintedHit::Container`/`HitDetail::ContainerBody`, pushed before a
  container's children the same way `PaintedHit::Scroll` already is.
- `quadraui::task` is a backend-neutral seam for running a closure off the
  UI thread and getting its result back as a `UiEvent::User`, built on the
  existing `Backend::waker`: `task::spawn` starts the work on a background
  thread, `TaskHandle` names it and gives it cooperative cancellation (a
  stale result is dropped instead of delivered as live), and `task::recv`
  recovers a typed `(TaskId, &T)` from an event without downcasting
  `UserPayload` by hand. Usable directly from `AppLogic::handle`/`tick` and
  `ShellApp::handle`; `app::View::update` gets the same capability
  additively via a new `Tasks` handle from `View::bind_tasks` (`Command`
  keeps its `Copy + Eq` derive — no closure-carrying variant). The
  `tui_db_client` example's "Run" button now runs its mock query through
  this seam with a simulated delay, showing a running state while the rest
  of the UI stays responsive (#3660).
- IME/composition seam: `UiEvent::CompositionStarted`/`CompositionUpdated`/
  `CompositionCommitted`/`CompositionCancelled`, routed to the focused
  widget through the generic widget-contract engine, the same as
  `KeyPressed`. `TextInput` shows the in-progress preedit inline,
  underlined, replaced on commit and dropped with no buffer change on
  cancel. `Interactive::caret_rect` lets a text-input widget report its
  caret, recorded on the frame's painted record
  (`PaintedWidgets::painted_caret_rect`) for a future backend's native IME
  candidate-window positioning — no `Backend` method added.
  `TuiDriver::compose`/`compose_commit`/`compose_cancel` script a
  composition sequence headlessly. No backend wires real IME input yet
  (#3663).
- `TreeTableController`'s `TreeTableModel` (the `"tree_table_controller"`
  wire kind) gained an app-settable `scroll_offset: Option<usize>` field —
  when set, it pins the widget's own scroll position, the same
  "app wins only when it moves" rule `selected_id` already follows;
  `None` leaves a user's own scroll (wheel, scrollbar, a selection move
  into view) untouched. `TreeTableControllerEvent`/`TreeTableModelEvent`
  gained a `ScrollChanged { scroll_offset }` variant, reported instead of
  `Consumed` whenever the scroll actually moves, giving `TreeTable` the
  same app-settable-scroll parity `Table`/`List`/`Tree` already had
  (#3669). `quadraui-node`'s `TreeTable` node takes the matching
  `scrollOffset`/`onScroll` options (#3720).
- `StyleContext`: a cascading style context — surface background,
  foreground, row height, cross-axis align and a gap/padding scale — a
  container sets once and descendants inherit unless they override a
  field of their own. `StyleContext::cascade` folds a child's own context
  over its ancestor's; `resolved_surface`/`resolved_fg`/
  `resolved_row_height`/`resolved_align`/`resolved_gap_scale` each fall
  back to the matching `Theme`/`Style`/`Align` default when unset. Threaded
  through `PaintEnv::style_context` (new, non-exhaustive field, default
  empty) and `LayoutCtx::with_style_context`/`LayoutCtx::style_context`,
  and `layout::stack::StackStyle::from_context` resolves a stack's own
  `gap`/`align` from it. Every existing call site is unaffected: nothing
  reads the new field unless a caller explicitly attaches a context. See
  the `tui_cascade_titlebar` example for a taller title-bar row whose
  mixed children (a label, a decorative swatch, a button) centre on the
  cross axis purely from the cascading context (#3721).
- `Toolbar` gains `button_padding` and `button_height` fields (plus
  `Toolbar::with_button_padding`/`with_button_height` builders) alongside
  the existing `valign`: on every pixel backend (GTK, macOS, Win-GUI),
  `button_padding` grows an `Action`/`MenuButton`'s own slot (and the
  bar's natural height, so a host that doesn't explicitly size it still
  gets the room) so its highlight/focus-ring pill ends up with visible
  room on every side instead of touching the text, and `button_height`
  fixes that pill's own height independent of the slot, centred (or
  top/bottom-aligned) per `valign`. `ToolbarStrip` (Python/Node bindings)
  now also exposes `valign` (#3729). TUI is unaffected — a cell-grid pill
  is already one cell row and has no sub-cell geometry to inset into.
- `Toolbar`, `StatusBar` and `SidebarPanel` now read their default
  background/foreground from the ambient `PaintEnv::style_context`
  (`StyleContext::surface`/`fg`) when one is set, instead of always
  falling back straight to their own `Theme` token (`Theme::header_bg`/
  `Theme::foreground` for `Toolbar`'s bar and a `SidebarPanel`'s header,
  `Theme::background` for an empty `StatusBar`'s wash). An explicit
  per-widget override — `Toolbar::bg`, or any `StatusBar` segment's own
  `bg` — still wins outright; the empty `StyleContext` every call site
  starts from paints exactly as before this change (#3731, part 2 of
  #3721).
- `Theme::title_bar_band_fill` themes the title-bar band behind macOS's
  native traffic-light controls, and `ShellConfig`/`ShellView` gain
  `title_bar_leading_padding_px` (`with_title_bar_leading_padding_px`) for
  extra breathing room beyond `Backend::titlebar_control_inset`'s own
  extent. `ShellLayout::title_bar_content_bounds` hands back the carved
  rect an app's title-bar content should paint into instead of a
  hand-measured spacer label; `ShellAdapter` fills the carved-off band
  automatically. Both default to a no-op, unchanged behaviour, on every
  backend but macOS's client-side titlebar (#3732).
- `quadraui-node`'s `Tabs`/`TabBar` node constructors gain `onButtonClick`
  (`on_button_click` in `quadraui-py`), firing on `TabBarEvent::ButtonClicked`
  with a `rightSegments`/`right_segments` entry's own id -- never activating
  or closing a tab, mirroring `StatusBar`'s `onSegmentClick` (#3739).

### Changed
- A `run_shell` panel's `"icon"` may be an `Icon` dict such as `{"codicon": "database", "fallback": "D"}`, so Python and Node shells can show codicons in the activity bar (#3634).
- `quadraui`'s `tui` feature no longer lists `arboard`/`trash`/`keyring`/
  `libc`/`directories` directly: those five crates now live behind a new
  `native-services` feature, which `tui` enables, so `tui` still means
  exactly what it did before (#3661). `quadraui-binding-core` gained its
  own default-on `tui` feature forwarding to `quadraui`'s `tui` +
  `tui-images` (and gating this crate's own `ratatui` dependency), so a
  consumer that needs this crate without the TUI cell renderer or its
  native platform services can build with `--no-default-features`
  (lib and all targets). With no backend feature on, `widget_row_at`
  returns `None`, `drag_source_indices` reads only `ListView` selection,
  and the TUI-driven tests are skipped. `cargo check -p quadraui --no-default-features
  --target wasm32-unknown-unknown` and the same check for
  `quadraui-binding-core` are now CI steps on every PR.

### Fixed
- `DragGestureWireEvent::DragStarted`'s `drag_source_indices` now widens to
  the current multi-selection for a `"tree_table_controller"`
  (`TreeTableModel`) row too, not just `ListView`/`DataTable`/`TreeView`:
  `TreeTableModelState::selected_rows`/`TreeTableController::selected_rows`
  expose the flattened row-position selection a binding needs for this
  (#3615).
- `Image` with `fit: Contain`/`Cover` and no `intrinsic_size` no longer
  stretches to the target rect on GTK, macOS or Win: each backend's decode
  path now calls the new `Image::layout_with_decoded_size`, passing the
  real pixel dimensions it just decoded, so the aspect ratio is preserved
  the same way it is when `intrinsic_size` is set up front (#3618).
- GTK image painting no longer decodes a source at full resolution before
  shrinking it to the painted size: `gtk::surface::image` now decodes
  straight to the resolved target size (`Pixbuf::from_file_at_scale`/
  `from_stream_at_scale`), and resolves the aspect ratio `Contain`/`Cover`
  need via a header-only read (`Pixbuf::file_info`) or a small bounded
  probe decode instead of a full one. A new `ImageCache::TARGET_SIZE_CAPACITY`
  (256) is used by GTK and TUI, whose decodes are already bounded to their
  paint size, so a gallery-sized grid of thumbnails stays cached across a
  repaint instead of evicting in a cycle; `ImageCache::DEFAULT_CAPACITY`
  (used by macOS and Win, which still decode at full source resolution)
  stays at 16 (#3619).
- `EditorWidget`'s descriptor no longer bakes a trailing space into
  `gutter_text`: it emits the bare, right-justified line number, matching
  the pixel painter's own right-alignment inside `gutter_char_width` — the
  trailing space previously widened the measured text enough to clip the
  number off the gutter's left edge on GTK, macOS and Win (#3625).
- `TabBar`'s active-tab latch no longer replays a stale click forever once
  the app later re-sends the exact descriptor value the click was made
  against: `Interactive::settle` now resyncs
  `crate::behaviour::row_window::HostLatch::settle` against each frame's
  resolved descriptor, so a programmatic switch back to a tab (Ctrl-Tab,
  close-tab, a sidebar-driven switch) lands even after a strip click (#3679).
- A `Form` inside a layout dialog (`open_layout_dialog`, quadraui-node's
  `showDialog`/`showOverlay("layout_dialog")`) no longer traps Tab: Tab
  past its last field (Shift-Tab past its first) moves on to the dialog's
  own buttons, as a main-tree form moves on to its next sibling (#3692).
- A `layout_dialog`/`message_dialog`/form dialog modal now dims the viewport
  behind it with a translucent scrim, painted by `Dialog`'s own shared
  `Primitive::paint`/`paint_cells` before the dialog box itself, so it reads
  as modal on every backend instead of sitting at full brightness over the
  window it covers; on TUI the scrim blends into each cell's background via
  `CellSurface::tint_bg`, keeping its glyph and foreground legible (#3712).
- A `Text`/`TextDisplay` leaf embedded in a `layout_dialog` or popover's
  `content` subtree now fills its own background from the overlay's own
  surface colour (`Theme::surface_bg`, or a float's `bg`/`transparent`
  override) instead of `Theme::background`, so it blends into the dialog
  or popover it's painted inside of rather than showing as a mismatched
  strip over the surrounding chrome (#3715).

## [0.23.0] - 2026-12-21
### Added
- `quadraui-editor`'s ex layer runs over host-defined address domains
  (#3577): implement `ex::AddressSpace` + `ex::ExDomain` (address type,
  how `.`/`$`/`'<`/`'>`/a row number/`+n` resolve, an optional own
  spelling such as `A1`) and call `ex::execute_domain_line` to get
  `:A1:C10s/a/b/`, `:2,5d`, `:g/pat/d` and a bare-range jump over cells;
  host verbs (`:'<,'>sort`, `:fmt`, `:w`) come back as
  `Effect::HostCommand` with their resolved range handed to
  `ExDomain::host_range`, and `BuiltinSet` narrows the set as before. The
  line instance (`execute_line`) shares the same range parser/resolver and
  behaves exactly as before.
- `CellGrid::edit_keymap` (#3579): runs the inline editor through a
  `quadraui-editor` `Keymap` (`CellEditKeymap::Vim`/`VsCode`) in single-line
  configuration instead of the grid's own bespoke editor, so vim
  insert/normal editing (`i`, `a`, `cw`, `0`, `$`, `.`, undo) works inside a
  cell; `None` (the default) is unchanged behaviour. `CellGrid::insert_bypassing_keymap`/
  `CellGrid::edit_keymap_has_pending_input` are the host key-intercept
  contract a formula-point-mode host uses to act on a key itself without
  desyncing the keymap's mode, count or `.` register.
- `quadraui-editor`: `:set keymap=<name>` / `:set keymap!` / `:set keymap?`
  ex forms and the `keymap.toggle` / `keymap.set` command ids, parsed by
  `keymap::KeymapCommand`; the ex forms surface as `Effect::HostCommand`
  carrying those ids for the host to apply through `Editor::set_keymap`.
  `keymap::KEYMAP_SETTING_KEY` (`editor.keymap`) names the persisted
  startup-keymap setting (decision D-039).
- `compose::{WhichKeyPopup, PendingKeysDisplay, HintLine}` — learner
  widgets for an app with a modal keymap: a floating next-key popup for a
  pending prefix (built on `Completions`), a pending-chord ("showcmd")
  strip and a per-mode hint strip (each built on `StatusBar`). All three
  are off by default; the host's own keymap engine supplies the key
  table, pending chord and hint text (#3581).
- `EditorWidget` now exposes keymap-neutral `undo`/`redo`/`can_undo`/
  `can_redo`/`cut`/`copy`/`paste`/`select_all` methods (#3582): a menu item
  or toolbar button calls one of these directly instead of synthesizing
  the key either the vim or VS Code keymap would need to see. They share
  one clipboard with VS Code's own copy/paste keys and vim's `"+`/`"*`
  registers (not vim's unnamed register), readable through the new
  `EditorWidget::clipboard`; widgets aliasing one session share it.
- `quadraui-editor`: a user key-mapping table (`keymap::mapping::MappingTable`,
  `ExState::mappings`) and the `:map`/`:unmap`/`:Keymaps` ex commands that
  read and write it, generalised from vimcode's `settings.keymaps` shape
  (one line per mapping: `"mode lhs rhs"`). A mapping's right-hand side is
  either a `:`-prefixed ex command or a literal key sequence replayed
  through the active keymap (`keymap::mapping::replay_keys`); a replayed
  sequence never recurses into a second mapping (`nnoremap`-style, with
  no separate `:noremap` to opt out of it). Five mode letters —
  `n`/`i`/`v`/`c` plus `a` ("any keymap") — settle which keymap/mode a
  mapping fires in. `:Keymaps` surfaces as `Effect::HostCommand`
  (`keymap::mapping::KEYMAPS_EDIT_COMMAND`) for a host to open
  `MappingTable::to_text` as an editable buffer and save it back through
  `MappingTable::load_from_text`, the same division of labour
  `keymap::KeymapCommand` already draws for building a keymap.
- `quadraui`: `app::EditorWidget` resolves every key press against
  `ExState::mappings` before offering it to the active keymap, buffering a
  growing chord while a longer mapping might still complete — the host-side
  wiring that makes `:map`/`:unmap` have an observable effect on a key
  press rather than only editing the table.
- `quadraui`'s `app::EditorWidget` gains `apply_keymap_command` (applies a
  `keymap.toggle` / `keymap.set` `Effect::HostCommand` — including the one
  `:set keymap=` surfaces — by switching the session through
  `set_keymap`, and reports `:set keymap?` as the `keymap=<name>`
  message), `new_with_startup_keymap` (starts the session with vim or
  VS Code keys from a resolved `quadraui_editor::keymap::KEYMAP_SETTING_KEY`
  value, applied once at launch and never rewritten by a later runtime
  switch) and `keymap_indicator` (the status-bar segment
  `[vim] -- Insert --` / `[vscode]`). The `tui_editor_widget` demo routes
  `:set keymap=` through them and reads its startup keymap from
  `QUADRAUI_EDITOR_DEMO_KEYMAP` (decision D-039).
- `UiEvent::PhysicalKey` reports an Option+letter chord by its physical
  `NSEvent.keyCode()` position (US-ANSI letter) instead of the
  layout-composed character (Option+M types `µ` on a US layout), so an
  app can bind a default chord like the vim-keymap toggle to the same
  physical key across keyboard layouts. The macOS backend dispatches it
  (via `quadraui::physical_key::mac_option_letter_physical_key`)
  immediately before `KeyPressed` for the same keystroke; other backends
  don't emit it yet (#3595).

### Changed
Bump `quadraui-editor` to 0.1.2: it gains the `keymap` command/setting constants the `app` layer now uses.

### Fixed
- `Toolbar`'s TUI cell-grid layout now degrades each `GroupDegradeTier`
  independently per `Group` instead of picking one tier for the whole bar
  (#3573): a bar with several captioned groups keeps captions and `Large`
  icon-over-label stacking on every group that still fits at
  `GroupDegradeTier::Full`, only stepping the groups that don't, right-to-left,
  to `IconOnly` first and only as far as `Flat` if the bar still doesn't fit
  once every group has taken its cheaper `IconOnly` step.
- `Table`/`TreeTable` header clicks on a terminal backend now resolve to
  the column the click actually landed on (#3585): the divider grab zone
  `DataTable`'s header hit-test checks before a header click is at most
  one whole cell wide on a cell-granular backend (TUI) — the single cell
  its `│` separator glyph paints at — instead of the pixel-backend's
  generous multi-cell window, which used to swallow most of a short
  column's own label and silently arm a resize drag. Header and cell
  column membership (`DataTableLayout::hit_test`, `column_hit`) also
  uses the same rounded column edges the TUI painter draws, so the first
  cell of a `Flex` column with a fractional origin no longer resolves to
  the column before it.
- `EditorWidget::undo`/`redo` no longer silently no-op while a vim
  Insert/Replace session is open: they end the session through the vim
  keymap's own `<Esc>` first (keeping its registers, `.` repeat and host
  context), then step the document's history. Other keymaps and vim's
  other modes are left untouched.

## [0.22.0] - 2026-12-20
### Added
- `quadraui_text::RegisterStore` gains `set_register_blockwise` and
  `is_register_blockwise`, default methods that fall back to a charwise
  write and no flag, so existing stores keep compiling (#1942).
  `quadraui-vim` uses them for Visual mode: a `Ctrl-V` yank/delete/change
  records a blockwise register, and `p`/`P` (Normal and over a Visual
  selection) put it back as a block, padding short rows and growing the
  buffer past its end. Visual operators now report `Effect::ModeChanged`
  when they leave Visual mode, and `j`/`k` in Visual mode can rest one past
  a shorter line's last character so a block keeps its column.
- `PlatformServices::icon_for_path`/`thumbnail_for_path` (#3103): the TUI,
  macOS and GTK backends now answer both for real instead of the trait's
  default `Unsupported` — `qlmanage -t` on macOS (Quick Look's CLI
  thumbnail/icon generator), the `gio` CLI tool plus the user's active
  GTK icon theme (walking its `index.theme` `Inherits=` chain down to
  `hicolor`) and the freedesktop.org thumbnail cache on Linux/BSD, cached
  per `(path, size, mtime)`. Exposed as module-level, app-less functions —
  Python's `quadraui.icon_for_path`/`thumbnail_for_path` (returning
  `bytes | None`, releasing the GIL) and Node's `iconForPath`/
  `thumbnailForPath` (returning a `Promise<Buffer | null>`, run on napi's
  libuv thread pool) — rather than `QuiApp` methods, since the lookup
  needs no live app/backend and a binding's app handle is thread-confined;
  both call straight through to the new `quadraui::file_icons` free
  functions via `quadraui-binding-core::icon_for_path`/`thumbnail_for_path`.
  Windows (`SHGetFileInfoW`/`IShellItemImageFactory`) remains a follow-on —
  that FFI needs a correctness check against a real Windows host this
  crate's non-Windows CI can't give.
- `quadraui-vim` gains macros: `q{reg}` records keystrokes into a register
  (`q{A-Z}` appends), `q` stops, `@{reg}` replays it and `@@` repeats
  whichever register was last played, both with a count (#3495). A
  macro's register holds its keys as plain text — a raw control byte for
  Escape/Enter/Tab/Backspace/Delete and a private-use-area sentinel for
  the arrows/Home/End/Page Up/Page Down — so `"ap` pastes a recorded
  macro's literal keys and a host's own `:let @a = "..."` plays back the
  same way. A macro invocation (including a recursive or self-modifying
  one) aborts the rest of itself and any outstanding count the moment a
  replayed key fails to do anything, the same way Vim's own
  bell-on-failure does.
- `macos::run::RunConfig::single_instance` (#3529): opt in via
  `with_single_instance(true)` to forward a second plain-terminal launch's
  `argv` to the already-running instance instead of opening a second
  window. Mirrors `win::run::RunConfig::single_instance`'s `WM_COPYDATA`
  shape with what macOS offers instead: a Unix-domain socket bound
  exclusively at a path keyed off `RunConfig::title`, decoded on the
  receiving end through `classify_open_args` and dispatched as
  `UiEvent::OpenRequested` via `QuadraAppDelegate::dispatch_open_requested`.
  Defaults to `false`, reproducing every pre-existing launch unchanged.
- `EditorInput::place`, `EditorInput::select_word`, and `EditorInput::scroll`
  construct pointer/wheel editor inputs directly, for a host with no
  `View`/`FrameTree` of its own that drives `EditorWidget::update` from its
  own pointer handling instead of `EditorWidget::node`'s `UiEvent` routing
  (#3536).
- `PlatformServices::list_handlers`/`choose_handler`/`open_with` (#3554):
  enumerate the OS's registered handler apps for a file's type (default
  first), show a native "Open With…" picker for one, and open a file with
  a specific handler by id — the seam a file manager's "Open With ▸"
  submenu needs. Real on TUI for freedesktop.org-Unix (Linux/BSD), via the
  `xdg-mime`/`gio` CLIs; `Err(BackendError::Unsupported)` on macOS and
  Windows under a terminal, and on every other in-tree backend, until a
  native handler-registry lookup lands there too.
- `EditorWidget::from_shared_session`/`EditorWidget::shared_session` (#3556):
  a shared/Rc-based constructor so two widgets can alias one
  `quadraui_editor::Editor` session (and so the same documents, registers
  and global marks) instead of each owning a separate one — e.g. a split
  view of one buffer, or a minimap pane next to its main editor. Backing
  change: `EditorWidget::session`/`session_mut` now return
  `Ref`/`RefMut` guards (from `std::cell`) instead of plain references,
  and `EditorWidget::selections`/`mode_label` change shape to match
  (`selections` returns `Option<Ref<'_, Selections>>`; `mode_label`
  returns an owned `String`) — a caller chaining straight into a method
  on the result is unaffected; one binding both sides of a borrow and a
  mutation needs to drop the guard first.
- `Toolbar::hovered_group_child`/`Toolbar::focused_group_child` let a host
  that drives this widget directly (no `Interactive` routing) name a
  `ToolbarButton::Group` child by `(group's own index, child's index)` and
  have it paint hovered or keyboard-focused, on both the TUI cell painter
  and the GTK/macOS/Win-GUI pixel painters (#3557).
- `PlatformServices::icon_for_path`/`thumbnail_for_path` (#3568): Win-GUI
  now answers both for real too, closing out the last backend still on
  the trait's default `Unsupported` — `SHGetFileInfoW(SHGFI_ICON)` for
  the generic by-type icon, `IShellItemImageFactory::GetImage
  (SIIGBF_THUMBNAILONLY)` for a real content preview via whichever
  `IThumbnailProvider` is registered for that content type, both decoded
  from the returned `HICON`/`HBITMAP` to RGBA through GDI's
  `GetIconInfo`/`GetDIBits` and PNG-encoded with the `image` crate.
  `crate::file_icons::icon_for_path`/`thumbnail_for_path` — the entry
  point `quadraui-binding-core`'s off-UI-thread Python/Node path actually
  calls — now forward to these on Windows too, instead of only on
  `tui`/`macos`/`gtk`.

### Changed
- `TreeTableController::move_selection_by`/`move_selection_to_edge` take a new
  `extend: bool` argument (#3510): `Shift`+arrow in `SelectionMode::Multi` now
  grows the multi-selection by range instead of replacing it, reported as
  `TreeTableControllerEvent::SelectionSet`, and a plain arrow with an active
  multi-selection collapses it onto the cursor instead of reporting nothing.
  The same fix applies to `TreeTable`'s own keyboard handling driven through
  `TreeTableController::handle`.

### Fixed
- `EditorWidget::descriptor` now wraps at the `Rect` bounds it's given when
  that `Rect` carries a real, nonzero size, instead of always falling back
  to the view's last-reported viewport width (#3563): a TUI host that
  already knows the character-cell bounds it's about to render at — the
  first frame, or the one right after a resize, before the usual
  `EditorWidget::update`/`EditorWidget::set_viewport_size` round trip
  reports the new size back — no longer wraps one frame late at the view's
  stale or default 80-column width. A `Rect::default()`
  (`EditorWidget::node`'s own call, which has no size to give yet) keeps
  falling back to the view's own reported size exactly as before. Added
  `EditorWidget::descriptor_at`, the same fix for a GTK/macOS/Win host,
  where `Editor::rect` is pixel-space: it takes the backend's own
  `cell_width`/`line_height` and converts the pixel rect to rows/columns
  before wrapping, instead of treating pixels as cells.

## [0.21.0] - 2026-12-19
### Added
- `quadraui-vim` now implements the `[count]["x]operator[count]motion`
  grammar for the `d`/`y` operators and their shortcuts (`x`/`X`/`D`/`Y`),
  plus `p`/`P`/`gp`/`gP`, composing with every motion `quadraui-vim`
  already ported. Registers go through `quadraui_text::RegisterStore`
  (unnamed `"`, numbered `0`-`9` shifting on delete, `a`-`z`/`A`-`Z`
  append, `_` blackhole, `-` small delete, `+`/`*` mirrored via
  `Effect::ClipboardSet`/`ClipboardGet`) (#1941).
- `quadraui_text::RegisterStore` gains `set_register_blockwise` and
  `is_register_blockwise`, default methods that fall back to a charwise
  write and no flag, so existing stores keep compiling (#1942). This lands
  the shared primitive ahead of `quadraui-vim`'s own blockwise-register
  Visual mode support, which depends on it.
- `compose::Chat`, `ChatTurn` and `ChatRole` serialize and deserialize (and derive `JsonSchema` under the `schema` feature), and `"chat"` joins the `widget_kinds!` table, so a binding can send a chat panel as a wire descriptor. Only `id` is required on the wire; every other field defaults to what `Chat::new` gives. `quadraui-binding-core` gains `chat_apply`, which stores a `ChatEvent` write-back on a chat descriptor through `Chat::apply`.
- `shell_adapter::shell_app_logic` returns a `ShellApp` wrapped in its shell chrome as a `ShellHost` (an `AppLogic` that also hands back the wrapped app), and `ShellApp::extra_tab_stops` lets the main content take part in Tab cycling (#3424).
- `Icon::codicon("sparkle")` — the bundled font's sparkle glyph (an AI-assistant icon), now reachable by name.
- `RadioGroup::inline` (default `false`) lays the options out on one row, left to right, instead of one per row; works standalone and embedded in `Form` on pixel backends and TUI, through the same layout that feeds paint, hit-testing and key routing. Present in the wire format, `wire.pyi` and `wire.d.ts` (#3467).
- `RadioGroup`'s pixel marker is now a compact ring (about two thirds of the row, centred) with an inner dot when selected, instead of a row-high disc; options and `Form` measure from the same size (#3467).
- `Form`'s embedded `NumberInput` now tints the hovered or pressed `-`/`+` stepper on pixel backends and TUI, and a standalone `NumberInput` does the same; the form publishes each stepper as its own sub-region, so hover and press come from `PaintEnv` with no descriptor field (#3468).
- `AppLogic::take_injected_events` and `ShellApp::take_injected_events` (default: none) let an app queue events — such as the key press an Edit-menu command stands for — that the runner routes through the normal pipeline (focused-widget routing, then `handle`) after each dispatched event, bounded to eight rounds. The db_client showcase's Edit menu now uses it (#3469).
- `ShellApp::take_requested_shell_ops` lets an app ask the shell to show, hide or toggle its sidebar and bottom panel (`ShellRequest`), applied by the shell adapter after every `handle` and `tick`; `ShellView::show_sidebar` completes the show/hide pair (#3476).
- `ShellLayout::main_content_clear_of_grip` returns the main content bounds without the rows the bottom panel's resize grip covers, so a host does not paint widgets where a click starts a panel resize (#3476).
- New `quadraui` crate feature `syntax` (enables `quadraui-editor/syntax`): `app::EditorWidget::with_language(SyntaxLanguage)` attaches tree-sitter highlighting from `quadraui-syntax` to the session's document and feeds its per-line spans into the `Editor` descriptor, mapping each highlight's scope name (`keyword`, `string`, …) to a colour through `Theme` rather than a literal colour; `with_highlighter` still overrides it when both are set (#3484).
- `quadraui::app::EditorWidget::new_with_undo_kind` lets a host pick the document's undo backend (`quadraui_editor::UndoKind::Linear`, `EditorWidget::new`'s existing default, or `Tree`, which keeps every branch reachable — including one a later edit abandons — through the built-in `:` command line's new `:earlier`/`:later` step-count form); `quadraui-py`'s and `quadraui-node`'s `Document`/`CodeEditorHandle` expose the same choice as `undo="linear" | "tree"` (#3485).
- `quadraui-vim` now implements the change/substitute (`c`/`cc`/`C`/`s`/`S`),
  replace-char (`r{char}`/`r<CR>`), case (`~`/`g~`/`gu`/`gU`/`g?` and their
  doubled forms), shift (`<`/`>`/`<<`/`>>`, with `=` emitting a host
  `Effect::HostCommand` instead of reindenting itself) and join (`J`/`gJ`)
  operators, each wrapped in exactly one undo group (#3491).
- `quadraui-vim` now composes every operator (`d`/`c`/`y`/`<`/`>`/`g~`/`gu`/
  `gU`/`g?`) with `i`/`a` + a text object (`diw`, `daw`, `ci"`, `da(`, `dit`,
  `yap`, `d2aw`, …), applying vim's inclusive/exclusive and
  linewise-promotion rules the same way a motion's range does (#3492).
- `quadraui-vim` now implements `Ctrl-A`/`Ctrl-X` number increment/decrement
  with a count (`5<C-a>`), decimal/`0x` hex/`0b` binary/octal per
  `'nrformats'`, negative numbers, the first number at or after the cursor
  on the line, leading-zero width preservation, and cursor landing on the
  last digit (#3493).
- `quadraui-vim` now implements search motions on top of its ported
  `vim_regex`: `/`, `?`, `n`, `N`, `*`, `#`, `g*`, `g#`, search offsets
  (`/pat/e+1`), `'ignorecase'`/`'smartcase'`/`'wrapscan'` from
  `HostContext`, word-bounded `*`/`#` search, and `d`/`y`/`c`/… composed
  with a search as an operator's own motion (`d/pat<CR>`, `dn`). A host
  with its own command-line UI (a `/`/`?` prompt widget that already
  collects the typed pattern) calls `VimEngine::submit_search` directly
  instead of replaying the text key by key (#3497).
- `quadraui-vim` now implements undo/redo (`u`, `Ctrl-R`, `U` with counts,
  as `Effect::Undo`/`Effect::Redo` — undo storage itself still lives in a
  host's own document), scroll and screen motions (`Ctrl-D`/`Ctrl-U`/
  `Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y`/`H`/`M`/`L`/`zt`/`zz`/`zb`/`z<CR>`/
  `z.`/`z-`, reading `HostContext::viewport_rows` and keeping `j`/`k`
  fold-aware through `HostContext::fold_query`), and routes `:`, `gd`,
  `gr`, `g@{motion}` and `Ctrl-W{cmd}` to a host as `Effect::HostCommand`.
  `quadraui::app::EditorWidget` no longer runs vim's `u`/`Ctrl-R` against
  the document itself — `VimEngine` now binds them (#3498).
- `quadraui_vim::VimEngine` exposes `scroll_top()`/`set_scroll_top()`, and
  `quadraui_editor::Keymap` grew `sync_viewport()`/`scroll_top()` (a
  no-op/`None` default, overridden by `VimKeymap`), so `Editor::handle_key`
  keeps a view's `scroll_top`/viewport row count and the vim engine's own
  viewport in sync in both directions — a host's mouse wheel or scrollbar
  drag is visible to `H`/`M`/`L`/`Ctrl-D`/…, and `zt`/`zz`/`zb`/`Ctrl-E`/
  `Ctrl-Y` now move something a host actually renders.
- A `FilesDropped` whose drop position lands on a leaf marked `"drop_target": "rows"` now also dispatches a `FilesDroppedTargetWireEvent{target_id, target_idx}`, resolved by hit-testing the painted frame (#3503).
- A row drag that leaves the window now asks the app for the files its rows stand for (`EventSink::drag_out_paths`, Python `on_drag_out(indices) -> list[path]` on `Table`/`TreeTable`/`List`/`Tree`/`IconGrid`/`TabBar`) and hands them to `PlatformServices::begin_drag_out`, which macOS now implements as a real `NSDraggingSession` — drag rows out to Finder (#3504).
- `KeyBinding` gained 14 universal file-manager verbs (`Rename`, `MoveToTrash`, `Properties`, `NavigateBack`, `NavigateUp`, `OpenItem`, `Refresh`, `NewTab`, `CloseTab`, `NextTab`, `PrevTab`, `NewFolder`, `GoToLocation`, `ToggleHidden`), each resolving and rendering platform-appropriately like the existing `Save`/`Copy`/… variants, plus a `KeyBinding::describe()` method returning a short human-readable verb name for every universal variant (#3505).
- `EditorWidget::descriptor` now consults the session's `View::wrap()` state
  and builds one `EditorLine` per visual row from `quadraui_editor`'s
  `visible_rows` plan, so a long buffer line soft-wraps into several
  on-screen rows (each flagged `is_wrap_continuation`/`segment_col_offset`)
  instead of running off the viewport's right edge unseen (#3534).

### Changed
- A leaf's `"drop_target"` wire key now also accepts `"rows"`/`"widget"` (a bare `true`/`false` still means `"widget"`), and leaves gain a `"drag_payload_kind"` string tag; `DragGestureWireEvent` is reshaped to `DragStarted{id, indices}`, `DragOver{id, target_idx, modifiers}`, `Dropped{source_id, indices, target_id, target_idx, modifiers}` and a new `DragCancelled{id}`, where `indices` is the dragged widget's full multi-selection when the pressed row is already selected, else just that row (#3500).

### Fixed
- `Canvas`'s TUI painter now blends a `TextRun`/`StyledTextRun` cell's background into whatever solid fill is already recorded there (a `Rect`/`RoundedRect` painted underneath it), instead of always painting `theme.background` — text over its own card/header fill no longer shows a mismatched-colour patch behind every character (#3462).
- `RichTextPopup` and `ComboBox`'s dropdown list now paint a drop shadow
  (`PaintSurface::surface_draw_shadow`, driven by `Style::shadow_elevation`
  — already shipped and already used by `Dialog`/`ContextMenu`/`Palette`/
  `Toast`/`Tooltip`) instead of a flat, unshadowed panel — the two overlay
  primitives that gap missed. Both also now report the shadow's bleed
  through `Primitive::paint_bleed`, so the host widens their paint clip
  the same way every other elevated overlay already does. TUI is
  unaffected (`surface_draw_shadow` is a `PaintSurface`-only default
  method; TUI's `CellSurface` path has no shadow concept, consistent with
  every other overlay). Both panels keep their existing sharp corners —
  this change is scoped to the shadow only, not a visual redesign (#3464).
- A pixel-backend `NumberInput` now lays its `-`/`+` steppers out as two square buttons beside the text, with each glyph centred, instead of a 3-pixel stacked column the user could neither see nor click; `Form`'s number field measures room for them. Cell-grid layout is unchanged.
- The resize cursor no longer sticks after the pointer leaves a `Split` divider, a `MultiSectionView` divider drag, or the shell's sidebar divider; each hands back the default arrow.
- A TUI `NumberInput` three rows tall now hit-tests its `+` and `-` where they are painted, side by side on the middle row; clicking `+` there used to step the value down (#3468).
- A `ButtonSize::Large` child of a `ToolbarButton::Group` now stacks its icon
  above its label into its own two rows on TUI, the same shape a top-level
  `Large` action already gets, instead of always falling back to the
  single-row fit a group previously painted every child's content into
  regardless of size (#3526). This still stacks when the `Group` also
  carries a `caption`: the caption paints on its own row below the stacked
  pair instead of displacing it. `Toolbar::measure`'s cell-grid arm now
  reports a 2-row natural height for a `Group` holding a `Large` child (the
  same way it already does for a captioned `Group`'s own caption row), and
  3 rows when a single `Group` has both; a bar given fewer rows than it
  needs falls back gracefully — first dropping the caption, then the
  stacking itself.

## [0.20.0] - 2026-12-14
### Added
- `Icon::codicon("list-unordered")` — a verified list-view glyph, confirmed
  against the bundled font's own `post`/`cmap` tables (#3430).
- `compose::Workspace` gained `active_accent: Option<Color>` plus a
  `with_active_accent` builder, passed through to the `TabBar` it builds —
  previously hardcoded to `None` with no way for a host to set an
  active-tab accent (#3435).
- `ButtonVariant::Ghost` — paints no fill or border at rest, `Theme::hover_bg`
  on hover, and a deeper `Theme::button_pressed_bg` tint when pressed, for a
  button that should read as plain text until interacted with (#3436).
- `quadraui::style_override` — `StyleOverride`/`StyleSets` (plus `FontWeight`
  and the `primary`/`secondary`/`danger`/`subtle` built-in sets), the
  binding-agnostic engine for merging a scoped `Theme`/`Style` override, with
  `hover`/`pressed`/`focus` branches, over whatever is already in effect for
  a subtree — re-exported from `quadraui::prelude` (#3438).
- `quadraui::with_scoped_style` — a Rust-native host helper that applies a
  resolved `StyleOverride` over a `Backend`'s current `Theme`/`Style` for one
  paint call, restoring exactly what it changed afterward (skipping the
  `Backend::set_theme`/`set_style` call entirely when nothing would change),
  built the same way `quadraui-binding-core`'s own `push_styled_override`/
  `pop_styled_override` already apply a wire-decoded override. Proves the
  "define once, apply everywhere, hover-reactive" styling shape against one
  primitive (`Button`, TUI) with an app-owned `StyleSets` registry and a
  `"primary"` class carrying its own `hover` branch, resolved against the
  same `PaintEnv`/`InteractionState` hover/press/focus signals every widget
  already reads — see `examples/tui_style_classes.rs` (#3439).
- `StyleOverride` gained a fluent builder (`StyleOverride::new().bg(..)
  .hover(|h| h.border(..))`, one setter per token generated from the same
  `style_override_tokens!` table the struct itself expands from, plus
  hand-written `font_family`/`font_size`/`font_weight`/`hover`/`pressed`/
  `focus` setters) as a less verbose alternative to a struct literal with
  `..StyleOverride::default()`. The Rust-native "define once, apply
  everywhere, hover-reactive" styling shape now also has a second pilot —
  `Switch`, alongside `Button` — proving it generalizes
  (`examples/tui_switch_style.rs`). Documented in `quadraui/docs/GUIDE.md`'s
  "Where to go next" (#3440).
- `quadraui::TextTransform` (`None`/`Uppercase`/`Lowercase`/`Capitalize`) — a
  new `Style::text_transform` token, wired through the same
  `style_override_tokens!`/`merged_over`/`resolve`/`apply_style` machinery
  every other metric token already uses. `Button`'s own `native_surface_paint`
  and `cell_paint` apply it to the already-resolved label content immediately
  before each paint call, so it is backend-symmetric by construction — see
  `examples/tui_text_transform.rs` (#3449). `quadraui-binding-core`'s
  `"style"` wire format decodes the matching `"text_transform"` key through
  the identical generic `metrics` table, with no new decode path.
- `Style::text_transform` now reaches `TreeView` row labels, `DataTable`
  column headers/cell text, and `TreeTable`'s own column-0 tree-cell label
  (a structurally distinct paint path from `DataTable`'s plain columns, so
  it gets its own demo + driver test rather than being assumed covered).
  Applied at paint time only, mapped per-span for `TreeRow::text`/
  `DataRow::cells` (both `StyledText`) so each span's own colour survives,
  the same already-resolved-text transform `Button`'s own paint already
  applied (#3449) — no new `Backend` method or `Primitive` capability.
  `DataTable`'s pixel-backend `TablePaintCtx` and TUI `RowPaintCtx` both
  gained a `style` field to carry the token through — see
  `examples/tui_tree_text_transform.rs` /
  `examples/tui_data_table_text_transform.rs` /
  `examples/tui_tree_table_text_transform.rs` (#3457).

### Fixed
- `Toolbar::Group` paints a rounded-corner border and subtle background
  fill, using the real `Style::corner_radius`, instead of a sharp-cornered
  outline — matching the rounded chrome every button inside the group
  already paints (#3428). A grouped `Action` button with its own `spec`
  also now resolves against the real `Style` reaching `Toolbar::paint`,
  instead of a hardcoded `Style::default()` that ignored any host
  override.
- `DiffView`'s side-by-side mode now paints a `Changed` row with a real,
  distinct colour (`Theme::git_modified`/the new `Theme::diff_changed_bg`)
  instead of reusing `Removed`'s red on the left and `Added`'s green on
  the right independently (#3432).
- `DiffView` side-by-side mode no longer tints body text by row status — only
  the pane background does; status is now carried by a narrow marker glyph
  (`-`/`+`/`~`) in front of each pane's text, and a side with no counterpart
  line shows a "—" placeholder instead of staying blank (#3444).
- TUI `Toolbar::Group` now paints its brackets, inter-child dividers, and a
  resting/disabled child's own background in a tint 15% darker than the rest
  of the bar (`bar_bg.darken(0.15)`), distinguishing a button group's
  interior from the flat toolbar the same way the GUI backends' rounded
  group fill already does (#3445).
- `Canvas`'s TUI painter now paints a whole-cell-aligned `RoundedRect` fill and `StrokeRect` border through the backend's real solid-cell background and `CellSurface::draw_border` box-drawing glyphs instead of braille dots, matching the crispness `Rect` fills already had (#3454).

## [0.19.0] - 2026-12-13
### Added
- `PlatformServices::show_file_open_dialog_multi` lets a caller open a
  file dialog that returns more than one path (#3238), defaulting to
  wrapping `show_file_open_dialog`'s single result so no backend is
  forced to implement it. TUI backs it for real: `compose::PathPicker`
  gained multi-select (`PathPicker::with_multi_select`, `Tab` to
  mark/unmark a row by path identity, `PathPickerAction::MarksChanged`,
  `PathPicker::marked_paths`), and `TuiPlatformServices` drives it through
  the existing nested draw-and-read loop. Whether a directory row is
  markable is the picker kind's own call
  (`PickerKind::marks_directories`): a file dialog refuses to mark one,
  since its marks must resolve to files it can open, while a folder
  picker's marks are exactly its directories. GTK, macOS and Win keep the
  default single-path fallback.
- `PathPicker::confirmed_paths` resolves an Enter confirmation to the
  marked rows (or the confirmed row alone when nothing is marked), and
  `FilePicker::from_dialog_options` / `FolderPicker::from_dialog_options`
  build a picker straight from a `FileDialogOptions`.
- `DataTableEvent::KeyPressed` (and `TreeTableEvent::KeyPressed`, forwarded
  from it) reports an unmodified key `Tree`/`DataTable` doesn't claim for
  navigation (#3246); `TreeView`'s own `TreeEvent::KeyPressed` now also
  fires for an unmodified printable char consumed by typeahead, so an app
  with its own shortcut on the same key (a filter box's `/`, a rename
  session's letters) still sees it even when the widget's typeahead also
  acted on it.
- `@quadraui/node/app` and `quadraui.app` both gain `CodeEditor`/`Document`:
  a host-owning, "any app, few lines" wrapper around `EditorWidget`'s real
  vim/VS Code engine, undo, and built-in `:`/`/`/`?` command line.
  `Document` (`getText`/`setText`/`getSelection`/`getCursorOffset`,
  `get_text`/`set_text`/`get_selection`/`get_cursor_offset` in Python) owns
  the session; `CodeEditor(doc, {id, keymap, onChange, onSelectionChange,
  onModeChanged, onCommand, onHostCommand})` renders it and reports
  `change`/`selection`/`mode_changed`/`command`/`host_command` events. Sits
  beside the existing display-only `Editor()` builder rather than replacing
  it. `EditorWidget` itself gains the small additive surface this needed:
  `set_text`, `cursor_offset`, `set_viewport_size`, and
  `take_host_commands` (#3273).
- Added `compose::Ribbon` (#3316): a `TabBar` stacked over a per-tab
  `Toolbar`, picking which toolbar to show from the tab bar's active tab
  and painting each child through its own existing `Primitive` painter.
  Demoed by `tui_ribbon` / `examples/common/ribbon_demo.rs`.
- `quadraui-binding-core`'s wire `HitDetail` gains a `Row { index }` variant
  (#3320), reported as `DragGestureWireEvent::DragStarted`/`DragOver`'s own
  `source_detail`/`target_detail` when a drag gesture arms or continues over
  a `List`/`DataTable`/`TreeTable` leaf — the row index decoded from that
  widget's own `*SubPart::row()`/`.item()`, the same addressing
  `Interactive::sub_regions` already exposes for hover/press. Built only at
  those two `GestureDrag` sites; every other click/hover still resolves
  through the existing `HitDetail::WidgetBody`.
- A `"sidebar_panel"` wire node's own chrome dict now accepts the optional
  `"draggable"`/`"drop_target"` keys (#3322), the same drag-role pair a
  leaf's `LeafCommon` already carries: either is recorded against the
  panel's own id in `DecodeDiagnostics::drag_roles`'s id-keyed side table,
  so a sidebar place can opt into a drag role the same way a leaf widget
  can. Every other container kind still rejects both keys unconditionally.
- Double-clicking inside an `EditorWidget` selects the word, whitespace
  run or punctuation run under the pointer instead of just moving the
  cursor there; Shift-double-click extends the current selection to the
  far edge of that run (#3331).
- `EditorWidget` now has a built-in, overridable `:` command line and
  `/`/`?` search prompt: `:` runs its line through `quadraui-editor`'s
  ex-core (`:s/a/b/`, `:g`, ranges, …), `/`/`?` search with incremental
  highlight as you type and `n`/`N` to repeat, and `mode_label()` reports
  `"Command"`/`"Search"` while either is open. An app can disable the
  built-in `:`/`/`/`?` trigger (`with_command_line(false)`) and drive
  `open_command_line`/`open_search` from its own key instead. The editor's
  cursor shape now also distinguishes vim's Replace mode (underline) from
  Normal/Visual (block) (#3332).
- `QuiAppActions` (from `QuiApp.actions()`) gains `clipboard_write_text`,
  `clipboard_read_file_list` and `clipboard_write_file_list` (#3346), so a
  registered event/tick handler can reach the clipboard without the
  `RuntimeError: Already borrowed` a direct `QuiApp.clipboard_write_text`/
  `clipboard_read_file_list` call raises from inside one. These apply
  immediately rather than through the deferred-action queue every other
  `QuiAppActions` method uses, since clipboard access never touches the
  live `(Backend, PyAppLogic)` pair a handler's dispatch holds borrowed.
  `Clipboard::write_file_list` is a new backend-neutral trait method
  (default `Err(Unsupported)`); no backend overrides it yet.
- quadraui-py: `QuiApp.titlebar_control_inset()` returns
  `Backend::titlebar_control_inset` as an `(x, y, width, height)` tuple
  (always `(0.0, 0.0, 0.0, 0.0)` on the headless backend), and
  `QuiApp.run_native()` takes a `client_side_titlebar=False` keyword that
  opts into `macos::RunConfig::client_side_titlebar` on the `macos` feature
  and is accepted and ignored on `gtk`/`win` (#3347).
- quadraui-binding-core: a render callback's layout-tree leaf dict can set
  `"title_bar": true` to designate that leaf as title-bar content —
  `command_center`, say — rather than an ordinary in-window node. The
  engine carves `Backend::titlebar_control_inset` out of the leading edge
  of that leaf's own area before resolving and painting it, so its
  content never renders under backend-drawn window controls (#3347).
- `quadraui::app::EditorWidget` (#3360): a text editor for the app layer.
  It holds a `quadraui_editor` session (document, view, undo history and a
  vim or VS Code keymap) and draws its view through the `Editor` widget
  primitive. That covers the text, syntax spans from a highlighter hook, a
  line-number gutter, the primary cursor (block or bar for the mode) and
  selection, and every extra cursor and selection. Key presses go to the
  keymap while the editor has keyboard focus. A click places the cursor,
  Shift-click or a drag extends the selection, and the wheel scrolls.
  `EditorInput` is the message type the widget reports. `Node::on_key`
  turns a focused leaf's key presses into messages. `quadraui` now depends
  on `quadraui-editor` and `quadraui-text` and re-exports the first as
  `quadraui::app::quadraui_editor`. The `From` conversions between
  quadraui's and `quadraui-text`'s `Key`/`NamedKey`/`Modifiers` now live in
  `quadraui`, and `quadraui-text`'s `quadraui` feature is gone. Example:
  `tui_editor_widget`.
- `DataTable::row_height` and `DataTable::cell_padding_x` let one table
  paint denser or more generously than the app's ambient chrome font,
  independent of `Style::row_height` (which only floors every widget's row
  pitch app-wide and never shrinks it) (#3377). `row_height` overrides the
  row/header pitch on GTK, macOS and Win (`header_height` scales with it,
  `* 1.2`); it has no effect on TUI, whose rasteriser paints exactly one
  cell per row regardless. `cell_padding_x` insets every header/body/footer
  cell's text on both sides, on every backend (terminal cells on TUI,
  rounded), and grows a `ColumnWidth::Content` column's auto-sized width by
  the same amount so padding a table never regresses it into ellipsis.
- `TextInput::line_spans` lets a consumer overlay per-line `StyledSpan` runs
  for syntax highlighting (keyword colour, string colour, …) on top of the
  plain-text `lines` the editing model still operates on (#3378). Optional
  and defaulted to `None`, so existing consumers paint exactly as before;
  set it with the new `TextInput::with_line_spans` builder. Both the pixel
  (`native_surface_paint`) and cell-grid (TUI) painters honour it, painting
  each span in its own `fg`/`bg` and falling back to the theme foreground
  for any line it doesn't cover. `Editor`/`EditorLine` remains the primitive
  for highlighting that also needs byte-range diagnostics, selection, or
  git-status decoration alongside the spans.
- `PlatformServices::list_trash` enumerates everything currently in the
  platform trash/recycle bin — the read side of
  `move_to_trash`/`restore_from_trash` — as a `Vec<TrashItem>` (`id`,
  `original_path`, `time_deleted`), backed by the `trash` crate's
  `os_limited::list()` on Windows and freedesktop.org-Unix (#3381). TUI
  and GTK get full support there, Win-GUI on Windows; macOS keeps the
  default `Unsupported`, the same gap `restore_from_trash` already has.
  `QuiApp.list_trash()`/`QuiAppActions.list_trash()` expose it to Python
  as a list of `{"id", "original_path", "time_deleted"}` dicts, so
  `quadrafiles` can build a browsable Trash/Recycle Bin sidebar place
  with Put Back.
- `PlatformServices::run_in_terminal` (#3383): suspends raw mode and the
  alternate screen, hands the real terminal to a child process
  (`argv[0]`/`argv[1..]`), blocks until it exits, and restores/repaints —
  the `$EDITOR`/`$PAGER`/subshell shape a file manager needs. TUI is the
  one real implementation; every other backend keeps the `Unsupported`
  default, since a GUI app has no controlling terminal session to hand
  over. Exposed to Python as `QuiApp.run_in_terminal`/
  `QuiAppActions.run_in_terminal`.
- `Toolbar::item_gap` opens fixed blank space between each pair of adjacent
  top-level buttons, so un-grouped `Action` items no longer have to pack
  edge-to-edge (#3388). `0.0` by default (today's behaviour, unchanged);
  honoured by `Toolbar::layout_with_options`/`layout_with_overflow` on
  every unit (pixel and the TUI cell grid), including the `Wrap`/`Menu`
  overflow modes, and reachable through the widget contract via
  `Toolbar::with_item_gap`/`ToolbarLayoutOptions::with_item_gap`.
- `FormSpacing::row_gap` adds vertical space between adjacent `Form` field
  rows (not before the first or after the last), distinct from `padding`
  (outer inset) and `item_gap` (space between items within one row).
  Defaults to `0.0`, reproducing today's flush-against-each-other row
  stacking exactly (#3391).
- `DataTable`/`TreeTable` right-click on the header strip (rather than a
  row) now reports `DataTableEvent::HeaderContextMenuRequested { col,
  position }` (#3399), threaded through `TreeTableEvent`,
  `TreeTableControllerEvent` and `TreeTableModelEvent` the same way
  `ContextMenuRequested` already is — an app can open a column-picker
  menu on a header right-click instead of only through a menu bar.
- `PlatformServices::icon_for_path`/`PlatformServices::thumbnail_for_path`
  give a host-level seam for a real per-platform file icon (by type) and
  content thumbnail, returning the same `ImageSource::Bytes` shape
  `TrayService::set_icon` already consumes (#3400). Both default to
  `BackendError::Unsupported` on every in-tree backend — wiring GTK's
  icon-theme lookup, macOS's `NSWorkspace`, and Windows' `SHGetFileInfo`
  behind them is separate, backend-specific follow-on work.
- `ShellApp::take_requested_bottom_panel_tab` — the bottom-panel tab
  strip's own counterpart to `ShellApp::take_requested_panel`: an app can
  now request a specific bottom-panel tab become active (and the panel
  shown) without the user clicking the tab strip itself, e.g. a menu
  command that opens a terminal tab directly.
- `AppMenu::render_dropdown` paints only the open dropdown cascade, for a
  host whose other content (a sidebar, a tab strip, …) paints after the
  bar and can spatially overlap where the dropdown opens: paint the bar
  early with `AppMenu::build_menu_bar` + `MenuBar::present`, paint that
  other content, then call `render_dropdown` last so the cascade lands on
  top of it instead of underneath it (#3418).

### Changed
- `quadraui-editor` no longer depends on `quadraui` (#3359), breaking the
  package-graph cycle that blocked `quadraui` from ever depending on
  `quadraui-editor`: its undo history now carries a self-contained linear
  `UndoStack`, and `quadraui_editor::decorations` exposes its own
  `DiagnosticSeverity`/`GitLineStatus`/`DecorationStyle` types instead of
  `quadraui`'s widget-primitive ones. A host painting through `quadraui`'s
  `Editor`/`EditorLine` converts between the two at its own boundary.
- `DataTable`'s live pointer-drag column resize now calls its own
  `DataTableLayout::drag_divider` — the same reciprocal two-column resize
  `column_overrides` already supported through that helper — instead of
  emitting only the dragged column's own width. `DataTableEvent::ColumnResized`
  (and the equivalent `TreeTableEvent`/`TreeTableControllerEvent`/
  `TreeTableModelEvent` variants) now carries the complete resulting
  `overrides` vector instead of a single `width`; an app applies it to
  `column_overrides` wholesale (#3390).

### Fixed
- `ToolbarButton::Group::caption` now paints on GTK/macOS/Windows, not just
  TUI (#3355): a pixel surface reserves the extra text line
  `Toolbar::measure` already grew for a cell grid, `Primitive::layout`
  carves it out of the group's own children, and
  `native_surface_paint::paint_group` paints the caption into that strip in
  `theme.muted_fg` — the Excel ribbon "labelled group box" look, matching
  the terminal rasteriser's existing caption row.
- `ComboBox`'s cell-backend paint no longer lets its field text clobber the
  frame's own left border corner (#3375): the text now paints inset by one
  column on each side, matching the dropdown row labels' own convention,
  instead of starting at the field's own left edge and overwriting
  `stroke_square_frame`'s opening corner.
- `NumberInput`'s cell-backend paint no longer renders its stepper as
  fragmented box-drawing at odd control heights (#3375): it now paints one
  frame for the whole control and places the value/stepper glyphs on that
  frame's own interior rows, instead of nesting two independently-rounded
  stepper frames inside it whose `half_height` split only tiled cleanly at
  an even height.
- `Workspace` now applies `TabBarEvent::TabReordered` from its own strip
  (#3375): dragging a tab past another one in the same bar reorders the
  workspace via `WorkspaceEvent::Reordered`, instead of the event being
  silently dropped by `map_tab_event`'s catch-all.
- `compose::Sidebar`'s active-section marker (the small leading glyph
  `Sidebar::view` prepends to a section's title) now only paints when more
  than one section is visible (#3375). With exactly one section — always
  trivially "active" — the marker previously still painted, reading as a
  disclosure chevron whose collapsed/expanded state didn't match the
  (always-expanded) tree content underneath it.
- `ComboBox`'s open dropdown now also commits a row on a left
  *double*-click, not only a single press (#3375). Any backend's
  `DoubleClickDetector` folds a `MouseDown` into a `DoubleClick` when it
  lands close enough, in position and time, to the *previous* left press
  regardless of which widget that press landed on — so clicking the field
  open and then quickly picking a nearby option could fold into a
  double-click the dropdown's row handler silently swallowed instead of
  committing.
- `ButtonVariant::Primary`'s label (and icon glyph) now paint in
  `Theme::button_primary_fg()`, a near-black/near-white colour derived from
  `Theme::accent_bg`'s own luminance, instead of the fixed `Theme::foreground`
  every other variant uses — fixing low-contrast label text on a bright
  accent fill, on both `native_surface_paint` and the TUI cell painter
  (#3379).
- `ToolbarButton::Group` child `Action`s with an explicit `ButtonSpec` now
  paint through the shared `button::native_surface_paint::paint` path, the
  same filled/bordered/rounded pill chrome a top-level spec-backed `Action`
  already gets, instead of `native_surface_paint::paint_group` silently
  dropping the child's `spec` and falling back to a flat hover/active
  highlight plus plain text (#3395).
- `Dialog`'s content-area sizing for an embedded `Form` now reserves
  `FormSpacing::padding * 2.0`, matching `Form::layout`'s own four-edge
  inset, instead of reserving it once — fixing the form's last field row
  clipping off whenever `padding` was set to a nonzero value, on both the
  pixel (`measure_generic_inner`) and TUI cell-grid (`cell_measure`) sizing
  paths (#3396).

## [0.18.0] - 2026-12-10
### Added
- `Icon::codicon` gains Office-ribbon-adjacent names from upstream codicon
  0.0.46: `"bold"`, `"italic"`, `"filter"`, `"link"`, `"link-external"`,
  `"clippy"`, `"paintcan"`, `"arrow-up"`, `"arrow-down"`, `"percentage"`,
  `"table"`, `"graph"`, `"graph-line"`, `"pie-chart"` (#3255).
- `quadraui-editor` gains the editor's view/session layer: `Editor` owns
  every open `Document` and `View` by id, so several views can show the
  same document and stay consistent under edits made through either one
  (#3267). `View` swaps its `Keymap` at runtime between `VsCodeKeymap`
  and `VimKeymap` over the same selections, preserving cursor/selection
  across the switch. `EditorHost` is the one trait a host implements back
  (clipboard, save, cross-file jump, unknown commands, messages);
  `Editor::handle_key`'s default effect handling covers undo/redo,
  mode tracking and an in-process clipboard fallback so a host doesn't
  have to. `Registers`/`GlobalMarks`, owned by `Editor`, hold state that
  outlives any one document; `quadraui-text` gains the `RegisterStore`
  trait a register-aware engine reads/writes through.
- `quadraui-edit`'s `EditEngine` gains VS Code-style typing and
  multi-cursor (#3268): a plain character, `Enter`, `Backspace` and
  `Delete` now edit the buffer directly, same shape whether one or several
  selections are active (`Ctrl+D` "Add Selection To Next Find Match",
  `Ctrl+Shift+L` "Select All Occurrences", `Ctrl+Alt+Up`/`Down` add a
  cursor above/below, `Escape` drops every selection but the primary).
  `EditEngine::paste` now distributes one clipboard piece per cursor when
  the piece count matches the cursor count, VS Code's own multi-cursor
  paste convention. `quadraui-editor`'s `VimKeymap` collapses inherited
  extra selections back to the primary once it sees Normal mode, since
  vim mode has no multi-cursor grammar of its own.
- `EditorLine::annotation_runs` carries per-run colours for inline
  annotation / virtual text (#3306): each `AnnotationRun { text, fg }`
  falls back to `theme.annotation_fg` when `fg` is `None`, so a
  consumer whose virtual-text chunks carry their own `hl_group` (e.g.
  an error-lens style extension) can paint them in distinct colours
  instead of one shared ambient one. `EditorLine::annotation` (the
  single-string field) still paints unchanged when `annotation_runs`
  is empty. The TUI and GTK/pixel backends also now pad the first
  annotation run by one cell/char from the line's own content,
  matching Neovim's `virt_text_pos = "eol"` convention (TUI previously
  had no gap; GTK's gap narrows from two cells to one).
- `ButtonSpec::size` carries a new `ButtonSize` (#3314): `ButtonSize::Large`
  stacks an icon above a label on two rows instead of the existing
  side-by-side layout — a toolbar "big button" variant. TUI only today:
  `Toolbar`'s cell-grid rasteriser paints a `ToolbarButton::Action` whose
  `spec.size` is `Large` with its icon on one row and its (truncated) label
  on the next when the toolbar area has a second row to stack into, falling
  back to a single row — icon and label fitted into that same stack-sized
  slot, truncated with `…` if they still don't fit — otherwise.
  `ButtonSize::Normal` (the default) is unaffected.
  Stacking applies only to a top-level `Action` on a horizontal toolbar; a
  `Large` child of a `ToolbarButton::Group` paints the same fitted
  single-row fallback, and a vertical toolbar ignores the size.
- `ToolbarButton::Group` carries a new optional `caption` field (#3315): a
  **visible** caption painted under (or, when there's no spare row, over)
  the group's shared `[ … ]` bracket frame — e.g. "Font", "Alignment" —
  distinct from the existing `label` field, which only an assistive
  technology reads. TUI only today: the cell-grid rasteriser paints it one
  row away from the group's own content row, inset one cell from each
  bracket, when the toolbar's painted area has a spare row to spend;
  `Toolbar::measure`'s cell-grid arm now reports a 2-row natural height for
  a bar with any top-level captioned `Group`, so a caller that sizes the
  toolbar from its own measurement reserves that row automatically.
  `caption: None` (the default) leaves every existing `Group` unchanged.
- `IconGrid` now addresses its tiles through `Interactive::sub_regions`
  (#3321): `IconGridSubPart::Item(idx)` round-trips through
  `sub_target`/`from_sub_target`, built from `IconGridLayout::hit_regions`,
  giving the runtime per-tile hover/press the same way `ListView`,
  `DataTable` and `TreeTable` already address their rows.

### Fixed
- `TreeView` and `TreeTable`/`TreeTableController` no longer swallow a bare
  Space pressed on a selected leaf row (#3338): with nothing to expand or
  collapse, the key now resolves to `Handled::Ignored` instead of
  `Handled::Consumed`, so it still reaches the host's own shortcut handling
  (a registered accelerator, or the app's generic key handler) instead of
  being dropped before any event is reported.
- `Sidebar`/`MultiSectionView`'s expanded tree sections on a cell-grid (TUI)
  backend no longer clone every loaded row just to suppress the tree's own
  scrollbar when the section's gutter already draws one (#3341):
  `TreeView::layout_with_scrollbar_override` bakes the suppression into the
  layout itself, so a sidebar with thousands of rows in one section no
  longer pays an allocation proportional to its row count on every layout
  pass that reaches it.

## [0.17.0] - 2026-12-09
### Added
- New `quadraui-vim` crate: a UI-free Vim modal-editing engine
  (`quadraui_vim::VimEngine`) built on `quadraui-text`'s `TextBuffer`/
  `Selections`/`Key`/`Effect` seam, with the vim `Mode`
  (Normal/Insert/Visual, the latter carrying a character/line/block
  `VisualKind`) and `HostContext` (the `'shiftwidth'`/`'iskeyword'`/
  `'whichwrap'`/… options its grammar reads). Ships a minimal grammar
  (`h`/`j`/`k`/`l`, `i`, `<Esc>`, `x` with counts) proving the key → edit →
  effect loop end to end, plus `vim_regex` (Vim-pattern → Rust `regex`
  translation) and `digraphs` (the Neovim default digraph table and
  `:digraphs` grid renderer), ported from vimcode (#1938).
- New `quadraui-editor` crate: a UI-free editor document model
  (`quadraui_editor::Document`) combining a rope-backed `TextBuffer`
  (`RopeBuffer`), undo storage behind one API with a linear and a tree
  backend (`UndoKind::Linear` / `UndoKind::Tree`, the latter for
  `:earlier`/`:later`-style branch-preserving undo), range marks that
  shift across edits and undo/redo (`MarkSet`), and an optionally
  attached `quadraui-syntax` tree kept in sync on every edit behind the
  `syntax` feature (#3265).
- `Toolbar::hovered_index: Option<usize>` lets a host that drives this
  widget directly (bypassing `Interactive`/`AppLogic::frame_tree` routing)
  paint a hover highlight, the same host-driven shape `Toolbar::focused_index`
  already has for keyboard focus (#3287).

### Changed
- `quadraui-text`'s `Effect::ClipboardSet(String)` is now
  `Effect::ClipboardSet { text: String, linewise: bool }` (#1938): carries
  vim's linewise yank/put (`yy`/`p`) and VS Code's whole-line copy
  (Ctrl+C with no selection) through the same variant instead of losing
  that distinction. `Effect` also gains `Jump { file: Option<String>, pos:
  Pos }` for cross-file marks and the jumplist.
- `quadraui-text`'s `TextBuffer::line` now returns `Cow<'_, str>` instead of
  `&str` (#3265): a rope-backed buffer can't always borrow a whole line out of
  its underlying chunks, so the seam now lets an implementation hand back an
  assembled `Cow::Owned` line when it has to, and a borrowed one when it can.

## [0.16.0] - 2026-12-08
### Added
- `TabBar` gains `MenuBar`'s own `&`-prefix Alt-activation mnemonic
  convention, opt-in via the new `TabBar::mnemonics` field (default
  `false`, so an existing file-tab bar whose labels may contain a literal
  `&` keeps painting it unchanged): with `mnemonics: true`, a
  `TabItem::label` like `"&Overview"` paints as `"Overview"` with the `O`
  underlined, `TabBar::find_alt_target` resolves which tab an Alt+char key
  names (mirroring `MenuBar::find_alt_target`), and `Interactive::handle`'s
  own Alt+char arm activates it directly — the seam `quadracalc`'s ribbon
  tab strip (`crate::ribbon::tab_strip`) needs to extend the menu-bar
  mnemonic convention to ribbon tabs (#3262).
- New `quadraui-syntax` workspace crate (#3264): vimcode's tree-sitter
  highlighting layer, lifted with no UI dependency. `Syntax::apply_edit`
  reparses incrementally from the same `quadraui_text::Edit` a buffer
  applies (or `Syntax::reparse_incremental` from the buffer's new text),
  and `Syntax::line_highlights` returns `highlights[line] = spans` of
  `HighlightSpan { start_byte, end_byte, scope }`: line-relative byte
  ranges named by theme scope, never colours. Each grammar is a cargo
  feature (all on by default): rust, python, javascript, typescript, go,
  c, cpp, c-sharp, java, ruby, html, css, json, bash, toml, yaml, lua,
  markdown, latex, and new `sql` (DerekStride/tree-sitter-sql, published
  as `tree-sitter-sequel`, MIT, ABI 15).
- `TreeTableControllerDescriptor` (`TreeTableModel`) gains `selected_ids` /
  `selection_mode` for a Ctrl/Cmd- and Shift-aware multi-selection, keyed by
  node id, and a `striped` flag — DataTable parity for the hierarchical
  tree table (#3285). `TreeTableControllerWireEvent` gains
  `SelectionSet { ids }` to report the full multi-selection.

### Fixed
- TUI `DataTable` no longer drops column separators when resolved column widths are fractional: a column's cell bounds now round both edges instead of rounding its start and width independently, so adjacent columns tile without overlap.

## [0.15.1] - 2026-12-05
### Added
- `TabBar` gains drag-to-reorder within a single bar (#3092): a press on
  a tab body, a move past the drag threshold, and a release on a
  different tab emit `TabBarEvent::TabReordered { from_index, to_index }`,
  which `TabBarState::reorder`/`Interactive::follow_event` renumber the
  widget's own active-tab tracking against the same way a close does.
  Reordering across panes is unchanged — that stays `TabGroup`'s own
  cross-pane drag.
- `CellGrid` gains portable row/column sizing alongside its existing
  surface-native fields: `row_height`/`col_width` (`1.0` is one text line
  or one character-width on every backend — TUI and a pixel backend
  alike), `col_sizes` for a per-column fixed portable width or a
  proportional fill share (`CellColumnWidth::Fr`, the `"1fr"` CSS Grid
  track convention), `row_sizes` for a per-row portable height override,
  and a `Primitive::measure` that reports the grid's header-plus-rows
  content height for a `size: "content"` layout slot (#3194).
  `default_row_height`/`default_col_width`/`row_heights`/`col_widths` keep
  their literal surface-native meaning unchanged for a caller (e.g.
  quadracalc) that already derives real pixel sizes itself; the new
  fields are additive and default to `None`/empty, so every existing
  descriptor — and TUI's own paint output — is unaffected. The Node
  (`rowHeight`/`colWidth`/`colWidths`/`rowHeights`) and Python
  (`row_height`/`col_width`/`col_widths`/`row_heights`) `CellGrid`
  app-layer builders now emit the portable fields by default, with
  `colWidths`/`col_widths` accepting a number, `"Nfr"`, or `"auto"` per
  column, and `rowHeights`/`row_heights` (despite the plural, unchanged
  name) now resolving onto the portable `row_sizes` wire field rather
  than a surface-native one. The Python app runtime's `CellGrid` event
  dispatch (`on_navigate`, `on_cursor_move`, `on_cells_requested`,
  `on_edit_request`/`on_edit_start`/`on_edit_change`/`on_edit_commit`/
  `on_edit_cancel`) now actually fires — it was wired on the Node side
  only.
- `CellGrid` gains `edit_on_click` and a checkbox cell kind, for
  form-style tables like Bruno's Params panel (#3195). With
  `edit_on_click` set, a single click on an editable cell starts its
  inline edit with the caret placed at the clicked position (a
  double-click always does this, regardless of the flag); a `Cell` can
  now carry `CellKind::Checkbox { checked }` (`CellGridCheckbox(checked)`
  in `quadraui.app`, `cellGridCheckbox(checked)` in `@quadraui/node/app`),
  painted as a real checkbox on a pixel backend and `[x]`/`[ ]` on TUI,
  which a click or Space toggles via the new `CellGridEvent::CellToggled`
  instead of starting an edit. A new `CellGridEvent::CellClicked { row,
  col, button }` fires alongside whichever of the above a press already
  raises, so a host can attach a per-row action (e.g. a delete icon) to
  any cell without a dedicated button column. Both app layers expose
  `on_toggle`/`onToggle` and `on_cell_click`/`onCellClick` callbacks.
- `TreeTableController`/`TreeTableModel` report `ContextMenuRequested` and
  `ColumnResized` events, and support row windowing through
  `TreeTableController::set_items_window`/`rows_requested` and
  `TreeTableModel::items_window`, mirroring `DataTable`'s own windowing
  (#3225).
- `@quadraui/node/app` and `quadraui.app` gain a `ComboBox` builder: a
  free-text leaf backed by a fixed `choices` list with a type-ahead
  filtered dropdown, for a searchable picker alongside `DropdownField`/
  `Select`'s closed-choice dropdowns (#3229). It is a controlled
  component: `onTextChange`/`onHighlightChange`/`onCommit`/`onCancel`
  (Node) and `on_text_change`/`on_highlight_change`/`on_commit`/
  `on_cancel` (Python) each name the keyword argument the app must feed
  back (`text`+`open`, `highlighted`, `committed`+`text`+`open`, `text`+
  `open` respectively) on the next render, through the same
  `FormEvent::ComboBox*` shapes a `Form`-embedded field would raise.

### Changed
- TUI px → cell rounding for `padding`/`margin`/`gap` now rounds to the
  **nearest** whole cell per axis instead of always rounding up:
  `quantise_spacing_horizontal`/`quantise_spacing_vertical` (and the
  `quantise_margin_*` wrappers) compute `round(px / nominal_cell_px)`,
  ties rounding up, so a small native-looking spacing value (a 4px
  vertical gap) collapses to `0` rows instead of costing a whole blank
  row on every stacked layout that uses it; a `{x: 12, y: 8}` padding
  gives `2` columns / `1` row per side. This changes TUI layout output
  for any app whose px spacing previously sat below half a nominal cell
  on an axis. A size constraint (`Fixed`,
  `min`, `max`, a grid track) is unchanged: `quantise_horizontal`/
  `quantise_vertical` still round up, so a declared size never shrinks
  below what was asked for. Whole-pixel values on a native backend
  (GTK/macOS/Win) are unaffected; a sub-pixel value now rounds to the
  nearest pixel instead of always up.

### Fixed
- A `Content`-sized `TextDisplay`/`Text` now measures its wrapped height at
  the width its container actually gives it, instead of always one row per
  buffer line (#3221): a `Column` sizing a wrapped line to its content no
  longer under-measures it to a rect too short to paint into, on TUI,
  native, and every binding (Node, Python) that resolves a layout through
  `quadraui-binding-core`.
- The Python and Node bindings now paint `image` leaves with real pixels
  under `run_tui()` / `startTui()` (#3224): `quadraui-binding-core`,
  `quadraui-py` and `quadraui-node` enable `quadraui/tui-images`, so a
  Kitty-protocol terminal (kitty, Ghostty) gets Kitty graphics, any other
  truecolor terminal gets the half-block mosaic, and only the rest fall back
  to `fallback_text`. The binding runners already take the same capability
  detection path as the Rust `TuiBackend`. The extension/addon grows by
  about 0.85 MB stripped (~380 KB compressed, ~8%); decoders stay limited to
  PNG, JPEG, GIF and WebP.
- `Toolbar`'s hover/press highlight no longer goes stale on a TUI bar
  narrow enough to flatten a `ToolbarButton::Group` (#3259):
  `Toolbar::part_id`/`Toolbar::interaction_ids` now resolve a painted
  `ToolbarSubPart`'s index against the same flattened/tiered button list
  `Primitive::layout` used, instead of the raw `Toolbar::buttons`.

## [0.15.0] - 2026-12-03
### Added
- `WithFontRole<W>` (`WithFontRole::new(widget, role)`,
  `WithFontRole::monospace(widget)`) and `LayoutCtx::in_font_role` (#3193):
  wrap any widget to measure, lay out and paint it in a chosen
  `FontRole` — e.g. a `TextDisplay` or `TextInput` holding code, a diff or
  a path opts into the user's monospace font — while its state, focus,
  routing and accessibility stay the widget's own.
- `IconGrid` now has a real `Interactive` impl. Arrow keys, Home/End and Page Up/Down move the selection through `icon_grid_move_selection`. Enter, a double-click or the assistive-technology default action fires `IconGridEvent::ItemActivated`. A right-click, the Menu key or Shift+F10 fires the new `IconGridEvent::ContextMenuRequested { idx, position }`. Events reach the app as the new `UiEvent::IconGrid(WidgetId, IconGridEvent)`. The grid's own selection lives in the new `IconGridState` until the app sends a changed `selected_idx`. `IconGridPrimitiveLayout` gains a `selected_idx` field. **Breaking:** `IconGridEvent` gains a variant and no longer derives `Eq`, because `Point` holds `f32` (no consumer hits), so this needs a minor bump.

### Changed
- `Select` now latches its own open/focus state in a new `SelectState`
  (its `Interactive::State`): on a pixel backend, a field press, an
  assistive-technology click, or Enter/Space/Alt+Down while it already
  holds routing focus toggles its option-list popup open on the very
  next frame, with no app round-trip through `Select::focused` required,
  and never moves the choice until a row in the open list is picked
  (#3227). `ComboBox::popups`'s popup size (capped row count × row
  height, under the field) is now a shared `dropdown_popup_size` helper
  that `Select` and a `Form` dropdown row's own popup call too, instead
  of each computing it separately.
- A `Form`'s `FieldKind::Dropdown` field now opens its option-list popup
  through a `FormState::dropdown_open` latch, decoupled from
  `Form::focused_field`: a field press toggles it (closing it again on a
  second press), Enter while it already holds focus latches it open
  too, and a row pick, an outside dismiss or moving focus elsewhere
  closes it — the same latch shape `SelectState::open` gave `Select`
  (#3227). The open list paints as a floating popup on every backend,
  `ComboBox`'s own popup path included: a cell grid now paints it
  through `DropdownOptionsPopup::paint_cells` instead of growing the
  field's own row to show every option in place, so the rows below it
  never move (#3228).
- `ScrolledForm` now forwards its `Form`'s popups, so a `Dropdown` field
  inside one opens its option list on every backend (TUI included), and
  focus alone no longer opens it — only the latch does.

### Fixed
- `TextDisplay` paints in the host's chrome (UI) font by default on every
  native backend (macOS, GTK, Win-GUI), instead of always using the
  editor/monospace font (#3193): a log tail's warning text or a status
  message no longer looks like a terminal pasted into a native window.
  TUI is unchanged — a terminal cell grid has one font by definition.
- `App.runNative()` (Node) now polls native input at frame rate
  (`NATIVE_INPUT_POLL_MS`, 16ms, exported from `@quadraui/node`) instead of
  `run()`'s 250ms fallback default. That default delayed every mouse move and
  click, so hover highlights trailed the pointer (#3217).

## [0.14.0] - 2026-12-02
### Added
- `Breadcrumbs` primitive for address/path bars (#2452): a leaf widget on
  the widget contract (`Primitive` + `A11yPrimitive` + `Interactive`,
  wire kind `"breadcrumbs"`) for a file manager's address/path bar. The
  last crumb is never elided; overflowing crumbs collapse into one `…`
  token (leading crumbs for `BreadcrumbsOverflow::Left`, the crumbs
  between the first and last for `BreadcrumbsOverflow::Middle`), and a
  too-wide solo crumb is end-truncated instead of dropped. Emits
  `CrumbClicked`, `OverflowClicked`, `EditRequested` (a click on empty
  bar space, for a host-supplied "Go to Folder" text field) and
  `CrumbMenuRequested` (a right-click, for an Explorer-style sibling
  menu); Left/Right/Home/End move keyboard focus among crumbs and
  Enter/Space activate the focused one. Theme colours only — no explicit
  per-segment fg/bg.
- `TreeTableControllerDescriptor`/`TreeTableModel` gained `expanded`,
  `vim_keys` and `sort` fields (#3088): `expanded` pins the set of expanded
  node ids from app state the same way `selected_id` pins the selection
  (the user's own chevron/key expand and collapse stand until the app
  sends a changed set, and a lazy node named there fires
  `TreeTableModelEvent::ChildrenRequested` with no chevron click needed);
  `vim_keys` (default `true`) lets `j`/`k` navigate alongside the arrow
  keys; `sort` seeds the header's sort indicator the same way. The
  `quadraui-py`/`quadraui-node` app-layer `TreeTable` node exposes all
  three as `expanded`/`vim_keys`/`sort` (`vimKeys`/`sort` in Node).

### Fixed
- macOS: the native `mouseMoved:`/`mouseDragged:` responders coalesce a
  burst of moves delivered between two paints into one, so the hover
  highlight no longer trails the pointer under a fast mouse or trackpad
  (#3192).
- Native: a focused `Dropdown` `Form` field and a focused `Select` now open
  their full option list as a floating popup sized to every choice at the
  backend's own row height (capped, scrolled so the selection stays in view),
  with every row fully painted and clickable — on a cell grid the field's
  row already grows to show the same list in place, unchanged (#3197).
- GTK/macOS/Win-GUI: `Editor`'s inline line annotation (e.g. vimcode's git
  blame) now measures the end of the line's own text instead of one byte
  past its trailing newline, so it paints after the text with the same
  gap the TUI painter already used, instead of on top of it (#3210).

## [0.13.1] - 2026-11-30
### Fixed
- `Form`'s focused `TextInput`/`PasswordInput` field no longer swallows a
  plain `Up`/`Down` keystroke with zero effect (#3185): it now moves field
  focus to the next/previous stop the same way `Tab`/`Shift+Tab` does, and
  forwards the key unclaimed as a raw `KeyPressed` once there is no further
  stop to move to — the same way an unmapped key like `Escape` already did —
  so an app can act on it (e.g. move focus out of the form).

## [0.13.0] - 2026-11-30
### Added
- `CellGrid` now has a host-set keyboard edit mode, `CellGrid::edit_mode:
  CellEditMode` (#3140). In the default `CellEditMode::Enter` — what typing
  over a cell starts — every arrow key commits the edit and moves the grid
  cursor, exactly as before. In `CellEditMode::Edit` — what F2, a
  double-click or a formula-bar click starts — Left and Right move the caret
  inside the text instead (Shift extends the text selection), while Up,
  Down, Enter, Tab and Escape still commit or cancel. F2 pressed during an
  edit is no longer consumed by the grid, so a host's own key handling sees
  it and can switch modes. The field defaults to `CellEditMode::Enter` and
  `#[serde(default)]`s, so an existing caller and an existing payload both
  keep their current behaviour.
- `BoardModel::has_focus` and `Chat::has_focus` (#3155): both primitives now
  carry a keyboard-focus field, matching `ListView::has_focus` and
  `compose::Sidebar::has_focus`'s existing convention. A host sets it to
  distinguish "this panel holds keyboard focus" from "something is
  selected" — `Board`'s selected-card highlight and `Chat`'s composer
  focus ring (`TextInput::has_focus`) now paint only while the panel
  itself has focus, on both TUI and GTK/macOS/Win. `BoardModel::has_focus`
  deserializes to `true` when a wire payload omits it, so an existing
  Python/Node board keeps its current unconditional highlight until the
  app sends `has_focus` explicitly; in Rust it is a required struct
  field, so every in-repo construction site is updated in this same
  change (breaking for any external Rust caller building a `BoardModel`
  literal).
- `quadraui-lua`: `LuaUi::with_lua(lua, host)` installs the `ui` global onto a
  caller-supplied `mlua::Lua` instead of always building one with
  `Lua::new()`'s full standard library -- a host that needs its own
  restricted `StdLib`/hook/escape setup (e.g. `quadra-lua`'s sandbox) no
  longer has to reconstruct the `ui` global itself to get one. `LuaUi::new`
  is unchanged and now just calls `Self::with_lua(Lua::new(), host)` (#3156).
- `app::Command::Blur` (#3172): a `View::update` can now return
  `Command::Blur` to clear keyboard focus programmatically — e.g. Escape on
  a text field that should lose focus without quitting the whole app. A
  view opts in from `View::on_event`, which runs before `View::quits_on`'s
  default Escape-quits check, so claiming the key this way bypasses it.
  `Run` applies the command with `Backend::set_focus(None)`.

### Fixed
- `quadraui::gtk::run_with` (and `run`, and `quadraui::app::run_native` on
  the `gtk` feature) no longer hands the app's own command-line flags to
  GLib, which rejected them with "Unknown option" before a window opened
  (#3138). GLib sees the program name, the positional file/URL arguments
  and its own `--gapplication-*` options; any other `-`-prefixed argument,
  such as the hero counter's `--gui`, stays for the app to read.
- Tab/Shift+Tab now reach a focused `CellGrid` for its own cell-to-cell
  navigation in a binding instead of being claimed first by the generic
  focus-cycling step (#3162): `quadraui-binding-core`'s
  `InteractionEngine::tab_stops` (the `extra_tab_stops` a binding supplies
  to `preprocess_event`) now excludes a focused non-empty `CellGrid`, the
  same way it already excludes a focused leaf with open per-child focus
  stops.
- `TuiRunner::step`/`pump` now re-render between events when a native
  `Backend::poll_events`/`wait_events` batch hands back more than one
  (fast typing, a paste, key repeat): each event used to apply against
  the same frame/hit map `AppLogic::render` built *before* the batch
  started, so a burst of keys landed as if every keystroke had edited
  the same stale value (#3167).
- The TUI focus ring on a `TreeView` no longer frames the widget's full
  bounds (#3168): `TreeView::focus_ring` narrows it to the selected row's
  own rect, so a tree with no margin reserved around it (e.g. one wired
  straight below a `SidebarPanel` filter row) gets a style-only underline
  on that row instead of a border box that overwrote the row's own text
  and shifted every row below it one column to the right.

## [0.12.2] - 2026-11-28
### Fixed
- A `SectionSize::Content` section of a `MultiSectionView` (and so a
  `Sidebar`) on GTK, macOS and Windows is now sized to the rows its body
  actually paints (#3132). Bodies were measured at the chrome line height
  with fixed multipliers, while trees, lists and forms lay their rows out
  at the chrome line height floored at `Style::row_height` (and a tree's
  non-header rows at `TreeStyle::row_height`), so a section whose last
  row was short of slack — a tree of one header and a single child — had
  that row clipped and its text never painted. Each body is now measured
  at the line heights its own widget lays out at (a form through its own
  `Primitive::measure`); `msv_body_measure` measures a list's items at one
  line height and honours `TreeStyle::row_height` on pixel surfaces.
  Cell-grid layouts are unchanged.

## [0.12.1] - 2026-11-28
### Fixed
- `restore_from_trash` now finds a trashed item when the caller spells its
  path differently from the canonical form the trash recorded (#3129) — a
  Windows 8.3 short path such as `C:\Users\RUNNER~1\...`, a `..` or
  symlinked component, or a relative path. Both sides are compared with
  the parent directory canonicalized, the same normalization
  `move_to_trash` applies, instead of literally. The `trash` dependency
  floor rises to 5.3, whose Windows listing reports an item's real file
  name instead of its shell display name (which drops the extension when
  Explorer hides known extensions, the Windows default) — without it,
  Windows restores neither matched nor put the file back under its own
  name.

## [0.12.0] - 2026-11-28
### Added
- `GtkBackend` now overrides `draw_context_menu_with_state`,
  `draw_palette_with_state` and `draw_menu_bar_with_state` (#2311): a
  hovered or pressed item in a context menu, the command palette's pinned
  create row, or the painted menu-bar strip tints with the theme's
  hover/pressed colours, through the same shared painters every other
  `_with_state` backend override already uses — no app-side hover code
  needed, including from `quadraui-py`/`quadraui-node`.
- `MacBackend` now overrides `draw_context_menu_with_state`,
  `draw_palette_with_state` and `draw_menu_bar_with_state` (#2312): a
  hovered or pressed item in a context menu, the command palette's pinned
  create row, or the painted menu-bar strip tints with the theme's
  hover/pressed colours, through the same shared painters every other
  `_with_state` backend override already uses — no app-side hover code
  needed, including from `quadraui-py`/`quadraui-node`. `DualModePaletteController`
  gains `handle_mouse_move_event`, the hover-tracking twin of
  `handle_mouse_event`, and `render` now paints through
  `Backend::draw_palette_with_state`.
- `WinBackend` now overrides `draw_context_menu_with_state`,
  `draw_palette_with_state` and `draw_menu_bar_with_state` (#2313): a
  hovered or pressed item in a context menu, the command palette's pinned
  create row, or the painted menu-bar strip tints with the theme's
  hover/pressed colours, through the same shared painters every other
  `_with_state` backend override already uses — no app-side hover code
  needed, including from `quadraui-py`/`quadraui-node`.
- `DataTablePaintState`/`ListPaintState` gain a `striped` flag (#2448),
  set via `with_striped(true)`, that tints every other non-selected,
  non-header body row with the new `Theme::row_alt_bg` accessor
  ("zebra striping") — opt-in, default `false`; selection and hover
  highlights still paint on top of the stripe. Honoured on every
  backend (TUI, GTK, macOS, Win32) for both `DataTable` and
  `ListView`. A terminal quantised to `ColorDepth::Ansi16` rounds the
  stripe back to the row's own colour, dropping it automatically on
  low-colour terminals.
- `quadraui::BAR_HEIGHT`/`resolve_bar_height` (#2494): the in-canvas
  `MenuBar` strip's fixed pixel-backend height (30px, VS Code's custom
  title bar) as a metric token, instead of deriving it from the backend's
  own chrome line height. `resolve_bar_height(candidate_line_height)`
  floors `candidate_line_height` at `BAR_HEIGHT` whenever
  `candidate_line_height > 1.0` (GTK/macOS/Win — so a chrome font taller
  than 30px still gets the room it measured) and passes the candidate
  through unchanged on TUI's `1.0`-per-row cell grid. A caller builds its
  `bounds.height` for `MenuBar::layout`/`layout_with_leading` from this
  helper instead of a raw line-height measurement; existing callers are
  unaffected until they opt in.
  `quadraui-gallery`'s `MenuBarDemo` and the `menu_bar_app`/`submenu_app`
  example apps now derive their bar rect the same way, so their
  macOS/GTK/Win capture shows the taller bar.
- `Switch::hovered`/`Switch::pressed` and `RadioOption::hovered`/`RadioOption::pressed`
  (#2512): optional, host-set hover/pressed flags on the descriptors
  themselves, following the same convention `Switch::focused`/`RadioGroup::focused`
  already use. `Backend::draw_switch`/`Backend::draw_radio_group` read these
  directly to tint hover/pressed state, so one call covers both the resting
  and the tinted paint without a separate `InteractionState`.
- `quadraui::NaturalSize` and `quadraui-binding-core`'s
  `ExtraPaint::natural_size` (#2524): every additive leaf kind — `Checkbox`,
  `Switch`, `ProgressBar`, `Image`, `RadioGroup`, `Slider`, `Select`,
  `ComboBox`, `TextInput`, `TextField`, `PasswordInput`, `TextArea`,
  `Spinner`, and more — can now report its own best-effort intrinsic
  `(width, height)`, consulted by a `Row`/`Column` layout tree's
  non-`Stretch` `crate::layout::Align` so `Align::Start`/`Center`/`End`
  sizes these leaves to their own content instead of always degrading to
  the full cross-axis extent, the same treatment `Button`/`TextDisplay`/
  `TabBar` already had. Defaults to `NaturalSize::NONE` (no cheap
  measurement, degrade to `Stretch`), so every extra kind that doesn't
  override it renders exactly as before.
- `"row"`/`"column"` layout-tree nodes gain a `wrap: bool` key (#2525), additive
  via `opt_bool` defaulting to `false` on the wire (an existing render callback
  with no `"wrap"` key keeps laying every child out on a single line). With
  `wrap: true`, children flow onto a new line, stacked along the container's
  cross axis, once the next child would overflow the main-axis extent; each
  line resolves its own `justify`/`align` independently. Rust's
  `crate::layout::LayoutContainer` gains a matching `wrap: bool` field — not
  additive at the Rust struct-literal level (every construction site must now
  list it), but `LayoutContainer` is `quadraui-binding-core`-internal with no
  in-tree or published consumer outside this crate.
- `quadraui::Theme::leaf_hover_bg`/`leaf_pressed_bg`/`leaf_focus_fg` (#2528):
  family-agnostic hover/pressed/focus derivations a per-node style
  override's state-variant branch (`quadraui-binding-core`'s
  `StyleOverride::resolve`) falls back to for a leaf with no
  primitive-specific tint of its own (`button_hover_bg`, `list_hover_bg`,
  and friends remain the primitive-specific derivations). Each tracks an
  existing field (`list_hover_bg`/`list_pressed_bg`/`accent_fg`), so no
  new `Theme` field is added and every existing exhaustive palette
  literal keeps compiling unchanged.
- A `"style"` wire dict (an inline node key, or a `define_style`/
  `defineStyle` argument) now accepts `"font_family"`/`"font_size"`/
  `"font_weight"` and `"hover"`/`"pressed"`/`"focus"` -- see
  `quadraui-py/CHANGELOG.md`/`quadraui-node/CHANGELOG.md` for the wire
  shape both bindings decode through `quadraui-binding-core`'s
  `StyleOverride`/`style_override_fields`.
- GTK backend now emits `UiEvent::SystemThemeChanged` when the OS light/dark
  preference flips live (#2529): connects `gtk4::Settings`' own
  `notify::gtk-application-prefer-dark-theme` signal, plus a best-effort
  watch on the `org.freedesktop.portal.Settings` `SettingChanged` signal for
  desktops that only speak the portal's colour-scheme preference with no
  GTK-side settings bridge. The two producers share one dedup check so a
  flip observed by both still dispatches exactly once.
- `items_window` wire extension key for `ListViewDescriptor`/`TreeViewDescriptor`/
  `DataTableDescriptor`/`TextDisplayDescriptor` (#2531): a render callback can now
  set `{"items_window": {"start": ..., "total": ...}}` alongside its `"items"`/
  `"rows"`/`"lines"` payload to say "this is only a `start..start+len` slice of
  `total` real rows", decoded via `quadraui-binding-core`'s new
  `render::items_window_from_value`. Paired with the new
  `render::rows_requested_for_window`, which computes the bounded `{id, start,
  count}` window (`RowsRequestedEvent`) a binding should ask its app to re-render
  with once scrolling moves outside the currently loaded slice — never proportional
  to `total`, so a 100k-row table with a 50-row window only ever asks for a few
  hundred rows at a time. A descriptor that never sets `items_window` is
  completely unaffected.
- `A11yInfo::description`/`A11yInfo::with_description` (#2534): a
  supplementary accessible description — ARIA's `aria-description` — read
  after an element's label, merged field by field alongside `a11y_label`
  and `live` through `crate::frame::OwnedNode::a11y` overrides, shown in
  an `A11yTree` snapshot as a `desc="..."` state token, and mapped onto
  `accesskit::Node::set_description` under the `a11y` feature. A binding's
  wire decoder (`quadraui-binding-core`) now accepts a leaf-only `"a11y":
  {"label": ..., "description": ..., "live": ...}` key, recording the
  decoded `A11yInfo` against the leaf's id in `DecodeDiagnostics`'s
  id-keyed `a11y_overrides()` side table for the binding to apply.
- `DataTable::selection_mode` and `DataTable::selected_indices` (#2551):
  in `SelectionMode::Multi`, Ctrl/Cmd and Shift clicks, Shift+Up/Down,
  Ctrl/Cmd+A and Ctrl+Space/Insert grow a multi-selection reported as
  `DataTableEvent::SelectionSet`, and `selected_indices` paints it back
  (`DataTable::is_row_selected`). `Single` (the default) treats a modified
  click as a plain one. `SelectionCore` gains `press`, `key`, `extend_by`
  and `sync_painted` (it follows a set the app changes through the
  descriptor) and a `painted` field. A `ListView` takes Ctrl+Space and
  Insert as toggles alongside its existing multi-select gestures; plain
  Space still activates.
- `Float::transparent` (#2558): a `bool` field, `false` by default, that
  skips the background fill `Backend::draw_float` would otherwise paint —
  a border-only (when `border` is also set) overlay through which
  whatever is already painted underneath shows. Honored by every backend
  (`tui::draw_float` and the shared `primitives::float::native_surface_paint::paint`
  GTK/macOS/Win rasteriser), and demonstrated by the `tui_float` /
  `gtk_float` example's overlay banner, which `t` cycles between
  transparent and opaque over the command list. Bindings reach it
  through the optional `transparent` key on the wire
  `FloatDescriptor` (`wire.pyi` / `wire.d.ts`).
- `TuiBackend::kitty_graphics()` reports whether this session's terminal
  supports the Kitty graphics protocol with Unicode placeholders, plus the
  terminal's per-cell pixel size, for later rasterisers to build on
  (#2573). Detection seeds from a cheap environment check
  (`TERM=xterm-kitty`, `TERM_PROGRAM=ghostty`, `KITTY_WINDOW_ID`,
  `GHOSTTY_RESOURCES_DIR`) and is overwritten by a live protocol probe in
  `tui::run`, the same two-stage shape as `kitty_keyboard`/
  `probe_kitty_keyboard`; `QUADRAUI_TUI_GRAPHICS=off`/`kitty` overrides the
  answer in either direction. No rasteriser emits real Kitty graphics
  escape sequences yet — this only detects.
- `quadraui::tui::image_decode` (#2574, behind the new opt-in
  `tui-images` Cargo feature) and `quadraui::tui::kitty_graphics`
  (behind the bare `tui` feature): decode + downscale raster images
  (PNG/JPEG/GIF first-frame/WebP, via the `image` crate) and turn them
  into Kitty graphics protocol bytes — transmit (RGBA or PNG
  passthrough, chunked), Unicode-placeholder virtual placement, delete,
  and placeholder cell content/foreground-colour encoding. Both modules
  are self-contained and not yet wired into any paint path.
- `TuiBackend::register_opaque_rect` lets a rasteriser mark a cell rect as
  painted with non-text content this frame — the seam a terminal-graphics
  rasteriser's placeholder cells wire into (#2575). Post-paint passes skip
  those cells instead of corrupting them: `apply_selection_highlight`
  leaves their fg/bg alone (swapping it would scramble a placeholder cell
  whose foreground colour encodes an image id, not a real colour) and
  substitutes the registered `fallback_text` once per contiguous run
  instead of copying the raw placeholder codepoints; `TuiDriver::inventory`
  reports the rect as a zone rather than a text run, and `screen`/
  `screen_contains` never surface the placeholder. A later paint over part
  of a registered rect (a menu, toast, or dialog opened on top in the same
  frame) wins those cells back for ordinary text behaviour automatically,
  with no need to re-register or shrink the rect.
- `TuiBackend::draw_image` now paints real pixels on a terminal with
  confirmed Kitty-protocol graphics support (`tui-images` Cargo feature,
  truecolor): it decodes through `tui::image_decode`, fills the placed
  cells with `tui::kitty_graphics`'s Unicode placeholder content, queues
  that image's transmit/placement bytes, and reports
  `ImagePaintResult::Painted` (#2576) — the frame-loop wiring for the
  previously-unwired decode (#2574) and protocol-byte (#2575) modules.
  `tui::run::flush_kitty_graphics_writes` flushes the queued bytes to the
  real terminal right after `terminal.draw` returns, and
  `teardown_terminal` deletes every transmitted image on exit. Falls back
  to today's `Image::fallback_text` path and
  `ImagePaintResult::Unsupported` on a bare `tui` build, an unconfirmed
  terminal, or a real decode failure. The TUI `Canvas` `DrawOp::Image` op
  is upgraded the same way.
- `TuiBackend::draw_image` now paints a `▀`-glyph half-block mosaic on a
  truecolor terminal that hasn't confirmed Kitty-protocol graphics support
  (#2577): `tui::image::draw_image_halfblock` decodes through
  `tui::image_decode` and downscales to `(cols × 2·rows)` samples, filling
  each cell's foreground with its top sample and background with its
  bottom sample (alpha-blended onto the theme background), and reports
  `ImagePaintResult::Painted`. A 256/16-colour terminal or a real decode
  failure still falls all the way back to `Image::fallback_text` and
  `ImagePaintResult::Unsupported`, the same as before.
- `FormController` now gives a `Form`-embedded `FieldKind::Slider` field a
  real click/drag/key arm (#2587): a click or drag on the field's painted
  track maps the pointer's x position to a value, and Left/Down, Right/Up,
  Home/End step or jump a focused `Slider` field's value, each emitting
  `FormEvent::SliderChanged` — previously `form_click_event` fell through
  to `FormEvent::FocusChanged` and there was no key handling at all, so
  the only way to move a `Slider` field's value was the a11y
  Increment/Decrement action. The track rect comes from the field's new
  `VisibleFormField::item_bounds` entry, which every layout path now
  populates (`layout_metrics::form_field_measure` for the pixel backends,
  `tui::form`'s cell-unit measure, and `FormController`'s own
  backend-free fallback), so a labeled field — `LabelPosition::Left`, the
  form-wide default — is as click/drag-operable as an unlabeled one, and
  a press on the label column or the value text only focuses the row
  instead of snapping the value to a bound.
- New standalone `TextField` primitive (#2590): a single-line framed text field
  with an optional leading `Icon` (e.g. a search magnifier) and an
  optional clear (×) button, placeable anywhere rather than only as a
  `Form` row (now a `Surface::TextField`/`FrameZone::TextField` zone
  too, so it can sit in a `ScreenLayout` like any other primitive).
  `TextField::layout` scrolls horizontally so the cursor always stays
  visible, and drops the clear button first, then the icon, under
  width pressure. Editing goes through the existing `EditOp`/
  `TextEditor` machinery via the new
  `primitives::text_input::apply_flat_edit_op` bridge, now shared with
  `FormController`'s `FieldKind::TextInput`/`TextArea`/`PasswordInput`
  handling. `Backend::draw_text_field` is required on every backend:
  TUI paints the one-row `[ icon value × ]` rasteriser; GTK/macOS/Win
  share a stroked-box painter built from the same text-run/caret/
  selection routine `Form`'s own `TextInput` row paints with. Exposed
  to Python/JS as the `"text_field"` additive primitive kind.
- New `IconGrid` primitive (#2591): a wrapping grid of large icons with a
  label under each (Finder's Icons view / Explorer's Large icons), built on
  the `quadraui::Primitive` seam from #2607 rather than new `Backend`
  methods. `IconGrid::layout` wraps items into as many columns as fit the
  viewport, stacking tile-rows through `primitives::row_stack`'s shared
  arithmetic, and keeps `selected_idx`'s row inside the viewport the same
  way every other row-stacking primitive's layout does. `icon_grid_move_
  selection` resolves Left/Right/Up/Down/Home/End/PageUp/PageDown against
  the resolved column count. TUI paints each tile as a 2-row icon-glyph +
  truncated-label cell, falling back to a single-row `ls`-style tile when
  the rect is too short for two rows; GUI backends paint through a new
  centred icon/label tile painter shared with `ListView`/`Palette`'s
  existing row-content painter (`row_stack::row_content_paint::
  paint_tile_icon_label`). Single selection only today — `IconGridEvent::
  SelectionSet` carries a `Vec<usize>` so a future multi-select extension
  widens it without a breaking change.
- `IconGrid`'s GUI tile painter (#2592) now paints `IconGridItem::image`
  (scaled to fit the icon band, aspect preserved, falling back to the
  codicon glyph when the backend can't yet decode the thumbnail), wraps a
  tile's label to at most 2 lines before ellipsizing, and fills the
  selected/hovered tile with a rounded highlight plus a focus ring —
  `row_stack::row_content_paint::paint_tile_icon_label`'s new
  `TileHighlight` parameter, shared by every GUI backend through the same
  `native_surface_paint` path GTK/macOS/Win already paint `IconGrid`
  through.
- `ToolbarButton::Group` (#2593): a bordered cluster of `Action`/`Label`
  children — a back/forward pair sharing one pill, or an exclusive segmented
  view-mode switcher — laid out as one item in the toolbar's main-axis pack
  through a new shared `layout_group_children` helper, so every backend
  measures/paints/hit-tests the group's children from the same geometry.
  Clicking a child of an `exclusive: true` group reports the new
  `ToolbarEvent::GroupSelected { group, id }` (now `#[non_exhaustive]`)
  instead of `ButtonClicked`; a non-exclusive group keeps the plain
  `ButtonClicked` contract. GUI backends paint one shared border/background
  around the group with 1px dividers and the active child filled with
  `theme.selected_bg` through `primitives::toolbar::native_surface_paint`'s
  new `paint_group`; TUI paints the same shape as one shared `[ a │ b │ c ]`
  frame — a single bracket pair and `│` dividers, no bracket per child —
  degrading to icon-only children and then to flat (ungrouped) items when
  the bar is too narrow for the group at full size. A registered
  `ToolbarIcons` pair resolves through a `Group`'s children the same way it
  does for a top-level `Action`. Reachable from bindings via the wire
  `ToolbarButtonDescriptor`'s new `Group` variant and `ToolbarEvent`'s new
  `GroupSelected` payload.
- `quadraui::ToolbarButton::Field`/`ToolbarButton::MenuButton` (#2595):
  `Toolbar` can now host an embedded `TextField` search box (`Field`,
  sized `ToolbarItemWidth::Fixed(px_or_cells)` or
  `ToolbarItemWidth::Flex { min, max }` so it grows into spare bar room)
  and a pull-down button (`MenuButton`, painted as a pill plus a trailing
  `▾`, hit-testing to `ToolbarHit::MenuButton` with its own anchor rect in
  `ToolbarLayout::visible_items`) — the Finder-style toolbar shape. New
  `ToolbarEvent::FieldChanged`/`FieldCommitted`/`FieldCleared` variants
  carry a `Field`'s edits; a `Field` is never dropped into a
  `ToolbarOverflow::Menu` overflow menu, shrinking toward its own minimum
  and, past that, painting icon-only instead. The Win dialog-embedded
  toolbar paints both shapes too: a framed slot holding the field's text
  (dimmed placeholder while empty) and the pull-down's label plus `▾`.
- `TreeTable` (#2597): a `DataTable` plus per-row tree metadata
  (`TreeTableNode`: path, indent, expand state, optional icon), built by
  composition rather than as a parallel primitive — `TreeTable::layout`
  calls `DataTable::layout` and lays out column 0's tree cell on top,
  and `TreeTableLayout::hit_test` adds a `Chevron` hit to everything
  `DataTableLayout::hit_test` already resolves. TUI paints it through
  `tui::draw_tree_table` (`tui::data_table`'s painter, reusing `tree::
  paint_tree_cell` for column 0 and `compose::tree_nav::TreeNavCore::
  horizontal_nav` for Left/Right); `Backend::draw_tree_table`/
  `tree_table_layout` default to painting a plain `DataTable` (no tree
  decoration) until GTK/macOS/Win gain their own rasteriser. On a narrow
  TUI rect, `tree_table_layout` drops the rightmost columns (never the
  tree column itself) before ever truncating column 0 below indent +
  chevron + one label character. `TreeTableEvent::ToggleExpanded` is
  emitted by `TreeTableLayout::chevron_toggle` (chevron click) and
  `TreeTableEvent::from_horizontal_nav` (Left/Right), both used by the
  gallery demo. Demonstrated by the gallery's new "Tree Table" demo (a
  small file tree with Name / Date Modified / Size / Kind columns).
- `TreeTable` now paints on GTK, macOS and Win-GUI (#2598): the three
  backends' `Backend::draw_tree_table`/`tree_table_layout` forward to a new
  shared `primitives::tree_table::native_surface_paint` module — the same
  `DataTable` header/body/scrollbar/footer skeleton with column 0 painted
  as a tree cell (indent, chevron, icon) via the existing `TreeView` tree-
  cell painter — instead of falling back to a plain `DataTable` render
  with no chevrons.
- `quadraui-binding-core` wires `TreeTable` through to Python/Node: a click
  on a branch row's chevron now resolves to a typed `UiEvent::TreeTable(id,
  TreeTableEvent::ToggleExpanded { .. })` instead of only a raw
  `MouseDown`, via a new `HitDetail::TreeTableChevron` hit kind.
- `compose::TreeTableController` (#2599): a hierarchical-model controller
  over `TreeTable` — nodes keyed by a stable `NodeId` (not the positional
  `TreePath` a sort reorders), an expanded set, and lazy child loading
  (`TreeTableNodeData::lazy_branch` + `ChildrenRequested` + `set_children`,
  with a dim `…` placeholder row shown meanwhile). A header click
  (`header_clicked`) sorts every loaded level's children by that column's
  cell text, recursively, keeping the hierarchy intact; selection survives
  expand/collapse/sort because it's tracked by id, re-resolved against
  `TreeNavCore`'s positional path on every navigation call. Navigation,
  selection, scroll-to-follow, scrollbar drag, wheel scroll and
  Left/Right expand-or-select all go through `compose::tree_nav::TreeNavCore`
  — the same core `TreeController` uses for `TreeView` — rather than being
  re-implemented; the keyboard nav entry points skip the lazy-load "…"
  placeholder row the same way a mouse click on it already does. The
  gallery's "Tree Table" demo now builds on this controller instead of its
  own hand-rolled hierarchy/flatten/navigation.
- `text_util::fit_chars_to_cells` — how many leading characters of a string
  fit a terminal-cell budget, whether an ellipsis must follow them, and the
  cell width the result occupies. The shared display-width text fitting every
  cell-grid painter needs; `tui::data_table`'s body-cell painter is the first
  caller (#2602).
- `primitives::row_stack::stack_rows_from` — `layout_row_stack`'s stacking
  walk driven by a row *count* from an already-resolved scroll position,
  without the `scroll_offset` clamp or the last-row height clip. `DataTable`'s
  GUI and TUI painters stack their body rows through it (#2602).
- `TreeView`, `DataTable` and `TreeTable` implement `quadraui::Primitive`
  (#2607), joining `ListView`'s pilot (#2646): each routes `Primitive::paint`
  through its existing `native_surface_paint::paint`/`paint_with_state`
  helper (pixel output unchanged) and `Primitive::paint_cells` straight to
  its existing TUI `draw_*` rasteriser, verified byte-for-byte against that
  rasteriser's own output by a `TuiBackend`-routed test for each of the
  three (mirroring the pilot's TUI parity tests). `TreeTable`'s impl
  composes `DataTable`'s own layout/paint plus the shared tree cell via
  the new `layout_metrics::pixel_tree_table_layout` — no parallel row,
  column or scrollbar logic of its own — and also gains its first
  `A11yPrimitive` impl, delegating to the wrapped `DataTable`'s. On a GUI
  backend, `DataTable`'s and `TreeTable`'s `Primitive::layout` resolves
  column/chevron widths from `LayoutCtx::char_width` (an estimate); the
  pixel paint that actually lands re-measures from the live surface, so
  the returned layout's hit geometry is approximate until `LayoutCtx`
  carries a live text measurer.
- `Backend::cell_grid` (#2613): reports whether a backend's native unit is
  a whole terminal cell (`true` on `TuiBackend`) or a sub-cell pixel/DIP
  (`false` on GTK/macOS/Win-GUI) — the surface fact a
  script-authored widget's render context uses alongside `measure_text`
  to lay out in cells or pixels.
- `quadraui-binding-core::scripted::ScriptedPrimitive` (#2614): a
  `quadraui::primitive::Primitive` backed by a script-side `ScriptWidget`
  (`measure`/`paint`/`on_event`/`a11y` callbacks), drawn through
  `DrawsPrimitives::draw_primitive` on every backend and reusing the
  `Canvas` `DrawOp`/`CanvasRegion` display list verbatim — no new op set.
  Caches the script's `measure`/`paint` answer keyed on `(props, rect,
  theme)` so an unchanged frame makes no further script calls.
  `quadraui::primitives::canvas::native_surface_paint::paint` is now `pub`
  and unconditional (previously `pub(crate)`, gated to the `gtk`/`macos`/
  `win` features) so this and any other out-of-crate `PaintSurface`
  implementor can replay a `Canvas`-shaped display list without a second
  op-to-verb translator.
- `ToolbarOverflow` (#2637): `Clip` (today's default, unchanged), `Wrap`,
  and `Menu`, set via `ToolbarLayoutOptions::with_overflow` and consumed by
  the new `Toolbar::layout_with_overflow` (kept separate from
  `layout_with_options`, which keeps ignoring it, so Clip's own geometry
  never moves). `Wrap` flows overflowing top-level items onto additional
  lines — never splitting a `Group` — and `ToolbarLayout::cross_extent`
  reports how much cross-axis room they used, so a host can grow its
  container before the next paint. `Menu` drops top-level `Action`/`Group`
  items lowest-priority-first (new `ToolbarOverflowPriorities` side table,
  same registration shape as `ToolbarIcons`) behind a trailing `»`
  affordance — `ToolbarItemKind::Overflow`, `ToolbarHit::Overflow` (now
  `#[non_exhaustive]`) — and `ToolbarLayout::overflowed_items` converts
  what was dropped into `ContextMenuItem`s ready for a `ContextMenu`,
  recursing an exclusive `Group`'s children into radio items. TUI ships
  the full rasteriser (`tui::draw_toolbar_with_overflow` /
  `tui_toolbar_layout_with_overflow`, extra terminal rows for `Wrap`, a
  `[ » ]` cell for `Menu`) via a new defaulted
  `Backend::draw_toolbar_with_overflow` / `Backend::toolbar_layout_with_overflow`
  pair; every other backend inherits the default, which forwards to
  today's Clip-only `draw_toolbar_with_options` unchanged. Demoed in
  `examples/tui_toolbar_overflow.rs`.
- GTK rasteriser for `ToolbarOverflow::Wrap` and `ToolbarOverflow::Menu`
  (#2638): `GtkBackend::draw_toolbar_with_overflow` /
  `toolbar_layout_with_overflow` now override the default Clip-only
  forward with new `gtk::draw_toolbar_with_overflow` /
  `gtk_toolbar_layout_with_overflow` functions. `Wrap` stacks overflowing
  top-level items onto additional rows `line_height` pixels apart — any
  row the host's `h` doesn't cover is still reported for
  `ToolbarLayout::cross_extent` probing but marked un-clickable, matching
  what the Cairo clip at `(x, y, w, h)` actually paints. `Menu` paints the
  trailing `»` affordance through the shared
  `native_surface_paint::paint`'s `ToolbarItemKind::Overflow` arm (now
  handled there instead of silently skipped), which GTK, macOS, and
  Win-GUI all share — a click on it hit-tests to `ToolbarHit::Overflow`,
  ready to open a `ContextMenu` from `ToolbarLayout::overflowed_items`.
- macOS `ToolbarOverflow::Wrap`/`ToolbarOverflow::Menu` rasteriser (#2639):
  `MacBackend::draw_toolbar_with_overflow` / `toolbar_layout_with_overflow`
  now override the shared defaults, backed by new
  `macos::toolbar::mac_toolbar_layout_with_overflow` /
  `draw_toolbar_with_overflow` free functions — `Wrap` stacks overflowing
  rows below the bar, clipped to the slot the caller allocated, instead
  of clipping to a single row, and `Menu` paints the trailing `[ » ]`
  affordance (a click hit-tests to `ToolbarHit::Overflow`;
  `examples/common/toolbar_overflow_demo.rs` now opens the dropped items
  as a native `NSMenu` via `Backend::show_context_menu` wherever a
  backend implements it). The shared `native_surface_paint::paint` the
  GTK/macOS rasterisers both use now resolves `ToolbarItemKind::Overflow`'s
  synthetic `»` button and fills the full area every visible item's
  bounds span rather than just the caller's original single-row rect, so
  a `Wrap` layout's extra rows get the bar's background too. Demoed in
  `examples/macos_toolbar_overflow.rs`.
- Win-GUI rasteriser for `ToolbarOverflow::Wrap` and `ToolbarOverflow::Menu`
  (#2640): `WinBackend::draw_toolbar_with_overflow` /
  `toolbar_layout_with_overflow` now override the default Clip-only
  forward with new `win::toolbar::draw_toolbar_with_overflow` /
  `win_toolbar_layout_with_overflow` functions. `Wrap` stacks overflowing
  top-level items onto additional rows `line_height` DIPs apart — any row
  the host's `rect.height` doesn't cover is still reported for
  `ToolbarLayout::cross_extent` probing but marked un-clickable, matching
  what the Direct2D clip at `rect` actually paints. `Menu` paints the
  trailing `»` affordance through the shared
  `native_surface_paint::paint`'s `ToolbarItemKind::Overflow` arm, which
  GTK, macOS, and Win-GUI all share — a click on it hit-tests to
  `ToolbarHit::Overflow`, ready to open a `ContextMenu` from
  `ToolbarLayout::overflowed_items`.
- `quadraui::Primitive` (#2646): a `layout()` + `paint()` trait a widget
  outside this crate implements to compose with every `PaintSurface`
  backend (GTK, macOS, Win) through the new `DrawsPrimitives::draw_primitive`
  entry point (`DrawsPrimitives`), without a bespoke `draw_*`/`*_layout`
  pair added to the sealed `Backend` trait. Piloted on `ListView`, which
  now also implements `Primitive`, routing paint through the existing
  `native_surface_paint::paint` helper so pixel output is unchanged.
- `crate::primitive::Primitive::paint_cells` (`feature = "tui"`) and
  `crate::backend::Backend::cell_buffer` (#2647): a `Primitive` now has a
  TUI paint story reachable through `&mut dyn Backend` — the shape every
  `compose::*` controller's `render` is handed, same as the
  pixel-backend path through `Backend::paint_surface`.
  `DrawsPrimitives::draw_primitive`'s default body resolves
  `Primitive::layout`, then calls the new cell-buffer-flavored
  `paint_cells` method whenever `Backend::cell_buffer` answers `Some`
  (`TuiBackend`'s case) instead of the pixel-shaped `PaintSurface`-based
  `paint`, which TUI can never meaningfully supply. `ListView`'s pilot
  `impl Primitive` now covers TUI too, delegating `paint_cells` straight
  to `crate::tui::draw_list` so painting it through `Primitive` on TUI is
  byte-for-byte identical to `TuiBackend::draw_list`. Both new methods
  default to a no-op/`None`, so every existing `Backend`/`Primitive`
  implementor with no TUI story compiles unchanged.
- `Canvas` gains named, hit-testable `regions` (`CanvasRegion { id, rect, cursor }`)
  and a `focusable` flag (#2664), both additive via `#[serde(default)]` on the
  wire (a JSON/binding `CanvasDescriptor` written before this change still
  decodes). A Rust `Canvas { .. }` or `CanvasHit` literal is not additive: the
  two new struct fields must now be listed at every construction site, and
  `CanvasHit` gaining `#[non_exhaustive]` breaks an exhaustive downstream
  `match` — no in-tree or published consumer hits this today (zero `Canvas`/
  `CanvasHit` references in vimcode or coord-tui).
  `CanvasLayout::region_hit_test` resolves a click/hover to
  `CanvasHit::Region { id }` (now `#[non_exhaustive]`) on every backend, and
  TUI additionally ships `tui_canvas_region_hit_test` in `quadraui::tui`, a
  cell-quantised variant using the same floor/ceil-outward rounding
  `CellClip::push` already uses for `PushClip`.
- `CanvasEvent` (`RegionClicked`/`RegionDoubleClicked`/`RegionHovered`) and
  `UiEvent::Canvas(WidgetId, CanvasEvent)` (#2665) surface a `Canvas`'s
  declared `regions` (#2664) as typed click/hover events. `quadraui-binding-core`
  resolves a region hit through a new `HitDetail::CanvasRegion`, makes
  `Canvas::focusable` drive its `ExtraPaint::tab_stop`, and wires
  `CanvasEvent`/the `CanvasRegion` `HitDetail` kind into the Python/Node
  wire schema (`wire.pyi`/`wire.d.ts` regenerated via
  `scripts/gen_wire_types.py`).
- `quadraui::layout::GridTrack` and `resolve_grid_tracks` (#2686): a
  backend-neutral `Fixed`/`Percent`/`Weight`/`Content` track-sizing
  vocabulary resolves a list of column tracks and a list of row tracks
  against a container `Rect` into a 2D grid of cell `Rect`s, through the
  same Fixed+Content → Percent → Weight pass order
  `resolve_main_axis_sizes` uses for a `LayoutContainer`'s children.
  `resolve_grid_areas` resolves a CSS-style `grid-template-areas`
  template into a map from area name to the `GridAreaSpan` of cells it
  spans, and `grid_area_rect` unions a span's cells back into one `Rect`.
  Pure math — no primitive, backend, or wire change yet; a future issue
  builds a `Grid` primitive on top of it.
- A `"grid"` layout-tree node kind for the bindings (#2688):
  `quadraui-binding-core`'s `LayoutNode::Grid`/`LayoutGrid` decode two
  independent `columns`/`rows` track lists (`quadraui::layout::GridTrack`:
  `Fixed`/`Percent`/`Weight`/`Content`) plus a row-major `cells` list, and
  paint through `quadraui::layout::resolve_grid_tracks`, so a Python/
  TypeScript render callback can return a two-dimensional dashboard as one
  node instead of a hand-nested row of columns. `quadraui-py`'s
  `wire.pyi` and `quadraui-node`'s `wire.d.ts` carry the generated
  `GridTrack`/`LayoutGridPayload`/`LayoutGridNode` types. Ships with the
  `tui_grid`/`gtk_grid` example pair and its `TuiDriver` acceptance test.
- A live runner can opt a backend into keeping the `OwnedFrame` (plus focus)
  from its most recent `ScreenLayout::draw`/`OwnedFrame::draw` call, via the
  new `FrameCapture` slot a backend hands out from `Backend::frame_capture`
  (`set_frame_capture(backend, true)` for the one-line form) (#2712).
  `Backend::last_frame` exposes the captured frame, off by default and costing
  nothing when left off; `backend_a11y_tree` turns it into an `A11yTree` from
  the real screen a TUI app just painted, not only from a test `A11yScenario`.
  TUI implements capture today — only the canonical `ScreenLayout` paint path
  (D-006) populates it.
- `A11yTree` and `A11yAction` now implement `serde::Serialize` (#2713),
  giving the accessibility tree a stable JSON form: a top-level `focus`
  field plus a `root` field holding the whole tree nested by `children`,
  where each node carries its stable id, `widget_id` (when the owner
  side-table has one), `role`, `label`, `description`, `value`, state
  flags (`focused`, `selected`, `expanded`, `checked`, `disabled`),
  `bounds`, and the actions `route_action` would accept for it. Node ids
  equal `A11yNodeId::for_widget`/`child`, so a caller can hand one
  straight back to `route_action` as an `act` target. `A11yInfo` gains a
  new optional `total_rows` field, surfaced on a windowed container's
  JSON node once a primitive's row-loading window populates it. See
  `quadraui/src/a11y/tree.rs`'s "Stable JSON form" module-doc section for
  the full shape and an example.
- Added `quadraui::control`, a backend-neutral control channel behind the
  new `control` cargo feature (#2714): a cloneable, `Send` `ControlHandle`
  lets a thread that does not own the event loop snapshot an app's
  accessibility tree, route an assistive-technology-style action against
  it, or synthesize key input, all serviced through the same
  `AppLogic::handle` dispatch path real input uses. Wired into the TUI
  runner (`tui::run::TuiRunner::attach_control`, and
  `tui::shell_runner::runner_with_shell` for `ShellApp`); GTK, macOS and
  Windows wiring lands in their own issues.
- Added `A11yNodeId::from_raw` (#2715): rebuilds a node id from its raw
  `as_u64` form, the only shape an out-of-process caller ever sees (a
  `control::ControlRequest::Snapshot` reply's JSON `id` field). Needed by
  the new `quadraui-mcp` crate's `act` tool, which only ever receives that
  raw number back from an MCP client.
- Added `quadraui-mcp`, a new workspace crate: an MCP (Model Context
  Protocol) server exposing a running `quadraui::control::ControlHandle`
  as JSON-RPC tools (`snapshot`, `act`, `key`, `type`) over stdio or a
  Unix-domain socket, so an AI agent can drive any `quadraui` app while a
  person watches the live TUI or window.
- Added "Level 2" app-level named commands to `quadraui::control` (#2716):
  `control::CommandRegistry` lets an app register named commands (e.g.
  `select(index)`, `count()`) that act on its own model rather than its
  widgets, and `AppLogic::command_specs`/`AppLogic::run_command` are the
  new default-bodied trait hooks an app overrides to plug one in.
  `control::ControlRequest::Command`/`ControlRequest::ListCommands` route
  through them for a *running* app over the control channel, and the new
  `control::cli::run`/`run_result` run one command from argv against a
  fresh app instance and print its JSON result, with no control channel,
  event loop, or backend at all. `quadraui-mcp`'s `tools/list` lists every
  registered command alongside its four built-in Level 1 tools, and
  `tools/call` routes any other name straight to it.
- The GTK backend now services the `quadraui::control` channel (#2717):
  `gtk::run::GtkRunner::attach_control`/`gtk::shell_runner::runner_with_shell`
  mirror the TUI runner's control wiring, draining pending
  `ControlRequest`s once per GLib main-context iteration and routing
  `Act`/`Key`/`Type` through the same `dispatch_event` pipeline real GTK
  input goes through. `GtkBackend` also gains a `last_frame()`/
  `frame_capture()` slot, so a control channel's `snapshot`/`act` can
  build an accessibility tree from a live GTK window the same way it
  already does on TUI.
- The macOS backend now services the `quadraui::control` channel (#2718):
  `macos::run::MacRunner::attach_control`/`macos::shell_runner::runner_with_shell`
  mirror the TUI/GTK runners' control wiring, draining pending
  `ControlRequest`s once per `step`/`pump` iteration and routing
  `Act`/`Key`/`Type` through the same `dispatch_event` pipeline real macOS
  input goes through. `MacBackend` also gains a `last_frame()`/
  `frame_capture()` slot, so a control channel's `snapshot`/`act` can
  build an accessibility tree from a live macOS window the same way it
  already does on TUI/GTK.
- The Win-GUI backend now services the `quadraui::control` channel (#2719):
  `win::run::WinRunner::attach_control`/`win::shell_runner::runner_with_shell`
  mirror the TUI/GTK/macOS runners' control wiring, draining pending
  `ControlRequest`s once per `step`/`pump` iteration and routing
  `Act`/`Key`/`Type` through the same `dispatch_event` pipeline real Win32
  input goes through. `WinBackend` also gains a `last_frame()`/
  `frame_capture()` slot, so a control channel's `snapshot`/`act` can
  build an accessibility tree from a live Win-GUI window the same way it
  already does on TUI/GTK/macOS.
- Added an optional `screenshot` MCP tool for an agent that needs to *see*
  the render, not just its accessibility tree (#2721): `Backend::screenshot`
  is a new default-`None` trait method, `quadraui::control`'s
  `ControlRequest::Screenshot`/`ControlHandle::screenshot` route it through
  the control channel, and `quadraui-mcp` lists it as a fifth built-in
  tool alongside `snapshot`/`act`/`key`/`type`. `TuiBackend` is the first
  backend to implement it — same opt-in `crate::frame::set_frame_capture`
  gate as `last_frame` — answering `Screenshot::Text`: one string per
  rendered row plus each row's per-cell style, run-length encoded into
  `ScreenshotRun`s. A backend with no screen to capture (every backend
  without a cell grid or pixel-capture path today) answers a documented
  error, never a panic.
- `CellGrid` primitive (#2723): descriptor, layout and hit-testing for a
  spreadsheet-style grid of cells, with no paint path yet. Column headers
  default to spreadsheet letters (`A`…`Z`, `AA`…) via the new
  `column_letters`, row headers to 1-based row numbers, both overridable
  per-index and hideable independently. Leading rows/columns can be frozen
  — `CellGrid::layout` resolves them first, in a fixed position, followed
  by the scrolled body — and `CellGridLayout::hit_test` maps a click to
  `CellGridHit::Corner`/`ColumnHeader`/`RowHeader`/`Cell`/`VScrollbar`/
  `HScrollbar`. `CellStyle::align`'s `CellAlign::General` right-aligns
  text that looks like an already-formatted number (`"$1,200.50"`,
  `"(42)"`, `"42%"`) and left-aligns everything else, reusing
  `DataTable`'s `ColumnAlign` rather than forking a parallel enum.
- `CellGrid` TUI painter (#2724): paints the column-letter header strip, the
  row-number gutter, cell text clipped to column width with an ellipsis,
  frozen-pane dividers, the cursor cell highlighted, the selection range
  tinted, and `CellStyle` mapped onto terminal bold/italic/underline and
  colour. Reached through `crate::primitive::Primitive` (no bespoke
  `Backend::draw_cell_grid` method) and a new `Surface::CellGrid` /
  `FrameZone::CellGrid` pair, so a `CellGrid` composes into a
  `ScreenLayout`-assembled screen the same way every other primitive
  does. `crate::tui::{draw_cell_grid, tui_cell_grid_layout}` are
  `#[doc(hidden)]` painter internals (unstable, not covered by semver) like
  every other TUI painter with no consumer reaching it by that flat path.
  GTK/macOS/Win get their own `CellGrid` rasteriser in a follow-up issue;
  `CellGrid::paint` is a no-op on those backends until then.
- `CellGrid` now paints on every pixel backend (GTK/macOS/Win) through
  `Primitive::paint` (#2725): column/row headers, gridlines, frozen-pane
  dividers, the rectangular selection fill (painted before cell
  backgrounds/text, so it composites underneath them), the cursor ring
  and styled cell text (per-cell bold/italic/underline/foreground/
  background via `CellStyle`), reusing `DataTable`'s ellipsis/alignment
  text-fitting helper rather than forking it. `CellGrid` also gets a real
  `A11yPrimitive` impl: a `Table` role with a column-header `Row`, one
  `Row` per visible sheet row (an optional row-header `Cell` plus one
  `Cell` per visible column, each carrying its text and `selected` state
  for the resolved selection rectangle), and `a11y_focus_key` naming the
  cursor cell. A new `UiEvent::CellGrid(WidgetId, CellGridEvent)` variant
  lets `route_action` translate an assistive-technology `Click` against a
  `cell.{row}.{col}` node into a `CursorMoved` event, the same way a
  mouse click does through `CellGridPrimitiveLayout::hit_test`.
- `CellGrid::cells_window` and `CellGrid::cells_requested` — two-axis
  virtualisation for the spreadsheet-style `CellGrid` primitive: the former
  reports the absolute sheet block the scrolled (non-frozen) portion of
  `CellGrid::cells` currently covers, based on the new
  `CellGrid::loaded_row_start`/`CellGrid::loaded_col_start` fields (set by
  whichever caller filled `cells`, independent of `row_scroll`/
  `col_scroll` so a scroll or a jump past the loaded block is always
  detectable); the latter compares that window against a resolved
  `CellGridLayout` and returns a new `CellGridEvent::CellsRequested {
  row_start, col_start, rows, cols }` when the loaded block no longer
  covers the viewport, so a host can supply only the visible slab of a
  sheet with millions of rows and tens of thousands of columns (#2726).
- Added `compose::CellGridController` (#2727): spreadsheet-style cursor
  movement and rectangular range selection for a `CellGrid` — arrows,
  Tab/Shift+Tab, Enter/Shift+Enter, Page Up/Down, Home/End, Ctrl+Home/End,
  Ctrl+Arrow, Shift-extend, click and click-drag range selection,
  row/column header and corner/Ctrl+A "select all" clicks, and
  keep-visible scrolling that respects frozen panes. Emits
  `CellGridControllerEvent::CursorMoved`/`SelectionChanged`; does no
  editing.
- Added `CellGridController::layout`, which resolves the on-screen
  rows/columns a host windows its `CellGrid::cells` from (#2727).
- Added the `tui_cell_grid` example (`examples/common/cell_grid_demo.rs`):
  a quarterly-sales sheet driven entirely by `CellGridController`, with
  the cursor and selection extent reported in A1 notation (#2727).
- Added in-cell editing to `CellGrid`/`CellGridController` (#2728):
  typing a character or pressing F2 opens an inline single-line editor
  over the cursor cell, built on `TextField`'s own edit ops rather than a
  second line editor; Esc cancels; Enter/Tab/the arrow keys commit and
  move, as in Excel. The commit event is
  `CellGridControllerEvent::CellEditCommitted { row, col, text }` — the
  host hands `text` to its engine (e.g. `cell.set`) and supplies the new
  formatted value next frame. F2 has no cell content of its own to seed
  the editor with, so it emits `CellGridControllerEvent::CellEditRequested`
  instead, and the host calls the new `CellGridController::start_editing`
  with that cell's raw text. `CellGridController::sync_formula_bar` /
  `CellGridController::handle_formula_bar_key` keep an external `TextField`
  (a formula bar) mirroring the same in-progress edit and let it commit
  the same way. `CellGrid` gains a new `editing: Option<CellEditState>`
  field a TUI/pixel backend paints as the overlay.
- `CellGridController` clipboard support (#2729): `copy_selection` writes
  the current selection's displayed text to the platform clipboard as TSV
  (tab-separated within a row, newline-separated across rows), via the new
  `CellGrid::range_as_tsv`; `cut_selection` does the same and additionally
  reports `CellGridControllerEvent::CutRequested` for the host to clear the
  range through its engine; `paste` reads the clipboard and reports
  `CellGridControllerEvent::PasteRequested` with the current selection's
  top-left anchor plus the clipboard text, for the host to parse and apply.
  The controller still owns no cell content itself — all three take the
  host's real `CellGrid`/`Clipboard` directly rather than going through
  `CellGridController::handle`. `range_as_tsv`'s cost is bounded by the
  loaded window (`CellGrid::cells_window`), not by the selection's
  absolute size, so Ctrl+A then Ctrl+C on a virtualised sheet never
  materialises the whole sheet: rows/columns outside the loaded block are
  dropped from the result rather than padded with an empty placeholder.
- Windowed `list`/`tree`/`data_table`/`text_display` leaves now honour their
  `items_window` in layout, paint and scrolling (#2744). A leaf whose render
  callback sends `{"items_window": {"start": ..., "total": ...}}` alongside a
  slice of its rows now paints a scrollbar extent for the whole collection,
  scrolls by absolute row index across the full
  extent (wheel, scrollbar drag, `Home`/`End`/arrow/page keys), and paints empty
  placeholders at positions the app has not supplied yet. Only the band of rows
  the viewport actually shows is materialised per frame, so a 100,000-row window
  costs the same per frame as a 50-row one and an adversarial `"total"` can never
  drive an unbounded allocation.
- `RowsRequested` is now emitted end to end (#2744): once a scroll input moves a
  windowed leaf's viewport outside the loaded slice, the widget computes the
  bounded `{id, start, count}` request (#2977 moved this into the core widgets)
  and `quadraui-py` and `quadraui-node` deliver it to the registered handler as
  `{"RowsRequested": {id, start, count}}`; an app
  answers by re-rendering that leaf with an `items_window` starting at `start`,
  and a slice already loaded is never re-requested.
- New `CellSurface` trait (#2815): the cell-grid counterpart of `PaintSurface`
  — `size`, `put_char`, `put_wide`, `put_str_clipped`, `fill`, `draw_border`,
  `get`, `set_cursor`, `emit_graphics`, `color_depth`. `TuiBackend`'s TUI
  rasteriser is the first implementor, reached off the new
  `Backend::cell_surface`, which replaces `Backend::cell_buffer` (same method
  count on `Backend`; `DrawsPrimitives::draw_primitive` now reaches the
  `ratatui::buffer::Buffer` it needs for `Primitive::paint_cells` through
  `CellSurface::ratatui_buffer`, a `#[doc(hidden)]` migration hatch deleted
  once every TUI rasteriser has moved onto `CellSurface` itself). Additive
  only: no existing `tui/<widget>.rs` rasteriser paints through it yet.
- New `quadraui::interactive` module (#2817): the behaviour half of the
  widget contract — `Interactive`, `RoutedEvent`, `PointerKind`, `KeyEvent`,
  `EventHost`/`EventCx`, `FocusSpec`/`FocusStop`, `interactive::SubTarget`,
  `WidgetAction`/`Never`, and the `non_interactive!` macro. `Interactive` is
  declared `pub trait Interactive: Primitive` — `Self::Layout` is shared
  between the two, so a widget never needs a second, behaviour-only layout
  pass. `interactive::SubTarget` is an opaque per-widget sub-part address
  (a cell, a row, a column), unrelated to the existing
  `primitive::SubTarget` paint-target tag of the same short name. Applied via
  `non_interactive!` to the 6 current `Primitive` impls with no behaviour
  yet (`ListView`, `TreeView`, `DataTable`, `TreeTable`, `CellGrid`,
  `IconGrid`); their real `Interactive` impls land in the widget-contract
  epic's pilot and port issues. The runtime that calls `Interactive::handle`
  is a later issue — nothing in this crate drives the trait yet.
- Added `quadraui::behaviour`: the single shared implementation of
  scroll-into-view (`behaviour::scroll::ensure_visible`/`ensure_visible_px`),
  list/tree navigation (`behaviour::nav::FlatNav`, `behaviour::nav::NavKey`,
  and `behaviour::nav::TreeNavCore`/`NavRow`, moved from the now-removed
  `compose::tree_nav`), and typeahead (`behaviour::typeahead::Typeahead`)
  (#2821). `FormController::scroll_to_field`, `PathPickerCore::sync_scroll`,
  `DualModePaletteController::sync_scroll`, `Palette::resolved_scroll_offset`,
  `IconGrid::layout`, `CellGridController::ensure_cursor_visible`,
  `TextInput::layout`'s vertical and horizontal scroll clamp, and
  `ComboBox::move_highlight` now call into `ensure_visible`/`FlatNav` instead
  of each re-deriving the same clamp/wrap arithmetic. `PathPickerCore`'s
  `move_up`/`move_down`, `MenuSystem`'s `next_enabled_menu`/`move_selection`,
  `ContextMenuController::move_selection`, `ActivityBarKeyboard`'s
  `select_next`/`select_prev`, and `Workspace::cycle` also now go through
  `FlatNav` rather than their own clamped/wrapping index-move copy, and
  `ComboBox` gains `typeahead_highlight` for a buffered, debounced
  type-to-jump alternative to its live text filter.
- `ProgressBar`, `Spinner` and `Scrollbar` implement the widget contract
  (#2825): `Primitive` (`measure`, `layout`, the shared pixel paint and a
  new cell painter written against `CellSurface`, both living in the
  widget's own module) plus `Interactive` — `non_interactive!` for the
  two indicators, and a real impl for `Scrollbar`. Each can now be pushed
  as a `Surface::Widget`, registered in a `FrameTree`, and decoded from
  the wire by `decode_widget` under its existing `"progress"` /
  `"spinner"` / `"scrollbar"` kind name. `quadraui::tui::{draw_progress,
  draw_spinner, draw_scrollbar}` are now thin delegates onto the
  widget-owned cell painters.
- `Scrollbar` answers its own gestures: a thumb drag (through
  `EventCx::capture_pointer`, so it keeps tracking after the pointer
  leaves the one-column gutter), a bare-track click that pages by one
  viewport, and a wheel notch worth
  `SCROLLBAR_WHEEL_VIEWPORTS_PER_NOTCH` of a viewport. All three resolve
  to the new `UiEvent::ScrollbarMoved { widget, fraction }` — a fraction
  of the thumb's travel, not an item index, because the descriptor is
  geometry-only and the host owns the content extent. New public
  `ScrollbarLayout`, `ScrollbarState` and `ScrollbarEvent` types carry
  the resolved geometry, the hover/drag state a renderer derives, and the
  action.
- `RunError` (#2834): the unified `std::error::Error` +
  `std::process::Termination` return type every backend's `run`/
  `run_with` will converge on, replacing today's split between
  `tui::run`'s `std::io::Result<()>` and `gtk::run`/`macos::run`/
  `win::run`'s bare `std::process::ExitCode`. This change only adds the
  type (`quadraui::RunError`); no backend's `run`/`run_with` signature
  changes yet. A later per-backend issue switching one of those
  functions to return `Result<(), RunError>` **will be a breaking
  change** for that backend's callers.
- `primitive.rs` gains `Units`, `LayoutMeasure`, `PrimitiveLayout<L>`, `SubTarget`,
  `PaintTarget`, `PaintServices`, `PaintEnv` and the `PaintState` trait, plus
  `LayoutCtx::resolve_row_height`/`LayoutCtx::measure` (#2851) — pure
  additions laying the groundwork for a future widget contract; no existing
  `Primitive` implementor changes shape. `DrawsPrimitives::draw_primitive`
  is tightened to match: it floors the `LayoutCtx` it builds at the active
  `Style::row_height` via `LayoutCtx::resolve_row_height` (matching every
  bespoke `draw_list`/`draw_tree`/`draw_data_table` path's own row-pitch
  resolution), clips a `PaintSurface`-backed paint to the primitive's `rect`,
  and panics with a diagnostic instead of silently skipping a TUI
  `Primitive::paint_cells` call made outside a frame scope.
- `RowPaintState` (shared by `ListPaintState`/`TreePaintState`/`DataTablePaintState`)
  now implements `crate::primitive::PaintState`, and `LayoutCtx` gains a
  `units()` helper naming its existing `line_height <= 1.0` TUI-vs-pixel
  discriminator as `Units::Cells`/`Units::Pixels` (#2853). `TreeView`'s
  `Primitive::layout`/`Primitive::paint` impls are re-ported onto both: the
  TUI branch checks `ctx.units()` instead of the bare float comparison, and
  the hover/pressed values `Primitive::paint` hands to its pixel painter
  are read through `PaintState`'s accessor methods off a `TreePaintState`
  instead of inline `None` literals. Pure refactor — `TreePaintState::default()`
  still reports no hover/press, so painted output is unchanged.
- `Tooltip` and `Float` implement the widget contract (#2866):
  `Primitive` (layout, pixel paint and cell paint in the widget's own
  module, plus `Tooltip`'s natural-size `measure`) and `Interactive` via
  `non_interactive!`, so either can be pushed as a `Surface::Widget` and
  registered in a `FrameTree`. `Float` also implements `A11yPrimitive` (a
  "Floating panel" group). `quadraui::tui::draw_tooltip*`/`draw_float`
  are now thin delegates onto the widget-owned cell painters, which paint
  through `CellSurface`: tooltip text now advances by display width, so a
  double-width glyph takes two columns instead of overlapping its
  neighbour.
- `Completions` and `RichTextPopup` implement the widget contract
  (#2867): `Primitive` (natural-size `measure`, layout, pixel paint and
  cell paint all in the widget's own module) plus `Interactive`, so
  either can be pushed as a `Surface::Widget` and registered in a
  `FrameTree`. `Completions` navigates with the arrow/Page/Home/End keys
  through `behaviour::nav::FlatNav`, scrolls the highlighted candidate
  into view with `behaviour::scroll::ensure_visible`, selects on click
  and accepts on double-click, Enter or Tab, and reports the new
  `CompletionsEvent`. `RichTextPopup` scrolls its body on the wheel and
  the Page keys, opens a clicked `RichTextLink`, and reports the new
  `RichTextPopupEvent`. `quadraui::tui::draw_completions`/
  `draw_rich_text_popup` are now thin delegates onto the widget-owned
  cell painters, which paint through `CellSurface`: a completion row's
  text advances by display width, so a double-width glyph takes two
  columns instead of overlapping its neighbour.
- Every pixel backend now paints `Completions` through the shared
  `primitives::completions` painter (#2867), so GTK and macOS gain the
  kind icon, every label span and the right-aligned `detail` they
  previously dropped, and all three backends stay in step with the TUI
  rendering.
- `Dialog` and `ToastOverlay` implement the widget contract (#2868):
  `Primitive` (layout, pixel paint and cell paint in the widget's own
  module) plus `Interactive`, so either can be pushed as a
  `Surface::Widget` and registered in a `FrameTree`. `Dialog` declares one
  focus stop per button, cycles them with Tab/Shift-Tab, activates the
  focused button on Enter and cancels on Escape (`DialogAction`);
  `ToastOverlay` owns the whole stack's behaviour — click to dismiss,
  action-button click, and the keyboard model
  `compose::ToastStackController` now delegates to
  (`ToastOverlayAction`). `quadraui::tui::{draw_dialog, draw_toast_stack}`
  and their layout twins are thin delegates onto the widget-owned cell
  painters, which paint through `CellSurface`: dialog body/label text and
  toast titles now advance by display width, so a double-width glyph takes
  two columns instead of overlapping its neighbour. `Dialog`'s cell-units
  `Primitive::layout` resolves through one shared cell layout whatever
  backend features are compiled in, so a `DialogInput::Toolbar` body slot
  keeps its hit regions on a build with no terminal backend.
- `NumberInput`, `ComboBox` and `DatePicker` implement the widget
  contract (#2869): `Primitive` (natural-size `measure`, layout, pixel
  paint and cell paint all in the widget's own module) plus
  `Interactive`, so each can be pushed as a `Surface::Widget` and
  registered in a `FrameTree` instead of only being drawn by `Form`.
  `NumberInput` steps on a stepper click, a wheel notch and `Up`/`Down`,
  edits a typed draft and commits it clamped on `Enter`. `ComboBox`
  opens its list on `Alt+Down`, a closed-box `Down`/`Enter` or a field
  click, navigates it through `behaviour::nav::FlatNav`, jumps the
  highlight to the best prefix match through
  `behaviour::typeahead::Typeahead` as you type, and commits on `Enter`
  or a row click. `DatePicker` moves its cursor by day and week with the
  arrow keys, by month with `PageUp`/`PageDown` or the header's `<`/`>`
  controls, and confirms on `Enter` or a day click. Every outcome rides
  `UiEvent::Form` under the widget's own id, on the `FormEvent` channels
  that already name it.
- `FormEvent::DateFocusMoved` (#2869) reports a `DatePicker`'s cursor
  moving to a different day without confirming it — the scrubbing
  `DatePickerEvent::FocusMoved` carries, which had no `UiEvent` channel
  before. `FormEvent::DateChanged` stays the confirm-only channel.
- `quadraui::tui::draw_number_input`/`draw_combo_box`/`draw_date_picker`
  are now thin delegates onto the widget-owned cell painters (#2869),
  which paint through `CellSurface` instead of writing cells directly.
- `TextInput`, `TextField`, `CommandLine` and `TextDisplay` implement the
  widget contract (#2870): `Primitive` (layout, pixel paint and cell paint
  in the widget's own module) plus `Interactive`, so each can be pushed as
  a `Surface::Widget` and registered in a `FrameTree`. The three editable
  widgets share one editing core, `quadraui::behaviour::text_edit`, which
  `TextEditor` also routes through: `EditView` is the single `EditOp`
  mutator over `(lines, caret, anchor)`, `apply_flat_edit_op` its
  byte-offset bridge for a flat `String` value, and `flat_selection_range`
  the selected span a Ctrl-C needs. Keystrokes reach it through
  `EditOp::from_key`, which now also maps Ctrl-Left/Right and
  Ctrl-Backspace/Delete to the new `EditOp::MoveWordLeft`/`MoveWordRight`/
  `DeleteWordBackward`/`DeleteWordForward` word-motion variants; a mid-char
  byte cursor snaps to a char boundary instead of slicing. Edits ride
  `UiEvent::Form`'s `TextInputChanged`/`TextInputCommitted`,
  `TextDisplay`'s scrolling (arrows, PageUp/PageDown, Home/End, wheel,
  scrollbar track click and thumb drag) rides `UiEvent::TextDisplay`, and a
  copy or cut emits `UiEvent::TextCopied`.
  `quadraui::tui::{draw_text_input, draw_text_field, draw_text_display}`
  and their layout twins are thin delegates onto the widget-owned cell
  painters, which paint through `CellSurface`. The command line gets the
  same delegate pair, `draw_command_line{,_selection}`, but as a
  crate-internal rendering path rather than a reachable public one: a
  command line's selection highlight is now a parameter of that one
  painter rather than a second draw path.
- `StatusBar` and `ActivityBar` implement the widget contract (#2871):
  `Primitive` (measure, layout, pixel paint and cell paint in the widget's
  own module) plus `Interactive`, so either can be pushed as a
  `Surface::Widget` and registered in a `FrameTree`. `StatusBar` is
  pointer-only — hover tracks the clickable segment under the pointer, a
  left press arms it and captures the pointer, and a release over the same
  segment emits `StatusBarSegmentAction::SegmentClicked`, riding
  `UiEvent::StatusBar(id, SegmentClicked)`. `ActivityBar` is one keyboard
  focus stop whose cursor Up/Down walk through `behaviour::nav::FlatNav`
  (saturating, not wrapping), with click and Enter emitting
  `ActivityBarAction::ItemActivated` as
  `UiEvent::ActivityBar(id, ItemClicked)`; a right click and the vim-style
  keys a host maps itself are deliberately left unclaimed.
  `quadraui::tui::draw_status_bar` is now a thin delegate onto the
  widget-owned cell painter, which paints through `CellSurface`: segment
  text advances by display width, so a double-width glyph takes two
  columns instead of being written narrow in the bar's last column.
- New on the status-bar primitive: `StatusBarPrimitiveLayout`,
  `StatusBarState` (with the shared `hover`/`press`/`release` state
  machine `compose::StatusBarInteraction` now adapts `UiEvent`s onto),
  `StatusBarRelease`, `StatusBar::segment_at`, `cell_layout`,
  `MIN_GAP_CELLS` and `PIXEL_MIN_GAP` (the one pixel gap constant, no
  longer a private copy inside the shared painter).
- New on the activity-bar primitive: `ActivityBarPrimitiveLayout`,
  `ActivityBarState` (which owns the cursor model
  `compose::AppShell`'s activity-bar keyboard handle now delegates to, and
  implements `PaintState::hovered_idx`), `ActivityBarAction`,
  `ActivityBar::{item_count, item_at, logical_index_of, pixel_layout}`,
  and the `PIXEL_ROW_HEIGHT` / `PIXEL_ROW_HEIGHT_CELLS` /
  `CELL_BAR_WIDTH` constants — `gtk::ACTIVITY_ROW_PX`,
  `macos::ACTIVITY_ROW_PX` and `win::ACTIVITY_ROW_DIP` are now spellings
  of that one shared row height rather than independent copies.
- `Toolbar` is on the widget contract (#2872): it implements `Primitive`
  (one `layout` resolving the same `ToolbarLayout` in cells or pixels, a
  `paint` through the shared pixel painter, a `paint_cells` through the
  cell rasteriser that moved out of `src/tui/toolbar.rs` into
  `primitives/toolbar/{cell_layout,cell_paint}.rs`) and `Interactive`
  (hover/press tracking in a new `ToolbarState`, which is also a
  `PaintState`; click-to-activate through the descriptor's own
  `Toolbar::click`; Left/Right/Up/Down/Home/End over the enabled items
  via `behaviour::nav::FlatNav`, skipping separators, inline labels,
  spacers and disabled actions). A bar can now be pushed as
  `Surface::Widget` and registered in a `FrameTree` instead of reaching a
  backend through `Backend::draw_toolbar_interactive`. The new
  `ToolbarSubPart` names a button slot, a `Group` child, a menu button's
  dropdown arrow and the overflow chevron for `painted_sub_center` and
  driver targeting, and `ToolbarEvent` gains `MenuRequested` and
  `OverflowRequested` for the two activations it had no vocabulary for.
- `Toolbar` carries its own layout and paint knobs as `#[serde(default)]`
  descriptor fields (#2872): `orientation`, `overflow`,
  `pin_trailing_overflow_to_origin`, `overflow_priorities` and `valign`,
  with a `with_*` builder each plus `Toolbar::with_layout_options` /
  `Toolbar::layout_options` for the `ToolbarLayoutOptions` round trip.
  `Primitive::layout` reads them, so one `layout` call covers what the
  `_with_options` / `_with_overflow` entry-point family covered between
  them: a bar pushed as `Surface::Widget` wraps, goes vertical, bottom-
  aligns its text or grows the trailing `»` affordance purely from its
  descriptor. All five keys are on the bindings wire, and
  `ToolbarOverflowPriorities` serialises as the flat
  `[{"id": …, "priority": …}]` list the wire schema already described.
- `MenuBar` and `ContextMenu` now implement the widget contract
  (`Primitive` + `Interactive`) in their own modules (#2873), so each one
  reaches a frame type-erased as `Surface::Widget`, sits in a
  `FrameTree`, and routes its own input instead of needing a per-backend
  `draw_*`/`*_layout` pair:
  - `MenuBar::pixel_layout`/`MenuBar::cell_layout` are the two layout
    derivations every backend now measures through — GTK's Pango twin,
    macOS's Core Text twin, Windows' DirectWrite twin and TUI's cell-grid
    twin each pass their own measurer and share `ITEM_H_PADDING`, and
    `display_text`/`alt_char_index`/`cell_item_width` are public
    helpers rather than four private copies.
  - `MenuBarEvent` reports a strip's outcomes: `FocusMoved` for a
    keyboard/pointer cursor move, `MenuOpened` for a menu asking to open
    (as `UiEvent::MenuActivated` under the top-level item's own id) and
    `Closed` for Escape. Left/Right walk the menus (wrapping, skipping
    disabled ones, carrying an open menu along), Down/Enter open the
    focused one, F10 enters the strip, Alt+mnemonic opens a menu
    directly, and a click toggles a menu open or closed.
  - `ContextMenuEvent` reports a popup's outcomes: `SelectionChanged`,
    `SubmenuOpened`, `Activated` (as `UiEvent::ContextMenuItemActivated`)
    and `Dismissed` (as `UiEvent::ContextMenuDismissed`). Up/Down (and
    Home/End/PageUp/PageDown) move the highlight through
    `behaviour::nav::FlatNav`, skipping separators and disabled items;
    typing jumps it to the best prefix match through
    `behaviour::typeahead::Typeahead`; Enter/Right open a submenu parent;
    Left/Escape close; and a click activates. `ContextMenuController`
    resolves every keystroke and click through those shared rules instead
    of keeping its own copy.
  - `ContextMenuPrimitiveLayout` reports the box's `border_inset`, the
    `viewport` the items were placed in and the host's
    `nerd_fonts_enabled` flag, so a caller reads the border reservation
    off the resolved layout and both paint paths resolve an icon against
    the same font face; `ContextMenu::item_heights` is the one
    item/separator row-height rule both menu styles use.
  - Both widgets' TUI rasterisers moved into the widget modules as
    `cell_paint`, written against `CellSurface`; `quadraui::tui`'s
    `draw_menu_bar`/`draw_context_menu*` are thin `Buffer` →
    `CellSurface` delegates onto them, and paint identically.
- `Palette` is on the widget contract (#2874): it implements `Primitive`
  (`PalettePrimitiveLayout`, with layout, pixel paint and cell paint all in
  `primitives::palette`) and `Interactive` (`PaletteState`, emitting the
  existing `PaletteEvent` as its `Action`), so a command palette paints and
  routes through `Surface::Widget`/`DrawsPrimitives::draw_dyn` with no
  `Backend::draw_palette`/`palette_layout` call. Keyboard: the query row
  edits through the shared flat-value editing core (printable keys,
  Backspace/Delete, Left/Right, Home/End, Ctrl-A/C/X) while Up/Down and
  PageUp/PageDown move the item highlight; Enter confirms the highlighted
  row and Escape dismisses. A single click selects the row under the
  pointer, a double-click confirms it, and every other press inside the
  popup is swallowed so a modal overlay never leaks a click to the UI it
  covers.
- `Form` is on the widget contract (#2875): it implements `Primitive`
  (one `measure`, one unit-branching `layout`, one pixel paint and one
  cell paint) and `Interactive` (`FocusSpec::Children`, one stop per
  field; Tab/Shift-Tab traversal with scroll-into-view; per-`FieldKind`
  keys answered by that field's own widget; click routing and the slider
  drag), so it can reach every backend through
  `DrawsPrimitives::draw_primitive`/`draw_dyn` and sit in a `FrameTree`
  as `Surface::Widget`. New public items: `FormState` with its
  `TextCursor` / `DateCursor` / `ItemCursor` parts, and
  `FormPrimitiveLayout`. The cell-grid layout resolver and rasteriser
  move from `tui::form` to `primitives::form::{cell_layout, cell_paint}`,
  which `tui::form` now re-exports unchanged; the keyboard, focus and
  click behaviour moves out of `compose::FormController`, which keeps its
  public surface and drives the same implementation.
- Widget-contract routing engine (#2885): `FrameTree`/`FrameTreeNode`
  (`quadraui::frame_tree`) — the current frame's `Interactive` widgets as
  `(id, rect, widget)` nodes, built via `ScreenLayout::into_frame_tree` or
  assembled directly — and `WidgetStateStore`/`WidgetRoutingState`
  (`quadraui::widget_state`) — persistent per-widget `Interactive::State`
  plus hover/capture bookkeeping. `AppLogic::frame_tree` is a new,
  empty-by-default per-event hook (mirroring `AppLogic::tab_stops`) an app
  overrides to opt in. `runtime::preprocess_event` gained a new step
  (right after double-click folding) that hit-tests/focus-routes/captures/
  synthesizes Enter-Leave for these widgets and calls
  `Interactive::handle` directly, bubbling an unclaimed event down to the
  rest of the pipeline unchanged; an open `ModalStack` entry blocks the
  whole step. A new `a11y::route_widget_action` feeds a
  `Surface::Widget` id's assistive-technology action through the same
  `Interactive::handle` path `route_action` cannot reach (it only ever
  sees a captured `A11yTree` snapshot, never the live widget). `BackendCore`
  carries the new `WidgetRoutingState` field; `TuiBackend`'s
  `PreprocessBackend` impl is the one backend wired up today (GTK/macOS/
  Win keep the trait's `None`-returning default, zero behavior change).
- `a11y::FocusSource` (#2900): the trait `A11yTreeBuilder`/`frame_to_tree`/
  `frame_to_tree_with_modal` now read "what's focused" through, implemented
  for both `focus::FocusManager` and the richer `focus::FocusTree` so every
  existing `&FocusManager` call site keeps compiling unchanged while a
  caller that already holds a `FocusTree` (the test seam's
  `testing::a11y::A11yScenario`, among others) passes it straight through
  instead of re-deriving a `FocusManager` first.
- `quadraui::widget_kinds!` macro + `quadraui::decode_widget`/`quadraui::KindError`
  (#2903): a `kind` string → descriptor type registry that decodes a
  JSON-shaped widget payload into a boxed `Box<dyn DynWidget>` without the
  caller knowing which concrete `Primitive` type that kind names, seeded
  with the `"cell_grid"`/`"icon_grid"` entries. A table entry may carry
  attributes, so a descriptor whose `Primitive`/`Interactive` impls are
  gated on a backend feature (`"icon_grid"`) joins the table under the same
  `#[cfg(…)]` and reads as `KindError::Unknown` on a build without one.
- `quadraui-binding-core`'s generic `DynWidget` leaf seam (#2904): a layout-tree
  leaf can now carry `LeafDescriptor::Widget { kind, widget: Rc<dyn DynWidget> }`,
  decoded through a new `crate::extra_paint::WIDGET_KINDS` table (parallel to
  `EXTRA_PRIMITIVE_KINDS`, but routed through `quadraui::decode_widget` instead
  of a bespoke `ExtraPaint` impl), painted via `DrawsPrimitives::draw_dyn`,
  hit-tested as a whole area (`HitDetail::WidgetBody`), and dispatched to
  `DynWidget::handle` by `InteractionEngine`, backed by a new per-widget
  `quadraui::WidgetStateStore`. `"icon_grid"` is the seam's first member:
  `IconGrid`'s old `ExtraPaint` impl and its `EXTRA_PRIMITIVE_KINDS` entry are
  removed, so it now decodes and paints through this generic path instead of a
  kind-specific one, both as a `LayoutLeafNode` leaf and as a flat top-level
  `RenderFrameDict` slot key — the same two shapes its old `ExtraPaint` impl
  supported. `IconGrid` also gains a real `Interactive::focus` returning
  `FocusSpec::Stop`, so it stays a keyboard tab stop and click-to-focus target
  through the generic path exactly as it was through its old
  `ExtraPaint::tab_stop` override.
- Add `FocusTree` (#2908): a per-frame tab order built from
  `FrameTree` + each node's `Interactive`/`DynWidget::focus()`, expanding
  `FocusSpec::Children` into one real stop per `FocusStop` addressed by
  `(WidgetId, Option<SubTarget>)` instead of collapsing it to a single
  stop, with the same reading-order cycling (`focus::cycle_index`) and
  VS Code `:focus-visible` bookkeeping `compose::FocusRing` already
  provides for a flat `WidgetId` list.
- Every backend now keeps a `focus::FocusTree` alongside its existing
  `focus::FocusManager`, so the widget-contract routing engine's
  `EventHost::is_focused`/`request_focus` can finally tell a composite
  widget's own children apart by `SubTarget` instead of answering every
  child identically for one focused id. `set_focus` keeps both in step for
  every whole-widget focus change, and the shared runner's Tab/Shift+Tab
  cycling keeps them in step too. `FocusTree` derives
  `Debug`/`Clone`/`PartialEq`, matching `FocusManager`.
  `AppLogic::extra_tab_stops` is a new, empty-by-default hook alongside
  `AppLogic::tab_stops` (the shared runner reads and cycles both,
  concatenated) for an app that wants a second source of Tab stops
  without touching its existing override.
- `FocusTree::restrict` (#2910) narrows this frame's tab order down to
  the stops a predicate keeps, clearing focus if the currently-focused
  stop is dropped — the primitive a host uses to trap Tab/Shift+Tab
  cycling inside an open modal (by id, or by containment against its
  `ModalStack` bounds) instead of letting it escape to a base-layer
  stop hidden behind it. `FocusTree::sync_tab_order` is now `pub`
  (previously crate-private), for a host managing a `FocusTree`
  directly from a flat `(WidgetId, Rect)` list with no `FrameTree`.
- `FocusTree::focused_id` (#2911): the widget-id half of `FocusTree::focused`,
  for a caller that addresses focus by whole widget and never sets a
  `SubTarget` — the shape `quadraui-binding-core`'s `InteractionEngine` and
  the gallery's Focus/Form demos need now that `FocusManager::focused`'s
  plain `Option<&WidgetId>` is gone.
- `CellGrid` now implements `Interactive` for real (#2918): keyboard
  navigation (arrows, Tab/Shift+Tab, Enter/Shift+Enter, Page Up/Down,
  Home/End and their Ctrl-jump variants, Ctrl+A, F2, plain typing) and
  mouse click/drag over cells, column/row headers and the corner, routed
  through the generic `Interactive`/`RoutedEvent` runtime instead of
  `non_interactive!`. `CellGridEvent` gains `Navigated`,
  `CellEditRequested`, `CellEditStarted`, `CellEditChanged`,
  `CellEditCommitted` and `CellEditCancelled` variants carrying the
  cursor/selection/scroll/edit state a host applies back onto its own
  `CellGrid`, and a new `CellGridState` (`Interactive::State`) tracks the
  in-progress mouse drag anchor. `crate::compose::CellGridController` is
  unchanged and keeps working exactly as before — the two coexist as
  alternative ways to drive the same primitive. `CellGridEvent` is no
  longer `Copy` (the new `CellEdit*` variants carry an owned `String`);
  `grep -rn 'CellGridEvent' ~/src/coord-tui/src ~/src/vimcode/src` finds
  no hits, so this has zero downstream blast radius.
- `CellGrid` gains two opt-in visual aids, both off by default (#2929):
  `column_separators` paints a `theme.separator` `│` at every body/header
  column's right-edge cell on TUI (no effect on a pixel backend, which
  already draws gridlines), and `striped` tints every other non-frozen
  body row with `theme.row_alt_bg` on every backend, by absolute row
  index so the stripe survives scrolling. Both are plain `pub` fields
  with `CellGrid::with_column_separators`/`with_striped` builders.
- `ListView` now implements `Interactive` for real (#2937): keyboard
  navigation (arrows/`j`/`k`, Home/End, Page Up/Down, Enter, Ctrl+A) and
  mouse click/double-click over rows, routed through the generic
  `Interactive`/`RoutedEvent` runtime instead of `non_interactive!`. A new
  `ListViewState` (`Interactive::State`) tracks the multi-selection set
  and its range-extension anchor; `ListViewEvent` gains an
  `impl WidgetAction` so a routed event turns into `UiEvent::List`
  automatically. `ListView` also gains `Primitive::id`/`Primitive::capture`
  overrides, so it round-trips through `Surface::Widget`/`OwnedFrame`
  the same way every other `Interactive` primitive does. `widget_kinds!`
  gains a `"list" => ListView` entry alongside `cell_grid`/`icon_grid`.
  `ListViewState` is `#[non_exhaustive]` and tracks a separate `cursor`
  from its selection `anchor` (both `Option<usize>`, seeded from the
  current selection on first use) so a keyboard range-select anchors at
  the row the gesture started from and keeps extending correctly across
  consecutive Shift presses.
- `TreeView` implements `Interactive` (#2947): arrow/Home/End/Page
  navigation (plus `j`/`k` when the new `TreeStyle::vim_keys` is set),
  Left/Right collapse-or-parent and expand-or-first-child,
  Space and chevron clicks toggle a branch, Enter activates, typing
  letters jumps to the first matching row, the wheel and a scrollbar
  thumb drag scroll, Ctrl/Shift-click grows a multi-selection, and an
  open rename session (`TreeRow::edit`) edits through the shared text
  editor. Selection, scroll offset and rename text stay app-owned:
  `TreeViewState` holds only gesture data. New `TreeViewSubPart` names
  each row, chevron and the scrollbar for hover and drivers.
- `TreeEvent::RowActivated`, `TreeEvent::ScrollChanged` and
  `TreeEvent::ContextMenuRequested`, plus the shared rename helpers
  `tree_rename_key`/`tree_rename_insert` and `TreeRenameKey`.
- `TreeTable` implements the widget contract (#2948): `Primitive` lays
  out and paints in the surface's own units (cells and pixels), composed
  over `DataTable`'s own layout and painters, and `Interactive` is
  controlled. Keys go through `TreeNavCore` (Up/Down/Page/Home/End, `j`/`k`
  when the new `TreeTable::vim_keys` is set, Left/Right fold and walk the
  tree, Enter activates, Space toggles); chevron presses, the scrollbar
  (thumb drag and track paging) and the wheel are handled by the tree
  table; header clicks, divider drags, row selection, context menus,
  type-to-jump and select-all go through `DataTable`'s own `Interactive`
  impl and come back as `TreeTableEvent`s with each row's path. New
  `TreeTableState`, `TreeTablePrimitiveLayout` and `TreeTableSubPart`.
- Lazy children are descriptor content: `TreeTableNode::children_pending`
  marks a branch whose children are not supplied yet (expanding it reports
  the new `TreeTableEvent::ChildrenRequested` once, until the flag
  clears), and `TreeTableNode::placeholder` marks the loading row that
  stands in for them (never selected or activated). New
  `TreeTableEvent::{ScrollChanged, ChildrenRequested,
  ContextMenuRequested}`.
- `TreeNavCore::press_scrollbar` (with `ScrollbarPress`), the scrollbar
  press `TreeView`, `TreeController` and `TreeTable` share, and
  `TreeNavCore::handle_key` (with `TreeKey`), the tree key dispatch
  `TreeView` and `TreeTable` share; its vim gate ignores `j`/`k` while
  Ctrl, Alt or Cmd is held.
- `Chat` is a composite widget on the widget contract (#2949). The
  transcript, status strip and hint paint through `MessageList`, the busy
  indicator through `Spinner`, the transcript scrollbar through
  `Scrollbar`, the input through `TextInput` and the Send/Stop segment
  through `Button`, each driven through its own `Interactive`. `Chat` is
  controlled: the input buffer and caret, the transcript scroll position,
  the focused turn and the collapsed turns are descriptor fields, and
  gestures report `ChatEvent::InputChanged`, `TranscriptScrolled`,
  `FocusedTurnChanged` and `TurnCollapsed` alongside `Submit`,
  `Cancelled`, `StopRequested`, `KeyPressed` and `TurnClicked`
  (`Chat::apply` stores them). New `UiEvent::Chat(WidgetId, ChatEvent)`,
  `ChatState`, `ChatLayout` and `ChatZones`. `ChatController` keeps its
  API and drives a `Chat` underneath.
- `MessageDialog`, `FormDialog` and `HelpOverlay` are widget-contract
  widgets (#2950), each with its `*State`, composing `Dialog`'s (and, for
  `FormDialog`, `Form`'s) own `Primitive` and `Interactive`. A form
  dialog's focus is one order across the form's field stops and its
  buttons. `HelpOverlayAction` reaches a runtime host as the new
  `UiEvent::HelpOverlay`; a `FormDialog`'s field events ride `UiEvent::Form`
  under the dialog's id.
- `FilePicker`, `FolderPicker` and `DualModePalette` are widget-contract
  widgets (#2951) composing `Palette`'s own `Primitive` and `Interactive`,
  so query editing (caret, selection, word moves) and list navigation
  come from the palette's editing core. `PathPickerState` (the former
  private `PathPickerCore`) is the pickers' public browsing model. Their
  actions reach a runtime host as the new `UiEvent::PathPicker` and
  `UiEvent::DualModePalette`.
- `AppMenu` is the menu system on the widget contract (#2952): the bar
  paints and routes through `MenuBar`'s contract impls and each open
  dropdown level is a `ContextMenu` popup the widget owns through
  `Interactive::popups`, with submenus as nested popups. Its view
  (`AppMenuView`) reaches a runtime host as the new `UiEvent::AppMenu`;
  activations ride `UiEvent::MenuActivated`. `AppMenu` and `MenuDef`
  serialise with the `menu_bar` leaf shape.
- `Sidebar` is a composite widget on the widget contract (#2953): it is
  laid out and painted as a `MultiSectionView`, each section body a
  `TreeView` or `Form` painted and driven through its own widget. It is
  controlled: collapse, visibility, the active section, each tree's
  selection and scroll offset and the panel scroll are descriptor
  fields, and gestures report `SidebarAction`s (`Sidebar::apply` stores
  them). New `UiEvent::Sidebar(WidgetId, SidebarAction)`, `SidebarBody`,
  `SidebarSection`, `SidebarLayout` and `SidebarState`.
  `SidebarSystem` keeps its API, drives a `Sidebar` underneath and adds
  `rows(section)` and `set_empty_space_context_menu(section, enabled)`.
- `TreeNavCore::claims_key(event, vim_keys)` says whether
  `TreeNavCore::handle_key` resolves a key to tree navigation, so a host
  can leave every other key to the app without its own key list.
- `ShellView` and `BottomPanel` are widget-contract descriptors (#2954):
  `Primitive` + `Interactive` for the app shell and the tabbed bottom
  panel, composed from `ActivityBar`, `StatusBar` and `TabBar` children,
  reporting `UiEvent::AppShell` / `UiEvent::BottomPanel` intents
  (controlled mode). `AppShell` and `BottomPanelController` now own one
  of these and forward to it; the `bottom-panel:tabs` / `bp:maximise` ids
  are unchanged.
- `Interactive::sub_region_name` lets `draw_dyn` publish a widget's named
  sub-regions as frame-inventory zones `"<id>:<name>"`, so `ShellView`
  still reports every `app-shell:*` chrome zone; `Interactive::
  HOVER_ON_SUB_REGIONS_ONLY` keeps a window-sized composite from being a
  hover target outside the parts that react to the pointer.
- `LayoutCtx::chrome_line_height` exposes the backend's chrome line
  height before the row-height floor; `AppShellEvent::ActivityCursorMoved`
  reports keyboard cursor moves on the shell's activity bar.
- `TabGroup` implements the widget contract (#2955): the descriptor holds
  the panes, their tabs and the split tree (`TabGroup`, `TabGroupPane`,
  `TabGroupTab`, each generic over per-tab host content), lays the
  dividers out and paints them through a `SplitTree` child and each
  pane's strip through that pane's own `TabBar`
  (`TabGroupPrimitiveLayout`, `TabGroupPaneLayout`). `Interactive` is
  controlled: tab clicks report `TabGroupEvent::TabActivated` /
  `TabClosed` / `NewTabRequested`, a body press `PaneFocused`, divider
  drags `DividerResized { divider_idx, ratio }`, and a tab
  press-drag-release `TabDropped { tab_id, instruction }`;
  `TabGroup::apply` writes each back and reports the resulting changes.
  A tab drag shows its `DropOverlay` as a popup. Focus is one stop per
  pane (`TabGroupSubPart::Pane`). New `UiEvent::TabGroup(WidgetId,
  TabGroupEvent)`, `TabGroupState` and `TabGroupSubPart`.
- `SplitTree::split_leaf` and `SplitTree::remove_leaf` open a pane beside
  a leaf and close one, giving its space to its sibling.
- `Workspace` is a widget-contract descriptor (#2956): its strip paints
  and routes through a `TabBar` child sharing its id, and a click reports
  `UiEvent::Workspace` activate / close / promote intents (controlled
  mode), with the strip's scroll offset derived in layout.
  `WorkspaceController` now owns one and forwards to it.
- `ShellApp::frame_tree` lets a shell-hosted app route its own widgets
  through the runtime, the `AppLogic::frame_tree` counterpart (#2957); the
  gallery's `Demo::frame_tree` forwards to it for the Demo tab.
- `TreeView` paints a pixel-precise `scroll_px` from its paint state
  (`TreePaintState::with_scroll_px` handed to `draw_dyn`) on every backend,
  and `widget_kinds` registers `"tree"`, `"tree_table"` and
  `"tree_table_controller"` (#2957). `layout_metrics::
  pixel_tree_layout_with_scroll_px` lays a tree out against that position,
  measuring the chevron through the backend.
- `compose::drive_ui_event` (re-exported at the crate root with its
  `Driven` answer) drives any `Interactive` widget with one raw `UiEvent`,
  laid out exactly as `draw_dyn` paints it, for a host whose events do not
  pass through `AppLogic::frame_tree` — a `ShellApp` or a gallery demo
  (#2957). `DualModePalette::sync_caret` hands such a host's live query
  caret to the paint.
- `Viewport::rect` is the viewport as a rect at the origin. `MessageDialog`
  gains `handle_event`, `bounds`, `dialog_layout` and `focused_button_id`;
  `FormDialog` gains `handle_event`, `painted`, `bounds`, `dialog_layout`,
  `focused_button_id` and the `with_buttons` / `with_severity` /
  `with_vertical_buttons` / `with_body` builders (#2957).
- `Editor` implements `Primitive` and `Interactive` (#2959), so it reaches a
  frame as `Surface::Widget` and paints through `draw_dyn` on every backend.
  Its layout uses the `rect` it is given and the editor font's metrics; its
  cell paint lives in the widget and reports a `Bar`/`Underline` caret
  through `CellSurface::set_cursor`. A press, drag, double-click or wheel
  gesture becomes the new `UiEvent::Editor(id, EditorEvent)`, carrying the
  `EditorHit` and monospace column under the pointer; keys and text bubble to
  the app. A press or drag on a scrollbar track reports
  `EditorEvent::Scrollbar` with the pointer's fraction along that track
  instead, so a thumb drag never extends a text selection. New public items: `EditorEvent`, `EditorState`,
  `Editor::paint_options` / `Editor::with_paint_options`.
- `PaintSurface` gains three text-shaping verbs with monospace defaults
  (#2960): `surface_draw_text_line` shapes and draws one line from styled
  byte-range `TextRunStyle` runs in a `FontRole`'s font,
  `surface_text_x_at_index` measures a prefix's advance, and
  `surface_text_index_at_x` finds the cluster boundary nearest an x. GTK
  shapes through one Pango layout, macOS through Core Text prefix
  measurement and Win through DirectWrite, on every surface each backend
  hands out.
- `Minimap` implements `Primitive` and `Interactive` (#2963), so it reaches
  a frame as `Surface::Widget` and paints through `draw_dyn` on every
  backend: braille through `paint_cells` on a cell grid, and one shared
  pixel painter on GTK, macOS and Win. A left press on the strip, and every
  move of the captured drag that follows, becomes the new
  `UiEvent::Minimap(id, MinimapEvent::Seek { fraction })`. New public items:
  `MinimapEvent`, `MinimapState`, `Minimap::cell_layout`,
  `Minimap::pixel_layout`, `primitives::minimap::resolve_cols_per_cell`,
  `BRAILLE_LINES_PER_ROW` and `BRAILLE_COLS_PER_CELL`.
- `PaintSurface` gains `surface_blit_alpha` (paint a coverage bitmap tinted
  one colour; defaults to one alpha fill per run) and
  `surface_glyph_alpha_sheet` (shape characters offscreen into a coverage
  sheet; defaults to `None`), plus the `AlphaSheet` type (#2963). GTK
  implements both with Pango and Cairo, macOS with Core Text and Core
  Graphics.
- `DataTable` is a full widget-contract widget (#2966): `impl Interactive`
  with `DataTableState` (multi-selection, typeahead, column cursor, divider
  and scrollbar-thumb drags). Arrow/Page/Home/End navigation scrolls the
  cursor row into view, Left/Right move a column cursor, typing jumps to a
  row by its first column, clicks honour Ctrl/Cmd and Shift, a header
  divider drag resizes, and the wheel and scrollbar track scroll. New
  `DataTableEvent::{ScrollChanged, ColumnFocused, ContextMenuRequested}`,
  `DataTableSubPart`, and `DataTableHit::Scrollbar` /
  `TreeTableHit::Scrollbar`.
- `DataTable::striped` and `DataTable::glyphs` descriptor fields; `striped`
  is on the py/node wire descriptor.
- `DataTableLayout::v_scrollbar_track` (the one track every painter draws
  and `hit_test` resolves) and `DataTableLayout::scroll_sub_px`.
- `ColumnWidth::Native(f32)`: N cells on TUI, N pixels on GTK/macOS/Win
  (#3039).
- `ListViewPrimitiveLayout::{vscrollbar, vscrollbar_layout}` and the single
  list layout resolver `ListView::resolve_layout` (#3039).
- `SelectionCore` (shared multi-selection anchor + set),
  `Typeahead::push_now` / `Typeahead::with_clock` and
  `behaviour::typeahead::monotonic_now_ms`.
- `Chart` implements `Primitive` and `Interactive` (#2967), so it reaches a
  frame as `Surface::Widget` and paints through `draw_dyn` on every backend.
  Hover and crosshair are app-owned descriptor fields: `Chart` gains
  `hovered_point` and `crosshair_x` (both `#[serde(default)]`), and the
  chart reports the point under the pointer as the new
  `ChartEvent::DataPointHovered { id, point }`. A press reports
  `DataPointClicked`/`LegendClicked`/`Clicked`; the arrow keys step the
  hover through the points and Enter clicks it. New public items:
  `ChartPrimitiveLayout`, `ChartState`, `Chart::layout_in` and
  `Chart::series_color`.
- `Canvas` implements `Primitive` and `Interactive` (#2967): a declared
  region's hover, press and double-click become `UiEvent::Canvas` events,
  and the pointer takes the region's `CanvasCursor`. On a cell surface with
  a graphics channel, an image op paints real pixels. New public item:
  `CanvasState`.
- The `"chart"` binding kind decodes as a generic widget leaf, so its
  clicks and hover reach bindings as typed `Chart` events (#2967).
- `Split` and `SplitTree` implement `Primitive` and `Interactive` (#2968), so
  both reach a frame as `Surface::Widget` and paint through `draw_dyn`: one
  shared pixel sash painter, and one cell painter with junction glyphs that
  a `Split` shares as the two-leaf tree it is. A left press on a divider
  captures the pointer and sets the resize cursor, and every captured move
  becomes `UiEvent::SplitDividerDragged`. New public items:
  `SplitDividerDrag`, `SplitState`, `SplitTreeState`, `Split::cell_layout`,
  `SplitTree::cell_layout`, `SplitLayout::ratio_at`, `SplitLayout::divider`,
  `SplitTreeDivider::ratio_at` and `SplitTreeDivider::band`.
- `BoardModel` and `PipelineView` implement `Primitive` and `Interactive`
  (#2969) and register as the `board` and `pipeline_view` widget kinds in
  the bindings. A board reports `UiEvent::Board(id, BoardAction)` for its
  navigation keys, a card click (`SelectCard`), double-click (`OpenIssue`)
  and right-click (`ContextMenu`). A pipeline reports
  `UiEvent::PipelineView(id, PipelineEvent)`: Left/Right report the new
  `PipelineEvent::StageFocused`, Enter and clicks select a stage or fire its
  action. `focused_stage`, `selected_card_id` and the scroll offsets stay
  descriptor fields the app writes back. New public items:
  `BoardModel::cell_layout`, `PipelineView::cell_layout` and
  `PipelineViewPrimitiveLayout`.
- `DiffView` and `MessageList` implement `Primitive` and `Interactive`
  (#2970); `diff_view` registers as a widget kind in the bindings, while
  `message_list` keeps its text-region selection. A diff reports
  `UiEvent::DiffView(id, DiffViewEvent)` — `Scrolled` for the wheel and
  PageUp/PageDown, `PaneFocused` for Tab and pane clicks — and a message
  list reports `UiEvent::MessageList(id, MessageListEvent::Scrolled {
  scroll_top, at_bottom })` for the wheel, `at_bottom` driving follow-tail.
  `scroll_offset`, `focused_pane` and `scroll_top` stay descriptor fields.
  New public items: `DiffViewEvent`, `DiffViewPrimitiveLayout`,
  `MessageListEvent`, and `MessageListLayout::bounds` / `line_height`.
- `MultiSectionView` implements the widget contract (#2971): `Primitive`
  lays out the chrome in the surface's own units and every expanded body
  through that body widget's own `Primitive::layout`
  (`MultiSectionViewPrimitiveLayout`, `SectionBodyView`,
  `SectionBodyLayout`), and paints each body through the body widget's
  own `paint` / `paint_cells`. `Interactive` is controlled: header clicks
  and Enter/Space report `MultiSectionViewEvent::HeaderActivated` plus
  `CollapseChanged`, divider drags `SectionResized`, scrollbar and wheel
  gestures `ScrollChanged`, aux inputs `AuxInputChanged` /
  `AuxInputSubmitted` (edited through the shared flat text-edit core),
  and every pointer, wheel and key event on a body is forwarded to the
  body widget's own `handle`, coming back as
  `MultiSectionViewEvent::Body(section, event)`. New
  `UiEvent::MultiSectionView(WidgetId, MultiSectionViewEvent)`,
  `MultiSectionViewState`, `MultiSectionViewSubPart` and
  `SectionBodyState`. `msv_metrics`, `msv_layout`, `msv_body_measure`,
  `cell_msv_metrics` and `cell_msv_layout` live in
  `primitives::multi_section_view`.
- `ScrollView` implements `A11yPrimitive`, `Primitive` and `Interactive`
  (#2972): it lays out a content clip beside a scrollbar gutter, paints the
  scrollbar through `Scrollbar`'s own painter, and turns the wheel,
  PageUp/PageDown/Home/End and arrow keys, and thumb drags into the new
  `UiEvent::ScrollView(id, ScrollViewEvent::Scrolled { offset })`. The
  offset stays the descriptor's. New public items: `ScrollViewLayout`,
  `ScrollViewState`, `primitives::scroll_view::{paint_clipped,
  draw_scrollbar_for}`. The `"scroll_view"` binding kind decodes as a
  generic widget leaf.
- `Checkbox`, `Slider` and `Select`: standalone core widgets on the widget
  contract (`Primitive` + `Interactive`), the standalone forms of a form
  row's `Toggle`, `Slider` and `Dropdown` kinds. Each paints through the
  same per-kind control painter a `Form` row uses (extracted from
  `form/cell_paint.rs` and `form.rs`'s pixel painter as
  `paint_bare_field`), shares that row's key handling
  (`checkbox::activates`, `slider::step_for_key`, `select::step_for_key`)
  and reports the same `FormEvent` (`ToggleChanged`, `SliderChanged`,
  `DropdownChanged`). A `Slider` press sets the value under the pointer on
  its painted track and a drag follows it. `BareFieldLayout` is their
  shared layout.
- `PasswordInput`, `TextArea` and `Markdown`: core widgets on the widget
  contract. `PasswordInput` and `TextArea` paint through the form's own
  per-kind control painter and edit through the shared flat-value editing
  handler (a password never copies or cuts its value out). `Markdown`
  renders its source through `render_markdown_to_styled` into a composed
  `TextDisplay`: each link line is a sub-region and a press on it reports
  `UiEvent::RichTextLinkClicked`; the wheel scrolls through the display's
  own `TextDisplayEvent::Scrolled`.
- `widget_kinds!` decodes `message_list`, `password`, `textarea`,
  `data_table` and `multi_section_view` (#2975).
- `FindReplacePanel` is a contract widget (#2975): it fills the rect it
  is laid out in (`FindReplaceLayout`), carries an `id` (default
  `"find_replace"`), and its `Interactive` reports
  `UiEvent::FindReplace(id, FindReplaceEvent)` in controlled mode —
  field edits through the shared flat text-edit core, Tab between the
  fields, Enter/Shift+Enter for next/previous match, Enter/Ctrl+Enter
  in the replace field for replace/replace all, Alt+C/W/R/P and clicks
  for the switches, Escape to close. `FindReplacePanel::apply_event`
  writes an event back; `anchored_rect` places the box at the top-right
  of `group_bounds`. It is registered as the `find_replace` widget kind.
- `quadraui::layout::stack`, the one stack layout solver (#2976):
  `resolve_main_axis_sizes` (the `Fixed`/`Content` → `Percent` →
  `Weight`/`EqualShare` pass order over `SectionSize`), `justify_starts`,
  `align_cross`, `stack_rects` (a whole row/column, including `wrap`),
  `split_rects`/`split_rects_with_gap`, `shrink_main_axis`/
  `apply_split_gap`, and the `quantise_*` native-unit helpers. `Justify`,
  `Align`, `EdgeInsets` and `Spacing` are re-exported from the crate root.
  `MultiSectionView`'s per-section sizing and `resolve_grid_tracks` both
  resolve through it, with unchanged output; `MainAxisSpec::floor` carries
  a section's header chrome cost. `quadraui::layout::grid_cell_rects`
  resolves a spaced grid's cells row-major.
- `Primitive::text_region` (#2977): a primitive reports the selectable
  text it painted, and `draw_primitive`/`draw_dyn` register it through
  `Backend::register_text_region`, so drag-select and copy work on it on
  every host. `MessageList` reports its painted transcript rows.
- `quadraui_binding_core::widget_leaf_kinds()` (#2977): the kinds a
  binding's layout leaf or flat render dict decodes as a generic widget —
  the built-in generic kinds plus every kind registered at runtime with
  `quadraui::register_widget_kind`. A runtime-registered kind now decodes,
  paints and routes through binding-core with no table edit, so a host
  binding outside py/node can add widget kinds of its own.
- `quadraui::popup::resolve_open_popups`, `route_popup_event`,
  `popup_at` and `PopupRouting` (#2977): the open-popup resolution and
  the press/release/wheel/Escape/outside-press routing rules the
  widget-contract runtime applies, public so a host that routes events to
  widgets it painted itself (binding-core) routes their popups by the same
  rules. The runtime routes its frame tree's popups through them.
- `FormState::focused_field` (#2977): the field focus a `Form` tracks
  itself while its descriptor leaves `focused_field` unset, so Tab, Up/Down
  and clicks move field focus and typing edits that field with no host
  echoing `FormEvent::FocusChanged` back.
- A core row-windowing seam (#2977): `ListView`, `TreeView`, `DataTable`
  and `TextDisplay` take `items_window: Option<ItemsWindow>` (and the
  first three `scroll_px: Option<f32>`) as real descriptor fields, with the
  same wire keys the bindings already accepted. A windowed widget lays out
  and paints only a viewport-sized band (placeholders for rows outside the
  loaded slice, scrollbar sized from the real total), moves its cursor and
  scroll by absolute index, and asks for rows with the new
  `UiEvent::RowsRequested { id, start, count }` — the wire shape
  `test_windowed_rows_requested.py` already expects — once per new range.
  `quadraui::behaviour::row_window` holds `ItemsWindow`, the band
  arithmetic, `HostLatch` and `RowsRequestLatch`; `FlatNav::mv_all`
  navigates a total too long to enumerate.
- `Interactive::data_requested` and `Interactive::state_summary` (#2977),
  defaulted hooks mirrored on `DynWidget`: the content a widget needs
  loaded after an input (a windowed collection's `RowsRequested`, a
  `CellGrid`'s `CellsRequested`), and a `StateSummary` of the selection,
  scroll, active tab and expansion it resolves. The core runtime and the
  binding-core engine ask `data_requested` after every input a widget
  handled.
- `"text_display"` is registered in `widget_kinds!`, and `TextDisplay`
  registers its own selectable `TextRegion` through
  `Primitive::text_region` (#2977).
- `Interactive::SCROLLS_OWN_ROWS` and `Interactive::scrolled_to_row`
  (#2977), mirrored on `DynWidget` as `scrolls_own_rows`/`scrolled_to_row`:
  a widget that paints a window of its content from its own scroll
  position (`ListView`, `TreeView`, `DataTable`, `TextDisplay`) says so,
  and returns a copy of itself scrolled to a given first row. A host
  scroll container holding such a widget keeps it on the viewport and
  paints that copy; binding-core's `scroll` node does, with no per-kind
  table.
- `TreeViewState::window_cursor_anchor` and `tree::WindowCursorAnchor`
  (#2977): what the descriptor and the cursor's row said when a windowed
  tree last handled input, so a new `selected_path` the app sends moves
  the cursor and a re-flattened row set keeps it on its row's path.
- `quadraui::register_widget_kind(kind, decode)`/`unregister_widget_kind`
  (#2978): a widget defined outside this crate registers a runtime kind,
  and `decode_widget`/`decode_widget_from` decode it after finding no
  static `widget_kinds!` entry. Registering a kind that already exists is
  `KindError::Duplicate`. `widget_kind_names()` lists every accepted kind,
  static then runtime, and `DecodeFn` names the decoder signature,
  `fn(kind, value)`: the decoder receives the kind it decodes, so one
  function can serve every kind a scripting host defines. A
  `widget_kinds!` invocation also generates `is_static_widget_kind` and
  `static_widget_kinds`. `"command_line"`, `"number_input"`,
  `"combo_box"` and `"date_picker"` join the static table.
- `quadraui-binding-core` (#2978) gives a third binding everything it
  needs without py/node code: `register_widget_kind`/
  `register_widget_kind_with_schema` wrap the core registry and refuse a
  name a layout node already uses (a container key, a fixed leaf or extra
  kind, a sibling key such as `"style"`), which decoding would otherwise
  shadow silently; `decode_overlay(what, kind, descriptor, anchor)` turns a
  `show_overlay` call into the `DeferredAction` that opens it plus its
  dismiss id, `overlay_anchor_from_value` reads an object-shaped anchor,
  and the context-menu and message-dialog descriptor shapes are
  `wire_schema()` roots.
- `TreeTableModel` (#2978), the wire kind `"tree_table_controller"` as a
  contract widget: a hierarchical node tree the app sends as content
  every frame, lazily loaded children included, flattened and driven
  through `TreeTableController`'s own behaviour. The user's expand,
  selection, scroll and header-sort state is the widget's
  `Interactive::State` (`TreeTableModelState`); a changed `selected_id`
  selects that node, and `sort_override` tells the widget the app sends
  `nodes` in its own order. It reports `UiEvent::TreeTableModel(id,
  TreeTableModelEvent)`, serialized as `{"TreeTableController": [id,
  event]}`. `TreeTableNodeData` derives `Serialize`/`Deserialize`
  (`{"id", "cells", "icon", "has_children", "children"}`).
- `quadraui-binding-core`'s engine keeps a generic widget leaf's
  `Interactive::State` in the thread's runtime `WidgetStateStore` (#2978),
  so a widget lays out and paints with the state its own events left
  (`PaintEnv::widget_state`), the same as under the Rust runtime. Each
  engine's states stay its own: an engine puts them in the store when it
  is built and whenever it routes an event or records a frame, setting any
  other engine's aside, and dropping an engine drops them.
- `ScrolledForm` and `ScrolledFormLayout` (#2978): a `Form` with the
  vertical scrollbar its fields need when they overflow. A press on the
  track pages by one viewport, the thumb drags, and the focused item of a
  `ButtonRow`/`ToggleGroup`/`Toolbar` field gets its keyboard ring; every
  other event goes to `Form`'s own `Interactive`. Its state is `FormState`
  (now re-exported at the crate root), which gains `thumb_drag`.
  `ScrolledForm::draw`, `layout_at` and `handle_event` host it from raw
  events.
- `validation::mark_required(form, rules, marker_fg)` (#2978) appends the
  `" *"` required-field marker to every field `rules` declares
  `Validator::Required` for.
- Tab/Shift+Tab walk a focused widget's own `FocusSpec::Children` stops
  (#2978): when the focused widget leaves the key unclaimed and focus is on
  one of its children, the runtime moves focus to the next (or previous)
  child in the widget's declared order and delivers
  `RoutedEvent::FocusIn` for it; at either end the key carries on as
  before, so Tab can leave the widget. Binding-core's modal overlays walk
  the same way. `focus::step_child_stop` and `focus::tab_step` are the
  shared steps.
- A `schema` feature on `quadraui` (#2979) derives `schemars::JsonSchema`
  on every wire-facing descriptor, `UiEvent` and the types they carry.
  `widget_kinds!` also generates `visit_widget_kinds`, which hands each
  entry's descriptor type to a `KindVisitor` (with `schema` on, every
  entry must implement `JsonSchema`, through `KindSchema`).
  `register_widget_kind_with_schema(kind, decode, schema)` registers a
  runtime kind together with its payload schema, read back with
  `runtime_widget_kind_schema(kind)`. `quadraui-binding-core`'s own
  `schema` feature adds `wire::schema::wire_schema()`, one JSON Schema
  document with `$defs` for every wire type, a `kinds` map from each leaf
  widget kind (static and runtime) to its descriptor and a `roots` map;
  `export_wire_schema` prints it, and any binding can generate its types
  from it.
- `quadraui::route_widget_action` is public (#2982): a host routes an
  assistive-technology action to a live `Surface::Widget`'s
  `Interactive::handle`, the same path its mouse and keyboard input take,
  for a widget defined inside or outside the crate.
- CI pins the widget contract at its final values (#2982): every widget
  kind implements both `Primitive` and `Interactive`
  (`tests/widget_contract_coverage.rs`); a widget defined outside the crate
  lays out, paints in cells and pixels, takes focus, and handles keys,
  clicks and accessibility actions through public API
  (`tests/primitive_public_api.rs`), and is reachable by kind name through
  binding-core's runtime registry
  (`quadraui-binding-core/tests/out_of_crate_widget.rs`); and a deny-list
  (`tests/duplicate_symbols_deny_list.rs`) fails if a deleted duplicate
  symbol, a widget-shaped `Backend` method or a per-backend widget file
  comes back.
- `TabBar` implements the widget-contract traits `Primitive` and
  `Interactive` (#2984), the backend-neutral seam for porting it onto
  `Surface::Widget`: `Primitive::layout` resolves a `TabBarLayout` from
  either the TUI cell measurer or `layout_metrics::pixel_tab_bar_layout`
  fed by `LayoutCtx::measure`'s char-width approximation,
  `Primitive::paint`/`paint_cells` call the module's existing
  `native_surface_paint::paint`/`cell_paint::paint` painters unchanged,
  and `Interactive::handle` folds `TabBar::handle_focus_key`'s
  Left/Right/Enter keyboard model directly into the generic
  `RoutedEvent` dispatch (`focus()` is `FocusSpec::Stop`, matching
  `ListView`/`CellGrid`). `"tab_bar" => TabBar` joins `widget_kinds!`,
  and `OwnedContent::TabBar` lets a `TabBar` reached through
  `Surface::Widget` capture and hit-test like the live frame. The
  existing `Backend::draw_tab_bar*`/`tab_bar_layout*` methods and every
  per-backend `tab_bar.rs` file are unchanged; callers migrate in a
  follow-up slice.
- `DrawsPrimitives::layout_primitive(rect, &primitive)` resolves a
  primitive's `Primitive::Layout` exactly as `draw_primitive` / `draw_dyn`
  do — the backend's row height and char width, text measured through its
  own `Backend::measure_text` — without painting, so a caller hit-testing a
  click reads back the geometry it painted (#2985).
- A backend-neutral record of the layouts painted through
  `DrawsPrimitives::draw_dyn` (#2989): every widget-contract widget with a
  `WidgetId` is recorded for the frame in
  `quadraui::primitive::PaintedWidgets` — absolute rect, downcastable
  layout, and the widget's own sub-part rects — queried through
  `PaintedWidgets::painted_layout` / `painted_hit` /
  `painted_sub_rect`/`painted_sub_center` (plus the thread-scoped
  `primitive::with_painted_widgets` / `painted_hit` / `painted_sub_center`
  entry points), and cleared at every backend's begin-frame. Widgets name
  their own sub-parts through the new defaulted
  `interactive::Interactive::sub_regions` (erased as
  `primitive::DynWidget::sub_regions`); `TabBar` implements it, with
  `primitives::tab_bar::{TabBarSubPart, tab_bar_sub_regions,
  tab_part_center}` encoding tab bodies, close buttons, scroll chevrons and
  right segments as `interactive::SubTarget` tags. `TuiDriver`/`GtkDriver`'s
  `tab_center`/`tab_close_center` and `compose::WorkspaceController`'s tab
  strip now resolve through the record, so a driver or binding layer can
  target one tab of a `draw_dyn`-painted bar without a per-backend layout
  cache.
- `TabBar` implements `Default` (an empty bar with the same field values a deserialised `{}` gets), so a struct literal can name only the fields it sets and end in `..Default::default()` (#2992).
- `FontRole::Icon` — an icon glyph painted beside chrome text (#2992) — **breaking** for exhaustive `match`es on `FontRole`. `Backend::measure_text` with this role measures in the font the backend paints icons in: GTK the chrome font plus its Nerd Font fallback family, macOS/Windows/TUI the chrome font. `TabBar`'s `Primitive::layout` measures tab icons with it, so on a pixel backend the icon columns it reserves match what `draw_tab_bar_icons` paints — before, GTK on macOS reserved each icon about 2px narrower than it painted.
- `Switch`, `RadioGroup` and `Button` implement the widget contract (#3005):
  `Primitive` (measure, layout, pixel paint through each module's existing
  `native_surface_paint`, and cell paint through a new `cell_paint` module
  moved out of `quadraui::tui::{switch,radio_group,button}`) plus
  `Interactive`. `Switch` and `Button` are each one keyboard focus stop
  (`Enter`/`Space` activates, a left click activates and requests focus);
  `RadioGroup` declares `FocusSpec::Children`, one stop per option, with
  arrow keys moving the cursor and a click selecting the row under the
  pointer. All three can now be pushed as a `Surface::Widget` and
  registered in a `FrameTree`; `quadraui::tui::{draw_switch,
  draw_radio_group, draw_button}` are now thin delegates onto the
  widget-owned cell painters, which paint through `CellSurface`.
  `OwnedContent` gains `Switch`/`RadioGroup`/`Button` capture variants, and
  `widget_kinds!` gains `"switch"`/`"radio_group"`/`"button"` entries so
  `decode_widget` can decode all three from the wire. `UiEvent` gains
  `SwitchToggled`, `RadioGroupSelectionChanged` and `ButtonActivated` for
  the events each widget's `Interactive::handle` now produces.

  This slice only adds the contract impls; it does not remove any
  existing `Backend::{draw_switch, switch_layout, draw_radio_group,
  radio_group_layout, draw_button, draw_button_with_state,
  button_layout}` method, per-backend wrapper file, or binding-core
  dispatch. Those seven methods are recorded in
  `KNOWN_LEGACY_PRIMITIVE_BACKEND_METHODS` as debt the sibling retirement
  issues pay off, one widget at a time.
- `Button::hovered`/`Button::pressed` (#3008): host-set `bool` fields, same
  convention `Switch::hovered`/`Switch::pressed` already follow, read by
  `Button`'s shared pixel/cell painters (reached through
  `Primitive::paint`/`Primitive::paint_cells`) to tint the background
  toward `Theme::button_hover_bg`/`Theme::button_pressed_bg`. A host feeds
  them from its own `InteractionState` the same way
  `examples/common/controls.rs` does.
- `quadraui::decode_widget_from` (#3009): `decode_widget`'s
  deserializer-taking twin, generated by the same `widget_kinds!` macro
  invocation and matching the same `kind` → descriptor-type table, but
  decoding out of any `serde::Deserializer` instead of an owned
  `serde_json::Value`. A wire layer with its own unknown-key policy
  substitutes its wrapping deserializer here and gets each descriptor
  type's field list through `deserialize_struct`, so a typo'd key inside
  a `"button"`/`"switch"`/`"radio_group"`/`"cell_grid"`/`"icon_grid"`
  descriptor body is reported rather than silently ignored — the same
  treatment a fixed leaf's own body already got. An unknown `kind` is a
  `serde::de::Error::custom` message rather than a `KindError`, since the
  error type is the deserializer's own; `decode_widget` is unchanged.
- Widget-owned popups and persistent per-widget state (#3028). A widget
  answers `Interactive::popups(&self, state, layout) -> Vec<Popup>`
  (default none) with the popups it has open, and sets
  `Interactive::OPENS_POPUPS = true` (routing never lays out a widget that
  leaves it `false`); `Popup::new(key, anchor,
  size, content)` (plus `side`, `z` and `dismiss`) anchors a content widget
  in the owner's local space. Open popups paint above the whole frame,
  focus ring and selection highlight included (each runner calls
  `paint_open_popups` last), but not while a `ModalStack` entry is open;
  a popup's content can open popups of its own (a submenu), which belong
  to the root owner. Open popups are hit-tested
  before every node (`FrameTree::hit`, `FrameHit`, `push_popup`,
  `popup_at`), and route to their owner as `RoutedEvent::PopupEvent { popup,
  event }`; an outside press or Escape arrives as
  `RoutedEvent::PopupDismissed { popup, reason }`. `popup::painted_popups`
  reports what painted. `PaintEnv::widget_state` (read with
  `widget_state_as::<T>()`) hands a widget its persistent
  `Interactive::State` at paint, and `Primitive::native_presentation` lets
  a widget present itself through the platform instead of painting —
  `MenuBar` uses it for the native macOS menu bar.
- `DatePicker` can present as a dropdown (#3028): with `dropdown: true` it
  paints a one-row date field, and while the app's `open` is set its
  calendar is a widget-owned popup that dismisses on an outside press or
  Escape. The new `DatePickerEvent::OpenChanged(bool)` reaches the app as
  `FormEvent::DateOpenChanged { id, open }`; `DateSelected` also closes the
  popup. Both descriptor fields default to `false` on the wire, so an
  inline calendar is unchanged. Day cells under the pointer now paint a
  hover wash.
- Cell-grid look options for the widget contract (#3037):
  `TabChrome::separator` / `TabChrome::with_separator` with the new
  `TabSeparator::{Rule, None}` (`None` drops the `│` column after a tab with
  no close glyph); `ControlWidth::ContentEnd`, a content-sized form control
  placed against the row's right edge (two blank cells before the edge on
  TUI) for `Toggle`, `TextInput`, `PasswordInput`, `TextArea`, `ReadOnly`,
  `ColorPicker`, `Dropdown`, `ComboBox` and `DatePicker`, plus
  `ControlWidth::place`; and `TreeStyle::show_scrollbar` (default `true`),
  which when off gives a TUI tree's last column to its rows and paints no
  scrollbar on pixel backends.
- `Style::status_bar_cell_gap` (default `MIN_GAP_CELLS`, 2 cells) and
  `Style::status_bar_cell_overflow` with the new
  `CellOverflow::{Ellipsis, Clip}` (default `Ellipsis`), plus their
  `with_*` builders (#3037): a host sets the minimum cell gap between a
  cell-grid `StatusBar`'s two groups and whether overlong text ends in `…`
  or is cut with no marker. A gap of `0.0` with `Clip` reproduces the
  0.1.2 TUI status bar, whose left text ran up to the right group and was
  cut there. Both are also `"style"` override keys on the Python/Node
  bindings (`"status_bar_cell_overflow": "ellipsis" | "clip"`).
- `StatusBar`'s `Primitive::measure` reports a natural width (#3038): the
  narrowest bar its layout paints every segment in untruncated, from the
  new `StatusBar::natural_width`, so a strip sized to its content (a
  tooltip-like hint) keeps its text. `PaintSurface` gains
  `surface_push_rounded_clip` (default: the square clip) and
  `surface_overlay_scrollbar_opacity` (default `1.0`; GTK, macOS and Win
  report their idle fade). `ListViewSubPart` names a list row or its
  scrollbar as a `SubTarget`, and `ListViewPrimitiveLayout` gains
  `border_inset` and `local_hit_test`.
- `quadraui::Placed<W>` (#3055): a widget paired with a layout its host
  already resolved. `Placed::layout` returns the held layout whatever rect
  it is given, and paint, bleed, focus, sub-regions, event handling, popups
  and accessibility are the wrapped widget's own, so a host that flips a
  tooltip, sizes a dialog itself or places a completion list paints and
  hit-tests at its own placement through `draw_dyn`.
- `AppMenu::typeahead` (serde default `true`) and
  `MenuSystem::set_typeahead(bool)` (#3057): with type-ahead off, a printable
  key without Ctrl/Cmd in an open dropdown returns `MenuEvent::Ignored` and
  leaves the dropdown open, so the host receives it. Navigation keys,
  Escape and Alt mnemonics are unchanged.
- `Style::list_cell_overflow` / `Style::with_list_cell_overflow` (#3066):
  how a cell-grid `ListView` painted through the widget contract cuts a row
  too long for the list — `CellOverflow::Ellipsis` (default) ends it in
  `…`, `CellOverflow::Clip` cuts it at the last cell with no marker, as
  0.1.2 did. Also a `"style"` override key on the Python/Node bindings
  (`"list_cell_overflow": "ellipsis" | "clip"`).
- `LayoutCtx` carries the widget's paint state (`LayoutCtx::with_paint_state`
  / `paint_state`), so `Primitive::layout` resolves the same `scroll_px` the
  painters use (#3068). `draw_dyn` attaches the caller's state to its layout
  passes and records an owned `PaintStateSnapshot` in the new
  `PaintedWidget::paint_state` field; event routing lays the widget out
  again against that record (`primitive::painted_state`). `TreeTable::
  layout_scrolled` lays a tree table out at a pixel scroll position.
- `ListView::striped` (wire key `striped`, default `false`) paints
  alternating row stripes from the descriptor itself, the way
  `DataTable::striped` does; `PaintState::striped` still turns them on per
  paint (#3068).
- `Interactive::RECEIVES_HOVER_MOVES` (default `false`): a widget that sets
  it receives `PointerKind::Move` for every pointer move inside it while it
  is hovered, not only `Enter`/`Leave`, in both the native runtime and the
  binding host. `Chart` and `Canvas` set it, so a chart's hovered data
  point and a canvas's hovered region follow the pointer again (#3068).
- `examples/hero/`: the README hero app, a counter with `-`/`+` buttons and
  a label, written once each in Rust, Python and TypeScript/JSX with the same
  state / view / update shape, plus a design note on that shared shape and
  the API gaps it exposed (#3075). Each version runs headless on the TUI
  backend in CI with the same click script; the Rust one also runs on the
  macOS backend.
- The docs site (jdonaghy.github.io/quadraui) is rebuilt for the 0.12 launch
  (#3076): five-minute quick starts for Rust, Python and Node that end in a
  terminal app and a native window; Concepts pages (widgets, events, layout,
  state, focus, popups, theming), each mapped onto Elm, iced, React and
  Textual; a bindings page lining up the three languages and linking the
  generated wire types; and a widget gallery with one page per group that
  shows every widget on every backend. `scripts/site_gallery.sh` regenerates
  the gallery and builds the site, `site/SUMMARY.template.md` is the
  hand-written navigation, `tools/check_site_links.py` fails the deploy on a
  broken link, and `tools/test_doc_samples.py` checks that every code sample
  on the site and in the README is a copy of a file CI builds or runs.
- `examples/parity/` and the `parity` CI job: one todo app (text field, list,
  buttons, status bar) in Rust, Python and TypeScript/JSX, driven headless on
  the TUI backend by one input script. `scripts/parity_check.py` fails unless
  every step renders the same cells (glyph, fg, bg) and fires the same app
  updates in all three. Python and Node match exactly. Three Rust differences
  are recorded in `examples/parity/known_divergences.json`, and an entry that
  stops reproducing fails the check (#3077).
- `quadraui::app::run_native_with(view, NativeOptions::new("Title"))`
  titles the native window (and sets the GTK app id), as Python's
  `run_native(title=...)` and Node's `runNative(title)` do; the Rust hero
  counter's window is titled "Counter" (#3080).
- The `quadraui` Python package now ships a GTK-enabled Linux wheel
  (#3081): on glibc 2.39+ hosts (Ubuntu 24.04+, Fedora 40+, Debian 13+)
  `pip install quadraui` gives a working `QuiApp.run_native()` GTK window
  when the system GTK 4 (4.10+) runtime is installed, linking the system
  libraries rather than vendoring them. Without GTK, `import quadraui` and
  `run_tui()` still work and `run_native()` raises `UnsupportedError`
  naming `libgtk-4.so.1` and the per-distro install command. Older-glibc
  hosts keep the TUI-only `manylinux_2_17` wheel. See
  `quadraui/docs/INSTALL.md`.
- `CellGrid::navigate_to(cell, &layout)` (#3082) moves the cursor to a cell
  and scrolls it into view, reporting `CellGridEvent::Navigated`. `CellGrid`
  handles the mouse wheel itself (a row per notch, a column per horizontal
  notch, cursor unmoved), and while a cell is being edited a click on it
  places the caret and a drag selects text (`CellGridState::edit_drag`,
  `CellGridPrimitiveLayout::char_width`). `Palette::show_mode_badge`
  (default `true`) hides the `[L]`/`[I]` badge.
  `FindReplacePanel::hidden_toggles` hides toggles the host cannot honour:
  they paint nothing, take no click and ignore their Alt shortcut, and
  `compute_find_replace_hit_regions_hiding` gives their slots to the input.
  `FindReplaceClickTarget::toggle` and `Color::luminance` are new helpers.
- A Rust app layer, `quadraui::app` (#3106), in the same model-view-update
  shape as the Python and Node app layers: implement `View` (`view(&self)
  -> Node<Msg>`, `update(&mut self, Msg) -> Command`, optional `on_event`
  and `quits_on`), build the tree with `column`/`row` and the leaf
  constructors `text` (sized to its lines by default, like Python's
  `Text` and Node's `<text>`), `button`, `list`, `form` + `text_field`,
  `status_bar` and `widget` (any widget implementing the new `Leaf`
  trait), give each child its own `size`/`fixed`/`content`/`weight`/
  `percent`/`min`/`max` and each container its `gap`/`padding`/`justify`/
  `align`, and run it with `run_tui(app)` or `run_native(app)`. `Run<V>`
  is the `AppLogic` adapter underneath (for test drivers and the
  per-backend runners): it builds the view once per frame, lays it out
  through the core stack solver, paints it, routes against the kept
  frame, and keeps an uncontrolled `Form`'s focused field. `q` and Escape
  quit by default unless the focused widget takes the key, and Ctrl-C
  unless a focused text field takes it. Everything is in
  `quadraui::prelude`. The README hero and the parity app's Rust versions
  are rewritten on it.
- `TextDisplayLine::plain(text)`: one unstyled line (a single
  `StyledSpan::plain` span, no decoration, no timestamp). The Python and
  Node app layers gain `App.quit()`, default quit keys (Ctrl-C, and `q`/Esc
  when unconsumed), an optional `App` size, a `Text` node (`<text>` in
  JSX), and per-child `size`/`min`/`max` on every node; see
  `quadraui-py/CHANGELOG.md` and `quadraui-node/CHANGELOG.md` (#3107).
- `Interactive::focus_ring` and `FocusIndicator` (#3108): a widget names where
  the host's focus ring goes (its bounds, a rect inside them, or nowhere
  because it shows its own focus). `PaintedWidget::focus_ring` and
  `primitive::painted_focus_ring` read it back for the frame.
  `frame::draw_widget` paints one widget the way `Surface::Widget` does,
  focus included.
- Core row windowing for `ListView`, `TreeView`, `DataTable` and
  `TextDisplay`: an `items_window: Option<ItemsWindow>` descriptor field
  (`ItemsWindow { start, total }`, now in `quadraui::behaviour::row_window`)
  plus `scroll_px`, and `UiEvent::RowsRequested { id, start, count }`, sent
  through the new `Interactive::data_requested` hook when navigation or
  scrolling reaches rows the app has not loaded. Unloaded rows paint as
  placeholders. The Python and Node bindings deliver `RowsRequested` with
  the same wire shape as before, now from the core widgets.

### Changed
- macOS `TabBar` rasterisation now goes through the shared
  `primitives::tab_bar::native_surface_paint::paint` and
  `primitives::layout_metrics::pixel_tab_bar_layout_fitting_boundary`
  instead of macOS-only layout/paint code (#2503): `macos::tab_bar::mac_tab_bar_layout`,
  `mac_tab_bar_layout_icons`, `mac_tab_bar_native_layout`, and
  `mac_tab_bar_native_layout_icons` are removed in favour of the new
  `macos::tab_bar::mac_tab_bar_pixel_layout`. This also adopts the shared
  painter's close-button convention on macOS: the close hit region is now
  flush with the tab's trailing edge (`tab_inner_gap + glyph` wide) rather
  than the old bespoke leading-gap box, and a hovered close glyph now
  paints a rounded hover backdrop macOS previously left unpainted.
- GTK's `TabBar` rasteriser (`gtk::tab_bar`) now paints through the shared
  `primitives::tab_bar::native_surface_paint::paint` the same way
  `gtk::toolbar`/`gtk::menu_bar`/`gtk::activity_bar` already do, instead of
  its own Cairo per-tab paint loop; its boundary-tab ellipsis-fit geometry
  (`pixel_tab_bar_layout_fitting_boundary`) moves next to its only other
  callers, `GtkBackend`'s no-paint `tab_bar_layout*`/`resolve_tab_bar_layout*`
  twins, in `gtk::backend` (#2504). `TabFrame::Brackets` framing now paints
  through the shared painter too (`native_surface_paint::paint` gained a
  `chrome: &TabChrome` parameter for this). A handful of small visual
  deltas come with the migration: the active chip, inactive fill and focus
  ring now span the tab's full slot width including `TAB_OUTER_GAP` (up to
  1px wider, adjacent tabs touch); the close/dirty glyph centres inside its
  hit region instead of starting a fixed leading gap after it; the
  close-hover backdrop now covers the whole hit region rather than just the
  glyph's own width plus a small pad; and the label paints in the ambient
  font with the Nerd Font fallback applied, matching every other
  `native_surface_paint`-painted primitive.
- TUI's `TabBar` rasteriser (`tui::tab_bar`) is now a thin surface over a
  shared painter instead of a bespoke copy of tab-bar layout and paint
  (#2505). Its hit geometry comes from the shared
  `backend::tab_bar_hits_from_layout` + `backend::shift_tab_bar_hits`
  helpers — the same pair `TuiBackend::tab_bar_layout_icons`'s no-paint
  twin already uses — rather than hand-built
  `slot_positions`/`close_bounds`/`right_segment_bounds`, and the paint
  loop itself moved into `primitives::tab_bar::cell_paint::paint`, the
  cell-grid counterpart of the `native_surface_paint::paint` that GTK
  already paints through, so both of the primitive's painters live beside
  each other. `tui::draw_tab_bar_icons_with_chrome_and_glyphs` is that
  shared painter (re-exported under its existing name), the three narrower
  `tui::draw_tab_bar*` entry points still fill in TUI's defaults, and the
  cell-measure constants (`TAB_CLOSE_CHAR`, `TAB_CLOSE_COLS`,
  `TAB_SEPARATOR_CHAR`, `TAB_SEPARATOR_COLS`) now live with the primitive
  and are re-exported from `tui::` under the same names. `quadraui/src/tui`
  loses 392 non-test lines.
- The painted and no-paint TUI tab-bar paths now return identical,
  tab-indexed hit vectors (`slot_positions.len() == bar.tabs.len()`,
  indexed by `tab_idx`), which differs from the old hand-rolled vectors
  once tabs scroll or clip — a test pins that shape. Everything else is
  behaviour-preserving: every pre-existing `tui::tab_bar` test, including
  the close-glyph, bracket-framing, icon-reservation and reverse-video
  focus tests, passes unchanged.

  ## Downstream impact

  Additive only. `draw_tab_bar_icons_with_chrome_and_glyphs` keeps its
  name, signature and `tui::` path (now as a re-export of
  `primitives::tab_bar::cell_paint::paint`, which is `pub` +
  `#[doc(hidden)]` so the painter is callable but off the documented
  surface); the four constants keep their `tui::` paths and gain
  `primitives::tab_bar::` ones. No consumer hit:
  `grep -rn 'draw_tab_bar\|TAB_CLOSE_COLS\|TAB_CLOSE_CHAR\|TAB_SEPARATOR'
  ~/src/vimcode/src ~/src/coord-tui/src` finds only comments plus
  vimcode's own `render::tab_bar::TAB_CLOSE_COLS`, and both consumers paint
  through `Backend::draw_tab_bar_icons` rather than these free functions.
  `grep -rn 'slot_positions\|TabBarHits' ~/src/vimcode/src` shows vimcode
  has migrated off `TabBarHits` entirely (only doc-comment mentions
  remain), and the sealed oracle's hit loop
  (`tests/acceptance/ms-11/wide_tab_labels.rs:129`) already filters
  sentinels with `end > start`, so it is index-safe either way.
- `MacBackend::draw_spinner` now paints through the shared
  `primitives::spinner::native_surface_paint::paint` (`self` as the
  `PaintSurface`) instead of its own Core Text draw call, and
  `MacBackend::draw_activity_bar_with_style` constructs its `CgSurface` and
  calls `primitives::activity_bar::native_surface_paint::paint` directly
  rather than through a `macos::activity_bar` wrapper (#2507). The
  macOS-only `macos::activity_bar::draw_activity_bar[_with_style]` and
  `macos::spinner::draw_spinner` free functions are removed — each module
  now carries only its no-paint layout twin; no consumer referenced the
  removed `#[doc(hidden)]` paths (`grep -rn` over
  `~/src/coord-tui/src ~/src/vimcode/src` is clean).
- Windows's `Spinner` rasteriser (`win::spinner`) now paints through the
  shared `primitives::spinner::native_surface_paint::paint` instead of its
  own `FRAMES`/`frame_text`/`draw_spinner` copy; `WinBackend::draw_spinner`
  calls the shared painter directly (`self` is the `PaintSurface`), the
  same shape `WinBackend::draw_progress` already uses (#2508). `win::panel`
  and `win::activity_bar` were already reduced to this shape in an earlier
  pass. No behaviour change: `win::spinner`'s own test suite, rewritten to
  paint through the shared painter, still asserts the same contract
  (layout/hit-test round trip, no-panic paint, accent override, live-theme
  foreground). The now-unused `pub use spinner::draw_spinner` re-export in
  `win::mod` is dropped; it had zero in-tree or downstream (`coord-tui`,
  `vimcode`) callers.
- GTK's `Spinner` rasteriser (`gtk::spinner::draw_spinner`) now paints through
  `primitives::spinner::native_surface_paint::paint` via a `CairoSurface`
  instead of duplicating the glyph-table lookup and glyph+label text-building
  logic that painter already carries (#2509). `gtk_spinner_layout` measures
  the same shared `spinner_text` string instead of rebuilding it from a
  private local frame table. `gtk::activity_bar` and `gtk::panel` already
  delegated their painting to shared primitives; no behavior change.
- `RadioOption` is now `#[non_exhaustive]` (#2512), matching `RadioGroup`
  and `Switch`: build it with `RadioOption::new` plus direct field
  assignment instead of an exhaustive struct literal, so later field
  additions stay additive. The binding wire format gains matching optional
  `hovered`/`pressed` keys on `SwitchDescriptor` and
  `RadioOptionDescriptor`.
- Row presses report their mouse button (#2555). `SelectionCore::press`
  resolves a press on a `DataTable`, `ListView`, `TreeView` or `TreeTable`
  row once for every widget and binding (`RowPress`): left selects, right
  asks for the context menu, and any other button (middle, `X1`/`X2`)
  reports `DataTableEvent::RowClicked`, `ListViewEvent::ItemClicked` or
  `TreeTableEvent::RowClicked` with `button` and `modifiers`.
  `TreeEvent::RowClicked` gains `button`. `ListView` gains
  `ListViewEvent::ContextMenuRequested`, and `ListViewEvent` no longer
  derives `Eq` (it carries a `Point`).
- A `Form`'s `FieldKind::Slider` field now reports its painted track as a
  single `VisibleFormField::item_bounds` entry on every backend, and both
  the shared pixel painter and the TUI painter draw the track into that
  exact rect, so paint and click routing can't drift apart (#2587). On
  the pixel backends the track keeps a fixed natural width
  (`layout_metrics::pixel::FORM_SLIDER_TRACK_WIDTH`) rather than
  stretching with the field's resolved `ControlWidth` — the same tradeoff
  `FieldKind::NumberInput`'s item-bounds-driven control box already
  makes. The TUI painter still stretches with `ControlWidth`, and its
  reported track rect grows with it.
- `DataTable`'s GUI and TUI painters are now each split into `paint_header`/
  `paint_row`/`paint_cell` (GUI) and `draw_header`/`draw_row`/`draw_cell` (TUI)
  helpers, with `paint_row`/`draw_row` taking an optional per-column cell-paint
  hook that a future `TreeTable` can use to override column 0 while every
  other column still renders through the unchanged default cell painter
  (#2602). `DataTablePaintState` is now a type alias of the shared
  `primitives::row_stack::RowPaintState` (the same type `ListPaintState` and
  `TreePaintState` already alias) instead of its own struct; both painters'
  body-row stacking now goes through `row_stack::stack_rows_from` and their
  vertical scrollbar thumbs through `row_stack::vscrollbar_thumb`. The shared
  GUI painter's three entry points collapse into one,
  `native_surface_paint::paint_with_state` — `paint` had no callers and
  `paint_with_glyphs` is subsumed by it; `win::data_table` and
  `macos::data_table` call the single entry point directly. All of this is
  crate-internal (`pub(crate)`), with no behavior change.
- `TreeView`'s GTK/macOS/Windows `native_surface_paint::paint`/
  `paint_with_scroll_px` and TUI `draw_tree`/`draw_tree_with_scroll_px` now
  paint a row's leading indent + disclosure chevron + icon through a
  shared `pub(crate) fn paint_tree_cell` helper (one per backend
  family) instead of each repeating the same cursor/column
  arithmetic inline (#2603). The pixel-backend helper returns the painted
  chevron's hit-testable bounds and the rect left over for the caller's
  own label/badge text; the TUI helper returns the equivalent column
  range. `layout_metrics::tree_layout_inner` (pixel hit-testing) and
  `tui::tree::tui_tree_layout_with_scroll_px` (TUI hit-testing) now call
  the same chevron-boundary formula (`tree::chevron_end_x` /
  `tui::tree::chevron_glyph_end`) the painters use, instead of each
  re-deriving it. Pure refactor — no behavior change; every existing
  `TreeView` test, including inline-rename (`TreeRowEditState`) and badge
  painting, stays green.
- `TreeController`'s selection/navigation state (selected path, scroll
  offset, pixel scroll position, scrollbar drag) now lives in a new
  row-agnostic `compose::tree_nav::TreeNavCore`, driven through a small
  `NavRow` trait (`path`/`indent`/`is_expanded`) that `TreeRow` implements
  (#2604). `TreeNavCore` also exposes a generic Left/Right rule (collapse
  else select parent / expand else select first child) for a future
  TreeTable row controller to reuse; `TreeController` itself keeps its
  existing public API and behavior unchanged — it does not call the new
  Left/Right method, since it has none today.
- `UiEvent` is now `#[non_exhaustive]` (#2777): a downstream `match` on
  `quadraui::UiEvent` must add a wildcard arm (`_ => {}`) to keep compiling.
  Existing variants and construction are unaffected — this only closes off
  adding a new variant (`Backend::poll_events` can grow more event kinds
  going forward) from being a breaking change. Zero hits in `vimcode` or
  `coord-tui`: both already fall through an `other =>`/`_ =>` arm on every
  `UiEvent` match, so neither needs a migration.
- `Key` is now `#[non_exhaustive]` (#2778): a downstream `match` on
  `quadraui::Key` must add a wildcard arm (`_ => {}`) to keep compiling.
  Construction (`Key::Char('x')`, `Key::Named(NamedKey::Enter)`) and
  single-variant destructuring (`if let Key::Char(c) = key`) are
  unaffected. Unlike `UiEvent` (#2777), this one has real downstream hits:
  `vimcode`'s `render::engine_key_from_ui` (`render/key_decode.rs`) and
  `App::handle_dispatch`'s key decode (`app/dispatch.rs`) both match `Key`
  exhaustively over just `Char`/`Named` with no wildcard arm today, so
  they need one added at `vimcode`'s next deliberate `quadraui` version
  bump. `coord-tui`'s key-handling matches were all found to already
  fall through a final `_`/unmatched-key arm, so it needs no migration.
- `MouseButton` is now `#[non_exhaustive]` (#2779): a downstream `match` on
  `quadraui::MouseButton` must add a wildcard arm (`_ => {}`) to keep
  compiling. Construction (`MouseButton::Left`, `MouseButton::Other(3)`) and
  single-variant destructuring (`if let MouseButton::Left = button`) are
  unaffected. Grepping `vimcode` and `coord-tui` found no exhaustive
  `MouseButton` match lacking a wildcard arm already, so neither needs a
  migration.
- `BackendError` is now `#[non_exhaustive]` (#2780): a downstream `match`
  on `quadraui::BackendError` must add a wildcard arm (`_ => {}`) to keep
  compiling. Construction (`BackendError::Unsupported`,
  `BackendError::PlatformFailure { context }`) and single-variant
  destructuring (`if let BackendError::Unsupported = err`) are unaffected.
  `quadraui-binding-core`'s `From<BackendError> for ServiceError` was the
  only in-repo exhaustive match living outside the defining crate (every
  match inside `quadraui/src`/`quadraui/tests` is in-crate and needs no
  change); it now folds any future variant into `ServiceError::Failure`.
  Grepping `vimcode` and `coord-tui` found no exhaustive `BackendError`
  match lacking a wildcard arm already, so neither needs a migration.
- `AppShellEvent` is now `#[non_exhaustive]` (#2781): a downstream `match`
  on `quadraui::compose::app_shell::AppShellEvent` must add a wildcard arm
  (`_ => {}`) to keep compiling. Construction
  (`AppShellEvent::PanelChanged { panel_id }`) and single-variant
  destructuring (`if let AppShellEvent::SidebarHidden = ev`) are
  unaffected. This closes off a future variant (e.g. a new panel-band
  event) from being a breaking change on its own.
  In-repo blast radius: every exhaustive `AppShellEvent` match inside
  `quadraui/src` (non_exhaustive doesn't constrain the defining crate's
  own matches) needs no change; the one exhaustive in-tree match living
  outside the defining crate (`examples/common/shell_app.rs`, a separate
  binary crate) now has a wildcard arm added. Grepping `vimcode` and
  `coord-tui` found every exhaustive `AppShellEvent` match already falls
  through a final wildcard/catch-all arm, so neither needs a migration.
- `FormEvent` is now `#[non_exhaustive]` (#2782): a downstream `match` on
  `quadraui::FormEvent` must add a wildcard arm (`_ => {}`) to keep
  compiling. Construction (`FormEvent::ButtonClicked { id }`) and
  single-variant destructuring (`if let FormEvent::FocusChanged { id } =
  ev`) are unaffected. This closes off a future variant (e.g. a new field
  kind's own event) from being a breaking change on its own.
  In-repo blast radius: every exhaustive `FormEvent` match inside
  `quadraui/src` and `quadraui/tests` needed no change (non_exhaustive
  doesn't constrain the defining crate's own matches). The one exhaustive
  match living outside the defining crate, `quadraui-binding-core`'s
  `wire_schema.rs` coverage guard, now has a wildcard arm plus the same
  `variant_shape_test!` runtime probe
  (`form_event_variants_match_the_schema_tag_list`) that `Key`/`MouseButton`
  established, since that enum's own exhaustive match lives outside the
  defining crate. Grepping `vimcode` and `coord-tui` found every exhaustive
  `FormEvent` match already falls through a final wildcard/catch-all arm,
  so neither needs a migration.
- `MenuEvent` is now `#[non_exhaustive]` (#2783): a downstream `match` on
  `quadraui::compose::menu_system::MenuEvent` must add a wildcard arm
  (`_ => {}`) to keep compiling. Construction (`MenuEvent::Activated(id)`)
  and single-variant destructuring (`if let MenuEvent::Ignored = ev`) are
  unaffected. This closes off a future variant (e.g. a highlight-only
  event distinct from `Consumed`) from being a breaking change on its own.
  In-repo blast radius: `MenuSystem`'s own matches inside
  `quadraui/src/compose/menu_system.rs` needed no change (non_exhaustive
  doesn't constrain the defining crate's own matches). Five exhaustive
  matches living outside the defining crate now have a wildcard arm added:
  `quadraui-binding-core`'s `engine.rs` dispatch, `quadraui-gallery`'s
  `menu_bar.rs` demo, and the TUI examples `menu_bar_app.rs`,
  `shell_menu_demo.rs` and `submenu_app.rs`. Grepping `coord-tui` found no
  `MenuEvent` usage. `vimcode`'s `app/dispatch.rs` has one exhaustive
  `MenuEvent` match with no wildcard arm and needs the same one-line
  migration before it next updates past this release.
- `@quadraui/node` compiles every entry point to `dist/` with generated
  `.d.ts` files (#2801): `@quadraui/node/app`, `/testing` and the JSX
  runtimes load from `node_modules` through `require()` and `import`, the
  app layer is typed from TypeScript instead of `any`, and the root and the
  app layer share one set of error classes. `quadraui-node/scripts/
  pack_smoke.ts` installs the packed tarballs into a clean project and runs
  the hero counter from there (#3079). Nothing is published yet.
- **Breaking:** `CellGrid`'s inherent six-`f32` `layout(viewport_width,
  viewport_height, col_header_height, row_header_width, scrollbar_width,
  scrollbar_height)` is no longer public (#2802). Lay a `CellGrid` out
  through `Primitive::layout` like every other primitive — the header-strip
  and scrollbar sizes now come from the `LayoutCtx` — and read the
  grid-local `CellGridLayout` off the returned
  `CellGridPrimitiveLayout::layout` field:

  ```rust
  // before
  let layout = grid.layout(w, h, col_header_h, row_header_w, sb_w, sb_h);
  // after
  use quadraui::{LayoutCtx, Primitive, Rect};
  let placed = grid.layout(&LayoutCtx::new(line_height, char_width, false), Rect::new(0.0, 0.0, w, h));
  let layout = placed.layout; // what `cells_requested` / `CellGridLayout::hit_test` take
  ```

  `CellGridPrimitiveLayout::hit_test` takes absolute coordinates;
  `CellGridLayout::hit_test` stays grid-local.
- `quadraui_binding_core::DecodeError::code()` returns `"decode_failed"`
  instead of `"borrow"` for the catch-all `DecodeError::Borrow` variant
  (#2805). The Python and Node `DecodeFailedError.code` follow it.
- Widget-contract type erasure (#2818): added `primitive::DynWidget` (a
  type-erased view of any `Interactive` widget, blanket-implemented for
  every `Interactive` implementor) and `DrawsPrimitives::draw_dyn`, and
  `frame::Surface` gained a `Widget { rect, widget: Box<dyn DynWidget> }`
  variant that paints through it. `CellGrid`'s dedicated `Surface::CellGrid`
  variant (and its `FrameZone::CellGrid` twin) are **removed**; CellGrid now
  paints through `Surface::Widget`, and its hit-test zone is
  `FrameZone::Widget { idx, id }` instead. `primitive::PrimitiveLayout` (the
  struct pairing a primitive's absolute paint area with its primitive-local
  layout) is renamed to `primitive::AreaLayout`, freeing that name for the
  new object-safe `PrimitiveLayout` trait `DynWidget::layout` returns.
  `primitive::PaintEnv` no longer carries a `target` field — `DynWidget::paint`
  takes `PaintTarget` as its own parameter instead. `Primitive` gained three
  defaulted methods (`id`, `font_role`, `measure`) and one defaulted
  `capture` method that `DynWidget`'s blanket impl delegates to.
- `UiEvent::Scroll` now routes into the widget contract as
  `RoutedEvent::Wheel`, hit-tested and delivered to the widget under the
  cursor — the wheel counterpart of the existing `MouseDown` /
  `DoubleClick` arms, which left `RoutedEvent::Wheel` unreachable for
  every contract widget (#2825). A widget that ignores the wheel still
  lets the plain `UiEvent::Scroll` reach `AppLogic::handle` unchanged, so
  existing wheel handling is unaffected.
- `SidebarPanel` is on the widget contract (#2827): it implements `Primitive`
  and `Interactive`, reaches a frame as `Surface::Widget`, and decodes through
  `widget_kinds!` as `"sidebar_panel"`. `Primitive::layout` resolves a
  `SidebarPanelLayout` whose panel/header/content rects are absolute and
  whose `toolbar` field is the header's own `ToolbarPrimitiveLayout`
  (header-local item bounds, replacing the old absolute `toolbar_layout`);
  the default header height is one cell on a cell grid and
  `Style::toolbar_height` (floored at the row height) on a pixel surface.
  `Interactive` is pointer-only (`FocusSpec::None`): hover, press and click on
  a header button go through the header `Toolbar`'s own `Interactive` impl
  and arrive as `UiEvent::Toolbar(toolbar_id, ..)`, and an assistive-technology
  `Click` activates the first enabled header button. Breaking:
  `Backend::draw_sidebar_panel_interactive`/`Backend::sidebar_panel_layout`,
  `Surface::SidebarPanel`, `FrameZone::SidebarPanel` (a captured panel now
  reports `FrameZone::Widget`), the inherent `SidebarPanel::layout` and
  `SidebarPanelMeasure`, the `tui`/`gtk`/`macos`/`win` `sidebar_panel`
  rasteriser modules (`draw_sidebar_panel`, `tui_sidebar_panel_layout`,
  `gtk_sidebar_panel_layout`, `mac_sidebar_panel_layout`,
  `win_sidebar_panel_layout`) are removed — paint with
  `DrawsPrimitives::draw_dyn`/`draw_primitive` and hit-test with
  `layout_primitive`. A `SidebarPanel` is no longer a `ScreenLayout` tab stop.
  In `quadraui-binding-core`, the `"sidebar_panel"` layout node's header is
  recorded as a generic `PaintedHit::Widget`, so `PaintedHit::SidebarPanel`
  and the `sidebar_panel_toolbar_button` hit-detail kind are removed from the
  wire; a header-button click still emits the same `Toolbar` event.
- `CommandCenter` is on the widget contract (#2827): it implements
  `Primitive` + `Interactive`, reaches a frame as `Surface::Widget`, and
  decodes as the `"command_center"` `widget_kinds!` kind (the py/node kind
  name is unchanged). `Backend::draw_command_center` /
  `Backend::command_center_layout`, `Surface::CommandCenter`,
  `FrameZone::CommandCenter` and the per-backend `tui`/`gtk`/`macos`/`win`
  `command_center` rasteriser files (with their `#[doc(hidden)]`
  `draw_command_center` / `*_command_center_layout` re-exports) are removed;
  paint through `DrawsPrimitives::draw_dyn` and resolve geometry with
  `DrawsPrimitives::layout_primitive`. A left press on the back arrow,
  forward arrow or search box, `Enter`/`Space` on the focused strip, or an
  assistive-technology `Click` now emits the new
  `UiEvent::CommandCenterActivated { widget, target: CommandCenterTarget }`;
  a press on a disabled arrow is swallowed and one on the bar's padding
  bubbles as a plain `MouseDown`. GTK and Windows now paint the shared
  VS Code-style search box (`primitives::command_center::native_surface_paint`)
  that macOS already used, and on Windows the strip's arrows and search box
  read as client area in a custom title bar through the frame's painted
  sub-regions rather than per-part `register_zone` entries.
  `OwnedContent::CommandCenter` stays as the widget's capture and maps to
  `FrameZone::Widget`.
- `DropOverlay` is a widget-contract primitive (#2827): it implements
  `Primitive` (layout and measure from `DropOverlay::bounds`, the shared
  pixel painter on GTK/macOS/Windows and a cell painter on TUI) and is
  `non_interactive!`. A host paints it with `DrawsPrimitives::draw_dyn` at
  `DropOverlay::bounds()`, or pushes it as a `Surface::Widget` at that
  rect, and registers the new `DROP_OVERLAY_ZONE_ID` zone there to
  attribute the text-free overlay in a frame's inventory.
  `TabGroupController::render` does both while a tab drag is active.
  `Backend::draw_drop_overlay`, `Surface::DropOverlay`,
  `OwnedContent::DropOverlay` and `FrameZone::DropOverlay` are removed,
  along with the per-backend `drop_overlay` rasteriser files.
  `DropOverlay::bounds` now covers both the highlight and the insertion
  bar (widened to `DropOverlay::MIN_BAR_THICKNESS`) rather than whichever
  one is present first, so a pixel backend's clip to that rect never cuts
  the bar off. `OwnedFrame::from_layout` fills `OwnedNode::a11y` from a
  `Surface::Widget`'s own `A11yPrimitive` impl when its content captures
  as `OwnedContent::Opaque`, so a drop overlay still reads as a
  `presentation "Drop overlay"` node.
- `Terminal` is a widget-contract widget (#2827): it implements `Primitive`
  and `Interactive`, reaches a frame only as `Surface::Widget`, and decodes
  through `widget_kinds!` as `"terminal"`. Its layout reserves the scrollbar
  gutter (`TerminalScrollbar::width`, else one cell on TUI and
  `Style::scrollbar_width` on a pixel backend, which replaces the fixed
  8px) before dividing the pane into editor-font cells, so
  `TerminalLayout::hit_test`/`cell_bounds` match what paint drew;
  `TerminalLayout` gains `area` and `scrollbar`. A left press on a cell
  focuses the terminal and emits `TerminalEvent::SelectStart`, a drag
  `SelectExtend`, the release `SelectEnd`, and a wheel notch `Scroll`, all as
  `UiEvent::Terminal`; keys still bubble to the host. The split-pane divider
  is the new `TerminalDivider` primitive. `Backend::draw_terminal`,
  `Backend::terminal_layout`, `Backend::terminal_scrollbar_default_width`,
  `Backend::draw_terminal_divider`, `quadraui::tui::draw_terminal`,
  `quadraui::tui::draw_terminal_divider`, `Surface::Terminal` and
  `FrameZone::Terminal` are removed: paint a terminal with
  `DrawsPrimitives::draw_dyn`/`draw_primitive` (or push a
  `Surface::Widget`) and resolve its geometry with
  `DrawsPrimitives::layout_primitive`. `LayoutCtx` gains
  `editor_line_height`, `PaintSurface` gains `surface_with_editor_font`, and
  `CellSurface` gains `put_grapheme`. In the bindings a click on a
  `"terminal"` leaf now arrives as a `Terminal` `SelectStart` event instead
  of a raw `MouseDown`; the wire shape of the descriptor is unchanged.
- `tui::run`/`tui::run_with`/`tui::shell_runner::run_with_shell` now return
  `Result<(), quadraui::RunError>` instead of `io::Result<()>`/`()` (#2835):
  the shared `RunError` seam (#2834) every backend's `run`/`run_with`
  converges on. A caller's `fn main` that previously ended in
  `quadraui::tui::run(app)` with a `-> std::io::Result<()>` signature
  changes that signature to `-> Result<(), quadraui::RunError>`; a
  `run_with_shell(app, config)` caller that previously ignored the return
  value should now propagate or match it instead, since the call now
  reports the same terminal-setup/teardown failures `run`/`run_with`
  already did instead of silently discarding them.
- `gtk::run`/`gtk::run_with`/`gtk::shell_runner::run_with_shell` now return
  `Result<(), quadraui::RunError>` instead of `std::process::ExitCode`/`()`
  (#2836): the shared `RunError` seam (#2834) every backend's `run`/
  `run_with` converges on. A caller's `fn main` that previously ended in
  `quadraui::gtk::run(app)` with a `-> std::process::ExitCode` signature
  changes that signature to `-> Result<(), quadraui::RunError>` (or, to
  keep `ExitCode` ergonomics, matches on the result and calls
  `RunError::report`); a `run_with_shell(app, config)` caller that
  previously ignored the return value should now propagate or match it
  instead, since the call now reports the same GLib-exit-code/headless-
  smoke failures `run`/`run_with` already did instead of silently
  discarding them.
- `macos::run`/`macos::run_with`/`macos::shell_runner::run_with_shell` now
  return `Result<(), quadraui::RunError>` instead of
  `std::process::ExitCode` (#2837): the shared `RunError` seam (#2834)
  every backend's `run`/`run_with` converges on, mirroring the TUI (#2835)
  and GTK (#2836) migrations. A caller's `fn main` that previously ended
  in `quadraui::macos::run(app)` with a `-> std::process::ExitCode`
  signature changes that signature to `-> Result<(), quadraui::RunError>`
  (or, to keep `ExitCode` ergonomics, matches on the result and calls
  `RunError::report`); a `run_with_shell(app, config)` caller that
  previously ignored the return value should now propagate or match it
  instead.
- `win::run`/`win::run_with`/`win::shell_runner::run_with_shell` now
  return `Result<(), quadraui::RunError>` instead of
  `std::process::ExitCode` (#2838): the shared `RunError` seam (#2834)
  every backend's `run`/`run_with` converges on, completing the TUI
  (#2835), GTK (#2836), and macOS (#2837) migrations. A caller's `fn main`
  that previously ended in `quadraui::win::run(app)` with a `->
  std::process::ExitCode` signature changes that signature to `->
  Result<(), quadraui::RunError>` (or, to keep `ExitCode` ergonomics,
  matches on the result and calls `RunError::report`); a
  `run_with_shell(app, config)` caller that previously ignored the return
  value should now propagate or match it instead. A failed native Win32
  call now arrives as `RunError::Backend(BackendError::PlatformFailure
  { .. })` with the failing call's name and HRESULT message intact,
  instead of being summarized away into a bare exit code; a headless
  `QUADRAUI_WIN_SMOKE_MS` self-check failure arrives as
  `RunError::Code(1)`.
- `ListView`'s `Primitive::paint`/`paint_cells` pilot now sources its
  hover/pressed/scroll/stripe/focus-ring paint inputs from a
  `ListPaintState` read through the `crate::primitive::PaintState` trait
  (#2852) instead of bare `None`/`false` literals. `PaintState` gains a
  new defaulted `focus_ring_visible` method (`false` for every existing
  implementor, non-breaking). `Primitive::layout`'s TUI/pixel-backend
  discriminator now compares a `crate::primitive::Units` value, via
  `LayoutCtx::units`, instead of a bare `line_height <= 1.0`
  check.
- `DataTable`'s `Primitive::layout` impl is re-ported onto `LayoutCtx::units()`
  (#2854): its TUI-vs-pixel-backend discriminator now checks
  `ctx.units() == Units::Cells` instead of the bare `line_height <= 1.0`
  float comparison. `Primitive::paint` already threads the whole
  `DataTablePaintState` (the `RowPaintState` alias that implements
  `crate::primitive::PaintState`) into its pixel painter, so it needed no
  further change. Pure refactor — painted output is unchanged.
- `TreeTable`'s `Primitive::layout` TUI/pixel-backend discriminator now
  compares a `crate::primitive::Units` value, via `LayoutCtx::units`,
  instead of a bare `line_height <= 1.0` check, and its `paint`/
  `paint_cells` pilots source the "no such state" hover input they hand to
  their painters from a `DataTablePaintState` read through the
  `crate::primitive::PaintState` trait instead of an inline `None` literal
  (#2855). Pure refactor — `DataTablePaintState::default()` still reports
  no hover/press, so painted output is unchanged.
- `CellGrid`'s `Primitive::layout` impl is re-ported onto `LayoutCtx::units()`
  (#2856): its TUI-vs-pixel-backend discriminator now checks
  `ctx.units() == Units::Cells` instead of the bare `line_height <= 1.0`
  float comparison. Unlike `ListView`/`TreeView`/`DataTable`, `Primitive::paint`
  has no `crate::primitive::PaintState` to thread through — `CellGrid`'s
  selection, cursor and focus are already persistent fields on the primitive
  itself rather than transient backend-tracked hover/press state, so there is
  nothing for a `PaintState` impl to add. Pure refactor — painted output is
  unchanged.
- `IconGrid`'s `Primitive::layout` TUI/pixel-backend discriminator now
  compares a `crate::primitive::Units` value, via `LayoutCtx::units`,
  instead of a bare `line_height <= 1.0` check, and its `paint` pilot
  sources the "no such state" hover index it hands to
  `native_surface_paint::paint` from a new `IconGridPaintState` (another
  alias of `RowPaintState`) read through the `crate::primitive::PaintState`
  trait instead of an inline `None` literal (#2857). Pure refactor —
  `IconGridPaintState::default()` still reports no hover, so painted
  output is unchanged.
- **Breaking:** `RichTextPopup` carries a `font_role: FontRole` field
  (#2867). It replaces the per-call
  `Backend::draw_rich_text_popup_with_font_role` role request on the
  widget-contract path: `Primitive::font_role` reports it, and
  `Primitive::measure`/`Primitive::layout` measure the body and the link
  hit regions through it, so an editor-role popup is sized in the editor
  font instead of always the chrome font. A consumer with an exhaustive
  `RichTextPopup` literal adds `font_role: FontRole::Chrome` (or
  `Default::default()`) to keep today's metrics; frames deserialized
  without the field also default to `FontRole::Chrome`. `FontRole` itself
  now derives `Default` (`Chrome`), `Serialize` and `Deserialize` so the
  descriptor round-trips.
- **Breaking:** `ContextMenu` gained a `glyphs: ContextMenuGlyphs` field
  (#2873), so the check-mark / submenu-arrow overrides ride the
  descriptor instead of being an extra painter argument. A popup painted
  as a `Surface::Widget` through `Primitive::paint`/`Primitive::paint_cells`
  — which take no glyph argument — now renders the same marks one painted
  through a backend wrapper does. Struct literals add
  `glyphs: Default::default()` (`{}` on the wire, or the key omitted
  entirely, keeps today's default `✓`/`▶`); a caller that passed
  `Some(&glyphs)` to a rasteriser still overrides the descriptor's own
  set.
- A context-menu row whose `detail` carries several styled spans now
  renders every span in its TUI shortcut hint (#2873), matching what the
  pixel backends have always shown; previously only the first span
  reached the cell grid.
- `StatusBar` and `ActivityBar` paint only through the widget contract
  (#2877). Breaking: `Backend::draw_status_bar`,
  `draw_status_bar_interactive`, `draw_status_bar_interactive_scaled`,
  `status_bar_layout`, `draw_activity_bar`, `draw_activity_bar_with_style`
  and `activity_bar_layout` are removed, along with `Surface::StatusBar`,
  `Surface::ActivityBar`, `FrameZone::StatusBar`, `FrameZone::ActivityBar`,
  the free `backend::activity_bar_hits` helper and the per-backend
  `status_bar`/`activity_bar` rasteriser modules (`tui::draw_status_bar`,
  `tui::draw_activity_bar[_with_style]`, `gtk::draw_status_bar`,
  `gtk::MIN_GAP_PX`, `gtk::ACTIVITY_ROW_PX`, `gtk::draw_activity_bar[_with_style]`,
  `macos::mac_status_bar_layout`, `macos::mac_activity_bar_layout`,
  `win::win_status_bar_layout`, `win::MIN_GAP_DIP`, `win::draw_activity_bar`,
  `win::win_activity_bar_layout`, `win::ACTIVITY_ROW_DIP`). Paint with
  `DrawsPrimitives::draw_dyn` (or push `Surface::Widget`) and read geometry
  with `DrawsPrimitives::layout_primitive`; `ActivityBarPrimitiveLayout::row_hits`
  returns the bar-relative `ActivityBarRowHit`s the removed methods returned,
  and `primitives::activity_bar::PIXEL_ROW_HEIGHT` is the pixel row height.
  The per-call font scale has no replacement. A captured bar reports
  `FrameZone::Widget`. A status bar is no longer a `ScreenLayout` tab stop
  (its widget contract takes no keyboard focus).
- `ActivityBar` gains two descriptor fields (#2877): `style: ActivityBarStyle`
  (the active-row fill and icon size the removed `_with_style` method took)
  and `hovered: Option<usize>` (the hovered `visible_items` row). Both default
  under serde; struct literals add `style: Default::default(), hovered: None`.
  `ActivityBar` no longer derives `Eq`. The activity bar's icon glyphs paint at
  `ActivityBarStyle::resolved_icon_size_px` on every pixel backend through the
  new `PaintSurface::surface_with_icon_font`, and the rail paints at its own
  rect's origin.
- A rail's keyboard focus (`ActivityBar::is_keyboard_focused`) is read from
  the frame's painted widgets at `end_frame` (#2877), so key presses still
  redirect to `UiEvent::ActivityBar(_, KeyPressed { .. })` on every backend.
  On Win-GUI a status bar painted in the custom title band needs no zone of its
  own: its painted segments read as client area in `nc_hit_test`.
- `quadraui-binding-core` decodes `"status_bar"` and `"activity_bar"` through
  `WIDGET_KINDS` (#2877); the py/node kind names and wire shapes are unchanged,
  except that `ActivityBarDescriptor` gains optional `style` and `hovered`.
  A status-bar segment now emits `StatusBar(SegmentClicked)` on release over
  the segment it was pressed on, and an activity-bar click may be preceded by
  a `FocusChanged` onto the rail.
- `Toolbar`, `MenuBar` and `ContextMenu` lose their legacy `Backend` path
  (#2877). Breaking: `Backend::draw_toolbar_interactive`,
  `draw_toolbar_with_options`, `draw_toolbar_with_overflow`,
  `toolbar_layout`, `toolbar_layout_with_overflow`, `draw_menu_bar`,
  `draw_menu_bar_with_state`, `menu_bar_layout`, `draw_context_menu`,
  `draw_context_menu_with_state`, `draw_context_menu_with_glyphs`,
  `context_menu_border_inset` and `context_menu_viewport` are removed, as
  are `Surface::Toolbar`/`MenuBar`/`ContextMenu`, `FrameZone::Toolbar`/
  `MenuBar`/`ContextMenu` (a captured bar or popup now reports
  `FrameZone::Widget`) and the per-backend rasteriser modules with their
  free functions (`tui::draw_toolbar*`, `tui::tui_toolbar_layout*`,
  `tui::draw_menu_bar`, `tui::tui_menu_bar_layout`, `tui::draw_context_menu*`,
  `tui::CONTEXT_MENU_BORDER_INSET`, `gtk::draw_toolbar*`,
  `gtk::gtk_toolbar_layout*`, `gtk::draw_menu_bar*`, `gtk::gtk_menu_bar_layout`,
  `gtk::draw_context_menu`, `macos::toolbar`, `macos::menu_bar`,
  `macos::context_menu`, `win::draw_toolbar*`, `win::win_toolbar_layout`,
  `win::draw_menu_bar`, `win::win_menu_bar_layout`, `win::draw_context_menu`).
  Paint the widgets with `DrawsPrimitives::draw_dyn`/`draw_primitive` and
  hit-test with `layout_primitive` — a toolbar's contract layout is
  bar-local, so subtract the bar's origin before `hit_test`; read a popup's
  border reservation off `ContextMenuPrimitiveLayout::border_inset`/
  `viewport`. The native-menu services (`install_menu_bar`, `set_menu`,
  `show_context_menu`, `set_dock_menu`, the `menu_style` family) stay.
  Hover/press tinting of toolbar buttons, menu-bar items and popup rows is
  no longer painted, since the widget contract's paint carries no
  interaction state.
- `toolbar`, `menu_bar` and `context_menu` are `widget_kinds!` kinds (#2877).
- `MenuSystem::render` paints the strip through the widget contract and,
  under the native menu style, installs the bar through
  `Backend::install_menu_bar` instead; `MacBackend::install_menu_bar` skips a
  bar identical to the last one it installed, so a per-frame install does not
  rebuild the `NSMenu` tree (#2877).
- **Breaking:** `Palette` and `Form` reach a frame only through the widget
  contract (#2877). `Backend::draw_palette`, `draw_palette_with_state`,
  `palette_layout`, `draw_form` and `form_layout`, the
  `tui`/`gtk`/`macos`/`win` `palette` and `form` modules (with
  `tui::draw_form`, `tui::tui_form_layout`, `tui::draw_palette`,
  `tui::tui_palette_layout`, `gtk::gtk_palette_layout`,
  `macos::mac_form_layout`, `macos::mac_palette_layout` and every
  per-backend `draw_settings_chrome` free function), and the
  `Surface::Palette`/`Surface::Form` and `FrameZone::Palette`/`FrameZone::Form`
  variants are removed. Push the widget as `Surface::Widget`, paint it with
  `DrawsPrimitives::draw_dyn` (or `draw_primitive` when the host routes its
  own pointer events), and resolve hit geometry with
  `DrawsPrimitives::layout_primitive(rect, &widget).layout`. A captured
  palette or form reports `FrameZone::Widget`. `"palette"` and `"form"` join
  `widget_kinds!`; bindings decode `"palette"` as a generic widget kind, so a
  click on a row now dispatches `Palette(id, SelectionChanged)` rather than a
  raw `MouseDown`.
- The settings-panel chrome painter is one shared painter in
  `compose::sidebar_panel_body` (`paint_settings_chrome` on a pixel surface,
  `paint_settings_chrome_cells` on a cell grid) that every
  `Backend::draw_settings_chrome` forwards to; header and query text sit
  vertically centred in their rows on every pixel backend.
- A `Form`'s `Toolbar` field paints its embedded toolbar through the
  toolbar's widget contract on every pixel backend, and pixel `Form` and
  `Palette` rows pitch off `Backend::line_height` as before.
- `MenuBar::present(backend, rect)` and `MenuBar::presented_layout(backend, rect)`
  show a standalone menu bar the way the backend's menu style asks for
  (#2877): under `ResolvedMenuStyle::Native` (macOS by default) the bar is
  installed as the platform menu bar and the layout is zero-height; otherwise
  it paints through the widget contract. Frame replay, a `Surface::Widget`
  menu bar, `MenuSystem` and the binding layer's `"menu_bar"` all go through
  it, so a frame-tree or py/node menu bar on macOS installs natively again.
- `Primitive::paint_bleed(style)` (default `0.0`) reports how far past its rect
  a primitive paints (#2877); `draw_primitive`/`draw_dyn` widen their clip by
  it. `Palette` and `ContextMenu` report their drop shadow and border stroke,
  so both keep their shadow on GTK, macOS and Win-GUI. Breaking for a
  hand-written `DynWidget` impl, which adds `paint_bleed`.
- `FontRole::ChromeBold` measures (and on GTK/Win paints) chrome text at bold
  weight (#2877). `StatusBar`'s pixel layout measures a bold segment in it, so
  its hit region matches the bold text the painter draws on GTK and Win-GUI.
  Breaking for an exhaustive `match` on `FontRole`.
- `quadraui-binding-core` decodes `"context_menu"` as a `WIDGET_KINDS` layout
  leaf (#2877); `wire.pyi`/`wire.d.ts` gain `ContextMenuDescriptor`.
- The unused TUI `primitives::form::cell_paint::draw_settings_chrome` is
  removed (#2877); `compose::sidebar_panel_body` holds the one settings-chrome
  painter.
- `MacBackend` now wires its `PreprocessBackend::widget_routing_mut`
  override onto the widget-contract routing engine added in #2885,
  forwarding to the `WidgetRoutingState` already carried by its shared
  `BackendCore` — the same pattern `TuiBackend` uses. `GtkBackend`/
  `WinBackend` still keep the trait's `None`-returning default (zero
  behavior change) until each adopts it in its own issue.
- `WinBackend`'s `PreprocessBackend` impl now overrides `widget_routing_mut`
  (#2888), returning its embedded `BackendCore`'s `WidgetRoutingState` instead
  of the trait's `None` default: the widget-contract routing engine's
  hit-test/focus-route/capture/hover-synthesis step in
  `runtime::preprocess_event` is now live for `WinBackend`, matching
  `TuiBackend`.
- `GtkBackend`'s `PreprocessBackend` impl now overrides `widget_routing_mut`
  (#2896), returning its embedded `BackendCore`'s `WidgetRoutingState` instead
  of the trait's `None` default: the widget-contract routing engine's
  hit-test/focus-route/capture/hover-synthesis step in
  `runtime::preprocess_event` is now live for `GtkBackend`, matching
  `TuiBackend`/`MacBackend`/`WinBackend`.
- `quadraui-binding-core`'s `cell_grid` wire extra (#2919): migrated off the
  cached `CellGridController`/`CellGridControllerDescriptor` onto the generic
  `DynWidget`/`WIDGET_KINDS` leaf seam #2904 built for `icon_grid` — a
  `cell_grid` leaf now decodes straight into `quadraui::CellGrid` (no more
  per-id controller cache in `InteractionEngine`) and its navigation/editing/
  virtualisation outcomes arrive as `UiEvent::CellGrid(id, CellGridEvent)`,
  dispatched through the same generic path every other `WIDGET_KINDS` member
  uses rather than a bespoke `dispatch_cell_grid_controller` `EventSink`
  method. `quadraui::primitive::DynWidget` gained `as_any`/the inherent `dyn
  DynWidget::downcast_ref` helper, so a caller that needs a widget-specific
  method the trait doesn't erase (`CellGrid::cells_requested`) can still reach
  it. `InteractionEngine` also gained a generic pointer-capture seam
  (`EventHost::capture_pointer`/`release_pointer`, previously a no-op) and now
  dispatches `UiEvent::FocusChanged` on a `WIDGET_KINDS` click-to-focus, both
  needed for `CellGrid`'s own click-and-drag range selection and usable by any
  future `WIDGET_KINDS` member. `wire_schema.rs` (and the generated
  `wire.pyi`/`wire.d.ts`/`docs/bindings-wire-format.md`) replace
  `CellGridControllerDescriptor` with `CellGridDescriptor`/
  `CellEditStateDescriptor` and add the `CellGridEvent` tagged union a
  `quadraui-py`/`quadraui-node` host now receives instead of the old
  `{"CellGridController": [id, event]}` shape. A paste with no active edit now
  starts a single-cell edit seeded with the whole pasted text (via
  `CellGrid`'s own `RoutedEvent::Text` handling) rather than spreading a
  multi-cell TSV paste across the grid — `CellGridEvent` has no
  `PasteRequested` counterpart to the old `CellGridControllerWireEvent`'s.
- `Primitive::paint_cells` takes `cells: &mut dyn CellSurface` instead of
  a ratatui `Buffer` (#2946), and `PaintTarget::Cells` holds the same
  trait object, so a cell painter reaches the surface's cursor and
  graphics verbs. `quadraui::tui::BufferCellSurface` wraps a bare
  `Buffer` for tests and headless callers; painters that still delegate
  to a ratatui rasteriser reach the buffer through
  `CellSurface::ratatui_buffer`.
- `TreeView`'s `Primitive::layout` reserves a one-column scrollbar on a
  cell grid when the rows overflow, and paints it through `Scrollbar`'s
  own `Primitive` (#2947). `TreeViewPrimitiveLayout` gains `row_pitch`,
  `viewport_rows`, `vscrollbar` and `vscrollbar_layout`; on a cell grid
  its `area` excludes the scrollbar column. `TreeView` now reports its
  `id`, so pixel paint tints the hovered and pressed row from the
  runtime's hover channel.
- `TreeEvent` no longer derives `Eq` (`ContextMenuRequested` carries a
  `Point`).
- `TreeController`'s rename session edits through the shared text editor,
  so it also gains word motion and word delete (Ctrl+Left/Right,
  Ctrl+Backspace/Delete).
- **Breaking:** `TreeTableHit` is `{ Chevron(usize), Table(DataTableHit) }`
  (#2948), so a tree table resolves every zone a `DataTable` does.
  `TreeTableEvent::HeaderClicked` became `SortChanged { col, ascending }`:
  a header click reports the sort it asks for (ascending unless already
  sorted ascending by that column). `TreeTable` gains a `vim_keys` field
  (serde default `false`; `TreeTable::new(table, tree)` builds one) and
  `TreeTableNode` gains `children_pending` and `placeholder`.
- **Breaking:** `TreeTableController`, `TreeTableControllerEvent` and
  `TreeTableNodeData` exist only with a backend feature enabled: the
  controller drives `TreeTable`'s `Interactive` impl, which needs one.
  The controller keeps its public API and still claims only the tree's
  navigation keys, so letters and Ctrl+A reach the app.
- `TreeTable` rows carry their tree level, sibling position and expand
  state to assistive technology (#2948); the cells stay row children.
- `TreeTable` honours `DataTable::striped` (and a caller's striped paint
  state) on every backend; tree rows used to paint unstriped (#2948).
- A tree table's chevron hit bounds are clipped to column 0 on pixel
  backends too, not only on cells (#2948).
- The chat input edits through the shared text-edit core (#2949), like
  every other text widget: word motion and word delete stop at
  punctuation (letters, digits and `_` make a word), `Ctrl+A` selects
  the whole input instead of moving to the line start, `Ctrl+C`/`Ctrl+X`
  copy and cut a selection, and a drag in the input selects. `Ctrl+E` is
  no longer a line-end key; it reaches the app as `KeyPressed`.
- The chat's Send/Stop segment is a `Button` rather than a one-field
  `Form`, and its parts paint through their own widgets' painters, so
  the segment and (on GTK) the transcript rows look slightly different.
- `ChatController::set_transcript_scroll_top` stops following the
  transcript's tail.
- `MessageDialogController`, `FormDialogController` and
  `HelpOverlayController` are thin wrappers over the new widgets (#2950).
  `FormDialogController` no longer embeds a `FormController`: its form
  is laid out, painted and edited through `Form`'s own contract impls.
  The form keeps its vertical scrollbar and keyboard item-focus ring,
  painted through `Scrollbar`'s `Primitive` and the focus-ring chrome;
  `FormDialogLayout` gains `scrollbar` and `line_height`.
- `PathPickerAction` gains `QueryChanged`, `SelectionChanged` and
  `Navigated`, and `DualModePaletteAction` gains `SelectionChanged`; both
  are `#[non_exhaustive]` (#2951). The controllers apply these
  themselves, so `FilePickerController`/`FolderPickerController` still
  only report `Confirmed`/`Cancelled`, but a `match` on their result needs
  a wildcard arm. Ctrl/Cmd-chorded characters are left to the app in all
  three, as before.
- `MenuSystem` is a thin wrapper over `AppMenu` (#2952); its dropdown
  ids are now derived from the bar id (`menu-system-bar:dropdown`,
  `menu-system-bar:submenu-N`).
- `SidebarPanelBody` implements `Primitive` and is `non_interactive`
  (#2953). `render`/`render_with` paint the panel through `draw_dyn`: the
  background and header/search chrome no longer go through
  `Backend::draw_solid_fill`/`Backend::draw_settings_chrome`, and the
  `Search`/`StatusBars` rows paint through `StatusBar`'s own `Primitive`
  inside the panel, so they are no longer separate entries in the
  painted-widget record. Chrome rows stay pitched at the backend's chrome
  line height. New `SidebarPanelBodyPrimitiveLayout`.
- Sidebar form sections handle every press through the form's own
  handling (#2953): number-input steppers step, a slider track press
  sets the value and drags it, where the sidebar used to report only a
  focus change.
- A sidebar tree section can request a context menu for a right-click
  on its empty space (`SidebarSystem::set_empty_space_context_menu`),
  reported with an empty `path`.
- Sidebar tree rows lay out through `TreeView`'s own layout, so on a
  terminal a click on a branch row's title selects it; only the chevron
  cells before the title expand it. Selection-mode navigation keys go
  to the tree's own handling, and Left/Right now fold the selected
  branch or walk to its parent or first child; every other key,
  type-ahead letters included, still reaches the app.
- `PaintedWidget` gains `hover_targets` (#2954); `AppShellEvent`,
  `BottomPanelEvent` and `WorkspaceEvent` now implement `Deserialize`,
  and `PanelDefinition` implements `PartialEq`. `AppShell` no longer
  paints its divider through `Backend::draw_solid_fill`.
- `TabGroupController` is a thin wrapper over `TabGroup` (#2955): it
  paints through the widget contract and routes its `handle_*` calls
  through `TabGroup`'s `Interactive::handle`. Its dividers paint as one
  `SplitTree`, so a stacked divider meeting a side-by-side one draws a
  junction glyph (`├ ┤ ┬ ┴ ┼`). A divider drag places the divider under
  the pointer (the ratio now accounts for the divider's own thickness)
  and clamps ratios to `SplitTree`'s `0.1..=0.9`. A stacked pane is
  never squeezed shorter than its tab strip. A pane's strip scrolls the
  active tab into view on the frame it becomes active.
- A drop zone on a pane less than six units tall splits into its top and
  bottom edges instead of panicking (#2955).
- **Breaking:** `TabGroupEvent` gains `TabDropped` and
  `DividerResized` gains `ratio`; `TabGroupEvent` and
  `TabDropInstruction` derive `Serialize`/`Deserialize`.
  `TabGroupController::layout` returns `GroupLayout` by value. `Pane` and
  `PaneTab` are aliases of `TabGroupPane` / `TabGroupTab` over
  `Box<dyn BackendWidget>`.
- `HelpOverlay` carries the open/close state machine itself (#2957):
  `HelpOverlay::handle_event` resolves a `UiEvent` (keys through
  `handle_key`, now public; any other event is consumed while open and
  ignored while closed), `HelpOverlay::apply` writes a reported
  `HelpOverlayAction` back onto `open`, and `HelpOverlay::toggle_action`
  names the flip. `compose::HelpOverlayController` and the deprecated
  `HelpOverlayEvent` are removed: hold a `HelpOverlay`, set its `help`
  per frame and paint it with `draw_dyn`.
- `TreeViewState`'s multi-selection is a `SelectionCore` (#2957): the
  `anchor`/`selected` fields become one `selection` field, so a tree grows
  a Ctrl/Cmd or Shift selection through the same core `DataTableState`
  uses.
- On TUI a `Canvas` `DrawOp::Rect` whose edges all sit on cell boundaries
  paints solid cells instead of braille dots (#2957): an opaque colour
  blanks each cell to that colour and covers shapes declared before it,
  and a translucent colour blends over each cell's background while
  keeping the glyph and foreground already there, so a scrim dims the
  content under it. `CellSurface::tint_bg` is the cell-grid form of that
  translucent fill. Any other `Rect` still paints braille.
- The shared pixel `MessageList` painter sizes a styled row's glyphs by
  its `MessageRow::scale` (markdown headings) through
  `PaintSurface::surface_draw_text_line`, on GTK, macOS and Windows alike
  (#2957). An underlined span on a scaled row paints without its
  underline.
- `AppShellEvent` is renamed `ShellEvent` and `AppShellLayout` is renamed
  `ShellLayout` (#2958), and `UiEvent::AppShell` is renamed
  `UiEvent::ShellView`. The binding wire key for that event changes from
  `"AppShell"` to `"ShellView"`; the payload shapes, the `app-shell:*` zone
  ids and the `bottom-panel:tabs`/`bp:maximise` widget ids are unchanged.
  `ShellContext::new` takes the frame's bottom-band bounds and hovered
  activity row, and `ShellContext::shell`/`shell_mut` lend the
  `ShellView` itself.
- `EditorPaintOptions` gains `v_scrollbar_w` and `right_reserve_w`, rides on
  the descriptor as `Editor::paint_options`, derives serde, and no longer
  derives `Eq` (#2959). `EditorHit` and `interactive::PointerKind` derive
  serde. The `Editor` wire descriptor gains an optional `paint_options` key.
- The GTK editor paints through the editor's own shared pixel painter
  (#2961), built from GTK's pass structure on `PaintSurface` alone:
  `gtk::draw_editor*` are thin delegates, and `Surface::Widget` editors get
  the full painter (gutter, diagnostics, spell and diagnostic underlines,
  indent guides, colour columns, bracket match, ghost text, secondary
  carets) on every pixel backend. The caret is always visible. GTK output
  is pixel-identical except the wavy diagnostic underline (now line
  segments) and the gutter diagnostic dot (a rounded rect); span
  backgrounds cover the font's line box, and `Style::font_scale` spans
  paint at the editor's own size.
- The macOS and Windows editors paint through the editor's shared pixel
  painter (#2962), so they gain the features GTK already had: diagnostic
  and spell underlines, indent guides, colour columns, bracket match, AI
  ghost text, secondary carets, breakpoint/git gutter columns and the
  diagnostic dot / lightbulb. The block caret is now a translucent cell
  over the glyph (`cursor_normal_alpha`), and Win positions text by
  DirectWrite advances rather than a fixed cell grid.
- `Minimap` gains `scale: MinimapScale` and `sizing: Option<MinimapSizing>`
  (#2963), both `#[serde(default)]`; `Minimap` is not `#[non_exhaustive]`,
  so a struct literal must name them. `MinimapScale` and `MinimapSizing`
  derive serde, and the wire `MinimapDescriptor` gains optional `scale` and
  `sizing` keys.
- The minimap glyph atlas is cached per thread in `primitives::minimap`,
  keyed on the sampled glyph sheet and the tile size, instead of in a field
  on `GtkBackend` and `MacBackend` (#2963).
- Win paints a `MinimapScale::Two` minimap as column blocks rather than
  DirectWrite text runs (#2963): its surface rasterises no glyph sheet.
- `Image` is on the widget contract (#2964): it implements `Primitive`
  (`non_interactive!`), so a `Surface::Widget` image paints through the
  same path as every other contract widget. `Primitive::paint` hands the
  source to `PaintSurface::surface_draw_image`, which now holds each pixel
  backend's decode-and-paint (Win gains the decode cache GTK and macOS
  already had); `Primitive::paint_cells` asks
  `CellSurface::emit_graphics` first — Kitty graphics or the half-block
  mosaic on TUI under `tui-images` — and paints `fallback_text` itself
  when the channel paints nothing. `Primitive::measure` reports the
  fallback text's width by one row on a cell grid and `intrinsic_size` on
  a pixel surface. **Breaking:** `ImageLayout` gains a public `area`
  field, the rect the image was fitted within.
- `editor`, `minimap` and `image` bindings leaves decode through the generic
  widget registry (`widget_kinds!`, binding-core `WIDGET_KINDS`) instead of
  bespoke `ExtraPaint` impls (#2965); their state is gesture-only. A TUI
  image painted with real pixels through the widget contract registers its
  cells as opaque to selection and copy, and the terminal caret's DECSCUSR
  shape is rewritten only when it changes.
- A dragged split divider lands exactly under the pointer (#2968):
  `SplitTreeDivider::ratio_at` inverts the layout over the span minus the
  divider's thickness, and `dispatch_mouse_drag` and the binding layer's
  split drags use it. `DragTarget::SplitDivider` carries the grabbed
  `divider: SplitTreeDivider` in place of `split_index`, `direction`,
  `axis_start` and `axis_size`.
- On a cell grid a `SplitTree` places every divider on the whole cell it
  paints at and lays its sub-trees out against that cell, so a leaf rect
  never covers a divider (#2968); `tui_split_tree_layout` returns these
  rects.
- The bindings' `message_list` extra paints through the widget contract
  (`draw_dyn`) instead of `Backend::draw_message_list`, so GTK hosts get the
  widget's own painter, and its selectable text region counts rows at the
  widget's row pitch. A styled span's TUI underline now carries the span's
  colour as its underline colour.
- `MultiSectionView` section bodies paint through their own widgets on
  every backend (#2971): message-list bodies now paint on macOS, terminal
  bodies paint on every backend instead of being left to the host, and
  form bodies paint their toolbar fields through the form's own painter.
  A tree or list body whose section shows a scrollbar gutter no longer
  paints a second scrollbar of its own (GTK and Windows painted both).
  Pixel backends paint section headers on whole-pixel rows (GTK already
  did). A message with no text measures one header line plus one text
  line on a cell grid, as on a pixel surface.
- **Breaking:** `primitives::layout_metrics::{msv_metrics, msv_layout,
  msv_body_measure}` moved to `primitives::multi_section_view`.
  `HeaderHit` and `AuxHit` derive `Serialize`/`Deserialize`.
- `CellGrid`'s cell painter is written against `CellSurface` and lives with
  the widget (#2972). Its inline editor paints through the text field's row
  painter: a selection inside the edit buffer is reverse video instead of a
  blended tint, and an empty buffer shows its placeholder dimmed with no
  caret block over it.
- Bindings: the `checkbox`, `slider` and `select` layout kinds decode into
  the core widgets through the generic widget seam (`WIDGET_KINDS`)
  instead of binding-only extras. Their wire shapes and events are
  unchanged. A standalone slider press now maps across its painted track
  rather than the whole leaf width.
- A `Form` `Slider` row now also steps ten steps on PageUp/PageDown, the
  same stepping the standalone `Slider` uses.
- Bindings: the `markdown` layout kind decodes into the core `Markdown`
  widget through the generic widget seam (`WIDGET_KINDS`); the `password`
  and `textarea` extras paint the core `PasswordInput`/`TextArea` through
  `draw_dyn`. Wire shapes and events are unchanged.
- `board_layout` is renamed `measured_board_layout`, and
  `multi_section_view::{msv_layout, msv_metrics}` are renamed
  `pixel_msv_layout`/`pixel_msv_metrics` (#2975).
- On GTK a `MessageList` paints every row through the shared per-span
  painter, the same one macOS and Windows use, so markdown heading rows
  no longer scale on GTK (#2975).
- The bindings place a `"canvas"` leaf on the generic widget leaf
  (`WIDGET_KINDS`) instead of the `ExtraPaint` table (#2975): the canvas's
  own `Interactive` resolves its region clicks, double-clicks and hover,
  and a hover over a canvas reports the generic `MouseEntered`/`MouseLeft`
  with `hit: {"kind": "widget_body"}` rather than `"canvas_region"`. Every
  generic leaf now gets the native runtime's hover tracking in the
  bindings: entering a leaf routes it an `Enter` and leaving routes a
  `Leave`, so a `Canvas` reports `RegionHovered` and a `Chart` reports
  `DataPointHovered` from Python and Node as they do natively. As on the
  native runtime, a move that stays within one widget does not reach it.
- Every editable text widget undoes and redoes through one shared history
  (#2978 TE7): `behaviour::text_edit::EditHistory` serves `EditOp::Undo`/
  `EditOp::Redo` for `TextEditor`, `LinesEditState` (`TextInput`) and
  `FlatEditState` (`TextField`, `CommandLine`, the palette query,
  `PasswordInput`, `TextArea`, ...). Ctrl/Cmd+Z undoes and Ctrl/Cmd+Shift+Z
  redoes in every one of them; with nothing to give back the chord stays
  `Ignored`, so an app accelerator still fires. The history survives a
  focus change. **Breaking:** `FlatEditState` and `LinesEditState` gain a
  `history` field and are no longer `Copy`, and neither are
  `DualModePaletteState` and `PathPickerEditState`, which hold one.
- **Breaking:** `form::TextCursor` gains a `history: EditHistory` field so
  a `Form` text row keeps its undo history while it holds focus; code that
  builds a `TextCursor` literal adds `history: EditHistory::default()`.
- `TextInput` paints the caret its own `TextInputState` walked to, not the
  descriptor's `cursor_line`/`cursor_col` (#2978 TE11), so a host that
  never echoes a caret back still sees it where typing lands.
  `TextInputPrimitiveLayout` gains `line_height`, `units` and `relayout`.
- `"text_input"` (`TextInput`) and `"text_field"` (`TextField`) join the
  static `widget_kinds!` table.
- `quadraui-binding-core`: `"text_input"`, `"text_field"`, `"password"` and
  `"textarea"` are generic `LeafDescriptor::Widget` leaves decoded through
  `widget_kinds!` and edited through the core widgets' own `Interactive`
  state; their `ExtraPaint` impls, the binding-side `PasswordInput`/
  `TextArea` wrappers, `extra_as_text_input` and `text_input.rs`
  (`TextEditorCache`, `text_input_key_event`, `text_input_insert_event`,
  `text_input_click_event`, `apply_text_input_edit`, `clamp_cursor`) are
  deleted, along with `InteractionEngine::sync_text_input_carets`.
  `InteractionEngine::paint_with_widget_state(paint)` installs the
  engine's per-widget state for a paint pass, so every generic leaf paints
  from the state its own input handling walked; that state is keyed by the
  widget's own id (else the leaf id). A dialog's or popover's layout
  subtree routes keys and committed text to a focused generic leaf
  through the same dispatch.
- The `"menu_bar"` wire kind decodes to `AppMenu`, the whole application
  menu with its dropdown cascade as popups, instead of the bare `MenuBar`
  strip (#2977, 0.12 rec 12). `AppMenu` and `MenuDef` derive `JsonSchema`
  under the `schema` feature. An `AppMenu` whose `view` is the default is
  uncontrolled: it keeps the view it moves to in the new
  `AppMenuState::view` and paints, opens its popups and handles input
  from it, so a host that never applies `AppMenuEvent::Changed` still has
  a working menu. A host that applies it controls the view as before.
- Binding-core delivers a key a focused generic leaf answers `Ignored`
  after emitting its own report of it (a tab bar's scoped `KeyPressed`)
  once, as that report, and not also as the raw `KeyPressed`.
- `Form`'s widget contract reads its live state (#2977): its layout and
  paint apply the stored `FormState`'s scroll offset, caret and field
  focus, so a wheel notch or a scroll-into-view moves what is painted and
  hit-tested; a host reporting the form focused through
  `PaintState::focus_ring_visible` shows its focused-row highlight. Its
  `Interactive::handle` requests focus for the newly focused field's stop
  (`FocusSpec::Children`'s sub-target) whenever field focus moves, so a
  host knows which child holds focus; moves field focus on a plain Up/Down
  the focused field has no use for, stopping at either end; and captures
  the pointer for a slider drag. `FormDialog`'s Tab hand-off reads the
  form's live field focus, so it follows focus the form tracks itself.
- `TabBar`'s keyboard navigation starts from the descriptor's
  `chrome.focused_index` while its `TabBarState` names no tab (#2977), so
  a host that threads keyboard focus through the descriptor keeps its
  place: Right moves on from that tab and Enter activates it.
- `ListView`, `TreeView`, `DataTable`, `TextDisplay`, `TabBar` and
  `CellGrid` keep their scroll, selection, active tab, expansion and
  navigated scroll in their own `Interactive::State` and resolve it
  uncontrolled by default (#2977): the descriptor's value wins only when it
  changed since the widget last moved, so an app that never echoes a move
  still sees it, and one that does sees its own value. `TreeView`
  collapses a branch it toggled itself by dropping its descendants. Each
  move still emits the widget's existing event. `ListView` handles the
  wheel and its own scrollbar (thumb drag and track paging), reporting
  `ScrollOffsetChanged`. A windowed `ListView`/`DataTable` answers
  Ctrl+A and Shift/Ctrl extension as a plain cursor move, since a selection
  over the whole total would be unbounded.
- **Breaking:** `ListView` and `TreeView` no longer implement `Eq` (their new
  `scroll_px: Option<f32>`), and `TextDisplayState`/`CellGridState` no
  longer implement `Copy` (#2977). Every struct literal of the four row
  widgets needs `items_window` (and `scroll_px` where it exists): add
  `items_window: None` (and `scroll_px: None`) to each.
- A layout-tree `text_display` leaf's selectable text region is now
  registered under the descriptor's own `id` rather than the leaf's
  tree-address id (#2977), so `TextSelectionChanged`/`TextCopied` name the
  display the way they already did for a top-level `text_display`.
- `quadraui-binding-core` drives every widget leaf through the generic
  widget path (#2977): `list`, `tree`, `data_table`, `text_display` and
  `tab_bar` decode to `LeafDescriptor::Widget` (now the only variant) and
  paint, hit-test and route through their core widget, keeping selection,
  scroll, expansion and the active tab in its own state and asking for
  rows through `Interactive::data_requested`. `RenderFrame` and
  `BindingHost` carry one `widgets` map; `draw_bands(backend, widgets,
  hits)` paints it in `WIDGET_KINDS` order (the five kinds first, four
  lines tall for `list`/`tree`/`data_table`, three otherwise).
  `resolve_layout_node(engine, backend, area, node)` resolves container
  state only (split ratio, scroll offset, a tab group's pane, which follows
  its strip's own `TabBarState`) and keeps the widget state of a subtree a
  container hides through `InteractionEngine::keep_widget_states_alive`.
  `widget_state_snapshot(engine, id)` reads a painted widget's
  `StateSummary` (by its leaf or descriptor id) plus a split ratio, and
  `WidgetStateSnapshot` is `{ summary (flattened), ratio }` with the same
  wire shape. `InteractionEngine::activate_tab` activates a painted tab
  bar's tab. A `TabActivated`/`TabClosed`/`RowToggleExpand` the app
  dispatches reaches the painted widget it names through the new
  `Interactive::follow_event` hook, so its uncontrolled state follows, and
  a quadraui-ffi slot decodes through `quadraui::decode_widget` into the
  host's widget map behind the unchanged C ABI. See the bindings'
  changelogs for the py/node-visible event changes.
- `Interactive::follow_event` and `Interactive::settle` (#2977), defaulted
  hooks mirrored on `DynWidget`: an event the host delivered on the app's
  behalf that names the widget (`TabBar` and `TreeView` follow theirs), and
  what a layout resolved recorded into state before paint —
  `DrawsPrimitives::draw_dyn` calls `settle` after laying a widget out and
  lays it out again when it changed state. `TreeView` uses it to scroll a
  selection the app moved into view.
- `ListView`, `TreeView`, `DataTable` and `TabBar` implement
  `Primitive::measure` (row count times the line height; a tab bar's label
  widths, three rows tall), and `TextDisplay::measure` no longer clamps to
  `avail.height` (#2977), so a container sizes them to their content.
- `ListView` and `DataTable` follow a selection the app moves (#2977):
  a new descriptor `selected_idx` outside the viewport scrolls into view
  through `Interactive::settle`, as `TreeView`'s `selected_path` already
  did, unless the app also sets `scroll_offset` that frame (or pins a
  non-zero one from the first frame). The rule is the shared
  `HostLatch::<usize>::follow_selection`, which `TreeView` now uses too, so
  a tree's pinned `scroll_offset` also stands over its app-moved selection.
- Binding-core's completions and rich-text-popup overlays (#2978) route
  pointer input through `Completions`'/`RichTextPopup`'s own
  `Interactive::handle` instead of a hand-written hit test: a click on a
  completion row moves the highlight and a double-click accepts it, a
  wheel over an overflowing rich-text popup scrolls the popup, and neither
  overlay takes focus from the widget it floats over.
- Binding-core's `ScriptedPrimitive<W>` (#2978) implements
  `Primitive` + `Interactive` and decodes as a generic widget leaf:
  `"scripted_widget"` is a kind binding-core registers in core's runtime
  kind registry, its payload carries the registered widget's `id`, and
  `register_scripted_widget(primitive)` registers a `ScriptedPrimitive`
  under its own id. A press on a declared region reaches the script and
  the app (`UiEvent::Canvas`) through the generic widget routing; a
  focused key reaches the script and still travels on to the app.
- One per-widget state store (#2978): `quadraui::WidgetStateStore` gains
  typed host values (`resolve`/`value`/`set`) and a frame sweep
  (`mark_seen`/`keep_alive`/`gc`) and `take`/`insert`; the new
  `quadraui::lend_widget_state(id, state, f)` lends a host-held state to
  the runtime's per-thread store while `f` paints, then hands it back and
  restores whatever the store held for `id`. Binding-core's
  engine keeps every generic widget's state and every host-resolved
  value in it; `InteractionEngine::widget_state()` returns
  `&RefCell<WidgetStateStore>` and the `crate::host` `apply_*`/`resolve_*`
  helpers take that.
- Binding-core's message and form dialogs, completions list and rich-text
  popup (#2978) are one overlay-stack entry kind holding a generic
  widget: each paints through `draw_dyn` with its stored state and is
  routed through its own `Interactive::handle` (a modal dialog with
  every part focused, which claims every pointer, key and text input so
  none reaches the widget beside or beneath it), with raw input
  translated by the now-public `quadraui::compose::routed_event`.
- The binding-core engine asks every generic widget it dispatched an input
  to for `Interactive::data_requested` against a layout re-taken after
  `handle`, and activates its own widget-state store before laying a widget
  out (#2978). This replaces the `CellGrid`-only `CellsRequested` check and
  its downcast; a generic `list`/`tree`/`data_table`/`text_display` leaf
  with an `items_window` emits `RowsRequested` the same way.
- `FormDialog` (#2978) lays its form out as a `ScrolledForm`:
  `FormDialogLayout::form` is a `ScrolledFormLayout`, which carries the
  scrollbar (the `scrollbar` and `line_height` fields are gone). A Tab
  from the last field onto the first button, between buttons, or from
  the first button back onto the last field is left to the host's
  child-stop walk; the dialog keeps only its two wraps (past the last
  button, and back past the first field). `FormDialogState` and
  `FormState` are no longer `Eq`, since `FormState` holds a thumb drag.
- `TabGroupController` paints each pane's tab strip through the `TabBar`
  primitive (`DrawsPrimitives::draw_dyn`) instead of
  `Backend::draw_tab_bar`, and classifies every strip click with the
  painted `TabBarLayout`'s own `hit_test` instead of comparing cached
  `TabBarHits` x-ranges by hand (#2985). `render` still returns the same
  `TabGroupLayout`, `handle_click_event`/`handle_tab_drag_start`/
  `drop_group_rects` still report the same events and geometry, and
  `set_drag_geometry` still primes drag hit-testing without a render
  pass. `PaneDragRect::tab_slots` keeps its `(0.0, 0.0)` scrolled-off
  sentinel convention. `Pane::tab_scroll_offset` is now written from the
  new `TabBarPrimitiveLayout::corrected_scroll_offset` rather than
  `TabBarLayout::resolved_scroll_offset` (which is only clamped, not
  corrected), so a GTK pane with more tabs than fit the strip keeps the
  active tab in view across frames instead of pinning to offset 0.
- `WorkspaceController` and `BottomPanelController` paint their tab
  strips through the same `TabBar` widget contract and classify strip
  clicks with the painted `TabBarLayout`'s own `hit_test`, instead of
  caching `TabBarHits` x-ranges from `Backend::draw_tab_bar` (#2985).
  Both still report the same events for the same clicks — close glyph
  before tab body, `WorkspaceController`'s middle-click still closes
  anywhere on a tab's full span, `BottomPanelController`'s maximise
  segment still toggles — and `WorkspaceController::render` keeps its
  two-pass paint, now driven by
  `TabBarPrimitiveLayout::corrected_scroll_offset`.
- `TabBar`'s widget contract — its `Primitive` and `Interactive` impls,
  `TabBarPrimitiveLayout`, `TabBarState`, and `WidgetAction for
  TabBarEvent` — now compiles with no backend feature enabled, matching
  `CellGrid` (#2985). The impls were already backend-agnostic (their
  TUI-specific branches carry their own `tui` gate), and dropping the
  outer gate is what lets a backend-generic `AppLogic` push a `TabBar`
  through `Surface::Widget` in a feature-free type-check such as
  `cargo check --test acceptance`.
- `quadraui-binding-core` paints all three of its tab-bar paths — the
  fixed `"tab_bar"` render slot, the `LeafDescriptor::TabBar` leaf, and the
  `"tabs"` layout node — through the `TabBar` widget contract instead of a
  `Backend` tab-bar method (#2985). The `"tabs"` node's focused tab now
  reaches the paint as the bar's own `TabBar::chrome` field. `PaintedHit::TabBar`
  carries the same bar-relative `TabBarLayout`, so hit detail, key routing and
  right-segment lookup are unchanged.
- `quadraui-gallery`'s chrome and icon `TabBar` variants, `tab_chrome_demo`
  and `tab_icons_demo` set `TabBar::chrome` / `TabBar::icons` on the
  descriptor and paint through the widget contract, hit-testing clicks with
  `DrawsPrimitives::layout_primitive` instead of
  `Backend::tab_bar_layout_with_chrome` / `tab_bar_layout_icons` (#2985).
  Every pixel caller now sizes tabs with real font measurement
  (`LayoutCtx::text_width`), so a widget-contract strip lays out the same
  tabs at the same spans as the backend's own rasteriser. No in-repo caller
  outside the backends calls a `Backend` tab-bar method any more.
- `quadraui-binding-core` keeps its fixed `"tab_bar"` render slot, its
  `SLOT_TAB_BAR` host arms and its per-kind key/click routing, alongside the
  five other fixed slots (`"button"`, `"text_display"`, `"list"`, `"tree"`,
  `"data_table"`), so the flat wire shape every binding decodes is unchanged
  (#2985). The slot is what records `PaintedHit::TabBar` with the resolved
  `TabBarLayout`, so a binding's click still resolves to a tab index or a
  close glyph; the generic `widgets` map records `PaintedHit::Widget` with a
  painted area and no sub-region detail, so folding the slot in waits on a
  hit seam for `DynWidget` — the binding-core slot collapse (#2977).
- `primitive::LayoutCtx` now carries the calling backend's text measurer and
  is built with `LayoutCtx::new(line_height, char_width, nerd_fonts_enabled)`
  instead of a struct literal (#2991) — **breaking**: the type gains a
  lifetime parameter and a private `measurer` field. `LayoutCtx::text_width`
  measures through `Backend::measure_text` for a given `FontRole` when
  `DrawsPrimitives::draw_primitive`/`draw_dyn` attached one (via the new
  `LayoutCtx::with_measurer`), and falls back to `char_width * chars` for a
  ctx built with no backend in reach. `TabBar`'s `Primitive::layout` sizes
  tab labels, close glyphs and right segments through it, so its shared
  pixel layout now places tabs where each pixel rasteriser paints them
  instead of at a `char_width` approximation that ellipsised labels the
  rasteriser fits. The runtime's own widget pointer routing attaches the
  same measurer before resolving the layout it hit-tests against, so a
  click at a painted tab's centre can no longer activate its neighbour on
  a proportional chrome font.
- `TabBar` carries its active-tab chrome, per-tab icons and close/dirty glyph
  overrides as descriptor fields — `chrome: TabChrome`, `icons:
  Vec<Option<TabIcon>>`, `glyphs: TabBarGlyphs` (#2992) — **breaking**: three
  new fields on a struct consumers build with exhaustive literals (end the
  literal in `..Default::default()`). `TabBar`'s `Primitive` impl honours all
  three, so a chrome, icon or glyph tab strip paints through
  `DrawsPrimitives::draw_primitive`/`draw_dyn` with no
  `Backend::draw_tab_bar_with_chrome`/`draw_tab_bar_icons`/
  `draw_tab_bar_with_chrome_and_glyphs` call; `Primitive::layout` reserves the
  icon columns and the bracket frame those rasterisers reserve, and those
  `Backend` methods keep their signatures and read only their arguments. All
  three fields are optional on the wire (`#[serde(default)]`), and
  `TabBarGlyphs` gains `Serialize`/`Deserialize`, so `TabBar`'s py/node
  descriptor shape is unchanged.
- **Breaking:** `ButtonLayout` gains a required `nerd_fonts_enabled` field
  (#3005), carried from `LayoutCtx` at layout time so `paint_cells` (which
  takes no `LayoutCtx` of its own) still knows whether to paint a Nerd Font
  icon glyph or its ASCII fallback — the same information
  `TabBarPrimitiveLayout::nerd_fonts_enabled` and
  `ActivityBarPrimitiveLayout::nerd_fonts` already carry for the same
  reason. `Button::layout` and every `Backend::{draw_button,
  draw_button_with_state, button_layout}` impl set it to `false`, so code
  that only *reads* a returned `ButtonLayout` is unaffected; code that
  builds one with a struct literal must add the field.
- Hover and press reach every widget's painter through one channel
  (#3024). `Primitive::paint` is now `paint(&self, layout, surface, env:
  &PaintEnv)`, and `PaintEnv` (`#[non_exhaustive]`, built with
  `PaintEnv::new(theme, style)` plus `with_state`/`with_interaction`)
  carries the theme, style and the resolved `InteractionState`, read with
  `hovered`/`pressed`/`hovered_sub`/`pressed_sub`/`is_hovered`/
  `is_pressed`/`child_interaction`. `InteractionState` is keyed by widget
  plus sub-part (`from_targets`, `hovered_target`, `track_painted`), and
  every runner feeds pointer events into a per-thread ambient state
  (`interaction::track_pointer`, `ambient_interaction`,
  `reset_ambient_interaction`). `draw_dyn(.., &())` paints with the
  ambient state; pass an `InteractionState` as the state to pin hover.
  StatusBar, Toolbar, SidebarPanel header, ActivityBar, MenuBar,
  ContextMenu (and MenuSystem dropdowns), Palette rows, Button, Switch,
  RadioGroup and TabBar now tint from it on pixels and cells alike, with
  menu, palette and tab rows gaining hover/press tints on cells. The
  Palette create row has its own sub-part, `Palette::CREATE_ROW`, so
  hovering an item no longer tints it. On macOS, pointer moves and
  releases now go through the shared event pre-processing like every
  other backend, so hover tracks and a press releases there too. The
  binding-core toolbar chrome paints through `draw_dyn`, so its buttons
  are hit-tested by the same ambient state.
- `RoutedEvent` is `#[non_exhaustive]` (#3028). The runtime's per-widget
  `Interactive::State` lives in a per-thread store reached with
  `with_widget_states`, so `draw_dyn` can paint from it;
  `WidgetRoutingState::states` is removed, and a widget's state is dropped
  as soon as an event's `FrameTree` no longer names it. The binding host
  reports sub-target focus: `EventCx::is_focused(Some(sub))` answers for
  the sub-part a generic leaf last requested focus for.
- `ComboBox`'s dropdown opens through `Interactive::popups` (#3028): it
  paints above every widget in the frame, a press on a row commits it, and
  an outside press or Escape cancels the edit, even while the filter
  matches nothing. In the binding host a press on the open list is
  swallowed rather than reaching the leaf it covers. The box itself is one row
  (`measure` no longer adds a row per match); the list is at most
  `MAX_DROPDOWN_ROWS` tall and scrolls to keep the highlight in view.
  `ComboBox::dropdown_id` names the list for drivers.
- `ListViewState` keeps its multi-selection in a `SelectionCore`
  (`state.selection.selected`/`state.selection.anchor`), the engine
  `TreeView` and `DataTable` share (#3029).
- A `Dialog` with a `DialogInput::Toolbar` body paints the toolbar on every
  pixel backend through the widget contract (#3029); it was blank when
  painted with `draw_dyn`.
- `ListView` is a widget (`Primitive` + `Interactive`) on every build,
  including one with no backend feature (#3029).
- The contract `Editor` resolves clicks, carets and selections against the
  glyphs it actually painted (#3030). `EditorLayout::col_at_x` and
  `EditorLayout::x_at_col` take a new `Option<&mut dyn PaintSurface>`
  argument (pass `backend.paint_surface()`) and measure the row through
  that surface's editor-font text verbs with the row's bold, italic and
  scale runs applied — Pango on GTK, Core Text on macOS, DirectWrite on
  Windows — so proportional fonts and wide glyphs (emoji, CJK) land on the
  right column; a click inside a glyph resolves to that glyph's column and
  columns past the end continue one cell each. The measurement runs only
  when asked (a logarithmic number of shapings per click), never per frame.
  `EditorEvent::Pointer` (and the `EditorHit::BufferPos` it carries)
  reports that measured column through the new
  `EventHost::text_surface`/`EventCx::text_surface` hook, which the
  runtime fills with the backend's paint surface. Without a surface — the
  TUI cell grid — columns count display cells: a wide glyph takes two
  cells and a tab runs to the next tab stop. The TUI editor now paints a
  wide glyph across two cells, and `text_util::char_col_to_visual` counts
  each character's display width rather than one cell per character. GTK's
  text verbs measure outside a frame on the last painted frame's Pango
  context instead of panicking.
- The editor's `Style::font_scale` is honoured again by every pixel
  backend (#3037): `TextRunStyle` gains a `scale` field and
  `with_scale(f32)` builder (default 1.0), and every `PaintSurface`
  text-line verb applies it — GTK as a Pango scale attribute, macOS as a
  Core Text font at the scaled size, Win as a DirectWrite font-size range,
  the monospace default as a scaled advance. The shared editor pixel
  painter passes each span's `font_scale` through, grows the line's text
  box to its tallest run, and measures caret, selection, span background
  and underline positions with the run attributes (weight, slant, scale)
  applied. **Breaking:** `PaintSurface::surface_text_x_at_index` and
  `surface_text_index_at_x` take the line's `runs: &[TextRunStyle]` after
  `text`; pass `&[]` for the unstyled advance. The TUI cell painter is
  unchanged: a scaled span still paints one cell per character.
- **Breaking:** `primitives::status_bar::cell_layout` takes the host's
  `&Style` as a third argument, and reads the cell gap from
  `Style::status_bar_cell_gap` (#3037).
- A `ContextMenuController` menu and each of its submenus is as wide as
  its widest row (#3044), measured in the chrome font the way an
  application menu's dropdowns already were, instead of a fixed
  20 line-heights. `ContextMenu`'s `Primitive::measure` reports the same
  width. A narrower menu changes where a submenu pulls out, so captures of
  right-click menus shift.
- A menu level's width counts each row's rendered key equivalent
  (`ContextMenuItem::key_equivalent`), not only its `detail`, so a
  right-aligned shortcut no longer overlaps its label in a right-click
  menu or an application menu's dropdown.
- Both path pickers share one walk (`walk_entries` + `WalkOptions`) and
  one set of builders (`with_id`, `with_show_hidden`,
  `with_extra_file_names`, `with_ignore_dirs`, `with_max_depth`) (#3047).
  Enter with nothing to confirm is now `Handled::Consumed` for both
  kinds (the file picker used to report `Ignored`).
- `DualModePalette` gains `vim_keys` / `with_vim_keys` (default off): an
  unmodified `j`/`k` in List mode now types into the query unless the
  host opts in (#3047). The pickers and `DualModePalette` share one
  Escape/Enter/`j`/`k` prelude.
- A `ClipboardPaste` into a `DualModePalette` in List mode now types into
  the query and reports `QueryChanged`, the way `j`/`k` do; it used to be
  ignored outside Input mode (#3047).
- `StatusBarOverflow` is renamed `CellOverflow` and moves to `quadraui::style`
  (re-exported as `quadraui::CellOverflow`), now that `ListView` shares the
  same cell overflow policy (#3066). `Style::status_bar_cell_overflow` and
  its wire spelling are unchanged.
- Breaking: `PaintedWidget` gains a required `paint_state` field, and
  `ListView` a required `striped` field, so struct literals of either need
  the new field (#3068).
- `UiEvent::DoubleClick` carries the `button` that was double-clicked, and
  `CanvasEvent::RegionDoubleClicked` carries it too (#3074). The shared
  `DoubleClickDetector` folds only left presses, so two quick right-clicks
  on a row are two `ContextMenuRequested`s rather than a double-click on
  every backend. A double-click a widget ignores reaches it again as a
  plain press (`DynWidget::handle`, via the new
  `RoutedEvent::double_click_as_press`), so two quick clicks on a `Button`
  activate it twice, live and in every driver.
- The README's first screen now leads with a one-line pitch, the hero
  counter rendered by all four backends, the same counter in Python,
  TypeScript (JSX) and Rust, and install lines for all three (#3075). The
  images come from `scripts/capture_hero.sh`, which paints the counter
  through each backend's headless test driver. The README's custom-widget
  sample is now compiled and painted by `quadraui/tests/readme_own_widget.rs`.
- **Breaking (bindings):** the Python and Node `Tree` row-click callback is
  `on_click(path, button)` / `onClick(path, button)`, matching `List` and
  `Table`'s `on_click(idx, button)`, so an app can tell a middle or
  back/forward press from a left one; `on_row_click` / `onRowClick` is
  gone (#3080).
- A `FocusChanged` pushed into a binding app (a test harness's
  `focus(id)`) moves keyboard focus to that widget, so the keys that
  follow reach it; on a form, its first field (#3080).
- The TUI focus ring no longer covers a focused control's content (#3108).
  It draws only in blank cells, stepping around a row of text, and a
  one-row control is underlined instead. A `Button` rings its `[ Label ]` at
  its natural width rather than its whole layout cell (`ButtonLayout`
  gains `label_rect`), and a focused button's brackets take the accent
  colour. A `Form` shows its own focused-row highlight with no host ring.
  `TextDisplay` is no longer a Tab stop unless it shows a scrollbar
  (`show_scrollbar`). A Rust app routing widgets through
  `AppLogic::frame_tree` alone now shows the ring on the widget a click
  focused, and `ScreenLayout::draw` tells each widget whether it holds
  focus (`PaintState::focus_ring_visible`), the same as the Python and Node
  hosts, so focus renders identically in all three languages.

### Deprecated
- `frame::FrameHitMap`/`frame::FrameZone` (#2889): superseded by
  `crate::frame_tree::FrameTree` (via `ScreenLayout::into_frame_tree`/
  `AppLogic::frame_tree`) for `Surface::Widget` click/hit-test routing;
  every other `Surface` variant's hit-testing moves to the app recomputing
  its own rects, the way `examples/common/frame_demo.rs` now does.
  `ScreenLayout::hit_map`/`OwnedFrame::hit_map` are deprecated too — their
  only in-tree consumer (`examples/common/hit_map_recover_demo.rs` and its
  `tui_hit_map_recover`/`gtk_hit_map_recover` runners) is removed.
  `ScreenLayout::draw`/`OwnedFrame::draw` still compile and still return a
  `FrameHitMap` for now (both carry a scoped `#[allow(deprecated)]`); this
  is PR 1 of the two-PR protocol — removal (PR 2) waits on vimcode's own
  migration off `FrameHitMap`/`FrameZone`.
- `AppLogic::tab_stops` is deprecated in favor of `AppLogic::extra_tab_stops`
  — identical shape and contract, just renamed to sit alongside
  `AppLogic::frame_tree`'s own tab stops rather than being the one true
  list. The shared runner still reads and cycles both, concatenated, so an
  existing override keeps working unchanged.

### Removed
- `Backend::draw_switch_with_state`/`Backend::draw_radio_group_with_state`
  (#2512): superseded by `Backend::draw_switch`/`Backend::draw_radio_group`
  now that `Switch`/`RadioOption` carry their own `hovered`/`pressed`
  fields — set those on the descriptor and call the plain method, which is
  exactly what the removed methods' default bodies did. Neither method had
  a caller in this repo or in any published consumer.
- `Panel`/`PanelAction` (#2229): use [`SidebarPanel`] with a [`Toolbar`]
  header instead — a `Label` title, a `Spacer`, then right-aligned
  `Action` buttons reproduce the same title-bar-plus-actions shape. PR 2
  of issue #2229's two-PR deprecation protocol: deletes the deprecated
  shim entirely now that every backend already paints chrome through
  `SidebarPanel` + `Toolbar` and the crate is past the 0.10.0 bump
  deprecation was gated on. Removed: `Panel`/`PanelAction` themselves,
  `Backend::draw_panel`/`Backend::panel_layout`, `frame.rs`'s
  `Surface`/`OwnedContent::Panel` variants, the four per-backend
  `tui`/`gtk`/`macos`/`win` `panel` rasteriser modules, the
  `quadraui-binding-core` `"panel"` wire/layout node
  (`LayoutPanel`/`LayoutPanelNode`), and the dedicated `Panel`
  examples/gallery demo.
- Removed the bespoke Cairo+Pango `DataTable` rasteriser from
  `quadraui::gtk` (`draw_data_table`, `draw_data_table_with_glyphs`,
  `draw_data_table_with_state`, `gtk_data_table_layout`) (#2849):
  `GtkBackend::draw_data_table`/`draw_data_table_with_glyphs`/
  `draw_data_table_with_state` now forward to the same shared
  `primitives::data_table::native_surface_paint` pixel painter every other
  GUI backend's `TreeTable` already uses, dropping GTK's data-table
  scrollbar idle-fade (it never fades on `ListView`/`TreeView`/`TreeTable`
  either).
- **Breaking:** the group-B widgets' bespoke `Backend` methods and
  `frame::Surface` variants are gone (#2876); every one of them now paints
  through the widget contract (`DrawsPrimitives::draw_primitive` /
  `draw_dyn`, or `Surface::Widget` from a `ScreenLayout`). Removed from
  `Backend`: `draw_text_display`/`text_display_layout`,
  `draw_text_input`/`text_input_layout`,
  `draw_text_field`/`text_field_layout`,
  `draw_command_line`/`draw_command_line_selection`/`command_line_layout`,
  `draw_completions`, `draw_dialog`, `draw_float`, `draw_tooltip`/
  `draw_tooltip_with_chrome`, `draw_rich_text_popup`/
  `draw_rich_text_popup_with_font_role`,
  `draw_toast_overlay`/`toast_stack_layout`, `draw_number_input`,
  `draw_combo_box` and `draw_date_picker`; removed from `frame::Surface`:
  `TextDisplay`, `TextInput`, `TextField`, `CommandLine`, `Completions`,
  `Dialog`, `Float`, `Tooltip`, `RichTextPopup` and `Toast`. The per-backend
  TUI wrapper modules behind them are deleted too. A host that called one of
  these calls `backend.draw_dyn(rect, &widget, &state)` (or
  `draw_primitive`) instead, and reads the resolved layout back off the
  return value; `Tooltip::chrome` and `RichTextPopup::font_role` carry what
  the `_with_chrome`/`_with_font_role` variants took as arguments. A host
  that relied on a deleted method registering a frame zone registers it
  itself with `Backend::register_zone`, as `TabGroupController::render`
  does.
- The macOS toast entrance slide is gone with
  `MacBackend::draw_toast_overlay` (#2876): a toast now paints at the
  resting position its own `ToastStackLayout` reports on the first frame it
  is shown, matching GTK, Windows and TUI. The animation hook the slide used
  (`primitives::toast::native_surface_paint::paint_with_x_offset`) is still
  there for a backend that wants to re-introduce it behind the contract.
- `ModalStack::Focusable` is removed (#2910): `ModalStack::push_with_focusable`/
  `ModalStack::push_float`'s internals take a plain `bool` again instead
  of the `Focusable::Yes`/`Focusable::No` enum; `ModalEntry::focusable`
  is unchanged (it was always `bool`). `ModalStack::push_focusable`
  (deprecated since 0.9.0, removal target "not before a 0.10.0 bump" per
  #2178) is also removed now that the crate is past 0.10.0 — use
  `push_with_focusable` directly.
- `FocusManager`, `AppLogic::tab_stops` (deprecated since 0.12.0, see #2909)
  and `compose::FocusRing`/`compose::focus_ring` are removed (#2911), now
  that `FocusTree` (#2908-#2910) is the one focus surface every backend and
  in-tree consumer drives. `Backend::focus_manager` is replaced by
  `Backend::focus_tree`, returning a `&FocusTree`; `Backend::set_focus`
  keeps its existing signature, now backed by `FocusTree` internally. Every
  in-tree override of the deleted `AppLogic::tab_stops` (the TUI/GTK focus
  and form-groups examples, the gallery's Focus/Form demos, and
  `quadraui-binding-core`/`quadraui-node`/`quadraui-py`'s own `AppLogic`
  wrappers) is migrated to `AppLogic::extra_tab_stops`.
- Removed `compose::CellGridController`/`CellGridControllerEvent` (#2920):
  `CellGrid`'s own `Interactive` impl (#2918) now covers everything the
  controller did, so the two-path coexistence that landed alongside it
  ends here. `CellGrid` gains `CellGrid::new(id)` and is now
  `#[non_exhaustive]` — a struct-literal construction from outside this
  crate (every field but `id` was previously settable that way) no
  longer compiles; build one with `CellGrid::new(id)` and set the fields
  you need on the result instead. `examples/common/cell_grid_demo.rs`
  drives `CellGrid` directly through `Interactive` via its own hand-rolled,
  per-band dispatch (mirroring `data_table_app.rs`'s existing pattern)
  rather than a bespoke controller.
- `primitives::layout_metrics::pixel_tree_table_layout` (#2948): the
  pixel tree-table resolver lives with the widget now; GUI backends reach
  it through `tree_table::native_surface_paint::pixel_tree_table_layout`
  and contract callers through `TreeTable`'s `Primitive::layout`.
- `SidebarSystem` and `SidebarEvent` are removed (#2957); host the
  `Sidebar` widget directly. `Sidebar::from_defs` builds it from
  `SidebarSectionDef`s, `Sidebar::set_rows` keeps a row's rename session
  across rebuilt rows, and `start_editing`/`cancel_editing`/`is_editing`,
  `reveal`/`reveal_in` and `toggle_expand_selected` move onto the widget.
  A host that drives it with raw `UiEvent`s holds a `SidebarState` and
  calls `Sidebar::handle_event` (or `handle_event_in` with a
  `LayoutCtx`), which answers every `SidebarAction` the event produced
  for the host to `apply`; paint it with `draw_dyn`. The former
  accessors and setters are the widget's public fields (`active_section`,
  `navigation_mode`, `scroll_mode`, `panel_scroll`, `allow_collapse`,
  `has_focus`, and each `SidebarSection`'s `collapsed`, `visible`,
  `badge`, `empty_space_context_menu` and `form_focused`), with
  `tree`/`tree_mut`/`form`/`form_mut` for the bodies. The
  `compose::sidebar_system` module is now `compose::sidebar`.
- The crate-private `compose::divider_drag` module and the
  `primitives::tab_bar::draw_tab_strip` helper, both without callers now
  that `TabGroup` drags and paints through its `SplitTree` and `TabBar`
  children (#2955).
- **Breaking:** `TabGroupController`, its `TabGroupLayout` and
  `PaneDragRect`, and the `Pane` / `PaneTab` aliases are removed (#2957).
  Host a `TabGroup` directly: paint it as a widget, register it in the
  app's `FrameTree`, and write each `UiEvent::TabGroup` intent back with
  `TabGroup::apply`; the layout's `content_bounds` are where each pane's
  body paints. Pane keyboard focus is the runtime's (one stop per pane),
  and a host that needs its own notion of a "current pane" tracks
  `PaneFocused` itself.
- **Breaking:** `WorkspaceController` and its `WorkspaceLayout` are
  removed (#2957). `Workspace` is the model: `open`, `open_preview`,
  `close`, `activate`, `activate_index`, `reorder`, `cycle`, `promote`,
  `set_label` and `set_dirty` move onto it unchanged, and
  `Workspace::apply` writes back the `UiEvent::Workspace` intents its
  routed strip reports (an `Activated` intent never promotes; a click on
  the preview tab reports `Promoted` separately). A host binds
  `Ctrl+Tab`-style cycling app-wide with `Workspace::cycle_delta` +
  `Workspace::cycle`.
- The tree-family legacy paint path is removed (#2957): the `Backend` methods
  `draw_tree`, `draw_tree_with_state`, `tree_layout`, `tree_vscrollbar`,
  `tree_paints_own_scrollbar`, `tree_scroll_row_height`, `draw_tree_table`,
  `tree_table_layout`, `draw_settings_chrome` and `draw_solid_fill`; the
  per-backend `tui`/`gtk`/`macos`/`win` `tree.rs` rasteriser files and
  `tui/solid_fill.rs` (with their `tui::draw_tree`, `tui::draw_tree_table`,
  `tui::draw_solid_fill`, `gtk::draw_tree`, `macos::draw_tree`,
  `win::draw_tree` and `*_tree_layout` re-exports); `Surface::Tree`,
  `FrameZone::Tree` and `ScreenLayout::tree_frame` (a captured
  `OwnedContent::Tree` now maps to `FrameZone::Widget`); `compose::
  TreeController`, `TreeControllerEvent`, `TreeNavKey`,
  `classify_tree_nav_key` and `TreeHoverTracker`. Paint a `TreeView` or
  `TreeTable` with `DrawsPrimitives::draw_dyn`/`draw_primitive`, read its
  geometry with `layout_primitive`, drive it through its `Interactive`
  (or `behaviour::nav::TreeNavCore` for bare path arithmetic), and paint a
  plain colour block with a `Canvas` `DrawOp::Rect`. The settings chrome
  paints through `compose::sidebar_panel_body::paint_settings_chrome`/
  `paint_settings_chrome_cells`. `layout_metrics::tree_layout`/
  `tree_layout_measured` are renamed `pixel_tree_layout`/
  `pixel_tree_layout_measured`.
- `compose::ChatController`, `ChatControllerAction` and the deprecated
  `ChatControllerEvent` are removed, and `compose::chat_controller` is
  renamed `compose::chat` (#2957). Own a `Chat` descriptor instead: paint
  it with `Surface::Widget`/`draw_dyn`, register it in
  `AppLogic::frame_tree` (the runtime keeps its `ChatState`), and apply
  every `UiEvent::Chat` with `Chat::apply`. `Chat::clear_input`,
  `Chat::toggle_turn_collapsed` and `Chat::set_turn_summary` replace the
  controller's helpers.
- `compose::DualModePaletteController` and the deprecated
  `DualModePaletteEvent` are removed (#2957). Own a `DualModePalette`,
  route it through `AppLogic::frame_tree`, and store each
  `UiEvent::DualModePalette` with `DualModePalette::apply`
  (`set_items`, `with_mode` and `with_vim_keys` cover the controller's
  setters).
- `MessageDialogController`, `MessageDialogEvent`, `FormDialogController`
  and `FormDialogEvent` are removed (#2957). Own a `MessageDialog` or
  `FormDialog` and its `*State`: on the runtime's routing engine push it
  as a `Surface::Widget` over the viewport and register it in
  `AppLogic::frame_tree`; a host that reads raw `UiEvent`s paints it with
  `draw_dyn` over `backend.viewport().rect()` (`FormDialog::painted(&state)`
  for the form dialog) and resolves each event with `handle_event(&mut
  state, &event, backend)`. The binding-core interaction engine's
  `open_form_dialog` takes a `FormDialog`, and `form_dialog_mut` returns
  one.
- `compose::MenuSystem` and its `MenuEvent` are removed (#2957). Own an
  `AppMenu` (`AppMenu::new(id, menus)`) and an `AppMenuState`: a host on
  the runtime's routing engine registers it in `AppLogic::frame_tree`
  and applies each `UiEvent::AppMenu` with `AppMenu::apply`; a host that
  reads raw `UiEvent`s calls `AppMenu::render(backend, bar_rect)` and
  `AppMenu::handle_ui_event(&mut state, &event, backend, bar_rect)`,
  which applies every view change itself and answers
  `Handled::Event(AppMenuEvent::Activated(id))` for an activation,
  `Handled::Event(AppMenuEvent::Changed(_))`/`Consumed` for a redraw and
  `Ignored` for an event that is not the menu's. `set_menus`, `dismiss`
  (close and leave the modal stack) and the public `typeahead` field
  replace the wrapper's `set_menus`, `close` and `set_typeahead`;
  `gtk::MenuOverlay::connect` takes the menu and its state as two shared
  cells.
- The `AppShell` and `BottomPanelController` owners are removed (#2958),
  along with `BottomPanelLayout`. Use the `ShellView` and `BottomPanel`
  descriptors directly. `ShellView` now carries every `AppShell` builder,
  accessor and mutator (`with_status_bar`, `show_panel`,
  `toggle_sidebar`, `add_panel`, `activity_select_next`, ...). Its
  gesture state is a `ShellViewState` the host keeps beside it:
  `AppShell::render(backend, area)` becomes
  `ShellView::render(&state, backend, area)`,
  `AppShell::handle(event, backend, area)` becomes
  `ShellView::handle_event(&mut state, event, backend, area)`,
  `AppShell::layout(area, line_height)` becomes
  `ShellView::shell_layout(area, line_height)`, and
  `AppShell::bottom_band_bounds()` becomes
  `ShellView::bottom_band_bounds(area, line_height, style)` /
  `bottom_band_bounds_for(backend, area)`. A plain
  `draw_dyn(area, &shell, &())` also paints the shell and publishes its
  `app-shell:*` chrome zones. `AppShell::hovered_activity_idx` is
  `ShellViewState::activity.hovered_idx`, and `ShellContext` exposes it
  as `hovered_activity_idx()`. A bottom panel is now a `BottomPanel`
  (`BottomPanel::from_config`) with a `BottomPanelState`:
  `BottomPanel::click(&mut state, &layout, position)` resolves a click
  against the `BottomPanelPrimitiveLayout` that `draw_dyn` returns, and
  `BottomPanel::apply` applies what it reports. `close_tab`,
  `activate_tab` and `toggle_maximised` move onto `BottomPanel`.
- `primitives::layout_metrics::pixel_minimap_layout_scaled` (#2963); use
  `Minimap::pixel_layout`.
- `Editor`, `Minimap` and `Image` paint only through the widget contract
  (#2965). Breaking: `Backend::draw_editor`, `set_editor_v_scrollbar_width`,
  `editor_v_scrollbar_width`, `set_editor_right_reserve_w`,
  `editor_right_reserve_w`, `editor_layout`, `editor_col_at_x`,
  `draw_minimap`, `minimap_layout`, `minimap_scale`, `set_minimap_scale`,
  `minimap_sizing`, `set_minimap_sizing` and `draw_image` are removed, along
  with `EditorPaintResult`, `MinimapPaintResult`, `Surface::Editor`,
  `Surface::Minimap`, `Surface::Image`, `FrameZone::Editor`,
  `FrameZone::Minimap`, `FrameZone::Image` and the per-backend
  editor/minimap/image rasteriser modules and their re-exports
  (`tui::draw_editor[_with_reserve]`, `tui::EditorPaintResult`,
  `tui::draw_minimap[_with_scale|_with_sizing]`,
  `tui::tui_minimap_layout[_with_sizing]`, `tui::COLS_PER_CELL`,
  `tui::LINES_PER_ROW`, `tui::draw_image`, `gtk::draw_editor`,
  `gtk::editor_col_at_x`, `gtk::draw_minimap`, `gtk::gtk_minimap_layout`,
  `gtk::draw_image`, `macos::editor`, `macos::minimap`, `macos::image`,
  `macos::draw_editor`, `macos::mac_minimap_layout`, `win::draw_editor`,
  `win::draw_minimap`, `win::win_minimap_layout`, `win::draw_image`). Paint
  with `DrawsPrimitives::draw_primitive`/`draw_dyn` (or push
  `Surface::Widget`) and read geometry with
  `DrawsPrimitives::layout_primitive`. The editor's scrollbar width and
  right reserve ride on `Editor::paint_options`, the minimap's scale and
  sizing on `Minimap::scale`/`Minimap::sizing`, and a bar or underline
  caret reaches the terminal through `CellSurface::set_cursor`. Click
  columns resolve monospace (`EditorLayout::col_at_x`). A captured editor,
  minimap or image reports `FrameZone::Widget`; a minimap is no longer a
  `ScreenLayout` tab stop (its widget contract takes no keyboard focus).
- `ColumnWidth::Fixed` (#3039). Use `ColumnWidth::Native` for a width in
  each backend's own unit, or `FixedCells`/`FixedPx`.
- `layout_metrics::pixel_chart_layout` is removed (#2967); call
  `Chart::layout_in(rect, char_width, line_height)`, the one pixel chart
  layout entry point every backend uses.
- `TextFieldAction::Copied`, `CommandLineAction::Copied` and
  `TextInputAction::Copied`: a copy now reaches the host as
  `UiEvent::TextCopied` emitted directly, the channel the `Palette` query
  already used.
- `TextFieldState`, `CommandLineState` and `PaletteState` are now aliases
  of `behaviour::text_edit::FlatEditState` (which adds a `dragging` flag),
  and `TextInputState` of `behaviour::text_edit::LinesEditState`.
- The group-F legacy paint path is removed (#2975): the `Backend` methods
  `draw_multi_section_view`, `msv_layout`, `msv_metrics`, `draw_chart`,
  `chart_layout`, `draw_canvas`, `canvas_layout`, `draw_split`,
  `split_layout`, `draw_split_tree`, `split_tree_layout`, `draw_board`,
  `board_layout`, `draw_pipeline_view`, `pipeline_view_layout`,
  `draw_diff_view`, `diff_view_layout`, `draw_message_list`,
  `draw_data_table`, `draw_data_table_with_state`,
  `draw_data_table_with_glyphs` and `data_table_layout`; the per-backend
  `tui`/`gtk`/`macos`/`win` wrapper files for those widgets (with their
  `tui::draw_*`/`tui_*_layout`, `gtk_*_layout`, `mac_*_layout`,
  `win_*_layout`, `gtk::scroll_view` and `win::scroll_view` re-exports);
  and the `Surface`/`FrameZone` variants `MultiSectionView`, `Split`,
  `SplitTree`, `DataTable`, `Chart`, `Canvas`, `Board`, `DiffView`,
  `MessageList` and `PipelineView` (a captured `OwnedContent` of each now
  maps to `FrameZone::Widget`). Paint these widgets with
  `DrawsPrimitives::draw_dyn`/`draw_primitive`, read their geometry with
  `layout_primitive`, and push them as `Surface::Widget`. A chart's hover
  and crosshair are the descriptor's `hovered_point`/`crosshair_x`; a data
  table's hovered row, stripe and pixel scroll are a `DataTablePaintState`
  passed to `draw_dyn`, and its sort glyphs are `DataTable::glyphs`.
  `ScrollView`'s painters are `primitives::scroll_view::{paint_clipped,
  draw_scrollbar_for}`.
- `SidebarSystem::set_backend_info` drops its unused `MsvLayoutMetrics`
  argument.
- `Backend::draw_find_replace`, the `tui::draw_find_replace` rasteriser
  and the `Surface::FindReplace`/`FrameZone::FindReplace` variants are
  removed (#2975); a captured `OwnedContent::FindReplace` maps to
  `FrameZone::Widget`. Paint a `FindReplacePanel` with
  `DrawsPrimitives::draw_dyn` in the box
  `FindReplacePanel::anchored_rect` places, and push it as
  `Surface::Widget`.
- `quadraui::flex` (`FlexLayout`, `pack_1d` and the re-exported `taffy`
  styles), the `layout` Cargo feature and the `taffy` dependency (#2976).
  `ShellView`, `Form` and `Toolbar` pack their items with the same
  arithmetic they used without the feature, so their geometry is
  unchanged. Use `quadraui::layout::stack` (stacked rows/columns) or
  `quadraui::layout::resolve_grid_tracks` (2D grids) instead.
- From `quadraui-binding-core` (#2977): the `extra_paint` module (its
  generic-kind table and runtime registration live on as `widget_kinds`:
  `WIDGET_KINDS`, `widget_leaf_kinds`, `register_widget_kind`,
  `register_widget_kind_with_schema`), the `ExtraPaint` trait,
  `extra_as`, `EXTRA_PRIMITIVE_KINDS`, `decode_extra_primitive` and the
  `extra_primitives!` table, `LeafDescriptor::Extra`,
  `PaintedHit::Extra`, `HitDetail::ExtraBody` (the `"extra_body"` hit
  detail) and the `extra` field of `RenderFrame` and `RenderRefs`. Every
  widget leaf decodes to `LeafDescriptor::Widget` through
  `quadraui::decode_widget`.
- `TabBar::handle_focus_key` (#2977, BARS-C6). `TabBar`'s own
  `Interactive::handle` is the one tab-bar keyboard model; a host driving
  a `TabBar` outside the runtime routes keys through
  `quadraui::drive_ui_event` with a `TabBarState`.
- From `quadraui-binding-core` (#2977): `PaintedHit::TabBar`, the
  `HitDetail::{TabBarTab, TabBarTabClose, TabBarScrollLeft,
  TabBarScrollRight, TabBarRightSegment}` hit details and
  `tab_bar_for_right_segment`. A tab bar (the `"tab_bar"` slot and leaf,
  and a `"tabs"` node's strip) is painted and routed as a generic widget,
  through `TabBar`'s own `Interactive` impl.
- From `quadraui-binding-core` (#2977): the fixed leaf slots
  `LeafDescriptor::{TextDisplay, List, Tree, DataTable, TabBar}`,
  `LEAF_KIND_KEYS`, `LayoutLeaf::scroll_px`, `RenderRefs`, `RenderFrame`'s
  and `BindingHost`'s fixed fields (`text_display`, `list`, `tree`,
  `data_table`, `tab_bar`, `*_scroll_px`), `BindingHost::render_refs`,
  `slot_occupied`, `is_known_slot`, `clear_slot` and `SLOT_*`,
  `PaintedHit::{Tree, List, DataTable, TextDisplay}` and their per-kind
  `HitDetail` variants, `LoadedRows`, `loaded_row_path`,
  `windowed_leaf_extent`, `{tree,list,data_table}_rows_and_viewport`,
  `tree_total_rows_and_viewport`, the `semantic` module
  (`semantic_event_for_hit`, `focus_scoped_key_event`,
  `key_to_focus_string`; `DragGestureWireEvent` moves to `drag`),
  `ScrollbarDrag`, `DataTableColumnDrag`, `tree_row_path`,
  `tree_scroll_state`, `text_display_scroll_state`, every
  `apply_*_nav_key`/`resolve_*_cursor`/`resolve_tab_bar_active`/
  `apply_tab_activated`/`apply_tab_closed`/`apply_tree_toggle_expand`/
  `resolve_tree_expansion`/`stored_cursor_scroll_offset` helper,
  `resolve_render_refs`, `resolve_layout_node_windowed`,
  `paint_layout_windowed`, `paint_leaf_windowed`, `draw_tree_with_scrollbar*`,
  `WindowedTreeExtent`, `{tree,list,data_table}_viewport_rows`,
  `items_window_from_value`, `scroll_px_from_value`,
  `rows_requested_for_window`, `RowsRequestedEvent`, the binding-core
  `ItemsWindow` re-export, `DecodeDiagnostics::items_windows`,
  `EventSink::dispatch_rows_requested` and the py/node implementations of
  it. Their behaviour lives in the core widgets.
- The imperative tree-table answers (#2978, 0.12 rec 14): lazily loaded
  children and a host sort order are `"tree_table_controller"` descriptor
  content now, so `quadraui-binding-core` drops
  `InteractionEngine::{sync_tree_tables, set_tree_table_children,
  set_tree_table_sort_override}`, `EventSink::dispatch_tree_table_controller`,
  `TreeTableControllerWireEvent` (now `quadraui::TreeTableModelEvent`,
  delivered through `EventSink::dispatch`), `TreeTableControllerDescriptor`,
  `TreeTableControllerNode`, `tree_table_controller_nodes_from_wire` and
  `DeferredAction::{SetTreeTableChildren, SetTreeTableSortOverride}`;
  `quadraui-py` drops `QuiApp`/`QuiAppActions.set_tree_table_children`/
  `set_tree_table_sort_override` and `quadraui-node` drops
  `QuiApp.setTreeTableChildren`/`setTreeTableSortOverride`. See each
  binding's `CHANGELOG.md` for the migration.
- From `quadraui-binding-core` (#2978): the `widget_state` module and
  its `WidgetState` store (replaced by `quadraui::WidgetStateStore`),
  `ScriptedExtra`, `ExtraPaint::as_scripted`, `scripted_region_click`,
  `scripted_key_press`, `HitDetail::CanvasRegion`, and the unused
  `button`/`point` parameters of `semantic_event_for_hit`.
- `DualModePalette::sync_caret` (#2978): the palette already paints its
  caret from its own `DualModePaletteState`, so a host that keeps that
  state itself lends it to `quadraui::with_widget_states` for the paint
  instead of writing the caret back into the descriptor.
- The binding-core engine's per-kind widget state (#2978): the host-side
  tree, list and table cursors, the tab bar's active-tab store and the
  tree expansion store, with the engine's nav-key, wheel, scrollbar and
  column-divider handling for those kinds. The core widgets keep that state
  in their own `Interactive::State`; the removed API is listed under #2977.
- `FormController`, `FormControllerAction` and the deprecated
  `FormControllerEvent` (#2978, 0.12 rec 20). Host a form as a
  `Surface::Widget` on the routing engine, or, from raw events, through
  `ScrolledForm::draw`/`ScrolledForm::handle_event` with a `FormState` the
  host keeps. `set_rules`/`set_visibility` become the host's own
  `validation::validate`, `validation::mark_required` and
  `visibility::apply_visibility` calls on the form it builds;
  `set_has_focus` becomes forwarding keys only while the form's panel is
  active; `field_rect` is `ScrolledFormLayout::field_rect`; `scroll_offset`
  is `FormState::live_scroll_offset`. The backend-free
  `handle_cached_event` layout, which measured TUI glyphs at 0.6 cells, has
  no replacement: a form is laid out by the backend that paints it.
- `quadraui-binding-core`'s hand-written wire schema (#2979):
  `wire_schema.rs` with `schema()`, `TyJson`/`FieldJson`/`DefJson` and
  its `coverage` field-name guards. `WIRE_VERSION` moved to the crate
  root (`quadraui_binding_core::WIRE_VERSION`).
- `CellSurface::ratatui_buffer` is gone (#2980): every cell painter writes
  through `CellSurface` verbs. Two verbs join the trait for decorating a
  cell another painter already filled: `set_bg` (replace its background)
  and `add_modifier` with the new `CellModifier` (reverse video, or an
  underline that keeps or recolours the cell's underline colour).
- The `quadraui::tui` cell rasterisers take `&mut dyn CellSurface` instead
  of a ratatui `Buffer`: `draw_focus_ring` (which now takes a
  `quadraui::Rect`), the `Toolbar` painters in
  `primitives::toolbar::cell_paint`, `primitives::form::cell_paint::draw_form`
  and `primitives::tab_bar::cell_paint::paint`. Wrap a bare buffer in
  `quadraui::tui::BufferCellSurface`.
- `Backend` holds platform services only (#2981): exactly 66 methods, none
  of them a widget's `draw_*` or `*_layout`. `Backend::scrollbar_reserve` is
  gone (it returned 8.0 on GTK and 0 elsewhere). A host that reserved
  toolkit overlay-scrollbar room for its own content keeps its own
  constant; a host whose own scrollbar gutter is already wider than 8 px
  drops the `.max(backend.scrollbar_reserve())` term with no pixel change.
- `frame::Surface` has exactly two variants (#2981): `Widget`, and the new
  `Opaque { rect }`, a rect with a z-order slot and an empty hit zone but no
  paint.
- `FrameZone::TabBar` is gone (#2981); a tab bar's zone is
  `FrameZone::Widget`.
- `OwnedContent::List` and `OwnedContent::FindReplace` are gone (#2981). A
  captured `ListView` is `OwnedContent::ListWidget`; a captured
  `FindReplacePanel` is `OwnedContent::Opaque`, which the accessibility tree
  still names from the panel's own `a11y_info` ("Find and replace") and
  which hit-tests as `FrameZone::Empty` in a replayed frame.
- `src/{tui,gtk,macos,win}/` hold platform modules only (#2981). The TUI
  braille dot packing moves from `tui::braille` to
  `cell_surface::braille`.
- **Breaking:** `Surface::TabBar` is removed (#2985) — push a tab bar as
  `Surface::Widget { rect, widget: Box::new(tab_bar) }` instead, which
  paints through `DrawsPrimitives::draw_dyn` and routes clicks/keys
  through `TabBar`'s own `Interactive` impl via
  `ScreenLayout::into_frame_tree`. The variant's `hovered_close` field has
  no replacement: `Primitive::paint` takes no paint-time state, so a
  hovered close glyph is not expressible through the widget contract yet.
  `OwnedContent::TabBar` is now the capture of a `TabBar` reached through
  `Surface::Widget` (it maps to `FrameZone::Widget`, not
  `FrameZone::TabBar`), replacing the separate `OwnedContent::TabBarWidget`
  variant. `FrameZone::TabBar` still exists but is no longer produced by
  any `ScreenLayout`/`OwnedFrame`.
- **Breaking:** all 15 `Backend` tab-bar methods are removed (#2986) —
  `draw_tab_bar`, `draw_tab_bar_with_state`, `draw_tab_bar_layout`,
  `draw_tab_bar_layout_with_state`, `draw_tab_bar_icons`,
  `draw_tab_bar_icons_layout`, `draw_tab_bar_with_chrome`,
  `draw_tab_bar_with_chrome_layout`, `draw_tab_bar_with_chrome_and_glyphs`,
  `tab_bar_layout`, `tab_bar_layout_icons`, `tab_bar_layout_with_chrome`,
  `resolve_tab_bar_layout`, `resolve_tab_bar_layout_icons` and
  `resolve_tab_bar_layout_with_chrome`. Paint a tab strip by pushing the
  `TabBar` descriptor through `DrawsPrimitives::draw_dyn` /
  `draw_primitive` (or `Surface::Widget`), read its geometry back off the
  returned `TabBarPrimitiveLayout::layout`, and use
  `DrawsPrimitives::layout_primitive` for the no-paint query. What the
  removed methods took as sidecar arguments now lives on the descriptor:
  `chrome` -> `TabBar::chrome`, `icons` -> `TabBar::icons`, `glyphs` ->
  `TabBar::glyphs`. `backend::tab_bar_hits_from_layout` +
  `backend::shift_tab_bar_hits` convert a resolved `TabBarLayout` into the
  legacy `TabBarHits` shape for a caller that still reads
  `slot_positions` / `close_bounds` / `correct_scroll_offset`.
  `hovered_close_tab` / `hovered_tab` / `pressed_tab` have no replacement
  on the widget contract: `Primitive::paint` takes no paint-time state, so
  a hover or press tint is not expressible through `draw_dyn` yet.
- **Breaking:** the four per-backend tab-bar rasteriser modules are
  removed with them (#2986) — `quadraui::tui::{draw_tab_bar,
  draw_tab_bar_icons, draw_tab_bar_icons_with_chrome,
  draw_tab_bar_icons_with_chrome_and_glyphs, draw_tab_bar_with_chrome,
  tui_tab_bar_layout}`, `quadraui::gtk::{draw_tab_bar, draw_tab_bar_icons,
  draw_tab_bar_icons_with_chrome,
  draw_tab_bar_icons_with_chrome_and_glyphs, draw_tab_bar_with_chrome,
  draw_tab_bar_with_chrome_and_glyphs}`, `quadraui::macos::tab_bar` (and
  its `draw_tab_bar` / `mac_tab_bar_pixel_layout` re-exports), and
  `quadraui::win::{draw_tab_bar, draw_tab_bar_icons,
  draw_tab_bar_layout, draw_tab_bar_icons_layout, win_tab_bar_layout,
  win_tab_bar_layout_icons, win_tab_bar_native_layout,
  win_tab_bar_native_layout_icons}`. Windows no longer carries its own
  DirectWrite `pixel_layout` or Direct2D paint loop: it measures through
  `layout_metrics::pixel_tab_bar_layout_fitting_boundary` and paints
  through `primitives::tab_bar::native_surface_paint`, the same shared
  layout and painter GTK and macOS already used, so the Win strip picks up
  the rounded active-tab chip, the 1 px chip-edge accent, the alpha-blended
  close-hover backdrop, italic preview labels and `TabFrame::Brackets`
  framing it previously painted differently or not at all.
- `quadraui::tui::tab_bar`, `quadraui::gtk::tab_bar`,
  `quadraui::macos::tab_bar` and `quadraui::win::tab_bar` no longer exist
  as modules; `primitives::tab_bar::cell_paint::paint` and
  `primitives::tab_bar::native_surface_paint::paint` are the only tab-bar
  painters left (#2986).
- `primitives::tab_bar::tab_part_center(bar, part)` drops its third
  `legacy: Option<(Rect, &TabBarLayout)>` parameter (#2986): with no
  per-backend rasteriser left to fill a layout cache, it resolves against
  the painted-layout record alone.
- `Backend::draw_switch`/`Backend::switch_layout` and the per-backend
  `tui`/`macos`/`win` `switch` rasteriser modules are removed (#3006): `Switch`
  already paints and lays out through the widget contract (`Primitive` +
  `Interactive`, #3005), so every caller — `tui/form.rs`'s inline body,
  `examples/common/controls.rs`, the three `*_controls.rs` example runners and
  the four `*_standalone_controls_driver.rs`/`conformance/c0.rs` test suites —
  now calls `DrawsPrimitives::draw_primitive`/`layout_primitive` instead of a
  `Backend` method. `quadraui-binding-core` drops `Switch`'s `ExtraPaint` impl
  and its hand-written click/key dispatch arms in favor of the same generic
  `WIDGET_KINDS`/`PaintedHit::Widget` seam `IconGrid`/`CellGrid` already use;
  a `Switch` click or Enter/Space key now emits `UiEvent::SwitchToggled`
  instead of `UiEvent::Form(.., FormEvent::ToggleChanged)`. Neither removed
  `Backend` method had a caller in any published consumer.
- `Backend::draw_radio_group`/`Backend::radio_group_layout` and the
  per-backend `tui`/`macos`/`win` `radio_group` rasteriser modules are
  removed (#3007): `RadioGroup` already paints and lays out through the
  widget contract (`Primitive` + `Interactive`, #3005), so every caller —
  `tui/form.rs`'s embedded-field body, `examples/common/controls.rs`, the
  three `*_controls.rs` example runners and the `*_standalone_controls_driver.rs`
  test suites — now calls `DrawsPrimitives::draw_primitive`/`layout_primitive`
  instead of a `Backend` method; `conformance/c0.rs`'s two radio-group C0 cases
  are deleted outright. `quadraui-binding-core` drops `RadioGroup`'s
  `ExtraPaint` impl and its hand-written `radio_group_key_event` dispatch
  arm in favor of the same generic `WIDGET_KINDS`/`PaintedHit::Widget` seam
  `IconGrid`/`CellGrid`/`Switch` already use; an arrow-key move now emits
  `UiEvent::RadioGroupSelectionChanged` instead of
  `UiEvent::Form(.., FormEvent::SegmentedControlChanged)`, and a standalone
  `RadioGroup` click now resolves straight to the clicked option (it
  previously only focused the whole group, with no per-option hit test
  available at that layer). Neither removed `Backend` method had a caller
  in any published consumer.
- `Backend::draw_button`/`Backend::draw_button_with_state`/`Backend::button_layout`
  and the per-backend `tui`/`macos`/`win` `button` rasteriser wrapper files are
  removed (#3008): `Button` already paints and lays out through the widget
  contract (`Primitive` + `Interactive`, #3005), so every caller —
  `frame.rs`'s `OwnedContent::Button` arm, `primitives/dialog.rs`'s button-row
  rendering, `examples/common/{controls,grid}.rs`, the three
  `*_controls.rs` example runners, `quadraui-binding-core`'s band/leaf
  painters, and the `tui_focused_button_label.rs`, `macos_menu_reaction.rs`,
  `conformance/c0.rs` and `*_standalone_controls_driver.rs` test suites — now
  calls `DrawsPrimitives::draw_primitive`/`draw_dyn`/`layout_primitive`
  instead of a `Backend` method. `examples/common/controls.rs`'s
  hover/pressed tint demo keeps working, now reading back `Button::hovered`/
  `Button::pressed` (see the matching `added` fragment) instead of calling
  `Backend::draw_button_with_state`. Neither removed `Backend` method had a
  caller in any published consumer.
- `quadraui_binding_core::layout::LeafDescriptor::Button`,
  `quadraui_binding_core::hit::PaintedHit::Button`,
  `quadraui_binding_core::hit::HitDetail::ButtonBody`, and the fixed `button`
  field on `RenderFrame`/`RenderRefs`/`BindingHost` are removed (#3009):
  `Button` already decodes through the generic
  `crate::extra_paint::WIDGET_KINDS` seam (`LeafDescriptor::Widget`,
  `PaintedHit::Widget`, `HitDetail::WidgetBody`) `IconGrid`/`CellGrid`/
  `Switch`/`RadioGroup` already use, so the dedicated fixed-slot machinery
  is now dead weight. `BindingHost` carries its `"button"` slot as an entry
  in the new `BindingHost::widgets` map instead of a typed field (`SLOT_BUTTON`
  is unchanged, still `0`, for ABI compatibility with `quadraui-ffi`'s
  `qui_button_insert`/`QUI_SLOT_BUTTON`). A `Button` click or Enter/Space key
  now emits `UiEvent::ButtonActivated` through the generic dyn-widget
  dispatch instead of `UiEvent::Form(.., FormEvent::ButtonClicked)` via the
  removed `crate::semantic::button_clicked_event`. The wire shape is
  unaffected for a binding author: a `"button"` key still decodes the exact
  same `ButtonDescriptor` in both the `LayoutLeafNode` and `RenderFrameDict`
  shapes (`wire.pyi`/`wire.d.ts`/`docs/bindings-wire-format.md` regenerated).
  A handler reading the raw event stream sees that activation where it used
  to see a hit-tested `MouseDown` plus a `Form`-wrapped twin, and the
  `quadraui-py`/`quadraui-node` app layers dispatch `Button`'s
  `on_click`/`onClick` from it. None of the removed Rust types had a caller
  in any published consumer. The flat-slot paint order moves too: a
  `"button"` slot used to paint first among the fixed bands and now paints
  last, after every other fixed slot and `EXTRA_PRIMITIVE_KINDS` entry — a
  host filling `qui_button_insert` plus another slot sees a different
  on-screen stacking order.
- `Button::hovered`/`pressed`, `Switch::hovered`/`pressed`,
  `RadioOption::hovered`/`pressed` and `ActivityBar::hovered`, with the
  matching binding wire-descriptor keys (#3024): hover and press reach
  these widgets' painters through `PaintEnv`. Pass an `InteractionState`
  as the `draw_dyn` state to pin them, or `&()` for the ambient pointer
  state. Binding-core's `InteractionEngine::chrome_interaction`,
  `hit::chrome_hover_hit` and the `interaction` parameter of
  `ExtraPaint::paint_chrome`/`draw_bands` are removed with them; the
  engine feeds the ambient state instead.
- `ComboBox::layout`, `ComboBox::click`, `ComboBoxLayout` and `ComboBoxHit`
  (#3028). The dropdown is the box's own popup now, so a host no longer
  lays it out or hit-tests it; a host that routes clicks itself commits a
  row with the new `ComboBox::pick(index)`. `ComboBoxPrimitiveLayout`'s
  `layout` field is replaced by `field` and `dropdown_rows`.
- The last per-widget `Backend` methods are gone (#3029): `draw_list`,
  `draw_list_with_state`, `list_layout`, `list_vscrollbar`,
  `list_hscrollbar`, `list_char_width`, `draw_progress`,
  `progress_layout`, `draw_spinner`, `spinner_layout` and
  `draw_scrollbar`. Paint `ListView`, `ProgressBar`, `Spinner` and
  `Scrollbar` with `draw_dyn` (a `ListPaintState` or any `PaintState`
  carries `scroll_px`, striping and the focus-visible ring) and read
  geometry from `layout_primitive` — `ListViewPrimitiveLayout` reports
  `vscrollbar` and `hscrollbar`. On GTK, macOS and Windows a `ListView`
  painted through `draw_dyn` tints the row under the runtime's pointer as
  hovered or pressed, the same pointer feedback every other contract
  widget paints; `draw_list` painted no hover. The tint follows the
  runtime's `InteractionState`, so a list the pointer is not on paints
  exactly as before. A `Scrollbar` that must appear in the
  frame inventory registers its own zone (`Backend::register_zone`).
- `Surface::{List, Progress, Spinner, Scrollbar}` and
  `FrameZone::{List, Progress, Spinner, Scrollbar}` are gone (#3029): push
  the widget as a `Surface::Widget`. Captured `OwnedContent::{Progress,
  Spinner, Scrollbar}` stay and hit-test as `FrameZone::Widget`.
  A cancellable `ProgressBar` no longer gets a tab stop of its own.
- The per-backend widget painters are gone (#3029): `quadraui::tui::{draw_list,
  draw_list_with_state, draw_list_with_scroll_px, tui_list_layout,
  tui_list_layout_with_scroll_px, draw_progress, tui_progress_layout,
  draw_spinner, tui_spinner_layout, draw_scrollbar}`, the `quadraui::gtk`,
  `quadraui::macos` and `quadraui::win` `draw_*`/`*_layout` free
  functions for lists, progress bars, spinners, completions, dialogs,
  tooltips, toasts, text inputs, text displays, rich-text popups and the
  command line, and `quadraui::gtk::MenuOverlay`.
- `compose::ListHoverTracker` is gone (#3029): the runtime reports the
  hovered list row as a sub-part of the list's own id.
- `ContextMenu::move_selection(cur, ±1)` is gone (#3029); use
  `ContextMenu::navigate(cur, NavKey::Down | NavKey::Up, page).unwrap_or(cur)`,
  which also skips separators and disabled items and wraps at both ends. `PathPickerState::push_char`/`pop_char`
  are gone; set the query with `PathPickerState::set_query`.
- `layout_metrics::list_layout` is gone (#3029); use
  `ListView::resolve_layout`.
- `GtkBackend::editor_pango_layout` (#3030). Measure editor text outside
  a frame with `EditorLayout::col_at_x`/`x_at_col` over
  `backend.paint_surface()`, which shapes exactly as the painter does.
- `FilePickerController`, `FolderPickerController` and their deprecated
  `FilePickerEvent`/`FolderPickerEvent` are gone (#3047, #2957). Host the
  picker widget itself: `FilePicker`/`FolderPicker` are now aliases of one
  generic `PathPicker<K: PickerKind>` (`FileKind`/`FolderKind`). Paint it
  with `draw_dyn` or a `Surface::Widget`; on the routing engine its
  actions arrive as `UiEvent::PathPicker`, and a host reading raw events
  calls `PathPicker::handle_event` and hands each browsing change to
  `PathPicker::apply`. `FilePickerState`/`FolderPickerState` are replaced
  by `PathPickerEditState`.

### Fixed
- A macOS app (native AppKit or GTK) launched from a process detached from
  the current GUI login session — most commonly a `tmux` server that
  outlives a logout/login — now prints one actionable stderr hint when
  AppKit never actually activates the window (#1333): no Dock icon, keys
  landing in the launching terminal instead of the app, and until now
  nothing printed anywhere to say why. `macos::run`'s `QuadraAppDelegate`
  and `gtk::run`'s post-launch check both sample `NSApp.isActive()`/
  `keyWindow()` once, ~1.5s after launch, through the new pure
  `macos_session_hint::activation_hint` decision function, and name `tmux`
  specifically when `$TMUX` is set. The activation sequence itself is
  unchanged; this only diagnoses the failure. Opt out with
  `QUADRAUI_NO_SESSION_HINT=1` (set by this crate's own headless lanes).
- GTK: the `quadraui` lib test binary could intermittently crash with
  `SIGSEGV` mid-run on `gtk (build, test, clippy)` CI (#2303, follow-up to
  #2284/#2296). A dozen `GtkBackend` measurement methods
  (`editor_pango_layout`, `create_stable_pango_layout`,
  `chrome_measure_layout`, `measure_text`, `status_bar_layout`,
  `tab_bar_layout_icons`/`resolve_tab_bar_layout_icons`,
  `tab_bar_layout_with_chrome`/`resolve_tab_bar_layout_with_chrome`,
  `menu_bar_layout`, `toolbar_layout`/`toolbar_layout_with_overflow`,
  `sidebar_panel_layout`) can run outside `GtkBackend::enter_frame_scope`
  (click-time hit-testing with no live frame) and touch the stored Pango
  context directly without serialising against `TEST_RENDER_LOCK`, so two
  such calls on different libtest threads could race Pango's
  process-global font map. They now take the same re-entrant
  `#[cfg(test)]` guard `enter_frame_scope` does.
- `Form`'s `FieldKind::Button` and `FieldKind::Dropdown` now paint through
  the shared `button` chrome / a stroked box instead of text runs (#2488):
  a standalone `Button` field painted its caption as `<label>` bracket
  glyphs with no fill, border or `Style::button_radius` corner, and a
  `Dropdown` field painted its chosen option as bare text next to a
  floating chevron with no box around either. Both now read as real
  controls on every GUI pixel backend (GTK/macOS/Win); the TUI painter,
  which has no fill/stroke affordance, is unaffected.
- A single-line `TextInput`/`PasswordInput` — standalone or a `Form` row —
  now sizes its box from `Style::control_height` (26px) instead of a
  backend's own line-height measurement (#2489): a new
  `text_input::TextInputMetrics::resolve` resolves the box height
  straight from `Style`, and `Form`'s `FieldKind::TextInput`/
  `PasswordInput` rows floor at `control_height + 4.0` so the stroked box
  `native_surface_paint::paint_text_input_box` draws actually reaches
  26px on every GUI pixel backend (GTK/macOS/Win); TUI (cell-quantised,
  no sub-cell height to refine) is unaffected.
- A bare `Dialog`'s button row now paints at `Style::control_height` on a
  pixel backend instead of the raw chrome line height, matching
  `MessageDialogController`'s OK/Cancel row (#2490): new
  `Dialog::measure_generic_with_style` and
  `Dialog::measure_generic_measured_with_style` helpers size
  `DialogMeasure::button_row_height` from `Style::control_height`
  whenever `line_height > 1.0` (TUI's `line_height == 1.0` char-grid
  geometry is unchanged), and `quadraui-gallery`'s `DialogDemo` now
  derives its button row the same way, so its macOS/GTK/Win capture
  shows the same button height as the gallery's `MessageDialog` demo.
  The button row's corner radius (`Style::button_radius`) was already
  unaffected — `native_surface_paint::paint` resolves it via
  `ButtonMetrics::resolve` regardless of row height.
- `FindReplacePanel`'s shared `native_surface_paint::paint` now sizes every
  input/toggle/nav/action box at `Style::control_height` (26px) instead of
  the backend's raw chrome line height, and insets the popup's content from
  its border by `Style::padding` (8px) instead of one ad hoc char
  cell/line (#2491): the find/replace overlay's inputs and icon toggle
  buttons on a GUI pixel backend (GTK/macOS/Win) now match the 26px
  "standard single-line control" height `Button`/`TextInput` already
  resolve from the same token, with their text/cursor/selection highlight
  re-centered within the taller box. TUI (cell-quantised, no sub-cell
  height to refine) is unaffected — `compute_hit_regions`'s char-cell
  layout contract, which TUI shares, is unchanged. A new `FindReplaceMetrics::resolve`
  exposes this geometry so `FindReplacePanel::hit_test` callers can feed it
  the same `content_origin`/row pitch `paint` itself resolves, instead of
  re-deriving (and drifting from) that arithmetic on their own.
- `Palette` item rows (and the pinned create-action row) now pitch at the
  `Style::row_height` list/tree token (22px) on a pixel backend instead of
  the raw chrome line height, matching `List`/`TreeView`'s own row pitch
  (#2492): `native_surface_paint::layout` floors each row at `22.0`, same
  as `GtkBackend::resolved_row_height`'s rationale. The selected row's `▶`
  text marker is also dropped — the selection highlight
  (`Theme::selected_bg`) alone now conveys which row is selected, on
  GTK/macOS/Win; TUI's own cell-grid palette renderer is unaffected.
- `HelpOverlayController`'s `?`-triggered cheatsheet now renders as a
  `Dialog`-backed card — padding, border, `Style::corner_radius` — in the
  chrome/UI font on every backend, instead of a `SidebarPanel` +
  `TextDisplay` composition that painted the body through the (often
  monospace) editor font on GTK/macOS/Win (#2493). Registered actions now
  render in a `DialogTable` ("Shortcut" | "Description") whose column
  widths are auto-sized from each cell's real measured text width, so the
  columns stay aligned under a proportional font instead of a
  fixed-character-count `format!` pad that only lined up on a monospace
  grid.
- `MacBackend`'s `MultiSectionView` rasteriser no longer paints a redundant
  8px scrollbar-shaped gutter column beside a `Tree` section's own 10px
  overlay scrollbar (#2495): an overflowing `Tree` section's body already
  paints its own vertical scrollbar via the shared tree painter, so the
  MSV's own gutter column — previously painted unconditionally whenever
  the section's content overflowed — now stays plain background whenever
  the body already paints one of its own, leaving a single scrollbar
  column instead of two adjacent shaded strips.
- A `Form`'s `ToggleGroup`/`ButtonRow`/`SegmentedControl`/`Toolbar` field now
  starts its control at the same shared `LabelPosition::Left` label column
  every other field kind's control already starts near, instead of reserving
  only its own (often much narrower) label's width (#2496): `FormFieldMeasure`
  gains a `label_w` field and `FormLayout` gains a `left_label_width` field
  and a `toolbar_field_rect` method, `Form::layout` widens an item-bearing
  row's `items_start_x` to the shared column, and every embedded-`Toolbar`
  rasteriser (`GtkBackend`/`MacBackend`'s `draw_form`, both
  `MultiSectionView` form bodies) calls `toolbar_field_rect` for that same
  column instead of re-measuring just the field's own label — so these rows
  no longer crowd into the span a wider-labelled sibling row reserves for
  its own label, and the painted toolbar always lines up with where clicks
  are routed.
- `Form`'s `FieldKind::Dropdown` ("Select") and `FieldKind::ComboBox` trailing
  chevrons now paint the codicon `chevron-down` glyph on GTK/macOS/Win
  instead of the plain Unicode `▾` text glyph (#2498), matching
  `TreeView`/section-header chevrons' own codicon substitution; TUI's own
  cell-grid `tui::form` renderer still paints the plain `▾`.
- `SidebarSystem`'s active-section marker now paints the codicon
  `chevron-right` glyph on a GUI backend instead of the plain Unicode `▶`
  text glyph (#2498); TUI still paints the plain `▶`.
- `AppShell`'s sidebar resize divider now paints as a 1px line (VS Code's
  single-pixel resize affordance) instead of a solid 3-4px band (#2500):
  `AppShellLayout::divider_bounds` stays the wider hit-testable drag band
  (`compose::shell_layout`'s `snap(lh * 0.25).clamp(1, 4)`), and
  `AppShell::render` now centres a 1px line inside it via the new
  `compose::shell_layout::divider_paint_bounds` helper before filling it
  with `theme.separator` — mirroring the hit-band-vs-paint-line split
  `primitives::split`'s sash already uses. Drag-to-resize is unaffected;
  it still hit-tests the full band.
- GTK `Backend::request_frame_in` no longer panics ("default main context
  already acquired by another thread") when the default `glib::MainContext`
  is owned by a thread other than the caller's (#2524): it arms no timer in
  that state instead of letting `glib::source::timeout_add_local_once`
  abort. A test process that runs `gtk4::init()` from a harness-spawned
  thread stays in that state permanently, which made every headless
  `gtk::testing::GtkDriver` test whose app returns
  `Reaction::RedrawAfter` panic on a host with a display.
- `compose::MenuSystem::render` now installs a native macOS menu bar
  (#2560) with each top-level item's real dropdown content instead of an
  empty submenu: `MenuSystem::build_menu_bar` previously zeroed out
  `MenuBarItem::submenu` on every call, so the per-frame repaint pass
  that follows the initial paint overwrote `Backend::install_menu_bar`'s
  correctly-populated `NSMenu` with one whose top-level items had no
  dropdown at all, regardless of where the `menu_bar` descriptor sat in
  the render tree. TUI/GTK's painted strip was unaffected (their dropdown
  overlay never read this field), but `A11yPrimitive for MenuBar`'s
  accessible children were silently empty too.
- `TextDisplay` and `CommandLine` now report `FontRole::Editor` from
  `Primitive::font_role`, the role `EditorClassPrimitive::ALL` already
  listed them under (#2876): on the widget-contract paint path both were
  falling back to the trait's chrome default, so their rows were measured
  and painted in the host chrome font instead of the editor font. A
  `TextDisplay`'s rows also lay out on `LayoutCtx::editor_line_height`
  now, the same row pitch the editor-font surface it paints through
  reports, so row hit-testing and the painted rows stay on one grid when
  the two fonts differ in height.
- `TextInput` measures its monospace caret grid with the advance of the
  font it actually paints in, through `LayoutCtx::text_width` and its own
  `Primitive::font_role`, rather than the ambient `LayoutCtx::char_width`
  (#2876). `char_width` is the editor advance; an input painted in the
  chrome font put its caret on the editor pitch, so the caret drifted
  away from the glyphs beside it whenever the two fonts differed.
- Widget-contract routing no longer discards the `Reaction` an
  `EventHost::emit`ted event produced when the widget answers
  `Handled::Ignored`. The event still bubbles to the remaining
  `preprocess_event` steps and `app.handle` untouched, but the merged
  reaction from those emitted events now rides back with it and is folded
  into the final `Reaction`, so an `Exit` or a short `RedrawAfter`
  deadline one of them asked for is no longer silently swallowed — by the
  declining arm, or by a later interception step (Tab cycling, Ctrl-C,
  paste, select-all) answering the bubbled event itself.
- macOS: a native menu item's `Reaction` (e.g. `Reaction::Exit` from File >
  Quit) is no longer silently discarded (#2931). Events queued from
  non-responder sources — native menu and tray activations,
  `Backend::waker` payloads, notification activations — are drained through
  `QuadraView::dispatch_queued_events`, which routes each one into the same
  `QuadraView::dispatch` path every responder event takes, so its
  `Reaction` is applied (`Exit` → `[NSApp terminate:]`, `Redraw` →
  `setNeedsDisplay`, `RedrawAfter` → a backend timer). The drain runs from
  the wake callback the menu/tray action selectors invoke and from the
  `idlePollTick:` backstop, mirroring GTK's `drain_and_tick`, instead of
  from inside `drawRect:`. The `macos_native_menu` example gains a
  File > Quit Demo item that exercises the `Exit` case.
- `ListView` as a widget-contract (`Surface::Widget`) primitive: fixed a
  first Ctrl/Cmd-click discarding the descriptor's own `selected_idx`
  instead of growing its selection, `Enter`/`A11yAction::Click` activating
  the app's stale echoed `selected_idx` instead of the keyboard cursor
  after consecutive extending moves, controlled mode (an app-set
  `selected_idx`) losing to a stale internal cursor, `j`/`k` navigating
  even with Ctrl/Alt/Cmd held, and `Space` not activating the current row.
  Double-click on any `Surface::Widget` now reaches `Interactive::handle`
  as `PointerKind::DoubleClick` — `route_widget_event` had no arm for
  `UiEvent::DoubleClick` at all, so it was dead on every widget-contract
  primitive, not just `ListView`.
- `a11y::route_action`'s tree `Expand`/`Collapse` now toggles a row only
  when it moves the row the requested way, matching `TreeView`'s own
  `Interactive` (#2957); before, either action flipped whatever state the
  row was in.
- `DataTableLayout::hit_test` resolves a click to the row painted under it
  when the table is scrolled by a fraction of a row, and to the scrollbar
  (not the row beside it) on the vertical scrollbar's track (#2966).
- `DataTable`'s pixel `Primitive::layout` sizes `Content` columns with the
  backend's own text measurer, so its column hit-test agrees with the
  painted text; `Primitive::paint`/`paint_cells` paint the hover, scroll
  and stripe state they are given (#2966).
- Row icons on `ListView` and `Palette` rows paint in the icon's own
  `Icon::color` (#3039).
- The shared pixel chart painter draws the grid under the data instead of
  over it, paints `Series::fill` as a translucent area under the line, and
  paints the hover marker's solid centre over its halo instead of under it
  (#2967). On TUI a `fill` series lights every braille dot down to the plot
  floor. Win's `draw_chart` paints in the current theme rather than
  `Theme::default()`.
- Every editable text widget (`TextField`, `CommandLine`, the `Palette`
  query, `TextInput`, `Form`'s text rows and the `CellGrid` cell editor)
  now handles keys, text, presses, drags and focus through one shared
  handler, `behaviour::text_edit::handle_flat_edit_event` /
  `handle_lines_edit_event`. Fixes:
  - a Ctrl/Cmd chord that is not a clipboard chord (Ctrl+Z, Cmd+S, …) no
    longer types its letter into the field; it is left to the app's
    accelerators (`EditIntent::from_key` returns `None`; Ctrl+Alt still
    types, for AltGr);
  - a press-and-drag over a `TextField` or `TextInput` now selects the
    dragged-over text, as it already did on `CommandLine`;
  - a `TextField`, `CommandLine`, `Palette` or `Form` painted as a
    `Surface::Widget` now shows the caret and selection its own editing
    moved, instead of the descriptor's stale ones;
  - `Form` text rows and the `CellGrid` cell editor gain Ctrl/Cmd+A/C/X
    (a `PasswordInput` row never copies its value out).
- `TextDisplay`'s wheel scrolled the wrong way on the widget contract: a
  negative `ScrollDelta::y` (a notch toward later lines, the sign every
  other scroller reads through `wheel_row_delta`) moved it back up. It now
  reads the wheel through `wheel_row_delta` too.
- `PasswordInput` drops a line break from pasted or IME-committed text
  instead of splitting its one-line value.
- A `Form` text row keeps its undo history while it holds focus, so
  Ctrl/Cmd+Z undoes past the last keystroke.
- Binding-core's completions and rich-text-popup overlays (#2978) swallow
  every press, double-click and wheel notch that lands on them, so input
  the overlay ignores no longer clicks through to the app or the widget
  beneath it.
- `FormDialog`'s form scrollbar (#2978): its thumb drags and a press on
  the track pages, where only the wheel scrolled before, and a dialog on
  the routing engine lays its form out at the live scroll offset its
  state holds.
- `FocusTree::sync` now keeps a whole-widget focus address (`(id, None)`)
  focused across a rebuild when the matching id still has *any* stop, not
  only an exact address match — the address `AppLogic::extra_tab_stops`
  always lands on, which a `FocusSpec::Children` widget (`RadioGroup`,
  `CellGrid`, `Dialog`, …) only ever expands into per-child
  `(id, Some(sub))` stops. Without this, tabbing into a `FocusSpec::Children`
  widget lost focus again on the very next routed event.
- A TUI `TabBar` painted through the widget contract keeps its active tab
  on screen (#3037): when `scroll_offset` would hide it, the cell layout
  starts the strip at `TabBar::fit_active_scroll_offset`'s offset and
  reports it as `corrected_scroll_offset`, so a host no longer probes
  offsets itself. `StatusBar::layout` no longer ellipsis-truncates left
  text that fits beside the right group: the minimum gap shrinks first.
- Widgets painted through `draw_dyn` on GTK/macOS/Win now look, lay out and
  hit-test like the legacy `Backend::draw_*` methods they replace (#3038): a
  `bordered` `ListView` clips its content to a rounded rect, strokes its
  1px `border_fg` frame and insets (and hit-tests) its rows inside it; a
  contract `Scrollbar` paints at the backend's overlay idle-fade opacity
  (hidden until the user scrolls, full while hovered or dragged); a
  `DataTable` `Content` column measures its title in the bold chrome font
  the header paints it in, so the title is no longer ellipsised inside the
  column it sized; a `TreeView`'s pixel layout reads the host's live
  `Style` (`row_padding_x`, `scrollbar_width`) and measures its chevrons
  through the backend; and `ListView` takes hover and press for a row from
  the runtime's pointer state, as `TreeView` and `DataTable` do. The
  find/replace panel paints with the backend's own `Style` instead of
  `Style::default()`, so a host resolves its click geometry with
  `FindReplaceMetrics::resolve(panel, &backend.style(), …)`.
- Path pickers (#3047): browsing to another directory now clears the
  query caret and selection anchor on every host, `with_show_hidden(true)`
  no longer drops the folder picker's `extra_file_names` files, and
  `ignore_dirs` skips only directories in both pickers.
- `DualModePalette` no longer swallows an unmodified `j`/`k` in List mode,
  so a search query can contain them (#3047). Vim-style highlight moves are
  opt-in through `DualModePalette::vim_keys`/`with_vim_keys`, routed by the
  same palette-host key prelude the path pickers use. `Chat` floors a
  hand-set `input_rows` (`min` to 1, `max` to `min`) instead of panicking.
- `Tooltip`, `Dialog` and `ToastOverlay` report their drop-shadow extent
  plus border width as `Primitive::paint_bleed` (#3054), so
  `draw_dyn`/`draw_primitive` no longer clip the shadow to the box on GTK,
  macOS and Win. `Tooltip` bleeds only when its chrome border is `Full`
  (the only card that paints a shadow); `Dialog` uses its modal shadow
  elevation floor. `RichTextPopup`, `Completions` and `Float` paint no
  shadow and are unchanged.
- `Dialog` sizes its box to its widest body line (#3055), measured with the
  real text metrics on pixel surfaces and clamped to the viewport minus the
  dialog margin, instead of a fixed 30–60 char-width box, so long confirm
  messages are no longer clipped. The cell-grid body is no longer capped at
  10 rows: it gets every row the viewport leaves after the title, table,
  input and buttons.
- While the menu is closed, a pointer event on the menu-bar strip outside a
  label — including the band past the last label — returns
  `MenuEvent::Ignored` again (#3057), so it reaches the host's own chrome
  (a command center, window controls). A move there still clears the label
  hover; the new `MenuSystem::view_changed()` reports that the call changed
  what the menu paints, so a host that repaints only on a handled event
  still repaints the bar.
- An in-window `MenuBar` always underlines a label's `&` mnemonic (#3057),
  chosen by the menu style rather than the host OS, so GTK on macOS
  underlines `&File`. The macOS-only painter without mnemonics is removed.
- `ChatController` sizes a multi-line input at the `TextInput`'s own row
  pitch (#3060), the primitive line height raised to `Style::row_height`,
  instead of the backend's chrome line height, so every line of a
  multi-line input paints on GTK rather than only the line holding the
  cursor.
- A click on a `DataTable`, `ListView`, `TreeView` or `TreeTable` row
  painted under a host `scroll_px` now selects the row painted under the
  pointer on every backend: FrameTree routing, `hit_test` and
  `sub_regions` used to resolve the rows unshifted (#3068). The contract
  `TreeView` paint now applies `scroll_px` on the cell grid and on pixel
  backends.
- Python and Node: a content-sized `Row`/`Column` with `padding` keeps its
  children instead of measuring without the padding and painting nothing,
  and a plain arrow key on a `List` or `Tree` moves the multi-selection's
  anchor to the cursor row, so a later Ctrl- or Shift-click grows the
  selection from there as it does in Rust (#3080).
- Python and Node: a `List` or `Tree` the app leaves uncontrolled follows
  its own clicks and arrow keys (a click moves its cursor, the first Down
  goes to row 1, and an unset `Tree` selected path is sent as none rather
  than an empty path that pinned the cursor) (#3080).
- Python and Node test harnesses find a node given `size`, `min` or `max`,
  and everything inside it, which those keys used to hide (#3080).
- The `CellGrid` cursor no longer vanishes on a cell filled close to the
  cursor colour (#3082): such a cell paints inverse under the cursor.
- macOS: a modal native service opened from `AppLogic::tick`/`handle`
  (`NSAlert` message/confirm dialogs, open/save panels, `NSMenu` popups) no
  longer panics with `RefCell already borrowed` when its nested run loop
  repaints the window or fires timers. The runner's paint/handle/tick
  closures, `mouseDown:` and `request_frame_in` now skip under borrow
  contention, and a skipped frame is repainted once the outer borrow ends
  (#3084, vimcode#2206).
- The Rust app layer (`quadraui::app`) matches the Python and Node
  engines where it did not (#3106): Tab repaints the focus ring at once
  instead of on the next event; Tab or Shift+Tab at a form's last or first
  field moves focus on to the next widget instead of wrapping inside the
  form (`FocusSpec::child_at_edge`, shared with binding-core, and
  `FocusTree::sync_tab_order` keeping a child-focused widget's place in
  the cycle); `q` and Escape no longer quit while a focused list keeps the
  key, and Ctrl-C still does; a content-sized `row`/`column` with
  `padding` or margin measures them (`Spacing::outset`), so its children
  no longer vanish; and `Run` paints and lists tab stops from its kept
  frame by reference, copying the widgets only for `frame_tree`.
- A content-sized stack measures its children: `NaturalSize::stacked`
  adds the children's main-axis sizes and gaps and takes their largest
  cross-axis size. The Rust app layer's `column`/`row` and the Python and
  Node `Column`/`Row` (`size="content"`) share it, so a content-sized row
  of buttons takes its buttons' height in every language instead of
  collapsing in the bindings (#3107).
- A content-sized `TextDisplay` is as wide as its widest line plus the
  gutter each row reserves for a wrap marker or timestamp
  (`TextDisplay::natural_cols`, used by its `measure` and by the bindings),
  so `row([text("Name:"), text("Ada")])` and Python/Node `Row(Text(..),
  Text(..))` show each label whole instead of wrapping it into nothing
  (#3107).
- Python and Node now match Rust on two row-widget inputs, since both go
  through the core widgets: Down on a focused `List` whose selection the app
  pins moves the selection and reports `SelectionChanged` (it used to do
  nothing), and Ctrl+Space or Insert on a `"Multi"` table toggles the row
  the last click moved the cursor to, not the app-echoed `selected_idx`.
- The undo and redo chords reach the app again from a focused
  `FindReplacePanel` and a `TreeView` row rename (#3116). Neither keeps an
  edit history, yet both consumed Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z, so the
  app's own Undo/Redo accelerator never fired while they had the keyboard.
  They now answer `Ignored`, as every text widget does when it has nothing
  to undo or redo. `tests/undo_chord_passthrough.rs` checks the chord
  against every text-edit widget.

## [0.11.0] - 2026-11-14
### Added
- `Backend::push_clip`/`pop_clip`: a backend-neutral, nested clip-rect seam
  for a compositing container (a scroll view clipping a partly-visible
  child) that paints through `Backend::draw_*` rather than a
  `PaintSurface`. Default no-op, so this is additive. `TuiBackend` reuses
  `tui::canvas`'s cell-quantised clip bookkeeping; `GtkBackend` forwards to
  its own `PaintSurface::surface_push_clip`/`surface_pop_clip` (cairo's
save/clip/restore); `WinBackend` forwards to the same seam backed by
  Direct2D's `PushAxisAlignedClip`/`PopAxisAlignedClip` stack; `MacBackend`
  forwards to the same seam backed by Core Graphics'
  `CGContextSaveGState`/clip/`CGContextRestoreGState` stack.
- `quadraui-binding-core`'s `"scroll"` layout node (`LayoutNode::Scroll` /
  `LayoutScroll`): a generic scrollable container holding one content
  subtree, measured at its natural length along its own axis, painted at a
  resolved offset inside a `Backend::push_clip`-clipped viewport with a
  shared `ScrollView` scrollbar, and hit-tested through
  `PaintedHit::Scroll`/`HitDetail::ScrollBody`. The offset is uncontrolled
  by default, resolved against `WidgetState` by `resolve_scroll_offset` the
  way a `Split`'s divider ratio already is. Wheel and keyboard routing onto
  the container is a follow-up.
- Named style sets for the bindings' layout-tree wire format (#2347):
  `app.define_style(name, overrides)` (Python) / `app.defineStyle(name,
  overrides)` (Node) registers a reusable bundle of the same `StyleValue`
  tokens a node's inline `"style"` key accepts, and any node may then name
  one or more of them through a new optional `"class"` key — a single
  name, a whitespace-separated string of names, or a list, the CSS
  `class=` analogue. Classes merge left to right and the node's own
  inline `"style"` beats all of them; an unknown class *name* is ignored
  under the data-format-v1 unknown-key policy (unlike an unknown key
  *inside* `"style"`, which is still a decode error). Four theme-derived
  sets — `primary`, `secondary`, `danger`, `subtle` — exist before any
  `define_style` call and map onto the matching `ButtonVariant`'s own
  resting fill; defining one of those names replaces it. Redefining a set
  repaints from the next frame on. Backed by
  `quadraui_binding_core::{StyleSets, StyleContext,
  decode_layout_node_with_styles, decode_render_output_with_styles,
  decode_style_overrides}` and a new `BindingHost::style_sets` field.
- Content-bearing overlays (#2349): a float/popover and a modal dialog can
  now carry a whole layout subtree, not just chrome.
  `InteractionEngine::show_popover_layout` and
  `InteractionEngine::open_layout_dialog` lay a `LayoutNode` out inside the
  overlay and route focus, clicks and keys into its leaves exactly as the
  main tree does (`Button`, `"form"`, `Tree`, `List`, `DataTable`,
  `TabBar`, `TextDisplay`, …). Tab cycles the subtree's own stops — plus
  the dialog's buttons — and never leaves the overlay; a popover dismisses
  on outside click or Escape, a dialog resolves to its cancel/default
  button on Escape and emits `UiEvent::MessageDialogResolved`. Reachable
  from both bindings as the new `"popover"` and `"layout_dialog"` kinds of
  `show_overlay`/`showOverlay`, whose `{"float"|"dialog", "content"}`
  descriptors are documented in `wire.pyi`/`wire.d.ts`.
- `ContextMenuLayout::submenu_anchor`: the shared layout rule for
  positioning a nested submenu beside its parent item (pull-right by
  default, flip to the parent's left edge near the viewport's right
  edge, clamp fully inside the viewport as a last resort) — now backs
  both `MenuSystem`'s menu-bar submenus and `ContextMenuController`'s
  right-click submenus. `ContextMenuController` (and the
  `quadraui-binding-core`/`quadraui-py`/`quadraui-node` `show_context_menu`
  surfaces routed through it) now opens an item's `submenu` by
  Right-arrow/Enter or by hovering its row, closes the deepest open
  level on Left/Escape, and reports an activated nested item's own
  `WidgetId` via `ContextMenuItemActivated` regardless of nesting depth.
  `ContextMenuController::handle` now also consumes `UiEvent::MouseMoved`
  while a painted menu is open (updating `selected_idx` to the hovered
  row) instead of falling through as `Ignored` — a behaviour change for
  an app that was relying on `MouseMoved` reaching it unconsumed while its
  own context menu was open.
- `Form.focused_field`: engine-owned (uncontrolled) by default, the same
  controlled/uncontrolled split `LayoutScroll::offset` already has. An app
  that leaves the key `None`/omitted gets Tab/Shift-Tab field cycling
  (leaving the form once a cycle at either end has nowhere left to go
  inside it), Up/Down between fields the focused one doesn't already
  consume, and click-to-focus, all persisted by `quadraui-py`'s/
  `quadraui-node`'s `InteractionEngine` with no app code; an app that sets
  it explicitly stays controlled, same as before (#2362). `#[serde(default)]`
  keeps the wire shape additive -- `Form::focus_order` is the new public
  Tab-order helper backing it.
- `DataTable::bordered` (#2447): mirrors `ListView::bordered` /
  `TreeStyle::bordered`. Reserves a 1-cell/pixel margin on every edge —
  `DataTable::layout` insets the header, body rows, footer and scrollbars
  by this margin (`DataTableLayout::inset_x`/`inset_y`), and `hit_test`/
  `column_hit` translate pointer positions through it automatically — so
  a host that always overlays a focus ring on the table's full tab-stop
  rect no longer paints over the header, first column or last row.
  `crate::tui::draw_data_table` is the first rasteriser to paint the
  reserved margin as a rounded `╭─╮ │ ╰─╯` frame; GTK/macOS/Win only
  shrink the content area for now. Default `false`, so every existing
  non-bordered table paints and hit-tests bit-for-bit as before.

### Changed
- Changelog entries now go in `changelog.d/<issue>.<kind>.md` fragments
  instead of directly under `CHANGELOG.md`'s `[Unreleased]` section
  (#2419): `tools/changelog_check.py` requires a new fragment per PR
  instead of a direct `[Unreleased]` edit (and rejects a direct edit
  outright), and `scripts/release.py prepare` assembles every fragment
  into `[Unreleased]`, grouped by `### Kind` heading and sorted by issue
  number, before retitling it — then deletes the fragments it just
  assembled. See `changelog.d/README.md` for the authoring convention.

### Fixed
- TUI `Button`: a leaf painted into a cell taller than its one row of
  chrome (an `EqualShare`-sized `Column` slot, say) now centres its label
  row vertically within that cell instead of pinning it to the top (#2394).
  Clicking the button focuses it, and the host's generic focus-ring
  overlay (`crate::tui::draw_focus_ring`) clears that cell's own top/bottom
  edge rows — previously those coincided with the top-pinned label row, so
  the ring's `╭──╮`/`╰──╯` border silently replaced `[ Label ]` the moment
  the button gained focus from a click.
- Win-GUI's chrome (UI) font now installs at the same size
  `Backend::default_fonts().ui_size_pt` advertises (#2385): previously the
  installed `DEFAULT_UI_FONT_SIZE_PT` (`11pt`, ≈14.7 DIP) silently diverged
  from the `13.0` literal `default_fonts()` reported. Both now read a
  single `9.75pt` constant, which renders at VS Code's own 13 DIP Windows
  chrome text size (`size_pt * 96 / 72`) — list/tree row height (22px) is
  derived from the editor font and `Style::row_height`, not this constant,
  so it is unaffected.
- GTK: `GtkBackend::new` now installs the chrome (UI) font at `9.75pt`
  (#2384), matching the `ui_size_pt` `Backend::default_fonts` already
  advertised — previously it installed at `11pt`. Pango point sizes are
  DPI-scaled (unlike macOS/Win-GUI, where 1pt == 1px), so `9.75pt`, not
  `13.0pt`, is the value that renders chrome at VS Code's 13px UI-font
  target at a standard 96 DPI. `Style::row_height`'s `22px` token is
  resolved from the *editor* font's line height, independent of `ui_font`,
  so list/tree row heights are unaffected.
- A layout-tree `button` leaf now emits a semantic `UiEvent::Form(id,
  FormEvent::ButtonClicked { id })` when it is activated — by a pointer click
  on its body, or by Enter/Space while it holds keyboard focus (#2343). The
  pointer-click dispatch is additive: the raw `MouseDown`/`DoubleClick` still
  follows it with its `"hit"` dict attached, so a binding that already
  synthesizes its own click from that raw event keeps working. The Python and
  Node app layers claim the new event, so a button's `on_click`/`onClick`
  fires once per press whichever modality activated it, and the semantic event
  never leaks to the global `on_event`/`onEvent` escape hatch. A
  `text_input`/`password_input`/`textarea` descriptor's `has_focus` field is
  documented as cosmetic — the engine's own focus state decides where a key
  routes, so a host that never echoes `has_focus: true` back after a
  `FocusChanged` still has every keystroke reach the focused field.
- `FormController`: a focused `Toggle` field now flips on Enter/Space
  (#2363), not just a mouse click -- `handle_key` had no arm for the
  plain, non-grouped `FieldKind::Toggle`, unlike the `ButtonRow`/
  `ToggleGroup`/`Toolbar` item-row activation it already had. A space
  delivered as a `CharTyped(' ')` (rather than `KeyPressed { key:
  Char(' '), .. }`) now also activates a focused item-row field or
  `Toggle` instead of always falling straight through to inserting a
  literal character. TUI `paint_frame` also no longer paints the generic
  single-box engine-focus ring over a `"form"` extra's own multi-row
  content the first frame it gains engine focus: the ring's rect used to
  be resolved from `AppLogic::tab_stops` *before* that frame's
  `app.render` ran, one frame behind `InteractionEngine::sync_forms`'s
  own exclusion of a focused `"form"`'s stop -- so on that one frame the
  ring still painted the whole form rect as a bordered box, overwriting
  its first and last visible field rows with border glyphs
  (`FormController` already owns the form's own per-field focus visuals).
- `ContextMenu` item icons no longer run straight into their labels
  (#2370): when any item in the menu carries an icon or a `checked`
  state, every row now reserves a fixed leading gutter column (16px
  icon + 4px gap on the pixel path via `native_surface_paint::paint`;
  a 2-cell icon + gap column on TUI via `tui::draw_context_menu`) and
  every label — icon-bearing or not — indents past it, so the column
  stays aligned. A menu with no icon/checked items keeps the original
  compact margin.
- `quadraui-binding-core`'s `"scroll"` container clips its content to the
  viewport instead of relying on a negative origin (which TUI clamps to 0),
  so atomic content and a partly visible boundary child now scroll and cut
  at the viewport edge on TUI; and every descendant hit is intersected with
  the viewport, so clicks outside it (on a sibling painted before the scroll)
  never resolve to scrolled-out content (#2420). `clip_hits_to_viewport`
  narrows a local-frame hit kind's (`Tree`/`List`/`DataTable`/`TabBar`/
  `TextDisplay`) new `clip` field rather than moving its `area`, so a click's
  translation into that primitive's layout frame still uses the rect it was
  painted at; it also narrows a `Tree`'s `scrollbar.track` and an `Extra`'s
  `chrome_hits`. An atomic `List`/`Tree`/`DataTable` leaf scrolled as a
  `Scroll`'s whole content paints with `scroll_offset` advanced to the right
  row, the same as `TextDisplay`.

## [0.10.1] - 2026-11-11
### Added
- `Style::button_radius` (#2368): a button-specific corner radius,
  defaulting to `2.0` (VS Code's own button radius) and read by
  `ButtonMetrics::resolve` instead of `Style::corner_radius`, so a host can
  retune a button's own rounding independently of every other rounded-rect
  overlay (hover card, quick-pick, notification, context menu, dialog box)
  that stays on `corner_radius`.
### Fixed
- `Split`/`SplitTree`'s pixel-path divider paint (#2371): the shared
  `native_surface_paint::paint` for both primitives now paints a 1px sash
  line, snapped to the device pixel grid and centred inside the 4px
  divider band (`layout_metrics::pixel::DIVIDER`), matching VS Code's thin
  resize-sash convention — the painted line is purely cosmetic and no
  longer equals the full 4px band. `SplitLayout::divider_bounds`/
  `divider_hit_bounds()` and `SplitTreeDivider::thickness` are unchanged,
  so the drag hit target stays the full 4px; only the pixel backends
  (GTK/win/macOS) are affected, TUI's 1-cell-thick divider already painted
  (and still paints) at its full thickness.

### Changed
- `ButtonMetrics::resolve`'s corner radius (#2368): every pixel-backend
  `Button` (in-tree and downstream) now paints at `Style::button_radius`
  (default `2.0`) instead of `Style::corner_radius` (default `6.0`) — a
  visible, out-of-the-box shape change for any existing button that
  didn't already override `corner_radius`. The shared dialog painter's
  `spec: None` OK/Cancel buttons (`primitives::dialog`) pick up the same
  radius, so a message dialog's buttons now match. A host that relied on
  the old 6px look sets `Style::button_radius(6.0)` explicitly.
- `quadraui::macos`'s ~40 per-primitive painter submodules (#2355) are now
  `#[doc(hidden)]` — unstable, not covered by semver — matching the
  `quadraui::{gtk,tui,win}` backends, which already keep their equivalent
  submodules private. Every path a consumer previously used still compiles
  unchanged: the backend struct, `events`, `services`, `shell_runner`,
  `testing`, and `text` stay `pub` and documented.
- `quadraui::{gtk,tui,win,macos}` (#2355): the flat `crate::<backend>::
  <item>` re-exports at the bottom of each module — `draw_*`/`*_layout`
  painter internals that duplicate what `Backend::draw_*` already exposes —
  are now `#[doc(hidden)]` unless a real caller in `~/src/vimcode/src`,
  `~/src/coord-tui/src`, or an in-tree consumer (`quadraui/examples`,
  `quadraui/benches`, `quadraui/tests`, `kubeui*`) reaches that exact flat
  path today (`GtkBackend`, `run`/`run_with`, `draw_data_table`, …; see
  `quadraui/tests/backend_module_doc_hidden.rs` for the enforced list).
  `win`'s `run` module (the one backend where it was `pub mod` instead of
  crate-private, unlike its `gtk`/`tui`/`macos` siblings) and `gtk`'s unused
  `menu_overlay`/`tui`'s unused `caps`/`color` modules get the same
  treatment. Every path a consumer previously used still compiles
  unchanged — nothing is renamed, narrowed, or removed, only hidden from
  rustdoc's module index. `quadraui/Cargo.toml`'s
  `[package.metadata.cargo-semver-checks.lints]` table downgrades the
  `*_now_doc_hidden` lint family to `allow` (every lint name verified
  against a real `cargo semver-checks --list`, v0.51.0), so hiding — or
  later moving/splitting — a painter internal no longer registers as a
  breaking change.
### Fixed
- macOS: `MacBackend::new` now installs the chrome (UI) font at `13pt`
  (#2366), matching the `ui_size_pt` `Backend::default_fonts` already
  advertised — previously it installed at `11pt`, so the chrome a consumer
  saw before any `set_ui_font` call read noticeably smaller than
  `default_fonts()` promised. `TreeStyle`'s default row pitch is a fixed
  `22px`, independent of chrome line height, so list/tree row heights are
  unaffected.

### Fixed
- `MessageDialogController`'s OK/Cancel button row (#2368): on a pixel
  backend, the button row is now sized at `Style::control_height` with
  VS Code-like horizontal label padding, instead of the raw chrome line
  height/char-width estimate that rendered an undersized pill. TUI's
  char-cell geometry is unchanged. The shared dialog painter's legacy
  (`spec: None`) button fill/stroke now also rounds its corners at
  `Style::button_radius`, matching the spec-backed path, instead of
  painting square corners.
- `Tooltip`'s pixel-path `TooltipBorder::Full` card (#2369): a title now
  renders as a bold first line inside the card, with a VS Code-style
  vertical inset from the stroked edge (shrinking to fit a tightly-sized
  box so its rows still paint, while the title always starts below the
  border stroke), instead of being centred into
  (and punching a background-coloured gap through) the top border stroke.
  Content keeps the same `Sides`/`None` chrome vocabulary and the same
  `TooltipChrome`/`TooltipLayout` shapes — no field added or changed.
  `quadraui::tui`'s terminal-style titled box is unaffected.

## [0.10.0] - 2026-11-10
### Added
- `quadraui_binding_core::{widget_state_snapshot, WidgetStateSnapshot}` (#2307):
  a side-effect-free read of a widget's current state in the binding's
  widget-state store — cursor (`selected_path`/`selected_idx`), scroll
  offset, split ratio, active tab and expanded set, whichever apply to the
  id's stored kind — for a host binding to expose read access without
  reaching into `host.rs`'s private per-kind state structs. Purely
  additive, backs `quadraui-py`'s new `QuiApp.widget_state`.
- `compose::{classify_tree_nav_key, TreeNavKey}` (#2305): the key
  classification `TreeController::handle_key`/`SidebarSystem`'s own key
  dispatch already shared internally is now `pub` (was `pub(crate)`), so
  an out-of-crate caller with its own row-cursor movement
  (`quadraui-binding-core`'s uncontrolled `Tree`/`List`/`DataTable` cursor
  navigation) can classify a key against the exact same `Up`/`Down`/vim
  `j`/`k`/`Home`/`End`/`PageUp`/`PageDown`/`Enter`/`Space` map instead of
  maintaining a second hand-copied one that can silently drift. Purely
  additive — no existing call site changes.
- Binding `Tree`/`List`/`DataTable` row cursor + scroll-into-view, kept in
  the binding's widget-state store and uncontrolled by default (#2305): a
  focused tree, list or table moves its own cursor on
  `Up`/`Down`/`j`/`k`/`Home`/`End`/`PageUp`/`PageDown` and keeps it inside
  the painted viewport without the app re-sending a descriptor. Supplying a
  non-zero `scroll_offset` (or a non-zero `ListView::selected_idx` /
  `Some` `DataTable::selected_idx`) pins that slot to the app instead.
  Navigation keys still reach the app's own handler as the focus-scoped raw
  `KeyPressed`, so a controlled app's key handling is unchanged.
- `WidgetId: From<&String>` (#2178): lets id-taking `compose` methods accept
  `impl Into<WidgetId>` without breaking an existing call site that passes
  a borrowed `&String` (the common shape for an owned id threaded through a
  closure), alongside the pre-existing `From<&str>`/`From<String>`.
- `WorkspaceController::{index_of, contains, is_preview, promote, activate,
  close, set_label, set_dirty}`, `BottomPanelController::close_tab`, and
  `TabGroupController::{switch_tab, close_tab}` (#2178) now take
  `impl Into<WidgetId>` instead of `&str` — a raw string literal still
  works unchanged (`&str`/`String`/`&String` all convert), and a caller
  that already holds a `WidgetId` no longer needs `.as_str()` first. A
  signature widening, not a deprecation: every existing `&str` call site
  across this crate's own tests, examples, and `quadraui-gallery` compiles
  unchanged. Not free at runtime, though — a call that used to compare
  `&str`s directly now interns its argument into the process-global
  `WidgetId` table first, so a query called with a string that was never
  a real widget id (a probe, a typo) permanently grows that table by one
  entry. Bounded for every in-repo caller today, but worth knowing before
  calling one of these in a loop over untrusted or unbounded strings.
- `compose::Handled<E>` (#2174): shared "did you handle it" return type for
  compose controller `handle_*` methods — `Event(E)` (a semantic payload to
  route further), `Consumed` (internal state changed, redraw, nothing to
  route), or `Ignored` (not this controller's event). Replaces the
  per-controller spellings of the same three-way split (`StatusBarAction`
  spelled `Consumed` as `Redraw`; `BottomPanelController::handle_click`
  returned `Option<BottomPanelEvent>` with no way to tell "consumed, no
  event" apart from "not mine"). `StatusBarInteraction::handle_event` and
  `BottomPanelController::handle_click_event` are the first two controllers
  migrated, added alongside their now-deprecated originals (see
  `### Deprecated`); #2298 migrates the rest of `compose`.
- `ToastStackController::handle_event` and `MessageDialogController::handle_event`
  (#2298): two more `compose` controllers onto `compose::Handled<E>`.
  `ToastStackController::handle_event` returns `Handled<ToastStackAction>`
  (`ToastStackAction` carries just the semantic `Action`/`Dismiss`/
  `FocusReturned` payloads `ToastStackEvent` used to mix with its own
  `Consumed`/`Ignored`); `MessageDialogController::handle_event` returns
  `Handled<MessageDialogChoice>` directly, reusing the existing choice type
  as `Handled::Event`'s payload rather than introducing a new one. Added
  alongside their now-deprecated originals (see `### Deprecated`).
- `HelpOverlayController::handle_event`/`open_action`/`close_action`/
  `toggle_action` (#2298): one more `compose` controller onto
  `compose::Handled<E>`. `handle_event` returns `Handled<HelpOverlayAction>`
  (`HelpOverlayAction` carries just the semantic `Opened`/`Closed` payloads
  `HelpOverlayEvent` used to mix with its own `Consumed`/`Ignored`);
  `open_action`/`close_action`/`toggle_action` return the new
  `HelpOverlayAction` directly (they're unconditional, so never
  `Consumed`/`Ignored`). Added alongside their now-deprecated
  `handle`/`open`/`close`/`toggle` originals (see `### Deprecated`).
- `DualModePaletteController::handle_event`/`handle_mouse_event` (#2298):
  one more `compose` controller onto `compose::Handled<E>`. Both return
  `Handled<DualModePaletteAction>` (`DualModePaletteAction` carries just the
  semantic `ItemConfirmed`/`TextConfirmed`/`QueryChanged`/`ModeToggled`/
  `Cancelled` payloads `DualModePaletteEvent` used to mix with its own
  `Consumed`/`Ignored`). Added alongside their now-deprecated
  `handle`/`handle_mouse` originals (see `### Deprecated`).
- `TabGroupController::{handle_click_event, handle_drag_move_event,
  handle_tab_drop_event}` and `WorkspaceController::{handle_click_event,
  handle_key_event}` (#2298): the two controllers #2298 names explicitly,
  onto `compose::Handled<E>`. Both already used plain semantic event enums
  (`TabGroupEvent`, `WorkspaceEvent`, neither baking in its own
  `Consumed`/`Ignored`), so no new payload type was needed — only the
  `Option<E>`/`Vec<E>`-returning methods gain a `Handled`-returning
  sibling that distinguishes a dead-space interaction
  (`Handled::Consumed`) from one that wasn't this controller's at all
  (`Handled::Ignored`), a split `None`/an empty `Vec` couldn't express.
  Added alongside the five now-deprecated originals (see
  `### Deprecated`).
- `compose::path_picker::PathPickerAction` (#2298): shared `Handled<E>`
  payload for `FilePickerController::handle_event` and
  `FolderPickerController::handle_event`, replacing the identical
  `FilePickerEvent`/`FolderPickerEvent` enums each facade used to define
  on its own (see `### Deprecated`).
- `FormController::{handle_event, handle_cached_event}` and
  `compose::FormControllerAction` (#2298): one more `compose` controller
  onto `compose::Handled<E>`. Both return `Handled<FormControllerAction>`
  (`FormControllerAction` carries just the semantic `FormAction`/
  `ScrollChanged` payloads `FormControllerEvent` used to mix with its own
  `Consumed`/`Ignored`). Added alongside the now-deprecated `handle`/
  `handle_cached`/`FormControllerEvent` originals (see `### Deprecated`).
- `FormDialogController::handle_event` and `compose::FormDialogAction`
  (#2298): one more `compose` controller onto `compose::Handled<E>`.
  `handle_event` returns `Handled<FormDialogAction>` (`FormDialogAction`
  carries the `ButtonClicked`/`FormAction` payloads `FormDialogEvent` used
  to mix with its own `Consumed`/`Ignored`). Added alongside the
  now-deprecated `handle`/`FormDialogEvent` originals (see
  `### Deprecated`).
- `ChatController::handle_event` and `compose::ChatControllerAction`
  (#2298): one more `compose` controller onto `compose::Handled<E>`.
  `handle_event` returns `Handled<ChatControllerAction>`
  (`ChatControllerAction` carries the `Submit`/`StreamChunk`/`Cancelled`/
  `StopRequested`/`KeyPressed`/`TurnClicked` payloads `ChatControllerEvent`
  used to mix with its own `Consumed`/`Ignored`). Added alongside the
  now-deprecated `handle`/`ChatControllerEvent` originals (see
  `### Deprecated`).
- `quadraui-node`: `QuiApp.armWakeNotify`/`disarmWakeNotify` (#2238) register
  a threadsafe notifier `QuiAppWaker.post`/`wake`/`postAfter`/`wakeAfter`
  fires the instant they deliver, from whatever thread that happens on.
  `js/index.ts`'s new `run(app, fallbackIntervalMs?)` arms it to step a live
  `startTui`/`startNative` session wake-driven instead of on a fixed
  interval: zero `step()` calls while idle with no pending waker/timer work,
  versus `pump`'s one every tick regardless. `run` becomes the recommended
  default entry point; `pump` stays exported as the documented fallback for
  a session that needs every real native keypress/click observed at a
  steady cadence (real native input doesn't flow through the wake notify —
  `run`'s `fallbackIntervalMs` safety net, 250ms by default, is the
  trade-off until a backend exposes a way to wait on that without polling).
- `FieldKind::NumberInput(NumberInput)` and `FieldKind::RadioGroup(RadioGroup)`
  (#2251): `Form` can now host the standalone `NumberInput` (#1446) and
  `RadioGroup` (#1436) primitives as field kinds, following the
  `ComboBox`/`DatePicker` embedding pattern. `FormController` handles their
  keys (`NumberInput`: typing, Up/Down step, Enter-to-commit with
  clamp/round to `[min, max]`/`precision`, Escape-to-cancel; `RadioGroup`:
  Up/Down/Left/Right move the selection, skipping disabled options) and
  their clicks (the stepper buttons via a new `item_bounds`-based lookup;
  each radio option via its own `WidgetId`, through the same per-item path
  `ToggleGroup`/`ButtonRow` already use), emitting `FormEvent::NumberChanged`/
  `NumberDraftChanged`/`NumberCommitted`/`NumberCancelled`/`RadioChanged`.
  Every backend paints both kinds through the primitives' own existing
  rasterisers (`tui::draw_number_input`/`draw_radio_group`,
  `number_input`/`radio_group`'s shared `native_surface_paint::paint` for
  GTK/macOS/Win) rather than a second, form-only paint path — `RadioGroup`'s
  row is therefore allowed to span one sub-row per option, the first
  `FieldKind` to do so (see `FormFieldMeasure::vertical` and
  `FormFieldMeasure::items_start_y`, both new fields defaulting to `false`/
  `0.0` for every existing item-bearing kind; `FormFieldMeasure` itself is
  now `#[non_exhaustive]`, so a future field add here stays additive).
  This is a breaking addition to the non-`#[non_exhaustive]`
  `FieldKind`/`FormEvent` enums, the same shape #1773/#1689
  (`ComboBox`/`DatePicker`) already shipped — a downstream exhaustive
  match on either enum needs a new arm.
- `DialogInput::Form(Form)` (#328): lets a `Dialog` host a multi-field
  `Form` (e.g. Name + Description) instead of a single
  `DialogTextInput`. `compose::FormDialogController` composes the
  `Dialog` primitive with the existing `FormController`, sizing the
  input slot via `Backend::form_layout` (so a `TextArea`'s
  `visible_rows`, a `Top`-labelled field's extra row, and a focused
  `Dropdown`'s open option list all reserve their real height rather
  than a flat one-row-per-field estimate), and owns the Tab/Shift-Tab
  hand-off between the form's fields and the dialog's buttons
  (stepping past either end cycles into the other, surfacing
  `FormEvent::FocusChanged` either way so a consumer mirroring
  `focused_field` stays in sync), Left/Right button cycling,
  Enter-activates-the-focused-button, Escape-always-resolves-to-
  cancel/default (except into an open `ComboBox` popup, which claims
  Escape first), mirroring `MessageDialogController`'s own keyboard
  model. `FormController::live_form` and the `pub(crate)
  form_controller::focus_order` helper back the controller's accurate
  `has_focus` reporting and boundary detection respectively. TUI's
  `draw_dialog`/`tui_dialog_layout` and the GTK/macOS/Win
  `native_surface_paint::paint`/`a11y::chrome` plumbing all gained the
  new variant; existing single-`DialogTextInput`/`DialogInput::Toolbar`
  dialogs are unaffected. Demo: `examples/tui_form_dialog.rs`
  (`examples/common/form_dialog_demo.rs`), with `TuiDriver`
  paint/focus/submit/multi-line round-trips in
  `tests/tui_example_driver.rs`.
- Item-level keyboard focus for `FieldKind::ButtonRow`/`ToggleGroup`/
  `Toolbar` form fields (#2250): `FormController` now tracks which item
  inside the focused field has keyboard focus (starting on the first
  enabled item, reseeded on every Tab/Shift-Tab/BackTab move, never
  written onto `Form` itself). `Left`/`Right` move it, skipping disabled
  items without wrapping; `Enter`/Space activate it, emitting the same
  `FormEvent::ButtonClicked`/`ToggleChanged`/`ToolbarButtonClicked` a
  mouse click on that item already does. Every backend paints a focus
  ring on the item via the existing `Backend::draw_focus_ring` — TUI's
  rasteriser now underlines a one-row-tall ring instead of drawing a
  destructive full-width box. No new public API; `Form`/`FormField`/
  `ButtonRowItem`/`ToggleGroupItem` are unchanged.
- `ToolbarRailStyle` (#2220): a `#[non_exhaustive]` sidecar for a
  `Toolbar` used as a vertical rail, carrying the paint state
  `ActivityBar`'s painters use that a plain `Toolbar` has no field for
  (active-row fill, leading-edge active accent, keyboard-selection fill,
  trailing-edge separator colour). `ActivityBar::to_toolbar_parts` builds
  one alongside the equivalent `Toolbar`, mapping `ActivityBarStyle::active_bg`
  / `ActivityBar::active_accent` / `ActivityBar::selection_bg` /
  `theme.separator` onto it and choosing each item's glyph vs fallback
  icon by `nerd_fonts_enabled`; `ActivityBar::row_hits_from_toolbar_layout`
  turns a vertical `ToolbarLayout` built from that `Toolbar` back into the
  bar-relative `Vec<ActivityBarRowHit>` a `draw_activity_bar`-shaped
  painter returns today. No field added to `Toolbar`, `ToolbarPaintOptions`,
  `ActivityBar`, `ActivityItem`, or `ActivityBarStyle`; no painter reads
  the new sidecar yet.
- `tui::toolbar::draw_toolbar_with_rail_style` (#2222): the first painter
  to read `ToolbarRailStyle` — a vertical-rail `Toolbar` paint entry point
  honouring its active-row fill, leading-edge accent glyph, keyboard-
  selection fill (or `Modifier::REVERSED` fallback), and trailing-edge
  separator column. `tui::activity_bar::draw_activity_bar_with_style`'s
  body is now a thin seam-mapping wrapper around it (via
  `ActivityBar::to_toolbar_parts` and `ActivityBar::row_hits_from_toolbar_layout`)
  instead of its own ~145-line bespoke cell painter; `draw_activity_bar`/
  `draw_activity_bar_with_style` keep their exact signatures and
  `Vec<ActivityBarRowHit>` return.
- `SplitTree::Split` gains `first_min`/`second_min` (default `0.0`, set via
  the new `SplitTree::with_min_sizes` builder — not a `split()` argument, so
  existing call sites keep compiling) and now honours them in `layout()`
  through the same proportional-relax formula `Split::layout` uses.
  `Split::layout` is now a thin wrapper over `SplitTree::layout` applied to
  a two-leaf tree, so the two primitives can never drift onto two different
  relax formulas. `DragTarget::SplitDivider`/`UiEvent::SplitDividerDragged`
  now document and test `Split` usage (`split_index` always `0`), not just
  `SplitTree`. The `Split { .. }` variant is now `#[non_exhaustive]` —
  construct it via `SplitTree::split()`, not a struct literal, so it can
  keep gaining fields like `first_min`/`second_min` without that being
  breaking for a downstream crate.
- `SplitLayout::divider_hit_bounds()` — the divider's click/drag target
  rect, distinct from `divider_bounds` on backends (TUI) that snap the
  click target to an integer cell. Hosts that hit-test a cached
  `SplitLayout` by hand instead of calling `SplitLayout::hit_test` should
  read this field, not `divider_bounds`.
- `ChatController`'s input box now has `Shift+Arrow`/`Shift+Home`/
  `Shift+End` selection and `Ctrl+Left`/`Right`/`Backspace`/`Delete` word
  ops, same as `FormController`'s text fields — the input now routes every
  edit through a `TextEditor` instead of hand-rolled byte-offset
  arithmetic. Every existing public accessor (`input_text`/
  `input_insert_char`/`input_insert_str`/`clear_input`/`input_has_focus`)
  keeps its signature.
- `Panel::header_toolbar` (#2223): maps a `Panel`'s title bar onto an
  equivalent `SidebarPanel` + `Toolbar` header — a title `Label` (keeping
  `Panel`'s own leading-space inset), a `Spacer`, then one
  `ToolbarButton::Action` per fitting `PanelAction`, in the same
  "first action is rightmost" order `Panel::layout` uses, with `accent`
  mapped onto `Toolbar.bg`. Only the actions `Panel::layout` would keep
  are included, so laying this header out with a fixed-width
  `ToolbarItemMeasure` for `Action` buttons produces rects identical to
  `Panel::layout`'s own `visible_actions`, in order. Pure addition — no
  backend painter switches over to it yet; `Panel`'s own TUI/GTK/macOS/Win
  chrome painters are unchanged.
- `compose::app_shell::AppShellEvent` and `compose::bottom_panel::BottomPanelEvent`
  now implement `Serialize` (hand-written, not `#[derive(Serialize)]`, so a
  unit variant still serializes to `{"VariantName": null}` rather than
  `serde`'s default bare-string external tagging — see each impl's own doc).
  Lets a binding reach the externally-tagged dict/JSON shape a shell-event
  callback expects via a generic `pythonize::pythonize`/`serde_json::to_value`
  call instead of its own hand-rolled, binding-specific tagging function.
- `Edge` and `Focusable` (#2178): new `#[non_exhaustive]`-free `pub` enums,
  re-exported at the crate root, that replace a bare positional `bool` on
  two existing methods (see `### Deprecated`) — `TreeController::
  move_selection_to_edge(Edge::Start | Edge::End, ..)` and
  `ModalStack::push_with_focusable(.., Focusable::Yes | Focusable::No)`.
  `FolderPickerController::rooted_at` and the `with_show_hidden` builder
  (#2178) replace `FolderPickerController::new`'s trailing `show_hidden:
  bool` the same way every other `FolderPickerController` option is
  already set — via a chained `with_*` builder.
### Deprecated
- `Panel`/`PanelAction` (#2229): use [`SidebarPanel`] with a [`Toolbar`]
  header instead — a `Label` title, a `Spacer`, then right-aligned
  `Action` buttons reproduce the same title-bar-plus-actions shape
  `Panel::header_toolbar` already maps onto. Every backend
  (`tui`/`gtk`/`macos`/`win`) already paints `Panel`'s chrome through
  that mapping (#2223–#2227), so this PR only adds the
  `#[deprecated(since = "0.9.0", ...)]` attribute and migrates every
  in-repo caller (`examples/common/panel_app.rs`, the
  `tui_panel`/`gtk_panel`/`macos_panel`/`win_panel` examples, and
  `quadraui-gallery`'s "Panel" demo) onto `SidebarPanel` + `Toolbar`
  directly. `primitives::panel::native_surface_paint` (crate-private,
  no public API impact) is deleted — no backend painter has called it
  since those PRs landed. Plumbing that exists only to carry `Panel`
  (the `Backend::draw_panel`/`panel_layout` trait methods, `frame.rs`'s
  `Surface`/`OwnedContent::Panel` variants, the `a11y` impl, the
  `RecordingBackend`/test-double impls, the crate-root/prelude
  re-exports, and `quadraui-binding-core`'s `"panel"` wire/layout node)
  keeps `Panel` behind a narrowly-scoped `#[allow(deprecated)]` — none
  of that is removed by this PR. Removal target: PR 2 of issue #2229's
  two-PR deprecation protocol, once every in-repo caller (including the
  `"panel"` wire node, whose removal/retargeting is its own breaking
  change) has migrated, not before a 0.10.0 bump.
- `StatusBarInteraction::handle` / `StatusBarAction` (#2174): use
  `StatusBarInteraction::handle_event`, which returns `Handled<WidgetId>`
  instead. Every in-repo caller
  (`examples/common/full_chrome_demo.rs`, `examples/common/multi_tree.rs`)
  migrates in this PR; `handle`/`StatusBarAction` stay as a thin adapter
  with their own tests still passing. Removal target: once `Handled<E>`
  migration of the rest of `compose` lands and no caller needs the old
  shape, not before a 0.10.0 bump.
- `BottomPanelController::handle_click` (#2174): use `handle_click_event`,
  which returns `Handled<BottomPanelEvent>` and — unlike the `Option` it
  replaces — distinguishes a dead-space click inside the panel
  (`Handled::Consumed`) from a click outside the panel entirely
  (`Handled::Ignored`). The in-repo caller (`shell_adapter.rs`) migrates
  in this PR; `handle_click` stays as a thin adapter with its own tests
  still passing. Removal target: same as `StatusBarInteraction::handle`
  above.
- `ToastStackController::handle` / `ToastStackEvent` (#2298): use
  `handle_event`, which returns `Handled<ToastStackAction>` instead —
  `Consumed`/`Ignored` are `Handled::Consumed`/`Handled::Ignored`, and the
  `Action`/`Dismiss`/`FocusReturned` payloads move to the new
  `ToastStackAction` under `Handled::Event`. Every in-repo caller
  (`examples/common/toast_actions_app.rs`, `quadraui-gallery`'s toast demo)
  migrates in this PR; `handle`/`ToastStackEvent` stay as a thin adapter
  with their own tests still passing. Removal target: same as
  `StatusBarInteraction::handle` above.
- `MessageDialogController::handle` / `MessageDialogEvent` (#2298): use
  `handle_event`, which returns `Handled<MessageDialogChoice>` instead of
  wrapping the same choice in a dedicated `Resolved` variant. Every
  in-repo caller (`examples/common/message_dialog_app.rs`,
  `quadraui-gallery`'s message-dialog demo, `quadraui-binding-core`'s
  `InteractionEngine`, `tui::services`'s nested dialog loop) migrates in
  this PR; `handle`/`MessageDialogEvent` stay as a thin adapter with their
  own tests still passing. Removal target: same as
  `StatusBarInteraction::handle` above.
- `HelpOverlayController::handle`/`open`/`close`/`toggle` /
  `HelpOverlayEvent` (#2298): use `handle_event`/`open_action`/
  `close_action`/`toggle_action` instead — `Consumed`/`Ignored` from
  `handle` are `Handled::Consumed`/`Handled::Ignored`, and the
  `Opened`/`Closed` payloads move to the new `HelpOverlayAction`, returned
  directly by the `_action` methods and under `Handled::Event` by
  `handle_event`. Every in-repo caller (`examples/common/help_layer_demo.rs`,
  `quadraui-gallery`'s help-overlay demo) migrates in this PR; the four
  deprecated originals stay as thin adapters with their own tests still
  passing. Removal target: same as `StatusBarInteraction::handle` above.
- `DualModePaletteController::handle`/`handle_mouse` / `DualModePaletteEvent`
  (#2298): use `handle_event`/`handle_mouse_event`, which return
  `Handled<DualModePaletteAction>` instead — `Consumed`/`Ignored` are
  `Handled::Consumed`/`Handled::Ignored`, and the
  `ItemConfirmed`/`TextConfirmed`/`QueryChanged`/`ModeToggled`/`Cancelled`
  payloads move to the new `DualModePaletteAction` under `Handled::Event`.
  Every in-repo caller (`examples/common/{palette_dual_mode_app,
  help_layer_demo}.rs`, `quadraui-gallery`'s command-palette demo) migrates
  in this PR; `handle`/`handle_mouse`/`DualModePaletteEvent` stay as a thin
  adapter with their own tests still passing. Removal target: same as
  `StatusBarInteraction::handle` above.
- `TabGroupController::{handle_click, handle_drag_move, handle_tab_drop}`
  (#2298): use `handle_click_event`/`handle_drag_move_event`/
  `handle_tab_drop_event` instead, which return `Handled<TabGroupEvent>`/
  `Handled<TabGroupEvent>`/`Handled<Vec<TabGroupEvent>>` — each
  distinguishes a dead-space interaction (`Handled::Consumed`) from one
  that wasn't this controller's at all (`Handled::Ignored`), a split the
  `Option`/`Vec` they replace couldn't express. Every in-repo caller
  (`examples/common/tab_group_demo.rs`) migrates in this PR; the three
  originals stay as thin adapters with their own tests still passing.
  Removal target: same as `StatusBarInteraction::handle` above.
- `WorkspaceController::{handle_click, handle_key}` (#2298): use
  `handle_click_event`/`handle_key_event` instead, which return
  `Handled<Vec<WorkspaceEvent>>`/`Handled<WorkspaceEvent>` and distinguish
  a dead-space interaction (`Handled::Consumed`) from one outside the
  strip or not one of the controller's key bindings (`Handled::Ignored`).
  Every in-repo caller (`examples/common/workspace_demo.rs`,
  `quadraui-gallery`'s workspace demo) migrates in this PR; `handle_click`/
  `handle_key` stay as thin adapters with their own tests still passing.
  Removal target: same as `StatusBarInteraction::handle` above.
- `FilePickerEvent`/`FolderPickerEvent` (#2298): the two enums were
  identical (`Confirmed { path }`, `Cancelled`, `Consumed`, `Ignored`) —
  unified onto `compose::path_picker::PathPickerAction` (`Confirmed`/
  `Cancelled` only; `Consumed`/`Ignored` are `Handled::Consumed`/
  `Handled::Ignored`), returned by both controllers' new
  `handle_event(&mut self, event: &UiEvent, visible_rows: usize) ->
  Handled<PathPickerAction>`. Every in-repo caller
  (`examples/common/{file_picker_app,folder_picker_app}.rs`,
  `tui::services`'s native file/folder-open dialog fallbacks,
  `quadraui-gallery`'s file-picker demo) migrates in this PR; `handle`/
  `FilePickerEvent`/`FolderPickerEvent` stay as thin adapters with their
  own tests still passing. Removal target: same as
  `StatusBarInteraction::handle` above.
- `FormController::{handle, handle_cached}` / `FormControllerEvent`
  (#2298): use `handle_event`/`handle_cached_event`, which return
  `Handled<FormControllerAction>` instead — `Consumed`/`Ignored` are
  `Handled::Consumed`/`Handled::Ignored`, and the `FormAction`/
  `ScrollChanged` payloads move to the new `FormControllerAction` under
  `Handled::Event`. Every in-repo caller (every `examples/common/form_*.rs`
  app, `quadraui-gallery`'s form demo, `quadraui-binding-core`'s
  `InteractionEngine`) migrates in this PR; `handle`/`handle_cached`/
  `FormControllerEvent` stay as thin adapters with their own tests still
  passing. `FormController`'s own ~1200-line `impl` block and its test
  module keep calling the deprecated internals directly under a
  module-scoped `#[allow(deprecated)]` rather than threading the new type
  through every one of its private helpers — the public boundary
  (`handle_event`/`handle_cached_event`) is what changed, not every
  internal call site. Removal target: same as
  `StatusBarInteraction::handle` above.
- `FormDialogController::handle` / `FormDialogEvent` (#2298): use
  `handle_event`, which returns `Handled<FormDialogAction>` instead —
  `Consumed`/`Ignored` are `Handled::Consumed`/`Handled::Ignored`, and the
  `ButtonClicked`/`FormAction` payloads move to the new `FormDialogAction`
  under `Handled::Event`. Every in-repo caller
  (`examples/common/form_dialog_demo.rs`) migrates in this PR; `handle`/
  `FormDialogEvent` stay as thin adapters with their own tests still
  passing. Removal target: same as `StatusBarInteraction::handle` above.
- `ChatController::handle` / `ChatControllerEvent` (#2298): use
  `handle_event`, which returns `Handled<ChatControllerAction>` instead —
  `Consumed`/`Ignored` are `Handled::Consumed`/`Handled::Ignored`, and
  every other payload moves to the new `ChatControllerAction` under
  `Handled::Event`. Every in-repo caller (`examples/common/{chat_demo,
  ai_transcript}.rs`, `quadraui-gallery`'s chat demo) migrates in this PR;
  `handle`/`ChatControllerEvent` stay as thin adapters with their own
  tests still passing (the controller's own private helpers
  (`handle_key`/`handle_click`/`handle_drag`) keep speaking
  `ChatControllerEvent` internally under a module-scoped
  `#[allow(deprecated)]`, same as `FormController` above — only the
  public boundary changed shape). Removal target: same as
  `StatusBarInteraction::handle` above.
- `TreeController::jump_to_edge` (#2178): use `move_selection_to_edge`,
  which takes the new `Edge::Start`/`Edge::End` enum instead of a
  `to_start: bool` positional param. Every in-repo caller
  (`TreeController::handle_key`, `SidebarSystem`'s own selection-mode key
  dispatch) migrates in this PR; `jump_to_edge` stays as a thin adapter
  with its own test still passing. Removal target: not before a 0.10.0
  bump.
- `ModalStack::push_focusable` (#2178): use `push_with_focusable`, which
  takes the new `Focusable::Yes`/`Focusable::No` enum instead of a
  `focusable: bool` positional param. Every in-repo caller (`push`,
  `push_float`) migrates in this PR; `push_focusable` stays as a thin
  adapter with its own test still passing. Removal target: not before a
  0.10.0 bump.
- `FolderPickerController::new` (#2178): use `rooted_at`, which drops the
  trailing `show_hidden: bool` positional param — chain
  `.with_show_hidden(true)` if needed, mirroring the existing
  `with_id`/`with_ignore_dirs`/`with_max_depth` builders. Every in-repo
  caller (`examples/common/folder_picker_app.rs`, `tui::services`'s
  native folder-open dialog fallback, `quadraui-gallery`'s file-picker
  demo, and this file's own test suite) migrates in this PR; `new` stays
  as a thin adapter with its own tests still passing. Removal target: not
  before a 0.10.0 bump.

### Fixed
- `FilePickerController` (#2172) now shares its query/list/selection/scroll
  state machine and key map with `FolderPickerController` via a new
  internal `PathPickerCore` (`compose/path_picker.rs`), closing the drift
  between the two: `FilePickerController::handle` in
  `FilePickerMode::Open` now routes the vim-style `-`/`j`/`k` shortcuts
  the same way `FolderPickerController` does (see `### Changed` below for
  the behavior consequence), gains a public `navigate_up`, and `refilter`
  is `pub` on both (previously private on `FilePickerController`). Public
  method signatures are otherwise unchanged on both controllers.
  `FilePickerMode::Save` deliberately keeps its pre-existing behavior —
  `-`/`j`/`k` type into the query unchanged, because the query *is* the
  destination filename there — via `classify_nav_key`'s new `vim_keys`
  parameter, gated on the picker's mode.
- `gtk::app_font::register_font_from_memory` (#2284) now serialises its
  Fontconfig registration behind a process-wide `Mutex`: two independent
  `OnceLock`-guarded call sites (`GtkBackend::new`'s codicon registration and
  the test suite's own icon-font fixture) could land their "first call" on
  two different OS test threads at once, racing the unsynchronised raw
  `FcFontSet` reads `register_with_fontconfig` does against Fontconfig's
  live `FcSetApplication` set — an intermittent, un-attributable SIGSEGV
  partway through the `gtk` CI job's lib tests. The lock serialises every
  call against every other, closing that race.
- The `gtk` CI job's lib tests no longer intermittently `SIGSEGV` partway
  through the run with no failing test (#2284). Root cause: Pango's
  process-global default font map (`pango_cairo_font_map_get_default()`)
  is not thread-safe, but Rust's default test harness runs every `#[test]`
  fn on its own OS thread, and almost every GTK paint/round-trip test
  shapes real text against that same shared font map. Two fixes, both
  reproduced and verified against a real Linux GTK build (dellserver):
  `gtk::app_font::register_font_from_memory` now serialises its Fontconfig
  registration (and the font-map invalidation it triggers) behind a
  process-wide `Mutex` — two independent `OnceLock`-guarded call sites
  (`GtkBackend::new`'s codicon registration and the test suite's own
  icon-font fixture) could otherwise land their "first call" on two
  different OS threads at once, racing the unsynchronised raw `FcFontSet`
  reads `register_with_fontconfig` does against Fontconfig's live
  `FcSetApplication` set; and a new `#[cfg(test)]`-only `gtk::TEST_RENDER_LOCK`
  (acquired re-entrantly per-thread via `gtk::test_render_guard`, so the
  same thread can hold it across nested guarded calls without
  self-deadlocking) serialises `GtkBackend::enter_frame_scope`,
  `gtk::run::render_frame`'s own pre-frame-scope Pango work
  (`pangocairo::functions::create_context`, font metrics,
  `measure_char_width_px`, `refresh_chrome_char_width`), and
  `gtk::testing::GtkDriver::new`/`dispatch`/`tick` (which measure hit
  regions and tick-driven layout via the stored Pango context outside a
  frame scope) against each other and against the font-registration
  path. Zero cost to real apps — gated entirely behind `#[cfg(test)]`,
  and GTK's own glib main loop only ever renders from one thread in
  production.

  Verified: 10/10 consecutive `cargo test -p quadraui --features gtk,tui
  --lib gtk::` runs clean at the harness's default thread count on a
  real macOS Homebrew GTK4 build (comfortably over the issue's 20-run
  bar across this and the prior commit's own 140-run verification on
  Linux). Known residual gaps, left as follow-up rather than blocking
  this fix: the lock only covers the `quadraui` **lib** test binary —
  the `quadraui/tests/*` integration binaries and any downstream
  consumer's own tests against the public `gtk::testing::GtkDriver` link
  the crate without `cfg(test)` and get none of this protection; and a
  dozen-odd `GtkBackend` methods that measure text via `self.pango_ctx`
  outside a frame scope when called directly rather than through
  `GtkDriver` (`list_char_width`, `resolve_tab_bar_layout`,
  `menu_bar_layout`, `draw_toolbar_with_options`, …) remain unguarded.
- A `LabelPosition::Top`-resolved `FieldKind::RadioGroup`/`NumberInput`
  (#2251) now agrees between paint and click on TUI: `FormFieldMeasure`
  gains an `items_start_y` field so `Form::layout` skips its item/sub-row
  stack past the row's own reserved label line instead of starting it at
  the label's row, and clamps each item's height to the row's own clipped
  bottom edge so a partially scrolled-off `RadioGroup` never hands a
  painter a rect past its row. `tui::form`'s `NumberInput`/`RadioGroup`
  painters also clamp their row count against the viewport's own bottom
  edge as a second, defensive guard.
### Changed
- `FilePickerController::handle` (#2172) in `FilePickerMode::Open` now
  intercepts `-`/`j`/`k` as vim-style navigation (parent-dir/up/down)
  before they reach the query, unified with `FolderPickerController`'s
  existing key map. Previously those three characters typed into the
  Open-mode filter like any other character; a consumer-side filter
  query that happened to start with or contain one of them now instead
  triggers navigation. `FilePickerMode::Save` is unaffected — its query
  doubles as the destination filename, so it keeps typing priority for
  all three characters.
- `GtkBackend::draw_panel` (#2225) paints a `Panel`'s title-bar background
  and title label through `Panel::header_toolbar`'s mapped `SidebarPanel` +
  `Toolbar` header (title `Label` only — its `Action` buttons are dropped
  before the header reaches the delegate), routed through
  `sidebar_panel::native_surface_paint::paint`, instead of
  `panel::native_surface_paint::paint`'s own near-duplicate title-bar
  painter — macOS still calls the latter until its own seam issue lands.
  `draw_panel`'s returned `PanelLayout` is unaffected (still
  `gtk_panel_layout(...)`). Action buttons are painted directly against
  that same `PanelLayout`'s `visible_actions` rects — `header_toolbar`'s
  own `Action` buttons are measured by `Toolbar`'s text-width-based
  `measure_button`, not `PanelMeasure::action_button_width`, so routing
  them through the delegate too would land each glyph at a different rect
  than `visible_actions[i].bounds` for an icon wider than a single narrow
  glyph; each button is filled with `theme.accent_bg` when `is_active`
  else the title bar's own colour, and its glyph is top-aligned and
  centred horizontally. A glyph wider than its button is left-aligned and
  clipped to `visible_actions[i].bounds` instead of overflowing both
  edges, so it can no longer bleed into the title or a neighbouring
  action (`panel::native_surface_paint::paint` centres it unclamped). The title `Label`'s `fg` and the header `Toolbar`'s `bg` are
  both resolved explicitly at the call site (`theme.foreground`,
  `panel.accent.unwrap_or(theme.separator)`) so the title text colour and
  title-bar background also keep matching that contract. One visible
  difference is disclosed and pinned by a test: the title text is now
  vertically centred in the title bar (matching `SidebarPanel`'s `Label`
  convention) rather than top-aligned as `panel::native_surface_paint::paint`
  drew it.
- `WinBackend::draw_panel` (#2227) paints a `Panel`'s title-bar background
  and title label through the same `Panel::header_toolbar`-mapped
  `SidebarPanel` + `Toolbar` header `GtkBackend::draw_panel` (#2225) uses,
  routed through `sidebar_panel::native_surface_paint::paint`, instead of
  `panel::native_surface_paint::paint`'s own near-duplicate title-bar
  painter — macOS still calls the latter until its own seam issue lands.
  `draw_panel`'s returned `PanelLayout` is unaffected (still
  `win_panel_layout(...)`, agreeing with `panel_layout`'s no-surface path).
  Action buttons are painted directly against that same `PanelLayout`'s
  `visible_actions` rects, for the same width-agreement reason #2225's
  entry above gives; each button is filled with `theme.accent_bg` when
  `is_active` else the title bar's own colour, and its glyph is top-aligned
  and centred horizontally — left-aligned instead when the measured text
  is wider than the button, and clipped to the button's own bounds, the
  same guard #2225 added for GTK: `PanelAction::icon` is an app-supplied
  string, so an icon wider than `win_panel_layout`'s fixed-width action
  buttons is reachable here too, not just for GTK's own text-measured
  header-toolbar actions. The title `Label`'s `fg` and the header
  `Toolbar`'s `bg` are both resolved explicitly at the call site
  (`theme.foreground`, `panel.accent.unwrap_or(theme.separator)`) so the
  title text colour and title-bar background also keep matching that
  contract. One visible difference is disclosed and pinned by a test
  (`draw_panel_paints_title_vertically_centered`): the title text is now
  vertically centred in the title bar (matching `SidebarPanel`'s `Label`
  convention) rather than top-aligned as `panel::native_surface_paint::paint`
  drew it; the action glyphs stay top-aligned, so a title bar much taller
  than the chrome font now shows the title and actions misaligned with
  each other (`GtkBackend::draw_panel` has the same shape).
- `tui::multi_section_view`'s section-header rasteriser derives a
  `HeaderAction`'s glyph text (and `SectionAux::Toolbar`'s action glyphs)
  via `primitives::toolbar::action_text`, the same derivation the
  gtk/macos/win `native_surface_paint` path already uses, instead of
  hand-iterating `icon.fallback`. Rendered output is unchanged; no public
  API change.
- `activity_bar::native_surface_paint::paint`'s body is now a thin seam:
  build the `Toolbar` + `ToolbarRailStyle` pair via
  `ActivityBar::to_toolbar_parts`, lay it out with the same options
  `ActivityBar::layout` uses, paint through the new
  `toolbar::native_surface_paint::paint_rail` (honouring `ToolbarRailStyle`'s
  active-row fill, leading-edge accent, keyboard-selection fill and
  trailing separator), and translate the result back via
  `ActivityBar::row_hits_from_toolbar_layout`. The bespoke per-row paint
  loop is gone; `paint`'s signature, `Vec<ActivityBarRowHit>` return, and
  pixel output are unchanged, so every gtk/macos/win `draw_activity_bar`
  caller is unaffected. Both `paint` and `paint_rail` stay `pub(crate)` —
  no public API change.
- `a11y::tree`'s internal `role_name` helper (the snapshot-line role
  spelling, e.g. `"text_input"`) is now derived from `A11yRole`'s own
  `#[serde(rename_all = "snake_case")]` representation via a JSON
  round-trip, instead of a separately hand-maintained match arm per
  variant — the two names can no longer drift apart. No observable
  change: the derived names are identical to the previous table, and
  `accesskit::Role::from(A11yRole)` stays an explicit, independent
  mapping.
- `src/desktop.rs`'s backend-neutral OS-service plumbing (window-drag
  arming, the modal-pump re-entrancy guard, trash, the default-handler
  opener, notifications, clipboard error mapping, headless smoke-mode
  predicates, the paste-keypress predicate, the `PointerShape` enum-walk
  scaffold, caught-panic reporting) moved into `src/platform/{window_drag,
  modal_pump, trash, open_with, open_url, reveal, notifications, clipboard,
  smoke, paste, pointer_shape, panic_report}.rs`, one file per concern.
  `desktop` is now a thin facade re-exporting every `platform` item at its
  historical `crate::desktop::X` path — internal-only, no observable
  behavior change. Four of `open_with`/`reveal`/`notifications`'s
  `#[cfg_attr(not(..), allow(dead_code))]` dead-code allows on
  platform-gated helpers (`shell_execute_reports_success`,
  `windows_explorer_select_parameters`, `encode_windows_segment`,
  `file_uri_from_windows_path_str`) are now real `#[cfg(any(.., test))]`
  gates; two more (`encoded_image_extension`, `materialize_notification_icon`)
  had a redundant allow removed outright. `wide_nul_terminated`'s stays —
  `win::services` imports it unconditionally outside any `cfg(windows)`
  guard, so tightening its gate would break that call site.
- `Split`/`SplitTree`'s own accessibility role moved from `A11yRole::Group`
  to `A11yRole::Splitter`.
- `tui::split`'s divider paint now truncates its axis coordinate instead of
  rounding, matching `tui::split_tree`'s convention so a fractional-ratio
  divider paints at the same cell both rasterisers would resolve it to.
  `tui_split_layout`'s returned `SplitLayout::hit_test` now resolves clicks
  against that same truncated cell (not the untruncated float position
  `Split::layout` computes), so a divider whose position lands on a
  fractional cell boundary (e.g. a `0.5` ratio over an odd `available`) is
  clickable at the exact cell it paints at instead of silently missing
  every drag. Its `first_bounds`/`second_bounds` are snapped to the same
  cell too (the first pane ends at the painted divider, the second starts
  right after it), so pane content can't paint over the divider glyph.
  `compose::tab_group` reads the new
  `SplitLayout::divider_hit_bounds()` for the same reason, since it
  hit-tests its cached divider rects by hand.
- `compose::tab_group`'s `GroupLayout` divider numbering (`divider_idx` on
  `TabGroupEvent::DividerResized`, and the index `handle_drag_start`/
  `handle_drag_move` address) is now pre-order — this node, then `first`'s
  dividers, then `second`'s — matching `SplitTree::layout`'s `split_index`
  convention instead of the previous in-order ("first subtree, this node,
  second subtree") numbering. Only observable for a tree with 3+ panes (2+
  `Split` nodes); a single divider's index is unaffected.
- `Form::spacing: FormSpacing` and `FormField::row_align: Option<RowAlign>`
  (#2233): a form-wide padding inset (`FormSpacing::padding`, applied on
  all four edges before any field lays out), a form-wide override for
  every item-bearing field's inter-item gap (`FormSpacing::item_gap` —
  `ToggleGroup`/`ButtonRow`/`SegmentedControl`/`Toolbar`), and a
  `RowAlign` (`Start`/`Center`/`End`/`Stretch`) controlling how those
  same fields' items pack within their row once `FieldKind::ButtonRow`
  needs e.g. a dialog-footer's buttons flush right. `Form::layout` is
  the one place `item_gap`/`row_align` resolve, so GTK/macOS/Win (which
  already paint every row at `Form::layout`'s own `bounds`) and TUI's
  item-bearing fields (whose `item_bounds` already carried the same
  offset) pick those two up with no backend-specific code change.
  `padding`'s *vertical* axis is the same story everywhere; its
  *horizontal* axis needed one further TUI fix — `tui::form::draw_form`'s
  plain (non-item) field rows positioned their label/control columns
  from `area.x` directly rather than consulting `Form::layout`'s
  per-row `bounds.x`, so `tui::form::build_row_ctx` now takes that
  offset explicitly (`RowX`) and applies it to every column it
  computes. A `Form` that never sets `spacing`/`row_align` lays out
  bit-for-bit identically to before these fields existed on every
  backend — ships with `examples/common/form_spacing.rs` +
  `examples/tui_form_spacing.rs` and its `TuiDriver` test. **Breaking**
  for any consumer constructing
  `Form`/`FormField` via a full struct literal (not `..Default::default()`)
  — `vimcode` (crates.io `0.1.x` pin) and `coord-tui` (pinned git rev)
  both do; see rule 8's *New field on a public struct a consumer
  constructs* row. `quadraui/src/primitives/form.rs`'s own module-doc
  doctest and every in-tree construction site are updated in this PR.
- `primitives::spinner::native_surface_paint::paint`,
  `primitives::command_center::native_surface_paint::paint`, and
  `primitives::form::native_surface_paint::paint_settings_chrome` — shared
  `PaintSurface` painters replacing the per-backend duplication each
  primitive carried: `Spinner`'s braille frame table (now
  `primitives::spinner::FRAMES`/`frame_glyph`, with `tui::spinner` the first
  adopter), `CommandCenter`'s three disagreeing search-box looks (unified on
  the rounded-fill-plus-icon "VS Code" style), and `Form`'s settings-panel
  header/search-row chrome. No backend's `draw_spinner`/`draw_command_center`/
  `draw_settings_chrome` routes through these yet — per-backend adoption
  (gtk/macos/win) is tracked as follow-on issues.
- `focus::cycle_index(current, delta, n)` — the one wrap-around index
  arithmetic every Tab/Shift+Tab-style stepper in the crate now shares
  (`FocusManager::step`, `FocusGroup::cycle`, and the menu/workspace/
  message-dialog/toast-stack/form-controller cyclers that each used to
  carry their own `rem_euclid`/modulo expression). `n == 0` returns `0`
  instead of panicking.

- `primitives::layout_metrics::pixel` gains the remaining pixel-tab-bar
  constants every backend already duplicated independently —
  `TAB_PAD_COMPACT`/`TAB_INNER_GAP_COMPACT`/`TAB_OUTER_GAP_COMPACT`,
  `TAB_CHIP_INSET_Y`/`TAB_CHIP_RADIUS`, `TAB_ACCENT_THICKNESS`, and
  `TAB_CLOSE_HOVER_ALPHA`/`TAB_CLOSE_HOVER_PAD`/`TAB_CLOSE_HOVER_RADIUS` —
  plus `tab_close_hover_bg`, one shared derivation for the close-glyph
  hover backdrop `gtk::tab_bar` already paints (`win::tab_bar`/
  `macos::tab_bar` currently diverge; adopting the shared helper there is
  a per-backend follow-up). `pixel_tab_bar_layout`'s doc now states its
  one-slot close/dirty-glyph convention explicitly.
- `Backend::draw_switch_with_state`/`draw_radio_group_with_state` — the
  `Switch`/`RadioGroup` twins of `Backend::draw_button_with_state`: each takes
  an `&InteractionState` and defaults to forwarding to the plain
  `draw_switch`/`draw_radio_group` (no backend breaks). The shared
  `switch`/`radio_group::native_surface_paint::paint_with_state` helpers tint
  the track/marker toward `Theme::button_hover_bg`/`button_pressed_bg` through
  the same pressed-beats-hovered-beats-resting priority
  `button::native_surface_paint::paint` and `ToolbarButton::Action`'s
  pressed/active highlight already resolve — no backend wires real hover
  painting through the new methods yet; that per-backend adoption is tracked
  on the parent epic.
- `FormController::field_rect` — resolves where a specific field painted
  inside a multi-field `Form`, in the same coordinate space as the `rect`
  passed to `render`/`handle`. A host anchors a `ComboBox`/`DatePicker`/
  `ColorPicker` popup overlay to that rect and calls `Backend::draw_combo_box`
  (or the equivalent) directly, instead of approximating the field's
  position — the whole-form rect only trivially equals one field's rect when
  the form has exactly one field. Returns `None` when the field id isn't on
  the stored form, or is scrolled out of the visible viewport.
- `Toolbar::layout_with_options`/`ToolbarLayoutOptions`/`ToolbarOrientation` —
  a toolbar can now lay its buttons out top-to-bottom
  (`ToolbarOrientation::Vertical`) instead of only left-to-right; `Toolbar::layout`
  is unchanged (equivalent to `layout_with_options` with the `Horizontal`
  default). `ToolbarButton::Spacer` is a new, flexible gap variant that pushes
  every item after it to the bar's trailing edge, with the same
  trailing-group-wins collision rule `ActivityBar::layout` uses for its own
  bottom-pinned items. `Toolbar::a11y_children_with_role`/`ToolbarItemRole`
  lets a host render a toolbar's `Action` children as `A11yRole::Tab` (with
  `is_active` read as `selected`) instead of the default `Button` role, for a
  toolbar repurposed as an activity-bar-shaped rail. TUI renders
  `Vertical` via the new `tui::draw_toolbar_oriented`/
  `tui::tui_toolbar_layout_with_options`, degrading to one item per terminal
  row; GTK/macOS/Win-GUI painting of `Vertical`/`Spacer` is follow-up,
  per-backend scope.
- `crate::desktop::validate_open_url` — a backend-neutral seam that checks a
  `PlatformServices::open_url` input before any opener spawns it: accepts
  `http:`/`https:`/`mailto:` unconditionally, accepts `file:` only when the
  target (after percent-decoding, so `Calculator%2Eapp`/`run%2Eexe` can't
  dodge the check) isn't an executable, script, shortcut, installer, or
  `.app`/`.pkg`/`.workflow`-style bundle, and rejects everything else (a bare
  filesystem path, `javascript:`, `data:`, …) with
  `BackendError::Unsupported`. `tui::services::TuiPlatformServices::open_url_result`,
  `gtk::services::GtkPlatformServices::open_url_result`,
  `win::services::WinPlatformServices::open_url_result`, and
  `macos::services::PlatformServices::open_url_result` now run every `url`
  through it before trying the platform opener, so a bare executable path
  (`"/Applications/Calculator.app"`, `"C:\\Windows\\System32\\calc.exe"`) is
  rejected instead of launched.
- `impl From<&ActivityBar> for Toolbar` — rebuilds an activity bar as the
  vertical `Toolbar` of icon buttons it's shaped like (`top_items`, a
  `ToolbarButton::Spacer`, then `bottom_items`; `focused_index` from
  whichever item has `is_keyboard_selected`; `is_active` carried through to
  `ToolbarButton::Action::is_active`).
- `ToolbarLayoutOptions::pin_trailing_overflow_to_origin` — when the
  trailing group alone (the buttons after a `ToolbarButton::Spacer`) is
  bigger than the bar, anchors it to the bar's leading edge instead of its
  trailing edge, so overflow clips its *last* item instead of its *first*.
- `CompletionItem::resolved_icon`/`CompletionKind::default_icon` — every
  completion now resolves to a real [`Icon`] (the item's own `icon` when
  set, else a two-letter ASCII mnemonic per `kind`), and the shared
  `primitives::completions::native_surface_paint::paint` helper (not yet
  wired into any pixel backend — that per-backend adoption is tracked
  separately) paints that icon, every `label` span, and right-aligned
  `detail` onto a `PaintSurface`. `tui::draw_completions` gains the same
  content on the cell grid: a kind-icon prefix, every label span instead
  of only the first, and `detail`, which it previously dropped entirely.
- `MessageList::layout`/`MessageListLayout`/`VisibleMessageRow` — a new,
  `primitives::row_stack::layout_row_stack`-based layout, the same
  arithmetic `ListView`/`TreeView`/`Palette` already share.
  `MessageList::hit_test` now computes its result by walking this layout
  instead of its own hand-rolled row-index arithmetic, with no observable
  change to `hit_test`'s own behavior (pinned by existing tests). No
  rasteriser paints from `MessageList::layout` yet — `tui`, `gtk`, and the
  shared macOS/Windows `native_surface_paint::paint` still do their own
  independent `rows.iter().skip(scroll_top)` walk; migrating them onto
  this layout is follow-up work.
- `primitives::tab_bar::native_surface_paint::paint` — a shared `&mut dyn
  PaintSurface` painter for `TabBar`, written against an already-resolved
  `TabBarLayout`: background, the active tab's rounded chip + top accent,
  whole-tab hover/pressed tint, a focus-visible ring, the ellipsis-fitted
  label (italic for preview tabs), a leading icon, the close/dirty glyph
  (centred inside `VisibleTab::close_bounds` rather than assuming either
  backend's own leading-gap convention), and new scroll-arrow chevrons for
  `TabBarLayout::scroll_left`/`scroll_right` (no in-tree pixel backend
  painted a visible scroll affordance before this). Not yet wired into
  `gtk::tab_bar`/`macos::tab_bar`/`win::tab_bar` — each per-backend
  migration is tracked separately.
- `backend::normalize_filter_extension`/`normalize_filters` — the one
  canonicalization (`".rs"`/`"rs"`/`"RS"` all mean the same filter,
  `"*"` passed through unchanged) every `FileDialogOptions::filters`
  reader should run its extensions through;
  `compose::file_picker::extension_matches` is the first adopter.
  `crate::desktop::notification_request_id` (defined in
  `platform/notifications.rs`; `pub(crate)`, not public API, reached only
  through the private `desktop` module) derives the id a backend's native
  notification channel dedupes/replaces on, in a namespace a
  caller-supplied `Notification::tag` can never collide with; `tui::
  services::TuiPlatformServices::send_notification` adopts it for its
  `notify-send` leg's replace hint, for both the tagged and untagged
  case. `backend::ServiceKind`/
  `PlatformServices::supports` — a `false`-by-default capability query
  for the 16 of 37 `PlatformServices` methods with no real
  implementation on any backend today; per-backend truthful adoption is
  follow-on work. `crate::testing::NullPlatformServices`/
  `NullClipboard` — the one shared `PlatformServices` test double,
  replacing three near-identical private copies.
### Changed
- `PlatformServices::send_notification` now returns
  `ServiceResult<()>` instead of `()` (**breaking** — every
  implementation and call site updates in this PR, including
  `quadraui-node`'s `sendNotification` and `quadraui-py`'s
  `send_notification` bindings, which now throw/raise on failure instead
  of silently swallowing it): `Err` means the call is known to have
  failed to reach any notification channel at all (no window to parent
  a GTK notification to); `Ok(())` otherwise, including a backend's
  existing silent-no-op degrade. `compose::notification::notify_or_toast`
  now falls back to its in-canvas `Toast` degrade when the native send
  itself fails, not just when the backend has no native channel at all.
  `tui::services::TuiPlatformServices::send_notification` sends exactly
  one notification per call now, chosen by whether the current terminal
  is on an allow-list of terminals known to actually render the OSC
  9/777 escapes (`$TERM`/`$TERM_PROGRAM`/`$WT_SESSION`) rather than by
  whether a write merely succeeded — a write to a controlling tty
  succeeds on most terminals regardless of whether they render the
  escape, so the old "write succeeded" gate meant terminals outside that
  allow-list (stock macOS Terminal.app, xterm, most VTE forks) got zero
  notifications where they used to get an `osascript`/`notify-send`
  popup. The escape leg fires on an allow-listed terminal; the native
  `osascript`/`notify-send` command-line notifier fires otherwise,
  including as a fallback when the terminal is allow-listed but the
  escape write itself still didn't reach a target — one leg per call
  either way, never the up-to-three independent legs that used to fire
  unconditionally.
- `FocusRing` is now a thin wrapper over `FocusManager` instead of
  `FocusGroup` — adding only the `:focus-visible` bookkeeping on top of
  the same `WidgetId`-keyed focus owner every backend's Tab/Shift+Tab
  intercept already drives. Pure internal refactor: `FocusRing`'s public
  API and every existing test are unchanged.
- `TabBarHits` is no longer `#[deprecated]`. It stays the stable return
  type of `Backend::draw_tab_bar`/`tab_bar_layout` and their icon/chrome
  twins; `TabBarLayout` is a parallel, unit-agnostic addition
  (`*_layout`-suffixed methods, `pixel_tab_bar_layout`), not a migration
  target for this one — `vimcode` depends on `TabBarHits`'s exact `f64`
  field shapes, and two of the four in-tree rasterisers construct it
  directly. Every `#[allow(deprecated)]` suppression for it under
  `compose/` is gone.
- `MessageList` gains a `layout`/`MessageListLayout`/`VisibleMessageRow`
  API, built on the same `primitives::row_stack::layout_row_stack`
  `ListView`/`TreeView`/`Palette` already share; `MessageList::hit_test`
  now delegates to it instead of its own hand-rolled row-index arithmetic.
  Behavior change: a `scroll_top` scrolled past the end of `rows` now
  clamps to the last reachable row (pinning it, matching `ListView`'s/
  `Palette`'s overscroll convention) instead of always missing every hit
  test — pinned by new tests. `Palette::layout`'s item-visible-rows walk
  also now delegates to `layout_row_stack` internally; `PaletteLayout`'s
  shape and every existing `Palette` test are unchanged (pure refactor
  for that half).
- `Palette::layout`'s item-visible-rows walk now delegates to
  `primitives::row_stack::layout_row_stack` internally; `PaletteLayout`'s
  shape and every existing `Palette` test are unchanged (pure refactor).
- `ListView`'s and `Palette`'s GTK/Windows/macOS `native_surface_paint`
  row painters share a leading-icon-glyph and right-aligned-detail-text
  helper (`primitives::row_stack::row_content_paint`) instead of two
  independently-maintained copies of the same measure/position
  arithmetic. Pure refactor — each caller's own `PaintSurface` verb
  choice for the icon (`ListView`: `surface_draw_text_run`; `Palette`:
  `surface_draw_icon_glyph`) and detail right-margin (`ListView`: `4.0`;
  `Palette`: `8.0`) are preserved as call-site parameters, and every
  existing `list`/`palette` native-paint test stays green.
- `ActivityBar::layout` now builds the `Toolbar` from the new `From` impl
  internally and delegates to `Toolbar::layout_with_options`
  (`ToolbarOrientation::Vertical`, `pin_trailing_overflow_to_origin: true`)
  for its geometry instead of its own hand-rolled top/bottom-pinning
  arithmetic — every backend's paint and hit-test, which already consume
  `ActivityBar::layout`'s output, now share one geometry engine with
  `Toolbar`. `ActivityBarLayout::visible_items`'s own
  bottom-pinned-first-then-top-pinned order is unchanged, and
  `pin_trailing_overflow_to_origin` keeps the one case that would otherwise
  differ — a `bottom_items` group alone taller than the viewport — pinned
  to its pre-delegation rects (e.g. TUI `item_height=1.0`,
  `viewport_height=2.0`, 3 bottom items: rows at `y=0 h=1` / `y=1 h=1`,
  third item dropped; pixel backends `item_height=48.0`,
  `viewport_height=100.0`: rows at `y=0 h=48` / `y=48 h=48` / `y=96 h=4`).
  Every other case (top-only, bottom-only within the viewport, top/bottom
  collision) is bit-for-bit identical to the pre-delegation arithmetic, now
  pinned by a conformance test against `Toolbar::layout_with_options`
  directly plus dedicated overflow tests on both the `ActivityBar` and
  `Toolbar` sides.
- `TreeView`/`ListView` row layout (`layout_with_scroll_px`), the vertical
  scrollbar thumb geometry (`vscrollbar_with_scroll_px`), and the
  hover/press/`scroll_px` paint state (`TreePaintState`/`ListPaintState`,
  now aliases of the new shared `primitives::row_stack::RowPaintState`) now
  go through a new `primitives::row_stack` module instead of two field-
  identical, independently-maintained copies. Pure refactor — no behavior
  change; `TreePaintState`/`ListPaintState` keep their existing names,
  fields, and builders. The docs that quote the primitive-module count
  (root README, `lib.rs` crate doc, `canvas.rs`) now say 50 and name
  `layout_metrics`/`row_stack` as shared-math modules rather than widgets.
- `Panel::layout`'s action-button right-alignment now delegates to
  `Toolbar::layout_with_options`'s `Spacer` push-to-trailing-edge mechanism
  instead of hand-rolling the same arithmetic a second time. Pure refactor
  — no behavior change; every existing `Panel`/TUI/GTK/macOS/Win-GUI test
  for it stays green. `Panel`'s own docs now point new callers at
  `SidebarPanel` + `Toolbar` as the preferred shape for new chrome.
- `HelpOverlayController::render` (the crate's only in-tree `Panel`
  consumer) migrates its cheatsheet chrome from `Panel` to `SidebarPanel` +
  `Toolbar`. The title keeps its one-cell/leading-space inset (pinned by a
  new `TuiDriver` test), but this is not a byte-for-byte repaint: the
  `Toolbar` header is vertically centred rather than `Panel`'s top-aligned
  title row, and the `SidebarPanel` surface's `a11y_info` reports a generic
  "Sidebar panel" label/role instead of `Panel::a11y_info`'s
  title-and-`expanded` pair (latent today — nothing walks this overlay's
  a11y tree yet).
- `MultiSectionView`'s `HeaderAction` rendering (section header actions and
  the `SectionAux::Toolbar` inline strip) now reduces each action to a
  `ToolbarButton::Action` and composes its glyph through
  `toolbar::action_text`, the same text-assembly rule every other action
  button in this crate uses, instead of indexing `icon.fallback` by hand.
  Pure refactor — no visual change; every existing `multi_section_view`
  paint test stays green.
- `tui::services::TuiPlatformServices::open_url`/`open_url_result` now rejects
  any scheme outside `http:`/`https:`/`mailto:`/non-executable `file:` with
  `BackendError::Unsupported`, where it previously forwarded every input
  (including a bare path or an unlisted scheme like `ftp:`/`vscode:`/`tel:`)
  straight to the OS opener and, on rejection from the opener itself, fell
  back to an OSC 8 terminal hyperlink. That OSC 8 fallback no longer runs for
  an input `validate_open_url` rejects, since the new check happens first.
  **Downstream impact:** a consumer that calls `open_url`/`open_url_result`
  with a bare path or an unlisted scheme on the TUI backend, expecting at
  least a clickable OSC 8 link, now gets `Unsupported` and no link.
- `gtk::services::GtkPlatformServices::open_url`/`open_url_result` now rejects
  any scheme outside `http:`/`https:`/`mailto:`/non-executable `file:` with
  `BackendError::Unsupported` via the same `validate_open_url` seam, where it
  previously forwarded every input (including a bare path or an unlisted
  scheme like `ftp:`/`vscode:`/`tel:`) straight to
  `gio::AppInfo::launch_default_for_uri`. **Downstream impact:** a consumer
  that calls `open_url`/`open_url_result` with a bare path or an unlisted
  scheme on the GTK backend now gets `Unsupported` instead of whatever GIO's
  scheme lookup previously did with it.
- `win::services::WinPlatformServices::open_url`/`open_url_result` now rejects
  any scheme outside `http:`/`https:`/`mailto:`/non-executable `file:` with
  `BackendError::Unsupported` via the same `validate_open_url` seam, where it
  previously forwarded every input (including a bare path like
  `C:\Windows\System32\calc.exe` or an unlisted scheme) straight to
  `ShellExecuteW`. **Downstream impact:** a consumer that calls
  `open_url`/`open_url_result` with a bare path or an unlisted scheme on the
  Win-GUI backend now gets `Unsupported` instead of `ShellExecuteW` launching
  it.
- `macos::services::PlatformServices::open_url`/`open_url_result` now rejects
  any scheme outside `http:`/`https:`/`mailto:`/non-executable `file:` with
  `BackendError::Unsupported` via the same `validate_open_url` seam, where it
  previously forwarded every input (including a bare path or an unlisted
  scheme like `/Applications/Calculator.app` or `ftp:`/`vscode:`/`tel:`)
  straight to `crate::desktop::open_with_default`'s `open(1)` spawn.
  **Downstream impact:** a consumer that calls `open_url`/`open_url_result`
  with a bare path or an unlisted scheme on the macOS backend now gets
  `Unsupported` instead of `open(1)` launching whatever that path or scheme
  resolved to.
- `tui::services::TuiPlatformServices::begin_power_save_block`/
  `end_power_save_block` and `login_item_enabled` now fall through to
  `PlatformServices`'s own `BackendError::Unsupported` default, matching
  every other in-tree backend (none of which override any of the three),
  where they previously faked success: `begin`/`end_power_save_block`
  minted and tracked a `BlockerId` without ever asking the OS to stay
  awake, and `login_item_enabled` always reported `Ok(false)`. A caller
  could not tell "this backend did it" from "this backend can't act at
  all". **Downstream impact:** a TUI consumer that called any of the
  three and matched on `Ok` now gets `Err(BackendError::Unsupported)`
  instead.
- `Tooltip::layout`, `RichTextPopup::layout`, `Completions::layout`, and
  `ContextMenu::layout`/`layout_at` now resolve their placement through the
  shared `layout::Anchor::resolve` flip/clamp logic instead of each
  reimplementing their own — their public `TooltipPlacement`/
  `PopupPlacement`/`CompletionsPlacement`/`ContextMenuPlacement` enums and
  method signatures are unchanged. `Completions`, `RichTextPopup`, and
  `ContextMenu` pre-clamp the anchor's horizontal position into the
  viewport before resolving, so an anchor that overflows horizontally
  (e.g. a caret or trigger near the right edge) no longer suppresses the
  independent vertical flip decision. The four previously disagreed on
  what to do when *neither* side fits the viewport: `Completions`/
  `ContextMenu` picked whichever side had more room (regardless of
  whether that side actually fit either), while `Tooltip`/`Float` pinned
  to the originally preferred side and clamped. All four now use the
  latter, pinned-to-preferred policy; `RichTextPopup` also stops
  unconditionally flipping to the opposite side without checking whether
  that side fits. This only changes behaviour in the rare case of a
  popup anchored in a viewport too small to fit it on either side — see
  the new edge-of-window tests in each primitive's module for the exact
  before/after geometry.
- `tui::panel::draw_panel` paints the title bar via `Panel::header_toolbar`'s
  mapped `Toolbar` header (#2224): it lays the header out with the same
  per-item measure `Panel::layout` uses internally (a fixed
  `action_button_width` per action, the title `Label`'s own text width
  otherwise), then paints each visible item by kind — `Label` as plain
  text, `Action` as a single glyph centred in its button — instead of its
  own hand-rolled title-text and action-button loops. Pixel output is
  unchanged for a single-span title (the existing `tui::panel` test suite
  passes unmodified) with one unavoidable divergence, now pinned by
  `tui::panel::tests::multi_span_title_fg_is_flattened_to_theme_foreground`:
  a multi-span `title` now paints every span in `theme.foreground`, since
  `header_toolbar` flattens `title` to one plain-text `Label` with no
  per-span color. `draw_panel`'s signature and its `PanelLayout` return
  (still `tui_panel_layout`, independent of this painting seam) are
  unchanged.
- `MacBackend::draw_panel` paints the title bar through the mapped
  `SidebarPanel` + `Toolbar` header (#2226): it builds the header via
  `Panel::header_toolbar` and paints the title label and the title-bar
  background with `sidebar_panel::native_surface_paint::paint` instead of
  `panel::native_surface_paint::paint`'s own near-duplicate title-bar
  painter. `header_toolbar`'s mapped `Toolbar::Label` keeps
  `theme.foreground` (set explicitly, since `sidebar_panel` otherwise
  resolves an unset `fg` to `theme.muted_fg`). Action buttons are
  stripped out of the mapped header and painted directly against
  `mac_panel_layout`'s fixed-width `visible_actions[i].bounds` instead of
  being delegated too: `sidebar_panel::native_surface_paint::paint`
  measures each `Action` button by its own label width
  (`toolbar::measure_button`), which only agrees with
  `mac_panel_layout`'s fixed `PANEL_ACTION_BUTTON` width for glyphs that
  happen to measure exactly that wide, so delegating action paint as
  well would let a glyph's painted pixels drift outside its own
  hit-test rect for other glyphs. `draw_panel` keeps returning
  `mac_panel_layout(...)` for hit-testing, so paint and hit-test
  action-button positions always agree, by construction, regardless of
  glyph width. A `PanelAction::is_active` button's full bounds fills
  with `theme.accent_bg`, every other action's with the title bar's own
  background, both painted with the icon-glyph verb
  (`surface_draw_icon_glyph`), the same as before this seam existed; an
  unaccented panel's title bar background is pinned to `theme.separator`
  the same way, since `header_toolbar` otherwise leaves `Toolbar::bg` at
  `sidebar_panel`'s own `theme.header_bg` default. Action glyphs stay
  top-aligned at `visible_actions[i].bounds.y`, so there is no
  vertical-alignment change for them; the title label's vertical
  alignment does change from top-aligned to `sidebar_panel`'s own
  vertically-centred `Label` paint, with no visible delta while the
  title bar height matches the chrome line height, as before. Four new
  `macos::panel` tests pin the title's left-inset, the title's painted
  colour (`theme.foreground`, not `theme.muted_fg`), each action glyph's
  pixels landing inside its own fixed-width `visible_actions[i].bounds`
  — including with differently-sized action icon strings — and the
  `is_active` full-rect `accent_bg` fill; every existing `macos::panel`
  test passes unmodified. GTK and Windows still call
  `panel::native_surface_paint::paint` until their own seam issues land
  (that module stays, per scope).
### Fixed
- `primitives::minimap::truncate_to_columns` now caps by display width
  (`text_util::char_cell_width`) instead of char count, dropping a wide
  glyph (CJK, emoji) whole rather than letting it push the row past
  `COLUMN_CAPACITY` cells. `aggregate_block_text`'s single-line path
  inherits the fix through the same call; ASCII output is bit-identical.
- The TUI `List` rasteriser (`tui::list::draw_list`) now measures and paints
  item text, icons, the selection prefix, the bordered title, and the
  right-aligned detail span by display cell (`text_util::char_cell_width`/
  `display_width`) instead of one buffer cell per `char`, matching the move
  `DataTable`/`MenuBar`/chat wrap/`Toast`/`Tree` already made. A CJK/emoji
  glyph now occupies two cells instead of colliding with its neighbour; the
  item-width ellipsis overwrite backs up off a wide glyph's continuation
  cell the same way `Tree`'s rasteriser does; and a wide glyph straddling
  either `h_scroll`'s left edge or the item's right edge is blanked instead
  of half-painted. ASCII output is bit-identical. `ListView::h_scroll` and
  `ListView::max_content_width` are now documented as display-cell units
  (no field added, no signature changed).
- `win::draw_spinner` now paints the spinner glyph/label in the colour passed
  in via its new `theme: &Theme` parameter, instead of always building a fresh
  `Theme::default()` and ignoring dark/custom themes — matching
  `gtk::draw_spinner`/`macos::spinner::draw_spinner`, which already took the
  live theme. `WinBackend::draw_spinner` now passes `&self.current_theme`, the
  same field `Backend::set_theme` writes.
  **Downstream impact:** no consumer hits (`grep -rn draw_spinner
  ~/src/coord-tui/src ~/src/vimcode/src` is empty); any in-tree caller goes
  through `Backend::draw_spinner`, whose signature is unchanged.
- `NamedKey::F(n)` for `n` above 12 (F13-F24) now stringifies to `"F13"`-`"F24"`
  everywhere instead of silently dropping out on some call sites: a single
  `NamedKey::name()` table in `quadraui::event` backs `accelerator::
  key_to_binding_name`, `primitives::activity_bar::key_to_activity_bar_string`,
  `compose::form_controller`'s `DatePicker` key dispatch, and
  `quadraui-binding-core::semantic::key_to_focus_string`, so a GTK/Win
  `Ctrl+F13` key press now matches an accelerator registered as `"F13"`.
  `accelerator::parse_key_binding` also case-folds key names and accepts the
  common aliases (`Esc` -> `Escape`, `Return`/`CR` -> `Enter`, `ArrowUp` ->
  `Up`, etc.) so `"<Esc>"`, `"Ctrl+escape"`, and `"Ctrl+Return"` all match the
  key events backends actually emit.
- `Color::lighten`/`Color::darken` (interpolation toward white/black) and the
  internal `dim_fg` faint-text helper now all go through `Color::blend`'s
  round-to-nearest arithmetic instead of each rounding differently
  (`lighten`/`darken` truncated, `dim_fg` floored); a channel whose exact
  value lands on a midpoint is now 1 LSB higher (`darken(0.5)` of `255` is
  `128`, not `127`), matching `blend(0.5)`. `lighten`/`darken` still preserve
  the receiver's alpha, and `Color::try_from_hex_over` now composites through
  `blend` too — same arithmetic as before, one implementation.
### Added
- `quadraui-node` exposes every `quadraui-binding-core::services` seam as a
  thin `QuiApp` method (auto-update, the power-save blocker, launch-at-
  login, protocol registration, drag-out, recent docs/dock menu/jump
  list), a new `UnsupportedError` for a `ServiceError::Unsupported` on a
  backend with no implementation, a `QuiAppActions` mirror for each
  void-returning one of those methods, and three module-level, app-less
  functions (`appPath`, `setAppIdentifier`, `installCrashHandler`) --
  the same surface `quadraui-py` already exposed. Also gains the three
  surfaces only `quadraui-py` had before this change: the tray
  (`setTrayIcon`/`setTrayTooltip`/`setTrayMenu`), runtime cursor
  (`setCursor`, the full `PointerShape` name set, plus a
  `QuiAppActions.setCursor` deferred mirror for use from inside a
  registered handler), and window document-state
  (`setDocumentEdited`/`setRepresentedFilename`) methods, each a thin
  napi-rs wrapper calling the same
  `quadraui_binding_core::{with_window, with_tray, menu_for_surface}`
  logic `quadraui-py` already calls, with no logic duplicated between the
  two bindings.
- `ButtonSpec::from_legacy` — the one shared derivation
  `ToolbarButton::Action`/`DialogButton`/`ToastButton`/`ButtonRowItem`'s own
  `resolved_button_spec` now all call instead of each reimplementing the
  same label/icon/tooltip/disabled → `ButtonSpec` mapping.

### Fixed
- `quadraui-node`'s `setTrayIcon`/`QuiAppActions.setTrayIcon` now decode
  `icon` via `decode_via_json` instead of `decode_direct`, so a
  `Buffer`/`Uint8Array`/`ArrayBuffer` passed under `{Bytes: ...}` decodes
  into `quadraui::ImageSource::Bytes` correctly instead of raising a
  spurious `InvalidDescriptorError`.
- TUI DataTable body cells, the MenuBar label measurer, the chat input's
  exact-reconstruction line wrap, and the Toast single-word hard-truncate
  fallback now all measure and clip CJK/emoji text by terminal display width
  (via `text_util::display_width`/`truncate_with_ellipsis`) instead of char
  count: a wide-glyph DataTable cell now ellipsizes within its own column
  instead of bleeding into the next, a `TreeView` badge with wide glyphs is
  positioned and painted at its real width, and a Toast word too wide even
  for `"x…"` now falls back to a bare `"…"` instead of overflowing its
  budget by one character. `tui::text::truncate_to_width_ellipsis` now
  delegates its ellipsis search to the same shared helper. The MenuBar
  rasteriser also now paints a wide label glyph's continuation cell as the
  proper empty wide-char marker (via `set_cell_wide`/`set_cell_wide_styled`)
  instead of leaving a stale space, and the `TreeView` label-truncation
  ellipsis backs up off a wide glyph's continuation cell to overwrite the
  glyph itself, instead of overwriting (and potentially orphaning) the
  continuation cell alone. `Toast::wrap_text_lines`'s cap-past-`max_lines`
  path also now leaves a line empty, rather than pushing a guaranteed
  over-budget `"…"`, in the degenerate case where even a bare ellipsis
  doesn't fit a (pixel-measured) `max_width`.
- GTK/macOS/Win's shared painters for `Toolbar`, `Dialog`, `Toast` and
  `Form`'s `ButtonRow` now paint a button carrying an explicit
  `spec: Some(..)` `ButtonSpec` through
  `button::native_surface_paint::paint` — `ButtonVariant::Danger`/`Warning`
  now reach `theme.button_danger_bg()`/`theme.button_warning_bg()` on those
  three backends (TUI's `tui::dialog` already honoured `spec` this way; the
  other three primitives' GUI painters previously rendered their own plain
  label/pill look and ignored `spec` entirely). `Toolbar`'s spec-backed
  action also now picks up live hover/pressed tinting the same way its
  legacy-field path already does, and now also folds `enabled: false` into
  the resolved spec's `disabled` and `is_active: true` into the painter's
  `is_pressed`, so a spec-backed action that `Toolbar::click`/`hit_test`
  already treat as inert or toggled-on now *paints* that way too, instead
  of reading as a fully saturated, live-looking button regardless of
  either field. A button with no explicit `spec` paints exactly as before
  on every backend.
- Win `TabBar` now honours `TabBar::compact` (`TAB_PAD_COMPACT`/4.0-DIP
  inner gap/0.0-DIP outer gap, same constants `gtk::tab_bar` and
  `macos::tab_bar` already switch to), paints a 1-DIP active-tab accent
  line instead of 2-DIP, and paints the active tab as an inset,
  4-DIP-radius rounded chip instead of a square block filling the row
  edge to edge — matching the GTK active-tab chrome, with the same
  `macos::tab_bar` clamp that shrinks the chip's vertical inset on a row
  no taller than the label's own line height so the chip never paints
  shorter than the label it encloses. The Win-only hovered-close-glyph
  lighten tint is unchanged.
### Changed
- `GtkBackend::draw_text_input` now paints through the shared
  `primitives::text_input::native_surface_paint::paint` (the same painter
  `MacBackend::draw_text_input` already uses) instead of its own bespoke
  Cairo/Pango rasteriser, so the GTK caret is now 2.0 units wide, matching
  macOS and `win::text_input::CURSOR_W_DIP`, instead of the 1.5 the old
  GTK-only path hardcoded. `gtk::draw_text_input`'s public free-function
  signature is unchanged — it now paints via the shared `gtk::surface::
  CairoSurface` adapter over the same `(Context, pango::Layout)` pair it
  always took. Several further rendered-output changes come along with the
  move, all matching macOS's existing (pre-migration) behaviour on the
  shared painter: text is no longer vertically centred in its row (each
  line/placeholder now paints top-aligned in `content_bounds`, like every
  other shared-painter primitive); the caret now spans the full row height
  instead of a 1px-inset bar; a theme whose `Theme::cursor` is left at
  pure black no longer gets a `theme.accent_fg` fallback on GTK specifically
  (the shared painter has no such fallback, and macOS never had one); the
  border is now stroked centred on `rect`'s own edge (`surface_stroke_rect`,
  matching every other GTK shared-painter primitive) instead of the deleted
  rasteriser's crisp 1px-inset stroke, so roughly half the 1-unit-wide line
  now falls a pixel outside `rect`; and the caret's x is now the monospace
  estimate `content_x + col_off * char_w` (`TextInputLayout::cursor_bounds`)
  rather than a Pango `index_to_pos` glyph lookup, so under a proportional
  `ui_font` the caret can visibly separate from the glyph it sits beside —
  this matches `win::text_input`'s existing convention and the chat
  controller's own `local_x / char_width()` hit-testing, which the old
  glyph-accurate GTK caret did not agree with. The shared painter also now
  clips placeholder/line text to `TextInputLayout::content_bounds` before
  drawing, so a horizontally unscrolled long line (or a wide glyph under a
  proportional chrome font) can no longer paint past the widget's own
  border on GTK or macOS — a guard the deleted GTK-only rasteriser body had
  and the shared painter previously lacked.
  `gtk::rich_text_popup::RICH_TEXT_POPUP_SB_WIDTH`/`_SB_INSET` now derive
  from `primitives::rich_text_popup::{SB_WIDTH, SB_INSET}` (the same
  derivation `macos::rich_text_popup` already used) instead of a second
  hardcoded `8.0`/`1.0` that could drift from them; GTK's own rich-text-popup
  body paint is otherwise unchanged (its single-Pango-call-per-line shaping
  avoids a kerning/ligature drift the shared per-span painter doesn't
  guard against). `gtk::message_list::draw_message_list` stays on its own
  Pango-`AttrList` path too — the shared `message_list` painter has no way
  to honor `MessageRow::scale` (heading rows), so moving GTK onto it would
  regress heading-row sizing.
- `WinBackend::draw_text_input` now routes through the shared
  `primitives::text_input::native_surface_paint::paint` (the same painter
  `macos::draw_text_input` already uses) instead of its own bespoke
  Direct2D/DirectWrite body — one fewer per-backend copy of the
  background/border/focus-ring/text/cursor painting logic. Win now
  inherits the clip to `TextInputLayout::content_bounds` the shared
  painter already pushes before drawing the placeholder/visible-line
  text runs, so a horizontally-unscrolled long line or a wide glyph under
  a proportional chrome font can no longer bleed past the widget's border
  on Win either, matching GTK and macOS. `win_text_input_layout` and
  `WinBackend::draw_text_input`'s own signature are unchanged.
  **Downstream impact:** `grep -rn draw_text_input ~/src/coord-tui/src
  ~/src/vimcode/src` finds one hit, `vimcode/src/app/paint.rs:711`
  (`backend.draw_text_input(bands.commit_input, &ti)`), calling the stable
  `Backend::draw_text_input` trait method — its signature (`rect:
  Rect, ti: &TextInput) -> TextInputLayout`) is unchanged by this PR, so
  that call site is unaffected.
### Removed
- `win::text_input::draw_text_input`/`CURSOR_W_DIP` — private-module items
  (`win::text_input` isn't `pub`, so neither was reachable outside the
  crate); painting moved onto the shared
  `primitives::text_input::native_surface_paint::paint` above.
  `grep -rn 'draw_text_input|CURSOR_W_DIP' ~/src/coord-tui/src
  ~/src/vimcode/src` finds no hit.
### Changed
- `AppShell`'s layout carve, activity-bar keyboard model, and
  `TabGroupController`'s tab-drag resolution logic, plus
  `SidebarSystem`'s inline-editing forwarders and scroll bookkeeping, move
  out of their four god files into `compose/shell_layout.rs`,
  `compose/activity_bar_controller.rs`, `compose/tab_drag.rs`, and
  `compose/sidebar_edit.rs`/`compose/sidebar_scroll.rs`. A new
  `compose::divider_drag::DividerDrag<T>` (pattern of
  `primitives::scrollbar::ThumbDrag`) replaces the three
  independently-reimplemented divider-drag `Option` fields in `AppShell`
  and `TabGroupController`. Pure internal refactor: no public API changed,
  every existing test passes unchanged. **Downstream impact:** no
  consumer hits (`grep -rn 'drag_offset|activity_cursor|dragging_divider'
  ~/src/coord-tui/src ~/src/vimcode/src` is empty — these were all
  private fields); `resolve_tab_drop`/`TabDragSource`/`TabDropInstruction`
  are still re-exported at the same `quadraui::compose::` path.
### Added
- `Style::tooltip_auto_dismiss_ms` — how long a hover-driven tooltip stays
  visible before it hides itself even though the pointer never left its
  anchor, wired through `BindingHost::drive_hover_tooltip`. `0` disables
  auto-dismiss and is the default. New builder
  `Style::with_tooltip_auto_dismiss_ms`. `HoverTooltipTracker` gains
  `next_auto_dismiss_wake_ms`, the `Visible`-phase sibling of
  `next_wake_ms`.
### Fixed
- `BindingHost::drive_hover_tooltip` now schedules its pending-delay and
  auto-dismiss wakes directly on `Backend::request_frame_in`, not only
  through the returned `Reaction` — a same-frame `Reaction::Redraw` from
  an unrelated hover-highlight repaint no longer swallows the deadline via
  `Reaction::merge`, so a hover-driven tooltip appears at
  `tooltip_delay_ms` rather than waiting for the coarser idle-poll
  ceiling. Also guards the pending-to-visible transition, and the
  pending wake itself, on a painted anchor actually existing: a hovered
  id with no `PaintedHit::Button` in the current frame's hit map no
  longer cycles through pending/visible-unpainted/dismissed forever,
  and no longer re-arms a zero-delay `request_frame_in` every dispatch
  once its delay has elapsed with no anchor to show against.
  `drive_hover_tooltip`'s signature gains `backend: &mut dyn Backend`
  and `auto_dismiss_ms: u64` parameters to support this —
  `quadraui-py`/`quadraui-node` updated at their one call site each.
- `HoverTooltipTracker::tick_auto_dismiss` now latches into a `Dismissed`
  phase instead of resetting straight to idle, so a tooltip the pointer
  never moved off stays hidden once it auto-dismisses rather than
  re-arming the delay and showing (then auto-dismissing) itself again
  every `tooltip_delay_ms + tooltip_auto_dismiss_ms` indefinitely. The
  latch clears the moment the pointer hovers a different item or leaves.

## [0.9.0] - 2026-11-07
### Added
- `quadraui-py` exposes every `quadraui-binding-core::services` seam as a
  thin `QuiApp` method (auto-update, the power-save blocker, launch-at-
  login, protocol registration, drag-out, recent docs/dock menu/jump
  list), a new `UnsupportedError` exception for a `ServiceError::Unsupported`
  on a backend with no implementation, a `QuiAppActions` mirror for each
  void-returning one of those methods, and three module-level, app-less
  functions (`quadraui.app_path`, `quadraui.set_app_identifier`,
  `quadraui.install_crash_handler`) — see `quadraui-py/CHANGELOG.md` for
  the full method list.
- `quadraui-binding-core::services` — a language-neutral wrapper over every
  `PlatformServices` seam named in the bindings-parity epic's "missing in
  both" table (auto-update, the power-save blocker, app standard paths,
  launch-at-login, protocol registration, the crash reporter, drag-out, and
  recent docs/dock menu/jump list): one `ServiceError` (`Unsupported` /
  `Failure` / `InvalidArgument`) both `quadraui-py` and a future
  `quadraui-node` map onto their own exception type, instead of each leaf
  re-deriving `BackendError` handling and enum-name parsing on its own.
  `quadraui_binding_core::host` also gains `app_path_kind`/`power_save_kind`
  decoders (alongside the existing `pointer_shape`/`dialog_severity`/...
  table) and `with_window`/`with_tray`/`menu_for_surface`, lifted out of
  `quadraui-py`'s `set_title`/`set_document_edited`/
  `set_represented_filename`/tray-menu code so a `quadraui-node` leaf calls
  the same logic instead of copying it.
- GTK `List`/`Tree`/`DataTable` painters (`Backend::draw_list_with_state`,
  `draw_tree_with_state`, and the new `Backend::draw_data_table_with_state`
  override) now honour a `Some` `scroll_px` on their paint state: the
  partially visible first row is shifted up by the sub-row remainder and
  clipped against the viewport, and the vertical scrollbar thumb tracks
  the same pixel-precise position — the gtk half of the pixel-smooth
  scrolling seam (TUI/macOS already had this). `scroll_px: None` paints
  pixel-identically to the pre-existing `draw_list`/`draw_tree`/
  `draw_data_table`. `GtkBackend::tree_scroll_row_height` is also
  overridden so `TreeController`'s wheel-scroll accumulation lands on the
  same real painted row pitch (`tree_row_pitch`, not the raw
  `line_height`) the tree painter resolves `scroll_px` against.
- `HoverTooltipTracker::next_wake_ms` (`compose::hover_tooltip_tracker`): a
  deadline accessor returning the milliseconds remaining until a pending
  tooltip is due to flip to visible (`0` once already due, `None` while
  idle or already showing) — the piece a host needs to request an exact
  `Reaction::RedrawAfter` wake instead of guessing a poll interval.
  `quadraui-binding-core::BindingHost` is the first caller: its new
  `drive_hover_tooltip` wires `HoverTooltipTracker` to a shared binding
  host's own hit-tested hover and a caller-supplied headless clock, so
  `quadraui-py`/`quadraui-node` both get `Button.tooltip` hover delay with
  no per-binding reimplementation.
- `ButtonSpec` (`primitives::button`): a shared, kind-agnostic button
  description — `label`/`variant`/`icon`/`icon_position`/`icon_gap`/
  `tooltip`/`disabled`, the B3a vocabulary `Button` itself carries minus
  `id`/`focused`. `ToolbarButton::Action`, `ButtonRowItem`, `DialogButton`
  and `ToastButton` each gain an optional `spec: Option<ButtonSpec>`
  (`#[serde(default)]`) plus a `resolved_button_spec`/`effective` method
  that returns the explicit override when set, otherwise one derived
  from that kind's own legacy fields. `spec: None` (every pre-existing
  construction site across this repo) keeps painting exactly as before;
  the TUI rasterisers for all four kinds (`tui::{toolbar,form,dialog,
  toast}`) read the resolved spec and tint the intent colour (e.g. a
  `Danger` `DialogButton` reads as `[ ⚠ Move to Trash ]` in
  `theme.error_fg`) or, for `Dialog` specifically, repaint through the
  same bracket-chrome/icon path `tui::button` uses for a standalone
  `Button`; `tui::dialog::tui_dialog_layout`, `Dialog::measure_generic_inner`
  and `MessageDialogController::layout` all size the button row from
  `ButtonSpec::min_cell_width()` so that bracket chrome never clips.
  `tui::draw_dialog_with_nerd_fonts` (new `pub` re-export) is `draw_dialog`
  plus a `nerd_fonts_enabled` flag, for resolving the Nerd-Font half of a
  `spec`'s icon. GUI backends (GTK/macOS/Win32) are unchanged — they keep
  reading each kind's legacy fields until a per-backend adoption issue
  is filed.

  **Downstream impact**: `ToolbarButton::Action`, `ButtonRowItem`,
  `DialogButton` and `ToastButton` are plain structs/enum variants, not
  `#[non_exhaustive]`, and every known construction site (in this repo
  and in `vimcode`) names every field with no `..Default::default()`
  tail — adding `spec` is therefore a breaking change for any such
  literal, in this repo and downstream, not merely an additive one.
  Every in-repo site is migrated in this same PR (`spec: None`);
  `vimcode` (crates.io, pinned to a `0.1.x` range) and `coord-tui` (git
  rev-pinned) are unaffected until they each adopt the next release/rev
  that carries this change, per `ci.yml`'s `downstream` job "pin-and-
  defer" policy. This change needs a semver minor bump at the next
  `develop` → `main` promotion.
- `MessageDialogButton` (`backend`) gains the same optional
  `spec: Option<ButtonSpec>` override `DialogButton` already has, closing
  the gap where a binding's `show_message_dialog` decoded a
  `DialogButton.spec` (variant/icon/tooltip) but
  `message_dialog_options_from_buttons` silently dropped it building the
  `MessageDialogButton` row — so it never reached any backend.
  `native_dialog_options` (the `Dialog` → `MessageDialogOptions` direction)
  and `MessageDialogController::new` (the reverse, used by
  `TuiPlatformServices::show_message_dialog`) now both carry `spec`
  straight through instead of hardcoding `None`. Honored on TUI, where
  `MessageDialogController` paints it through `Dialog`'s own spec-aware
  path; not yet read by the native GTK/macOS/Win32 alert facilities
  (no native alert API exposes per-button icon/variant styling), the same
  fence the `ButtonSpec` entry above draws for the other three kinds.

  **Downstream impact**: `MessageDialogButton` is a plain all-`pub`-field
  struct, not `#[non_exhaustive]`, with known construction sites in this
  repo (examples, `quadraui-binding-core`, `quadraui-gallery`, every
  backend's own tests) all migrated in this same PR (`spec: None`);
  adding this field is breaking for any downstream literal naming every
  field, the same shape as the `ButtonSpec` entry above. `ci.yml`'s
  `downstream` job (`cargo check --all-targets` against `vimcode` and
  `coord-tui`) is the gate for whether either consumer constructs
  `MessageDialogButton` directly; this change needs a semver minor bump
  at the next `develop` → `main` promotion either way.
### Removed
- `Eq` impl on `Toolbar`/`ToolbarButton`, `Dialog`/`DialogInput`/
  `DialogButton` and `Toast`/`ToastOverlay`/`ToastButton`: each now
  carries an optional `ButtonSpec`, which has an `f32` (`icon_gap`) with
  no total order, so only `PartialEq` holds (matching `Button` itself,
  which has never been `Eq`). Breaking for any downstream `HashSet`/
  `BTreeSet` key or `#[derive(Eq)]` wrapper over one of these eight
  types; no such use was found in `vimcode` or `coord-tui`.
### Added
- `Backend::draw_context_menu_with_state`/`draw_palette_with_state`/
  `draw_menu_bar_with_state`: the hover/pressed seam for
  `ContextMenu`/`Palette`/`MenuBar`, reading a single `InteractionState`
  the same way `draw_button_with_state`/`draw_toolbar_interactive`
  already do. Each defaults to its existing positional method (ignoring
  `interaction`), so no backend breaks. `Theme::menu_item_hover_bg`/
  `menu_item_pressed_bg` (new accessor methods, derived from
  `list_hover_bg`/`list_pressed_bg` — no new `Theme` field) supply the
  tint. The shared
  `primitives::{context_menu,palette,menu_bar}::native_surface_paint`
  painters implement the actual hover/pressed treatment (new
  `paint_interactive`/`paint_with_glyphs_interactive` entry points,
  additive alongside the existing `paint`/`paint_with_glyphs`) — a
  `ContextMenuItem`/`MenuBarItem` keyed by its own `id`, and `Palette`'s
  pinned create-action row keyed by `palette.id` itself (`PaletteItem`
  carries no id of its own — an unbounded, app-filtered list, the same
  reason `ListView`/`TreeView` rows stay out of `InteractionState`).
  `ContextMenuController` and `MenuSystem` (`compose/`) feed their own
  mouse events into this seam and call the new methods from `render`,
  so neither a direct Rust `AppLogic` nor a `quadraui-binding-core`
  host (`quadraui-py`/`quadraui-node`) writes any hover-tracking code of
  its own. `quadraui-binding-core`'s `Palette` `ExtraPaint` impl does
  the same for the create row via its existing generic chrome-hit
  bookkeeping.
- `Backend::draw_tab_bar_with_state`/`draw_tab_bar_layout_with_state`:
  the hover/pressed seam for `TabBar`, taking `hovered_tab`/`pressed_tab:
  Option<usize>` indices alongside the existing `hovered_close_tab`
  rather than an `InteractionState` — `TabItem` carries no `WidgetId`
  of its own, only `TabBar::id` (one per bar), which can't name which
  tab within it is hovered or pressed (see `interaction.rs`'s module
  doc). Both default to their existing method (ignoring
  `hovered_tab`/`pressed_tab`), so no backend breaks;
  `draw_tab_bar_layout_with_state` is reachable from
  `quadraui-binding-core`'s paint path, which calls
  `draw_tab_bar_layout`, never the deprecated `draw_tab_bar`. Painting
  a tab's own hover/pressed background is a per-backend follow-up
  (GTK/macOS/Win32); **macOS, GTK and Win32 now implement both**
  (`macos/tab_bar.rs`, `gtk/tab_bar.rs`, `win/tab_bar.rs`), tinting the
  hovered/pressed tab's whole background via
  `Theme::list_hover_bg`/`list_pressed_bg`.
- `ListPaintState`/`TreePaintState`/`DataTablePaintState`: per-frame,
  `#[non_exhaustive]` paint-time state (`hovered_idx`, `pressed_idx`,
  `scroll_px: Option<f32>`) for `ListView`/`TreeView`/`DataTable`,
  built via `Default` + `with_hovered_idx`/`with_pressed_idx`/
  `with_scroll_px`. `scroll_px` is a pixel-smooth scroll position a
  host accumulates from fractional wheel/trackpad deltas instead of
  snapping every gesture to a whole row — `None` paints exactly as
  today (whole-row from `scroll_offset`); `Some(px)` wins and resolves
  via the new `primitives::scrollbar::resolve_scroll_px` into a
  `scroll_offset` plus a sub-row remainder
  (`ListViewLayout`/`TreeViewLayout::scroll_sub_px`,
  `DataTable::scroll_sub_row_px`). Deliberately **not** a field on
  `ListView`/`TreeView`/`DataTable` themselves — those descriptors are
  built by consumers via full struct literals, so a required field
  there is breaking (see `PRIMITIVE_RULES.md` rule 8); this state lives
  only at the paint call site.
  `Backend::draw_tree_with_state`/`draw_list_with_state` (unreleased,
  added by #2034) are reshaped to take `&TreePaintState`/
  `&ListPaintState` instead of two `Option<usize>` arguments; the new
  `Backend::draw_data_table_with_state` is additive, defaulting to
  `draw_data_table(rect, table, state.hovered_idx)`. TUI honours
  `scroll_px` by quantising it to a whole row (via
  `tui::{draw_list_with_scroll_px, draw_tree_with_scroll_px,
  draw_data_table_with_state}`) — it never paints a partial row.
  `ListView::layout_with_scroll_px`/`vscrollbar_with_scroll_px` and
  `TreeView`'s matching pair are additive alongside the existing
  `layout`/`vscrollbar_with_track_width`, which keep forwarding
  `scroll_px: None`. `TreeController` accumulates fractional wheel
  deltas into its own `scroll_px` (new `Backend::wheel_delta_rows`
  normalises a backend's native wheel-delta unit into row-notches
  first) and feeds it to `draw_tree_with_state` from `render()`.
- macOS now paints `scroll_px` for real (not just the trait shape):
  `MacBackend::draw_list_with_state`/`draw_tree_with_state`/
  `draw_data_table_with_state` shift the first visible row/item up by
  the sub-row remainder and clip it against the viewport, and position
  the vertical scrollbar thumb from the same pixel-precise value —
  `scroll_px: None` paints pixel-identically to the existing
  `draw_list`/`draw_tree`/`draw_data_table`. These `*_with_state`
  overrides also compose `state.hovered_idx`/`state.pressed_idx` and
  `focus_ring_visible` (previously dropped by the trait default), so a
  macOS host already passing a populated `ListPaintState`/
  `TreePaintState` now sees those painted. New
  `mac_list_layout_with_scroll_px`/`mac_tree_layout_with_scroll_px`
  thread it through to `ListView`/`TreeView::layout_with_scroll_px`;
  `DataTable`'s layout needs no such counterpart (`DataTableLayout`
  carries a row count, not per-row bounds). The shared
  `primitives::{list,tree}::native_surface_paint` painters gain an
  additive `paint_with_scroll_px` (the existing `paint` now forwards to
  it with `None`), and `primitives::data_table::native_surface_paint`
  gains `paint_with_state`, both clipping the scrolled body to the
  region below any fixed title/header so a sub-row shift can't paint
  over still-pinned chrome — the data-table body clip is gated on a
  nonzero sub-row remainder, matching the list painter's `scroll_px`
  gating, so the `scroll_px: None` path never pushes a clip a Win-GUI
  caller of the unaffected `draw_data_table`/`draw_data_table_with_glyphs`
  wouldn't expect. The tree painter also now paints a height-clipped
  last visible row at its full, unclipped row height (relying on the
  same viewport clip to trim the overflow) instead of the layout's
  clipped height, so its content no longer compresses toward the
  viewport edge as the scroll position changes — the same treatment
  the first (negative-`y`) row already got for free.
  macOS's trackpad `scrollWheel:` deltas (`NSEvent::scrollingDeltaY`)
  are pixel-precise but arrive in real points, not the row-notch units
  every other backend already reports, and a discrete (non-trackpad)
  wheel notch reports its delta in *lines* instead of points — AppKit's
  own convention for `hasPreciseScrollingDeltas() == false`.
  `route_wheel_event` (`macos/events.rs`) now scales an imprecise delta
  by the current line height before it becomes a `UiEvent::Scroll`, so
  both device classes arrive in points. `Backend::wheel_delta_rows`
  gains a `row_height` parameter (the caller's px↔row basis for the
  same gesture) and a new `Backend::tree_scroll_row_height(&TreeView)`
  method supplies it — `MacBackend` overrides both: `wheel_delta_rows`
  divides by `row_height`, and `tree_scroll_row_height` returns the
  tree's real painted pitch (the *chrome* font metric run through the
  tree's row-pitch formula), not `Backend::line_height` (the *editor*
  font metric). `TreeController::scroll_by_wheel` now takes that real
  pitch instead of `line_height` as its own px↔row basis, so its wheel
  clamp and the whole-row `scroll_offset` it derives for hit-testing
  agree with what the paint path resolves `scroll_px` against — not
  just the raw pixel delta, which happened to round-trip correctly
  either way. GTK still ignores `scroll_px` (sibling issue) and defaults
  `tree_scroll_row_height` to `Backend::line_height`, unchanged from its
  pre-existing behaviour — Win-GUI now honours `scroll_px` for real; see
  below.
- Win-GUI now paints `scroll_px` for real too, mirroring the macOS work
  above: `WinBackend::draw_list_with_state`/`draw_tree_with_state`/
  `draw_data_table_with_state` shift the first visible row/item up by
  the sub-row remainder and clip it against the viewport, and position
  the vertical scrollbar thumb from the same pixel-precise value —
  `scroll_px: None` paints pixel-identically to the existing
  `draw_list`/`draw_tree`/`draw_data_table`. These `*_with_state`
  overrides also compose `state.hovered_idx`/`state.pressed_idx` and
  `focus_ring_visible`. New `win::list::win_list_layout_with_scroll_px`/
  `win::tree::win_tree_layout_measured_with_scroll_px` thread it through
  to `ListView`/`TreeView::layout_with_scroll_px`, matching
  `win_list_layout`'s/`win_tree_layout_measured`'s existing
  `border_inset`/chevron-measurement handling; `DataTable` needs no such
  layout counterpart (see the macOS bullet above for why). `WinBackend`
  also overrides `Backend::tree_scroll_row_height` to return the real
  painted pitch (`resolved_row_height` run through the tree's row-pitch
  formula), not the raw editor `line_height`, so a `TreeController`
  accumulating `scroll_px` against this basis agrees with what the
  painters above actually paint. `Backend::wheel_delta_rows` is left at
  its default on Win-GUI: Win32's `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL`
  delta is already divided by `WHEEL_DELTA` into fractional row-notch
  units before it becomes a `UiEvent::Scroll`, the same currency every
  non-macOS backend already reports.
  either way. Win32 still ignores `scroll_px` (sibling issue) and
  defaults `tree_scroll_row_height` to `Backend::line_height`, unchanged
  from its pre-existing behaviour; GTK now overrides both (see the
  `draw_list_with_state`/`draw_tree_with_state`/`draw_data_table_with_state`
  entry above).
- `compose::HoverTooltipTracker<T>`: the delay + auto-dismiss state
  machine a hover-driven tooltip needs on top of
  `ToolbarHoverTracker`/`ListHoverTracker`/`TreeHoverTracker`'s plain
  "what's hovered" answer — shows after a configurable delay, hides on
  pointer leave, an explicit dismiss (click/Escape), or a timeout.
  Headless-clock-friendly: every method takes a caller-supplied `u64`
  millisecond timestamp rather than reading the wall clock, so it is
  deterministically testable from Rust and, once a binding wires it up,
  from Python/node too.
- `Style::tooltip_delay_ms`: how long the pointer has to hover before a
  tooltip shows (default `500`, VS Code's own hover-card delay) — the
  delay `HoverTooltipTracker::tick` waits out. No-op on TUI.
- `Button::tooltip`: optional hover tooltip text, `None` by default —
  the same "host decides when to show it" contract
  `ActivityItem::tooltip`/`Panel::tooltip`/`Toolbar`'s per-button
  tooltip already carry, now also on the standalone `Button` primitive.
  No-op on TUI (no hover UI there).
- `ButtonVariant::{Danger, Warning}`: two new `Button` intent variants,
  coloured through the new `Theme::button_danger_bg`/`button_warning_bg`
  accessors (tracking `error_fg`/`warning_fg`, never a new `Theme`
  field). On TUI, intent paints as the foreground colour on both the
  bracket chrome and the label — e.g. `[ ⚠ Delete ]` — with no
  background fill of its own, unlike `Primary`'s solid `accent_bg`.
  `ButtonVariant` is now `#[non_exhaustive]` (no consumer hits an
  exhaustive match on it today — see grep in the introducing PR), so the
  next variant added here won't need this same breaking-change dance. A
  focused `Danger`/`Warning` button on TUI now also gains the same bold
  bracket-chrome cue `Primary`/`Secondary` already paint when focused,
  layered on top of the intent foreground colour rather than replacing
  it.
- `Theme::button_success_bg`: a "success"-intent resting fill alongside
  `button_danger_bg`/`button_warning_bg`, tracking `Theme::success_fg`
  (itself derived from `git_added`) rather than a new field — same solid-
  fill-not-tint shape as its two siblings.
- `Button::icon`/`icon_position`/`icon_gap`: an optional leading or
  trailing `Icon` painted alongside the label, `None` by default so
  every existing construction site keeps compiling unchanged. TUI
  paints `Icon::glyph` when the backend's Nerd Fonts flag is on and
  `Icon::fallback` otherwise, same convention as `ActivityBar`'s own
  TUI rasteriser.
- `ButtonMetrics::resolve`: a `Button`'s height/horizontal-padding/
  corner-radius resolved from `Style::control_height`/`Style::padding`/
  `Style::corner_radius` in one shared place, so every backend's
  rasteriser reads the same three numbers instead of each hardcoding
  its own literal.
- `UiEvent::Toolbar(WidgetId, ToolbarEvent)`: a `Toolbar` `Action` button
  click (mouse, via the new `Toolbar::click`) or Enter/Space on the
  keyboard-focused button (`Toolbar::activate_focused`) now carries the
  clicked button's id and its new `is_active` state, instead of staying an
  untyped `MouseDown`. Wired through `quadraui-binding-core`'s
  `semantic_event_for_hit`/`focus_scoped_key_event` for every place a
  `Toolbar` can appear (standalone/`Extra`, `SidebarPanel` header), so
  `quadraui-py`/`quadraui-node` apps receive the same typed event a native
  Rust `AppLogic` would build by hand. `Toolbar` now also opts into
  `ExtraPaint::tab_stop` whenever it has at least one enabled `Action`.
- `primitives::button::native_surface_paint::focus_ring_geometry`: the
  shared pixel geometry (outset rect, corner radius, `Style::focus_ring_width`
  stroke width) for a primitive's focus-visible ring, factored out of
  `Button`'s own ring paint so `TextInput`'s per-backend rasterisers compute
  the identical ring instead of re-deriving it independently.
  `TextInput::has_focus`'s doc now documents the same
  `ring.is_focused(id) && ring.is_focus_visible()` composition convention
  `Button::focused` already follows.
- `primitives::tab_bar::fit_tab_label`: a shared label-fit helper for
  `TabBar` — given a tab's measured width, its leading icon slot and
  trailing close/dirty-dot slot, and a measurer closure, returns the
  label text to paint, ellipsis-truncating via `text_util::truncate_with_ellipsis`
  when it doesn't fit. The TUI painter (`tui::tab_bar`) now calls it
  instead of hard-clipping an overlong label mid-glyph.
- macOS `Backend::draw_scrollbar` now fades in on scroll and back out on
  idle: `MacBackend::note_scroll_activity` (called from `macos::run`'s
  `scrollWheel:` handler on every trackpad/wheel delta) resets a
  per-backend last-interaction clock that `draw_scrollbar` feeds into
  `primitives::scrollbar::idle_fade_opacity`, painting via the shared
  `native_surface_paint::paint_with_opacity`. A scrollbar that has never
  seen a scroll event paints at opacity `0.0` (hidden) until the first one
  arrives.
- macOS `TextInput` now paints the focus-visible ring when
  `TextInput::has_focus` is set: `primitives::text_input::native_surface_paint::paint`
  strokes it square (matching `TextInput`'s own square border) via
  `primitives::button::native_surface_paint::focus_ring_geometry`, the
  same geometry `Button`'s ring already uses.
- Win-GUI `TextInput` painter (`win::text_input`) now paints the same
  focus-visible ring when `TextInput::has_focus` is set, via the shared
  `primitives::button::native_surface_paint::focus_ring_geometry` helper
  and Direct2D's `stroke_rect` — stroked square, matching `TextInput`'s
  own square border, same as the macOS treatment above.
- GTK `TextInput` painter (`gtk::text_input::draw_text_input`) now paints
  the same focus-visible ring when `TextInput::has_focus` is set, via the
  shared `primitives::button::native_surface_paint::focus_ring_geometry`
  helper and a plain Cairo `rectangle`/`stroke` — stroked square, matching
  `TextInput`'s own square border, same as the macOS/Win-GUI treatments
  above. `gtk::draw_text_input` gained a new `style: &Style` parameter to
  read `Style::focus_ring_width` from.
- `TabChrome::focused_index`: an optional keyboard-focused-tab index,
  additive on the existing chrome sidecar (not a new `TabBar` field — see
  that field's doc for why) so it breaks no exhaustive `TabBar` literal.
  `TabBar::handle_focus_key` turns `Left`/`Right`/`Enter`/`Space` into
  `TabBarEvent::FocusMoved`/`TabActivated`. TUI (`tui::tab_bar`) paints the
  focused tab in reverse video when `focused_index` is set; GTK/macOS/Win
  ring painting is tracked in follow-up per-backend issues. The `"tabs"`
  layout-node dict (quadraui-py/quadraui-node) grew a matching optional
  `"focused_index"` key.
- `ListView`/`TreeView`'s shared GUI painters
  (`primitives::list::native_surface_paint::paint`,
  `primitives::tree::native_surface_paint::paint`) gained a
  `focus_ring_visible` parameter that strokes a `Theme::focus_ring_color`
  ring at `Style::focus_ring_width`, flush with the selected row's own
  bounds, when `true`. Threaded through as a new, additive third
  parameter on `Backend::draw_list_with_state`/`draw_tree_with_state`
  (default `false`, every existing call site keeps compiling unchanged) —
  a host composes `ring.is_focused(&list.id) && ring.is_focus_visible()`
  from its own `compose::FocusRing` and passes that, the same convention
  `Button::focused`/`TextInput::has_focus` follow. Deliberately **not**
  tied to `ListView::has_focus`/`TreeView::has_focus` itself: several
  existing hosts set that field unconditionally `true` as a persistent
  "currently showing" indicator unrelated to real keyboard focus, and a
  ring on every one of them would be a regression. Wired on GTK today
  (`GtkBackend::draw_list_with_state`/`draw_tree_with_state`); macOS/Win
  pass `false` until they grow their own `_with_state` override, same gap
  `hovered_idx`/`pressed_idx` already have there. TUI keeps its existing
  reverse-video/`▶`-prefix treatment, unchanged.
- macOS: `Backend::draw_tab_bar_with_chrome`/`draw_tab_bar_with_chrome_layout`/
  `draw_tab_bar_with_chrome_and_glyphs` now all honour
  `TabChrome::focused_index`, painting a `Theme::focus_ring_color` ring at
  `Style::focus_ring_width` around the named tab's whole slot — reaching
  the gallery (`quadraui-gallery/src/demos/tab_bar.rs`) and
  `quadraui-binding-core::render`'s existing `TabChrome::focused_index`
  wiring, not only the `_and_glyphs` call a direct caller rarely uses.
  `macos/tab_bar.rs`'s `draw_tab_bar_icons_with_glyphs` strokes the ring
  flush with (inset by half the stroke width from) the tab's own slot
  bounds — not the outset gap `focus_ring_geometry` (`TextInput`/`Button`)
  uses, which would ink outside the row's top/bottom and into the next
  tab's background — in a pass *after* every tab's own paint, so a later
  tab's opaque background fill can never clobber an earlier tab's ring.
  `active_frame` bracket framing is still unsupported on this backend.
  `focused_index: None` (a click) paints no ring, matching
  `TabChrome::focused_index`'s own focus-visible-suppression convention.
  `quadraui::macos::tab_bar::draw_tab_bar_icons_with_glyphs`'s added
  `focused_index: Option<usize>` parameter is a source break for any
  external caller of that `pub` free function; no consumer hits
  (`grep -rn 'draw_tab_bar_icons_with_glyphs' ~/src/coord-tui/src
  ~/src/vimcode/src` is empty — both consumers only reach tab-bar
  painting through the `Backend` trait methods above, which keep their
  existing signatures).
- GTK: `gtk::tab_bar::draw_tab_bar_icons_with_chrome_and_glyphs` now
  honours `TabChrome::focused_index` too, painting a
  `Theme::focus_ring_color` ring at `Style::focus_ring_width` around the
  named tab's whole slot — no new parameter needed, since `TabChrome`
  (already threaded through every `draw_tab_bar_with_chrome*` entry
  point on `GtkBackend`) carries `focused_index` itself. Strokes flush
  with (inset by half the stroke width from) the tab's own slot bounds,
  square even on the active tab's rounded chip, in a pass after every
  tab's own paint so a later tab's opaque background fill can never
  clobber an earlier tab's ring — the same geometry convention this
  bar's macOS twin above uses. `focused_index: None` (a click) paints no
  ring, matching `TabChrome::focused_index`'s own
  focus-visible-suppression convention.
- Win: `win::tab_bar::draw_tab_bar_icons_with_glyphs` now honours
  `TabChrome::focused_index` too, via a new `focused_index: Option<usize>`
  trailing parameter, painting a `Theme::focus_ring_color` ring at
  `Style::focus_ring_width` around the named tab's whole slot through
  `win::text::stroke_rect` (which insets the stroke by half its own
  width, unlike the Cairo/CoreGraphics callers its macOS/GTK siblings
  pre-inset for) in a pass after every tab's own paint, so a later tab's
  opaque background fill can never clobber an earlier tab's ring.
  `WinBackend::draw_tab_bar_with_chrome_and_glyphs` now forwards
  `chrome.focused_index` into it instead of ignoring `chrome` outright;
  `WinBackend` also now overrides `draw_tab_bar_with_chrome` and
  `draw_tab_bar_with_chrome_layout` (previously only
  `draw_tab_bar_with_chrome_and_glyphs` honoured `chrome`), so the
  gallery and `quadraui-binding-core`'s render path — the entry points
  they actually call — paint the ring too. `active_frame` bracket
  framing is still unsupported on this backend. `focused_index: None` (a
  click) paints no ring, matching `TabChrome::focused_index`'s own
  focus-visible-suppression convention. `win::tab_bar::draw_tab_bar_icons_with_glyphs`'s
  and the crate-internal `draw_tab_bar_icons_layout_with_state`'s added
  `focused_index` parameters are a source break for any external caller
  of those `pub`/`pub(crate)` free functions; no consumer hits
  (`grep -rn 'draw_tab_bar_icons_with_glyphs\|draw_tab_bar_icons_layout_with_state'
  ~/src/coord-tui/src ~/src/vimcode/src` is empty — both consumers only
  reach tab-bar painting through the `Backend` trait methods above,
  which keep their existing signatures).

### Changed
- **Breaking (TUI rasteriser helpers):** `quadraui::tui::draw_button` and
  `quadraui::tui::draw_button_interactive` take a trailing
  `nerd_fonts_enabled: bool`, picking `Icon::glyph` vs. `Icon::fallback`
  for `Button::icon`. `Backend::draw_button`/`draw_button_with_state` —
  what a consumer actually calls — are unchanged; `TuiBackend` forwards
  its own Nerd Fonts flag. No consumer hits: `grep -rn 'draw_button\b\|
  draw_button_interactive\|tui_button_layout' ~/src/coord-tui/src
  ~/src/vimcode/src` finds only `backend.draw_button(...)` (the trait
  method) in `vimcode/src/render/welcome.rs`.

### Fixed
- Win `Backend::waker` payloads queued before the window existed (from
  `AppLogic::setup`, or a background thread racing window creation) are now
  delivered: `WinBackend::attach_surface` posts one wake once the `HWND` is
  live, so `wndproc` drains the pending `UiEvent::User` queue instead of
  leaving it stranded until some later wake.
- GTK `Backend::draw_focus_ring` (`gtk::backend`) no longer strokes over a
  tooltip or toast painted earlier the same frame: `gtk::run::render_frame`
  paints the generic tab-stop focus ring *after* `AppLogic::render` returns,
  which previously also put it on top of any tooltip/toast `render` had
  drawn over that same rect, inverting the overlay-order contract
  (`quadraui-binding-core::host::render_overlays`'s doc: "tooltip, toast
  topmost of all"). `GtkBackend` now records every tooltip/toast bound
  painted this frame and skips the part of the ring's perimeter stroke band
  that overlaps one, so a toast inset entirely inside a large focused
  widget still leaves the ring intact. Adds pixel regressions for both
  directions, a toast-over-bordered-focused-editor regression
  (`gtk::toast`), and an end-to-end test driving
  `compose::HoverTooltipTracker` through real `GtkDriver` `MouseMoved`
  dispatch + the new `GtkDriver::tick` seam to show/hide a tooltip from
  pointer input.
- GTK's `TabBar` rasteriser (`gtk::tab_bar::draw_tab_bar_icons_with_chrome_and_glyphs`)
  now ellipsis-fits the one tab the strip has room to show only partially,
  through the shared `primitives::tab_bar::fit_tab_label`, instead of
  dropping that tab from the strip outright: the shared `TabBar::layout`
  engine only ever shows a tab at its full measured width or omits it, so
  this shrinks that tab's measured label width and recomputes the layout
  when a shortened label would fit the remaining strip space, keeping its
  close glyph fully on-screen.
- GTK `Backend::draw_scrollbar` (`gtk::backend`) now follows the overlay
  scrollbar idle-fade seam (`primitives::scrollbar::idle_fade_opacity`)
  instead of painting at permanent full opacity: `gtk::run`'s scroll
  controller resets the fade clock on every wheel/trackpad delta via the new
  `GtkBackend::note_scroll_activity`, and `draw_scrollbar` paints through
  `native_surface_paint::paint_with_opacity` at the resulting opacity —
  mirroring the macOS/Win legs. New test seams
  `GtkBackend::set_scroll_last_interaction`/`set_fade_clock_override` let a
  headless pixel test assert the fade curve deterministically.
- GTK's Cairo `DataTable` rasteriser (`gtk::data_table`) now scales its
  vertical and horizontal scrollbars by the same idle-fade opacity through a
  new crate-internal `draw_data_table_with_opacity`, instead of always
  painting them at full opacity.
- GTK `Backend::tree_vscrollbar` (`gtk::backend`) now resolves its track
  width from the live `Style::scrollbar_width` instead of the fixed
  `layout_metrics::pixel::TREE_VSCROLLBAR_WIDTH` literal — a host-set
  override now reaches the hit-tested geometry, matching what `draw_tree`'s
  shared painter already paints and the same convention
  `Backend::list_vscrollbar` already follows.
- Added a GTK-specific regression test
  (`gtk::tree::tests::tree_controller_render_does_not_double_paint_scrollbar`)
  confirming `TreeController::render` paints the explorer tree's overlay
  scrollbar exactly once on GTK, pixel-for-pixel matching a bare `draw_tree`
  call — the GTK leg of the double-paint/extra-wide fix already shared via
  `Backend::tree_paints_own_scrollbar`.
- `Palette`'s GTK scrollbar (`gtk::palette`) now exposes a thumb/track click
  target as wide as `Style::scrollbar_width`'s default, instead of the
  narrower 6px visual bar `native_surface_paint`'s own `SB_W` convention
  paints — the painted bar is unchanged, only the hit region widens, so a
  click near (not just exactly on) the thumb/track now registers.
- Win `Backend::tree_vscrollbar` (`win::backend`) now resolves its track
  width from the live `Style::scrollbar_width` instead of the fixed
  `layout_metrics::pixel::TREE_VSCROLLBAR_WIDTH` literal — a host-set
  override now reaches the hit-tested geometry, matching what
  `draw_tree`'s shared painter already paints and the same convention
  `Backend::list_vscrollbar` already follows.
- Win-GUI `Backend::draw_scrollbar` (`win::backend`) now follows the overlay
  scrollbar idle-fade seam (`primitives::scrollbar::idle_fade_opacity`)
  instead of painting at permanent full opacity: `win::run`'s
  `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL` handler resets the fade clock on every
  wheel/trackpad delta via the new `WinBackend::note_scroll_activity`, and
  `draw_scrollbar` paints through `native_surface_paint::paint_with_opacity`
  at the resulting opacity — mirroring the macOS leg
  (`MacBackend::note_scroll_activity`/`scrollbar_fade_opacity`). New test
  seams `WinBackend::set_scroll_last_interaction`/`set_fade_clock_override`
  let a headless pixel test assert the fade curve deterministically.
- GTK `TabBar` painter (`gtk::tab_bar`) now insets a tab's label, icon and
  close/dirty glyph from the tab edge by `Style::tab_padding_x` instead of
  a fixed 14px literal (default style value: 10px, VS Code's own tab
  inset) — tab widths and hit rects grow to match, mirroring
  `row_padding_x`'s treatment in the shared list/tree/menu/palette
  painter and the macOS `TabBar`'s own `tab_padding_x` wiring. `GtkBackend`'s
  no-paint `tab_bar_layout`/`resolve_tab_bar_layout` twins (and their
  `_with_chrome` variants) read the same style token, so paint and
  hit-test geometry cannot drift apart. `bar.compact` keeps its own fixed
  2px inset, unaffected by this token.
- macOS `Backend::draw_focus_ring` (`macos::backend`) no longer strokes over
  a tooltip or toast painted earlier the same frame. `super::run::render_frame`
  paints the generic tab-stop focus ring *after* `AppLogic::render` returns
  (so it stays visible on top of ordinary widget content), which also put it
  on top of any tooltip/toast `render` had drawn over the same rect,
  inverting the overlay-order contract documented on
  `Backend::draw_focus_ring` itself: tooltip/toast stay topmost of all. The
  ring now skips only the part of its own perimeter stroke band (not the
  whole focused rect) that a tooltip/toast bound recorded this frame
  actually overlaps, so a toast or tooltip that lands entirely inside a
  large focused widget — never touching the stroke itself — still gets its
  ring.
- Win-GUI `Backend::draw_focus_ring` (`win::backend`) no longer strokes over
  a tooltip or toast painted earlier the same frame — the same
  `super::run::render_frame`-calls-the-ring-after-`AppLogic::render` ordering
  bug `macos::backend::MacBackend::draw_focus_ring`'s fix above addresses,
  now closed on Win-GUI too. `WinBackend` records every tooltip/toast bound
  painted this frame; if any one of them overlaps the ring's perimeter
  stroke band anywhere (not the whole focused rect), `draw_focus_ring`
  skips painting the ring entirely for that call, so a toast or tooltip
  inset entirely inside a large focused widget, never touching the stroke
  band, still leaves the ring intact.
- macOS `TabBar` painter (`macos::tab_bar`) now ellipsis-fits a tab's label
  into whatever space is left on the strip via the shared
  `primitives::tab_bar::fit_tab_label`, instead of dropping the whole tab
  when its full (self-sized) width would overflow the bar — the close
  glyph's hit box stays positioned off the fitted label, so it always lands
  fully inside the tab's shrunk slot.
- Win-GUI `TabBar` painter (`win::tab_bar`) now measures and positions tabs
  by hand, mirroring `macos::tab_bar`'s approach, and ellipsis-fits a tab's
  label into whatever space is left on the strip via the shared
  `primitives::tab_bar::fit_tab_label`, instead of dropping the whole tab
  when its full (self-sized) width would overflow the bar — the close
  glyph's hit box stays positioned off the fitted label, so it always lands
  fully inside the tab's shrunk slot.
- macOS `TabBar` painter (`macos::tab_bar`) now insets a tab's label, icon
  and close/dirty glyph from the tab edge by `Style::tab_padding_x` instead
  of a fixed 14px literal (default style value: 10px, VS Code's own tab
  inset) — tab widths and hit rects grow to match, mirroring
  `row_padding_x`'s treatment in the shared list/tree/menu/palette painter.
  `bar.compact` keeps its own fixed 2px inset, unaffected by this token.
- Win-GUI `TabBar` painter (`win::tab_bar`) now insets a tab's label, icon
  and close/dirty glyph from the tab edge by `Style::tab_padding_x` instead
  of a fixed 14px literal (default style value: 10px, VS Code's own tab
  inset), threaded through `WinBackend::current_style` the same way
  `row_padding_x` already reaches `win::list`/`win::tree`. Tab slot widths
  and hit rects grow to match, mirroring the macOS/GTK treatment above.
- GTK `DataTable` header, body and footer cells too wide for their column
  now ellipsis-truncate via the shared `fit_text_prefix` (Pango-measured),
  matching every other backend's `native_surface_paint`, instead of
  clipping mid-glyph — the per-cell `cr.clip()` stays as an overflow
  guard, not the primary truncation path.
- Terminal grid floor raised to 3 columns so a 3-column-wide character
  can't panic vt100.
- `Form`'s shared painter now clips to its own bounds (`surface_push_clip`/
  `surface_pop_clip`) on every backend, so a row whose content overflows a
  layout-clamped height — e.g. `Toggle`'s checkbox-size floor on a thin,
  scroll-clipped last row — never bleeds past the form into whatever a host
  paints below it (a status bar, another section).
- macOS `Backend::set_cursor` no longer reverts to the arrow on the next
  mouse move: `MacBackend` now stashes the requested `PointerShape`, and
  `QuadraView` installs an `NSTrackingArea` (`CursorUpdate`,
  `EnabledDuringMouseDrag`) that reapplies it from `cursorUpdate:` /
  `resetCursorRects` on every subsequent move, including mid-drag. The
  `AppShell` sidebar/main-content divider now sets this resize cursor
  automatically on hover and drag, on every backend, and keeps it even
  when the app's own `ShellApp::handle` sets a different cursor for the
  same `MouseMoved`. `PointerShape::ColResize`/`RowResize` now map to
  macOS's horizontal/vertical resize cursors instead of the plain arrow.
- `quadraui-binding-core`'s `data_table_key_event` now maps Enter on a
  focused `DataTable` to `DataTableEvent::RowActivated { idx }` — the
  keyboard equivalent of a pointer double-click — instead of being a no-op;
  previously only Up/Down mapped to `RowSelected` and Enter fell through
  unhandled. A no-op when nothing is selected, since there is no row to
  activate.
- `quadraui-binding-core`'s new `list_key_event` maps Enter on a focused
  `List` to `ListViewEvent::ItemActivated { idx }` — the same keyboard
  parity `data_table_key_event` already has for `DataTable`'s own
  `RowActivated`, and the same event `A11yAction::Click` already produced
  for a list item. Previously no code path ever constructed
  `ItemActivated`: Enter on a focused list only ever fell through as a raw
  `ListViewEvent::KeyPressed`. A no-op on an empty list, since there is no
  row to activate.
- `MultiSectionView`'s GTK/macOS/Win section-header chevron now paints the
  same codicon `CHEVRON_DOWN`/`CHEVRON_RIGHT` glyph `TreeView`'s own GUI
  paint path substitutes for its default `▾`/`▸`, instead of the plain
  Unicode triangle — a section header now reads as the same control as the
  tree it expands/collapses. `PipelineView`'s GTK/macOS/Win stage status
  icon likewise paints a codicon (`check`/`circle-filled`/`close`/`circle`/
  `dash`/`history`) in place of `status_glyph`'s plain `✓`/`●`/`✗`/`·`/`─`/
  `↻`, and `Board`'s card badge icon paints a codicon in place of
  `badge_icon`'s plain `✓`/`●`/`↩`/`✗`/`·`; TUI is unaffected on all three
  (`status_glyph`, `badge_icon` and the `▾`/`▸` defaults are unchanged
  there).
- `compose::FilePickerController`/`FolderPickerController`'s folder/file row
  icons now use `Icon::codicon` (glyph = the real codicon, fallback = the
  same emoji they always painted), so a GUI host paints a vector icon
  instead of the raw 📁/📄/⚙ emoji while TUI (`nerd_fonts_enabled` defaults
  `false`) is pixel-unchanged.
- `Button::icon`/`icon_position`/`icon_gap` now actually paint on GTK,
  macOS and Win — `primitives::button::native_surface_paint::paint` (the
  helper all three backends' `draw_button`/`draw_button_with_state` call)
  previously ignored those fields entirely, so a leading/trailing icon set
  on any GUI backend silently painted nothing. The icon glyph (always
  `Icon::glyph`; GUI backends carry the bundled codicon font
  unconditionally, same rationale as `MacBackend`/`GtkBackend`/
  `WinBackend`'s own `nerd_fonts_enabled` field doc) and the label now
  paint as one centred unit, `icon_gap` apart, ordered per
  `icon_position`, inset from the button's own edge by at least
  `Style::padding` (`ButtonMetrics::padding_x`'s own source) rather than
  flush against it with no inset at all. `ButtonVariant`/`ButtonMetrics`/
  `Theme` are unchanged; this is a paint-body fix behind the existing
  `native_surface_paint::paint` signature, so every one of its three
  callers keeps compiling unchanged. TUI already painted the icon
  correctly and is unaffected.

### Added
- The shared `primitives::{tree,list}::native_surface_paint` painters every
  GTK/macOS/Win32 rasteriser's `TreeView`/`List` vertical scrollbar routes
  through now read `Style::scrollbar_width` instead of the fixed
  `layout_metrics::pixel::TREE_VSCROLLBAR_WIDTH` constant (`ListView` gained
  a new `vscrollbar_with_track_width` method, mirroring `TreeView`'s own, so
  its existing `vscrollbar` stays backward-compatible). `DataTable` keeps
  its own fixed `pixel::DATA_TABLE_SCROLLBAR_WIDTH` (`8.0`) override and
  `Palette` keeps its own `6.0` convention — neither reads this token; see
  `Style::scrollbar_width`'s own doc for why. Every GTK/macOS/Win32
  backend's `Backend::list_vscrollbar` hit-test now also passes
  `self.current_style.scrollbar_width` (via `vscrollbar_with_track_width`),
  the same field the shared painter reads, so `List`'s painted track and
  its hit-tested track can never drift apart at a non-default width;
  `Backend::tree_vscrollbar` still passes the fixed constant (a no-op
  today, since it equals this field's default). Win32's own `List`
  rasteriser (`win::list::draw_list`) now takes the live `&Style` its
  `WinBackend` caller holds instead of building a local `Style::default()`,
  so a host-set `scrollbar_width` reaches the Win32 list scrollbar the
  same as GTK/macOS. `ListView::vscrollbar`/`vscrollbar_with_track_width`
  already returned `None` once every row fits the viewport — the "always
  visible bar" acceptance item was never a painter bug — and that's now
  pinned by a shared-painter test asserting no scrollbar fill is emitted
  when content fits; `Palette` keeping its own narrower `6.0` scrollbar
  convention instead of this token stays an explicit, documented scope
  exclusion (see `Style::scrollbar_width`'s own doc), not an oversight.
  `primitives::scrollbar` also gained `idle_fade_opacity` (a
  `Transition`-based, headless-clock-testable opacity curve for an
  overlay scrollbar's hover/scroll-then-idle fade, built on the new
  `SCROLLBAR_FADE_HOLD`/`SCROLLBAR_FADE_OUT` constants) and
  `native_surface_paint::paint_with_opacity` (the render-side multiplier
  hook `paint` now delegates to at `opacity = 1.0`) — the backend-neutral
  seam a follow-up per-backend issue wires to a live last-interaction
  timestamp.
- `Style::row_padding_x`/`Style::tab_padding_x` — the horizontal inset a
  `List`/`TreeView`/`ContextMenu`/`Palette` row's leading content starts
  at (`row_padding_x`, default `8.0`; `ContextMenu` also uses it for its
  trailing check-glyph/submenu-arrow/shortcut) and a tab strip's label
  reserves from its edge (`tab_padding_x`, default `10.0`, consumed by
  each backend's own `tab_bar.rs` in a follow-up). The shared
  `primitives::{list,tree,context_menu,palette}::native_surface_paint`
  painters every GTK/macOS/Win32 rasteriser calls now read
  `row_padding_x` directly, so a GUI list/tree/menu/palette row's
  leading content no longer paints flush against its own edge. The
  `TreeView` chevron hit region (`layout_metrics::tree_layout`/
  `tree_layout_measured`) now takes `row_padding_x` too, so the painted
  chevron and its click region can't drift apart when a host sets a
  non-default value. TUI is cell-quantised and drops below one cell
  (see `style.rs`'s module doc); no TUI primitive reads either field
  yet.
- `quadraui-binding-core`'s render-callback layout tree now accepts
  `"padding"`/`"margin"` on a `"split"`, `"tabs"` or `"panel"` node, and
  `"gap"` on a `"split"` node (the space between its two panes) — the
  same wire shape and cell-quantised TUI degrade `"row"`/`"column"` nodes
  already had. `"gap"` stays a decode error on `"tabs"`/`"panel"`, which
  have no second sibling to space it from.
- `gtk::GtkRunner::waker() -> Arc<dyn Fn(UserPayload) + Send + Sync>` — this
  runner's own live window's `Backend::waker` closure, captured off its
  `GtkBackend` before `activate` moves the rest of it into that window's
  event-controller closures. Lets an embedding host (`quadraui-node`'s own
  `startNative`) swap a shared waker handle onto a live `GtkRunner` session
  the same way it already could for `tui::TuiRunner::backend().waker()`, so
  a background thread's `post`/`wake`/`postAfter` call is actually
  delivered while a GTK native session is running instead of only before
  or after one.
- `Backend::draw_list_with_state`/`draw_tree_with_state` — additive
  `hovered_idx`/`pressed_idx: Option<usize>` twins of `draw_list`/
  `draw_tree` that tint the hovered/pressed row via the new
  `Theme::list_hover_bg`/`list_pressed_bg`/`tree_hover_bg`/`tree_pressed_bg`
  accessor methods (derived from existing fields, no new `Theme` field).
  Index-keyed rather than `InteractionState`-keyed — see `interaction.rs`'s
  module doc for why `ListItem`/`TreeRow` rows stay out of the
  `WidgetId`-keyed store. New `compose::ListHoverTracker`/
  `TreeHoverTracker` do the mouse-move-to-row-index bookkeeping, built on
  the same engine `compose::ToolbarHoverTracker` now shares. Implemented
  for real on GTK (verified headlessly via `GtkDriver`); every other
  backend's default forwards to the existing `draw_list`/`draw_tree`,
  unchanged.
- `Theme::success_fg`/`success_bg`/`danger_bg`/`warning_bg`/`info_bg` —
  accessor methods (not new fields, per `theme.rs`'s "adding a field here
  is a BREAKING change" rule) giving `Toast` and `Form` validation a VS
  Code-like success/warning/danger/info banner palette derived from
  existing fields (`git_added`, `error_fg`, `warning_fg`, `accent_bg`).
  `Toast`'s `Success`/`Warning`/`Error` severity tints (`Info` stays on
  the neutral `surface_bg` panel colour) and `Form`'s validation-message
  strip background now paint through these instead of a mix of hardcoded
  RGB literals and raw foreground fields; an app overrides a role by
  recolouring the field it derives from (e.g. `set_theme({"error_fg":
  ...})` also recolours `danger_bg`).
- `Icon::codicon` gained twelve more names (`"play"`, `"debug-pause"`,
  `"flag"`, `"check"`, `"close"`, `"circle"`, `"dash"`, `"sync"`,
  `"history"`, `"layout"`, `"layers"`, `"database"`, plus
  `"chevron-right"`/`"chevron-down"` aliasing the existing `TreeView`
  chevron codepoints) covering the toolbar, pipeline, section-header and
  activity-bar chrome glyphs a GUI app's own icon table needs.
- `ContextMenuItem::icon: Option<Icon>` — an optional leading icon, painted
  in the same reserved gutter column `ContextMenuItem::checked`'s `✓` uses
  (a checkable item's state mark always wins that shared slot over its own
  icon). GTK/macOS/Win/TUI all paint the resolved codicon/Nerd Font glyph
  through their respective `*::draw_context_menu` `Backend` methods, which
  now call the glyph-override-aware paint path (`native_surface_paint::
  paint_with_glyphs` on GUI, `tui::draw_context_menu_with_glyphs` on TUI)
  instead of the glyph-override-blind one, so `Backend::nerd_fonts_enabled`
  resolves an item's icon the same way it already does for `ListItem`/
  `TreeRow`; TUI paints the resolved glyph's first `char` in the same
  single-cell gutter `checked` already uses. `#[serde(default)]`, so
  existing on-disk/wire `ContextMenuItem` JSON keeps decoding unchanged —
  but `ContextMenuItem` is not `#[non_exhaustive]`, so an exhaustive Rust
  struct literal (no `..Default::default()`/`..action_item(...)`) needs a
  new `icon: None` arm, which is a breaking change for that call site and
  needs the minor version bump at the next develop→main promotion.
- `Icon::codicon(name, fallback) -> Option<Icon>` and
  `TabIcon::codicon(name, color) -> Option<TabIcon>` build an icon from the
  bundled codicon font's name table (`"folder"`, `"file-code"`,
  `"git-branch"`, …) instead of a raw glyph string. No backend changes are
  needed to paint it — every GUI backend already appends the bundled
  codicon font last in its text-rendering fallback chain, so the resolved
  glyph renders through the same `Icon::resolve` path any other
  app-supplied glyph already goes through; TUI falls back to the caller's
  own text when nerd fonts are off. `Icon` and `TabIcon` additionally
  `Deserialize` a `{"codicon": "folder", ...}` wire shape (alongside the
  pre-existing `{"glyph": ..., ...}` one), so a `quadraui-py`/
  `quadraui-node` app can pass a codicon name in a descriptor dict without
  hand-encoding a PUA codepoint. See `quadraui/src/codicon_names.rs` for
  the full curated name list, also inlined on `Icon::codicon`'s doc. New
  `examples/{tui,gtk}_codicon_tree.rs` demo a file-explorer-shaped
  `TreeView` using it.
- `ColumnWidth::FixedCells(f32)` and `ColumnWidth::FixedPx(f32)` — explicit-
  unit replacements for the now-deprecated `ColumnWidth::Fixed(f32)`.
  `FixedCells` is always read in cells: unchanged on TUI, and scaled up by
  the pixel backend's own measured average glyph width on GTK/macOS/Win, so
  `FixedCells(10.0)` reads as roughly the same ten-glyph-wide column on
  every backend. `FixedPx` is always read in pixels: unchanged on a pixel
  backend, and divided by a nominal 8px terminal cell on TUI. `ColumnWidth`
  is now `#[non_exhaustive]`. Fixes the gallery `DataTable` demo's
  `Fixed(10.0)` "Restarts" column reading as a one-glyph-wide sliver on a
  pixel backend instead of the ten-cell-wide column it paints on TUI; the
  gallery demo and `examples/common/data_table_app.rs` now declare it
  `FixedCells(10.0)` instead. Covered by new unit tests in
  `primitives::data_table`, `quadraui-py/tests/test_data_table_interactions.py`,
  and `quadraui-node/tests/data_table_interactions.test.ts`.
- `ListViewEvent::ItemDoubleClicked { idx }` and
  `DataTableEvent::RowDoubleClicked { idx }` — distinct double-click events,
  mirroring `TreeEvent::RowDoubleClicked`, so an app can tell "select" apart
  from "open" instead of both folding into `ItemActivated`/`RowActivated`.
  `quadraui-binding-core`'s `semantic_event_for_hit` now checks its own
  `double_click` flag for a `DataTableRow` hit (previously ignored there, so
  every row click — single or double — reached the binding as
  `RowActivated`): a plain click now resolves to `DataTableEvent::RowSelected`
  and a real double-click to the new `RowDoubleClicked`; a `ListItem` double
  click now resolves to `ItemDoubleClicked` instead of reusing
  `ItemActivated`, mirroring how `TreeEvent::RowDoubleClicked` was added
  previously. `RowActivated`/`ItemActivated` keep their documented
  click-or-Enter meaning
  for native `Backend` consumers that construct them directly. Covered by
  `quadraui-binding-core::engine` tests and `quadraui-py`'s
  `test_data_table_interactions.py` / inline `lib.rs` list test.
- `Theme::focus_ring_color()` — derived from `accent_fg` (no new field,
  matching `Theme::tab_active_border_top`'s pattern), the colour the
  shared `Button` rasteriser (`button::native_surface_paint`) now
  strokes an outset focus ring in for a focused, enabled button on GTK,
  macOS and Win32, at `Style::focus_ring_width`. `compose::FocusRing`
  gains `is_focus_visible()`/`set_focus_visible()`: a keyboard move
  (`advance`/`retreat`/`focus_first`) marks the ring visible, a
  click-to-focus `set()` suppresses it (VS Code's `:focus-visible`
  convention) — a host composes a primitive's `has_focus`/`focused`
  bool as `ring.is_focused(id) && ring.is_focus_visible()` to pick this
  up. `List`/`TreeView`/`TextInput`/`TabBar` still paint only their
  pre-existing selection/border focus treatment — ringing those too
  needs threading `Style` through several more per-backend paint
  wrappers each and is tracked as follow-up work, not done here.
- `ControlWidth` (`Fill` / `Fixed(px)` / `Content`) plus `Form::control_width`/
  `FormField::control_width` and `Form::min_control_width`/
  `FormField::min_control_width` — every non-item-based `FieldKind`
  (`Toggle`, `TextInput`, `PasswordInput`, `TextArea`, `ReadOnly`, `Slider`,
  `ColorPicker`, `Dropdown`, `ComboBox`, `DatePicker`) now starts its control
  at one shared column right after the label, instead of each kind
  separately hugging the row's right edge. `Fill` (the default) stretches
  the control to the row's right edge; `Fixed` is an exact width (cells for
  TUI, device pixels for GTK/macOS/Win, the same dual-unit convention as
  `label_width`); `Content` sizes to the control's own natural content,
  repositioned but otherwise matching the pre-existing behaviour.
  `min_control_width` floors the resolved width so a narrow `Fixed`/`Content`
  column never clips its value below a usable size — a text input whose
  column is narrower than its value now clips the value at the box's inner
  edge on GTK/macOS/Win too, rather than drawing it through the box's
  border. All additive
  `#[serde(default)]` fields. `examples/common/form_control_width.rs`
  (`tui_form_control_width` / `gtk_form_control_width`) exercises all three
  modes side by side; `tests/tui_example_driver.rs`'s `form_control_width_*`
  tests cover each mode headlessly on TUI.
- `Style::scrollbar_width` (default `10.0`, matching the existing
  `TREE_VSCROLLBAR_WIDTH` constant) — a themeable seam for the
  `List`/`TreeView`/`DataTable` vertical scrollbar track width.
  Additive field on the already-`#[non_exhaustive]` `Style` struct; no
  pixel-backend rasteriser reads it yet. `TreeView` paints its vertical
  scrollbar through one shared function (`tree::native_surface_paint`)
  that GTK, macOS and Win32 all call, so wiring the tree to this token
  is a single follow-up, not one per backend. `DataTable` paints at its
  own, separate `DATA_TABLE_SCROLLBAR_WIDTH` constant (`8.0`, not
  `10.0`), so wiring it to this token is a second, independent
  follow-up that widens that scrollbar unless it also adds a
  `DataTable`-specific override.
- `Backend::draw_button_with_state(rect, button, &InteractionState)` — a
  `Button` rasteriser that tints the background when the button is
  hovered/pressed, keyed by `button.id`. Additive: `draw_button` is
  unchanged and `draw_button_with_state` defaults to forwarding to it, so
  every existing call site and backend implementor keeps compiling.
  Implemented for real on TUI, GTK, macOS and Win (all four share the
  button paint path). New `Theme::button_hover_bg(base)` /
  `Theme::button_pressed_bg(base)` accessor methods derive the tint from
  `Theme::accent_fg` — no new `Theme` field. `examples/{tui,gtk}_controls`
  demonstrate it; `tests/tui_example_driver.rs`'s
  `controls_button_hover_paints_hover_background_at_the_cursor` asserts the
  painted consequence headlessly.
- `tui::TuiRunner` gains `parts_mut(&mut self) -> (&mut TuiBackend, &mut A)`,
  disjoint mutable access to both the backend and the `AppLogic` it drives
  — for host code running inside `run_tui`/`run_native` that needs to call a
  `&mut dyn Backend` method (e.g. `compose::ContextMenuController::open`) and
  mutate `AppLogic`-owned controller state in the same call, outside the
  `step`/`pump` path where both are normally threaded through together.
  Mirrors `tui::testing::TuiDriver::parts_mut`'s shape for the headless
  driver, backing `quadraui-py`'s handler-safe deferred-action queue.
- `UiEvent` gains three variants routing the remaining in-canvas overlay
  primitives' interactive regions through the same anchored-overlay slot
  `MessageDialogResolved`/`ContextMenuItemActivated` already use:
  `ToastActionClicked(WidgetId)` (a `Toast` action button),
  `CompletionItemActivated(WidgetId, usize)` (a `Completions` item, by
  popup id + index), and `RichTextLinkClicked(WidgetId, String)` (a
  `RichTextPopup` link, by popup id + URL). `quadraui-binding-core`'s
  `InteractionEngine` gains the matching `show_toast`/`dismiss_toast`,
  `show_tooltip`/`hide_tooltip`, `show_completions`/`dismiss_completions`,
  `show_float`/`dismiss_float`, and `show_rich_text_popup`/
  `dismiss_rich_text_popup` surfaces, exposed on `quadraui-py`'s `QuiApp`.
- `compose::MenuSystem` gains a `Default` impl (equivalent to
  `MenuSystem::new(Vec::new())`) and `tui::testing::TuiDriver` gains
  `parts_mut(&mut self) -> (&mut TuiBackend, &mut A)`, disjoint mutable
  access to both the backend and the `AppLogic` it drives. Both back
  `quadraui-py`'s menu-bar/context-menu binding, which needs to hold a
  `MenuSystem` field with no menus yet and to call
  `compose::ContextMenuController::open` (which takes `&mut dyn Backend`)
  while also mutating the app's own controller state in the same call.
- `Backend` gains `set_focus(&mut self, id: Option<WidgetId>) -> bool`, so a
  click landing on a focusable widget can move keyboard focus to it instead
  of leaving focus wherever Tab/Shift+Tab last left it. `quadraui-py`'s
  `PyAppLogic::handle` calls it on `MouseDown` for any widget in its own
  `tab_stops`, emitting a `FocusChanged` event ahead of the click's own
  semantic event. `Backend` is in-tree-only (no downstream consumer
  implements it), but every in-tree backend (TUI, GTK, macOS, Win, plus the
  test/testing recording backends) now implements the method since the
  trait has no default.
- `quadraui-py`'s `semantic_event_for_hit` now covers a tree row's chevron
  (`TreeEvent::RowToggleExpand`) and a double-click on a tree row
  (`TreeEvent::RowDoubleClicked`); the semantic-substitution pass in
  `PyAppLogic::handle` runs on `DoubleClick` as well as `MouseDown`.
- `TreeEvent` gains `RowRenameChanged { path, text, cursor, selection_anchor }`,
  `RowRenameCommitted { path, text }`, and `RowRenameCancelled { path }`.
  `quadraui-binding-core`'s `tree_edit::tree_row_rename_key_event` applies a
  key pressed while a `TreeRow::edit` is active (typing, Backspace/Delete,
  Left/Right/Home/End with optional Shift-extend, Enter, Escape) into the
  row's next `TreeRowEditState` instead of leaving it to every binding's own
  handler to reimplement cursor/selection math for a tree-row rename, the
  same way `apply_text_input_edit` already does for a standalone
  `TextInput`.
- `quadraui-py`'s `tabs` layout node now accepts a per-tab `"is_dirty"` and
  `"is_preview"` (mapping to `TabItem::is_dirty`/`is_preview`) and a
  strip-level `"scroll_offset"`, `"right_segments"`, `"active_accent"`, and
  `"compact"` (mapping to the identically named `TabBar` fields) — the same
  fields the standalone `tab_bar` leaf already accepted, now also honored by
  the `tabs` container node.
- `ShellApp` gains a `setup_shell(&mut self, ctx: &ShellContext)` hook, called
  once right after `ShellApp::setup` with a `ShellContext` already reaching
  the real `AppShell` — strictly before the first `render()`. Non-breaking:
  it has a no-op default, so existing `ShellApp` implementors are unaffected.
  This lets a consumer reconcile shell/sidebar state from live backend or
  startup state (not just the static `ShellConfig` seed read at construction
  time) on frame 0, on every backend, since `ShellAdapter::setup` is the one
  code path shared across TUI, GTK, macOS and Win.
- `quadraui-py`: extra primitives inserted with `insert_extra` take part in the
  binding's hit map, so a click on one reaches the Python handler with the
  descriptor's `id` as the event's `widget` plus a `hit` detail. `switch` is the
  first interactive opt-in; display-only extras (`progress`, …) stay
  non-interactive, attaching neither `widget` nor `hit`.
- `Reaction::merge` is now `pub` (was `pub(crate)`), so a consumer combining
  `Reaction`s from the same event batch — the way `quadraui-py`'s click-to-focus
  combines its synthetic `FocusChanged` dispatch with the click's own —
  reuses this crate's precedence table instead of duplicating it.
- `UiEvent` gains `MessageDialogResolved(WidgetId)`, dispatched when an
  in-canvas message/alert/confirm `Dialog` opened via
  `compose::MessageDialogController` is resolved — the same shape
  `ContextMenuItemActivated` carries for a context-menu selection.
  `compose::MessageDialogController` gains `bounds(&self, backend: &dyn
  Backend) -> Rect`, the same `DialogLayout::bounds` `render`/`handle`
  already compute, for a caller that tracks a `ModalStack` entry for the
  open dialog. `quadraui-py` gains `QuiApp::show_message_dialog`, the
  "one call" anchored-overlay surface `show_context_menu` already has:
  it opens a `MessageDialogController` behind `InteractionEngine`, which
  routes every event to it (and pops its `ModalStack` entry on
  resolution) ahead of the menu-bar dropdown and context-menu popup,
  matching the dialog's own paint-on-top order — opening a dialog also
  closes either of those if one happens to be open underneath it.
  `show_message_dialog` rejects an empty `buttons` list and a button
  with a non-`None` `tint` (not yet honored by this surface) with
  `InvalidDescriptorError`. `quadraui-py` also gains
  `QuiApp::dismiss_message_dialog`, closing the open dialog (if any)
  without resolving it.
- `FindReplacePanel` derives `Serialize`/`Deserialize`, so it can be decoded
  from a binding's own wire format like every other primitive descriptor.
- `quadraui-py` gains five additive primitive kinds for `insert_extra`/the
  `render` callback's layout tree: `"editor"` (`Editor`), `"terminal"`
  (`Terminal`), `"canvas"` (`Canvas`), `"scroll_view"` (`ScrollView`), and
  `"find_replace"` (`FindReplacePanel`). All five paint, and all but `canvas`
  take part in the hit map (click-to-focus plus a `MouseDown`/`Scroll`'s
  `widget` resolving to them) the same way `switch`/`text_input` already do.
- `PlatformServices` gains `restore_from_trash(&self, path: &Path) ->
  ServiceResult<()>`, the inverse of `move_to_trash` — restores `path` from
  the platform trash/recycle bin back to its original location, for an
  "Undo" affordance on a delete-confirm toast. Defaults to
  `Err(BackendError::Unsupported)`; `tui`/`gtk`/`win` override it with a real
  implementation backed by the cross-platform `trash` crate's `os_limited`
  module (full support on TUI, same as `move_to_trash`). `macos` keeps the
  `Unsupported` default — `os_limited` has no macOS implementation, so there
  is nothing honest to override there.
- `TreeStyle` gains `bordered: bool` (default `false`). When set,
  `TreeView::layout` reserves a 1-cell/pixel margin on every edge of the
  viewport for a decorative frame, insetting `visible_rows`/`hit_regions`
  so painted content and hit-testing stay aligned. The TUI rasteriser
  (`tui::draw_tree`) paints that margin as a rounded border in
  `Theme::border_fg`, so a focused, bordered tree's generic focus-ring
  overlay (`tui::draw_focus_ring`) lands on the border instead of
  overwriting row 0's content — GTK/macOS/Win don't yet paint a frame in
  the reserved space (same opt-in-per-backend precedent as
  `TreeStyle::row_height`).
- `Style` gains five VS Code chrome-metric tokens: `tab_height` (35),
  `status_bar_height` (22), `activity_bar_width` (48), `row_height` (22) and
  `toolbar_height` (35), each with a matching `with_*` builder.

### Deprecated
- `ColumnWidth::Fixed(f32)` — ambiguous unit (cells on TUI, pixels on
  GTK/macOS/Win). Use `ColumnWidth::FixedCells` (always cells) or
  `ColumnWidth::FixedPx` (always pixels) instead; see this release's
  `### Added` entry. No removal planned yet.

### Changed
- GUI backends (macOS, GTK, Win) default `AppShell`'s tab strip, status bar,
  activity bar, sidebar header, bottom-panel tab row, `SidebarPanel` toolbar
  header, and `List`/`TreeView`/`DataTable` row pitch to the matching new
  `Style` chrome-metric token instead of scaling with the chrome/editor
  font's own line height — floored at that font's line height so an
  unusually large UI font size still isn't clipped. `Backend::set_style`
  overrides any of them; TUI is unaffected (`Style`'s chrome metrics are a
  documented no-op on a cell grid). `DataTable`'s header title text and
  `StatusBar`'s segment text (which also paints `AppShell`'s sidebar header
  title through the same shared paint path) are now vertically centred
  within their own band instead of anchored to its top, since that band can
  now be much taller than the text's own measured height.
- `AppShell` gains `layout_for(&self, backend: &dyn Backend, area: Rect) ->
  AppShellLayout`, the entry point `shell_adapter`'s canonical `ShellApp`
  path now uses instead of `AppShell::layout` — it reads `line_height`,
  `Style` (so a `Backend::set_style` override reaches the app-visible
  layout, not just what `AppShell::render` paints) and the snap function
  from the live `backend`, same as `AppShell::render`/`AppShell::handle`.
  `AppShell::layout` is unchanged (still resolves against
  `Style::default()`, documented) for callers with no `&dyn Backend` in
  hand. `ShellConfig::activity_bar_width_px`/`status_bar_height_px` now
  default to `None` (was `Some(48.0)`/`Some(22.0)`) so a `Backend::set_style`
  override on `activity_bar_width`/`status_bar_height` isn't permanently
  shadowed by a `ShellConfig`-pinned px value — `AppShell::compute_layout`'s
  own `Style`-token default already resolves to the same 48px/22px with no
  override, so a default-constructed `ShellConfig` paints identically.
- TUI: on a kitty-keyboard-capable terminal, a chord whose key is a shifted
  symbol now arrives as the shifted glyph rather than as the unshifted base
  key plus `shift` — `Ctrl+Shift+\` reaches `AppLogic` as `Key::Char('|')` +
  `ctrl`, not `Key::Char('\\')` + `ctrl` + `shift`. That is
  `REPORT_ALTERNATE_KEYS` semantics: the terminal reports which glyph the
  layout produces and crossterm resolves it, clearing `SHIFT` as it does.
  Not a compile break, but a consumer matching such a chord on the base-key
  glyph plus `shift` has to match the shifted glyph instead.
- `Form`/`FormField`'s new `control_width` defaults to `ControlWidth::Fill`,
  so every existing form on every backend repositions its controls from the
  row's right edge to the shared column right after the label on the next
  `quadraui` bump — not a compile break (the field is additive), but a
  visible layout change for any consumer that builds `Form`/`FormField`
  literals (`grep -rn 'FormField\s*{\|Form\s*{' ~/src/coord-tui/src
  ~/src/vimcode/src` finds both building forms, so both repaint).

### Fixed
- GUI (GTK/macOS/Win) single-line inputs now match `TextInput`'s framed
  convention: `Palette`'s query row paints a thin bar caret (`theme.cursor`),
  gated on `Palette::has_focus` like `TextInput`'s own bar caret, instead of
  an unconditional full-glyph-width filled block, and `CommandLine` gains a
  1px `border_fg` frame around its bar. TUI is unchanged — `Palette`'s own
  rasteriser keeps its terminal-style inverted block caret, and
  `CommandLine`'s stays borderless.
- `compose::MenuSystem::set_menus` no longer leaves `open_item`/`submenu_path`
  pointing past the end of a shorter menu list it was just handed — it now
  closes the dropdown (or drops the dangling submenu level) itself. Fixes a
  panic reachable from `quadraui-py`: a Python app whose menu bar shrinks
  while a dropdown is open fed `set_menus` a list too short to host the
  previously-open index, and `MenuSystem::dropdown_layout`/`build_dropdown`
  indexed it directly.
- TUI: a shifted-symbol key (`:`, `!`, `%`, `?`, `|`, `~`, `@`, `#`, …) on a
  kitty-keyboard-capable terminal (iTerm2 with "Report modifiers using CSI u",
  kitty, WezTerm, foot, Alacritty) now reaches consumers as the glyph the user
  typed with no `shift` modifier, matching legacy-encoding terminals. A
  vim-style normal-mode router that treats "printable char + modifier" as a
  chord dropped such a keystroke entirely (`:` opening the ex command line
  stopped working). Two parts: the kitty progressive-enhancement push now also
  asks for `REPORT_ALTERNATE_KEYS`, so the terminal reports the CSI-u
  `alternate-key-codes` field and crossterm resolves the shifted glyph instead
  of delivering the unshifted base key; and `Key::Char` presses are brought to
  one `shift` shape whichever protocol is negotiated — an uppercase glyph
  always carries `shift`, so `Ctrl+Shift+T` stays distinct from `Ctrl+T` and
  `<C-S-z>` redo keeps matching.
- TUI: `Ctrl-C` with an active text selection no longer copies the focus
  ring's border glyphs instead of the selected text, when the focused
  widget's tab-stop rect coincides with the selection's region (true for any
  focused `TextDisplay`/`MessageList`, whose tab stop is their whole painted
  area). `tui::run::paint_frame` now caches the selected text via
  `TuiBackend::apply_selection_highlight` before `TuiBackend::draw_focus_ring`
  paints over those cells, instead of after — the on-screen result is
  unchanged (the ring still paints last), only `Ctrl-C`'s copied text is now
  correct.
- macOS: a region one frame stops painting no longer shows the previous
  frame's content. `macos::run::render_frame` — shared by the live
  `QuadraView::draw_rect` path and `macos::testing::MacDriver` — now fills
  the surface with the theme background at the start of every frame, not
  just the one `draw_rect` painted before delegating to it; GTK and Win
  already cleared every frame this way.
- macOS: toggling the OS Light/Dark appearance (or the accent color) while
  a quadraui window is open now reaches `AppLogic::handle` as
  `UiEvent::SystemThemeChanged`, matching the Win-GUI backend's
  `WM_SETTINGCHANGE` handling. `QuadraView` overrides `NSView`'s
  `viewDidChangeEffectiveAppearance` and re-reads
  `PlatformServices::system_theme` on the fly; previously only a one-shot
  `system_theme()` read was available, with no live notification.
- macOS: a tray icon or menu bar item activation now reliably reaches
  `AppLogic::handle` even while the app isn't frontmost. The action
  selectors (`menu_bar_install::quadra_menu_action`,
  `tray::quadra_tray_action`) used to force the drain of their queued
  `UiEvent` by calling `setNeedsDisplay` on `NSApplication.keyWindow()`'s
  content view — `None` whenever no quadraui window is key, the common
  case for a tray-icon click. They now call `MacBackend::redraw_kicker`,
  which schedules the repaint on the app's own view directly, the same
  path a background-thread wake already used.
- `Tooltip` with `TooltipChrome { border: TooltipBorder::Sides | TooltipBorder::None, .. }`
  now renders its text on GTK, macOS and Win32. `native_surface_paint::paint`'s
  content placement assumed a top border row on every border mode, so a
  tooltip sized to exactly one content row per the `TooltipMeasure`
  contract — what `Sides`/`None` have no border row to spare for — failed
  the "does this row fit" check and drew an empty box. Content now starts
  flush with the box's top edge for `Sides`/`None`, and 2 units below it
  (room for the border stroke) for `Full`, unchanged. TUI's own painter
  never had this bug.
- `List` row text, `Board` column headers/card titles, and `DataTable`
  header/body cells now ellipsis-truncate an overflowing label (`…`) on
  every backend instead of clipping it mid-glyph, via a new shared
  `text_util::truncate_with_ellipsis(text, max_width, measurer)` helper —
  the same algorithm `Tree` already used, generalized to a measurer
  closure so both the pixel backends (through
  `paint_surface::fit_text_prefix`) and TUI (cell-count measurer) share
  one implementation.
- `StatusBar::layout`/`layout_padded` now bound `left_segments` to the
  space the resolved right group leaves, instead of letting an
  overflowing left segment (e.g. a long dirty-mode indicator) paint at
  its full natural width over the right-side segments. `left_segments`
  keeps its documented most-important-first order: each segment gets its
  natural width in turn, the one that crosses the budget edge is clamped
  to the cells that remain (paint time ellipsis-truncates its text to
  that width), and only a segment left with no cells at all is dropped
  whole. Applies on both TUI and the shared GTK/macOS/Win paint path,
  which consume the same resolved `StatusBarLayout`.
- `StatusBar::layout`/`layout_padded` only reserve `min_gap` for the
  right group when `right_segments` is non-empty, so a left-only bar's
  segments now fill it right up to the edge inset instead of stopping
  `min_gap` short.
- A `StatusBar` segment that overflows its resolved width *only* by the
  trailing space a consumer padded it with (`format!(" {label} ")`, the
  conventional shape) is now clipped rather than ellipsis-truncated, so
  the invisible pad no longer costs the last character of `label`. New
  shared `text_util::truncate_padded_with_ellipsis(text, max_width,
  measurer)` carries that policy for both TUI and the GTK/macOS/Win
  paint path.

## [0.8.0] - 2026-10-31
### Changed
- **Breaking (pre-1.0 `MINOR`).** `A11yRole`'s discriminants are renumbered:
  the accessibility pass below groups the new roles (`Chart`, `Canvas`,
  `Heading`, `Link`) in with their peers rather than appending them, so the
  `as isize` value of every later variant shifts. Match on the named
  variants; do not depend on their numeric cast values.
- **Breaking (pre-1.0 `MINOR`).** `ShellConfig` gains a `sidebar_visible`
  field (see the `### Added` entry below), so exhaustive struct-literal
  construction of `ShellConfig` must name it or spread `..Default::default()`.
  It defaults to `true`, preserving the prior starting state.
### Fixed
- The shared GUI form painter (`macOS`, `Windows`, `GTK`) now honors
  `FormField`'s `label_position`, `label_align` and `label_width` instead of
  always drawing the label flush-left — `Hidden` suppresses the label and
  gives the field the full row, `Top` stacks the label above the field
  (falling back to `Left`'s side-by-side layout when the row isn't tall
  enough for both the label's own line and a usable field body), `Left`/
  `Inline` place it beside the field with `label_align` positioning it
  within a label column shared across every `Left`-resolved field in the
  form (sized to the widest explicit-or-natural label, mirroring the TUI
  renderer's `left_label_column_width`). The TUI renderer already honored
  these; forms that never set them keep painting their field bodies and
  values identically. `ToggleGroup` / `ButtonRow` / `SegmentedControl` /
  `Toolbar` fields don't yet see `label_position` — their item columns are
  sized in `layout_metrics.rs`, unchanged here.
### Added

- Accessibility role/state mapping for the control and application-chrome
  primitives — activity bar, tab bar, toolbar, menu bar, context menu,
  status bar, command center, command line, dialog, form, find/replace,
  toast overlay, tooltip, rich-text popup, progress, spinner, scrollbar,
  split, split tree, panel, sidebar panel and drop zone all describe
  themselves to the `A11yTree` instead of falling back to an unlabelled
  group. Toast overlays and their toasts are polite live regions; purely
  visual parts (scrollbar thumb, split divider, progress track, spinner
  animation) are exposed as `A11yRole::Presentation` children rather than
  dropped silently. Additive: the mapping is a sidecar `A11yPrimitive` impl
  per descriptor, so no primitive struct changes shape.
- Accessibility role/label/value mapping for the content primitives — editor,
  text input, text display, terminal, diff view, chart, image, minimap and
  canvas all describe themselves to the `A11yTree`. Editor exposes its visible
  viewport as a value (full cursor/selection semantics are a later issue),
  joining `EditorLine::raw_text` line-by-line with the trailing `\n` each line
  may or may not already carry stripped first, so lines read as separate lines
  either way, and treating the two *visual* row kinds as such: a soft-wrap
  continuation row rejoins the row it wraps from, and a ghost-completion
  continuation row is dropped rather than read as a blank line. Text input
  exposes its current text as a value, falling back to its placeholder only
  while empty (never as a label), matching the convention the form-field text
  entries already use. Text display exposes its title as the label and each
  line as a child carrying its `one of N` position, timestamp-prefixed when
  the line has one; terminal exposes its visible grid as a value, with each
  row's vt100 trailing blank padding trimmed and wide-glyph spacer columns
  dropped so a fullwidth glyph does not read with a space after it (scrollback
  is out of scope); diff view exposes a single always-read-only document pane
  in `Unified` mode (the hunk's `@@ … @@` header and `+`/`-`/` ` prefixed
  rows, matching what every backend paints — the interleaved column is not the
  right pane `DiffEditability::RightEditable` makes editable) and its existing
  two labelled, independently read-only/editable panes in `SideBySide` mode.
  Chart, image and canvas have
  no textual equivalent for their visual content, so they rely on an
  app-supplied label — a chart additionally falls back to `Chart::y_label`,
  then `Chart::x_label`, then (only when `Chart::show_legend` is set) its
  series labels joined with `", "`; an unlabelled one is announced as
  unlabelled, and image additionally falls back to `Image::fallback_text`.
  Minimap is hidden from assistive technology as a `Presentation` duplicate of
  the editor's own buffer. Adds two new `A11yRole` variants, `Chart` and
  `Canvas`. Additive: the mapping is a sidecar `A11yPrimitive` impl per
  primitive, so no primitive struct changes shape; none of these impls fall
  back to the generic kind-name label an unmapped primitive gets, so any of
  these nine primitives with no app-supplied label announces with just its
  role (plus minimap's fixed `"Minimap"`, and the label each of chart, image,
  text display and the side-by-side diff panes derives from its own data),
  not a synthesized kind name — a behavior change for any consumer that
  relied on the earlier generic fallback.
- `A11yTree::to_snapshot` escapes a literal `"` in both a node's label and its
  `value=` token (alongside the newline and backslash escapes), so text
  containing a quote cannot be read as the end of the quoted string.
- `quadraui::frame_to_tree_with_modal` and `A11yTreeBuilder::with_modal_top`
  / `set_modal_top` — build an accessibility tree against the backend's
  modal stack, so the surface a modal dialog lives on is marked `modal` and
  every other top-level surface is marked `hidden` from assistive
  technology while it is open.
- `A11yScenario::with_modal` / `set_modal` on the headless accessibility
  test seam, for snapshotting the modal/hidden split without a backend.
- Form fields with a `Required` validation rule now render a `*` marker
  next to their label, in `theme.error_fg`, on both the shared GUI painter
  and the TUI renderer. Non-required fields render unchanged. Additive:
  the marker is injected by `FormController` into the `Form` it already
  builds, so no primitive struct gains a new field.
- `ShellConfig::sidebar_visible` + `with_sidebar_visible` — seed the
  sidebar's visibility before the first render, independent of a
  dispatched event, mirroring the existing `has_title_bar` seam.
  `build_shell_adapter` applies it via `AppShell::hide_sidebar` before the
  first frame. Defaults to `true`, preserving `AppShell::new`'s existing
  starting state.
- Accessibility role/state mapping for the collection primitives —
  `DataTable`, `TreeView`, `MultiSectionView`, `MessageList`, `Completions`,
  `Palette`, `BoardModel` and `PipelineView` all describe themselves to the
  `A11yTree` as a container (`table`, `tree`, `list` or `group`) with an
  accessible name where the primitive carries one (a title, a section
  header, a column's data) and `position_in_set`/`set_size`-stamped
  children, carrying `selected`, `expanded`/`collapsed` and `level` state
  where the primitive has it. `TreeView` rows stay flat children of the
  `Tree` node — nesting is encoded only by the `level=N` token — grouped
  into siblings by shared parent path for position/size, and the `Tree`
  node's own `set_size` counts root-level siblings, not every flattened
  row. `DataTable` exposes its column headers as a `row` of header cells
  ahead of the body, and its optional footer row is appended after the
  body rows; neither carries a `position_in_set`/`set_size` of its own,
  since neither is a member of the data row set. `MultiSectionView`
  delegates each section's body to that body's own `A11yPrimitive` impl —
  a `Tree`/`List`/`Form`/`MessageList` body keeps its own container role,
  label and children nested one level under the section; a `Terminal`/
  `Chart` body (with no children of its own) carries just its `a11y_info`.
  `BoardModel`'s focus key resolves to the card's owning column, the only
  level `build_tree` can actually look up, rather than a column/card pair
  the tree never resolves. Virtualised windowing (`DataTable`, any
  primitive whose rows exceed the 200-row a11y window) anchors the window
  at the first visible row (`scroll_offset`) and always reports position
  and set size against the true row count, never the materialised window,
  so a scrolled 100,000-row table still reads as e.g. "row 50,000 of
  100,000". Additive: the mapping is a sidecar `A11yPrimitive` impl per
  primitive, so no primitive struct changes shape.
- Two new `A11yRole` variants, `Heading` (carrying its level in
  `A11yInfo::level`) and `Link` (carrying its target in `A11yInfo::value`),
  plus `markdown_a11y_children`, a standalone function that builds the
  `A11yChild` tree for a `compose::markdown::RenderedMarkdown` — one node per
  line, exposing `Heading` for a heading line (level from `line_scales`) and
  nesting a `Link` child per entry in the `links` side-channel. `TextDisplay`
  itself has no slot for this, since it renders plain styled lines rather
  than `RenderedMarkdown`; an app rendering markdown through
  `render_markdown_to_styled` calls this directly on the `RenderedMarkdown`
  it already has to expose the heading/link structure to assistive tech.
  Additive: both variants are new on an already-`#[non_exhaustive]` enum.
- Two new `A11yRole` variants, `Heading` (level in `A11yInfo::level`) and
  `Link` (target in `A11yInfo::value`), plus `markdown_a11y_children`,
  mapping a `compose::markdown::RenderedMarkdown` to an `A11yChild` tree of
  them. `TextDisplay` has no slot for this itself, so an app wires it in via
  the new `A11yTreeBuilder::with_children` override seam (also exposed on
  the headless test harness as `A11yScenario::with_children`); nothing
  attaches it automatically. Additive throughout.
- `A11yAction` + `route_action` — map an incoming assistive-technology action
  (press/click, focus, expand, collapse, scroll into view, scroll up/down,
  set value, increment, decrement) onto the same `UiEvent`s a mouse or
  keyboard user would produce for the `A11yTree` node it targets, so the app
  sees one dispatch path regardless of input modality. Routing uses the
  owner side-table `build_tree` already populates per node (list item, tree
  row or form field) to resolve the target `WidgetId`; a node with no
  routable owner, or an action a node's `A11yTreeNode::supported_actions()`
  doesn't declare, is logged and dropped rather than panicking. `From<A11yAction>
  for accesskit::Action` (behind the existing `a11y` feature) is the only
  piece gated on accesskit — the action model and routing are always
  compiled, matching every other a11y seam. `A11ySnapshot` gains
  `dispatch_action`, the headless black-box seam for injecting an action
  against a scenario's snapshot and asserting the resulting `UiEvent`s.
  Additive: no new `UiEvent` variant, no primitive struct changes shape.

### Fixed

- `FormController::set_form`'s existing per-call validation (attached via
  `set_rules`) now has test coverage for the actual focus/blur path — tabbing
  away from a field with a failing rule populates its `ValidationState` the
  next time the host feeds the updated `focused_field` back through
  `set_form`, with no manual `validate()` call, and tabbing away from a
  now-passing field clears it. A form with no `FormRules` set is unaffected.

- Accessibility names no longer carry presentation-only characters: a menu-bar
  item labelled `"&File"` announces as `File` (and `"&&"` as a literal `&`),
  and tooltip and status-bar text is trimmed, so the padding spaces a bordered
  box needs are not spoken.

- `route_action`'s `ScrollUp`/`ScrollDown` now emit the delta sign the rest of
  the repo already uses for scrolling (positive `delta.y` moves content up),
  instead of the inverted pair an assistive-technology scroll request used to
  produce. `ScrollIntoView` no longer aliases `Focus` — it cannot yet be
  routed to a real scroll-to-descendant `UiEvent`, so it is a logged no-op and
  `A11yTreeNode::supported_actions()` no longer advertises it. `SetValue` is
  now gated on the target node's role instead of on `A11yInfo::value` being
  present, so read-only roles that merely display a value (links, list-item
  detail text, combo boxes) no longer advertise an action `route_action`
  cannot actually perform. `Increment`/`Decrement` are gated the same way, on
  `A11yRole::Slider`, so a determinate progress bar, a scrollbar and a
  splitter's ratio — all of which carry a readable `A11yInfo::value_range`
  with nothing to step — no longer offer assistive technology a stepper that
  does not exist.

- `A11yTree::to_snapshot()` escapes backslashes and embedded newlines in a
  node's `value=` state token (`\` to `\\`, a real newline to the two-character
  `\n`) instead of emitting the raw character, so a multi-line value (an
  editor buffer, a terminal grid, a diff pane) can no longer break the
  snapshot format's one-line-per-node invariant. Any test asserting on a
  `value=` string containing a literal newline needs updating to the escaped
  form.

## [0.7.0] - 2026-10-30
### Added

This tranche adds a wide Electron-parity API surface. Most of it is real,
backend-implemented behaviour; a meaningful slice is contract-only — the
seam, types and backend-neutral bookkeeping land now, but every method
still answers `BackendError::Unsupported` on every GUI backend (TUI
included, except where a backend installs an honest no-op) until a later
PR wires up the per-platform implementation. The two groups below separate
"this works today" from "this compiles and type-checks against a future
backend, but calling it on 0.7.0 does nothing."

#### New platform capabilities (implemented on at least one real backend)

- `SystemTheme::reduce_motion` — the reduced-motion accessibility-preference
  query (macOS `accessibilityDisplayShouldReduceMotion`, Windows
  `SPI_GETCLIENTAREAANIMATION` inverted, GTK's `gtk-enable-animations`
  inverted). Defaults to `false`; always `false` on TUI, which has no
  animation concept to reduce. Additive field — existing `SystemTheme`
  construction sites across all backends are updated in the same PR, and
  `Default`/serde-based consumers see no change. A consumer that builds
  `SystemTheme` from a struct literal without `..Default::default()` does
  break; see the breaking-changes list under `### Changed` below.
- `PlatformServices::app_path` resolves standard, per-app filesystem
  locations — Electron's `app.getPath` parity target (`AppPathKind::
  UserData`/`AppConfig`/`AppCache`/`Logs`/`Temp`/`Downloads`/`Documents`/
  `Home`), backed by the `directories` crate and new `quadraui::paths`
  module. `UserData`/`AppConfig`/`AppCache`/`Logs` are scoped by an app
  identifier (`paths::set_app_identifier`/`clear_app_identifier`, defaulting
  to the running binary's file stem). `Documents`/`Downloads` fall back to
  `<home>/Documents`/`<home>/Downloads` on a headless Linux host with no
  XDG `user-dirs.dirs` file. One cross-platform implementation serves
  every backend, including TUI, with no degrade. Exposed over the FFI
  surface as `qui_app_path`/`qui_set_app_identifier` plus the `QUI_PATH_*`
  constants and a new `QUI_ERR_UNSUPPORTED` error code
  (`quadraui-ffi/src/lib.rs`).
- `crash::install_crash_handler` — the crash-reporter seam (Electron's
  `crashReporter` parity target). A standalone free function (panic-hook
  logic is identical on every backend, so there is no per-backend override
  to make), with a new `CrashReporterConfig` (`app_version`,
  `upload_endpoint`, `metadata`, `log_dir`) and `CrashRecord` type in
  `quadraui::crash`. Chains onto the previously installed panic hook and
  writes a structured JSON record (message, thread, location, backtrace,
  app version, metadata) to the configured `log_dir`, falling back to
  `paths::resolve(AppPathKind::Logs)` when unset. Compiled unconditionally
  on every backend, including TUI. Native minidump capture and crash
  upload are out of scope — deferred to per-platform follow-ons.
- Windows `PlatformServices::send_notification` (`win::services`) now raises a
  WinRT `ToastNotificationManager`/`ToastNotification` toast instead of a
  transient `Shell_NotifyIconW` balloon. The toast XML carries the
  `Notification`'s title, body, `actions` and `is_silent` (as `<audio
  silent="true"/>`; icon is intentionally dropped, matching the macOS
  `osascript` fallback); a repeated `tag` replaces the prior toast via
  `CreateToastNotifierWithId` rather than stacking a new one. `win::run`
  registers a per-title AppUserModelID
  (`SetCurrentProcessExplicitAppUserModelID`) before the app's `setup` runs,
  so the toast is attributed to the app in Action Center instead of showing
  as a generic process name. The call initializes COM
  (`ensure_com_initialized`) before activating the WinRT toast types, and
  retains the live `ToastNotifier`/`ToastNotification` pair in
  `WinPlatformServices` for as long as the toast can still be activated —
  including the ordinary popup timeout, which only moves it into Action
  Center rather than ending it — pruning the entry once the user acts on
  it, dismisses it outright, `Failed` fires, a same-`tag` toast replaces
  it, or `Show` itself errors. Clicking the toast body or an action button
  now fires `UiEvent::NotificationActivated` through the existing event loop
  (`ToastNotification::Activated` posts `WM_QUADRAUI_USER_EVENT` to the
  window, which drains `drain_notification_events()`), matching the GTK
  backend's existing click-through behavior. When WinRT/AUMID registration
  is unavailable, `send_notification` still falls back to the legacy
  `Shell_NotifyIconW` balloon, which (like the macOS fallback) has no
  click-through channel and does not emit `NotificationActivated`.
- Windows `Clipboard` implements `read_image`/`write_image`/`write_html`
  (`win::services`), matching the macOS/GTK backends instead of returning
  `Unsupported`. Images round-trip through `CF_DIBV5` (classic `CF_DIB` as a
  read fallback for non-alpha producers) and decode/encode to the same
  `RgbaImage` shape the other backends use; `write_html` publishes the
  `CF_HTML` ("HTML Format") clipboard format with the required
  `StartHTML`/`EndHTML`/`StartFragment`/`EndFragment` byte offsets and a
  trailing NUL, plus a plain-text `CF_UNICODETEXT` fallback for HTML-unaware
  paste targets. Reads accept both `BI_BITFIELDS` mask layouts — the four
  in-header masks of a `BITMAPV4HEADER`/`BITMAPV5HEADER` and the three
  colour-table masks of a 40-byte `BITMAPINFOHEADER`.
- macOS `PlatformServices` sends real system notifications through
  `UNUserNotificationCenter` instead of the earlier delegate-only stub.
  Action buttons and "silent" (no system sound) forward to the framework,
  and `Notification::with_icon` becomes a `UNNotificationAttachment`: the
  image is copied to a temp file whose extension matches the detected
  encoding, because the framework attaches *files* and takes ownership of
  the one it is handed. `UNNotificationAttachment` itself accepts only
  PNG, JPEG and GIF, so an icon in any other encoding is reported through
  `quadraui::diagnostics` and the notification is shown without it. A
  notification carrying a `tag` is delivered under that tag as its
  `UNNotificationRequest` identifier, so a second send with the same tag
  replaces the first instead of stacking a duplicate banner, while an
  untagged notification gets a synthetic per-call identifier. Clicking
  the body or an action button surfaces as the existing
  `UiEvent::NotificationActivated { tag, action }`, with `action` set to
  the clicked button's `WidgetId` (`None` for the default
  click-to-open); merely dismissing a banner fires nothing, matching GTK.
  A notification delivered while its own app is frontmost is still shown
  as a banner (and listed in Notification Center): the delegate
  implements `userNotificationCenter:willPresentNotification:`, which
  macOS requires for a foreground delivery to be visible at all, and adds
  the sound only when the notification is not silent. Every send is
  re-dispatched from `requestAuthorizationWithOptions:completionHandler:`
  rather than only the first, so neither the very first notification of a
  fresh install nor a second one issued while the prompt is still up gets
  dropped; a denial is reported through `quadraui::diagnostics`.
  The delegate is installed when the backend's notification sink is set
  (not lazily on first send, so a cold-launch activation is not missed)
  and its callback is bounced back onto the main thread through the same
  GCD `DispatchQueue::main().exec_async` pattern `MacBackend::waker`
  already uses, since AppKit can invoke the delegate on an arbitrary
  thread. `Notification::urgent` has no macOS mapping: the AppKit
  analogue (`setInterruptionLevel`) is macOS 12+ and objc2 performs no
  runtime availability check.
- GTK backend implements `TrayService` (`Backend::tray`, `backend_caps().tray`
  now `true`) via the `org.kde.StatusNotifierItem` / `com.canonical.dbusmenu`
  D-Bus protocol (`gtk::tray`, behind the existing `gtk` feature's new
  Linux-only `zbus` dependency). `tray()` attempts to register with a running
  `org.kde.StatusNotifierWatcher` on each call and honestly returns `None`
  when no watcher is reachable (e.g. stock GNOME without a tray extension),
  rather than caching that failure or fabricating success. Icon, tooltip and
  `ContextMenu` set on the tray forward to the SNI/dbusmenu properties; clicks
  and menu activations surface as the usual `UiEvent::TrayClicked` /
  `UiEvent::ContextMenuItemActivated` events, matching the macOS and Windows
  tray backends.
- `PointerShape` (`backend::PointerShape`, itself `#[non_exhaustive]`) gains
  nine new variants — `Text`, `Pointer`, `Grab`, `Grabbing`, `Crosshair`,
  `Wait`, `NotAllowed`, `ColResize`, `RowResize` — alongside the existing
  `Default`/`Resize`. `TextInputLayout::pointer_shape` and
  `ButtonLayout::pointer_shape` request `Text`/`Pointer` from hit-test
  results; each backend's `PointerShape` → native-cursor mapping falls back
  to its plain arrow/`"default"` for every new variant until that backend
  wires up a native glyph for it. `desktop::all_pointer_shapes()`, the
  enum-walk scaffold every backend's exhaustive mapping test is built on,
  now lists all 18 shapes, so each backend's test asserts the fallback for
  every new variant rather than only the original 9.
- `ButtonLayout::pointer_shape_for` — like `pointer_shape`, but also takes
  the `Button` so a disabled button's body reports `Default` instead of a
  hand cursor.
- `TextInputLayout::pointer_shape` now reports `Text` (not `Default`) over
  the blank band inside `content_bounds` below the last visible line,
  matching how native multi-line editors still show an I-beam there.
- `WindowControl::is_fullscreen` — queries the window's current fullscreen
  state, alongside the existing `is_maximized`, so a backend-neutral caller
  can read both chrome flags without tracking its own shadow state.
- Windows event producers for `UiEvent::WindowStateChanged`,
  `UiEvent::SystemThemeChanged` and `UiEvent::DisplaysChanged` — previously
  declared variants with zero producers on any backend. `win::run`'s
  `wndproc` now dispatches `WindowStateChanged` off `WM_SIZE`'s live
  `IsZoomed`/`IsIconic` state (deduplicated against the window's previous
  tri-state so an ordinary resize drag doesn't re-fire it), `SystemThemeChanged`
  off `WM_SETTINGCHANGE` filtered to the `ImmersiveColorSet` setting name or
  the `SPI_SETHIGHCONTRAST` action code, and `DisplaysChanged` off
  `WM_DISPLAYCHANGE`. `WindowStateChanged` is documented as an idempotent
  state snapshot rather than a delta, including the Win32 detail that
  minimizing a maximized window reports `maximized` and `minimized` together.
  GTK and macOS producers are tracked separately.
- `FieldKind::Dropdown` TUI popup: the TUI backend now paints an in-canvas
  option list under a focused `Dropdown` field, instead of leaving the
  selected value and the rest of the options invisible between Enter
  presses. No new fields on `FieldKind::Dropdown` — `focused` (derived from
  the existing `Form::focused_field`/`Form::has_focus`) is the sole
  visibility signal, matching the GUI backends' existing popup. `Up`/`Down`
  live-commit `selected_idx` on every keystroke via `FormEvent::DropdownChanged`,
  with no separate open/close step; `FormController::handle_dropdown_key`
  routes them, falling back to the generic Tab/BackTab handling other fields
  share once the first/last option is reached. Covered by `tui::form`'s
  paint tests, `compose::form_controller`'s routing tests, and a dedicated
  `examples/tui_form_dropdown.rs` demo (`examples/common/form_dropdown.rs`)
  with `TuiDriver` end-to-end tests.
- `FieldKind::ComboBox`: a searchable / type-to-filter combobox form field,
  wrapping the existing `ComboBox` primitive. `FormEvent::ComboBoxTextChanged`
  / `ComboBoxHighlightChanged` / `ComboBoxCommitted` / `ComboBoxCancelled`
  surface its edits through the same `FormController`/`FormEvent` dispatch
  every other field kind uses; `FormController::handle_combo_box_key` routes
  typed characters, arrow-key highlight movement, and commit/cancel to the
  focused field's embedded `ComboBox::handle_key`, falling back to the
  generic Tab/BackTab/Escape handling other fields already share. TUI paints
  the compact field row (live filter text + chevron) via a new
  `src/tui/form.rs` arm; GTK renders it through the existing
  backend-generic `primitives::form::paint` path with no GTK-specific code
  needed. Both backends are covered by `examples/common/form_all_fields.rs`
  and its cross-backend parity/driver tests. A dedicated
  `examples/tui_form_combo_box.rs` demo (`examples/common/form_combo_box.rs`)
  shows the full apply contract end to end — the field row paints only the
  compact filter text, the app itself paints the open dropdown overlay via
  `Backend::draw_combo_box`, mirroring `FieldKind::ColorPicker`'s popup
  contract — covered by `TuiDriver` tests exercising type-to-filter,
  highlight navigation, commit, cancel, and quit routing.
- `Form`/`FormField` label placement and explicit tab order: a new
  `LabelPosition` (`Left`/`Top`/`Inline`/`Hidden`) and `LabelAlign`
  (`Start`/`Center`/`End`) enum, settable per-form (`Form::label_position`,
  `Form::label_align`, `Form::label_width`) and overridden per-field
  (`FormField::label_position`, `FormField::label_align`,
  `FormField::label_width`), resolved via `Form::resolved_label_position` /
  `resolved_label_align` / `resolved_label_width`. `FormField::tab_index`
  lets a form declare a custom tab order, consulted by
  `FormController::move_focus`; fields that leave it unset keep their
  declaration order. The TUI backend renders all four label positions:
  `Left` aligns every such field's label into one shared column sized to
  the widest label (or an explicit `label_width` override), `Top` paints
  the label on its own row above the input, `Hidden` suppresses the label
  entirely, and `Inline` keeps each row's own per-label width unshared.
  All fields are additive with `serde` defaults, so a form that never sets
  them deserializes and reads exactly as before. The TUI paint path does
  shift: every field that resolves to the default `Left` position now
  shares one label column sized to the widest such label, so an existing
  multi-field form's inputs (including `ToggleGroup`/`ButtonRow`/
  `Toolbar`/`SegmentedControl` item columns) can move right to line up
  with that shared column. `GTK`/`macOS`/`Win` compile against the new
  fields but don't yet have their own rasteriser support for them.
- `quadraui::expr`: a serializable, binding-neutral expression AST (`Expr`,
  `Value`, `Context`) for form rules (conditional visibility, validation).
  Field references, string/number/bool/null literals, comparisons
  (`==`/`!=`/`<`/`<=`/`>`/`>=`), membership (`in`), `present`/`empty`,
  boolean combinators (`and`/`or`/`not`), and a regex `matches` test — no
  function calls, loops, or side effects. `Expr::eval`/`eval_bool` are
  total (never panic or error); a dangling field reference or malformed
  regex degrades to a safe default instead of failing. The `Expr`/`Value`
  enums serialize with serde's default representation unmodified, so that
  *is* the wire shape every language binding (Lua, Python, a future
  C-ABI) emits.
- `quadraui::validation`: declarative field/form validation rules —
  `Validator` built-ins (`Required`, `Pattern`, `Min`/`Max`,
  `MinLength`/`MaxLength`, `OneOf`) plus cross-field rules via
  `Validator::Expr(quadraui::expr::Expr)`, grouped per field into a
  serializable `FormRules` (`BTreeMap<String, Vec<Rule>>` keyed by
  `WidgetId::as_str()`) and applied with `validate(&mut Form, &FormRules)`.
  Same binding-neutral rationale as `quadraui::expr`: rules are data, so
  every language binding gets identical `Error`/`Warning`
  `FormField::validation` state with no host-side validation logic.
  `FormController::set_rules` attaches a `FormRules` that
  `FormController::set_form` evaluates automatically on every pushed
  `Form`; fields with no declared rules are left untouched, so the
  existing imperative `ValidationState` escape hatch still works unchanged.
- `quadraui::visibility`: declarative `visible_when`/`enabled_when`
  conditions per field, evaluated with `quadraui::expr` against the same
  `Context` `quadraui::validation` builds. `FieldVisibility` holds each
  field's optional `visible_when` (removes the field from the rendered
  `Form` when false) and `enabled_when` (drives `FormField::disabled`),
  grouped per field into a serializable `FormVisibility`
  (`BTreeMap<String, FieldVisibility>` keyed by `WidgetId::as_str()`) and
  applied with `apply_visibility(&mut Form, &FormVisibility)`. Binding-
  neutral for the same reason as `quadraui::expr`/`quadraui::validation`:
  conditions are plain serializable data, not a host callback.
  `FormController::set_visibility` attaches a `FormVisibility` that
  `FormController::set_form` evaluates automatically on every pushed
  `Form`, after validation and before the field list is rendered, so a
  field hides/shows or enables/disables declaratively with no per-keystroke
  host round-trip; fields with no declared rule are left untouched.
- `WindowControl::set_document_edited`/`set_represented_filename` — the
  dirty-document / represented-file seam
  (`BrowserWindow.setDocumentEdited`/`setRepresentedFilename` parity
  target). Both default to `BackendError::Unsupported`; macOS implements
  them for real with `NSWindow::setDocumentEdited:`/
  `setRepresentedFilename:` (the modified dot in the close button and the
  titlebar proxy icon). No other in-tree backend has equivalent chrome.

#### New capability contracts (Electron-parity API surface, not yet implemented)

No in-tree backend implements the methods below yet; each one defaults to
`BackendError::Unsupported` on every GUI backend, TUI included except
where a bullet notes an honest no-op override.

- `PlatformServices::set_as_default_protocol_client`/
  `is_default_protocol_client`/`remove_as_default_protocol_client` — the
  protocol/file-association registration seam (`app.setAsDefaultProtocolClient`/
  `isDefaultProtocolClient`/`removeAsDefaultProtocolClient` parity target).
  All three take a bare URL scheme (e.g. `"myapp"`) and default to
  `BackendError::Unsupported` on every in-tree backend, including TUI — no
  backend has a safe default answer for OS-level registration state it
  doesn't read. Per-backend registration (`LSSetDefaultHandlerForURLScheme`/
  `HKCR` writes/`xdg-mime default`) is a separate, backend-specific
  follow-on.
- `PlatformServices::set_login_item`/`login_item_enabled` — the
  launch-at-login seam (`app.setLoginItemSettings`/`getLoginItemSettings`
  parity target), with a new `LoginItemOptions` type (`open_hidden`,
  `args`) in `quadraui::login_item`. Both default to
  `BackendError::Unsupported`; TUI overrides `login_item_enabled` with an
  honest no-op that always reports `false`. Per-backend registration
  (`SMAppService`/registry/XDG autostart) is a separate follow-on.
- `PlatformServices::begin_drag_out` and `DragOutPayload` (`drag::DragOutPayload`,
  also re-exported at the crate root) — the seam for dragging an item *out* of
  a quadraui window to the OS (Finder / Explorer / another app), Electron's
  `webContents.startDrag` parity and the counterpart to the existing drag-*in*
  `UiEvent::FilesDropped`. `DragOutPayload` carries file paths, free-text (a
  `text/uri-list` fallback, renderable via `DragOutPayload::to_uri_list`), or
  both. `begin_drag_out` defaults to `BackendError::Unsupported` with no
  in-tree backend overriding it yet — the per-backend OS drag session
  (`NSView::beginDraggingSession` on macOS, `IDropSource`/`DoDragDrop` on
  Win-GUI, `gtk4::DragSource` on GTK) is a separate follow-on.
  `DragOutPayload::to_uri_list` renders each path through the shared,
  now-uncfg'd `desktop::path_to_file_uri` — percent-encoded per RFC 3986,
  correct for Windows drive-letter, UNC and verbatim (`\\?\`) paths (not
  just POSIX ones), lossless for non-UTF-8 Unix paths, and CRLF-terminated
  on every line including the last per RFC 2483. A relative path, the one
  shape with no well-defined `file://` URI, is skipped.
- `PlatformServices::register_global_shortcut`/`unregister_global_shortcut`/
  `unregister_all_global_shortcuts`, `GlobalShortcutId`,
  `GlobalShortcutRegistry` and `UiEvent::GlobalShortcut` — the seam for an
  OS-wide hotkey that fires even when the app isn't focused, distinct from
  the in-window-only `Accelerator`/`register_accelerator`. Backend-neutral
  bookkeeping (id lifecycle, double-registration rejection) only; the three
  `PlatformServices` methods default to `BackendError::Unsupported` with no
  in-tree backend overriding them yet — per-backend OS hotkey registration
  (Win32 `RegisterHotKey`, Carbon/Cocoa `RegisterEventHotKey`, the
  `org.freedesktop.portal.GlobalShortcuts` XDG portal) is a separate
  follow-on.
- `PlatformServices::update_service` — an auto-update seam. The new
  `UpdateService` trait (`check_for_update`, `download_and_stage`,
  `apply_on_quit`) plus its `UpdateFeed`/`UpdateInfo`/`StagedUpdate` types
  give every backend a contract to implement an updater against, without
  requiring one yet: the default `UpdateService` returns
  `BackendError::Unsupported` from every method. The TUI backend overrides
  `download_and_stage` to emit an `"update available: <version>"`
  diagnostic through `quadraui::diagnostics` before degrading to the same
  `Unsupported`, since a terminal app has no package format of its own to
  stage. `UpdateInfo::builder` offers a named-field alternative to `new`'s
  four same-typed positional arguments. Sparkle/WinSparkle/AppImage
  implementations are separate follow-ons.
- `PlatformServices::on_battery`/`thermal_state` and
  `begin_power_save_block`/`end_power_save_block` — a power-monitor and
  sleep-blocker seam, plus the new `UiEvent::PowerStateChanged` event (not
  yet emitted by any backend) and the `power` module's `PowerSaveKind`/
  `ThermalState`/`BlockerId`/`PowerEventKind` types. All four methods
  default to `BackendError::Unsupported`. The TUI backend overrides the
  blocker pair with an honest no-op implementation — it mints and tracks a
  real `BlockerId` so a begin/end lifecycle behaves consistently, it just
  never asks the OS to stay awake — while leaving `on_battery`/
  `thermal_state` at the default, since a terminal has no battery/thermal
  signal of its own. IOKit/Win32/`org.freedesktop.login1` implementations
  are separate, backend-specific follow-ons.
- `PlatformServices::add_recent_document`/`clear_recent_documents`/
  `set_dock_menu`/`set_jump_list` — the recent-documents/jump-list/Dock-menu
  seam (`app.addRecentDocument`/`app.setJumpList`/`app.dock.setMenu` parity
  target). `set_dock_menu` reuses the existing menu model
  (`&quadraui::primitives::context_menu::ContextMenu`), mirroring
  `TrayService::set_menu`'s signature and "empty items = detach" semantics.
  `set_jump_list` takes a new `JumpListItem` type (`title`, `program`,
  `args`, `description`) in `quadraui::backend`. All four default to
  `BackendError::Unsupported`; TUI overrides `add_recent_document`/
  `clear_recent_documents`/`set_dock_menu` with an honest no-op that always
  reports success (no stale-state risk from discarding them), while
  `set_jump_list` keeps the `Unsupported` default even on TUI since a jump
  list has no equivalent "discard it silently" story. Per-backend
  implementation (macOS `NSDocumentController`/Dock menu,
  Windows `SHAddToRecentDocs`/`ICustomDestinationList`) is a separate,
  backend-specific follow-on.

### Changed

**Breaking** (see "Downstream impact" below). The entries in this tranche
that are not safe for an existing downstream to pick up on a `0.6.x` ->
`0.7.0` bump without source changes:

- `Form`/`FormField` gained new, non-optional-by-shim fields — three on
  `Form` (`label_position`, `label_align`, `label_width`) and four on
  `FormField` (`label_position`, `label_align`, `label_width`,
  `tab_index`) — and neither struct is `#[non_exhaustive]`
  (`quadraui/src/primitives/form.rs`). `#[serde(default)]` makes this
  non-breaking for deserialization and for any construction that already
  uses `..Default::default()`, but any downstream building `Form { .. }`/
  `FormField { .. }` as an exhaustive struct literal fails to compile.
  coord-tui does this at roughly 10 sites; vimcode at roughly 7, and
  vimcode pins `quadraui = "0.6"` from crates.io, so this would otherwise
  break on its next `cargo update`.
- `PointerShape` (`quadraui::backend::PointerShape`) is now
  `#[non_exhaustive]`, on top of gaining nine new variants — breaking for
  any downstream `match`ing it exhaustively (without a wildcard arm),
  independent of the new variants themselves.
- `SystemTheme::reduce_motion` — the new field is `#[serde(default)]` and
  every in-tree construction site is updated, so `Default`/serde-based
  consumers see no change, but a downstream building `SystemTheme` from a
  struct literal without `..Default::default()` fails to compile. This is
  the accurate, qualified claim; unqualified "non-breaking" wording for
  this field is wrong and does not appear above.
- The TUI `Form`/`FormField` label-placement paint path (see the
  `### Added` entry above): every field that resolves to the default
  `Left` label position now shares one label column sized to the widest
  such label, so an existing multi-field form's inputs — including
  `ToggleGroup`/`ButtonRow`/`Toolbar`/`SegmentedControl` item columns —
  can move right to line up with that shared column. No API changed, but
  the rendered layout of an unmodified form does.

**Downstream impact.** coord-tui
(TODO(link): coord-tui consumer-migration issue) and vimcode
(TODO(link): vimcode consumer-migration issue) both construct `Form`/
`FormField` via struct literals and need to switch to
`..Default::default()` (or a builder, once one exists) before adopting
`0.7.0`; vimcode additionally needs to widen its `quadraui = "0.6"`
crates.io dependency to `"0.7"` deliberately rather than picking it up on
an unattended `cargo update`.

### Fixed

- `PlatformServices::reveal_in_file_manager` on Linux/BSD no longer reports a
  false success for a path with no `file://` URI. A relative path (the method
  is public and forwards the consumer's `&Path` verbatim) used to be sent to
  `org.freedesktop.FileManager1.ShowItems` as a one-element array holding the
  empty string, which a session with a real `FileManager1` listener answers
  with a success exit. The D-Bus leg now declines such a path outright so the
  `xdg-open`-the-parent fallback still gets its shot.
- Windows `WindowStateChanged` now also fires from the deferred resize-replay
  path (`resync_pending_resize`), not only from a live `WM_SIZE`. A reentrant
  `WM_SIZE` ceded to `DefWindowProcW` while a `guarded_call` was on the stack
  (a `toggle_window_maximize` triggered from inside `AppLogic::handle`, or a
  user maximizing the window while a modal pump runs) was dropped outright,
  and left the dedup cache (`WindowState::window_tristate`) stale so that the
  *next* live `WM_SIZE` compared against the pre-transition state and was
  swallowed too. The classification itself also moved off `WM_SIZE`'s `wParam`
  (which conflates this window's own `SIZE_MAXIMIZED`/`SIZE_MINIMIZED` with
  another window's `SIZE_MAXSHOW`/`SIZE_MAXHIDE`) to live
  `IsZoomed`/`IsIconic` queries.
- Windows `WM_SETTINGCHANGE` messages that are not a theme flip are forwarded
  to `DefWindowProcW` instead of being answered `LRESULT(0)`, so the default
  handling of the other setting areas (`"Policy"`, `"Environment"`, system
  metrics, ...) is no longer suppressed by the theme producer.
- `WinBackend::is_fullscreen` now guards on an attached `self.hwnd`, the same
  way `is_maximized` already does, instead of answering `Ok(false)` for a
  backend with no window at all.
- `FormController::handle_cached`'s backend-free fallback layout (used when
  no live `Backend` is attached) now gives `FieldKind::Toolbar` fields the
  same per-button hit regions the pixel backends and TUI already compute: it
  was missing a `Toolbar` arm entirely, so every click anywhere in a toolbar
  row resolved to the field's own id (`FormEvent::FocusChanged`) instead of
  the specific button clicked (`FormEvent::ToolbarButtonClicked`).
- A Cmd-modified letter key (`Key::Char` with `Modifiers::cmd` set — the shape
  every backend, including macOS, delivers an accelerator in, rather than a
  dedicated key variant) is no longer typed as a literal character or
  interpreted as a vim-style shortcut by `compose::ChatController`,
  `compose::HelpOverlayController`, `compose::FilePickerController`,
  `compose::FolderPickerController`, or `compose::DualModePaletteController`.
  Each now excludes `cmd` alongside `ctrl` the same way `FormController`
  already did, so the event falls through (`Ignored`/`KeyPressed`) for the
  app's own Cmd-shortcut dispatch instead of being consumed as input.
- `PlatformServices::show_folder_open_dialog` on TUI drives a real
  `compose::FolderPickerController` through the same nested draw-and-read
  loop as `show_file_open_dialog`/`show_file_save_dialog`, instead of
  unconditionally returning `None`. `BackendCaps::folder_dialogs` stays
  `false` on `TuiBackend` — that flag means a real *native* OS directory
  chooser, which a terminal cannot show regardless of how faithful the
  in-canvas replacement is; callers after a real path rather than OS-native
  chrome can ignore the flag and just call the method.
- Windows `PlatformServices::send_notification` no longer silently drops a
  notification for an unregistered `AppUserModelID` — the state every
  unpackaged/`cargo run`/xcopy-deployed app starts in, where the WinRT toast
  APIs return `Ok` but render nothing. A failed or skipped AUMID registration
  leaves `send_notification` with no toast to attempt, so it falls through to
  the `Shell_NotifyIconW` balloon instead of showing nothing, once a window
  has attached.
- `set_aumid` writes the `HKCU\Software\Classes\AppUserModelId\<aumid>\DisplayName`
  registry value an unpackaged Win32 app needs before the OS will surface a
  toast for that AUMID, using the window title as the human-readable name
  shown in the toast header, Action Center, and Settings → Notifications
  (not the opaque AUMID string). The AUMID is only recorded as usable once
  that write succeeds.
- GTK/Linux tray (`StatusNotifierItem`): a bare `Backend::tray()` capability
  probe that never calls `set_icon` now reports `Status = "Passive"` instead
  of a permanently-registered, visibly blank item — matching
  `TrayService::set_icon`'s "a host that never calls this shows nothing"
  contract and the lazy creation `macos::tray`'s `NSStatusItem` already gets.
  The first `set_icon` flips it to `"Active"` and emits `NewStatus` once.
  `ItemIsMenu` now mirrors whether a menu is actually attached instead of a
  hard-coded `false`, and `set_menu` emits a `PropertiesChanged` refresh for
  it, so KDE Plasma and waybar open the dbusmenu on left-click instead of
  sending a dead `Activate`. A background thread polls
  `org.kde.StatusNotifierWatcher`'s own name ownership on its own short-lived
  connections and re-registers the item whenever a new owner takes it,
  recovering from a plasmashell restart or a GNOME AppIndicator-extension
  toggle instead of silently losing the icon for the rest of the process's
  life while `set_icon`/`set_menu` keep reporting `Ok`. The watch holds only a
  weak reference to the item's own state, so it cannot keep the item's D-Bus
  connection alive past the item itself being dropped.
- `TuiPlatformServices::add_recent_document`, `clear_recent_documents`, and
  `set_dock_menu` now return `Err(BackendError::Unsupported)` instead of
  discarding their input and reporting `Ok(())`. A terminal has no OS
  recent-documents list or dock to attach a menu to, so the honest answer is
  the same typed degrade `set_jump_list` already used for the same reasoning;
  the previous bare `Ok(())` was the "returns success, did nothing"
  anti-pattern `PlatformServices` honesty (`PRIMITIVE_RULES.md` rule 9)
  forbids. Covered by a new `examples/tui_platform_seams.rs` demo (exercising
  every `PlatformServices` seam from app code) and its
  `tests/tui_example_driver.rs` driver tests.

## [0.6.1] - 2026-10-26
### Added

- `Style::backdrop_opacity` (default `1.0`, fully opaque) lets `Palette`
  render a translucent backdrop independent of the shared `Theme.surface_bg`
  every other overlay (`Toast`/`Tooltip`/`ContextMenu`/`Dialog`/`Spinner`/
  `ProgressBar`) reads — only `Palette`'s own paint path consults it, so no
  other overlay is affected. Pixel backends (GTK/macOS/Win) apply it via
  `Color::with_alpha` on the existing backdrop fill; the TUI backend has no
  compositing primitive, so it pre-blends
  `theme.background.blend(theme.surface_bg, backdrop_opacity)` on the CPU
  before writing opaque cells, the same technique already used for the
  minimap's translucent highlight tint.

### Fixed

- Pixel backends' translucent `Palette` backdrop (`backdrop_opacity < 1.0`)
  no longer double-composites: `native_surface_paint::paint` filled the
  backdrop twice (once square, once rounded) over the same area, so two
  sequential alpha blends at `a` compounded to an effective `1 - (1-a)²`
  instead of `a`. The square pre-fill is now skipped whenever the backdrop
  is translucent; it still runs at the opaque default so corner pixels
  outside the rounded fill stay covered.
- `tui::draw_palette`'s public signature stays style-less (D-020): the live
  `&Style` (including `backdrop_opacity`) now reaches the paint through a
  `pub(crate) draw_palette_with_style` sibling `Backend::draw_palette`
  calls, the same shim shape `win::dialog::draw_dialog_with_style` already
  uses, instead of widening the public free function's argument list.
- `tui::draw_solid_fill` now honours `color.a`: a translucent colour
  (`a < 255`) alpha-blends over each cell's existing background and leaves
  its glyph and foreground untouched, instead of blanking the cell to a
  solid opaque colour. This matches the pixel backends' `surface_fill_rect`,
  which already honour `a` — a translucent modal scrim (e.g. the fuzzy
  finder backdrop) now dims the TUI content behind it instead of blacking
  it out. `a == 255` keeps the prior blank-fill behaviour. A cell whose
  existing background isn't a literal RGB colour (e.g. a buffer cell this
  crate never painted) has no base to blend against, so it's left
  unblended.

## [0.6.0] - 2026-10-25
### Added

- `Backend::set_editor_right_reserve_w()`/`editor_right_reserve_w()` (both
  default-provided, no-op/`None`) let a host reserve trailing width in an
  `Editor` area — e.g. a minimap strip — without relocating the vertical
  scrollbar. `TuiBackend` overrides both: the background fill, text,
  selection overlays, cursor (block and secondary), AI ghost text and the
  horizontal-scrollbar track all stop short of the reserved column count,
  while the vertical scrollbar stays pinned to the area's true right edge.
- `tui::draw_editor_with_reserve()` — the paint-side counterpart to
  `Editor::layout_with_options_and_reserve`'s `right_reserve_w`, and what
  `TuiBackend` calls to honour `set_editor_right_reserve_w`. Lets a TUI host
  reserve a fixed-width strip (a minimap, say) between the editor's text and
  its vertical scrollbar without narrowing the whole `area` it passes to
  `draw_editor` — narrowing `area` drags the scrollbar off the viewport's
  true right edge along with the text, which is what this parameter exists
  to avoid. `tui::draw_editor()` keeps its existing signature and delegates
  with `right_reserve_w: 0`, mirroring how
  `layout_with_options_and_v_scrollbar_w()` delegates to
  `layout_with_options_and_reserve()`, so no existing call site changes.
- `MinimapSizing::RepeatToFill(f32)` — a new `Minimap` row-pitch sizing that
  repeat-paints a short sampled-line list across a whole-number multiple of
  the base pitch to visually stretch it across a taller strip, instead of
  `FixedPitch`'s top-align-with-blank-space-below behaviour. `Backend` gains
  `minimap_sizing()`/`set_minimap_sizing()` (both default-provided, mirroring
  `minimap_scale()`/`set_minimap_scale()`) so a host can opt a `Minimap` into
  it without changing any existing call site. `TuiBackend` is the first and
  currently only backend to honour it, via `tui::draw_minimap_with_sizing`/
  `tui::tui_minimap_layout_with_sizing`, since it is the one rasteriser that
  quantises row pitch to whole terminal cells and so is the one that needs a
  whole-number-multiple trick to avoid a fractional, unaddressable pitch.
- `quadraui-py`: `QuiApp.__new__` takes an optional `render` keyword argument,
  and a new `QuiApp.set_render(fn)` method sets one after construction. The
  callback takes no arguments, runs once per frame, and returns a `dict`
  mapping slot names to descriptor dicts (or `None` to clear a slot) — the
  per-frame way for a `set_handler` callback to drive what the next frame
  shows without re-entering `QuiApp` from inside the runner's borrow of it.
  Existing `insert_*`/`run_*` call sites are unaffected.

### Fixed

- `quadraui-py`: a Python app's descriptor bands now lay out correctly in a
  native window. `draw_bands` sized each band in character-cell counts while
  `Backend::viewport()` reports device pixels on the native backends, so every
  app collapsed into a ~17px strip at the top of its macOS/GTK/Win window. Band
  heights are now scaled by `Backend::line_height()` (1.0 on TUI, the font's
  pixel line height on native), so a band is N text lines tall on every
  backend; the TUI/headless path is byte-for-byte unchanged.
- `MinimapSizing::RepeatToFill` no longer leaves a blank gap below the last
  row when the strip height isn't an exact multiple of `base_pitch *
  row_count`: instead of every row sharing one floor-ed repeat count, the
  whole-unit remainder is now spread across the first few rows (one extra
  repeat each), so the painted rows sum to the strip's height exactly
  whenever a full-row-count display is possible at all.

## [0.5.1] - 2026-10-24
### Added

- `gtk::display_available()` — a pre-flight check (`gtk4::init().is_ok()`,
  with a macOS main-thread guard) that an embedder can call before
  `GtkRunner::new`/`new_with` to detect "no display reachable" up front,
  instead of GTK's own init path killing the whole process with
  `exit(1)` and no catchable error.
- `GtkRunner::request_exit()` — destroys every window the running
  `gio::Application` owns, letting an embedder (or a signal handler) tear
  the window down from outside the normal close-request path.
- `gtk::app_id_is_valid(&str) -> bool` — wraps `g_application_id_is_valid`
  so an embedder can check a caller-supplied `app_id` before handing it to
  `RunConfig`/`GtkRunner::new_with`, instead of an invalid id tripping an
  uncatchable `GLib-GIO-CRITICAL` once it reaches `Application::builder()`.
  `quadraui-py`'s `run_native()` now raises a catchable `InvalidAppIdError`
  for this case instead.
- `Editor::layout_with_options_and_reserve()` adds a `right_reserve_w`
  parameter that shrinks the text area (and the horizontal scrollbar it
  derives from) without moving the vertical scrollbar off the viewport's
  true right edge, so a host can dock a fixed-width panel — a minimap
  strip, say — between the buffer text and the scrollbar.
  `layout_with_options_and_v_scrollbar_w()` is unchanged and now delegates
  to it with `right_reserve_w: 0.0`.

### Fixed

- `run_native()`'s Ctrl-C path now runs one more non-blocking pump after
  `GtkRunner::request_exit()` before returning, so the window's `destroy()`
  actually gets processed instead of being left for an already-abandoned
  `MainContext`.

## [0.5.0] - 2026-10-23
### Added

- `FieldKind::DatePicker(DatePicker)` embeds the full `DatePicker` primitive
  as a `Form` field, and `FormEvent::DateChanged { id, value: CalendarDate }`
  fires on confirmation. `FormController` routes `Left`/`Right`/`Up`/`Down`/
  `PageUp`/`PageDown`/`Enter` into the embedded picker's own `navigate` while
  it has focus — `Tab`/`BackTab` still traverse focus normally — and caches
  the in-flight focused day/visible month the same way it already caches a
  text field's cursor, so scrubbing composes across keystrokes even when the
  host app never echoes the uncommitted position back. The TUI renderer
  shows the field's focused/selected date as a single right-aligned line.

- `quadraui-ffi`'s C ABI is hardened for a real consumer: every `extern "C"`
  entry point catches a Rust panic at the boundary (reported as
  `QUI_ERR_PANIC`, after which the handle is poisoned and every call but
  `qui_app_free` returns `QUI_ERR_POISONED`); a documented 13-code error
  taxonomy (`QUI_ERR_NULL_HANDLE` … `QUI_ERR_INTERNAL`) replaces the flat
  `-1`, with `qui_last_error_code` and `qui_error_name` alongside
  `qui_last_error`; the header now exports every code and `QUI_SLOT_*` id
  as a `#define`, inserts return the slot id they filled, and
  `qui_slot_clear` empties one again. `qui_screen` hands out a freeable
  frame dump, and the ownership rule for every pointer the ABI passes is
  documented on the header. `smoke/smoke.c` is a worked C consumer that
  builds a six-primitive screen, drives the key/mouse/resize paths through
  a registered vtable, walks every error path and frees every
  callee-allocated string.

- The macOS native painter honors the chrome-glyph override registries at
  all four sites that have one: `MacBackend::draw_tab_bar_with_chrome_and_glyphs`
  (close/dirty marks) and `MacBackend::draw_context_menu_with_glyphs`
  (checked mark, submenu pull-right arrow) now paint the app-supplied
  `Icon` in place of the default codicon when one is set, and fall back
  to today's codicon glyph when `glyphs` is `None`. `draw_data_table_with_glyphs`
  (sort asc/desc) and the tree expand/collapse chevron already honored
  their overrides through the shared `native_surface_paint`/`Backend`
  paths, so those two sites needed only a confirming test. Each of the
  four sites has a black-box test, using the crate's text-run recording
  harness (`MacBackend::set_painted_text_recording`/`text_runs`), proving
  the override glyph paints and `None` reproduces the current default
  exactly.

### Fixed

- `DatePicker::layout()`'s `header_bounds` now spans only the middle 5 of 7
  columns instead of the full header row, so the month/year label no longer
  shares pixels with `prev_bounds`/`next_bounds`. The overlap previously
  corrupted the label's leading character wherever a rasteriser painted the
  header and the prev/next controls in sequence (`tui::date_picker` and the
  shared `primitives::date_picker::native_surface_paint::paint` fallback used
  by GTK/Win/macOS).


## [0.4.0] - 2026-10-22
### Added

- `Backend::draw_date_picker`/`date_picker_layout` (no default body, per
  `PRIMITIVE_RULES.md` rule 7) paint and measure `DatePicker`'s month grid
  and time field. Implemented on every backend (`TuiBackend`, `GtkBackend`,
  `WinBackend`, plus the crate's test-only `MockBackend`/`RecordingBackend`
  mocks) via the shared `primitives::date_picker::native_surface_paint::paint`
  helper or a dedicated `tui::date_picker` rasteriser; `MacBackend` is tracked
  separately under #1453.
- `Backend::draw_date_picker(&mut self, date_picker: &DatePicker, layout: &DatePickerLayout)`
  rasterises `DatePicker`'s month grid (header, prev/next controls, 42-day
  grid with focus/selection styling) and optional time field. TUI
  (`tui::date_picker`) has its own cell-grid rasteriser; GTK, macOS and
  Win-GUI all paint through the shared
  `primitives::date_picker::native_surface_paint::paint`, each reached
  through its own `Backend::draw_date_picker` impl. New trait method
  with no default, per `PRIMITIVE_RULES.md` rule 7 — no hits in either
  downstream consumer's source tree, so this is additive, not breaking.
- `SelectionMode::Multi` is wired into GTK's `List`, `Tree` and
  `DataTable` event handling: a plain click replaces the selection,
  Ctrl/Cmd-click toggles the clicked row, and Shift-click selects the
  range from the last anchor, via the shared
  `types::apply_selection_gesture` seam. Covered by `GtkDriver`-based
  tests in each primitive's own module.
- Windows rasteriser for `DatePicker` (`quadraui::win::date_picker`): same
  shape as the GTK rasteriser above — `Backend::draw_date_picker` delegates
  entirely to the shared `primitives::date_picker::native_surface_paint::paint`,
  so this module carries no production code of its own; keyboard
  navigation (arrow keys, page up/down, enter-to-select) is covered by a
  `WinDriver` test. `SelectionMode::Multi`'s Ctrl-click/Shift-range wiring,
  already exercised on GTK above, is additionally covered by new
  `WinDriver`-based tests in `win::list`, `win::tree` and `win::data_table`,
  confirming the same `types::apply_selection_gesture` seam round-trips on
  Windows. The gallery demo is deferred to the `DatePicker` gallery-page
  issue.
- TUI delivery of `DatePicker` keyboard navigation and `SelectionMode::Multi`:
  the `tui::date_picker` cell-grid rasteriser is driven keyboard-only (arrow
  keys move within the month grid, page up/down change month, enter selects),
  and List/Tree/DataTable gain keyboard multi-select since TUI has no mouse —
  a plain Up/Down only moves the cursor, Shift+Up/Down extends a range from
  the anchor via `SelectionGesture::from_modifiers`, and Space toggles the
  cursor row without moving it, all through the shared
  `types::apply_selection_gesture` seam. Verified by `TuiDriver`-based tests
  in `tui::list`, `tui::tree` and `tui::data_table`.
- macOS rasteriser module for `DatePicker` (`quadraui::macos::date_picker`):
  the macOS twin of the Win-GUI module above, carrying no production code of
  its own — `MacBackend`'s `Backend::draw_date_picker` delegates entirely to
  the shared `primitives::date_picker::native_surface_paint::paint`. Keyboard
  navigation (arrow keys, page up/down, enter-to-select), the painted
  header/prev/next/day glyphs and the `theme.selected_bg` fill on the
  selected day's cell are covered by `MacDriver` tests. `SelectionMode::Multi`'s
  plain-click/Ctrl-or-Cmd-click/Shift-range wiring is additionally covered by
  new `MacDriver`-based tests in `macos::list`, `macos::tree` and
  `macos::data_table`, confirming the same `types::apply_selection_gesture`
  seam round-trips on macOS. The gallery demo is deferred to the `DatePicker`
  gallery-page issue.
- `ScreenLayout::tree_frame` returns each pushed `Surface::Tree`'s geometry
  as `(Handle<TreeView>, Rect)` pairs, backed internally by
  `DescriptorStore<TreeView>`. On a retained `ScreenLayout` kept across
  frames, a tree whose `WidgetId` was already seen (e.g. replaced in place
  via `surfaces_mut`) reuses its existing handle and store slot instead of
  being re-inserted, and an id dropped from one call to the next has its
  handle and slot evicted rather than leaked. A fresh `ScreenLayout::new()`
  built every frame still inserts every tree from an empty store each call.
  Internal and additive — `Surface`'s shape and `ScreenLayout::push`'s
  signature are unchanged, and no in-crate caller consumes this yet.
- App-facing chrome-glyph override hook for context menus, tab bars and
  data tables: three `#[non_exhaustive]` + `Default` registries
  (`primitives::context_menu::ContextMenuGlyphs`,
  `primitives::tab_bar::TabBarGlyphs`,
  `primitives::data_table::DataTableGlyphs`) each hold optional `Icon`
  overrides, and three new default-delegating `Backend` trait methods
  (`draw_context_menu_with_glyphs`, `draw_tab_bar_with_chrome_and_glyphs`,
  `draw_data_table_with_glyphs`) accept them, falling back to the
  existing codicon-based method when an app passes the registry's
  `Default`. TUI rasterisers resolve each override via `Icon::resolve`
  and paint its first `char`, except `DataTableGlyphs`'s sort-direction
  glyphs, which splice the whole resolved string into the column-header
  title; `Icon::color` is resolved but never painted by any of the three
  TUI paths. Covered by a black-box paint/screen-text test per site plus
  a `c0` conformance entry per new trait method. Additive — no hits for
  any of the six new symbol names in either downstream consumer's source
  tree.
- GTK native painter honours the chrome-glyph overrides above:
  `GtkBackend` overrides `draw_tab_bar_with_chrome_and_glyphs`,
  `draw_data_table_with_glyphs` and `draw_context_menu_with_glyphs`
  instead of inheriting the glyph-ignoring trait defaults, so a
  `TabBarGlyphs` close/dirty override, a `DataTableGlyphs` sort
  ascending/descending override and a `ContextMenuGlyphs` checked /
  submenu-arrow override all reach the Cairo paint. Each override
  `Icon` is resolved through `Icon::resolve` against
  `Backend::nerd_fonts_enabled`, and `None` (or a `Default` registry
  with no field set) paints byte-identical to today's codicon
  defaults. Three new free functions carry the extra arguments
  alongside the existing ones rather than changing them:
  `gtk::draw_data_table_with_glyphs`,
  `gtk::draw_tab_bar_with_chrome_and_glyphs` and
  `gtk::draw_tab_bar_icons_with_chrome_and_glyphs`. Covered by a
  Cairo `ImageSurface` pixel-comparison test per site, asserting an
  empty override is byte-identical to `None` and a populated one is
  not. Additive — no hits
  for any of the three new function names in either downstream
  consumer's source tree.
- GTK scroll translation (`gtk::events::gdk_scroll_to_uievent` and
  `gdk_scroll_to_uievent_with_direction`) documents and regression-pins
  real wheel/trackpad delta magnitude as a guarantee: GDK's `dx`/`dy`
  reach `ScrollDelta` with only the natural-scroll sign convention and
  an `f64` → `f32` cast applied, never reduced to ±1, so a sub-unit
  smooth trackpad delta stays sub-row and a multi-line wheel notch keeps
  its full magnitude. No behavior change — the pass-through was already
  what the GTK event path did; it is now stated in the public docs and
  covered by tests for both the discrete and smooth paths rather than
  holding only by absence of a bug.
- The Windows native painter honors the three chrome-glyph override
  registries: `Backend::draw_data_table_with_glyphs` (sort asc/desc),
  `Backend::draw_tab_bar_with_chrome_and_glyphs` (close/dirty marks) and
  `Backend::draw_context_menu_with_glyphs` (checked mark, submenu
  pull-right arrow) now paint the app-supplied `Icon` in place of the
  default codicon when one is set, and fall back to today's codicon glyph
  when `glyphs` is `None`. The tree expand/collapse chevron already honors
  a `TreeStyle` override glyph through the shared
  `primitives::tree::native_surface_paint::paint` path, so that site needed
  no production change. Each registry has a black-box test confirming the
  override glyph paints and `None` leaves the default codicon unchanged,
  driven through `WinBackend`'s `Backend` trait method; data table and tab
  bar each also keep a module-level paint-function test covering the same
  override.

### Changed

- macOS `scrollWheel:` handling distinguishes trackpad ("precise") deltas
  from discrete mouse-wheel notches via
  `NSEvent::hasPreciseScrollingDeltas` (the routing decision is a pure,
  unit-tested `route_wheel_event` in `macos::events`). A trackpad gesture
  still dispatches AppKit's own decaying `scrollWheel:` stream straight
  through (already proportional and sub-row). A discrete wheel notch,
  which AppKit delivers as a single call with no native momentum, glides
  out over ~220ms via `Transition` and a cubic ease-out instead of
  landing as one lump, so external-mouse scrolling animates smoothly; a
  fast run of notches folds each new one into the in-flight glide rather
  than stuttering or queuing. Each tick dispatches only the whole-unit
  increment since the previous tick (the cumulative eased target is
  rounded before diffing), so the glide's total delivered delta always
  sums to exactly one un-split notch — a row-index consumer like
  `primitives::scrollbar::wheel_row_delta`, which rounds any nonzero
  fractional delta up to at least one row, no longer sees ~14 small
  dispatches inflate a single notch into ~14 rows of over-scroll.
### Fixed

- `DatePicker`'s GTK/native rasteriser
  (`primitives::date_picker::native_surface_paint::paint`) centers the
  `YYYY-MM` header label between the prev/next controls instead of
  left-aligning it at the header's origin, where it collided with the
  `<` glyph. `tui::date_picker`'s day-cell focus ring and time-field
  border no longer overwrite the digits/text they decorate: both now go
  through `fill_text_with_ring`, which insets the text by one column so
  the ring's corner glyphs land on blank cells, falling back to reverse
  video when a cell is too narrow to spare the inset columns.
- Win-GUI `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL` handling forwards every
  message's delta immediately and in full, with no per-axis accumulation
  or gating on a full `WHEEL_DELTA` notch: a high-resolution wheel or
  trackpad message smaller than one notch now dispatches its own
  proportional sub-row `UiEvent::Scroll` rather than being withheld until
  several messages sum to a full notch. This matches the GTK
  (`gdk_scroll_to_uievent`/`gdk_scroll_to_uievent_with_direction`, the
  entry above) and macOS (`macos::events::ns_scroll`) translators, which
  likewise forward the native delta with only a sign/precision cast, so a
  sub-unit smooth-trackpad delta stays sub-row on every backend rather
  than being notch-quantised on Windows alone. Rounding a nonzero delta up
  to a full row for row-based consumers (`primitives::scrollbar`'s
  `wheel_row_delta`) is a decision the shared layer makes once for every
  backend; this translator no longer pre-empts it by withholding events.

## [0.3.0] - 2026-10-20
### Changed

- `Surface` no longer has a lifetime parameter: every variant carries its
  primitive descriptor by value (`Surface::StatusBar { bar: StatusBar, .. }`
  rather than `bar: &'a StatusBar`), including the six overlay variants'
  companion `*Layout` values, and `hovered`/`pressed` take
  `Option<WidgetId>` instead of `Option<&WidgetId>`. `ScreenLayout` loses
  its lifetime parameter accordingly, so a `ScreenLayout` can be stored in
  a struct, returned from a function, or built well ahead of the frame that
  draws it, rather than being pinned to the scope holding the borrowed
  descriptors.

  **Breaking, authorized for the v0.2 batch.** A lifetime removal admits
  no deprecation shim — `Surface<'a>` and `Surface` cannot coexist under
  one name — so the two-PR deprecation protocol (`CLAUDE.md` *Downstream
  consumers* rule 3, `docs/PRIMITIVE_RULES.md` rule 8) does not apply
  here. The caller
  migration is mechanical: drop the `&` on each `Surface` field, cloning
  the primitive only where the caller still needs it after the push, and
  pass `Option<WidgetId>` instead of `Option<&WidgetId>` for `hovered` and
  `pressed`. Every in-tree call site (`examples/hello.rs`, the shared
  `examples/common/` demos, `templates/app`) was a move, not a clone.
- `A11yInfo`'s role is now typed instead of a free string: a new
  `#[non_exhaustive]` `A11yRole` enum covers window, toolbar, button,
  tab/tab list, menu/menu item, tree/tree item, list/list item,
  table/row/cell, text input, document/editor, terminal, dialog, status,
  progress, image, group, and presentation/none, each mapping 1:1 onto
  `accesskit::Role`. `A11yInfo` also gained typed state builders:
  `with_selected`, `with_expanded`, `with_checked` (new tri-state
  `A11yChecked`), `with_disabled`, `with_read_only`, `with_value`,
  `with_value_range` (new `A11yValueRange`), `with_level`,
  `with_position_in_set`, `with_set_size`, and `with_live` (new
  `A11yLive`, mapping onto `accesskit::Live`). The data model
  (`A11yRole`, `A11yInfo`, and friends) is always compiled; a new
  optional `a11y` feature only gates the `accesskit`-facing `From`
  conversions, so a descriptor embedding `A11yInfo` never changes shape
  depending on which backend features a consumer enables. This is a
  breaking change to `A11yInfo::with_role`, which now takes `A11yRole`
  instead of `impl Into<String>`; no in-tree or downstream consumer used
  it. `A11yInfo` also drops its `Eq` derive (kept only `PartialEq`),
  forced by `A11yValueRange`'s `f64` fields; its sole in-tree holder
  (`OwnedNode.a11y` in `frame.rs`) never derived `Eq`/`Hash` either, so
  this has no in-tree effect, but a downstream consumer that relied on
  `A11yInfo: Eq` would need to drop that bound. `A11yRole`, `A11yChecked`
  and `A11yLive` serialise as snake_case strings (e.g. `"text_input"`)
  via `#[serde(rename_all = "snake_case")]` rather than serde's PascalCase
  default.
- Compose controllers consume the signed magnitude of `ScrollDelta`
  instead of reducing a wheel event to its sign:
  `TreeController`, `FormController` and `SidebarSystem` move
  `wheel_row_delta(delta.y, …)` rows per event, and `ChatController`
  moves three rows per notch scaled by the delta. A sub-row trackpad
  gesture still moves at least one row rather than being rounded away.
  `SidebarSystem`'s `ScrollMode::WholePanel` path scrolls by
  `delta.y * line_height` pixels, so sub-line trackpad deltas produce
  sub-line panel offsets.
### Added

- Continuous-scroll helpers in `primitives::scrollbar`, re-exported at
  the crate root: `scroll_rows` (round an `f32` offset to the whole row
  a row-indexing backend must paint from, clamping negatives and
  non-finite values to `0`), `scroll_by_clamped_f32` and
  `clamp_scroll_offset_f32` (the `f32` counterparts of the existing
  `usize` clamps), `wheel_delta` (a signed `ScrollDelta::y` scaled into
  native units) and `wheel_row_delta` (the same scaled into whole rows,
  never swallowing a sub-row gesture).

- `DatePicker` primitive (`primitives/date_picker.rs`) — a declarative
  month-grid calendar: `CalendarDate`/`Weekday`/`DateFormat`/`DateLocale`
  for locale-aware first-weekday and ISO-8601/US/EU date formatting, an
  optional `TimeOfDay` field, `navigate` for arrow/page/enter keyboard
  handling, and `layout`/`hit_test` for pointer routing. Pure primitive
  logic only — no `Backend::draw_date_picker` method yet; that is
  follow-on, per-backend work.
- `SelectionMode::Multi` support: `SelectionGesture`
  (`Replace`/`Toggle`/`Range`) and `apply_selection_gesture` in
  `types.rs` give `List`, `Tree` and `DataTable` a shared, pure
  multi-selection helper driven by Ctrl/Cmd-click, Shift-range and
  keyboard extension. Each of `ListViewEvent`, `TreeEvent` and
  `DataTableEvent` gains a new `SelectionSet` variant carrying the
  resulting selection; existing `Single`-mode call sites are unaffected.
- `FindReplacePanel`'s GUI toggle buttons (match case, whole word, regex,
  preserve case) now paint codicon glyphs instead of literal `Aa`/`ab`/
  `.*`/`AB` text on every pixel backend (GTK, macOS, Win-GUI) that goes
  through `native_surface_paint`. TUI (`tui::find_replace`) is unaffected
  and keeps painting the plain-text pairs. Additive — no public shape
  changed.

- Accessibility tree builder (`a11y::tree`, re-exported at the crate
  root): `frame_to_tree` turns a captured `OwnedFrame` plus a
  `FocusManager` into an `A11yTree` of `A11yTreeNode`s, with
  `A11yNodeId`s derived from `WidgetId` so a node keeps its id across
  frames and position changes, bounds in logical pixels, and focus
  descending into the focused primitive's own sub-node. `A11yTreeBuilder`
  makes that incremental — the first `update` is the full tree, later
  ones carry only changed nodes as an `A11yUpdate`. Per-primitive
  role/state/children come from the `A11yPrimitive` trait (`A11yChild`);
  `List` and `Toolbar` are mapped fully and every other primitive falls
  back to a labelled group. Behind the optional `a11y` cargo feature the
  same types emit `accesskit` values (`A11yUpdate::to_tree_update`,
  `A11yTreeBuilder::tree_update`). The TUI backend deliberately emits no
  tree — a terminal screen reader reads the terminal itself.
- `testing::a11y::{A11yScenario, A11ySnapshot}` — a headless seam that
  builds a frame from pushed surfaces, applies focus, and returns the
  accessibility tree as a stable assertable snapshot (one
  `role "label" [state]` line per node, bounds deliberately omitted). No
  backend, no window and no `a11y` feature required.
- `OwnedFrame::nodes_mut` and `ScreenLayout::{surfaces, surfaces_mut}` —
  in-place accessors for a captured frame's nodes and a layout's pushed
  surfaces, since `Surface` is neither `Clone` nor `Debug`.
- `Canvas` v2: six new `DrawOp` variants — `Polygon` (even-odd fill),
  `Ellipse`, `Arc`, `Bezier` (cubic, SVG `C`-command contract),
  `DashedLine` and `StrokeRect` — plus `DrawOp::StyledTextRun`, a
  `TextRun` with a per-op `role: CanvasFontRole` (a serde-capable
  mirror of `FontRole`), `italic` flag and `#[serde(default)] size:
  Option<f32>`. `Color::with_alpha` already covers per-op translucency
  for every op that carries a `Color`, so there is no separate alpha
  field. Every new op degrades to the existing sub-cell braille grid on
  TUI (`crate::tui::canvas`), never panics or reports `Unsupported`; the
  new `tui_canvas_shapes` / `gtk_canvas_shapes` example (backed by one
  shared `CanvasShapesApp`, with a `TuiDriver` test in
  `tests/tui_example_driver.rs`) renders a chart-style gauge from the
  full new op set on every backend. `DrawOp` stays `#[non_exhaustive]`.
- `Surface::Canvas` — a pushed `Canvas` primitive now flows through
  `ScreenLayout`/`OwnedFrame` like every other primitive, instead of
  only being paintable via a direct `Backend::draw_canvas` call.
- `macos::MacRunner` and re-exported `macos::StepOutcome` — a non-blocking
  `step()`/`pump(timeout)` entry point for the AppKit backend, mirroring
  the existing TUI/GTK runners: `step()` drains at most one already-queued
  AppKit event without blocking, `pump(timeout)` blocks up to `timeout`
  waiting for the next one, and both return `StepOutcome::Continue` or
  `StepOutcome::Exited` so a host loop (not `NSApplication::run()`) can
  drive the app a slice at a time. The outcome and the redraw sweep are
  scoped to the single window `MacRunner` created, never a host's own
  AppKit windows, and the outcome tracks that window *closing* — latched
  from `windowWillClose:` — rather than its onscreen-ness, so hiding it
  (`WindowControl::hide`, Cmd-H) or minimizing it
  (`WindowControl::minimize`, the yellow traffic light, Cmd-M) keeps
  returning `Continue` and keeps the host's loop pumping the events that
  bring the window back. `MacRunner::new`/`new_with` send
  `[NSApp finishLaunching]` only when the process's `NSApplication` is not
  already running, so an embedding host does not get a second
  `NSApplicationWillFinishLaunching`/`DidFinishLaunching` pair.
  `macos::run`/`run_with` are unchanged convenience
  wrappers around `MacRunner` for the all-owning case. New example:
  `examples/macos_embedded.rs`. Note: `StepOutcome::Exited` is not
  reachable from a quadraui-initiated quit today — both `Reaction::Exit`
  and the native last-window-close path route to `[NSApp terminate:]`,
  which calls `exit()` and ends the host process; see `MacRunner`'s doc
  comment for the caveat.
- `win::WinRunner` and re-exported `win::StepOutcome` — a non-blocking
  `step()`/`pump(timeout)` entry point for the Win32 backend, mirroring
  the existing TUI/GTK/AppKit runners: `step()` dispatches at most one
  already-queued Win32 message without blocking, `pump(timeout)` blocks
  up to `timeout` waiting for the next one, and both return
  `StepOutcome::Continue` or `StepOutcome::Exited` so a host loop (not the
  built-in `run`/`run_with` message pump) can drive the app a slice at a
  time. `WinRunner` is `!Send`/`!Sync` and must be constructed and
  stepped on one thread, since Win32 windows are thread-affine; a
  background thread still reaches a stepped loop through
  `WinBackend::waker`, which nudges the runner's thread without
  busy-polling. `win::run`/`run_with`/`RunConfig` are unchanged
  convenience wrappers around `WinRunner` for the all-owning case.
  `WinRunner` is `#[cfg(target_os = "windows")]`; `StepOutcome`,
  `RunConfig`, `run` and `run_with` compile on every host.
- `win::testing::HeadlessSurface::{stride, buffer}` and
  `win::testing::WinDriver::{screen, stride}` — a whole-buffer readback
  seam for the headless Direct2D DC render target, mirroring
  `gtk::testing::GtkDriver::{screen, stride}`: `screen()` returns the
  full rendered buffer as `[B, G, R, A]` bytes and `stride()` the row
  byte width (`width * 4` for this DIB format), letting a consumer (e.g.
  `quadraui-gallery`'s headless capture tool) PNG-encode a Windows
  capture the same way it already does for GTK.

### Fixed

- `tree_layout_measured` (the shared pixel-layout math `gtk_tree_layout_measured` /
  `win_tree_layout_measured` / `mac_tree_layout` all call) now measures the same
  chevron glyph the GUI paint path actually draws. Both now go through a new
  shared `primitives::tree::tree_chevron_glyph` helper, which substitutes the
  codicon `CHEVRON_DOWN`/`CHEVRON_RIGHT` glyph only when `TreeStyle`'s
  `chevron_expanded`/`chevron_collapsed` still hold their defaults (`▾`/`▸`),
  honouring an app-supplied override verbatim otherwise. Previously layout
  measured the configured string literally even when paint substituted the
  codicon glyph for the default style, so the chevron hit-region's end-x could
  disagree with where the glyph paint drew.
- `FindReplacePanel::hit_test` now compares the click point against each
  region's pixel rect directly instead of flooring the click to a cell
  first. Behaviour-preserving for every `char_width`/`line_height` pair a
  backend actually passes.
- `Canvas` `DrawOp::Polygon` and `DrawOp::Ellipse` fills now render at the
  requested opacity on every pixel backend (GTK, win, macOS — all of which
  paint `Canvas` through the shared scanline fill). The fill's scanline rows
  are anchored to multiples of the row height from `0` rather than starting
  at the shape's un-aligned minimum `y`, so each row lands on a device pixel
  row boundary for the common integer-pixel canvas offset. Rows that
  straddled the same pixel row at a shared fractional offset previously had
  two independently-antialiased row fills `OVER`-composite onto that pixel,
  blending in ~21% of the background and making an opaque fill's interior
  look translucent.

## [0.2.2] - 2026-10-17
### Fixed

- GTK's `MultiSectionView` aux-row text input caret now blinks, matching
  macOS's `caret_blink` behaviour. `GtkBackend` owns a
  `caret_blink::CaretBlinkState`, ticked every `CaretBlinkState::period`
  by a recurring `glib::timeout_add_local` installed in
  `gtk::run::setup_caret_blink`, with `KeyPressed`/`CharTyped` events
  holding the caret solid through a typing pause via
  `GtkBackend::note_caret_activity`. Previously the caret was always
  painted solid (`caret_visible: true` was hardcoded).
- Windows' `MultiSectionView` aux-row text input caret now blinks, matching
  macOS/GTK's `caret_blink` behaviour. `WinBackend` owns a
  `caret_blink::CaretBlinkState`, ticked every `CaretBlinkState::period`
  by a dedicated, always-repeating `SetTimer` (`CARET_BLINK_TIMER_ID`)
  armed once at startup, with `KeyPressed`/`CharTyped` events holding the
  caret solid through a typing pause via `WinBackend::note_caret_activity`.
  Previously the caret was always painted solid whenever focused.
- GTK `TreeView` chevron hit-region width now comes from a real Pango
  glyph measurement of `tree.style`'s configured chevron character,
  instead of the `line_height * 0.65` estimate `gtk_tree_layout` uses.
  Both `draw_tree`'s paint path and `GtkBackend::tree_layout`'s
  hit-test path go through the new `gtk_tree_layout_measured` (backed
  by a fresh Pango layout from `GtkBackend::chrome_measure_layout` when
  no live layout is already in hand), so chevron hit-testing agrees
  with what's actually painted — mirroring the macOS backend's
  `mac_tree_layout`.
- Windows `TreeView` chevron hit-region width now comes from a real
  DirectWrite glyph measurement of `tree.style`'s configured chevron
  character, instead of the `line_height * 0.65` estimate
  `win_tree_layout` uses. Both `draw_tree`'s paint path and
  `WinBackend::tree_layout`'s hit-test path go through the new
  `win_tree_layout_measured` (backed by the live `DWrite` handle), so
  chevron hit-testing agrees with what's actually painted — mirroring
  the GTK and macOS backends' `gtk_tree_layout_measured` /
  `mac_tree_layout`.

## [0.2.1] - 2026-10-16
### Added

- `AppShell::with_active_accent`/`set_active_accent` and
  `AppShell::with_selection_bg`/`set_selection_bg` — builder and runtime
  setters that feed `AppShell::build_activity_bar`'s previously-hardcoded
  `ActivityBar::active_accent`/`selection_bg` fields. A host app sources
  colours from its own `Theme` and passes them through these before
  `AppShell::render`, so the activity bar paints an active-panel accent
  line and a keyboard-selection highlight. Unset (the default) still
  paints neither, matching the pre-existing behaviour.

### Fixed

- `Minimap::layout_with_sizing` no longer paints an oversized
  `viewport_highlight` band across the whole strip when the editor's
  viewport already spans every row of the file (an empty or very short
  buffer that fits entirely on-screen). The highlight is now zero-height
  in that case, matching the "nothing to scroll, nothing to indicate"
  convention `Minimap::scroll_thumb` already follows. Affects every
  backend that renders the minimap (GTK, TUI, macOS, Win-GUI), since they
  all consume the same shared layout.

## [0.2.0] - 2026-10-16

### Added

- `descriptor_store` module (`DescriptorStore<T>`, `Handle<T>`) — a
  Rust-owned retained store addressed by handle instead of by position:
  `insert(value) -> Handle<T>`, `update(handle, |t| …)` for in-place
  mutation, `remove`, `get`/`get_mut`, and `iter`. Lets a host turn a
  per-frame `Vec<(Handle<T>, Rect)>` into pure geometry, with the
  descriptor itself mutated in place rather than rebuilt from scratch each
  frame. Generation-checked per slot and store-id-tagged per `Handle`, so a
  stale or foreign handle is rejected by every lookup rather than
  silently resolving to the wrong value. Backend-neutral, no feature gate;
  no primitive is wired through it yet — that is per-primitive follow-on
  work.
- `OwnedFrame`/`OwnedNode`/`OwnedContent` — a lifetime-free, owned sibling
  of `Surface`/`ScreenLayout`: `OwnedFrame::from_layout` clones a
  `ScreenLayout<'_>`'s surfaces into a `Vec<OwnedNode>` (each carrying its
  own `Rect`, optional `WidgetId`, optional `A11yInfo` and an owned
  `OwnedContent` payload), fully `Serialize`/`Deserialize`. `OwnedFrame::
  draw` replays the captured tree through any `&mut dyn Backend`
  (returning a `FrameHitMap`); `OwnedFrame::hit_map` derives the same hit
  map without a backend at all. Six overlay-companion primitives
  (`Tooltip`, `ContextMenu`, `Dialog`, `Float`, `Completions`,
  `RichTextPopup`) and the two non-serializable `DropOverlay`/
  `FindReplacePanel` primitives are captured as zone-only, no-op-on-draw
  variants since their `*Layout` companions and overlay handles aren't
  serializable. Purely additive: `Surface<'a>`/`ScreenLayout<'a>` are
  unchanged, so this is a sibling type rather than a breaking rewrite.
- `transition` module (`Transition`, `lerp`, `lerp_rect`) — a
  backend-agnostic time-progress helper for chrome motion (fades, slides)
  that computes `0.0..=1.0` progress from a start `Instant` and `Duration`,
  clamped before the start and after the end. It does not touch
  `InvalidationLog` itself; a caller advancing a `Transition` each frame is
  expected to call `Backend::invalidate_rect` for whatever rect changed.
- `Backend::invalidate_rect`/`Backend::invalidation_log` and the backing
  `InvalidationLog` type — a bookkeeping-only pair (required methods, no
  default, per rule 7) that records dirty rects without triggering any
  native partial-repaint call, mirroring `request_full_repaint`'s
  "latch now, act later" shape. Implemented by all four real backends via
  `BackendCore::record_invalidation`/`BackendCore::invalidation_log`, plus
  `testing::RecordingBackend` and both `MockBackend`s. Wiring the actual
  native partial-repaint call (GTK `queue_draw_area`, AppKit
  `setNeedsDisplay(_:in:)`, Win32 `InvalidateRect`) is deferred follow-on
  work.
- `Backend` trait methods `draw_button`/`button_layout`,
  `draw_radio_group`/`radio_group_layout` and `draw_switch`/`switch_layout`,
  with a real TUI rasteriser, a shared `PaintSurface`-based minimal paint
  (`native_surface_paint`, in each of `primitives::{button, radio_group,
  switch}`) wired into GTK's `draw_*` methods, and stub implementations
  for the Windows backend and both `MockBackend`s.
  `examples/tui_controls.rs` (`AppLogic` in `examples/common/controls.rs`)
  demos all three primitives together; a real native GTK painter (hover/
  pressed chrome, cairo/pango text) and demo follow in a later,
  backend-scoped issue.
- macOS painter for `Button`, `RadioGroup` and `Switch`: `MacBackend::
  draw_button`/`draw_radio_group`/`draw_switch` now paint through the
  shared `native_surface_paint` CoreGraphics path (primary/secondary
  variants, disabled dimming) instead of returning a bare layout, and
  register a click zone per widget (per option, for `RadioGroup`).
  Covered by a `MacDriver` conformance test driving focus, keyboard and
  mouse activation across all three (`tests/
  macos_standalone_controls_driver.rs`).
- Windows painter for `Button`, `RadioGroup` and `Switch`: `WinBackend::
  draw_button`/`draw_radio_group`/`draw_switch` now paint through the
  shared `native_surface_paint` Direct2D/DirectWrite path (primary/
  secondary variants, disabled dimming), with layout-only twins
  `win_button_layout`/`win_radio_group_layout`/`win_switch_layout` for
  hit-testing. Covered by a `WinDriver` conformance test driving focus,
  keyboard and mouse activation across all three (`tests/
  win_standalone_controls_driver.rs`) and a `win_controls` gallery
  example pairing the existing `ControlsApp`.
- `primitives::layout_metrics::tree_layout_measured` — a non-breaking
  sibling of `tree_layout` taking `&dyn TextMeasure`, which measures
  `TreeStyle::chevron_expanded`/`chevron_collapsed` for real instead of
  estimating a chevron's advance as `line_height * 0.65`. `tree_layout`
  keeps its existing signature and behavior.
- `Dialog::measure_generic_measured` — a non-breaking sibling of
  `measure_generic` taking `&dyn TextMeasure`, which sizes
  `DialogMeasure::button_width` from each `DialogButton::label`'s real
  measured width (floored at `measure_generic`'s flat `char_width * 8.0`
  estimate, so short labels never render narrower than they do today).
  `measure_generic` keeps its existing signature and behavior.
- macOS toast overlay now slides a new toast in from its stack's off-screen
  edge via `Transition`, instead of appearing at full position on its first
  painted frame. Entrance-only: toasts are removed from the overlay (not
  animated out) on dismissal, so there is no exit slide.
- macOS toolbar items now fade their hover highlight in over 120ms via
  `Transition` instead of snapping straight to `theme.hover_bg` on the
  first hovered frame. Scoped to hover only; the pressed/active highlight
  is unchanged.
- `prelude` module now also re-exports `AppShellLayout`, `ScreenLayout`,
  `Surface`, `ListView`, `Form`/`FormField`/`FieldKind`,
  `FormController`/`FormControllerEvent`, `PanelDefinition` and
  `TextDisplayLine`, alongside the primitives it already carried, so a
  README-style hello-world app can build against `quadraui::prelude::*`
  alone. Previously only `TextDisplayLine` of that list was re-exported.
- `Backend::context_menu_border_inset` (default `0.0`; `TuiBackend`
  returns `1.0`) and the provided `Backend::context_menu_viewport` built
  on it — the surface a context menu or dropdown should be laid out in,
  the viewport inset on all four sides by whatever chrome the backend
  paints *outside* the menu's item region. Callers pass it to
  `ContextMenu::layout`/`layout_at` instead of the raw viewport, so an
  edge-anchored menu keeps its border without the rasteriser and
  `hit_test` disagreeing about where the first item sits. Both are
  defaulted, so existing `Backend` implementors are unaffected.
- `quadraui::tui::CONTEXT_MENU_BORDER_INSET` — the TUI box border's width
  in cells, for callers that drive `tui::draw_context_menu` directly
  against a ratatui buffer and so have no `Backend` handle to ask.

### Changed

- `Default` + `#[non_exhaustive]` on eight primitives (`Button`, `ComboBox`,
  `DropZone`, `Float`, `NumberInput`, `RadioGroup`, `ScrollView`, `Switch`):
  each now implements `Default` and is `#[non_exhaustive]`, so a future
  field addition to any of them stops being a breaking change for a
  downstream consumer. **Migration note:** `#[non_exhaustive]` rejects
  every struct-literal form from outside this crate, including a literal
  naming every field with a trailing `..Default::default()` — that
  pattern still fails to compile. The construction patterns that keep
  working are a constructor (e.g. `Button::new(id)`) or
  `Default::default()` followed by direct field assignment (`let mut b =
  Button::default(); b.id = ...;`), since every field stays `pub`.
  `quadraui/tests/downstream_struct_literals.rs` exercises the second
  pattern against all eight types from an external-crate-compiled test,
  and `Button`'s own doc comment carries a `compile_fail,E0639` doctest
  proving the rejected literal actually fails to compile with the
  expected error. `Palette`, `Terminal`, `CommandCenter` and `Completions`
  also gain `Default` here but are **not** `#[non_exhaustive]`: `vimcode`
  builds each of them with exhaustive struct literals today (`Palette`
  has three live call sites; `Terminal`, `CommandCenter` and `Completions`
  one apiece), so marking any of them `#[non_exhaustive]` would break
  that published consumer; they stay plain, the same reason `Tooltip` is
  excluded below. `Scrollbar` keeps its existing `Default` impl but is
  intentionally excluded from `#[non_exhaustive]` because a sealed oracle
  acceptance fixture (`tests/acceptance/ms-11/c0_paint_smoke.rs`)
  constructs it as an exhaustive literal and that file cannot be edited
  by this change. `Tooltip` is intentionally excluded for the same
  published-consumer reason as `Palette`.
- `WidgetId` is now `Copy` and backed by a process-global string interner
  instead of a `pub String` field: constructing one still takes any
  `impl Into<String>` (`WidgetId::new`, `.into()` from `&str`/`String`),
  and `as_str()` still returns the label, now as `&'static str`. Breaking
  only for code that matched the old tuple-struct shape directly
  (`WidgetId(s)` / `widget_id.0`) or relied on `Clone`-not-`Copy`
  semantics; every in-repo call site used `WidgetId::new`/`as_str`/
  `Display`/`From`, which are unchanged, so no widget-ID construction or
  formatting call site needed touching. `Serialize`/`Deserialize` keep
  the plain-string wire form. The 50+ in-repo `.clone()` calls on what is
  now a `Copy` type were mechanically replaced with a plain copy
  (`clippy::clone_on_copy`); none of those sites changed meaning.
- `macos::mac_tree_layout` takes a fourth `font: &CTFont` argument, so it
  can measure chevron glyphs for real (mirrors `mac_form_layout`'s existing
  `font` argument). `Backend::tree_layout` is unchanged — `MacBackend`
  passes its own `chrome_font`. Breaking for direct callers of the
  `quadraui::macos::mac_tree_layout` re-export only; neither published
  consumer (`vimcode`, `coord-tui`) calls it — both reach macOS tree
  layout through `Backend::tree_layout`.
- `ShellConfig`'s px chrome fields are now primary on GUI backends, with
  VS Code's own defaults, instead of deriving from `line_height`:
  `activity_bar_width_px` defaults to `Some(48.0)` (was `None`),
  `title_bar_min_px` (tab bar) defaults to `Some(35.0)` (was `None`), and
  the new `status_bar_height_px` field defaults to `Some(22.0)` with a
  `with_status_bar_height_px` builder to override it. `AppShell::
  compute_layout` only applies these three px overrides when the active
  backend's `line_height` is above `1.0` (a real pixel metric); a cell-grid
  backend (`line_height <= 1.0`, true of `TuiBackend` only) still derives
  every chrome dimension from `line_height` as before, so **TUI layout is
  unaffected**. `Backend::snap_height` is identity on GUI and `.round()` on
  TUI, so GUI chrome no longer snaps to a line-height multiple at all.
  `TreeStyle::row_height` defaults to `Some(22)` (was `None`), matching VS
  Code's tree row pitch independently of font size; TUI ignores this field
  entirely and always renders one row per cell. **Migration note** (for
  `vimcode`, `coord-tui`, `kubeui`): a GUI app that relied on the old
  line-height-derived chrome sizing (activity bar / tab bar / status bar
  width or height, or tree row pitch) must now set the affected
  `ShellConfig`/`TreeStyle` field explicitly — `activity_bar_width_px:
  None`, `title_bar_min_px: None`, `status_bar_height_px: None`, or
  `TreeStyle { row_height: None, .. }` — to restore the previous
  line-height-relative behavior; a default-constructed `ShellConfig` run
  through `quadraui::gtk::run` now measures 48px/35px/22px chrome with no
  app configuration at all. No published consumer constructs
  `ShellConfig`/`TreeStyle` with `#[non_exhaustive]`-breaking exhaustive
  literals that this would reject — both fields were already `pub
  Option<f32>`/`Option<u16>` before this change, so existing explicit
  overrides keep compiling unchanged.

### Fixed

- Editor cursorline/diff/DAP-stopped row backgrounds (GTK, macOS, Win, TUI)
  no longer fill the full viewport width before a vertical scrollbar
  column is painted on top — each rasteriser now narrows the row fill to
  `EditorLayout::text_bounds`, the same bound the text clip already
  respects, so the highlight stops at the scrollbar track instead of
  bleeding under it.
- TUI context menu: the top (and left) border no longer collides with the
  first item's row when the menu is anchored flush against the viewport
  edge (e.g. right-clicking a tab bar rendered at row 0). The fix lives in
  geometry, not the rasteriser: a caller lays the menu out in
  `Backend::context_menu_viewport`, which reserves the chrome cell the
  rasteriser paints outside the item region, so `hit_test` and
  `draw_context_menu` agree on where the first item sits. Every in-tree
  caller (`compose::ContextMenuController`, `compose::MenuSystem`, the
  `submenu_app` example and the `kubeui` shells) goes through it.
- `tui::draw_context_menu` and `tui::draw_context_menu_with_submenus` no
  longer panic (debug) or wrap to `u16::MAX` (release) on a layout whose
  `bounds.x` or `bounds.y` rounds to `0` — a menu laid out in a viewport
  with no room reserved for the border. Such a layout degrades
  cosmetically instead: the edge with no cell to paint on loses its
  border, every item still renders on the row and column its own bounds
  report, and nested levels are laid out in a reserved child viewport so
  their own chrome stays on-screen.
- Win-GUI activity bar text runs are now recorded in surface-absolute
  coordinates (matching GTK's `cr.user_to_device()` adjustment), so
  `WinDriver::find` returns positions in the same coordinate space the
  hit-test path expects — text painted inside a `with_translation`
  scope (e.g. the activity bar's bar-relative rasteriser) no longer
  drifts from its on-screen position when chrome dimensions change.
- `AppShell::layout` now derives its own px-override-suppression and
  rounding rule from `line_height` alone (identity above `1.0`, `.round()`
  at or below it) instead of always rounding, so the hit-test-only path
  agrees with `AppShell::render`/`AppShell::handle` (which pass
  `backend.snap_height`) on the same `area`/`line_height` — paint and
  hit-test no longer drift on a GUI backend.
- `MacBackend::invalidate_rect` now calls AppKit's `setNeedsDisplayInRect:`
  on the recorded rect instead of only bookkeeping it in the shared
  `InvalidationLog`, completing the native partial-repaint wiring this
  type was added for.
- `SidebarSystem`'s tree layout now honors `TreeStyle::row_height`:
  `compute_tree_layout` delegates to the shared
  `layout_metrics::tree_layout` instead of re-deriving row pitch, indent
  and chevron geometry from `line_height` in a hand-inlined copy that had
  drifted from it.
- `tree_row_pitch` now suppresses `TreeStyle::row_height` (a px value) on
  cell-grid backends (TUI, where `line_height` ≤ 1.0), falling back to the
  `line_height`-derived default. Without this guard, the default `Some(22)`
  made each tree row 22 cells tall, breaking click hit-testing on TUI.

- `Scrollbar`'s shared pixel-backend rasteriser (GTK/Win/macOS): thumb
  resting alpha raised from 0.50 to 0.65 (hover 0.70→0.80, drag 0.85→0.90)
  and the thumb now paints as a rounded pill via `surface_fill_rounded_rect`
  instead of a sharp-cornered fill, so a 14px-wide track reads with
  VS-Code-like visual weight instead of as too-translucent/too-narrow.

- `mac_tree_layout` now measures each branch row's chevron glyph
  (`TreeStyle::chevron_expanded`/`chevron_collapsed`) with the real
  `CTFont` via `layout_metrics::tree_layout_measured`, instead of the
  `line_height * 0.65` estimate `layout_metrics::tree_layout` falls back
  to, so a chevron hit region and the label column that follows it line up
  with the glyph the macOS rasteriser actually paints. `MacBackend`'s
  `Backend::tree_layout` and `macos::draw_tree` both route through it with
  the chrome `CTFont`.

- TUI tab bar: a tab with no close button (`TabBar::show_tab_close: false`,
  or a non-closable tab) now reserves and paints one trailing separator
  column (`tui::TAB_SEPARATOR_CHAR`, `│`) between it and the next tab,
  instead of zero inter-tab padding. Previously a bar like Problems/Output/
  Terminal painted as one concatenated run of text with only bold-vs-not
  distinguishing the active tab. `TuiBackend`'s eight tab-bar measurer call
  sites in `backend.rs` now add `tui::TAB_SEPARATOR_COLS` to a tab's
  measured width whenever it has no close-button reservation; tabs with a
  close button, and bracket-framed active tabs, are unaffected.

## [0.1.8] - 2026-10-14

### Added

- `ShellApp::pre_render` hook: called before shell layout reads
  `chrome_line_height`, so apps can synchronise per-frame backend state
  (font metrics, scrollbar widths) before layout runs, eliminating the
  one-frame convergence lag that caused hit-band mismatches.

## [0.1.7] - 2026-10-13
### Added

- Standalone `Button`, `RadioGroup`, and `Switch` primitives
  (`quadraui::primitives::{button, radio_group, switch}`): layout,
  hit-test, keyboard focus/activation, and their events, usable outside
  `Form`/`Dialog`. `Button` ships `ButtonVariant`, `ButtonLayout`,
  `ButtonHit`, `ButtonEvent`; `RadioGroup` ships `RadioOption`,
  `RadioOptionMeasure`, `RadioGroupLayout`, `RadioGroupHit`,
  `RadioGroupEvent`; `Switch` ships `SwitchLayout`, `SwitchHit`,
  `SwitchEvent`. Shared logic only — no backend painter yet, so these
  have no TUI/GTK rasteriser or demo; a headless `TuiDriver`
  conformance test (`tests/standalone_controls_driver.rs`) covers focus
  traversal, keyboard and pointer activation, and events on all three.
  `Form`/`Dialog`'s own field kinds are untouched.
- `ScrollView` primitive (`quadraui::primitives::scroll_view`): generic
  scroll-offset state, wheel/keyboard handling (`handle_wheel`,
  `handle_key`), visible-range clipping math (`visible_range`,
  `is_visible`), and scrollbar geometry (`scrollbar`) for a host that
  scrolls arbitrary child content it lays out itself. Ships
  `ScrollViewEvent`. Offsets are `f32` from the start, so it needs no
  further API change for the planned crate-wide move to continuous
  scroll offsets. Additive only — `List`/`TreeView`/`DataTable` keep
  their own row-indexed scroll state unchanged. Shared logic only — no
  backend painter yet; a headless `TuiDriver` conformance test
  (`tests/scroll_view_driver.rs`) covers wheel/keyboard scroll and
  clipping on arbitrary content.
- GTK rasteriser for `ScrollView`
  (`quadraui::gtk::scroll_view::{paint_clipped, draw_scrollbar_for}`):
  clips child painting to the viewport and draws the scrollbar chrome
  via the existing `native_surface_paint` scrollbar painter. Scroll-
  offset/clipping math stays in `quadraui::primitives::scroll_view` —
  this module only paints. Ships the `gtk_scroll_view` example (wheel
  scroll + scrollbar-thumb drag over a tall row list), covered by a
  `GtkDriver` test (`tests/gtk_example_driver.rs`) asserting both input
  paths clip and scroll the painted content correctly.
- Win-GUI rasteriser for `ScrollView`
  (`quadraui::win::scroll_view::{paint_clipped, draw_scrollbar_for}`):
  same shape as the GTK rasteriser above — clips child painting to the
  viewport via `Backend::paint_surface`'s clip push/pop and draws the
  scrollbar chrome via `Backend::draw_scrollbar`. Scroll-offset/clipping
  math stays in `quadraui::primitives::scroll_view`; this module only
  paints, and adds no new `Backend` trait method. Ships the
  `win_scroll_view` example, reusing the same `ScrollViewDemo`
  `AppLogic` as `gtk_scroll_view`, covered by a `WinDriver` test
  (`tests/win_example_driver.rs`) asserting both wheel scroll and
  scrollbar-thumb drag clip and scroll the painted content correctly.
- `NumberInput` and editable `ComboBox` primitives
  (`quadraui::primitives::{number_input, combo_box}`): `NumberInput`
  covers min/max/step/precision bounds, stepper-button and
  arrow-key/wheel increment, and commit/validation; `ComboBox` covers
  free-text editing with a filtered dropdown (reusing `Completions`'
  placement layout), type-ahead, keyboard navigation, and commit/cancel
  semantics. `NumberInput` ships `NumberInputLayout`, `NumberInputHit`,
  `NumberInputEvent`; `ComboBox` ships `ComboBoxLayout`, `ComboBoxHit`,
  `ComboBoxEvent`. Shared logic only; a headless `TuiDriver` conformance
  test (`tests/number_input_combo_box_driver.rs`) covers validation,
  commit, and cancel for both widgets. `TextInput` is untouched.
- GTK and TUI rasterisers for `NumberInput` and `ComboBox`
  (`quadraui::gtk::{number_input, combo_box}`,
  `quadraui::tui::{number_input, combo_box}`): stepper-button and
  mouse-wheel chrome for `NumberInput`, dropdown and type-ahead
  highlight chrome for `ComboBox`, via two new required `Backend`
  methods (`draw_number_input`, `draw_combo_box`, no default body per
  rule 7) implemented by every backend. The GTK rasterisers delegate to
  shared `native_surface_paint::paint` functions added to
  `quadraui::primitives::{number_input, combo_box}`; the TUI rasterisers
  mirror the same fill/stroke/text layering directly on the `ratatui`
  buffer — layout and validation/commit/cancel logic is unchanged and
  stays backend-generic. Covered by `GtkDriver` tests in each new GTK
  module (stepper click/wheel increment for `NumberInput`; type-ahead
  filter, keyboard navigation, commit, cancel, and dropdown-item click
  for `ComboBox`) and by TUI paint/click round-trip tests plus two new
  `tests/conformance/c0.rs` cases. The gallery demo is deferred to the
  `ComboBox`/`NumberInput` gallery-page issue.
- Windows rasteriser for `NumberInput` and `ComboBox`
  (`quadraui::win::{number_input, combo_box}`): same shape as the GTK
  rasterisers above — `Backend::draw_number_input` and
  `Backend::draw_combo_box` delegate entirely to the shared
  `native_surface_paint::paint` functions in
  `quadraui::primitives::{number_input, combo_box}`, so these modules
  carry no production code of their own. Layout and
  validation/commit/cancel logic is unchanged and stays backend-generic.
  Covered by `WinDriver` tests in each new module (stepper click/wheel
  increment for `NumberInput`; type-ahead filter, keyboard navigation,
  commit, cancel, and dropdown-item click for `ComboBox`). The gallery
  demo is deferred to the `ComboBox`/`NumberInput` gallery-page issue.

### Fixed

- `MacBackend::draw_tree`, `draw_list`, `tree_layout`, `tree_vscrollbar`,
  `list_layout`, and `list_vscrollbar` now use `chrome_line_height` instead
  of `current_line_height` — the same class of fix as the MSV metric
  correction in 7dfbad5e. When the editor font and system-UI font produce
  different line heights (e.g. CI default SF Pro 11pt vs Menlo 14pt), the
  mismatch made painted row bounds diverge from hit-test bands, causing
  `sweep_hit_band_integrity` failures in downstream tree tests.

## [0.1.6] - 2026-10-12
### Fixed

- `ShellAdapter::handle` now passes `chrome_line_height()` to
  `AppShell::layout`, matching `AppShell::render` which already uses it
  since #1517 — fixes a one-frame sidebar layout shift that broke
  explorer hit-band tests (the event routing computed a different
  sidebar rect than what was painted).
- `MacBackend::msv_metrics` now uses `chrome_line_height` instead of
  `current_line_height`, consistent with `msv_layout` and
  `draw_multi_section_view` (both already use it since 7dfbad5e).

## [0.1.5] - 2026-10-12
### Added

- `ShellConfig::status_bar_under_main_column` field and
  `ShellConfig::with_status_bar_under_main_column()` builder, threaded
  through `build_shell_adapter()` — lets ShellConfig-based consumers
  opt into the full-height activity bar layout without reaching past
  `AppShell`'s private fields (refs #1497).
- `Backend::chrome_line_height()` — line height of the chrome / UI font,
  defaulting to `line_height()` so TUI and single-font backends work
  unchanged. `MacBackend` overrides it to return the system UI font's
  line height. GTK and Win backends fall through to the default for now
  (issue #1483).

### Fixed

- Tab strip, app shell, sidebar, menus, bottom panel, help overlay,
  and context menu now size against `chrome_line_height()` instead of
  `line_height()`, matching VS Code's tab row height on macOS where the
  chrome and editor fonts have different metrics (issue #1483).
- MacBackend `draw_multi_section_view` and `msv_layout` now use
  `chrome_line_height` / `chrome_char_width` instead of the editor font
  metrics, fixing paint-vs-hit misalignment in the explorer sidebar
  (conformance regression from #1483 / #1518).

## [0.1.5] - 2026-10-12
### Added

- `CaretBlinkState` (issue #1460) — backend-neutral software caret-blink
  state machine: a `visible`/`paused_until` toggle driven entirely by
  caller-supplied `Instant`s, with `on_activity` to hold the caret solid
  while typing and `next_wake_delay` for a backend that schedules its next
  wake via `Backend::request_frame_in` instead of a raw repeating timer.
  This is the seam half of GTK/Win caret blink: it extracts the timer-free
  logic already proven by `macos::caret_blink`'s `NSTimer`-driven
  implementation so a GTK or Win backend can drive the same convention
  through its own native timer mechanism in a follow-up, per-backend issue.
  TUI is unaffected — it relies on the terminal's own hardware cursor
  blink, not a software state machine.
- `AppShell::with_status_bar_under_main_column(self) -> Self` (issue #1497) —
  opt-in layout mode where the activity bar and sidebar run the full height
  of the area below the title bar, and the status bar + command line are
  carved from the main column's x/width only, still flush against the
  bottom edge, instead of spanning the full window width. Off by default,
  which keeps the original full-width carve byte-identical to before this
  method existed.

### Fixed

- File-picker / palette overlay now paints an opaque background fill
  covering its full rectangular bounds before drawing the rounded-rect
  silhouette (issue #1509). Previously the rounded fill left the four
  corner triangles between each arc and the clipping rectangle unpainted,
  allowing content rendered earlier in the same frame (e.g. sidebar tree
  chevrons) to bleed through. Affects all pixel backends (macOS, GTK,
  Win) that share `native_surface_paint::paint`.
- `TreeView::vscrollbar`'s track is now a fixed 10px wide on pixel backends
  (GTK, macOS, Win), independent of the tree's row pitch, matching VS Code's
  standard list/tree scrollbar width (issue #1495). It previously reused
  `row_height` as both the track width and the minimum thumb length, so a
  pixel backend's ≈20px row pitch produced a ≈20px-wide scrollbar track
  instead of 10px. `TreeView::vscrollbar` now takes an explicit
  `track_width` parameter (still a separate `row_height` for the minimum
  thumb length); every pixel backend's `Backend::tree_vscrollbar` passes
  the new `layout_metrics::pixel::TREE_VSCROLLBAR_WIDTH` constant. TUI is
  unaffected — its track stays one cell wide.

### Fixed

- macOS Explorer header toolbar icons are now vertically centred in the
  sidebar header band instead of being placed low and clipped (issue #1494).
- macOS editor vertical scrollbar now renders at the configured width
  (14px) instead of collapsing to a 1px column at the window edge
  (issue #1496).
- macOS title-bar command centre now reads like VS Code's rather than a
  high-contrast form control (issue #1482): the search box is a rounded
  rect with a low-alpha tint of `Theme::separator` and a thin, low-alpha
  border of the same colour (instead of a full-opacity hard-edged
  rectangle outline), a small dim codicon magnifier sits ahead of the
  label, and the back/forward glyphs are codicon chevrons instead of
  full-weight Unicode triangles. `macos::command_center::mac_command_center_layout`
  measures the magnifier and its trailing pad as part of the search box's
  width, so a label long enough to beat the 280px minimum no longer paints
  past the box's right edge; the whole strip stays centred in its bounds.
  Other backends are unaffected — GTK, TUI and Win keep their own styling.
- macOS editor tab labels are now vertically centred against the chrome
  font's own line height instead of the editor font's (issue #1483).
  `MacBackend::draw_tab_bar_icons`/`draw_tab_bar_icons_layout` paint tab
  labels through `chrome_font` but centred them using
  `current_line_height` (the editor metric), so a tab bar whose chrome
  font differs in size from the editor font centred its label against a
  line height that didn't describe the font actually painting it. Both
  methods now use `chrome_line_height`. Other backends are unaffected.
- macOS active-tab chip background now fully encloses the tab label
  (issue #1474). The rounded chip's top/bottom inset was a fixed
  constant, so when the row height was tight (e.g. reusing the editor
  line height), the chip was shorter than the label's own line height
  and descenders or ascenders painted outside the chip. The inset now
  shrinks adaptively so the chip is always at least as tall as the
  label. Other backends are unaffected.

## [0.1.4] - 2026-10-11

### Added

- `Backend::tree_paints_own_scrollbar() -> bool` (issue #1476) — a provided
  (default `false`) trait method a tree-hosting consumer (e.g.
  `compose::TreeController`) calls to decide whether it must still reserve a
  column and paint a scrollbar itself, or whether the backend's `draw_tree`
  already paints an overlay scrollbar over the tree's own content. GTK,
  macOS and Win override it to `true`; TUI keeps the default `false`.
- `FlexLayout::without_rounding(self) -> Self` (issue #1428) — opts a
  `FlexLayout` out of its default pixel-snapping so a caller can compare
  raw `taffy` output bit-for-bit against a hand-rolled layout in tests.
  `AppShell`'s chrome-band carve, `Form`'s field stacking, and `Toolbar`'s
  item packing now route their 1D position arithmetic through
  `crate::flex::pack_1d` when the `layout` feature is enabled, falling
  back to the original hand-rolled arithmetic when it isn't; both paths
  are verified byte-identical by each primitive's own exact-value tests
  plus three `TuiDriver` end-to-end tests, all run under both
  configurations. `layout` stays its own opt-in feature (not
  bundled into `tui`/`gtk`/`win`/`macos`, per this crate's "no feature
  pulls in another opt-in feature" policy) — see its doc comment in
  `quadraui/Cargo.toml` for how to enable it alongside a backend feature.

### Changed

- macOS idiom pass (issue #1383): the menu bar installs the native
  `NSMenu` whenever the effective menu style resolves to `Native` (the macOS
  default), falling back to the in-window painted strip only after
  `set_menu_style(MenuStyle::Custom)`; the painted strip no longer draws
  Alt-mnemonic underlines on macOS; the active tab paints as an inset,
  rounded chip matching GTK's instead of an edge-to-edge fill.

### Fixed

- `compose::TreeController` no longer double-paints the tree's vertical
  scrollbar on GTK, macOS and Win (issue #1476): it previously always
  reserved a column and called `Backend::draw_scrollbar` even on backends
  whose `draw_tree` already paints an overlay scrollbar, producing two
  scrollbars (one of them an extra-wide reserved column) beside the tree.
  It now checks the new `Backend::tree_paints_own_scrollbar()` and, when
  `true`, paints nothing itself — the existing `Backend::tree_vscrollbar`
  geometry is still used for hit-testing and dragging. TUI's behavior is
  unchanged.
- Over-long tree row labels on GTK, macOS and Win are truncated with a
  trailing `…` (keeping the badge reserve) instead of being hard-clipped
  mid-glyph, matching TUI (issue #1475).
- macOS `SidebarPanel` header toolbar rows are sized off the chrome font's
  line height rather than the editor's, so header icons are no longer
  clipped at the top when the chrome font is taller (issue #1470).

## [0.1.3] - 2026-10-10

### Added

- Bundled Microsoft's codicon icon font (CC-BY-4.0; license text ships at
  `quadraui/assets/CODICON_LICENSE`) and self-register it on every GUI
  backend with no app configuration required (issue #1377). Tree
  expand/collapse chevrons, tab dirty/close marks, the context-menu
  submenu arrow, and (GTK) data-table sort arrows now paint as codicon
  glyphs on GTK, macOS and Windows instead of plain text characters; TUI
  output is unchanged.
- `Backend::set_editor_v_scrollbar_width(Option<f32>)` (issue #1411) — a
  provided (default no-op) trait method a GUI host calls once to size the
  editor's vertical scrollbar column in pixels, e.g. `Some(14.0)` to match
  VS Code's fixed 14px editor scrollbar independent of font size. Honoured
  by the GTK, macOS and Win backends in `draw_editor` and in
  `Backend::editor_layout` (so hit-testing agrees with the paint); TUI
  keeps its one-cell column. `Backend::editor_v_scrollbar_width()` reads
  it back. `None` (the default) keeps the existing one-`char_width`
  column.
- `Editor::layout_with_options_and_v_scrollbar_w(viewport, cell_width,
  line_height, options, v_scrollbar_w)` — the layout behind the above:
  `Some(px)` sizes `v_scrollbar_bounds` (and the text-area narrowing it
  causes) independently of `cell_width`. `Editor::layout_with_options` is
  unchanged and delegates with `None`. Purely additive:
  `EditorPaintOptions` is untouched.
- `Style` grows five new tokens (issue #1378): `padding`, `corner_radius`,
  `border_width`, `shadow_elevation` (`0..=3`), `control_height`, each with
  its own `with_*` builder and a default chosen to match VS Code's own
  chrome metrics. `PaintSurface` grows `surface_stroke_rounded_rect`
  (required; implemented on GTK/macOS/Win), `surface_draw_shadow` and
  `surface_draw_path` (both defaulted, composed out of existing verbs) plus
  the new `PathVerb` enum. `Toast`, `Tooltip` (its `Full`-border chrome),
  `ContextMenu`, `Palette` and `Dialog` now paint a rounded, bordered,
  shadowed box on every GUI backend instead of a square, borderless (for
  `ContextMenu`) or unshadowed one; `ProgressBar`'s track/fill paint with
  `corner_radius`. TUI is unchanged. See
  `quadraui/docs/decisions/DECISIONS.md` D-020 for the full design.

### Changed

- `GtkBackend`/`MacBackend`/`WinBackend` now default `nerd_fonts_enabled`
  to `true` (issue #1377) — the bundled codicon font removes the
  "Nerd Font not installed" risk that kept every backend defaulting to
  `false`, so an app's own `Icon::glyph` paints with no
  `Backend::set_nerd_fonts` call. TUI's default is unchanged (`false`).
  An app that needs the old default can call `set_nerd_fonts(false)`
  itself.

### Fixed

- **macOS, GTK, and Win native: editor body text was top-anchored in its
  row instead of centred** (issue #1412). A host sets the editor's row
  pitch (`line_height`) independently of the font's own natural
  ascent/descent, and each backend positioned text glyphs straight at a
  row's raw top edge: on macOS the gutter number centred itself but the
  body text and block-cursor glyph repaint did not, putting them on
  different baselines; on Win the gutter number centred itself
  per-glyph while body text and the block-cursor glyph repaint stayed
  top-anchored; on GTK every text paint (gutter, body, ghost
  continuation, the after-cursor AI ghost suggestion, inline annotation,
  the code-action lightbulb) was top-anchored. All three backends now
  derive one `text_v_offset` from the font's natural line height vs. the
  host-set row pitch and add it
  to every text (not row-fill) paint in a row, so gutter and body share
  a baseline and rows read centred like VS Code. Row-sized fills
  (cursor rect, selection, cursorline, diagnostic/spell underlines) are
  unaffected — they stay anchored to the full row, matching VS Code.
- **macOS native: the editor painted no vertical scrollbar at all**
  (issue #1411), even when the buffer overflowed the viewport and VS
  Code showed a 14px one on the same screen. `Editor::layout` already
  reserved the column (`v_scrollbar_bounds`), but no macOS rasteriser
  call ever filled it in. `macos::editor::draw_editor` now paints it
  through the same shared scrollbar paint GTK already uses, narrowing
  the text clip to match so no glyph paints under the reserved column.
  The Win backend's `draw_editor` likewise now paints the column through
  `Backend::draw_scrollbar`.
- **macOS native: editor text looked heavy and blocky next to VS Code**
  (issue #1405). The "Lines + gutter" paint loop drew every line's
  `raw_text` once in the default foreground colour, then re-drew each
  `line.spans` slice *on top of it* in its own colour — Core Text
  anti-aliases glyph edges, and compositing the same glyph twice turns
  edge alpha `a` into `1-(1-a)²`, saturating soft edges and making every
  stroke look thicker and stair-stepped. The line is now painted as
  contiguous, non-overlapping runs (default-coloured gaps + each span's
  own colour), so every glyph is painted exactly once — matching GTK
  (single Pango layout + `AttrList`) and Windows (coalesced
  non-overlapping `DrawText` runs), which never had this bug.

## [0.1.2] - 2026-10-09

### Fixed

- **GTK on macOS: Nerd Font icons rendered as tofu boxes** with their hex
  codes (issue #1367). `register_font_from_memory` registered app fonts
  only with Fontconfig, but GTK4 on macOS uses Pango's Core Text font
  map; fonts are now also registered with Core Text there.
- **TUI in macOS Terminal.app: runs of dimmed text** after every
  underline-coloured span (issue #1366). Terminal.app misparses
  crossterm's semicolon-form SGR 58 like ConPTY does (trailing `2` →
  faint); underline colour is now stripped when
  `TERM_PROGRAM=Apple_Terminal`. iTerm2 keeps coloured underlines.
- Published-crate hygiene: internal-only docs are excluded from the
  package, and `docs/decisions/` ships (issue #1351).

### Added

- A `# Examples` doctest on every public primitive, with a lint ratchet
  (issue #1352), and `examples/hello.rs` rewritten on the canonical
  `ShellApp` path (issue #1342).

### Changed

- `rust-version` in `quadraui/Cargo.toml` lowered from 1.97.1 (which only
  matched `rust-toolchain.toml`'s CI pin, for no technical reason) to
  1.92.0 — the real floor, held up by the `gtk` feature's glib-rs 0.22 /
  gtk4 0.11 dependency family. `ci.yml`'s new `msrv` job builds every
  backend feature, plus a zero-feature leg, at exactly that version on
  every PR.

## [0.1.1] - 2026-10-08

### Fixed

- **macOS native: Nerd Font icon glyphs painted as Apple's `?` placeholder**
  for some codepoints (e.g. Explorer, Source Control, Run & Debug) even
  though the registered icon font contains them (issue #1337, #1329). The
  Core Text cascade list now pins the registered font's own descriptor
  instead of looking the family up by name, which a different installed
  font could win. Confirmed on a real macOS 26 screen.
- **Windows native: the editor minimap painted as a dark, illegible strip**
  (issue #1354). `Characters`-mode rows were shaped with the editor-size
  DirectWrite format and clipped to a 2–4 DIP row. They now use a
  same-family format at `minimap_font_px`, cached by rounded size, falling
  back to column blocks below the legibility pitch. Confirmed on a real
  Windows desktop.
- `src/lib.rs`'s `## Status` section (docs.rs's front page) still said
  "prepared for its first publish to crates.io but not yet published"
  and claimed most Windows rasterisers were `todo!()` stubs, both wrong
  since v0.1.0 shipped (issue #1355). Note this only reaches docs.rs on
  the *next* published release, 0.1.1 — docs.rs renders whatever
  `src/lib.rs` looked like at the version it built, not `develop`'s tip.

## [0.1.0] - 2026-10-07

First tagged release, and the first published to crates.io.

### Added

- `Backend::draw_rich_text_popup_with_font_role` (issue #1322) — lets a
  consumer paint one `RichTextPopup` instance in
  `FontRole::Editor` (the editor's own monospace font/metrics) instead
  of the chrome (UI) font `Backend::draw_rich_text_popup` always uses,
  for editor-content hovers (code, signatures, diagnostics) where link
  hit-testing needs to match the glyphs actually painted
  (`vimcode#220`/`vimcode#504`'s supply side). Added as a new trait
  method with a default body delegating to `draw_rich_text_popup`
  (i.e. `FontRole::Chrome`, today's behaviour unchanged) rather than a
  new field on `RichTextPopup` itself — mirrors
  `Backend::draw_tooltip_with_chrome`'s `TooltipChrome` precedent, so
  no downstream consumer's exhaustive `RichTextPopup { .. }` literal
  breaks. GTK, macOS and Win-GUI all override it and honour
  `FontRole::Editor` with real per-backend ink/metrics tests; TUI keeps
  the default (one font per cell). `examples/common/markdown_demo.rs`
  gains an `f` key toggling between both roles, covered by a
  `TuiDriver` round-trip test.
- `Float { id, anchor, focusable, border, bg }` (issue #1321) — an
  anchored overlay surface above the main layout, the supply-side
  primitive `vimcode#1804` ("Extension UI Phase 3: overlays/floats for
  Lua extensions") needs so vimcode never builds floats itself.
  Positioned with the existing `Anchor` (`crate::layout`, now
  `Serialize`/`Deserialize` itself so a plugin-declared float survives
  a JSON round-trip), stacked via the existing `ModalStack` — which
  gains `push_focusable`/`top_focusable` (issue #1321) to carry and
  read back the "a hint popup must not steal keys; an interactive float
  must" distinction per entry, while `push` keeps its old
  focusable-by-default behaviour unchanged. `Float` is pure chrome
  (background fill + optional border), same contract as `Panel` — the
  host paints its own content into `FloatLayout::content_bounds`.
  Ships on TUI, GTK, macOS, and Win (`Backend::draw_float`, no default
  per rule 7; GTK/macOS/Win share one `PaintSurface`-routed
  implementation with zero backend-specific policy, same pattern as
  `Canvas`/`Panel`), with a `tui_float`/`gtk_float` demo and the
  `tui_float` demo's `TuiDriver` black-box tests.
- New optional `layout` feature and `quadraui::flex` module (issue #1103)
  — a flex/grid layout engine over [Taffy](https://github.com/DioxusLabs/taffy),
  for the app-level `Rect` arithmetic (`AppLogic::render` stacking/tiling
  panels by hand) every consumer previously wrote itself. Unit-agnostic —
  plain `f32` in, plain `f32` out, same as `event::Rect` — so it pairs with
  any backend feature, or none. `FlexLayout::add_leaf`/`add_container`
  build a tree of re-exported `taffy::Style`s; `FlexLayout::compute`
  returns a `NodeId` → `Rect` map in the same ABSOLUTE coordinate
  convention `crate::layout` already documents. No existing primitive's
  own `layout()` changes — see `src/flex.rs`'s module doc for the "what
  this is not" scope note.
- `TuiBackend::input_gone()` (issue #1295) — `pub`, read by a host embedding
  `TuiRunner` directly via `step`/`pump` to tell "the app chose to exit"
  apart from "its pty's input fd disappeared out from under it." Latched by
  the new dead-pty busy-loop guard described under `### Fixed` below; see
  that entry for the behavior it exposes.
- `Canvas { id, ops: Vec<DrawOp> }` (issue #1102) — the app-defined
  drawing escape hatch the framework audit's "closed widget catalogue"
  finding asked for. `DrawOp` covers rect, rounded rect, line, path,
  text run, image, and push/pop clip; GTK/macOS/Win paint it through the
  existing public `PaintSurface` seam (`Backend::paint_surface`, #1101)
  with no backend-specific policy at all. TUI's story is **degrade**,
  not `Unsupported` (issue #1097/D-014): shape ops rasterise into the
  same sub-cell braille dot grid `Chart`'s line charts already use;
  `TextRun`/`Image` snap to the nearest whole cell; `PushClip`/`PopClip`
  quantise outward to whole cells — see `primitives::canvas`'s module
  doc for the full per-op degrade table and the TUI rasteriser's own doc
  for its documented shapes-under-text z-order caveat. `Backend::canvas_layout`
  is a defaulted, backend-independent pure function of `rect` alone
  (`tests/conformance/caps.rs`'s `ACCEPTED_DEFAULTS`); `Backend::draw_canvas`
  has no default, per rule 7.
- `TextInput::new`/`with_*`, `Toolbar::new`/`with_*`, `Editor::new`/`with_*`,
  and a `Default` impl for all three (issue #1108, phase 1 of #1251) — every
  field a consumer previously had to set via an exhaustive struct literal
  (`tests/downstream_struct_literals.rs`'s guards) now has a chainable
  builder too, so `vimcode`/`coord-tui` can migrate off literal construction
  before the attribute below starts actually enforcing it. New
  off-by-default `strict-descriptors` feature: applies `#[non_exhaustive]`
  to these three descriptors via `cfg_attr`, purely so a consumer can prove
  its own migration is complete by building with the feature on — it
  changes nothing for anyone who doesn't opt in, and `tests/downstream_struct_literals.rs`'s
  literal-construction guards keep passing under the default feature set.
  #1251 is the follow-up that makes the attribute unconditional (the actual
  breaking change) once both consumers have migrated.
- `Backend::draw_status_bar_interactive_scaled` (issue #1045 item 2) — a
  per-call chrome-font-size override for one `StatusBar` paint, without
  perturbing the ambient `set_ui_font` state every other status bar (or
  chrome primitive) draws in the same frame. `font_scale` multiplies the
  backend's current UI font's point size for this call only; `1.0`
  behaves identically to `draw_status_bar_interactive`. Real per-call
  scaling ships on GTK (Pango `FontDescription` size swap) and macOS
  (`CTFont::clone_with_font_size`); the trait default (ignore `font_scale`,
  forward unscaled) covers TUI's fixed-cell grid and Win-GUI's existing
  status-bar font gap (tracked separately, unchanged by this issue).
- `ShellConfig::with_title_bar_min_px` / `AppShell::with_title_bar_min_px`
  (issue #1045 item 3) — a fixed-pixel floor under the title bar's
  line-height-derived height, mirroring `with_activity_bar_width_px`'s
  pattern (#657) but as a floor rather than a hard override: the resolved
  height is `max(title_bar_height_lh * line_height, title_bar_min_px)`, so
  the band keeps scaling with the editor font above the floor and only
  stops shrinking once a user-set font size would otherwise take it
  below some real platform constraint (e.g. macOS's traffic-light
  cluster height).
- `primitives::toast::{Toast, ToastOverlay, ToastButton}` (issue #1185) —
  the VS Code-style actionable-notification shapes that supersede
  `ToastItem` / `ToastStack` / `ToastAction`. A `Toast` carries an ordered
  `actions: Vec<ToastButton>` (zero or more, one of which may set
  `ToastButton::primary` for accent styling) instead of at most one
  `Option<ToastAction>`; a `ToastOverlay` adds `focus: Option<ToastFocus>`.
  Every backend rasteriser now wraps title/body across the box's full
  width and lays the actions out on their own row at the bottom-right
  (never inline with the title), with the dismiss `×` alone near the
  top-right. `Backend::draw_toast_overlay` is the new entry point.
  **The old names keep working** — see *Deprecated* below.
- `compose::ToastStackController` (issue #1185) — VS Code-style keyboard
  focus for the non-modal toast overlay: Tab/Shift+Tab/Left/Right
  cycle a focused toast's buttons (dismiss `×` included), Up/Down move
  between toasts, Enter activates the focused button, Escape dismisses the
  focused toast and returns focus to the app. Follows
  `MessageDialogController`'s pattern but never owns or blocks input on the
  stack — the app decides when to give it focus (e.g. its own "focus
  notifications" command) and attaches `ToastStackController::focus()` to
  the new `ToastOverlay::focus` field before painting so every backend draws
  a `theme.link_fg` ring around the focused control. `examples/tui_toast_actions.rs`
  / `examples/gtk_toast_actions.rs` (paired with `examples/common/toast_actions_app.rs`)
  demonstrate a two-action toast driven by both keyboard and mouse, with a
  `TuiDriver` black-box test in `tests/tui_example_driver.rs`.
- `Backend::default_fonts() -> PlatformFontDefaults` (issue #1156) — each
  backend's platform-native font defaults for the editor and UI (chrome)
  roles (`Menlo 12` / system-UI 13pt on macOS, `Consolas 14` / `Segoe UI`
  13pt on Windows, `Monospace 14` / `Sans` 13pt on GTK, an all-sentinel
  empty-family/`0.0`-size value on TUI, matching its no-op
  `set_editor_font`/`set_ui_font`), so a consumer can seed its own font
  settings from the running platform's convention instead of hardcoding
  one OS's defaults everywhere and branching on `cfg!(target_os)` to fix
  it up. `default_fonts()` always reports the static platform default,
  unaffected by any prior `set_editor_font`/`set_ui_font` call, so a
  consumer can compare its own setting against it to tell "still the
  platform default" from "user override" across a future backend change.
  New required `Backend` trait method with no default body (rule 7: safe
  because `Backend` is sealed, so this cannot break either downstream
  consumer) — all six in-tree `impl Backend` blocks (Tui, Gtk, Mac, Win,
  `RecordingBackend`, both `MockBackend` test doubles) implement it.
- `SidebarPanelChrome::Search { .. }` and `SidebarPanelChrome::StatusBars(Vec<StatusBar>)`
  (issue #1061) — two chrome shapes `draw_settings_chrome` couldn't
  express: a search-only row with no header above it (vimcode's
  Extensions sidebar, whose title now comes from `AppShell`'s own
  sidebar-header row since vimcode#1343 — reusing `draw_settings_chrome`
  would repaint the double-header bug #1256, since its row 0 is
  unconditionally header-styled), and one row per `StatusBar` (vimcode's
  Debug sidebar: a title bar + a Run/Stop action bar) painted via
  `Backend::draw_status_bar_interactive`, with every bar's hit regions
  translated into panel-space and surfaced on the new
  `SidebarPanelBodyLayout::status_bar_hit_regions` field so a host
  routes clicks against the same geometry it painted. `layout()`
  reserves the matching row count for both; `render()`/`render_with()`
  paint them in the existing background → chrome → body order.

  **Breaking, both admitted up front.** `SidebarPanelChrome` is now
  `#[non_exhaustive]` — adding these variants breaks any downstream
  exhaustive `match` with no wildcard arm regardless of the attribute
  (vimcode's `render::paint_sidebar_panel_chrome` has exactly such a
  match, confirmed against `origin/develop`), so marking it
  `#[non_exhaustive]` in the same breaking PR is rule 8's preferred
  shape so the *next* addition is additive instead. `SidebarPanelBodyLayout`
  also loses `Copy` (the new `status_bar_hit_regions: Vec<(Rect,
  StatusBarHit)>` field isn't `Copy`) while gaining that field — see
  `## Downstream impact` in the PR body for both consumer call sites
  that need to move.
- `Icon::color: Option<Color>` + `Icon::with_color(..)` builder (issue
  #1057) — a tree row's icon can now carry an identity colour, matching
  `TabIcon::color`'s tab-bar behaviour (#620). `None` (the default from
  `Icon::new`/`From<&str>`/`From<String>`) paints byte-identical to
  pre-#1057 rendering; `Some` is honoured by every backend's `TreeView`
  rasteriser (`tui::tree::draw_tree`, `gtk::tree::draw_tree`,
  `macos::tree::draw_tree`, `win::tree::draw_tree`), painting both the
  Nerd Font glyph and its ASCII fallback in that colour. New field on a
  public struct, so technically rule-8 territory — chosen over a new
  `TreeRow.icon_color` field (would break ~21 `TreeRow { .. }` literals
  in vimcode alone) and over a `TabIcon`-style sidecar (awkward for a
  tree controller). No consumer hits: `grep -rn 'Icon {' ~/src/coord-tui/src
  ~/src/vimcode/src` returns nothing — both consumers build `Icon` only via
  `Icon::new`/`From`, never an exhaustive struct literal.
- `PlatformServices::secret_store()` + `SecretStore` trait (issue #958,
  `ELECTRON_PARITY_AUDIT.md` §1.2 G16, ranked #9b) — get/set/delete access
  to the OS credential store (macOS Keychain, Windows Credential Manager,
  Linux Secret Service over D-Bus), keyed by `service` + `account`,
  backed by the cross-platform `keyring` crate. Unlike every other
  capability in the audit, this one is backend-independent: the same
  default body serves `tui`/`gtk`/`macos`/`win` with no per-backend
  override, and needs no window, display server, or desktop session — so
  it is **full support on TUI**, not a degrade. `get` returns `Ok(None)`
  for an entry that was never set (the same "nothing here, not a
  failure" idiom `Clipboard::read_text` already uses); `delete` on a
  nonexistent entry is a reported `Err`, matching
  `PlatformServices::move_to_trash`'s identical stance for a nonexistent
  path. Pulled in by the same four features (`tui`/`gtk`/`macos`/`win`)
  that already pull in `trash`; a build with none of them enabled gets a
  `SecretStore` whose every method honestly returns
  `BackendError::Unsupported` instead of failing to compile.
- `gtk::draw_editor` now paints both editor scrollbars itself, the way
  `tui::editor::draw_editor` already does (issue #968) — it used to defer
  to a host path (vimcode's `draw_window_scrollbars`) that vimcode#731
  deleted, so the capability had fallen through the gap between the two
  repos. The content clip is narrowed by the reserved column *before*
  painting text (mirroring TUI's `viewport_cols` narrowing), rather than
  letting the scrollbar's translucent track paint over glyphs. New
  `EditorPaintOptions` (currently just `suppress_v_scrollbar`, for a host
  running a `Minimap` in scrollbar mode, vimcode#723) plus
  `Editor::layout_with_options` / `gtk::draw_editor_with_options` are
  additive alongside the unchanged `Editor::layout` / `gtk::draw_editor` —
  deliberately *not* a new field on `Editor` itself, since both known
  consumers build it with an exhaustive struct literal (see
  `quadraui/tests/downstream_struct_literals.rs`'s new
  `editor_exhaustive_struct_literal_still_compiles`).
- `Backend::register_font_from_memory` + `Backend::set_nerd_font_fallback`
  (issue #929) — macOS and Win-GUI had no way to resolve Nerd-Font (or
  other PUA-codepoint) icon glyphs at all: unlike GTK, which cascades to
  a system-installed `Symbols Nerd Font` automatically
  (`crate::gtk::NERD_FONT_FALLBACK_FAMILY`), a `CTFont`/`IDWriteTextFormat`
  resolves every character against exactly one family, so an icon
  codepoint that family doesn't cover painted as a last-resort tofu box
  on both backends. `register_font_from_memory` hands the backend raw
  TTF/OTF bytes (e.g. an `include_bytes!`-embedded subset) to register
  with the platform font manager for the process lifetime — no
  filesystem write, no `fc-cache` — and returns the family name(s) it
  registered under; `set_nerd_font_fallback` names the family every
  subsequent `draw_*` call should consult for characters the primary
  font can't cover. Both default to a no-op (`None`/nothing) so every
  existing backend impl keeps compiling unchanged (rule 7).

  **Per backend:** macOS registers via `CTFontManagerRegisterGraphicsFont`
  and applies the fallback via a `kCTFontCascadeListAttribute` cascade
  list (`CTFontCreateCopyWithAttributes`) on the shared `current_font`,
  re-applied automatically regardless of whether `set_current_font` or
  `set_nerd_font_fallback` is called first. Win-GUI registers via
  `IDWriteFactory5::CreateInMemoryFontFileLoader` into a private
  `IDWriteFontCollection1` and builds a `IDWriteFontFallback` (via
  `IDWriteFontFallbackBuilder`, layered on top of — not replacing — the
  system's own fallback chain) applied to both `IDWriteTextFormat`s at
  the next `attach_surface`/`attach_headless`. GTK overrides
  `set_nerd_font_fallback` too, replacing the hardcoded
  `NERD_FONT_FALLBACK_FAMILY` constant with a process-wide settable
  value, so an app that targets this portable API gets the same effect
  on every backend rather than needing a GTK-specific escape hatch;
  `register_font_from_memory` stays a no-op there since fontconfig
  already resolves a system-installed Nerd Font. TUI takes both
  defaults — a fixed-cell backend has no font concept.

  New `BackendCaps::app_font_registration` field (declared by GTK,
  macOS, and Win-GUI; not TUI) lets a caller check either capability is
  wired before relying on it.
- `ToolbarIcons` + `Backend::nerd_fonts_enabled()` (issue #913) — a
  Nerd-Font glyph + ASCII fallback path for `ToolbarButton::Action`
  icons, which previously had none: `icon` is a single `Option<String>`,
  so a bar built with a Nerd glyph painted mojibake on a terminal
  without the font and a bar built with ASCII never showed the glyph on
  one with it. Hosts register `Icon` pairs by button id in a
  `ToolbarIcons` table and call `ToolbarIcons::apply(&bar, nerd)` to bake
  the resolved half into the `Toolbar` they hand to any existing
  `Backend::draw_toolbar*` / `SidebarPanel` / `FieldKind::Toolbar` /
  `Dialog` path; `Backend::nerd_fonts_enabled()` reads back whatever the
  host last gave `set_nerd_fonts`, so the flag doesn't have to be
  mirrored app-side. Because resolution happens *before* layout, the
  measured and painted widths of a wide glyph cannot disagree.

  **A side table, not a `Toolbar` field, deliberately.** Both consumers
  build `Toolbar` with exhaustive struct literals (four sites in
  `coord-tui`, two in `vimcode`), so a new field breaks them with
  `E0063` and `#[non_exhaustive]` breaks them with `E0639` — this change
  is non-breaking for every existing call site, and the new
  `Toolbar` cases in `quadraui/tests/downstream_struct_literals.rs`
  fail this repo's CI if a future change re-breaks that literal. Same
  escape hatch `TextEditor` uses for `TextInput` (issue #833).

  Also fixes the `cell_measure()` test helper in
  `primitives::toolbar`'s own suite, which measured icon/label/hint
  width with `chars().count()` — undercounting every East-Asian-Wide
  glyph by half a cell and diverging from the real
  `tui::toolbar::tui_item_width` — so a wide-icon layout bug could hide
  behind a green suite. The `tui_toolbar` demo grows an `n` key that
  toggles Nerd-Font glyphs live, covered end-to-end in
  `tests/tui_example_driver.rs`.
- `rust-version` in `quadraui/Cargo.toml`, pinned to match
  `rust-toolchain.toml` (1.97.1) — an older `cargo` now reports the version
  requirement directly instead of an opaque parse/feature error.
- `[package.metadata.docs.rs]` in `quadraui/Cargo.toml`, building every
  optional backend feature (`tui`, `gtk`, `win`, `terminal`, `macos`) across
  the Linux/macOS/Windows targets, plus `#[cfg_attr(docsrs, doc(cfg(...)))]`
  annotations on each feature-gated public module — a published crate now
  renders all four backends on docs.rs instead of only the always-on core.
- CI gates: `cargo package -p quadraui --locked` (full verification build,
  no vendored patches, proves the manifest + lockfile resolve and build
  standalone off crates.io) and `cargo doc --no-deps -D warnings` (the doc
  build itself is held to the same warnings-as-errors bar as the rest of
  CI; see that job's comment in `.github/workflows/ci.yml` for the narrow,
  named exception carved out for pre-existing intra-doc-link debt).
- This file.
- `quadraui::prelude` — a curated subset of the crate's ~500 flat
  crate-root exports (the two runner traits, event/geometry types, and a
  representative sample of primitives) for a first `AppLogic` app.
  `quadraui/docs/GUIDE.md` (new) walks through building a two-pane app
  with it, including a "which runner do I want?" (`AppLogic` vs
  `ShellApp`) comparison.
- `quadraui::layout` — shared foundation for the `layout()`/`hit_test()`
  convergence (issue #816): `Anchor` + `Side`/`ResolvedSide` (the
  preferred-side/overflow-flip/pin-to-edge resolution `Tooltip`,
  `Completions`, `ContextMenu` and `RichTextPopup` each reimplement via
  their own placement enum today) and `visible_range_walk` +
  `VisibleItem` (the scroll-offset visible-range walk all 19
  `Visible*{idx, bounds}` structs hand-roll today). Purely additive —
  no existing primitive consumes it yet; each primitive converges onto
  it in its own PR behind a `#[deprecated]` shim per
  `quadraui/docs/PRIMITIVE_RULES.md` rule 8.
- `quadraui::testing::RecordingBackend` — a public, fully-implemented
  `Backend` for unit tests that need *some* backend to hand a
  controller (e.g. `TreeController`, `ChatController`), not a specific
  backend's real rendering. Replaces three private, near-identical
  `MockBackend` copies previously duplicated across
  `compose::{tree_controller, chat_controller, app_shell}`'s own test
  modules.
- `quadraui/examples/hello.rs` — a standalone, under-60-line "hello
  world" example with no `examples/common/` dependency (`cargo run
  --example hello --features tui`), plus its `TuiDriver` end-to-end
  test in `quadraui/tests/tui_example_driver.rs`.
- `CONTRIBUTING.md` — human-oriented contributor guide (project layout,
  local setup, the quality-gate commands, PR expectations).
- `TerminalCell::dim` — carries SGR 2 (faint) from vt100's `Cell::dim()`
  (tracked since vt100 0.16; this crate's pinned floor). Additive field,
  `#[serde(default)]`, no consumer struct-literal hits in `coord-tui` or
  `vimcode` (grep in the PR body).
- `Reaction::RedrawAfter(Duration)` and `Backend::request_frame_in` (issue
  #832) — a precise scheduled wake, replacing the pre-#832 pattern of an
  app relying on a backend's fixed-cadence idle poll (TUI 16ms, GTK 33ms,
  neither on macOS/Windows at all) to eventually re-check time-driven
  state. TUI/GTK's idle poll is now a coarse fallback ceiling (250ms,
  `crate::runtime::IDLE_POLL_CEILING`) rather than the primary mechanism;
  macOS/Windows gained their first `AppLogic::tick` invocations ever,
  fired only when something requests one. `Reaction` is now
  `#[non_exhaustive]` — verified non-breaking for both downstream
  consumers today (neither `coord-tui` nor `vimcode` exhaustively matches
  a `Reaction` value; grep in the PR body), guarding against a future
  variant addition being one.
- `tui::testing::TuiDriver::tick` (issue #832) — runs one
  `AppLogic::tick` and applies its `Reaction` exactly as the live TUI
  loop does. Without it a driver test could only reach an app's
  event-driven half, so time-driven state (spinner frame, caret blink,
  countdown, background-job poll) was untestable headlessly.
- `tui::TuiBackend::frame_requests` / `TuiBackend::pending_frame_delay`
  (issue #832) — test-facing observers of `Backend::request_frame_in`:
  how many wakes an app asked for, and how long until the next one. An
  app that chains its own frames and one that free-rides on a fixed idle
  poll paint identical screens, so this is the only way a `TuiDriver`
  test can tell them apart. All three additions are purely additive —
  no consumer hits for either symbol in `coord-tui` or `vimcode` (grep in
  the PR body).
- `quadraui::undo::UndoStack<T>` (issue #833) — a generic, snapshot-based
  undo/redo stack, reusable by any primitive (not just `TextInput`).
- `TextEditor` + `TextEditor::apply(EditOp)` (issue #833) — the
  `TextInput` primitive's first real editing behaviour: insert, delete,
  cursor movement, and shift-to-select selection, plus
  `EditOp::Undo`/`EditOp::Redo` backed by a bounded `UndoStack` (200
  steps). `TextEditor::selection_range`/`selected_text`/
  `selection_anchor`/`set_selection_anchor` read and drive the selection.
  `EditOp::from_key` maps a plain keypress to the op it means;
  `EditOp::from_key_binding` wires the long-declared
  `KeyBinding::Undo`/`Redo`/`SelectAll` accelerator names (previously
  unconsumed) to real behaviour. Before this, every consumer (including
  this crate's own `examples/common/text_input_demo.rs`) hand-rolled
  insert/backspace/cursor-movement logic itself.

  **`TextInput`'s own field list is unchanged, deliberately** — this is
  fully additive for downstream consumers, with no migration required.
  `TextEditor` is a wrapper (`Deref`/`DerefMut` to the wrapped
  `TextInput`, plus a public `input` field) precisely so that the two
  pieces of live editing state, the selection anchor and the undo
  history, do *not* become new `TextInput` fields. Adding **any** field
  to `TextInput` — `pub` or private — breaks external exhaustive
  `TextInput { .. }` struct literals (`E0063` / `E0451` respectively;
  `..Default::default()` does not rescue the private case), and
  `vimcode`'s `src/render.rs::sc_commit_message_to_text_input()` is a
  live such call site. See `## Downstream impact` in the PR body for the
  grep, and the new `quadraui/tests/downstream_struct_literals.rs`, which
  fails this repo's own CI if a future change re-breaks that literal.
- `Surface::Board`/`CommandCenter`/`DiffView`/`DropOverlay`/`Image`/
  `MessageList`/`Minimap`/`PipelineView`/`Progress`/`SidebarPanel`/
  `Spinner`/`SplitTree`/`TextInput`/`Toolbar` and the matching
  `FrameZone` variants (issue #1099, partial — see below) — the 14
  primitives that had a `Backend::draw_*` method but no
  `Surface`/`FrameZone` twin (tracked since the #456 audit,
  `docs/decisions/DECISIONS.md` D-006) now have one, closing that gap.
  `DropOverlay::bounds()` — new, additive — gives its `Surface`/
  `FrameZone` pair a zone rect to use, since (unlike the other
  transient-overlay variants) it has no `rect` field or sibling
  `*Layout.bounds` to borrow. `FrameHitMap::zones`/`FrameHitMap::from_zones`
  and a `Serialize`/`Deserialize` derive on `FrameZone` and
  `FrameHitMap` make the existing, already-owned `FrameHitMap` readable
  and wire-transportable — a step toward #1099's "owned `Frame`" half,
  not that half itself: a `FrameHitMap` zone is still only a
  `(Rect, FrameZone)` pair (a rect plus a bare tag and a frame-local
  index), with no primitive content, role, label or value, so it
  cannot yet feed an AccessKit `TreeUpdate`, be re-painted by a web
  backend, or replay a frame on its own. `Surface<'a>`/`ScreenLayout<'a>`
  still borrow. Building an owned `Frame` tree with that content is
  tracked as a follow-up to #1099 and is not part of this change. See
  `quadraui/src/frame.rs`'s module doc for the full rationale, and
  `docs/audits/FRAMEWORK_AUDIT_2026-09-26.md`'s "Owned `Frame`/`Surface`
  for bindings" row, which stays **Open** on this same evidence.
  Purely additive to the type signatures (no existing `Surface`/
  `FrameZone` variant, field, or method changed shape). Both enums
  also gain `#[non_exhaustive]` here: adding 14 variants to a
  non-`#[non_exhaustive]` enum is a potential `E0004` (non-exhaustive
  match) break downstream, so this closes that risk for *future*
  variant additions too, per `CLAUDE.md` rule 2. Verified non-breaking
  for both downstream consumers today: `~/src/coord-tui` has zero
  `FrameZone`/`Surface::` hits, and vimcode's only `FrameZone` match
  (`~/src/vimcode/src/click.rs:331-355`) ends in a wildcard `_ => {}`
  arm (grep in the PR body).

### Changed

- `ToastMeasure` (issue #1185) carries toast-local `dismiss_rect:
  Option<Rect>` / `action_rects: Vec<Rect>` instead of the single
  `dismiss_width` / `action_width` widths, and `VisibleToast` gained
  `action_rects: Vec<Rect>` (one entry per action). Both are outputs
  computed by backends/`ToastOverlay::layout`, never struct-literal inputs
  downstream — the blast-radius grep below found no consumer that builds
  either. `VisibleToast::action_bounds` survives (deprecated) for the
  consumers that *read* it.
- `publish = false` removed from `quadraui/Cargo.toml` — `quadraui` is now
  publishable to crates.io. (The actual `v0.1.0` tag and `cargo publish` are
  a separate, coordinator-run release step — see `quadraui#797`.)
- `quadraui/docs/DECISIONS.md` and `quadraui/docs/BACKEND_TRAIT_PROPOSAL.md`
  moved to `quadraui/docs/decisions/` — archived design-history documents,
  separated from the "read on demand" reference docs `CLAUDE.md` points
  contributors at (`ARCHITECTURE.md`, `PRIMITIVE_RULES.md`,
  `CONSUMER_PATTERNS.md`, `TESTING.md`, `LESSONS.md`). All internal links
  updated; no content changed.
- `TextInput`, `Toolbar`, `Editor` are `#[non_exhaustive]` unconditionally
  (issue #1251, phase 2 of the v0.1.0 breaking batch) — the off-by-default
  `strict-descriptors` feature #1108 added to let a consumer opt into
  proving its own migration early is gone; there's nothing left to opt
  into. coord-tui#119 and vimcode#1652 both migrated off exhaustive
  struct literals ahead of this landing; `quadraui/tests/downstream_struct_literals.rs`'s
  guards are inverted (assert the `new`/`with_*` builders cover every field
  each consumer's literal used to set) rather than deleted, since the
  external-literal-still-compiles shape they guarded is now impossible by
  construction.
- `gtk::draw_status_bar`'s `#[deprecated]` attribute (issue #1109) is
  dropped — `vimcode`'s `src/gtk/mod.rs` test helper, its one external
  caller, migrated off it, but `kubeui-gtk/src/main.rs`'s `draw` closure
  (a bare `cr`/`layout` with no `GtkBackend` in scope) has no alternative
  route to the shared paint (`CairoSurface` is `pub(crate)`), so this one
  stays public and un-deprecated rather than following its siblings below
  into `Removed`.

### Fixed

- Example (`file_dialog`, both backends): the `FileDialogDemo` status bar
  no longer loses the confirmed path's filename — or the whole outcome
  message — when the picked path is longer than the bar is wide. The demo
  painted the full absolute path as a *right* `StatusBarSegment`;
  `StatusBar::layout` right-aligns the right group and paints it after
  the left segments, so an over-long right segment is clipped from its
  *tail* (dropping the filename) and, once wider than the bar itself,
  lands at column 0 and blanks the message. Since the path is rooted at
  the backend's `current_dir()` by default, whether that happened
  depended purely on how deep the checkout sat — the demo's own driver
  tests passed in a short checkout and failed in a deep one. The full
  message now lives in a left segment (clipping harmlessly from its
  tail) and only the path's final component goes in the short right
  segment, matching the identical fix already carried by
  `FolderPickerApp::status_bar`. `FileDialogDemo::with_initial_dir` is
  new (mirroring `FolderPickerApp::with_root`) so the regression test can
  root the dialogs in a directory it controls rather than inheriting the
  checkout's location. Examples only — no library behaviour changes, and
  no public quadraui item added, removed or changed, so there is no
  downstream impact.
- TUI: a process whose pty is closed out from under it no longer busy-spins
  forever at ~100% CPU (issue #1295) — crossterm 0.29's unix event source has
  a TTY read loop with no break arm for a bare `Ok(0)` (EOF) read, so once a
  pty's master side closes, every `read()` on the slave returns `Ok(0)`
  forever with no way for the caller to interrupt it once that call is
  entered. `TuiBackend::{poll_events,wait_events}` now run their own
  non-blocking `poll(2)` on stdin first and refuse to delegate into
  crossterm at all once `POLLHUP`/`POLLERR`/`POLLNVAL` is observed;
  `TuiRunner::run_one` turns that into a clean exit via the new
  `input_gone()` (`### Added` above) the same way `Reaction::Exit` already
  does. The same guard also covers `caps::probe_kitty_keyboard`'s own,
  separate crossterm entry point and the nested dialog event loop behind
  `show_file_open_dialog`/`show_file_save_dialog`/`show_message_dialog`.
  This narrowed, rather than eliminated, a real race for a hangup that lands
  while a wait is already in flight — closed by issue #1301 below.
- TUI: the narrower race issue #1295 left open — a pty master closing
  *while* `TuiBackend::wait_events` is already blocked inside a delegated
  crossterm call, rather than strictly before one begins — no longer hangs
  forever either (issue #1301). `wait_events` no longer delegates any
  blocking call to crossterm at all: it blocks on this crate's own
  `poll(2)` call against stdin for the caller's real timeout via the new
  `wait_for_stdin_ready`, and only ever hands crossterm a guaranteed
  non-blocking `Duration::ZERO` call once that call has already confirmed
  readiness with no hangup bit set. `poll(2)` reports `POLLHUP` on a
  hung-up fd the instant it happens, even while already parked waiting on
  it, so the hangup itself is now the wakeup rather than something a
  periodic re-check has to race an already in-flight crossterm call to
  notice. The `STDIN_HANGUP_POLL_SLICE`-sized (20ms) slicing loop this
  replaces is gone entirely. `TuiPlatformServices::next_dialog_events`'s
  nested dialog loop was converted to the same `wait_for_stdin_ready`
  guard for the same reason. No public API change.
- Win-GUI (`WinBackend`) now paints 11 more `ChromePrimitive` rasterisers
  — `Tree`, `List`, `MenuBar`, `ContextMenu`, `CommandCenter`,
  `MultiSectionView`, `SidebarPanel`, `StatusBar`, `ActivityBar`,
  `Toolbar`, `TabBar` — through the chrome (UI) font (`chrome_dwrite`,
  falling back to the editor `dwrite` handle if no live chrome one
  exists yet) instead of the editor font, matching GTK's `ui_font` swap
  (#624) and macOS's `chrome_font` (#1003) (issue #1266). Only `Dialog`
  and `RichTextPopup` (#1077) were wired previously; `chrome_dwrite` had
  sat built-but-unused since #724. A new private `ChromeSurface`
  `NativeSurface` adapter (mirroring `MacBackend::ChromeSurface`) covers
  the two primitives (`StatusBar`, `SidebarPanel`) that paint through the
  shared `native_surface_paint` module rather than a per-backend
  `D2dSurface`. No public API change.
- `terminal_engine::TerminalSession::resize` no longer panics when a
  **width shrink** lands exactly between the two halves of a double-width
  (CJK/emoji) glyph (issue #1130). vt100 0.16.2's `Screen::set_size`
  narrows rows with a plain `Vec` truncation, which drops a wide glyph's
  continuation half while leaving its first half behind; the orphan is a
  landmine that panics upstream both when written over
  (`screen.rs:870`) and when *erased* (`Row::clear_wide`), so it cannot
  be repaired afterwards — including by the `ED`/`EL` that replaying a
  `contents_formatted` dump begins with, which is why the internal
  `reflow_screen` snapshot→resize→replay path was hit as well as the
  plain height-only / alternate-screen one. quadraui now erases such a
  glyph *before* the shrink, while both halves are still addressable.
  Found by this crate's own new vt100 property tests; no public API
  change.
- `TreeController::right_click` on empty tree space below the last row
  (issue #1045 item 4) now emits `TreeControllerEvent::ContextMenuRequested`
  with an empty `path` instead of swallowing the click as plain
  `Consumed` — a host had no portable way to offer a context menu on the
  blank area below the last row at all before this (`vimcode` carried its
  own `route_tree_empty_space_context_menu` shared workaround for exactly
  this gap). A consumer distinguishes the two cases via `path.is_empty()`
  and falls back to a container-level menu (e.g. the tree's root/cwd).
  Additive, not breaking: `TreeControllerEvent`'s variant set is
  unchanged, and every existing row-targeted `ContextMenuRequested`
  handler that resolves via `path.first()` (or equivalent) keeps working
  unchanged, since an empty `path` simply resolves to nothing there.
- `macos::multi_section_view::draw_multi_section_view`'s rustdoc regained
  its `# Safety` section, dropped while its doc comment was being
  rewritten during issue #913. The
  omission is denied by `clippy::missing_safety_doc` under CI's
  `-D warnings`, but `lib.rs` gates `mod macos` on
  `target_os = "macos"`, so only the `macos-latest` runner ever compiles
  it — a blind spot now covered on every leg and every OS by the new
  text-level `quadraui/tests/macos_safety_docs.rs` guard, alongside the
  existing `macos_appkit_features.rs`.
- `Reaction`/`EventOutcome` batch-dispatch merging (issue #832 review
  follow-up): `macos::run::dispatch_event`'s drag-dispatch loops,
  `win::run`'s `route_mouse_down`/`route_mouse_move`/`route_mouse_up`,
  and the `GtkDriver`/`TuiDriver`/`TuiVtDriver` test harnesses' batch
  dispatch used to keep the *first* non-`Continue` outcome seen when
  folding several synthesized events into one result, so a shorter,
  more urgent `RedrawAfter` arriving after a longer one in the same
  batch was silently dropped — a wake later than the app asked for,
  narrower than `Reaction::RedrawAfter`'s own doc promise that the
  backend "never" wakes later. `Reaction::merge`/`EventOutcome::merge`
  now coalesce to the *earliest* deadline instead, mirroring
  `runtime::FrameScheduler::request`; covered by new unit tests
  (`runner::reaction_merge_tests`, `runtime::event_outcome_merge_tests`).
- TUI: a real Escape keypress landing in the same terminal read as an
  adjacent SGR mouse report (motion, click, or drag) could leak the
  report's tail as literal characters into whatever had focus — e.g.
  `[<35;10;5M` typed into a focused `TextInput` — because crossterm's
  reader can split `ESC [ < Cb ; Cx ; Cy (M|m)` right after the leading
  `ESC` and then decode the rest byte-by-byte as ordinary text (#293).
  `TuiBackend::poll_events`/`wait_events` now reconstitute any such
  leaked report back into the mouse event it should have decoded as
  before dispatch ever sees it; the standalone `Escape` is preserved.
- Embedded terminal: faint/dim text (SGR 2, e.g. claude's autosuggestion
  ghost-text) now renders visually distinct instead of at full
  brightness (#345). `terminal_engine::TerminalSession::to_terminal`
  reads vt100's `Cell::dim()` into the new `TerminalCell::dim` field;
  `terminal_style::resolve_cell_style` — the one place every backend
  (tui/gtk/macos/win) resolves a cell's paint colours — blends a dim
  cell's foreground 50% toward its resolved background. No new
  `Backend`/`NativeSurface` surface area: faint has no font-weight
  equivalent, so it's folded into colour resolution rather than added
  as a fourth per-backend text-run attribute alongside bold/italic/
  underline.
- TUI: `draw_split`/`draw_split_tree` painted plain `'│'`/`'─'` runs with
  no glyph where two dividers met or crossed (#1067). Both now read a
  run's perpendicular neighbour cells back out of the buffer (new
  private `tui::split_junction` module, shared by both rasterisers) and
  upgrade the run's ends — and any cell where it crosses an
  already-painted perpendicular divider — to the matching box-drawing
  junction glyph (`┼ ├ ┤ ┬ ┴`), so a cell-grid consumer no longer needs
  its own divider rasteriser to get junctions right (vimcode's own
  ~350-line `render_impl.rs` divider pass did this by hand). No
  descriptor/signature change — `SplitLayout`/`SplitTreeLayout` and
  hit-testing are unaffected; `draw_split_tree` paints every divider's
  plain glyph first and upgrades junctions in a second pass, since its
  pre-order traversal always visits the full-extent divider before the
  shorter ones it crosses. The read-back clips exactly where `set_cell`
  does: a caller's rounded divider geometry can put a run's last cell
  one column/row outside the buffer area, and those cells are skipped
  rather than indexed (which panics) — the last *visible* cell of a
  clipped run keeps its plain axis glyph.

### Deprecated

- `Backend::draw_status_bar` (issue #819) — both known consumers migrated
  off this positional hover/pressed shim ahead of issue #1251 (#1109's
  "Remaining deprecated items" list), and every one of its #1251 siblings
  (`draw_toolbar`, `draw_sidebar_panel`, `ShellApp::on_shell_event`) was
  removed outright once that was confirmed. This one stays deprecated
  instead, because the sealed milestone acceptance slices
  `tests/acceptance/ms-11/{structural_parity,c0_paint_smoke}.rs` still
  call it positionally and no PR may edit anything under
  `tests/acceptance/` (see that method's own doc). Removal target:
  whichever Gate A pass migrates those two slices off the positional
  call, not before v0.2.0.
- `primitives::tab_bar::TabBarHits` — the f64-tuple pre-D6 hit struct still
  returned by `Backend::draw_tab_bar` / `draw_tab_bar_icons` /
  `draw_tab_bar_with_chrome` / `tab_bar_layout` / `tab_bar_layout_icons` /
  `tab_bar_layout_with_chrome`. Issue #1251 confirmed both known consumers
  have zero remaining code-level uses of this type, but did not remove it
  (unlike every other item on #1109's "Remaining deprecated items" list):
  its removal is blocked on this crate's own unstarted six-method/four-
  backend signature swap to `TabBarLayout` (already real, already
  `Rect`/`TabBarHit`-based, already what every in-tree rasteriser computes
  before narrowing to `TabBarHits`), not a lagging consumer migration —
  see `primitives/tab_bar.rs`'s `TabBarHits` doc for why (two of the four
  backends construct it with no intermediate `TabBarLayout`). Tracked in
  #823. Removal target: the PR that lands that swap, not before v0.2.0.

### Removed

- `primitives::status_bar::StatusBar::{hit_regions, hit_regions_fit_chars,
  resolve_click_fit_chars}` — pre-D6 char-column hit-testing helpers
  (#823). Replacement: `StatusBar::layout()` + `StatusBarLayout::hit_test()`,
  which already applies the same priority-drop policy and returns the
  crate's `Rect` + `Hit`-enum convention instead of raw `u16` columns.
  Issue #1109 found zero uses of all three in coord-tui's `main` or
  vimcode's `develop`; `StatusBar::resolve_click` (not itself deprecated)
  kept its public signature, with the `hit_regions` logic it depended on
  inlined as a private helper.
- `primitives::multi_section_view::LayoutMetrics` — the pre-#822
  `#[deprecated]` `pub type` alias for `MsvLayoutMetrics` (the crate-root
  export was already using the new name). Issue #1109 found zero uses in
  coord-tui's `main` or vimcode's `develop`.
- `primitives::tooltip::Tooltip::{with_styled_lines, with_placement,
  with_bg, with_fg}` and `primitives::tooltip::TooltipChrome::{with_border,
  with_title}` — `with_*` builder sprawl (#824): every one of these fields
  is already `pub`, so the builder was sugar around a field write, not
  something guarding an invariant. Replacement: set the field directly.
  Issue #1109 found zero uses of any of the six in coord-tui's `main` or
  vimcode's `develop`.
- `VisibleToast::action_bounds` (issue #1185's single-action mirror field)
  — zero uses in coord-tui's `main` or vimcode's `develop` (issue #1109);
  the `src/gtk/testing.rs` read this file's #1185 entry once attributed to
  vimcode no longer exists there. Replacement: `VisibleToast::action_rects`.
- `primitives::minimap::Minimap::layout` and `primitives::minimap::
  sample_lines` — the pre-#667 two-argument `layout()` shim (defaulted to
  `MinimapSizing::Fill`) and the pre-#1012 point-sampler `sample_lines`.
  Issue #1109 found zero uses of either in coord-tui's `main` or vimcode's
  `develop` — the doc comments claiming a live `vimcode::src/render.rs::
  minimap_click_line` dependency on the 2-arg `layout()` were stale; that
  function now calls `layout_with_sizing` exclusively. Replacements:
  `Minimap::layout_with_sizing`, `Minimap::sample_blocks`.
- `Backend::tab_bar_layout_to_hits` and `EditorPaintResult::cursor_position`
  — issue #1109 found zero uses of either in coord-tui's `main` or
  vimcode's `develop`: the former's only vimcode hit was a doc comment
  (`src/gtk/testing.rs`), and the latter's `src/tui_main/render_impl.rs`
  call site this field was kept populated for no longer exists. Renamed
  to `tab_bar_hits_from_layout` (#504); replacement:
  `EditorPaintResult::cursor_position_native` (#504).
- Every per-backend free-function `draw_*` paint shim deprecated across
  issues #808/#811/#859/#860/#861/#862/#863/#864/#865/#866/#1072/#1085
  (one per primitive per backend, over the shared `CgSurface`/
  `D2dSurface`/`CairoSurface` adapters) — `macos::{draw_board, draw_panel,
  draw_split, draw_split_tree, draw_pipeline_view, draw_toast_stack,
  draw_scrollbar, draw_progress, draw_drop_overlay, draw_form,
  draw_diff_view, draw_status_bar}`, the identical `win::` set, and the
  identical `gtk::` set **except** `gtk::draw_status_bar` (issue #1109):
  that one has a real consumer (vimcode's `src/gtk/mod.rs` calls
  `quadraui::gtk::draw_status_bar` directly in a test helper), so it
  stayed deprecated pending that migration; every other free function in
  the list had zero uses in coord-tui's `main` and vimcode's `develop`.
  Replacement for all of them: the corresponding `Backend::draw_*` trait
  method, which every in-tree call site already used. (`gtk::draw_status_bar`
  itself: once that migration landed, issue #1251 dropped its
  `#[deprecated]` attribute rather than removing it too — see the
  `Changed` entry above for why `kubeui-gtk` keeps it un-deprecated and
  public.)
- `compose::key_map::{KeyMap, KeyContext}` (#473) — the "one convention
  #10" adopt-or-demote pass (#825) found zero constructors anywhere: no
  hit in this crate's own examples or tests beyond its own unit-test
  module, and the issue's own audit already recorded zero adopters in
  `coord-tui`/`vimcode`. Per `docs/PRIMITIVE_RULES.md` rule 8 ("zero hits
  in both plus no in-tree use ⇒ remove it outright"), no
  `#[deprecated]` shim was needed — this is a straight removal, not a
  two-PR deprecation. The type, its docs, and its full test suite move
  unchanged to `examples/common/key_map.rs` as a copy-paste recipe; see
  that file's module doc to promote it back if a consumer appears. The
  other six #825 candidates (`FocusRing`, `Spinner`, `ProgressBar`,
  `FolderPickerController`, `BottomPanelController`,
  `TabGroupController`) each keep their public API — see the PR
  description for each one's recorded disposition.
- `primitives::toast::{ToastStack, ToastItem, ToastAction}` and
  `Backend::draw_toast_stack` (issue #1251, PR 2 of the #1185
  deprecate-then-remove pair the `Deprecated` section above used to list)
  — coord-tui#119 migrated its last call sites (`src/app/mod.rs`'s two
  `ToastItem` construction sites, `src/app/render.rs`'s
  `draw_toast_stack` call) onto `Toast`/`ToastOverlay`/`ToastButton`/
  `Backend::draw_toast_overlay`; `vimcode` had zero uses already.
  Replacements unchanged: `Toast`, `ToastOverlay`, `ToastButton`,
  `Backend::draw_toast_overlay`.
- `primitives::editor::StyledSpan` (renamed to `EditorStyledSpan`, issue
  #822) and `primitives::minimap::SyntaxSpan` (merged into `MinimapSpan`,
  issue #822) — PR 2 shim removals; both consumers had zero remaining
  uses by the time coord-tui#119 / vimcode#1652 merged.
- `ShellApp::on_shell_event` (the ctx-less panel-switch hook, issue #617)
  — `on_shell_event_ctx`'s default implementation forwarded to this;
  coord-tui#119 was its last override (moved the routing logic to a
  plain `CoordApp::route_panel_changed` method `on_shell_event_ctx` now
  calls directly), so the default is a plain no-op now. Replacement:
  implement `ShellApp::on_shell_event_ctx` instead.
- `Backend::draw_toolbar` and `Backend::draw_sidebar_panel` (the
  positional hover/pressed shims, issue #819) — both coord-tui#119 and
  vimcode#1652 moved to `draw_toolbar_interactive`/
  `draw_toolbar_with_options` and `draw_sidebar_panel_interactive`.
  `Backend::draw_status_bar`, the third sibling in this #819 family,
  stays — see the `Deprecated` section above for why.
- `strict-descriptors` cargo feature (issue #1251) — see the `Changed`
  entry above; `TextInput`/`Toolbar`/`Editor` are `#[non_exhaustive]`
  unconditionally now, so there is nothing left for the feature to gate.
