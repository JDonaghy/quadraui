// App-author test harness: drive a `quadraui` app from a test the way a
// user drives it, without writing a single wire event by hand. The
// TypeScript mirror of `quadraui-py`'s own `quadraui.testing`, concept
// for concept and name for name (camelCase here, snake_case there).
//
// A test built on this module says what a person would say -- *find the
// tree, click the row labelled "alpha", press Enter, assert "a1.txt" is
// on screen* -- and the harness turns each of those into the real
// `event -> handle -> render` round trip the headless runner already
// performs. Nothing here is a second rendering path or a mock: every
// query reads the descriptors the app actually rendered, and every
// synthesised action is the same `UiEvent` the engine itself would
// deliver.
//
//     const { harness } = require("@quadraui/node/testing");
//
//     const h = harness(app);
//     h.find({ role: "tree" }).row("alpha").click();
//     h.press("Enter");
//     h.assertText("a1.txt");
//
// **Querying.** `find`/`findAll`/`query` take any combination of `id`,
// `role` (the wire kind key: `"tree"`, `"data_table"`, `"tabs"`,
// `"button"`, ...) and `text` (a substring of everything that widget
// renders). They walk the widget tree the last render produced, in
// document order, and by default skip whatever is not on screen -- the
// content of an inactive tab is there in the wire tree but invisible to
// a user, so it is invisible to a query too unless `includeHidden: true`.
// `Widget.find`/`Widget.findAll` run the same search over one subtree.
//
// **Acting.** Row, tab and divider actions are synthesised from the
// descriptor the app rendered, so a test names a row by its text instead
// of by a path or a pixel: `tree.row("alpha").toggle()`,
// `table.row({ index: 1 }).doubleClick()`, `tabs.tabs[0].close()`,
// `split.dragDivider(0.6)`. Keyboard input is `h.press("Down")` /
// `h.type("hello")` globally, or `widget.press("Down")` for the
// focus-scoped shape a real backend delivers to a focused widget. A
// button is clicked through the engine's own hit test:
// `h.clickText("Refresh")` (and `button.click()`) finds the label on the
// rendered frame and pushes a `MouseDown` at those coordinates, so the
// test never hardcodes one. A shell app's activity bar is addressable the
// same way a sidebar or bottom-panel tab is: `find({ id: "panel:files" })`
// / `find({ role: "activity_item", text: "Files" })` locates a panel's
// row by its own id or tooltip, and `h.clickPanel("panel:files")` switches
// to it without depending on the glyph painted in its single TUI cell.
//
// **Asserting.** `h.screen()` is the rendered frame's text,
// `h.contains(...)` a substring check, and `h.assertText(...)` /
// `h.assertNotText(...)` the same checks with the whole frame printed in
// the failure message. Widget-level state the app itself does not track
// (scroll offset, active tab, split ratio) reads off `widget.state`.
// `h.cellStyle(x, y)` / `h.styleOf(text)` read a cell's colours and text
// modifiers (bold/italic/underline/reversed/...), for a selection
// highlight or a status colour `screen()`'s plain text can't tell apart.
//
// **Staleness.** A `Widget`/`Row`/`Tab` is a snapshot of one frame. Any
// action re-renders, so re-query after acting rather than reusing a
// handle across a state change.
//
// **Timing.** `h.tick(n)` fires an app's own `onTick` (`App`'s
// `onTick`/`tickInterval` constructor options) exactly `n` times, by
// advancing a virtual clock instead of sleeping -- the deterministic way
// to test a toast's countdown, an export's progress bar, or a spinner's
// frame advancing over time.
//
// The harness wraps an `App` from `./app` directly. For a plain `QuiApp`
// it needs the same `render` callable the app gave the `QuiApp`, since
// there is no way to read a registered callback back out:
//
//     const h = harness(quiApp, { render: myRender });
//
// **The test runner.** `node --test` has no fixture mechanism, so a
// `require` of this module is the whole integration -- but a suite that
// enables hot reload should call `h.close()` from the runner's own
// `after()` so its watcher timer does not outlive the test.
// `quadraui-py`'s `quadraui.testing` packages the same teardown as a
// `pytest` fixture (`quadraui_harness`), since pytest does have one.

import type { WidgetState } from "./index";

/** No widget matched a `find()`. */
export class WidgetNotFoundError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "WidgetNotFoundError";
  }
}

// Layout nodes that hold other nodes rather than painting a primitive; every
// other non-meta key on a node names the primitive kind it paints.
const CONTAINER_ROLES = new Set([
  "row",
  "column",
  "split",
  "tabs",
  "sidebar_panel",
  "split_tree",
  "activity_bar",
]);

// Every wire key a node dict may carry alongside its one role key, taken
// from `quadraui-binding-core`'s own decoder rather than guessed: the six
// `UNIVERSAL_NODE_SIBLING_KEYS` every node dict accepts regardless of kind
// (`quadraui-binding-core/src/wire/value.rs`), `"id"` (read separately by
// every kind), the per-container spacing/justification keys
// `row`/`column`/`split`/`grid`/`tabs`/`scroll` fold in on top of those six
// (`quadraui-binding-core/src/wire/layout.rs`'s `*_SHAPE_KEYS` constants),
// and the leaf-only drag-role/accessibility/title-bar keys
// (`quadraui-binding-core/src/wire/leaf.rs`). `wire_version` is also the
// top-level-only sibling key `js/app/runtime.ts`'s `App` stamps onto every
// tree it renders (see that module's own doc) -- harmless to treat as meta
// on every node, since no primitive/container role is ever itself named
// "wire_version". Harmless, too, to treat a leaf-only key as meta on a
// container: no role is ever named "draggable"/"a11y"/etc. either.
const META_KEYS = new Set([
  "id",
  // UNIVERSAL_NODE_SIBLING_KEYS
  "style",
  "class",
  "size",
  "min",
  "max",
  "wire_version",
  // row/column/split/grid/tabs/scroll's own extra shape keys
  "padding",
  "margin",
  "gap",
  "justify",
  "align",
  "wrap",
  // leaf-only drag-role/accessibility/title-bar keys
  "draggable",
  "drop_target",
  "drag_payload_kind",
  "a11y",
  "title_bar",
]);

// Descriptor fields whose string values are text a user can read. `glyph` and
// `fallback` (an icon and its ASCII stand-in) are deliberately absent: they are
// decoration, and matching `text` against them would make `find({text: "/"})`
// hit every folder row.
const TEXT_KEYS = new Set(["text", "label", "title", "placeholder", "fallback_text"]);

// The event wrapper each focusable role's own events arrive under.
// What `Harness.state` reports for a widget the engine is tracking nothing
// for: every field `null`, so a caller reads it the same way either way.
const EMPTY_STATE: WidgetState = {
  selectedPath: null,
  selectedIndex: null,
  scrollOffset: null,
  splitRatio: null,
  activeTab: null,
  expanded: null,
};

const EVENT_SCOPES: Record<string, string> = {
  tree: "Tree",
  // A `row_action_tree` is a `tree` plus per-row buttons; its events arrive
  // as the inner tree's, under the widget's own id.
  row_action_tree: "Tree",
  data_table: "DataTable",
  list: "List",
  icon_grid: "IconGrid",
  tabs: "TabBar",
  tab_bar: "TabBar",
  status_bar: "StatusBar",
};

const NAMED_KEYS = [
  "Escape",
  "Tab",
  "BackTab",
  "Enter",
  "Backspace",
  "Delete",
  "Insert",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "Up",
  "Down",
  "Left",
  "Right",
  "CapsLock",
  "NumLock",
  "ScrollLock",
  "Menu",
];

export type Modifiers = { shift?: boolean; ctrl?: boolean; alt?: boolean; meta?: boolean };

export type Query = { id?: string; role?: string; text?: string; includeHidden?: boolean };

export type RowSelector = string | { index?: number; path?: ReadonlyArray<number>; text?: string };

export type HarnessOptions = { render?: () => unknown };

/** A mouse button as the wire names it. */
export type MouseButtonName = "Left" | "Right" | "Middle" | "X1" | "X2";

/** How `Harness.clickAt` clicks: which button, how many times (1 or 2), with which modifiers held. */
export type ClickOptions = { button?: MouseButtonName; clicks?: 1 | 2; modifiers?: Modifiers };

/** An absolute rect on the rendered frame, in cell units -- `Harness.widgetRect`'s own shape. */
export type Rect = { x: number; y: number; width: number; height: number };

/**
 * Everything painted at one cell of the rendered frame -- `Harness.cellStyle`'s
 * own shape, straight off `QuiApp.cellStyle`. `fg`/`bg` are `[r, g, b]`;
 * the rest are ratatui's own text modifiers, so a selection highlight, a
 * bold header or an italic preview tab is assertable by more than its text.
 */
export type CellPaint = {
  ch: string;
  fg: [number, number, number];
  bg: [number, number, number];
  bold: boolean;
  dim: boolean;
  italic: boolean;
  underline: boolean;
  reversed: boolean;
  crossedOut: boolean;
  slowBlink: boolean;
  rapidBlink: boolean;
  hidden: boolean;
};

/** The wire `Key` for a key named the way a person says it: `"Down"`, `"Enter"`, `"F2"`, or any single character. */
function keyPayload(key: string): unknown {
  const fn = /^[fF]([1-9][0-9]?)$/.exec(key);
  if (fn !== null) {
    return { Named: { F: Number(fn[1]) } };
  }
  const named = NAMED_KEYS.find((name) => name.toLowerCase() === key.toLowerCase());
  if (named !== undefined) {
    return { Named: named };
  }
  if ([...key].length === 1) {
    return { Char: key };
  }
  throw new TypeError(`not a key name: ${JSON.stringify(key)} (expected a named key, F1-F99, or one character)`);
}

/** The wire `Modifiers`; `meta` is the portable name for the key the wire calls `cmd`. */
function wireModifiers(mods: Modifiers = {}): Record<string, boolean> {
  return {
    shift: mods.shift === true,
    ctrl: mods.ctrl === true,
    alt: mods.alt === true,
    cmd: mods.meta === true,
  };
}

/** The canonical name of a key payload, as a focus-scoped event carries it. */
function keyName(payload: any): string {
  if (typeof payload.Char === "string") {
    return payload.Char;
  }
  const named = payload.Named;
  return typeof named === "object" && named !== null ? `F${named.F}` : String(named);
}

/** Every readable string inside a descriptor fragment, in render order, space-separated. */
function textOf(value: unknown): string {
  const out: string[] = [];
  collectText(value, out);
  return out.filter((part) => part !== "").join(" ");
}

function collectText(value: unknown, out: string[]): void {
  if (typeof value === "string") {
    out.push(value);
    return;
  }
  if (Array.isArray(value)) {
    for (const item of value) {
      collectText(item, out);
    }
    return;
  }
  if (typeof value !== "object" || value === null) {
    return;
  }
  for (const [key, item] of Object.entries(value)) {
    if (TEXT_KEYS.has(key)) {
      collectText(item, out);
    } else if (typeof item === "object" && item !== null) {
      collectText(item, out);
    }
  }
}

/**
 * One row of a tree, table or list, named by what it renders rather than
 * by its index or tree path. Every action is the `UiEvent` the engine
 * delivers when a user does that to this row.
 */
export class Row {
  widget: Widget;
  index: number;
  descriptor: any;

  constructor(widget: Widget, index: number, descriptor: any) {
    this.widget = widget;
    this.index = index;
    this.descriptor = descriptor;
  }

  /** The tree path of this row, or `null` for a flat table/list row. */
  get path(): number[] | null {
    return this.descriptor.path ?? null;
  }

  /** Everything this row renders, cells and all, space-separated. */
  get text(): string {
    return textOf(this.descriptor);
  }

  /** One string per table column; a tree/list row reports a one-element array. */
  get cells(): string[] {
    const cells = this.descriptor.cells;
    if (cells === undefined) {
      return [textOf(this.descriptor.text)];
    }
    return cells.map((cell: unknown) => textOf(cell));
  }

  /** Whether a tree row is currently showing its children. */
  get expanded(): boolean {
    return this.descriptor.is_expanded === true;
  }

  /** A single click on the row body: selects, never opens. */
  click(): void {
    this.act("click");
  }

  /** Moves the selection onto this row, the way an arrow key does. */
  select(): void {
    this.act("select");
  }

  /** A double click: whatever "open this" means for this app. */
  doubleClick(): void {
    this.act("doubleClick");
  }

  /** Activates the row without a mouse -- Enter on a focused list or table. */
  activate(): void {
    this.act("activate");
  }

  /** Clicks a tree row's expand/collapse chevron. */
  toggle(): void {
    this.act("toggle");
  }

  /**
   * The ids of the action buttons this row carries, left to right -- a
   * `row_action_tree` row's `rowActions`. Empty for a row with none, or
   * for a widget that has no row actions at all.
   */
  get actions(): string[] {
    const wanted = JSON.stringify(this.path);
    const entry = (this.widget.descriptor?.row_actions ?? []).find(
      (candidate: any) => JSON.stringify(candidate.path) === wanted,
    );
    return (entry?.actions ?? []).map((action: any) => action.id);
  }

  /**
   * Presses this row's action button `actionId`, delivering the same
   * `TreeEvent::RowAction` a click on the painted button does -- so the
   * app's `onRowAction(path, actionId)` fires without screen coordinates.
   * Throws `WidgetNotFoundError` when the row carries no action with that id.
   */
  pressAction(actionId: string): void {
    const actions = this.actions;
    if (!actions.includes(actionId)) {
      throw new WidgetNotFoundError(
        `row ${JSON.stringify(this.text)} of ${this.widget.role} ${this.widget.id} has no action ${JSON.stringify(actionId)}; its actions are ${JSON.stringify(actions)}`,
      );
    }
    this.widget.sendScoped({ RowAction: { path: this.path, action_id: actionId } });
  }

  // Each role renders rows differently and reports them differently: a tree
  // addresses a row by `path` and a flat table/list by `idx`, and each has its
  // own name for "the user opened this". `ROW_EVENTS` is that table.
  private act(verb: string): void {
    const role = this.widget.role === "row_action_tree" ? "tree" : this.widget.role;
    const variant = ROW_EVENTS[role]?.[verb];
    if (variant === undefined) {
      throw new TypeError(`a ${JSON.stringify(this.widget.role)} row has no ${JSON.stringify(verb)} action`);
    }
    const [name, payload] = variant;
    this.widget.sendScoped({ [name]: payload(this) });
  }
}

const byPath = (row: Row) => ({ path: row.path });
const byIndex = (row: Row) => ({ idx: row.index });

// (role, verb) -> the `UiEvent` variant the engine delivers for it.
const ROW_EVENTS: Record<string, Record<string, [string, (row: Row) => unknown]>> = {
  tree: {
    click: ["RowClicked", (row: Row) => ({ path: row.path, button: "Left", modifiers: wireModifiers() })],
    select: ["SelectionChanged", byPath],
    doubleClick: ["RowDoubleClicked", byPath],
    activate: ["RowDoubleClicked", byPath],
    toggle: ["RowToggleExpand", byPath],
  },
  data_table: {
    click: ["RowSelected", byIndex],
    select: ["RowSelected", byIndex],
    doubleClick: ["RowDoubleClicked", byIndex],
    activate: ["RowActivated", byIndex],
  },
  list: {
    click: ["SelectionChanged", byIndex],
    select: ["SelectionChanged", byIndex],
    doubleClick: ["ItemDoubleClicked", byIndex],
    activate: ["ItemActivated", byIndex],
  },
};

/** One tab of a `tabs` node: its title, the widget tree it holds, and the click/close a user performs on its header. */
export class Tab {
  widget: Widget;
  index: number;
  descriptor: any;
  content: Widget | null;

  constructor(widget: Widget, index: number, descriptor: any, content: Widget | null) {
    this.widget = widget;
    this.index = index;
    this.descriptor = descriptor;
    this.content = content;
  }

  get title(): string {
    return textOf(this.descriptor.title ?? this.descriptor.label);
  }

  get active(): boolean {
    return this.index === this.widget.activeIndex;
  }

  /** Clicks the tab header, making this the shown tab. */
  click(): void {
    this.widget.sendScoped({ TabActivated: { index: this.index } });
  }

  /** Clicks the tab's close affordance. */
  close(): void {
    this.widget.sendScoped({ TabClosed: { index: this.index } });
  }
}

/**
 * One button of a toolbar strip, clicked through the toolbar's own
 * painted slot rect (`Harness.toolbarButtonRect`) rather than its label --
 * a label that also appears elsewhere on screen (a heading, another
 * button) never mislands this click.
 */
export class ToolbarButton {
  harness: Harness;
  /** The enclosing toolbar's own wire `id`, or `null` if it has none (then this button has no addressable rect). */
  barId: string | null;
  /** This button's (or its owning `Group`'s) index in the toolbar's own `buttons`. */
  item: number;
  /** This button's index within its owning `Group`'s own `items`, or `null` for a top-level button. */
  child: number | null;
  id: string;
  label: string;

  constructor(
    harness: Harness,
    barId: string | null,
    item: number,
    child: number | null,
    id: string,
    label: string,
  ) {
    this.harness = harness;
    this.barId = barId;
    this.item = item;
    this.child = child;
    this.id = id;
    this.label = label;
  }

  click(): void {
    if (this.barId === null) {
      throw new WidgetNotFoundError(
        `toolbar button ${JSON.stringify(this.label)} has no addressable toolbar id to click by its own painted rect`,
      );
    }
    this.harness.clickToolbarButton(this.barId, this.item, this.child);
  }
}

/**
 * Flattens a `tree_table_controller` node's hierarchical `nodes` into the
 * same row-per-visible-line shape `rows`/`rowTexts`/`row()` already give a
 * `tree`/`data_table`/`list`: one entry per node, descending into `children`
 * only for a branch whose id is in `expanded` -- the loaded slice is never
 * wider than what the descriptor actually sent, and a collapsed branch's
 * (possibly unloaded) children never appear.
 */
function flattenTreeTableControllerNodes(nodes: unknown, expanded: Set<string>): any[] {
  const out: any[] = [];
  for (const node of (nodes as any[] | undefined) ?? []) {
    const isExpanded = node.has_children === true && expanded.has(node.id);
    // `children`/`children_window` are dropped from the flattened row itself --
    // otherwise `Row.text` (which reads every string anywhere in its
    // descriptor) would also pick up a branch's own, still-unflattened
    // children, collapsed or not.
    const { children: _children, children_window: _childrenWindow, ...own } = node;
    out.push({ ...own, is_expanded: isExpanded });
    if (isExpanded && Array.isArray(node.children)) {
      out.push(...flattenTreeTableControllerNodes(node.children, expanded));
    }
  }
  return out;
}

/**
 * One node of the tree the app's last render produced: its wire `id`, its
 * `role` (the primitive kind it paints, or the layout kind it holds other
 * widgets in), the text it renders, and the actions a user can perform on
 * it.
 *
 * Read any descriptor field the app declared with `widget.get("field")`,
 * and the framework-owned state the app does *not* track (scroll offset,
 * active tab, split ratio, selection) with `widget.state`.
 */
export class Widget {
  harness: Harness;
  role: string;
  descriptor: any;
  id: string | null;
  visible: boolean;
  children: Widget[] = [];
  /** Which tab of an enclosing `tabs` node holds this widget, if any. */
  tabIndex: number | null = null;

  constructor(harness: Harness, role: string, descriptor: any, id: string | null, visible: boolean) {
    this.harness = harness;
    this.role = role;
    this.descriptor = descriptor;
    this.id = id;
    this.visible = visible;
  }

  // --- reading -------------------------------------------------------------

  /** Everything this widget and its children render, space-separated. */
  get text(): string {
    const own = Array.isArray(this.descriptor) ? "" : textOf(this.descriptor);
    return [own, ...this.children.map((child) => child.text)].filter((part) => part !== "").join(" ");
  }

  /** The readable text of one descriptor field -- a status bar's `"left_segments"`, and so on. */
  textOf(field: string): string {
    return textOf(this.descriptor?.[field]);
  }

  /** One raw descriptor field, as the app declared it. */
  get(field: string): unknown {
    return this.descriptor?.[field];
  }

  /** The engine's own stored state for this widget id -- scroll offset, active tab, split ratio, selection. */
  get state(): WidgetState {
    return this.id === null ? EMPTY_STATE : this.harness.state(this.id);
  }

  /** How far this widget has scrolled, from the engine's own store. */
  get scrollOffset(): number {
    return this.state.scrollOffset ?? 0;
  }

  /**
   * A split's divider position as the engine resolved it -- which is where
   * an uncontrolled divider's dragged position actually lives, not in the
   * `ratio` the app keeps re-declaring.
   */
  get ratio(): number | null {
    return this.state.splitRatio ?? null;
  }

  // --- rows ----------------------------------------------------------------

  /**
   * Every row this widget renders, in render order. For a `tree_table_controller`
   * this flattens the hierarchical `nodes` into one row per visible line, the
   * same shape every other row-bearing role already gives. A windowed widget
   * (`items_window` set) only ever holds the loaded slice: `row({ index })`
   * addresses a row by its position in that slice, the same position
   * `Row.index` reports, not by its absolute index into the real collection --
   * use `selectedRow` for the absolute-indexed selection.
   */
  get rows(): Row[] {
    if (this.role === "tree_table_controller") {
      const expanded = new Set<string>(this.descriptor?.expanded ?? []);
      const flat = flattenTreeTableControllerNodes(this.descriptor?.nodes, expanded);
      return flat.map((row, i) => new Row(this, i, row));
    }
    const source = this.rowSource;
    const rows = source?.rows ?? source?.items;
    if (rows === undefined) {
      throw new TypeError(`a ${JSON.stringify(this.role)} widget has no rows`);
    }
    return rows.map((row: unknown, i: number) => new Row(this, i, row));
  }

  // The descriptor that holds this widget's rows and selection: a
  // `row_action_tree`'s inner `tree`, every other role's own descriptor.
  private get rowSource(): any {
    return this.role === "row_action_tree" ? this.descriptor?.tree : this.descriptor;
  }

  /** Each row's rendered text, in render order. */
  get rowTexts(): string[] {
    return this.rows.map((row) => row.text);
  }

  /** The row matching a text substring, an explicit index, or a tree path. */
  row(selector: RowSelector): Row {
    const want = typeof selector === "string" ? { text: selector } : selector;
    const rows = this.rows;
    if (want.index !== undefined) {
      const row = rows[want.index];
      if (row === undefined) {
        throw new WidgetNotFoundError(`${this.role} ${this.id} has ${rows.length} rows, no index ${want.index}`);
      }
      return row;
    }
    if (want.path !== undefined) {
      const wanted = JSON.stringify([...want.path]);
      const row = rows.find((candidate) => JSON.stringify(candidate.path) === wanted);
      if (row === undefined) {
        throw new WidgetNotFoundError(`no row at path ${wanted} in ${this.role} ${this.id}`);
      }
      return row;
    }
    if (want.text === undefined) {
      throw new TypeError("row() needs one of text, index or path");
    }
    const row = rows.find((candidate) => candidate.text.includes(want.text as string));
    if (row === undefined) {
      throw new WidgetNotFoundError(
        `no row matching ${JSON.stringify(want.text)} in ${this.role} ${this.id}; rows are ${JSON.stringify(this.rowTexts)}`,
      );
    }
    return row;
  }

  /**
   * The row the app rendered as selected, or `null` when nothing is. A
   * `tree`'s `selected_path` and a `tree_table_controller`'s `selected_id`
   * both name a row directly, so they resolve against whatever `rows` loaded.
   * A flat table/list's `selected_idx` (and the engine's own tracked
   * `state.selectedIndex`) is always an absolute index into the *real*
   * collection -- when `items_window` is set, `rows` only holds the loaded
   * slice starting at `items_window.start`, so that offset is subtracted
   * before indexing into it.
   */
  get selectedRow(): Row | null {
    const source = this.rowSource;
    if (source?.selected_path !== undefined) {
      const wanted = JSON.stringify(source.selected_path);
      return this.rows.find((row) => JSON.stringify(row.path) === wanted) ?? null;
    }
    if (this.descriptor?.selected_id !== undefined && this.descriptor?.selected_id !== null) {
      const wanted = this.descriptor.selected_id;
      return this.rows.find((row) => row.descriptor?.id === wanted) ?? null;
    }
    const selected = this.state.selectedIndex ?? this.descriptor?.selected_idx;
    if (selected === undefined || selected === null) {
      return null;
    }
    const windowStart = this.descriptor?.items_window?.start ?? 0;
    return this.rows[selected - windowStart] ?? null;
  }

  // --- tabs ----------------------------------------------------------------

  /** Every tab of a `tabs`/`tab_bar` node, in render order. */
  get tabs(): Tab[] {
    const entries = this.descriptor?.tabs;
    if (entries === undefined) {
      throw new TypeError(`a ${JSON.stringify(this.role)} widget has no tabs`);
    }
    const contents = new Map<number, Widget>();
    for (const child of this.children) {
      if (child.tabIndex !== null) {
        contents.set(child.tabIndex, child);
      }
    }
    return entries.map((entry: unknown, i: number) => new Tab(this, i, entry, contents.get(i) ?? null));
  }

  /** Which tab is showing -- from the engine's own store, where an uncontrolled tab strip's active tab lives. */
  get activeIndex(): number {
    const stored = this.state.activeTab;
    if (stored !== undefined && stored !== null) {
      return stored;
    }
    const declared = this.descriptor?.selected;
    return declared === undefined || declared === null ? 0 : Number(declared);
  }

  get activeTab(): Tab | null {
    return this.tabs[this.activeIndex] ?? null;
  }

  // --- toolbar -------------------------------------------------------------

  /** Every action button of a toolbar strip, including those inside a group (separators and spacers are skipped). */
  get buttons(): ToolbarButton[] {
    const entries = this.descriptor?.buttons;
    if (entries === undefined) {
      throw new TypeError(`a ${JSON.stringify(this.role)} widget has no buttons`);
    }
    const barId = this.id;
    const out: ToolbarButton[] = [];
    // A `Group` holds its buttons in `items` (its own `label` names the
    // group for assistive technology, it is not a button): descend into
    // it, keeping the child's own index within the group so its click
    // addresses that one slot (`ToolbarSubPart::GroupChild`) rather than
    // the group's own top-level one.
    const collect = (entry: unknown, item: number, child: number | null): void => {
      if (typeof entry !== "object" || entry === null) {
        return;
      }
      for (const payload of Object.values(entry)) {
        if (typeof payload !== "object" || payload === null) {
          continue;
        }
        const node = payload as { id?: string; label?: string; items?: unknown[] };
        if (Array.isArray(node.items)) {
          node.items.forEach((groupChild, childIdx) => collect(groupChild, item, childIdx));
        } else if (node.label !== undefined) {
          out.push(new ToolbarButton(this.harness, barId, item, child, node.id ?? "", node.label));
        }
      }
    };
    entries.forEach((entry: unknown, i: number) => collect(entry, i, null));
    return out;
  }

  get buttonLabels(): string[] {
    return this.buttons.map((button) => button.label);
  }

  /** The toolbar button whose label contains `label`. */
  button(label: string): ToolbarButton {
    const found = this.buttons.find((button) => button.label.includes(label));
    if (found === undefined) {
      throw new WidgetNotFoundError(
        `no toolbar button matching ${JSON.stringify(label)}; labels are ${JSON.stringify(this.buttonLabels)}`,
      );
    }
    return found;
  }

  // --- acting ---------------------------------------------------------------

  /**
   * Clicks this widget's own painted rect (`Harness.widgetRect`), by `id`
   * rather than by the text it renders -- a label that also appears
   * elsewhere on screen (a heading above it, say) never mislands this
   * click the way `harness.clickText(label)` could. Defined for widgets a
   * user clicks as a whole (a button); click a row or a tab through
   * `row(...)`/`tabs[...]`.
   */
  click(): void {
    if (this.role !== "button") {
      throw new TypeError(
        `a ${JSON.stringify(this.role)} widget is not clicked as a whole -- use .row(...)/.tabs[...] for a` +
          " part of it, or harness.clickText(...) for an exact label",
      );
    }
    if (this.id === null) {
      throw new WidgetNotFoundError(
        "button renders no id to click by its own painted rect -- give it one, or use harness.clickText(...)",
      );
    }
    this.harness.clickWidget(this.id);
  }

  /** Moves focus here, the way Tab does. */
  focus(): void {
    if (this.id === null) {
      throw new TypeError(`a ${JSON.stringify(this.role)} widget has no id to focus`);
    }
    this.harness.focus(this.id);
  }

  /**
   * Presses a key *at this widget*: the focus-scoped shape a real backend
   * delivers to a focused `tree`/`list`/.../`status_bar` (`EVENT_SCOPES`).
   * A `defineWidget` script widget (role `"scripted_widget"`) has no such
   * scoped shape -- `InteractionEngine::handle` routes it by focus
   * alone, the same plain top-level `KeyPressed` every unclaimed key
   * already is (the focused widget's own `Interactive::handle`) -- so
   * this sends that instead;
   * focus this widget first -- a real click (`harness.clickAt`/`clickText`,
   * or an app click helper built on either) resolved against its own
   * declared region, the way a user actually would, since `.focus()`'s own
   * directly-dispatched `FocusChanged` only notifies the engine's side
   * effects (scrolling the new focus into view) without itself moving a
   * real backend's focus the way the click-to-focus path does -- or the
   * key lands wherever focus actually is, the same caveat
   * `harness.press(key)` itself already carries.
   */
  press(key: string, mods: Modifiers = {}): void {
    if (this.role === "scripted_widget") {
      this.harness.press(key, mods);
      return;
    }
    const scope = EVENT_SCOPES[this.role];
    if (scope === undefined || this.id === null) {
      throw new TypeError(`a ${JSON.stringify(this.role)} widget takes no focus-scoped keys`);
    }
    this.harness.dispatch({
      [scope]: [this.id, { KeyPressed: { key: keyName(keyPayload(key)), modifiers: wireModifiers(mods) } }],
    });
  }

  /** Drags a split's divider to `ratio` of the split's own extent. */
  dragDivider(ratio: number, index = 0): void {
    if ((this.role !== "split" && this.role !== "split_tree") || this.id === null) {
      throw new TypeError(`a ${JSON.stringify(this.role)} widget has no divider`);
    }
    this.harness.dispatch({ SplitDividerDragged: { tree: this.id, split_index: index, new_ratio: ratio } });
  }

  sendScoped(activation: unknown): void {
    const scope = EVENT_SCOPES[this.role];
    if (scope === undefined || this.id === null) {
      throw new TypeError(`a ${JSON.stringify(this.role)} widget delivers no scoped events`);
    }
    this.harness.dispatch({ [scope]: [this.id, activation] });
  }

  // --- searching this subtree -----------------------------------------------

  /** This widget and every descendant, in render order. */
  walk(includeHidden = false): Widget[] {
    if (!includeHidden && !this.visible) {
      return [];
    }
    const out: Widget[] = [this];
    for (const child of this.children) {
      out.push(...child.walk(includeHidden));
    }
    return out;
  }

  /** `Harness.find`, restricted to this widget's own subtree. */
  find(query: Query = {}): Widget {
    return firstMatch(this.walk(query.includeHidden === true), query, this);
  }

  /** `Harness.findAll`, restricted to this widget's own subtree. */
  findAll(query: Query = {}): Widget[] {
    return matches(this.walk(query.includeHidden === true), query);
  }
}

function matches(widgets: Widget[], query: Query): Widget[] {
  return widgets.filter((widget) => {
    if (query.id !== undefined && widget.id !== query.id) {
      return false;
    }
    if (query.role !== undefined && widget.role !== query.role) {
      return false;
    }
    if (query.text !== undefined && !widget.text.includes(query.text)) {
      return false;
    }
    return true;
  });
}

function firstMatch(widgets: Widget[], query: Query, scope: Widget | null): Widget {
  const found = matches(widgets, query);
  if (found.length > 0) {
    return found[0] as Widget;
  }
  const terms = Object.entries(query)
    .filter(([key, value]) => key !== "includeHidden" && value !== undefined)
    .map(([key, value]) => `${key}=${JSON.stringify(value)}`)
    .join(", ");
  const where = scope === null ? "" : ` under <${scope.role} ${scope.id}>`;
  throw new WidgetNotFoundError(`no widget matching ${terms === "" ? "<anything>" : terms}${where}`);
}

/** A running app, queried and driven the way a user drives it. Build one with `harness(app)`. */
export class Harness {
  app: any;
  qui: any;
  private renderCallback: () => unknown;
  private wire: unknown = null;
  private rootWidget: Widget | null = null;

  constructor(app: any, options: HarnessOptions = {}) {
    let render = options.render;
    if (app.qui === undefined) {
      this.qui = app;
    } else {
      this.qui = app.qui;
      if (render === undefined) {
        render = () => app._render();
      }
    }
    if (render === undefined) {
      throw new TypeError(
        "harness(QuiApp) needs the same render callable the app was given ({ render }); an `App` supplies its own",
      );
    }
    this.app = app;
    this.renderCallback = render;
    // Stands in for the app's own render callback so every real paint hands
    // this harness the wire tree the app just produced -- queries then read
    // exactly what painted, with no second render pass.
    this.qui.setRender(() => {
      const main = this.renderCallback();
      // A shell app's sidebar and bottom-panel trees are staged by the same
      // render; queries see them beside the main tree.
      const regions = [main, app._titleBarWire, app._sidebarWire, app._bottomPanelWire, app._statusBarWire].filter(
        (wire) => wire !== null && wire !== undefined,
      );
      this.wire = regions.length > 1 ? regions : main;
      this.rootWidget = null;
      return main;
    });
    this.refresh();
    // Settles the first render's own queued focus move -- most notably
    // an `autoFocus` node's one-shot `actions.setFocus` call
    // (`App._renderOnce`, `./app/runtime.ts`) -- before this harness's
    // first dispatch. A live session already settles that move in the
    // background, ticking long before a real key could physically
    // arrive; this gives a headless harness the same head start, so a
    // test's very first `press`/`type` lands on the focused widget
    // instead of nothing. See `QuiApp.settle`'s own doc
    // (`quadraui-node/src/lib.rs`) for why this never runs a registered
    // `onTick` the way stepping with nothing queued would.
    this.qui.settle();
  }

  // --- the frame ------------------------------------------------------------

  private invalidate(): void {
    this.wire = null;
    this.rootWidget = null;
  }

  /** Repaints and re-reads the widget tree. Every action here does this already. */
  refresh(): void {
    this.qui.screen();
    this.rootWidget = null;
  }

  /**
   * Flushes any focus move (or dialog/toast/overlay action) the last
   * render queued, and repaints if anything applied -- `QuiApp.settle`'s
   * own doc has the full rationale. The constructor already calls this
   * once so a fresh harness's first dispatch sees an `autoFocus` id
   * already focused; call it again after a render that might queue a
   * fresh move of its own, such as a `resize` that swaps in a different
   * `autoFocus` node. Returns whether anything was applied.
   */
  settle(): boolean {
    const applied = this.qui.settle();
    this.invalidate();
    return applied;
  }

  /** The rendered frame as text, exactly as the terminal shows it. */
  screen(): string {
    return this.qui.screen();
  }

  screenLines(): string[] {
    return this.screen().split("\n");
  }

  /**
   * Everything painted at one cell of the rendered frame -- glyph, colours
   * and text modifiers -- or `null` outside the viewport. `screen()`/
   * `contains()` only see the glyph; this is how a test proves a selection
   * highlight, a bold header or an italic preview tab actually painted.
   */
  cellStyle(x: number, y: number): CellPaint | null {
    return this.qui.cellStyle(Math.floor(x), Math.floor(y)) as CellPaint | null;
  }

  /** Whether `text` is somewhere on the rendered frame. */
  contains(text: string): boolean {
    return this.qui.screenContains(text);
  }

  /** Throws, printing the whole frame, unless every `texts` is on it. */
  assertText(...texts: string[]): void {
    const missing = texts.filter((text) => !this.contains(text));
    if (missing.length > 0) {
      throw new Error(`not on screen: ${JSON.stringify(missing)}\n--- screen ---\n${this.screen()}`);
    }
  }

  /** Throws, printing the whole frame, if any `texts` is on it. */
  assertNotText(...texts: string[]): void {
    const present = texts.filter((text) => this.contains(text));
    if (present.length > 0) {
      throw new Error(`unexpectedly on screen: ${JSON.stringify(present)}\n--- screen ---\n${this.screen()}`);
    }
  }

  /** The engine's own stored state for a widget id, all-`null` when the engine tracks nothing for it yet. */
  state(widgetId: string): WidgetState {
    return this.qui.widgetState(widgetId) ?? EMPTY_STATE;
  }

  // --- querying -------------------------------------------------------------

  /** The outermost widget of the last rendered frame. */
  get root(): Widget {
    if (this.rootWidget === null) {
      if (this.wire === null) {
        this.refresh();
      }
      // The activity bar is chrome, not app-rendered content: its items
      // come straight off the shell config (id/tooltip/title/active
      // state), so it is read fresh from the native side here rather than
      // staged into `this.wire` by the render callback above -- calling
      // back into the native app from inside its own render callback
      // would double-borrow it. `null`/`undefined` on a plain app with no
      // shell config.
      const activityBar =
        typeof this.qui.activityBarWire === "function" ? this.qui.activityBarWire() : null;
      const wire =
        activityBar === null || activityBar === undefined
          ? this.wire
          : [...(Array.isArray(this.wire) ? this.wire : [this.wire]), activityBar];
      this.rootWidget = buildTree(this, wire);
    }
    return this.rootWidget;
  }

  /** Every widget of the last rendered frame, in render order. */
  widgets(includeHidden = false): Widget[] {
    return this.root.walk(includeHidden);
  }

  /** The first widget matching every given term, in render order. */
  find(query: Query = {}): Widget {
    return firstMatch(this.root.walk(query.includeHidden === true), query, null);
  }

  /** Every widget matching the given terms, in render order. */
  findAll(query: Query = {}): Widget[] {
    return matches(this.root.walk(query.includeHidden === true), query);
  }

  /** `find`, but `null` instead of throwing when nothing matches. */
  query(query: Query = {}): Widget | null {
    return this.findAll(query)[0] ?? null;
  }

  /** Whether any widget matches the given terms. */
  exists(query: Query = {}): boolean {
    return this.findAll(query).length > 0;
  }

  // --- acting ---------------------------------------------------------------

  /** Pushes one raw `UiEvent` and steps the app -- the escape hatch for a shape this harness has no verb for. */
  dispatch(event: unknown): void {
    this.qui.pushEvent(event);
    this.qui.step();
    this.invalidate();
  }

  /** Presses a key with nothing focus-scoped about it -- the plain top-level `KeyPressed` a terminal delivers. */
  press(key: string, mods: Modifiers = {}): void {
    this.dispatch({ KeyPressed: { key: keyPayload(key), modifiers: wireModifiers(mods), repeat: false } });
  }

  /** Types `text` one character at a time. */
  type(text: string): void {
    for (const char of text) {
      this.press(char);
    }
  }

  /** Moves focus to a widget (or clears it with `null`). */
  focus(target: string | Widget | null): void {
    const id = target instanceof Widget ? target.id : target;
    this.dispatch({ FocusChanged: id });
  }

  /**
   * Resizes the headless grid to `width`x`height` cells and reflows -- the
   * black-box way to test a live-resize layout. Raises if either is zero
   * (`QuiApp.resize`'s own validation).
   */
  resize(width: number, height: number): void {
    this.qui.resize(width, height);
    this.step();
  }

  /**
   * Clicks one cell of the frame; the engine hit-tests it against whatever
   * actually painted there. `button` picks the mouse button (default
   * `"Left"`); `clicks: 2` sends a double-click the way a backend reports
   * one: a press and release, then a `DoubleClick` and its release.
   */
  clickAt(x: number, y: number, options: ClickOptions = {}): void {
    const position = { x, y };
    const button = options.button ?? "Left";
    const clicks = options.clicks ?? 1;
    if (clicks !== 1 && clicks !== 2) {
      throw new RangeError(`clicks must be 1 or 2, got ${clicks}`);
    }
    this.dispatch({ MouseDown: { button, position, modifiers: wireModifiers(options.modifiers) } });
    this.dispatch({ MouseUp: { button, position } });
    if (clicks === 2) {
      this.dispatch({ DoubleClick: { button, position } });
      this.dispatch({ MouseUp: { button, position } });
    }
  }

  /** Right-clicks one cell of the frame (a context-menu request). */
  rightClickAt(x: number, y: number, modifiers?: Modifiers): void {
    this.clickAt(x, y, { button: "Right", modifiers });
  }

  /** Middle-clicks one cell of the frame. */
  middleClickAt(x: number, y: number, modifiers?: Modifiers): void {
    this.clickAt(x, y, { button: "Middle", modifiers });
  }

  /** Double-clicks one cell of the frame with the left button. */
  doubleClickAt(x: number, y: number, modifiers?: Modifiers): void {
    this.clickAt(x, y, { clicks: 2, modifiers });
  }

  /**
   * Drags the left button from one cell to another: a press, a move to the
   * target, then the release. A widget that claims the press sees every
   * step; the engine delivers the move and release to it wherever they land.
   */
  dragAt(from: [number, number], to: [number, number]): void {
    this.dispatch({ MouseDown: { button: "Left", position: { x: from[0], y: from[1] }, modifiers: {} } });
    this.dispatch({ MouseMoved: { position: { x: to[0], y: to[1] }, buttons: { left: true } } });
    this.dispatch({ MouseUp: { button: "Left", position: { x: to[0], y: to[1] } } });
  }

  /** Turns the scroll wheel over one cell; positive `dy` scrolls up, as on every backend. */
  scrollAt(x: number, y: number, dy: number, dx = 0): void {
    this.dispatch({ Scroll: { position: { x, y }, delta: { x: dx, y: dy } } });
  }

  /**
   * Clicks the middle of where `text` painted on the frame, with no
   * coordinate in the test; `options` is `clickAt`'s.
   */
  clickText(text: string, nth = 0, options: ClickOptions = {}): void {
    const found = this.locateAll(text);
    const at = found[nth];
    if (at === undefined) {
      throw new WidgetNotFoundError(
        `${JSON.stringify(text)} appears ${found.length} time(s) on screen, no occurrence ${nth}` +
          `\n--- screen ---\n${this.screen()}`,
      );
    }
    this.clickAt(at[0], at[1], options);
  }

  /** Right-clicks the middle of where `text` painted on the frame (a context-menu request). */
  rightClickText(text: string, nth = 0): void {
    this.clickText(text, nth, { button: "Right" });
  }

  /** Double-clicks the middle of where `text` painted on the frame. */
  doubleClickText(text: string, nth = 0): void {
    this.clickText(text, nth, { clicks: 2 });
  }

  /**
   * The absolute rect `id` painted into this frame -- the engine's own
   * hit-test target, read from its painted-layout record rather than
   * re-derived from the text it renders. `null` when no widget painted
   * `id` this frame.
   */
  widgetRect(id: string): Rect | null {
    return (this.qui.widgetRect(id) as Rect | null) ?? null;
  }

  /** Clicks the centre of `rect`; `options` is `clickAt`'s. */
  clickRect(rect: Rect, options: ClickOptions = {}): void {
    this.clickAt(rect.x + rect.width / 2, rect.y + rect.height / 2, options);
  }

  /**
   * Clicks widget `id` through its own painted rect ({@link widgetRect}),
   * never through the text it renders -- the way `Widget.click()` clicks a
   * button. Throws `WidgetNotFoundError` when `id` painted no rect this
   * frame.
   */
  clickWidget(id: string, options: ClickOptions = {}): void {
    const rect = this.widgetRect(id);
    if (rect === null) {
      throw new WidgetNotFoundError(`no widget painted as ${JSON.stringify(id)} this frame`);
    }
    this.clickRect(rect, options);
  }

  /**
   * Switches to shell-chrome panel `id` by clicking its activity-bar row
   * -- the same real `MouseDown`/`MouseUp` round trip a user's click
   * sends, resolved through the row's own painted icon cell rather than
   * its (not on-screen in TUI) tooltip text. `id` is a top panel's or a
   * bottom item's own id (`config.panels[i].id` / `config.bottom_items[j].id`
   * in `shell.config`). Throws `WidgetNotFoundError` on a plain app with
   * no shell config, or when `id` names neither a panel nor a bottom item
   * currently on screen.
   */
  clickPanel(id: string): void {
    const rect = (this.qui.activityBarItemRect?.(id) as Rect | null | undefined) ?? null;
    if (rect === null) {
      throw new WidgetNotFoundError(`no activity-bar item ${JSON.stringify(id)} on screen`);
    }
    this.clickRect(rect);
  }

  /**
   * Clicks one button of the `Toolbar` whose own wire id is `bar`: top-level
   * item `item` of its `buttons`, or (`child` given) that item's `Group`
   * child `child`. The way `ToolbarButton.click()` clicks a toolbar button.
   * Throws `WidgetNotFoundError` when `bar`/`item`/`child` painted no rect
   * this frame.
   */
  clickToolbarButton(bar: string, item: number, child: number | null = null, options: ClickOptions = {}): void {
    const rect = (this.qui.toolbarButtonRect(bar, item, child ?? undefined) as Rect | null) ?? null;
    if (rect === null) {
      throw new WidgetNotFoundError(
        `toolbar ${JSON.stringify(bar)} painted no rect for item ${item}${child === null ? "" : ` child ${child}`} this frame`,
      );
    }
    this.clickRect(rect, options);
  }

  /** The centre cell of every place `text` painted, in reading order. */
  locateAll(text: string): Array<[number, number]> {
    const out: Array<[number, number]> = [];
    this.screenLines().forEach((line, y) => {
      let start = line.indexOf(text);
      while (start !== -1) {
        out.push([start + text.length / 2, y]);
        start = line.indexOf(text, start + 1);
      }
    });
    return out;
  }

  /**
   * `cellStyle` at the centre of where `text` painted -- `locateAll`'s own
   * cell, plus a style read, so a selection highlight, a bold header or
   * an italic preview tab is assertable by the text's own name instead of
   * a coordinate. Throws, printing the whole frame, unless `text` appears
   * at least `nth + 1` times.
   */
  styleOf(text: string, nth = 0): CellPaint | null {
    const found = this.locateAll(text);
    const at = found[nth];
    if (at === undefined) {
      throw new WidgetNotFoundError(
        `${JSON.stringify(text)} appears ${found.length} time(s) on screen, no occurrence ${nth}` +
          `\n--- screen ---\n${this.screen()}`,
      );
    }
    return this.cellStyle(at[0], at[1]);
  }

  /** Pumps one event-loop iteration without pushing anything. */
  step(): boolean {
    const result = this.qui.step();
    this.invalidate();
    return result;
  }

  /**
   * Advances `this.app`'s own tick throttle by `n` whole `tickInterval`s
   * and steps once per advance, so a registered `onTick` fires exactly `n`
   * times -- the deterministic way to test time-driven state (a toast's
   * countdown, an export's progress bar, a spinner's frame) with no real
   * sleep. Needs `this.app` to be a `quadraui/app` `App` (or subclass)
   * built with `onTick` set; throws for a bare `QuiApp`, or an `App` with
   * no `onTick`, neither of which has a tick throttle to advance.
   *
   * Pins `this.app`'s clock via `setTestClockMs`, which only resets the
   * throttle's own "last ran at" anchor the first time this moves it off
   * the real wall clock (see that method's own doc) -- so calling this more
   * than once in the same test keeps advancing the same virtual timeline
   * rather than re-arming "due immediately" every time, and `onTick` fires
   * once per call here, not once per call ever since the first.
   */
  tick(n = 1): boolean {
    const setTestClockMs = (this.app as { setTestClockMs?: (ms: number | undefined) => void }).setTestClockMs;
    const intervalMs = (this.app as { tickIntervalMs?: number }).tickIntervalMs;
    const hasOnTick = (this.app as { hasOnTick?: boolean }).hasOnTick;
    if (setTestClockMs === undefined || !intervalMs || !hasOnTick) {
      throw new TypeError(
        "Harness.tick needs a quadraui/app App built with onTick set -- " +
          "a bare QuiApp, or an App with no onTick, has no tick throttle to advance",
      );
    }
    let now = (this.app as { _testClockMs?: number })._testClockMs ?? 0;
    let result = true;
    for (let i = 0; i < Math.max(n, 0); i += 1) {
      now += intervalMs;
      setTestClockMs.call(this.app, now);
      result = this.qui.step();
      this.invalidate();
    }
    return result;
  }

  /**
   * Releases what the wrapped app holds outside this process's own
   * control -- today, the hot-reload watcher timer, so a test that enabled
   * it does not leak the timer into the rest of the run. Call it from the
   * test runner's own teardown (`node:test`'s `after`). Safe to call more
   * than once.
   */
  close(): void {
    this.app.disableHotReload?.();
  }
}

/**
 * Wraps a running app for querying and driving from a test. Pass an `App`
 * from `./app` on its own, or a plain `QuiApp` together with the same
 * `render` callable it was constructed with.
 */
export function harness(app: unknown, options: HarnessOptions = {}): Harness {
  return new Harness(app, options);
}

// --- building the widget tree out of one rendered frame ----------------------

function roleOf(node: Record<string, unknown>): string | null {
  const roles = Object.keys(node).filter((key) => !META_KEYS.has(key));
  return roles.length === 1 ? (roles[0] as string) : null;
}

function buildTree(harnessRef: Harness, wire: unknown): Widget {
  const root = new Widget(harnessRef, "frame", {}, null, true);
  appendNode(harnessRef, root, wire, true);
  return root.children.length === 1 ? (root.children[0] as Widget) : root;
}

function appendNode(harnessRef: Harness, parent: Widget, node: unknown, visible: boolean): void {
  if (node === null || node === undefined) {
    return;
  }
  if (Array.isArray(node)) {
    for (const item of node) {
      appendNode(harnessRef, parent, item, visible);
    }
    return;
  }
  if (typeof node !== "object") {
    return;
  }
  const record = node as Record<string, any>;
  const role = roleOf(record);
  if (role === null) {
    return;
  }
  const payload = record[role];
  const id = (typeof payload === "object" && payload !== null ? payload.id : undefined) ?? record.id ?? null;
  const widget = new Widget(harnessRef, role, payload, id, visible);
  parent.children.push(widget);
  if (CONTAINER_ROLES.has(role)) {
    appendChildren(harnessRef, widget, role, payload, visible);
  }
}

function appendChildren(harnessRef: Harness, widget: Widget, role: string, payload: any, visible: boolean): void {
  if (role === "row" || role === "column") {
    appendNode(harnessRef, widget, payload, visible);
  } else if (role === "split") {
    appendNode(harnessRef, widget, payload.first, visible);
    appendNode(harnessRef, widget, payload.second, visible);
  } else if (role === "sidebar_panel") {
    if (payload.toolbar !== undefined && payload.toolbar !== null) {
      appendNode(harnessRef, widget, { toolbar: payload.toolbar }, visible);
    }
    appendNode(harnessRef, widget, payload.content, visible);
  } else if (role === "tabs") {
    const active = widget.activeIndex;
    (payload.tabs ?? []).forEach((entry: any, index: number) => {
      const before = widget.children.length;
      appendNode(harnessRef, widget, entry.content, visible && index === active);
      for (const child of widget.children.slice(before)) {
        child.tabIndex = index;
      }
    });
  } else if (role === "split_tree") {
    appendSplitTree(harnessRef, widget, payload.root, visible);
  } else if (role === "activity_bar") {
    // Each panel/bottom item becomes its own addressable `activity_item`
    // widget -- `find({ id: "panel:pipeline" })`, or by its tooltip/title
    // text -- instead of only the bar's single-cell glyph `clickText` hits.
    for (const item of [...(payload.top_items ?? []), ...(payload.bottom_items ?? [])]) {
      appendNode(harnessRef, widget, { activity_item: item }, visible);
    }
  }
}

function appendSplitTree(harnessRef: Harness, widget: Widget, node: any, visible: boolean): void {
  if (typeof node !== "object" || node === null) {
    return;
  }
  if (node.leaf !== undefined) {
    appendNode(harnessRef, widget, node.leaf, visible);
    return;
  }
  if (typeof node.split === "object" && node.split !== null) {
    appendSplitTree(harnessRef, widget, node.split.first, visible);
    appendSplitTree(harnessRef, widget, node.split.second, visible);
  }
}
