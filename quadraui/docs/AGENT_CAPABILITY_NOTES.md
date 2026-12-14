# Agent capability notes

A capability index for `quadraui/src/primitives/*.rs` and `quadraui/src/
compose/*.rs`: non-obvious behaviours — a name that invites a wrong guess, a
hidden overflow/controlled-state/embedding mechanism, a trap that reads as one
thing and is actually another. Check here before hand-rolling a composition
that already exists in the crate; the `Toolbar` incident in `LESSONS.md` (an
agent missed its overflow handling, toggle mode and dropdown-picker mode, and
shipped a bug reinventing them) is the shape this file exists to prevent.

Unlike `LESSONS.md`, this file is not incident-driven: it originated from a
proactive capability scan across every primitive and compose module, each
claim checked against source by at least one reader. A further sample was
re-verified while curating this version. It is a **living, curated document**
— add an entry only once you've confirmed the name/field/variant against
source, and remove anything that turns out wrong or goes stale. This is an
in-repo resource, not shipped to consumers (excluded from the published
crate, same as `LESSONS.md`/`TESTING.md`/`PRIMITIVE_RULES.md`).

Cross-cutting facts, recurring below:
- Several standalone primitives report through `UiEvent::Form(id,
  FormEvent::…)` even outside a `Form`: `Checkbox` (`ToggleChanged`), `Select`
  (`DropdownChanged`), `Slider` (`SliderChanged`), `PasswordInput`/`TextInput`
  (`TextInputChanged`/`TextInputCommitted`), `DatePicker`
  (`DateChanged`/`DateFocusMoved`/`DateOpenChanged`). `Switch` and
  `RadioGroup` do **not** — own `UiEvent::SwitchToggled` /
  `UiEvent::RadioGroupSelectionChanged`.
- "Controlled with latch" is the standard state model: visible state is a
  descriptor field, but the widget latches its own moves in
  `Interactive::State` (`HostLatch`) so it still works if the app never
  echoes the event. Seen in `ListView`, `TabBar`, `IconGrid`, `Ribbon`,
  `AppMenu`, `TreeView` (expand).
- Nothing with a timer exists in a primitive: `Toast`, `Spinner`,
  `ProgressBar` (indeterminate), `Tooltip` all expect the app (or a compose
  controller like `HoverTooltipTracker`/`ToastStackController`) to drive
  `frame_idx`/expiry.
- `*HoverTracker` / `StatusBarInteraction` / `drive_ui_event` in `compose/`
  are for raw-event hosts only; an app on `AppLogic::frame_tree` gets
  hover/press from `PaintEnv` for free and should not add them.

---

## primitives/activity_bar.rs
- `ActivityBar` *is* a vertical `Toolbar` under the hood (`impl From<&ActivityBar> for Toolbar`, `to_toolbar_parts`, laid out via `Toolbar::layout_with_options` with `ToolbarOrientation::Vertical`). `top_items`/`bottom_items` give the pinned bottom group with "bottom wins on collision, top clips" built in — don't hand-pin a settings gear.
- **TRAP:** `ActivityBarLayout::visible_items` (and `ActivityBarRowHit`, `hovered_idx`) are ordered **bottom-pinned first, then top**, not visual order; the keyboard cursor (`ActivityBarState::cursor`) walks logical order (top then bottom). `ActivityBar::logical_index_of` translates.
- Two independent active styles: `active_accent: Option<Color>` (left accent line) vs `ActivityBarStyle::active_bg` (row fill). Icon size is `ActivityBarStyle::icon_size_px` (default 24 DIP).
- Whole rail is one Tab stop; Up/Down saturate (no wrap); vim `j`/`k`/`h`/`l`/`Esc` are deliberately `Handled::Ignored` so the host can map them via `ActivityBarEvent::KeyPressed`.

## primitives/board.rs
- Kanban columns with inline `CardBadge`s, vim keyboard nav (`j/k/h/l`, `g`/`G`, Enter) via `BoardModel::handle_key` → `BoardAction`, double-click `OpenIssue`, right-click `ContextMenu`.
- **TRAP:** no drag-and-drop between columns. Selection/scroll are host-written; horizontal overflow is `col_scroll_offset`, not wrapping.

## primitives/breadcrumbs.rs
- Overflow is solved: `overflow: BreadcrumbsOverflow::{Left, Middle}` collapses crumbs into one `…` token; the last crumb is never elided. Clicking `…` yields `BreadcrumbsEvent::OverflowClicked { hidden, anchor }` — host opens a `ContextMenu` at `anchor`; the widget doesn't draw the hidden-crumbs menu.
- Click on trailing empty space → `EditRequested` (swap in a `TextField` for "go to path"); right-click → `CrumbMenuRequested`. Left/Right/Home/End/Enter keyboard nav built in.

## primitives/button.rs
- **TRAP (verified): `Button` has no toggle mode** — fields are `id, label, variant, disabled, focused, tooltip, icon, icon_position, icon_gap`, no `is_active`/latched field. A toggle button is `ToolbarButton::Action { is_active, .. }` in a `Toolbar`, or a `Form` `ToggleGroup`/`SegmentedControl` row.
- `ButtonVariant` is `Primary | Secondary | Icon | Danger | Warning` (`#[non_exhaustive]`); `Icon` ignores `label`. `icon: Option<Icon>` + `icon_position: Leading|Trailing` give icon+label with no custom painter.
- `ButtonSpec` is the shared vocabulary `ToolbarButton::Action`, `DialogButton`, `ToastButton` and `ButtonRowItem` each carry as optional `spec`. **TRAP:** `ButtonSpec::size = ButtonSize::Large` is honoured only by `Toolbar`'s `Action` painter; everywhere else it's ignored.
- `Button::handle_key` gates on the legacy `self.focused` flag; the `Interactive::handle` contract path does not. On `FrameTree` routing don't set `Button::focused` by hand. Event: `UiEvent::ButtonActivated { widget }`.

## primitives/canvas.rs
- The custom-drawing escape hatch: `DrawOp::{Rect, RoundedRect, Line, Path, Polygon, Ellipse, Arc, Bezier, DashedLine, StrokeRect, TextRun, StyledTextRun, Image, PushClip/PopClip}` in canvas-local coords; TUI degrades to braille/whole cells rather than `Unsupported`. `StyledTextRun::size` is accepted but inert on every backend.
- Clickable sub-regions exist: `Canvas::regions: Vec<CanvasRegion>` (named rects with a `cursor: Option<CanvasCursor>` hint) → `CanvasEvent::{RegionHovered, RegionClicked, RegionDoubleClicked}`. `focusable: true` makes it a tab stop. Unbalanced clip pushes are contained automatically.

## primitives/cell_grid.rs
- **TRAP: `cells` is a viewport-sized window, not the sheet.** Host resolves `Primitive::layout`, reads `CellGridLayout::rows`/`cols` (frozen-then-scrolled order), fills `cells[r][c]` from absolute indices, sets `loaded_row_start`/`loaded_col_start`. `CellGrid::cells_requested(&layout)` / `CellGridEvent::CellsRequested` is the two-axis analogue of `RowsRequested`.
- Inline editing is widget-owned: typing starts an edit (`CellEditStarted`), F2 only reports `CellEditRequested`, Enter/Tab/arrows commit (`CellEditCommitted` + `Navigated`), Escape cancels. `edit_mode: CellEditMode::Enter` (arrows commit) vs `Edit` (Left/Right move caret) is host-set; `edit_on_click: true` gives single-click-to-edit.
- `CellKind::Checkbox { checked }` → `CellToggled`. `CellStyle { bold, italic, underline, fg, bg, align }` per cell; `CellColumnWidth::Fr(w)` is a CSS-grid fill share. Also `frozen_rows`/`frozen_cols`, `row_labels`/`col_labels`, `striped`, `range_as_tsv`, `selection_bounds`, `navigate_to`.
- **TRAP (units):** `default_row_height`/`default_col_width`/`row_heights`/`col_widths` are surface-native (cells vs px); `row_height`/`col_width`/`row_sizes`/`col_sizes` are portable (1.0 = one line/char everywhere) and override the former. A non-empty grid is a deliberate Tab trap (Tab/Shift+Tab move cells, never focus out).

## primitives/chart.rs
- Four kinds: `Sparkline`, `Line` (`Series::fill` area), `Bar` (multi-series stacks, y-range anchored at 0), `BarGrouped`. `show_legend`, grid, `y_ticks` auto, `x_ticks` opt-in; `x_range` only relabels ticks.
- Hover/crosshair are descriptor fields written back from `ChartEvent::DataPointHovered`. `ChartLayout::nearest_point`, `data_point_positions`, `screen_to_data_x` exist for tooltip anchoring — don't recompute.

## primitives/checkbox.rs
- **Verified:** emits `UiEvent::Form(id, FormEvent::ToggleChanged { .. })`, not a checkbox-specific event (contrast `Switch`, which emits its own `UiEvent::SwitchToggled`). Inside a form use `FieldKind::Toggle`.

## primitives/combo_box.rs
- Two matching modes built in: `ComboBox::filtered_indices()` is case-insensitive **substring** filter on live `text`; `ComboBox::typeahead_highlight()` is a separate debounced **prefix** type-to-jump.
- Free text is allowed: Enter with nothing highlighted commits the typed `text` verbatim. Select-only is `Select`, not `ComboBox`.
- The dropdown is a runtime `Popup`, capped at `MAX_DROPDOWN_ROWS` (8), auto-flipped above when no room below.
- Host contract: on `TextChanged` also set `open = true`; on `Cancelled` revert `text` to `committed`. Embeddable in `Form` via `FieldKind::ComboBox` (app paints its dropdown there — see form.rs).

## primitives/command_center.rs
- The VS Code title-bar strip: back/forward arrows + search box → `UiEvent::CommandCenterActivated(CommandCenterTarget::{Back, Forward, Search})`. Empty `search_label` hides the search box.
- A press on empty padding bubbles to title-bar drag; a press on a disabled arrow is swallowed.

## primitives/command_line.rs
- **TRAP:** module doc says "display-only" but the `Interactive` impl edits via the shared `FlatEditState`, emitting `CommandLineAction::{Changed, Submitted, Cancelled}`. Don't bolt a separate input on.
- `right_align: true` turns it into a right-aligned count/match display; `cursor_offset: None` is message mode (no caret).

## primitives/completions.rs
- `Completions::layout(cursor_x, cursor_y, …)` does IDE popup placement itself (below, flip above, shift at right edge); scroll derived to keep `selected_idx` visible — no scroll field.
- Filtering is **not** inside (same as `Palette`): app passes already-filtered `items`. `has_focus: false` renders but suppresses key routing.

## primitives/context_menu.rs
- Items do more than label+id: `submenu: Option<Vec<ContextMenuItem>>` (nested pull-right), `checked: Option<bool>` (`Some(false)` reserves the gutter), `key_equivalent: Option<Accelerator>` (platform-formatted), `id: None` = separator. `MenuItem` is a type alias used by `MenuBar` dropdowns.
- Placement is a mode: `AnchorPoint` (right-click; shifts, never flips) vs `Below`/`Above` (attached to a trigger; auto-flips).
- Built-in keyboard: skip separators/disabled, wrap, Home/End/PageUp/PageDown, Right/Enter opens submenu, Left closes a level, debounced typeahead.
- **TRAP:** no scrolling — items past the viewport are silently dropped from `visible_items`; use `Palette` for long lists. `checked` and `icon` share one gutter slot; `checked` wins.

## primitives/data_table.rs
- **TRAP (units):** `ColumnWidth::Native(n)` is cells on TUI but pixels on GUI; `FixedCells(n)`/`FixedPx(n)` keep one meaning everywhere. `min_total_width` + `h_scroll` give horizontal scroll; `column_overrides` + `ColumnResized` give divider-drag resize.
- Multi-select: set `selection_mode: SelectionMode::Multi` and echo `selected_indices`; Ctrl/Cmd-click, Shift-click, Shift+arrows, Ctrl/Cmd+A, Ctrl+Space/Insert all work → `SelectionSet { indices }`.
- Built-in keys: Up/Down/Home/End/PageUp/PageDown, Enter → `RowActivated`, Left/Right → `ColumnFocused`, type-ahead on column 0. Header click → `HeaderClicked`; right-click → `ContextMenuRequested`; double-click → `RowDoubleClicked`.
- `footer: Option<DataRow>` is a pinned non-scrolling totals row. **TRAP (verified):** `bordered` reserves layout insets on every backend, but the border frame itself is drawn only by the TUI painter — grep of the GTK backend shows no `bordered` handling for the data table — so a GUI table under-draws by the inset. `items_window` + `RowsRequested` windowing forces single-select.

## primitives/date_picker.rs
- Full calendar math with no chrono/time dependency: `CalendarDate::{days_in_month, is_leap_year, weekday, add_days, add_months, format(DateFormat::{Iso8601, UsSlash, EuSlash})}`; `month_grid()` is always 42 cells.
- Dropdown mode built in: `dropdown: true` renders a one-row field with the calendar as a widget-owned popup while `open`; outside-click/Escape dismiss. Don't compose `TextField` + floating calendar.
- `time: Option<TimeOfDay>` adds an `HH:MM` row. Arrows move day/week, PageUp/PageDown change month, Enter confirms; `focused` cursor is independent of `selected` until confirmed.
- **TRAP:** events ride `UiEvent::Form` even standalone (`DateChanged`/`DateFocusMoved`/`DateOpenChanged`). Controlled: write `focused`/`visible_month`/`selected`/`open` back.

## primitives/dialog.rs
- Not just title+body+buttons: `Dialog::table: Option<DialogTable>` paints a grid between body and buttons; `Dialog::input: Option<DialogInput>` adds a slot below. Order: title → body → table → input → buttons.
- **TRAP:** `DialogInput` variants are not interchangeable. `TextInput`/`Toolbar` are painted by the dialog; `Form`/`ContentSlot` reserve a blank hole the dialog paints nothing into — `Form` is meant to be driven via `compose::FormDialog`; `ContentSlot` is host-painted and the only variant that can widen the box.
- Keyboard built in: `DialogButton::is_default` (Enter), `is_cancel` (Escape → `Cancelled`), Tab/Shift-Tab cycle, `vertical_buttons` for stacked choices.
- **TRAP:** `DialogButton::tint` is ignored once `spec: Some(ButtonSpec)` is set — use `ButtonVariant::Danger`. `native_dialog_options` returns `None` whenever `table` or `input` is set.

## primitives/diff_view.rs
- Hunks are app-computed via `quadraui::diff::compute_hunks`; the widget never diffs. `DiffMode::{SideBySide, Unified}` switches at paint from the same hunks; one `scroll_offset` scrolls both panes lock-step.
- Clamp scroll with `DiffViewLayout::total_rows`, not `DiffView::total_rows()`. `DiffEditability::RightEditable` is a signal only — no editing machinery.

## primitives/drop_zone.rs
- **TRAP (verified): not a file/OS drop target.** `compute_drop_zone`/`DropOverlay` are the tab drag-and-drop zone math (center-join, edge `Split(DropEdge)`, `TabReorder(idx)`) plus the highlight/insertion-bar overlay used by `compose::TabGroup`.

## primitives/editor.rs
- **TRAP: `Editor` owns no editing behaviour.** App supplies a per-frame snapshot of `EditorLine`s and every key bubbles unconsumed; it only reports `EditorEvent::{Pointer, Scrollbar, Wheel}`. For an editable text box use `TextInput`/`TextField`/`TextArea`.

## primitives/find_replace.rs
- `FindReplacePanel` is the whole VS Code find/replace box. Controlled: host owns every field and calls `apply_event` for each `FindReplaceEvent`. The panel does no searching.
- `hidden_toggles: Vec<FindReplaceToggle>` removes toggles your engine lacks. `rebuild_hit_regions()` must be re-run when `show_replace`/`match_info`/replace glyphs change.
- Key model built in: Escape closes, Enter/Shift+Enter step, Ctrl/Cmd+Enter replaces all, Tab switches fields, Alt+C/W/R/P flip toggles.

## primitives/float.rs
- `Float` is chrome only; host paints content into `FloatLayout::content_bounds`. Not a container.
- Not self-stacking: host pushes onto `ModalStack`. `Float::focusable = false` (hint popups) must go via `ModalStack::push_with_focusable(id, bounds, false)` — the flag is not enforced by the primitive.

## primitives/form.rs
- **`Form` embeds many controls as `FieldKind`s — verified** (`FieldKind` variants include `Label, Toggle, TextInput, Button, ReadOnly, Slider, ColorPicker, Dropdown, TextArea, PasswordInput, SegmentedControl, ToggleGroup, ButtonRow`, plus whole-primitive wrappers `Toolbar(Toolbar)`, `DatePicker(DatePicker)`, `ComboBox(ComboBox)`, `NumberInput(NumberInput)`, `RadioGroup(RadioGroup)`). Each emits `FormEvent::*` carrying the **`FormField`'s id, not the embedded widget's id**.
- **TRAP (embedded popups, verified in source comments):** `FieldKind::Dropdown` opens its list as a real popup via `Form::popups`. `FieldKind::ComboBox` and `FieldKind::ColorPicker` do **not** render their dropdown/palette — painting that is explicitly the app's job (form.rs module doc: "`ColorPicker`'s popup contract, since `Form` doesn't grow the row"), and the app must set `open = true` on the ComboBox when applying `ComboBoxTextChanged`.
- Controlled vs uncontrolled focus: `Form::focused_field: Option<WidgetId>` — `Some` = app owns focus; `None` = `FormState` tracks Tab/Shift-Tab/Up/Down/click itself. Tab order honours `FormField::tab_index`.
- Scrolling is solved: `ScrolledForm` wraps a `Form` with a `Scrollbar`. `ValidationState::{Error, Warning}` on `FormField::validation` paints the indicator; companions `crate::validation::{validate, mark_required}`, `crate::visibility::apply_visibility`.

## primitives/icon_grid.rs
- The wrapping "large icons" tile view (vs `ListView` one-per-row, vs `Board` columns). 2-D arrow/Home/End/PageUp/PageDown navigation via `icon_grid_move_selection`; selection latched in `IconGridState` until the app echoes `selected_idx`.
- `scroll_offset` is in whole tile-rows, not items. `IconGridItem::image` thumbnails are GUI-only. Single-select only despite `SelectionSet { indices: Vec }`.

## primitives/image.rs
- `ImageFit` is CSS `object-fit`, but `intrinsic_size: None` degrades every mode to `Fill`.
- `fallback_text` is required (not `Option`): painted on TUI without `tui-images`/Kitty graphics and on GUI decode failure. No zoom/pan/animation by design.

## primitives/layout_metrics.rs
- **TRAP: not a widget and not a debug overlay.** The shared pixel-layout math every pixel backend calls (`pixel_tree_layout`, `pixel_tab_bar_layout`, `pixel_data_table_layout`, `pixel_toast_stack_layout`, `pixel_split_layout`, `pixel_progress_layout`, `pixel_pipeline_view_layout`, `pixel_board_layout`, `form_field_measure`, `form_row_height`, `tree_row_pitch`), plus `TextMeasure` and the `pixel::*` constant table. Reach for it instead of inventing a px constant.

## primitives/list.rs
- **TRAP (verified): `ListView` is multi-select out of the box** — its `Interactive` impl treats Ctrl/Cmd-click, Shift-click and Shift+arrow as multi-selection, reporting `SelectionSet { indices }`. There is no `selection_mode` *field* (confirmed: `selection_mode` is a private method, not a struct field); only a windowed list (`items_window: Some`) is forced single-select.
- Built-in keys: `j`/`k`/Up/Down, Home/End, PageUp/PageDown, Enter → `ItemActivated`. A single click only emits `SelectionChanged`; "open" is `ItemActivated` (Enter) **and** `ItemDoubleClicked` (mouse) — listen for both.
- Controlled-with-latch: `selected_idx`/`scroll_offset` are app fields but `ListViewState::selected`/`scroll` are `HostLatch`es, so an app that never echoes a move still sees it work.
- Also built in: `items_window` + `RowsRequested` virtualisation; `bordered` frame with `title` inlaid in the top border; `h_scroll` + `max_content_width` horizontal scrollbar.

## primitives/markdown.rs
- `Markdown` is the read-only scrollable *viewer* widget composing a `TextDisplay`; `scroll_offset` is app-owned.
- Links are already clickable: press on a link line → `UiEvent::RichTextLinkClicked(id, url)` (same event `RichTextPopup` uses); resolution is line-grained.
- **TRAP:** `compose/markdown.rs` is the *renderer function*, not a widget — see that entry.

## primitives/menu_bar.rs
- Mnemonics: `&` in `MenuBarItem::label` marks the Alt char.
- **TRAP (verified): `MenuBarItem::submenu` field exists but is consumed only by native menu installers** (macOS `install_menu_bar`); in-window painters ignore it. For an in-window dropdown use `compose::AppMenu` (or a `ContextMenu` yourself).
- `MenuBar::present(backend, rect)` decides native vs painted per `ResolvedMenuStyle`; under `Native` nothing paints and layout is zero-height.
- Items that don't fit are dropped (no overflow menu). `open_item`/`focused_item` are host-owned.

## primitives/message_list.rs
- Rows can be rich: `MessageRow::styled(StyledText, fg, indent, scale)` gives per-span styling plus a font scale on pixel backends; wrapping is the caller's job.
- Wheel emits `Scrolled { scroll_top, at_bottom }` — `at_bottom` is the built-in tail-follow signal for chat panels. Not a focus stop; press-and-drag bubbles so the host's text selection works.

## primitives/minimap.rs
- Down-sampling lives in the primitive: `sample_blocks`, `sample_window` (VS Code-proportional sliding window), `aggregate_spans` folds syntax colours to one per cell. Don't re-implement.
- `MinimapSizing::VsCodeParity { target_cols, fraction, min, max }` is a *width* policy via `resolve_width`, not a pitch.
- **TRAP:** read `MinimapLayout::cols_per_cell` back from the resolved layout when building a `MinimapGrid` — TUI picks an adaptive value, so a hard-coded `2` desyncs colour from dots.

## primitives/multi_section_view.rs
- The VS Code side-panel shape (stacked collapsible sections) already exists; a section body **embeds an existing widget**: `SectionBody::{Tree(TreeView), List(ListView), Form(Form), Terminal(Terminal), MessageList(MessageList), Chart(Chart), Text, Empty, Custom(WidgetId)}`.
- Mixed sizing: `SectionSize::{Fixed(u16), Percent(f32), Weight(f32), Content, EqualShare}`; `allow_resize` gives draggable dividers, `allow_collapse` toggles on header click/Space.
- `SectionAux::{Input, Search, Toolbar, Custom}` puts an editable one-line input or mini toolbar between header and body (SCM commit-box pattern).

## primitives/number_input.rs
- Two-tier editing: Up/Down, stepper buttons and wheel emit `ValueChanged` immediately; typed digits accumulate in `draft` and only Enter parses/clamps/rounds to `precision` → `Committed`. Invalid draft reverts to `value`.
- Stepper/wheel are gated on `disabled` only, not `focused`.

## primitives/palette.rs
- **TRAP: `Palette` does not filter.** App filters its source against `query` each frame and supplies `items` plus `match_positions`. It does own scroll-into-view, scrollbar, the query caret, Up/Down/PageUp/PageDown.
- Two modes via `Palette::mode`: `List` vs `Input` (query row becomes a free-text prompt; **Enter is `Handled::Ignored`** so the host confirms the raw text).
- `create_label: Option<String>` pins a "Create '{query}'" row — but `PaletteEvent` has no create outcome; the `Interactive` impl swallows it, so wire it via your own controller. `preview: Option<PalettePreview>` gives a 40/60 split with a preview pane.

## primitives/password_input.rs
- Value is plaintext in `value`; only painting masks (`mask_char`). Ctrl/Cmd+C and +X are swallowed so the secret never reaches the clipboard; paste still inserts.

## primitives/pipeline_view.rs
- Each `PipelineStage` can carry an `action: Option<String>` button inside the stage box; clicks resolve separately (`StageAction`) from body clicks (`StageSelected`). `StageStatus` includes `Stale` alongside `Pending/Active/Done/Failed/Skipped`.

## primitives/progress.rs
- `ProgressBar::value: None` = indeterminate (animated from `frame_idx`, app-incremented, no timer). `cancellable = true` paints a trailing cancel affordance that hit-tests as `ProgressBarHit::Cancel` — don't add a separate button.

## primitives/radio_group.rs
- `RadioGroup::selected` is both the chosen option AND the keyboard cursor (HTML radio convention); arrows wrap and skip `disabled`. Emits `UiEvent::RadioGroupSelectionChanged` (not a `Form` event).
- Inside a form use `FieldKind::RadioGroup(RadioGroup)` (the only kind spanning one sub-row per option).

## primitives/rich_text_popup.rs
- **TRAP (vs `Tooltip`):** `Tooltip` is static non-interactive text. `RichTextPopup` is the interactive one: scroll, text selection, clickable `links: Vec<RichTextLink>` with keyboard focus → `RichTextLinkClicked`. Use it for LSP hover/markdown bodies.
- Content is pre-styled `Vec<StyledText>`; it does not parse markdown (that's `compose::markdown`).
- `font_role: FontRole::Editor` makes measuring/hit-testing use editor monospace metrics so link rects line up — set it for anything anchored to editor text.

## primitives/row_stack.rs
- **TRAP: not a widget/container.** The shared row-stacking layout math (`layout_row_stack`, `stack_rows_from`, `row_index_at`, `vscrollbar_thumb`) and `RowPaintState` that `ListView`/`TreeView`/`Palette`/`MessageList`/`DataTable` use. Reach for it when building a new row-based primitive.

## primitives/scroll_view.rs
- `ScrollView` is the generic scroller for **host-painted** content. It does NOT paint children: host paints into `ScrollViewLayout::content` using `paint_clipped`/`visible_range`. Every row-based primitive (`ListView`, `TreeView`, `DataTable`, `MessageList`) has its own scroll — don't wrap those.
- One axis per view; bidirectional = two `ScrollView`s.

## primitives/scrollbar.rs
- **Verified: the module is also the crate's scroll-math library** — `fit_thumb`, `ThumbDrag`, `scroll_by_clamped`/`_f32`, `clamp_scroll_offset`/`_f32`, `visible_window`, `wheel_delta`/`wheel_row_delta` (never rounds a small trackpad gesture to zero), `resolve_scroll_px`, `scroll_rows` all exist as standalone public functions. Any hand-rolled thumb or wheel-to-rows code is a duplicate.
- `Scrollbar` is data-only and stateless about the offset: `Interactive::handle` emits `ScrollbarEvent::Moved { fraction }`; host owns the offset. Not a focus stop by design.

## primitives/select.rs
- **TRAP (vs `ComboBox`, verified): `Select` is a fixed-list picker with no text entry/type-ahead; Up/Down move *and commit* in one step, and on TUI a click advances to the next option** (source comment: "advancing to the next option in one step is how a TUI select...") **rather than opening a list.** On pixel backends a press opens a popup.
- Emits `UiEvent::Form(id, FormEvent::DropdownChanged { selected_idx })` even standalone.

## primitives/sidebar_panel.rs
- `SidebarPanel` = optional `Toolbar` header + a content rect the host paints into; it never paints content.
- **TRAP:** `compose::Sidebar` is the multi-section sidebar; `compose::SidebarPanelBody` is the bg+chrome+gutter composer — three different things.

## primitives/slider.rs
- Emits `UiEvent::Form(id, FormEvent::SliderChanged { value })`. Arrows, PageUp/Down (10 steps), Home/End and press-and-drag on the track are built in.

## primitives/spinner.rs
- **TRAP:** an indeterminate *activity* spinner (braille frames + label), not a numeric spin box (that's `NumberInput`). No timer — app increments `frame_idx`.

## primitives/split.rs
- `Split::layout` clamps `ratio` to honour `first_min`/`second_min`. It is literally a two-leaf `SplitTree` (`as_tree()`) — use `SplitTree` for >2 panes rather than nesting `Split`s.
- Hosts caching the divider rect for drag-start must use `SplitLayout::divider_hit_bounds()` (cell-snapped on TUI), not `divider_bounds`.

## primitives/split_tree.rs
- N-way recursive splits addressed by stable pre-order `split_index`. Mutation helpers: `split_leaf`, `remove_leaf`, `set_ratio_at_index`/`adjust_ratio_at_index`, `set_all_ratios`, `parent_split_of`.
- **TRAP:** `SplitDirection::Horizontal` here means side-by-side (opposite of vimcode's).

## primitives/status_bar.rs
- Narrow-width overflow is built in and **ordering-sensitive**: `right_segments` least-important first, most-important **last** (dropped from the front); `left_segments` is the mirror. Put the unbounded path/message segment last on the left.
- No per-segment menus: `StatusBarEvent::SegmentClicked { id }` and the host opens a `ContextMenu` with `placement: Above`.

## primitives/switch.rs
- **TRAP (verified vs `Checkbox`): `Switch` emits its own `UiEvent::SwitchToggled { widget, value }`; `Checkbox` emits `UiEvent::Form(id, FormEvent::ToggleChanged { .. })`.** Inside a form use `FieldKind::Toggle`/`ToggleGroup`.

## primitives/tab_bar.rs
- **It is a tab strip plus a right-aligned action cluster (verified fields):** `TabBar::right_segments: Vec<TabBarSegment>`, dropped all-or-nothing when they don't fit. Don't bolt a `Toolbar` beside a `TabBar` for split/overflow buttons.
- Scroll-to-active must be written back: layout picks an offset keeping the active tab visible, surfaced for the app's `scroll_offset`.
- Built in: same-bar drag-to-reorder (`TabReordered`; cross-pane is `compose::TabGroup`), Left/Right focus + Enter/Space, Alt mnemonics via `&`-prefixed labels with `TabBar::mnemonics = true` (field verified), active tab as `HostLatch`.
- Decoration lives on the bar, not `TabItem` (verified fields): `TabBar::icons: Vec<Option<TabIcon>>`, `TabBar::glyphs: TabBarGlyphs`, `TabBar::chrome: TabChrome`.

## primitives/terminal.rs
- `Terminal` is a per-frame snapshot of styled cells; VT parsing/history lives in the host (or `crate::terminal_engine`). `TerminalCell::text` is a grapheme cluster, not a `char`.
- Keys are deliberately not consumed by `Interactive::handle` (they bubble to `AppLogic::handle` for the PTY); it only emits `SelectStart/SelectExtend/SelectEnd` and wheel `Scroll { delta }`.

## primitives/text_area.rs
- Multi-line over a flat `value` with `'\n'`. Enter inserts a newline (no commit event); edits emit `UiEvent::Form(id, FormEvent::TextInputChanged { .. })`. The plain form-style area, not an editor.

## primitives/text_display.rs
- `TextDisplay` is an **append-only, read-only** streamed-text viewer (logs, output) — not `TextArea`/`TextInput` (editable), not `Terminal` (VT). Mutation is only `append_line`/`clear`/`set_max_lines`.
- Always word-wraps (not toggleable). `auto_scroll: bool` (default true) ignores `scroll_offset` and pins to newest; `show_scrollbar: bool` both paints a draggable scrollbar **and is what makes the pane a Tab stop**.

## primitives/text_field.rs
- Not `TextInput`: the single-line Finder-style framed `[ icon value × ]` row with `leading_icon` and `clearable` ×, and it **horizontally scrolls** to keep the caret visible where `Form`'s `TextInput` row truncates.
- Under width pressure `layout` drops the clear button first, then the icon, never the text column.

## primitives/text_input.rs
- **TRAP: `TextInput` is multi-line** (`lines: Vec<String>`, `(cursor_line, cursor_col)`); Enter inserts a newline. For a single-line flat `value` use `TextField`/`CommandLine`/`Form`'s `FieldKind::TextInput`.
- Full editing (insert/delete/word motion/selection/undo-redo, multibyte-safe) exists: `TextEditor` wraps a `TextInput` and `apply(EditOp)`.
- **TRAP:** standalone reports `Changed(String)` as `UiEvent::Form(id, FormEvent::TextInputChanged { id, value })`; value is the whole buffer joined with `\n`.

## primitives/toast.rs
- **TRAP: no timer.** `Toast`/`ToastOverlay` never auto-dismiss; the app (or `compose::ToastStackController` for focus) owns show/expiry.
- Multi-action built in: `Toast::actions: Vec<ToastButton>` on its own bottom-right row. Body wraps up to `MAX_BODY_LINES` (3) then ellipsizes; title never wraps.
- Stacking/corner is `ToastOverlay::corner: ToastCorner` via `ToastOverlay::layout` — don't position by hand.

## primitives/toolbar.rs
- **Don't place widgets beside a `Toolbar`; use its variants (all verified against the `ToolbarButton` enum):**
  - `ToolbarButton::Action { is_active, .. }` — the toggle button, click → `ButtonClicked { id, is_active }` with the already-flipped state.
  - `ToolbarButton::MenuButton { .. menu: Vec<ContextMenuItem> }` — the dropdown: never emits a selection itself, hit-tests to `MenuButton(id)`/emits `MenuRequested { id }`; host opens a `ContextMenu` from `menu`.
  - `ToolbarButton::Group { id, items, exclusive, label, caption }` — bordered cluster/segmented control; `exclusive: true` makes a child click report `GroupSelected` instead of `ButtonClicked`.
  - `ToolbarButton::Spacer` — pushes everything after it to the trailing edge.
  - `ToolbarButton::Label { text, fg }` — non-clickable text, no hit zone (unlike a disabled `Action`).
- **TRAP: `ToolbarButton::Field { id, field, width }` embeds a `TextField` specifically** (search/filter box), not an arbitrary widget. Never moved into the overflow menu; degrades to an icon-only magnifier under pressure.
- **Overflow is built in but only on some entry points (verified):** `Toolbar::overflow: ToolbarOverflow::{Clip (default), Wrap, Menu}`. **TRAP: `Toolbar::layout` and `Toolbar::layout_with_options` ignore `overflow` and always clip** — only `Toolbar::layout_with_overflow` and the contract `Primitive::layout` honour it (all three methods confirmed to exist as distinct functions).
- Keyboard nav/hover built in via `Interactive`: the bar is one focus stop; arrows move an internal cursor — don't hand-roll Tab-per-button.

## primitives/tooltip.rs
- **TRAP: `TooltipMeasure::height` is the total box including border rows.** On TUI a `TooltipBorder::Full` box spends 2 rows on border; pass `height >= N + 2` or the last lines vanish.
- No hover delay/show-hide inside `Tooltip`: purely declarative + placement. Delay/dismiss is `compose::HoverTooltipTracker`.
- Non-interactive by contract; anything needing scroll/selection/links is `RichTextPopup`.

## primitives/tree.rs
- Rows are **pre-flattened by the app** (`TreeRow { path, indent, is_expanded }`); the widget stores no tree. But its `Interactive` latches chevron toggles and `TreeView::live` drops a collapsed branch's descendants, so expand/collapse works even if the app doesn't re-flatten on `RowToggleExpand`.
- Inline rename is built in: set `TreeRow::edit = Some(TreeRowEditState { .. })` → `RowRenameChanged`/`RowRenameCommitted`/`RowRenameCancelled`.
- Type-ahead is on by default for printable keys; `TreeStyle::vim_keys` makes `j`/`k` navigate instead. Multi-select via `selection_mode: SelectionMode::Multi` → `SelectionSet { paths }`.

## primitives/tree_table.rs
- **Not a separate table (verified struct): `TreeTable { table: DataTable, tree: Vec<TreeTableNode>, vim_keys }`** wraps a full `DataTable` (sort, footer, column resize, h-scroll, multi-select all keep working) and adds chevron/indent/icon in column 0. Use this instead of `TreeView` + hand-aligned columns.
- Lazy loading built in: `TreeTableNode::with_children_pending()` → first expand reports `ChildrenRequested { idx, path }` once; `TreeTableNode::as_placeholder()` marks a "loading…" row.
- **TRAP:** `TreeTableModelEvent` (wire kind `"tree_table_controller"`) belongs to the compose controller, not this primitive's `TreeTableEvent`.

---

## compose/app_menu.rs
- `AppMenu` = `MenuBar` + a cascade of `ContextMenu` popups (dropdown + nested submenus), Alt-mnemonics, type-ahead in open dropdowns, inter-menu keyboard nav, outside-press/Escape dismissal. Don't position a `ContextMenu` under a `MenuBar` by hand.
- Native menus are the same type: `native: bool` makes paint a no-op and installs via `Backend::install_menu_bar`; both paths deliver `UiEvent::MenuActivated`/`AppMenuEvent::Activated`, so one handler covers both.
- Controlled OR uncontrolled: if the host never applies `AppMenuEvent::Changed`, menus still open/highlight/close via `AppMenuState::view`.

## compose/app_shell.rs
- **The type is `ShellView` (not "AppShell") — verified.** It paints only the activity bar, the sidebar header, and the resize divider. Panel content, main content, bottom panel, command line and status bar are **slots**: `ShellLayout` returns rects the host paints into.
- Already handles: sidebar show/hide/toggle + divider drag, bottom-panel grip drag, runtime `add_panel`/`remove_panel`/`add_bottom_item`, activity-bar keyboard cursor, a title-bar row toggleable with `set_title_bar_visible` (verified method).
- `BottomBand`/`with_bottom_bands` (verified method): N independently-gated horizontal bands stacked bottom-up under the main column, each with its own `visible`.
- **TRAPs:** (a) `with_activity_bar_width(lh)` has no effect on pixel backends unless paired with `with_activity_bar_width_px` (verified method) — falls back to `Style::activity_bar_width` (48px). (b) `shell_layout(area, line_height)` uses `Style::default()`; if the host called `Backend::set_style`, use `layout_for(backend, area)` (verified method) or geometry disagrees with `render`/`handle_event`. (c) `set_activity_cursor_visible(true)` paints the cursor WITHOUT redirecting keys to `UiEvent::ActivityBar(..)`; `set_activity_keyboard_focused(true)` does both.

## compose/bottom_panel.rs
- Two layers: `BottomPanelConfig` (attached via `ShellConfig::with_bottom_panel_config`; shell docks it) vs the lower-level `BottomPanel` contract descriptor (controlled; `apply(&BottomPanelEvent)`).
- `BottomPanelEvent::Resized(f32)` comes from the shell's grip, not the panel; `apply` deliberately ignores it.

## compose/chat.rs
- **`Chat` is a full transcript + status strip + spinner + auto-growing multi-line input + Send/Stop `Button` composite.** Built in: input history ring, `submit_on_enter` modes, soft-wrapped auto-grow input, `stuck_to_bottom` tail-following, PageUp/PageDown transcript scroll, Esc → `Cancelled`.
- Markdown turns (verified method): `push_turn_markdown(role, md, &theme)` renders through `compose::markdown` and keeps heading scales in `ChatTurn::line_scales`; `push_turn` takes pre-styled `StyledText`.
- Collapsible turns: `collapsed_turns`/`turn_summaries`; Tab/Shift+Tab cycle `focused_turn`, Enter toggles. A click reports `TurnClicked` but does NOT toggle.
- **TRAP (verified): `ChatEvent::StreamChunk` is a real enum variant but is reserved, not emitted** — streaming is the app mutating `Chat::transcript` directly. `busy: true` flips Send→Stop.

## compose/context_menu_controller.rs
- `ContextMenuController` is "the one call" for right-click menus: `open(menu, anchor, backend)` resolves `Backend::effective_menu_style` and goes native or painted — the app never branches.
- **TRAP:** call `open` from `AppLogic::handle` only, never from `render` (native path blocks on AppKit's modal loop).

## compose/dual_mode_palette.rs
- `DualModePalette` wraps `Palette` with the two `PaletteMode`s and **Tab toggles** without clearing the query. Enter → `ItemConfirmed` in List, `TextConfirmed` in Input.

## compose/file_picker.rs
- `FilePicker = PathPicker<FileKind>`; `FilePickerMode::Open` vs `Save`. In Save mode the **query doubles as the destination filename** (Enter → `root.join(query)` even if nonexistent). In Open mode Enter only confirms an existing highlighted file.
- Multi-select is opt-in: `.with_multi_select(true)` makes unmodified **Tab** mark/unmark (`PathPickerAction::MarksChanged`). Enter still confirms the single highlighted row.
- This is what `TuiPlatformServices::show_file_open_dialog`/`_save_dialog`/`_open_dialog_multi` drive on TUI — the sanctioned degrade; don't hand-roll a file list.

## compose/folder_picker.rs
- `FolderPicker = PathPicker<FolderKind>` painted as a `Palette`. Enter **confirms** the highlighted folder (doesn't browse into it); `..` browses up.

## compose/form_dialog.rs
- `FormDialog` = `Dialog` chrome + embedded `Form` in `DialogInput::Form`. Its unique job is **one cyclic Tab order across form fields then buttons**; Escape → cancel/default button *unless* the focused field is an open `ComboBox` (closes popup first).
- **TRAP:** the button event (`FormDialogAction::ButtonClicked`) carries no field values — the app reads its own state kept in sync via `FormAction`.

## compose/handled.rs
- `Handled<E>` (`Event(E)`/`Consumed`/`Ignored`) is the one return shape controller `handle_*` methods converge on. `Consumed` = redraw, nothing to route; `Ignored` can also mean "inside my rect but nothing changed," so fall through on it.

## compose/help_layer.rs
- Three pieces: `HelpRegistry::register` (notes + accelerator strings), `HelpOverlay` (`?` opens, Esc/`?` closes; a `Dialog` with an auto-width table), and `help_actions_to_palette_items`/`filter_help_actions` to feed registrations into a `Palette`.
- Overlay is modal while open: `handle_event` returns `Consumed` for every non-key event.

## compose/hover_tooltip_tracker.rs
- `HoverTooltipTracker<T>` is the delay + auto-dismiss state machine (not just "is hovered"): `on_hover`, `tick(delay_ms, now_ms)`, `tick_auto_dismiss`, `dismiss()`.
- Clock is caller-supplied `u64` ms (headless-testable); `next_wake_ms`/`next_auto_dismiss_wake_ms` give the exact redraw-after interval — don't poll.

## compose/markdown.rs
- **TRAP: this is the renderer function, not a widget.** `render_markdown_to_styled(md, &Theme) -> RenderedMarkdown`. The scrollable widget is `primitives/markdown.rs::Markdown`; `Chat::push_turn_markdown` and `RichTextPopup` also consume this renderer.
- `render_markdown_to_styled_wrapped(md, theme, width)` word-wraps body text and never wraps fenced code, but **drops the `links` side-channel**.
- Supported subset: H1–H3, bold/italic, inline code, single-level bullet/ordered lists, fenced code (dim lang header + rail, no fence glyphs), links, single-level blockquotes. Nested lists, tables, images pass through as plain text.

## compose/message_dialog.rs
- `MessageDialog::new(MessageDialogOptions)` takes the **same options struct** `PlatformServices::show_message_dialog` takes. **TRAP:** no button presets (no `ok_cancel()`); declare `MessageDialogButton` yourself.

## compose/notification.rs
- `notify_or_toast(backend, Notification) -> Option<Toast>`: sends natively when `BackendCaps::notifications`, else returns a `Toast` the caller pushes onto its own `ToastOverlay`. `None` = already sent.
- **Correction from the original scan:** the draft claimed native notifications were "GTK only today." Verified false — `gtk/backend.rs`, `macos/backend.rs` and `win/backend.rs` all set `notifications: true` in their `BackendCaps`; only TUI reports `false`. Treat the degrade path as the TUI-only case, not "everywhere but GTK."

## compose/path_picker.rs
- `PathPicker<K: PickerKind>` is the ONE widget behind `FolderPicker` and `FilePicker`; it paints as a `Palette`. Shared: recursive walk (`WalkOptions`), subsequence fuzzy ranking capped at **50 rows**, `..`/`.` rows, vim `-`/`j`/`k` (off in Save mode).
- **TRAP (sizing):** `apply`/`handle_event` take `visible_rows` = `popup_height - PALETTE_CHROME_ROWS` (4), not the popup height.

## compose/ribbon.rs
- **`Ribbon { tab_bar: TabBar, toolbars: Vec<Toolbar> }` — verified struct.** `toolbars` is **index-aligned** with `TabBar::tabs` (a shorter vec leaves an empty-but-reserved row).
- Events surface as plain `UiEvent::TabBar`/`UiEvent::Toolbar` under the child's id. Keyboard focus is the tab strip's only; the toolbar is pointer-only.

## compose/sidebar.rs
- `Sidebar` is a stack of collapsible sections whose bodies are a `TreeView` **or** a `Form`, laid out via `MultiSectionView`. Distinct from `primitives::SidebarPanel` and `compose::SidebarPanelBody`.
- Inline rename: `start_editing(section, path, text, cursor, anchor)` → `EditChanged`/`EditConfirmed`/`EditCancelled`; survives `set_rows` rebuilding every frame.

## compose/sidebar_panel_body.rs
- Stateless `non_interactive!` per-frame composer for the four layers panel renderers hand-roll: `background`, `chrome`, body, `scrollbar_gutter` reservation.
- **TRAP:** it does not paint the scrollbar — read `SidebarPanelBodyLayout::scrollbar_rect` and paint your own `Scrollbar`.

## compose/status_bar_interaction.rs
- Raw-`UiEvent` adapter only: drives the same `StatusBarState` machine `StatusBar`'s `Interactive` runs under `FrameTree`, so a routed app doesn't need it.

## compose/tab_drag.rs
- `resolve_tab_drop(..) -> TabDropInstruction` is pure, index-based drop resolution for hosts that own their own pane model — no need to mirror into a `TabGroup`. **TRAP:** pass real tab counts, not `tab_slots.len()` (scrolled-off tabs are omitted from slots).

## compose/tab_group.rs
- `TabGroup<C>` = N panes in a nested `SplitTree` with a `TabBar` per pane, divider drag, tab drag-and-drop, and a per-pane "+" button. Pane bodies are the host's.
- **TRAP:** closing the last tab of the **only remaining pane** does NOT remove the pane (`PaneCollapsed` is reported but the empty pane stays — show a welcome screen).

## compose/toast_stack.rs
- `ToastStackController` is a *keyboard-focus cursor* for the non-modal `ToastOverlay` — it never owns the toast list and never claims focus itself. Mouse clicks still resolve via `ToastStackLayout::hit_test`.

## compose/toolbar_hover_tracker.rs
- `ToolbarHoverTracker::update(&layout, x, y) -> bool` is a raw-event-host helper only. An app on the runtime's `FrameTree` gets toolbar hover from `PaintEnv::is_hovered` for free — don't add a tracker there.

## compose/tree_table_controller.rs
- Two entry points: `TreeTableController` (host-driven) and `TreeTableModel` (the contract widget, wire kind `"tree_table_controller"`). Both own a hierarchical model keyed by stable `NodeId` — unlike `primitives::TreeTable`, where the app maintains the flattened pair itself.
- Lazy loading: `TreeTableNodeData::lazy_branch(id, cells)` emits `ChildrenRequested { id }` once on first expand and paints a placeholder until `set_children`.
- **TRAP:** `flatten(columns)` takes columns by value on every call by design (recompute from viewport width); there is no `set_columns`.

## compose/widget_host.rs
- `drive_ui_event(widget, id, state, event, rect, backend)`/`routed_event(...)` are the sanctioned way for a host **outside** `AppLogic::frame_tree` routing to feed a raw `UiEvent` into any contract widget's `Interactive::handle`. Don't hand-translate pointer coordinates/sub-targets.

## compose/workspace.rs
- `Workspace` is the single-strip sibling of `TabGroup`: ordered opaque doc ids + one active + at most one **preview** tab (italic, replaceable — VS Code single-click semantics). `cycle`/Ctrl+Tab deliberately does NOT promote.
- Close rule is VS Code's: closing the active doc activates its right-hand neighbour; `Closed` is emitted **before** any `Activated`. **TRAP:** `WorkspaceDoc::closable = false` only hides the close affordance — `Workspace::close(id)` still closes programmatically.
