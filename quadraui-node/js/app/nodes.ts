// Typed node constructors: small functions that build a `Node` -- a tiny,
// backend-agnostic description of one layout-tree element -- instead of a
// raw wire dict. Each constructor takes the same fields the matching
// `../wire` type names, plus an options object carrying whichever `on*`
// callback keys the element's own `UiEvent` shapes can raise (see
// `./runtime.ts` for how those get dispatched). `Node.build` closes over
// everything except its children, so `./runtime.ts`'s `walk` only has to
// resolve children and an id before calling it.
//
// A constructor's payload parameters (`rows`, `columns`, `style`, ...) are
// typed against the generated wire types (`../wire.d.ts`) directly, rather
// than left as `unknown`/a bare object -- a malformed one is still rejected
// only at the native extension's own decode step, but a caller's own editor
// catches a typo before that.

import type {
  Accelerator,
  BreadcrumbsOverflow,
  ButtonIconPosition,
  ButtonVariant,
  DividerValue,
  Cell as CellDescriptor,
  Chart as ChartDescriptor,
  ChartKind,
  Chat as ChatDescriptor,
  ChatEvent,
  ChatRole,
  CellEditMode,
  CellEditState,
  Color,
  Column as ColumnDescriptor,
  CommandCenterTarget,
  ContextMenuItem as ContextMenuItemDescriptor,
  ControlWidth,
  Crumb as CrumbDescriptor,
  CursorShape,
  DataRow as DataRowDescriptor,
  DiffEditability,
  DiffHunk as DiffHunkDescriptor,
  DiffMode,
  DiffPane,
  DropTargetValue,
  EditorHit,
  EditorSelection,
  EditorStyledSpan,
  FormSpacing,
  HeaderAction as HeaderActionDescriptor,
  Icon,
  IconGridItem as IconGridItemDescriptor,
  ImageFit,
  ImageSource,
  ItemsWindow,
  LabelAlign,
  LabelPosition,
  LayoutScrollPayload,
  ListItem as ListItemDescriptor,
  MenuDef as MenuDefDescriptor,
  Modifiers,
  MouseButton,
  PaddingValue,
  PaletteItem as PaletteItemDescriptor,
  PaletteMode,
  PalettePreview as PalettePreviewDescriptor,
  Point,
  PointerKind,
  RadioOption as RadioOptionDescriptor,
  Rect,
  RowAlign,
  ScrollAxis,
  ClassValue,
  SectionSize,
  SelectionMode,
  Series as SeriesDescriptor,
  SortDirection,
  StatusBarSegment,
  StyledText,
  StyleValue,
  TabBarSegment as TabBarSegmentDescriptor,
  TabChrome as TabChromeDescriptor,
  TabItem as TabItemDescriptor,
  TerminalCell as TerminalCellDescriptor,
  TerminalScrollbar as TerminalScrollbarDescriptor,
  TextDisplayLine as TextDisplayLineDescriptor,
  ToolbarButton as ToolbarButtonDescriptor,
  ToolbarOrientation,
  ToolbarOverflow,
  Toolbar as ToolbarDescriptor,
  ToolbarVAlign,
  TreeRow as TreeRowDescriptor,
  TreeRowActions,
  TreeStyle,
  TreeTableControllerNode as TreeTableControllerNodeDescriptor,
  ValidationState,
  WidgetId,
} from "../wire";

/**
 * `../index`'s own `chatApply`, required lazily (only the first time
 * {@link ChatModel.apply} actually runs) rather than imported at the top
 * of this module -- this file's node constructors carry no other
 * dependency on the napi binding, and `./runtime.ts` imports this module
 * for its types and `_setCurrentMenuViews` alone (never for `Chat`/
 * `ChatModel`), so a static top-of-file import here would force every
 * `runtime.ts` caller, including a stub-backed test with no napi addon
 * loaded, through this binding too.
 */
function chatApply(chat: ChatDescriptor, event: ChatEvent): ChatDescriptor {
  return (require("../index") as typeof import("../index")).chatApply(chat, event);
}

/** A row path: the index at each tree depth. */
type TreePath = number[];

/**
 * A renderable value: a {@link Node}, a `Component` (duck-typed through
 * {@link ComponentLike} -- this module never imports `./component.ts`, so
 * there is no import cycle), a raw wire object/`null`/`undefined` (passed
 * through unchanged, the escape hatch into the lower-level API), or an
 * array of any of those (a repeated child slot, e.g. {@link Tabs}' own
 * `tabs`).
 */
export type Renderable =
  | Node
  | ComponentLike
  | Record<string, unknown>
  | null
  | undefined
  | Renderable[];

/**
 * The structural shape `./runtime.ts`'s `walk` needs out of a `Component`
 * instance -- matched by duck typing (an `instanceof` check would need an
 * import this module deliberately avoids). `./component.ts`'s `Component`
 * class satisfies this shape exactly.
 */
export interface ComponentLike {
  key?: unknown;
  initialState(): Record<string, unknown>;
  view(state: Record<string, unknown>): Renderable;
  /**
   * Optional: called once per surviving state slot on the first render
   * after `App` hot-reloads this component's code (see `./hotReload.ts`),
   * returning the state object the reloaded `view(state)` sees from then
   * on. Left undefined, `walk` merges in any key the current
   * `initialState()` has that the surviving state lacks.
   */
  migrateState?(state: Record<string, unknown>): Record<string, unknown>;
}

/**
 * One layout-tree element awaiting an id and a place in the tree. `kind` is
 * cosmetic (debugging only); `children` maps each named child slot this
 * node has (`"first"`/`"second"` for {@link Split}, `"tabs"` for
 * {@link Tabs}, ...) to whatever {@link Renderable} was passed in.
 * `callbacks` names the `on*` options keys this node's own constructor was
 * given, by the same name `./runtime.ts`'s event-dispatch table looks them
 * up under. `build(resolvedId, resolvedChildren)` returns the wire object:
 * every constructor below supplies its own closure, so a `Node` itself
 * never needs to know the wire shape of anything but its own children
 * slots.
 */
export interface Node {
  kind: string;
  id: string | null;
  callbacks: Readonly<Record<string, (...args: unknown[]) => void>>;
  children: Readonly<Record<string, Renderable>>;
  build(resolvedId: string, resolvedChildren: Record<string, unknown>): Record<string, unknown>;
  /**
   * Extra id -> callbacks registrations this node owns besides its own
   * `id`/`callbacks` -- {@link Form}'s own per-field `on_change`/`on_submit`,
   * keyed by each field's own wire id rather than the `Form`'s. Takes the
   * resolved node id (the same value `build`'s own first parameter gets) so
   * a field with no explicit id can derive its auto-id from it. `./runtime.ts`'s
   * `walk` merges every entry this returns into the same registry
   * `callbacks` populates, so a later dispatch looks a field id up exactly
   * the way it looks up any other widget id.
   */
  extraCallbacks?(resolvedId: string): Readonly<Record<string, Readonly<Record<string, AnyCallback>>>>;
  /** The `size`/`min`/`max` sibling keys this node carries as a `Column`/`Row` child (see {@link LayoutOptions}), merged into the built object. */
  layout?: Readonly<Record<string, unknown>>;
  /**
   * Set from {@link LayoutOptions.autoFocus}. `./runtime.ts`'s `walk`
   * collects every resolved id carrying this flag; `App._renderOnce` moves
   * keyboard focus there (via `actions.setFocus`) the first render pass
   * this id appears in, and never again for that same id -- see
   * {@link LayoutOptions.autoFocus}'s own doc for the full contract.
   */
  autoFocus?: boolean;
}

type AnyCallback = (...args: unknown[]) => void;

/**
 * How much of its parent `Column`/`Row` a child takes along the stack's main
 * axis: a `number` is a fixed size in portable pixels (a TUI cell is 8 px
 * wide and 16 px tall, so `size: 32` is two rows of a `Column` on TUI),
 * `"30%"` a share of the parent, `"2fr"` a weight shared out of what is
 * left, `"content"` the child's natural size, and omitted an equal share of
 * what is left. A raw wire `SectionSize` (`{Weight: 2}`, `"Content"`) passes
 * through unchanged.
 */
export type SizeSpec = number | "content" | `${number}%` | `${number}fr` | SectionSize;

/**
 * Per-child sizing every node constructor except `Slider` (whose `min`/`max`
 * are its value range) accepts: `size` (a {@link SizeSpec}) and a
 * `min`/`max` clamp on the resolved size, in the same portable pixels.
 */
export interface LayoutOptions {
  size?: SizeSpec;
  min?: number;
  max?: number;
  /**
   * Declarative initial focus: moves keyboard focus to this node the first
   * render pass its resolved id appears in, then never again for that same
   * id -- a one-shot `actions.setFocus(id)`, queued from inside
   * `./runtime.ts`'s render pass the same way any other `QuiAppActions`
   * call is, so it is safe even on a node's very first render (the
   * priming `qui.screen()` call `App`'s constructor makes).
   *
   * This is declarative, unlike a leaf's own `hasFocus` option (`TextField`,
   * `Password`, `Tree`, ...): `hasFocus` only paints the cursor/highlight a
   * backend draws for "this widget is focused" -- it carries no keyboard
   * routing of its own, so typing still goes nowhere until something moves
   * real focus there (a click, Tab, `FocusChanged`, or this). `autoFocus`
   * is that "something" for the common "open this view with the cursor
   * already in the first field" case, without a host needing its own
   * `onEvent`/first-render bookkeeping to call `App.actions.setFocus` by
   * hand. An id with no tab stop this frame is corrected back to "nothing
   * focused" by the next render, the same outcome a stale `setFocus` id
   * has.
   */
  autoFocus?: boolean;
  /**
   * An inline style override, scoped to this node's own subtree -- the
   * wire's `"style"` sibling key (`quadraui-binding-core`'s
   * `StyleValue`), keyed by the same snake_case `Theme`/`Style` tokens the
   * wire itself uses (`accent_bg`, `fg`, `font_family`, ...). Wins over
   * any resolved `class` set on the same node. On TUI, colour tokens
   * apply as the cell's fg/bg/border; a font key only takes effect on a
   * backend whose painter reads fonts at all (GTK/macOS/Win) -- a TUI
   * cell has no font slot, so `font_family`/`font_size`/`font_weight`
   * are accepted but silently have no visible effect there. `Tree` is the
   * one node that takes this as `styleOverride` -- its `style` is the
   * tree's own chrome (`TreeStyle`).
   */
  style?: StyleValue;
  /**
   * One or more names from a style set this app registered with
   * `App.defineStyle`, resolved against the current theme and merged
   * under any inline `style` on the same node -- the wire's `"class"`
   * sibling key. A single name and a list of names are both accepted,
   * the same shape as the wire's own `ClassValue`.
   */
  class?: ClassValue;
}

/** {@link SizeSpec} -> the wire `SectionSize` the stack solver reads. */
function sizeWire(size: SizeSpec): SectionSize {
  if (typeof size === "number") {
    if (!Number.isInteger(size) || size < 0) {
      throw new TypeError(`size must be a whole number of pixels, not ${size}`);
    }
    return { Fixed: size };
  }
  if (typeof size === "object" && size !== null) {
    return size;
  }
  if (typeof size === "string") {
    const text = size.trim();
    if (text === "Content" || text === "EqualShare") return text;
    if (text === "content") return "Content";
    const percent = /^(\d+(?:\.\d+)?)%$/.exec(text);
    if (percent) return { Percent: Number(percent[1]) / 100 };
    const weight = /^(\d+(?:\.\d+)?)fr$/.exec(text);
    if (weight) return { Weight: Number(weight[1]) };
  }
  throw new TypeError(`size must be a number, "N%", "Nfr", "content" or a wire SectionSize, not ${JSON.stringify(size)}`);
}

/** Records `options`' own `size`/`min`/`max`/`autoFocus`/`style`/`class` on `node`. */
function sized(node: Node, options: LayoutOptions): Node {
  const layout: Record<string, unknown> = {};
  if (options.size !== undefined) layout.size = sizeWire(options.size);
  if (options.min !== undefined) layout.min = options.min;
  if (options.max !== undefined) layout.max = options.max;
  if (options.style !== undefined) layout.style = options.style;
  if (options.class !== undefined) layout.class = options.class;
  if (options.autoFocus) {
    node = { ...node, autoFocus: true };
  }
  return Object.keys(layout).length === 0 ? node : { ...node, layout };
}

function callbacksFrom(named: Record<string, AnyCallback | undefined>): Record<string, AnyCallback> {
  const result: Record<string, AnyCallback> = {};
  for (const [name, fn] of Object.entries(named)) {
    if (fn !== undefined) {
      result[name] = fn;
    }
  }
  return result;
}

/**
 * A leaf's generic draggable/drop-target gesture options -- a
 * `DragGestureWireEvent` independent of whatever row-level click/selection
 * semantics that same leaf's own other `on*` options document; both fire
 * for the same press. Mixed into {@link TableOptions}, {@link
 * TreeTableOptions}, {@link ListOptions} and {@link IconGridOptions}.
 */
export interface DragRoleOptions {
  /** Arms this leaf as a drag source. */
  draggable?: boolean;
  /**
   * Arms this leaf as a drop target: `true` (or the explicit `"widget"`)
   * for the leaf as a whole, `"rows"` to address whichever row the
   * pointer lands on -- `onDragOver`'s/`onDrop`'s own `targetIdx`.
   */
  dropTarget?: DropTargetValue;
  /** An arbitrary string tag a binding reads back off the drag this leaf starts. */
  dragPayloadKind?: string;
  /**
   * Fires once a drag starts on this leaf (`DragGestureWireEvent::DragStarted`).
   * `indices` is this leaf's full current multi-selection when the pressed
   * row was already part of it, else just the pressed row.
   */
  onDragStart?: (indices: number[]) => void;
  /**
   * Fires each time the pointer enters this leaf while a drag from
   * elsewhere is still armed (`DragGestureWireEvent::DragOver`), once per
   * target change rather than on every `MouseMoved` pixel. `targetIdx` is
   * the row under the pointer, or `null` for a `dropTarget: "widget"` leaf
   * (or any other non-row sub-part).
   */
  onDragOver?: (targetIdx: number | null, modifiers: Modifiers) => void;
  /**
   * Fires once, on release over this leaf while it is a valid drop target
   * (`DragGestureWireEvent::Dropped`). `sourceId` is the dragged leaf's own
   * id, `indices` its dragged selection, `targetIdx` the row the gesture
   * landed on here -- the same address `onDragOver`'s own carries.
   */
  onDrop?: (sourceId: string, indices: number[], targetIdx: number | null, modifiers: Modifiers) => void;
}

/**
 * Merges `draggable`/`dropTarget`/`dragPayloadKind` into a leaf's own
 * outer wire object, in place, as siblings of `id` and the one
 * widget-kind key -- the shape the wire decoder's `LeafCommon` requires
 * for all three keys. Leaf-only: a container (`Split`/`Column`/`Row`/
 * `Tabs`/`SidebarPanel`/`Scroll`/`split_tree`/`grid`) rejects any of them
 * with a hard decode error, so this is only ever called from a leaf
 * node's own `build`.
 */
function dragRoleWire(wire: Record<string, unknown>, options: DragRoleOptions): void {
  if (options.draggable !== undefined) wire.draggable = options.draggable;
  if (options.dropTarget !== undefined) wire.drop_target = options.dropTarget;
  if (options.dragPayloadKind !== undefined) wire.drag_payload_kind = options.dragPayloadKind;
}

/**
 * The `on_drag_start`/`on_drag_over`/`on_drop` trio {@link
 * DragRoleOptions} carries, as a {@link callbacksFrom}-shaped fragment --
 * shared across every leaf constructor that mixes it in, rather than each
 * one repeating the same three lines.
 */
function dragRoleCallbacks(options: DragRoleOptions): Record<string, AnyCallback | undefined> {
  return {
    on_drag_start: options.onDragStart as AnyCallback | undefined,
    on_drag_over: options.onDragOver as AnyCallback | undefined,
    on_drop: options.onDrop as AnyCallback | undefined,
  };
}

// --- composition: split / column / row / sidebarPanel / scroll / tabs -----

export interface SplitOptions extends LayoutOptions {
  id?: string;
  orientation?: "horizontal" | "vertical";
  ratio?: number;
  firstMin?: number;
  secondMin?: number;
  /**
   * The divider's line family on a cell grid: `"square"` (the default)
   * and `"rounded"` paint `│`/`─`, `"double"` paints `║`/`═`, `"heavy"`
   * paints `┃`/`━`. Pixel backends paint their thin sash regardless.
   */
  divider?: DividerValue;
  /**
   * Fires for each move of this divider's drag (`SplitDividerDragged`),
   * after the framework has already applied it -- for an app that
   * persists the layout, or pins `ratio` from its own state.
   */
  onResize?: (ratio: number) => void;
}

/**
 * A resizable two-pane divider. `ratio` is read back as *uncontrolled* from
 * the second frame on as long as every render resends the same literal --
 * a user drag then persists in the framework's own widget-state store with
 * no state this layer needs to track; see `QuiApp.widgetState`'s own doc.
 */
export function Split(first: Renderable, second: Renderable, options: SplitOptions = {}): Node {
  const { id = null, orientation = "horizontal", ratio = 0.5, firstMin, secondMin, divider, onResize } = options;

  function build(nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      orientation,
      ratio,
      first: children.first,
      second: children.second,
    };
    if (firstMin !== undefined) payload.first_min = firstMin;
    if (secondMin !== undefined) payload.second_min = secondMin;
    if (divider !== undefined) payload.divider = divider;
    return { split: payload };
  }

  const callbacks = callbacksFrom({
    // `SplitDividerDragged` carries a `split_index` for every split kind
    // (`SplitTree`'s own pre-order index among its dividers); a plain
    // `Split` has exactly one divider, so it's dropped here.
    on_resize: onResize !== undefined ? ((_splitIndex: number, ratio: number) => onResize(ratio)) as AnyCallback : undefined,
  });
  return sized({ kind: "split", id, callbacks, children: { first, second }, build }, options);
}

/**
 * One `SplitTree` node: a leaf pane (built by {@link SplitTreeLeaf}) or a
 * nested split (built by {@link SplitTreeSplit}) -- never constructed
 * directly.
 */
export type SplitTreeSpec =
  | { readonly isLeaf: true; readonly content: Renderable }
  | {
      readonly isLeaf: false;
      readonly first: SplitTreeSpec;
      readonly second: SplitTreeSpec;
      readonly orientation: "horizontal" | "vertical";
      readonly ratio: number;
      readonly divider?: DividerValue;
    };

/** A {@link SplitTree} pane holding `content`. */
export function SplitTreeLeaf(content: Renderable): SplitTreeSpec {
  return { isLeaf: true, content };
}

export interface SplitTreeSplitOptions {
  orientation?: "horizontal" | "vertical";
  ratio?: number;
  /** Same line family {@link SplitOptions.divider} documents. */
  divider?: DividerValue;
}

/**
 * A {@link SplitTree} divider between two sub-trees (each a
 * {@link SplitTreeLeaf} or another {@link SplitTreeSplit}). `ratio` is the
 * first side's share, read back as uncontrolled the same way {@link Split}'s
 * own `ratio` is.
 */
export function SplitTreeSplit(first: SplitTreeSpec, second: SplitTreeSpec, options: SplitTreeSplitOptions = {}): SplitTreeSpec {
  const { orientation = "horizontal", ratio = 0.5, divider } = options;
  return { isLeaf: false, first, second, orientation, ratio, divider };
}

/** Collects every leaf's `content`, in pre-order, into `out`. */
function splitTreeLeaves(spec: SplitTreeSpec, out: Renderable[]): void {
  if (spec.isLeaf) {
    out.push(spec.content);
    return;
  }
  splitTreeLeaves(spec.first, out);
  splitTreeLeaves(spec.second, out);
}

/**
 * `spec` -> the wire `SplitTreeNode`, substituting each leaf's resolved
 * child (from `leaves`, in the same pre-order `splitTreeLeaves` walked) for
 * its own unresolved `content`. `cursor` is a one-element array used as a
 * mutable index across the recursion.
 */
function splitTreeWire(spec: SplitTreeSpec, leaves: unknown[], cursor: [number]): Record<string, unknown> {
  if (spec.isLeaf) {
    const leaf = leaves[cursor[0]];
    cursor[0] += 1;
    return { leaf };
  }
  const payload: Record<string, unknown> = {
    orientation: spec.orientation,
    ratio: spec.ratio,
    first: splitTreeWire(spec.first, leaves, cursor),
    second: splitTreeWire(spec.second, leaves, cursor),
  };
  if (spec.divider !== undefined) payload.divider = spec.divider;
  return { split: payload };
}

export interface SplitTreeOptions extends LayoutOptions {
  id?: string;
  /**
   * Fires for each move of any divider's drag (`SplitDividerDragged`),
   * where `splitIndex` is the pre-order index of the dragged
   * {@link SplitTreeSplit} node among `root`'s own splits.
   */
  onResize?: (splitIndex: number, ratio: number) => void;
}

/**
 * An N-pane tiling layout (`split_tree`): `root` is a
 * {@link SplitTreeLeaf}`(content)` or a {@link SplitTreeSplit}`(first,
 * second, options)` nesting more of either. Every divider is draggable; a
 * drag persists in the framework's widget-state store the same way
 * {@link Split}'s does.
 */
export function SplitTree(root: SplitTreeSpec, options: SplitTreeOptions = {}): Node {
  const { id = null, onResize } = options;

  const leaves: Renderable[] = [];
  splitTreeLeaves(root, leaves);

  function build(nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    return { split_tree: { id: nodeId, root: splitTreeWire(root, children.leaves as unknown[], [0]) } };
  }

  const callbacks = callbacksFrom({ on_resize: onResize as AnyCallback | undefined });
  return sized({ kind: "split_tree", id, callbacks, children: { leaves }, build }, options);
}

export interface ColumnOptions extends LayoutOptions {
  padding?: PaddingValue;
  margin?: number;
  gap?: number;
}

/**
 * Drops the `null`/`undefined` slots a walked items array carries for each
 * `null`/`undefined` {@link Renderable} entry -- `Column`/`Row` take
 * `Renderable[]`, which permits those, so `cond ? Text("x") : null` is a
 * valid item and must not reach the wire as a hole the Rust decoder then
 * rejects for not being an object.
 */
function compactChildren(items: unknown[]): unknown[] {
  return items.filter((item) => item !== null && item !== undefined);
}

/**
 * A vertical stack. Unaddressable on the wire (`LayoutColumnNode` has no
 * `id` of its own), so it never takes callbacks. `items` is a plain array
 * rather than Python's variadic `*items` -- the idiomatic TS shape here,
 * since an options object (this constructor's own `padding`/`margin`/
 * `gap`) can't follow a rest parameter.
 */
export function Column(items: Renderable[], options: ColumnOptions = {}): Node {
  const { padding, margin, gap } = options;

  function build(_nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    const wire: Record<string, unknown> = { column: compactChildren(children.items as unknown[]) };
    if (padding !== undefined) wire.padding = padding;
    if (margin !== undefined) wire.margin = margin;
    if (gap !== undefined) wire.gap = gap;
    return wire;
  }

  return sized({ kind: "column", id: null, callbacks: {}, children: { items: [...items] }, build }, options);
}

export interface RowOptions extends LayoutOptions {
  padding?: PaddingValue;
  margin?: number;
  gap?: number;
}

/** A horizontal stack -- {@link Column}'s sibling, same unaddressable shape. */
export function Row(items: Renderable[], options: RowOptions = {}): Node {
  const { padding, margin, gap } = options;

  function build(_nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    const wire: Record<string, unknown> = { row: compactChildren(children.items as unknown[]) };
    if (padding !== undefined) wire.padding = padding;
    if (margin !== undefined) wire.margin = margin;
    if (gap !== undefined) wire.gap = gap;
    return wire;
  }

  return sized({ kind: "row", id: null, callbacks: {}, children: { items: [...items] }, build }, options);
}

export interface SidebarPanelOptions extends LayoutOptions {
  id?: string;
  toolbar?: ToolbarDescriptor;
  toolbarHeight?: number;
}

/**
 * A reserved-top-slot chrome wrapper -- `toolbar` is a raw
 * `ToolbarDescriptor` (build one with {@link Toolbar}), not a child `Node`:
 * it paints above `content` but isn't itself a layout-tree child.
 */
export function SidebarPanel(content: Renderable, options: SidebarPanelOptions = {}): Node {
  const { id = null, toolbar, toolbarHeight } = options;

  function build(nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, content: children.content };
    if (toolbar !== undefined) payload.toolbar = toolbar;
    if (toolbarHeight !== undefined) payload.toolbar_height = toolbarHeight;
    return { sidebar_panel: payload };
  }

  return sized({ kind: "sidebar_panel", id, callbacks: {}, children: { content }, build }, options);
}

export interface ScrollOptions extends LayoutOptions {
  id?: string;
  axis?: LayoutScrollPayload["axis"];
  offset?: LayoutScrollPayload["offset"];
  showScrollbar?: boolean;
  padding?: PaddingValue;
  margin?: number;
}

/**
 * A scrollable viewport around a single `content` subtree, built on
 * `quadraui::ScrollView`. `axis` picks which dimension scrolls (defaults
 * to `"vertical"`); `offset` is the same controlled/uncontrolled
 * surface-pixel scroll position `scrollOffset` is elsewhere -- omit it to
 * let the framework own the position across frames (mouse wheel,
 * PageUp/PageDown, a scrollbar drag), or pass it on every render to pin
 * it from the app's own state. `padding`/`margin` inset the viewport
 * before `content` is measured/painted; there's no `gap` -- a scroll has
 * only one content subtree, nothing to space it from.
 *
 * `showScrollbar`, on either axis: omitted, the bar is painted along the
 * scrolling edge whenever the content overflows. `true` also makes the
 * pane itself a Tab stop (and clickable to focus) that the arrow keys
 * along `axis`, PageUp/PageDown and Home/End scroll, as
 * a Rust `TextDisplay` with `show_scrollbar` does. `false` paints no bar and gives
 * its gutter back to the content.
 */
export function Scroll(content: Renderable, options: ScrollOptions = {}): Node {
  const { id = null, axis, offset, showScrollbar, padding, margin } = options;

  function build(nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, content: children.content };
    if (axis !== undefined && axis !== "vertical") payload.axis = axis;
    if (offset !== undefined) payload.offset = offset;
    if (showScrollbar !== undefined) payload.show_scrollbar = showScrollbar;
    const wire: Record<string, unknown> = { scroll: payload };
    if (padding !== undefined) wire.padding = padding;
    if (margin !== undefined) wire.margin = margin;
    return wire;
  }

  return sized({ kind: "scroll", id, callbacks: {}, children: { content }, build }, options);
}

export interface TabSpec {
  content: Renderable;
  title: string;
  id?: string;
  closable?: boolean;
  isDirty?: boolean;
  isPreview?: boolean;
  icon?: Icon;
}

export interface TabOptions {
  title: string;
  id?: string;
  closable?: boolean;
  isDirty?: boolean;
  isPreview?: boolean;
  /**
   * Leading icon painted before the tab's title -- the wire's
   * `LayoutTabEntryNode.icon`, which lands on `TabBar.icons` (a list
   * parallel to `TabBar.tabs`, index-aligned with {@link Tabs}'s own
   * `tabs` array). Omit it (the default) to leave this tab plain; a tab
   * with no `icon` never shifts the icons of the tabs around it.
   */
  icon?: Icon;
}

/**
 * One {@link Tabs} entry. `id` defaults to `"<tabsId>:tab:<index>"` if
 * omitted -- stable across re-render as long as this tab's position among
 * its siblings doesn't change, the same rule `Node`'s own auto-id follows.
 */
export function Tab(content: Renderable, options: TabOptions): TabSpec {
  const { title, id, closable, isDirty, isPreview, icon } = options;
  return { content, title, id, closable, isDirty, isPreview, icon };
}

export interface TabsOptions extends LayoutOptions {
  id?: string;
  closable?: boolean;
  /**
   * Pins which tab paints active, both the strip's own highlight and the
   * content pane -- the wire's `LayoutTabsPayload.selected`. Omit it (the
   * default) to leave this tab group uncontrolled: a click persists which
   * tab is active in the framework's own widget-state store, and this
   * node never overrides it. Pass it on every render (updating it from
   * {@link TabsOptions.onActivate} too, so a real click's own choice and
   * this pinned value never fight) to drive which tab is active from the
   * app's own state instead -- the one way to focus a tab programmatically
   * (e.g. "open this folder and switch to its tab") without a framework
   * method for applying that one click outcome directly into widget state
   * the way `quadraui-py`'s `QuiAppActions.apply_tab_activated` does.
   */
  activeIndex?: number;
  /**
   * Index of the first visible tab when the strip overflows -- the wire's
   * `LayoutTabsPayload.scroll_offset`. Omit it (the default, `0`) to let
   * the strip's own layout correct a stale value toward whichever tab is
   * active, the same `TabBar::fit_active_scroll_offset` behaviour the
   * standalone `tab_bar` leaf gets.
   */
  scrollOffset?: number;
  /**
   * Index into `tabs` of the keyboard-focused tab, independent of
   * {@link TabsOptions.activeIndex} -- the wire's
   * `LayoutTabsPayload.focused_index`. Paints a focus-visible ring
   * (reverse-video on TUI) on that tab via `TabChrome.focused_index`;
   * never activates it. Omit it to paint no focus ring at all.
   */
  focusedIndex?: number;
  /**
   * Active-tab framing (e.g. a bracket frame) and the close-glyph
   * separator -- the wire's `LayoutTabsPayload.chrome`, the same
   * {@link TabChromeDescriptor} shape the standalone `tab_bar` leaf's own
   * `chrome` field takes. Its own `focused_index` is accepted but ignored:
   * {@link TabsOptions.focusedIndex} is this node's one way to request the
   * focus ring.
   */
  chrome?: TabChromeDescriptor;
  rightSegments?: TabBarSegmentDescriptor[];
  activeAccent?: Color;
  compact?: boolean;
  /**
   * When `false`, suppresses every tab's close button (`×`/`●`) -- the
   * wire's `LayoutTabsPayload.closable`, the same bar-wide switch
   * {@link TabsOptions.closable} already writes (`show_tab_close` on the
   * raw `TabBar` descriptor). A clearer name for that one switch; set
   * either, not both -- `closable` wins if both are present.
   */
  showTabClose?: boolean;
  onClose?: (index: number) => void;
  onActivate?: (index: number) => void;
  /**
   * Fires once a tab drag completes (`TabReordered`), with the drag's own
   * start and end indices. Like `onActivate`/`onClose`, the widget's own
   * strip already reflects the drag by the time this fires -- the caller
   * still owns `tabs` and reorders its own list to keep the next render in
   * sync.
   */
  onReorder?: (fromIndex: number, toIndex: number) => void;
  /** Fires on `TabBarEvent::ButtonClicked` -- a click on a `rightSegments` entry, with that segment's own `id`. Never activates or closes a tab. */
  onButtonClick?: (id: WidgetId) => void;
  /**
   * Fires on a right-click on a tab's body (`TabBarEvent::ContextMenuRequested`)
   * with that tab's index and the click's position, in the coordinates the
   * tab strip was laid out in. Never activates or closes the tab itself --
   * the caller opens its own context menu and, if that menu closes other
   * tabs or pins this one, applies that back onto `tabs`.
   */
  onContextMenu?: (index: number, position: Point) => void;
  /**
   * Fires on a middle-click on a tab's body (`TabBarEvent::TabMiddleClicked`)
   * with that tab's index -- the conventional "close this tab" gesture.
   * Like `onClose`, the widget's own strip doesn't remove the tab itself;
   * the caller still owns `tabs`.
   */
  onMiddleClick?: (index: number) => void;
}

/**
 * A closable tab strip. Which tab is *active* is framework-owned widget
 * state by default (a click already applies `TabActivated` before this
 * layer's own `onActivate` would even see it) -- `onActivate` exists for
 * the rarer case an app wants to react to the switch itself (logging,
 * say), not to pin the index back into this node; see `Node` callbacks
 * for how it is looked up. `onClose` fires on the tab's own `TabClosed`;
 * this node never removes the tab itself -- the caller still owns `tabs`.
 */
export function Tabs(tabs: TabSpec[], options: TabsOptions = {}): Node {
  const {
    id = null,
    closable,
    showTabClose,
    activeIndex,
    scrollOffset,
    focusedIndex,
    chrome,
    rightSegments,
    activeAccent,
    compact,
    onClose,
    onActivate,
    onReorder,
    onButtonClick,
    onContextMenu,
    onMiddleClick,
  } = options;

  function build(nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    const contents = children.tabs as unknown[];
    const wiredTabs = tabs.map((spec, i) => {
      const entry: Record<string, unknown> = {
        id: spec.id ?? `${nodeId}:tab:${i}`,
        title: spec.title,
        content: contents[i],
      };
      if (spec.closable !== undefined) entry.closable = spec.closable;
      if (spec.isDirty !== undefined) entry.is_dirty = spec.isDirty;
      if (spec.isPreview !== undefined) entry.is_preview = spec.isPreview;
      if (spec.icon !== undefined) entry.icon = spec.icon;
      return entry;
    });
    const payload: Record<string, unknown> = { id: nodeId, tabs: wiredTabs };
    const showClose = closable ?? showTabClose;
    if (showClose !== undefined) payload.closable = showClose;
    if (activeIndex !== undefined) payload.selected = activeIndex;
    if (scrollOffset !== undefined) payload.scroll_offset = scrollOffset;
    if (focusedIndex !== undefined) payload.focused_index = focusedIndex;
    if (chrome !== undefined) payload.chrome = chrome;
    if (rightSegments !== undefined) payload.right_segments = rightSegments;
    if (activeAccent !== undefined) payload.active_accent = activeAccent;
    if (compact !== undefined) payload.compact = compact;
    return { tabs: payload };
  }

  const callbacks = callbacksFrom({
    on_close: onClose as AnyCallback | undefined,
    on_activate: onActivate as AnyCallback | undefined,
    on_reorder: onReorder as AnyCallback | undefined,
    on_button_click: onButtonClick as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    on_middle_click: onMiddleClick as AnyCallback | undefined,
  });
  const children = { tabs: tabs.map((spec) => spec.content) };
  return sized({ kind: "tabs", id, callbacks, children, build }, options);
}

export interface TabBarOptions extends LayoutOptions, DragRoleOptions {
  id?: string;
  activeAccent?: Color;
  compact?: boolean;
  /** Bar-wide switch hiding every tab's close button (the wire's `show_tab_close`). */
  showTabClose?: boolean;
  /** Index of the first visible tab when the strip overflows. */
  scrollOffset?: number;
  rightSegments?: TabBarSegmentDescriptor[];
  /** Fires on `TabBarEvent::TabActivated` (a click). */
  onActivate?: (index: number) => void;
  /** Fires on `TabBarEvent::TabClosed` -- this leaf's own close button, only painted when `showTabClose` and the tab's own `isClosable` both hold. This node never removes the tab itself; the caller still owns `tabs`. */
  onClose?: (index: number) => void;
  /**
   * Fires once a press-drag-release gesture moves one tab within this bar
   * (`TabBarEvent::TabReordered`) -- the strip already reflects the drag by
   * the time this fires, so the caller reorders its own `tabs` list to keep
   * the next render in sync.
   */
  onReorder?: (fromIndex: number, toIndex: number) => void;
  /** Fires on `TabBarEvent::ButtonClicked` -- a click on a `rightSegments` entry, with that segment's own `id`. Never activates or closes a tab. */
  onButtonClick?: (id: WidgetId) => void;
  /** Fires on a right-click on a tab's body (`TabBarEvent::ContextMenuRequested`), with that tab's index and the click's position. */
  onContextMenu?: (index: number, position: Point) => void;
  /** Fires on a middle-click on a tab's body (`TabBarEvent::TabMiddleClicked`), the conventional "close this tab" gesture. */
  onMiddleClick?: (index: number) => void;
}

/**
 * A standalone `tab_bar` leaf: just the strip, with no per-tab `content`
 * subtree of its own -- unlike {@link Tabs}, which pairs the same strip
 * with each tab's own content panel. `tabs` is a plain array of raw
 * {@link TabItemDescriptor} objects (`{label, is_active, is_closable,
 * is_dirty, is_preview}`), per this module's own policy of not
 * re-validating a wire-typed shape your type checker already knows.
 *
 * {@link TabBarOptions.onActivate}/{@link TabBarOptions.onClose}/
 * {@link TabBarOptions.onReorder}/{@link TabBarOptions.onButtonClick}/
 * {@link TabBarOptions.onContextMenu}/{@link TabBarOptions.onMiddleClick}
 * answer the same `TabBarEvent` shapes {@link Tabs}' own strip does --
 * both wire kinds share one `UiEvent::TabBar` shape. {@link
 * DragRoleOptions.draggable}/{@link DragRoleOptions.dropTarget} and their
 * `onDragStart`/`onDragOver`/`onDrop` are the generic drag-gesture surface
 * {@link TableOptions} documents -- distinct from `onReorder`'s own
 * within-bar `TabReordered`: this is the gesture a `tab_bar` marked both
 * `draggable` and `dropTarget` fires for the same press, e.g. to drag a
 * tab out into another bar entirely.
 */
export function TabBar(tabs: TabItemDescriptor[], options: TabBarOptions = {}): Node {
  const {
    id = null,
    activeAccent,
    compact,
    showTabClose,
    scrollOffset,
    rightSegments,
    onActivate,
    onClose,
    onReorder,
    onButtonClick,
    onContextMenu,
    onMiddleClick,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, tabs };
    if (activeAccent !== undefined) payload.active_accent = activeAccent;
    if (compact !== undefined) payload.compact = compact;
    if (showTabClose !== undefined) payload.show_tab_close = showTabClose;
    if (scrollOffset !== undefined) payload.scroll_offset = scrollOffset;
    if (rightSegments !== undefined) payload.right_segments = rightSegments;
    const wire: Record<string, unknown> = { id: nodeId, tab_bar: payload };
    dragRoleWire(wire, options);
    return wire;
  }

  const callbacks = callbacksFrom({
    on_activate: onActivate as AnyCallback | undefined,
    on_close: onClose as AnyCallback | undefined,
    on_reorder: onReorder as AnyCallback | undefined,
    on_button_click: onButtonClick as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    on_middle_click: onMiddleClick as AnyCallback | undefined,
    ...dragRoleCallbacks(options),
  });
  return sized({ kind: "tab_bar", id, callbacks, children: {}, build }, options);
}

// --- leaves -----------------------------------------------------------------

/** `TreeView.style` is a required field on the wire -- used whenever {@link Tree} doesn't pass its own `style`. */
const DEFAULT_TREE_STYLE: TreeStyle = {
  indent: 2,
  show_chevrons: true,
  chevron_expanded: "▾",
  chevron_collapsed: "▸",
};

/**
 * `MenuBar`'s own echo of `AppMenuEvent::Changed` -- which menu is open
 * and where the highlight sits -- is visible state the host owns (see
 * `quadraui::compose::AppMenu`'s own module doc); unlike every other
 * controlled/uncontrolled split in this module, there's no tree position
 * to hang that state on, since a `MenuBar` node's own `build` is a plain
 * function called fresh on every render with no link back to the `App`
 * driving it. `App._renderOnce` (`./runtime.ts`) binds this to its own
 * per-bar-id store via {@link _setCurrentMenuViews} before calling `view`,
 * and clears it again after, so `MenuBar`'s own `build` below can read the
 * previous frame's view back without either module importing the other --
 * this module never imports `./runtime.ts`, only the reverse.
 */
let currentMenuViews: Record<string, Record<string, unknown>> | null = null;

/**
 * @internal Not part of this package's public surface -- `./runtime.ts`'s
 * own call, once per render, around `view()`. See {@link currentMenuViews}'s
 * own doc.
 */
export function _setCurrentMenuViews(views: Record<string, Record<string, unknown>> | null): void {
  currentMenuViews = views;
}

export interface TreeOptions extends Omit<LayoutOptions, "style"> {
  id?: string;
  selectionMode?: SelectionMode;
  selectedPath?: TreePath;
  hasFocus?: boolean;
  /**
   * The tree's own chrome (`TreeView.style`: indent, chevrons, border) --
   * not the theme-token override every other node's `style` is. That one
   * is `styleOverride` here.
   */
  style?: TreeStyle;
  /** {@link LayoutOptions.style} for a tree: the wire's `"style"` sibling key, under a name of its own because `style` is the tree's chrome. */
  styleOverride?: StyleValue;
  /**
   * The first visible row -- the same uncontrolled-unless-pinned shape as
   * `selectedPath`, but for scroll position: a mouse wheel notch, a
   * scrollbar drag/track click, or a selection move into view advances
   * it on its own and reports the new value through `onScroll`, falling
   * through to `onEvent` (`ScrollChanged`) when `onScroll` is unset; pass
   * a value on every render only to pin it from app state, and once sent
   * it latches as controlled for this widget id and does not go back --
   * surviving a remount that passes the last value read back from
   * `onScroll`.
   */
  scrollOffset?: number;
  /**
   * Scroll position finer than a whole row, in the surface's native
   * units -- pixels on GTK, macOS and Windows, rows on TUI (where `1.0`
   * is one row); when set it wins over `scrollOffset`.
   */
  scrollPx?: number | null;
  onClick?: (path: TreePath, button: MouseButton) => void;
  onToggleExpand?: (path: TreePath) => void;
  onActivate?: (path: TreePath) => void;
  onSelect?: (path: TreePath) => void;
  onSelection?: (paths: TreePath[]) => void;
  onContextMenu?: (path: TreePath, position: Point) => void;
  /**
   * Per-row action buttons, by row path: each entry's `actions` paint at
   * that row's right edge, before its badge, and a click on one fires
   * `onRowAction` instead of clicking the row. A tree with any sends the
   * `row_action_tree` wire kind; one without sends a plain `tree`.
   */
  rowActions?: TreeRowActions[];
  /**
   * Fires on `RowAction`: a click on one of that row's `rowActions`
   * buttons. The row itself is not activated, selected, or
   * expanded/collapsed.
   */
  onRowAction?: (path: TreePath, actionId: string) => void;
  /** `onScroll(scrollOffset)` fires on `ScrollChanged` -- see `scrollOffset`'s own doc. */
  onScroll?: (scrollOffset: number) => void;
  /**
   * `rows` is the loaded slice `start..` of `total` real rows -- `start`
   * and `total` count flattened, currently visible rows (one per expanded
   * node shown, not per tree path), the same sequence `scrollOffset`
   * indexes into.
   */
  window?: ItemsWindow;
  /** With `window` set, fires on `RowsRequested` once the loaded slice no longer covers the scroll position. */
  onRowsRequested?: (start: number, count: number) => void;
}

/**
 * A `TreeRowDescriptor` list. `onClick(path, button)` fires on
 * `RowClicked` (a row body press with any button but the right one;
 * `button` is `"Left"`, `"Middle"`, `"X1"`, ... as for `List` and
 * `Table`); `onToggleExpand` on `RowToggleExpand` (the chevron);
 * `onActivate` on `RowDoubleClicked`; `onSelect` on `SelectionChanged`;
 * `onSelection(paths)` on `SelectionSet` (with `selectionMode: "Multi"`, a
 * Ctrl/Cmd or Shift click); `onContextMenu(path, position)` on
 * `ContextMenuRequested` (a right-click); `onRowAction(path, actionId)` on
 * `RowAction` (a click on a row's `rowActions` button); `onScroll(scrollOffset)`
 * on `ScrollChanged` -- see `scrollOffset`'s own doc.
 *
 * With `window` set, the tree asks for more rows through
 * `onRowsRequested(start, count)` (`RowsRequested`), the same protocol
 * `Table`'s own `window` follows.
 */
export function Tree(rows: TreeRowDescriptor[], options: TreeOptions = {}): Node {
  const {
    id = null,
    selectionMode = "Single",
    selectedPath,
    hasFocus = false,
    style,
    styleOverride,
    scrollOffset,
    scrollPx,
    window,
    rowActions,
    onClick,
    onToggleExpand,
    onActivate,
    onSelect,
    onSelection,
    onContextMenu,
    onRowAction,
    onScroll,
    onRowsRequested,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      rows,
      selection_mode: selectionMode,
      selected_path: selectedPath ?? null,
      has_focus: hasFocus,
      style: style ?? DEFAULT_TREE_STYLE,
    };
    if (scrollOffset !== undefined) payload.scroll_offset = scrollOffset;
    if (scrollPx !== undefined) payload.scroll_px = scrollPx;
    if (window !== undefined) payload.items_window = window;
    if (rowActions !== undefined && rowActions.length > 0) {
      return { id: nodeId, row_action_tree: { tree: payload, row_actions: rowActions } };
    }
    return { id: nodeId, tree: payload };
  }

  const callbacks = callbacksFrom({
    on_click: onClick as AnyCallback | undefined,
    on_toggle_expand: onToggleExpand as AnyCallback | undefined,
    on_activate: onActivate as AnyCallback | undefined,
    on_select: onSelect as AnyCallback | undefined,
    on_selection: onSelection as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    on_row_action: onRowAction as AnyCallback | undefined,
    on_scroll: onScroll as AnyCallback | undefined,
    on_rows_requested: onRowsRequested as AnyCallback | undefined,
  });
  return sized({ kind: "tree", id, callbacks, children: {}, build }, { ...options, style: styleOverride });
}

/**
 * A {@link Table}'s sorted column: `[col, ascending]`, or the wire
 * `[col, "Ascending" | "Descending"]` pair.
 */
export type TableSort = [number, boolean] | [number, SortDirection];

export interface TableOptions extends LayoutOptions, DragRoleOptions {
  id?: string;
  /** The cursor row (`selected_idx`). */
  selected?: number;
  /** The sorted column; paints the header's direction marker. */
  sort?: TableSort;
  hasFocus?: boolean;
  /** Tint every other body row. */
  striped?: boolean;
  /** Reserve a 1-cell/pixel frame margin around the table. */
  bordered?: boolean;
  /** Show a vertical scrollbar when rows exceed the viewport. */
  showScrollbar?: boolean;
  /**
   * Minimum total width for all columns. When the viewport is narrower,
   * columns are laid out at this width and a horizontal scrollbar
   * appears instead of crushing a `Flex` column. `undefined` (the
   * default) lets columns squeeze to fit the viewport.
   */
  minTotalWidth?: number;
  /**
   * Horizontal scroll offset in surface-native units -- pixels on GTK,
   * macOS and Windows, cells on TUI. Only meaningful when
   * `minTotalWidth` makes the content wider than the viewport; there is
   * no `onHScroll` event yet, so pass this back from a horizontal wheel
   * or drag the app handles itself.
   */
  hScroll?: number;
  /**
   * Row (and header) pitch, in surface-native units: pixels on a pixel
   * backend. Has no effect on a terminal, where a row is one cell.
   */
  rowHeight?: number;
  /**
   * Horizontal padding inside every header, body and footer cell, in
   * surface-native units: pixels on a pixel backend, whole cells on a
   * terminal. Keep it small enough that a narrow terminal column keeps room.
   */
  cellPaddingX?: number;
  /** Per-column width overrides, usually `onColumnResized`'s `overrides`. */
  columnOverrides?: (number | null)[];
  /** A pinned summary row laid out against the body's columns. */
  footer?: DataRowDescriptor;
  /** `rows` is the loaded slice `start..` of `total` real rows. */
  window?: ItemsWindow;
  selectionMode?: SelectionMode;
  /** The multi-selection to paint -- usually `onSelection`'s last set. */
  selectedIndices?: number[];
  /**
   * The first visible row -- the same uncontrolled-unless-pinned shape as
   * `selected`, but for scroll position: a mouse wheel notch, a scrollbar
   * drag/track click, or a selection move into view advances it on its
   * own and reports the new value through `onScroll`, falling through to
   * `onEvent` (`ScrollChanged`) when `onScroll` is unset; pass a value on
   * every render only to pin it from app state, and once sent it latches
   * as controlled for this widget id and does not go back -- surviving a
   * remount that passes the last value read back from `onScroll`.
   */
  scrollOffset?: number;
  /**
   * Scroll position finer than a whole row, in the surface's native
   * units -- pixels on GTK, macOS and Windows, rows on TUI (where `1.0`
   * is one row); when set it wins over `scrollOffset`.
   */
  scrollPx?: number | null;
  /**
   * The in-progress inline edit of the keyboard column cursor's cell, if
   * any -- `onEditStart`/`onEditChange`'s last `edit`, `null` after a
   * commit or cancel. The same uncontrolled-unless-pinned convention
   * `CellGrid.editing` documents.
   */
  editing?: CellEditState | null;
  /**
   * Fires on `RowDoubleClicked` or `RowActivated` (a mouse double-click
   * and an Enter-to-activate both mean "open this row"). `col` is the
   * last column a press or Left/Right (`onColumnFocus`) landed the
   * keyboard's column cursor on -- `undefined` when the table has never
   * reported one.
   */
  onActivate?: (idx: number, col?: number) => void;
  onSelect?: (idx: number) => void;
  onHeaderClick?: (col: number) => void;
  onSort?: (col: number, ascending: boolean) => void;
  onColumnResized?: (col: number, overrides: (number | null)[]) => void;
  onRowsRequested?: (start: number, count: number) => void;
  onSelection?: (indices: number[]) => void;
  /** `col` is the column under the pointer, `undefined` when the press landed outside every column. */
  onContextMenu?: (idx: number, position: Point, col?: number) => void;
  /** `col` is the column under the pointer, `undefined` when the press landed outside every column. */
  onClick?: (idx: number, button: MouseButton, col?: number) => void;
  /** `onScroll(scrollOffset)` fires on `ScrollChanged` -- see `scrollOffset`'s own doc. */
  onScroll?: (scrollOffset: number) => void;
  /**
   * Fires on `ColumnFocused`: Left/Right moved the keyboard's column
   * cursor, or a press (a click, a right-click, a double-click) landed
   * on a column other than the one it was last on.
   */
  onColumnFocus?: (col: number) => void;
  /** F2 at the keyboard cursor with no edit already active -- answer by setting `editing` (`CellEditRequested`). */
  onEditRequest?: (row: number, col: number) => void;
  /** An inline edit began, self-seeded with that cell's own current text (`CellEditStarted`). */
  onEditStart?: (row: number, col: number, edit: CellEditState) => void;
  /** Each keystroke of the in-progress edit (`CellEditChanged`). */
  onEditChange?: (row: number, col: number, edit: CellEditState) => void;
  /** Enter or Tab confirmed the in-progress edit (`CellEditCommitted`). */
  onEditCommit?: (row: number, col: number, text: string) => void;
  /** Escape cancelled the in-progress edit (`CellEditCancelled`). */
  onEditCancel?: (row: number, col: number) => void;
}

function sortWire(sort: TableSort | undefined): [number, SortDirection] | null {
  if (sort === undefined) return null;
  const [col, direction] = sort;
  if (typeof direction === "boolean") return [col, direction ? "Ascending" : "Descending"];
  if (direction !== "Ascending" && direction !== "Descending") {
    throw new Error(`sort direction must be a boolean, "Ascending" or "Descending", not ${String(direction)}`);
  }
  return [col, direction];
}

/**
 * The direction a click on header `col` asks for: a click on the column
 * already sorted ascending flips it to descending; any other click sorts
 * ascending.
 */
function nextSortAscending(sort: [number, SortDirection] | null, col: number): boolean {
  return !(sort !== null && sort[0] === col && sort[1] === "Ascending");
}

/**
 * A `DataTable`. `onActivate` fires on either `RowDoubleClicked`
 * or `RowActivated` (a mouse double-click and an Enter-to-activate both
 * mean "open this row"); `onSelect` on `RowSelected`; `onHeaderClick` on
 * `HeaderClicked`.
 *
 * `onSort(col, ascending)` also fires on a header click, with the direction
 * that click asks for: descending when `col` is already sorted ascending,
 * ascending otherwise -- re-sort the rows and pass the new `sort` back.
 * `onColumnResized(col, overrides)` fires on a divider drag
 * (`ColumnResized`); `overrides` is the complete `columnOverrides`-shaped
 * result (the dragged column and the one it traded space with), so pass
 * it straight back as `columnOverrides` rather than just `overrides[col]`.
 * With `window` set, the table asks for more rows through
 * `onRowsRequested(start, count)` (`RowsRequested`).
 *
 * With `selectionMode: "Multi"`, Ctrl/Cmd and Shift clicks, Shift+Up/Down,
 * Ctrl/Cmd+A and Ctrl+Space/Insert grow a multi-selection and fire
 * `onSelection(indices)` (`SelectionSet`); pass the set back as
 * `selectedIndices` to paint it. `onContextMenu(idx, position, col)` fires on a
 * right-click (`ContextMenuRequested`), and `onClick(idx, button, col)` on a
 * middle or back/forward press (`RowClicked`) -- `col` is the column under
 * the pointer. `onScroll(scrollOffset)`
 * fires on `ScrollChanged` -- see `TableOptions.scrollOffset`'s own doc;
 * write it back onto `scrollOffset` to keep the position across a
 * re-render, including one that remounts this id after it left the tree.
 *
 * `onColumnFocus(col)` fires on `ColumnFocused`: Left/Right moving the
 * keyboard's column cursor, or a press landing on a different column than
 * it was last on. `onActivate`'s own `col` is this same last-focused
 * column, not a field of `RowDoubleClicked`/`RowActivated` themselves.
 *
 * `draggable: true` arms this table as a drag source, `dropTarget: true`/
 * `"rows"` as a drop target -- see {@link DragRoleOptions} for
 * `onDragStart`/`onDragOver`/`onDrop`, the generic gesture surface mixed
 * into every node constructor that accepts it.
 *
 * `minTotalWidth` pins the columns to that total width even when the
 * viewport is narrower -- a horizontal scrollbar appears instead of
 * crushing a `Flex` column to its minimum; `hScroll` is the scroll
 * position along it.
 *
 * `editing` carries the in-progress inline edit of the keyboard column
 * cursor's cell, the same uncontrolled-unless-pinned shape
 * {@link CellGridOptions.editing} documents. F2 with no edit already
 * active fires `onEditRequest(row, col)` (`CellEditRequested`); unlike
 * {@link CellGridOptions.onEditStart}'s own self-seeded start, the table
 * does not know the cell's text itself, so the host answers by setting
 * `editing` to a fresh `CellEditState` seeded from its own data.
 * `onEditStart(row, col, edit)` (`CellEditStarted`) is reserved the same
 * way for a gesture that already knows the cell's text and needs no
 * round trip. Each keystroke of an open edit fires `onEditChange(row,
 * col, edit)` (`CellEditChanged`); keep writing the latest `edit` back as
 * `editing`. Enter or Tab fires `onEditCommit(row, col, text)`
 * (`CellEditCommitted`) and Escape fires `onEditCancel(row, col)`
 * (`CellEditCancelled`) -- both clear `editing` back to `null`.
 */
/**
 * The `DataTable` wire object {@link Table}'s own `build` embeds under
 * `data_table`, and {@link TableBody} embeds under `SectionBody::Table`'s
 * `Table` tag for a `MultiSectionView` section -- the two places a
 * `DataTable` descriptor is built from this module's typed options,
 * sharing one field list rather than two copies of it.
 */
function dataTablePayload(
  widgetId: string,
  columns: ColumnDescriptor[],
  rows: DataRowDescriptor[],
  options: TableOptions,
  wireSort: [number, SortDirection] | null,
): Record<string, unknown> {
  const {
    selected,
    hasFocus = false,
    striped,
    bordered,
    showScrollbar,
    minTotalWidth,
    hScroll,
    rowHeight,
    cellPaddingX,
    columnOverrides,
    footer,
    window,
    selectionMode = "Single",
    selectedIndices,
    scrollOffset,
    scrollPx,
    editing,
  } = options;
  const table: Record<string, unknown> = {
    id: widgetId,
    columns,
    rows,
    selection_mode: selectionMode,
    has_focus: hasFocus,
  };
  if (selected !== undefined) table.selected_idx = selected;
  if (selectedIndices !== undefined) table.selected_indices = selectedIndices;
  if (wireSort !== null) table.sort = wireSort;
  if (striped !== undefined) table.striped = striped;
  if (bordered !== undefined) table.bordered = bordered;
  if (showScrollbar !== undefined) table.show_scrollbar = showScrollbar;
  if (minTotalWidth !== undefined) table.min_total_width = minTotalWidth;
  if (hScroll !== undefined) table.h_scroll = hScroll;
  if (rowHeight !== undefined) table.row_height = rowHeight;
  if (cellPaddingX !== undefined) table.cell_padding_x = cellPaddingX;
  if (columnOverrides !== undefined) table.column_overrides = columnOverrides;
  if (footer !== undefined) table.footer = footer;
  if (window !== undefined) table.items_window = window;
  if (scrollOffset !== undefined) table.scroll_offset = scrollOffset;
  if (scrollPx !== undefined) table.scroll_px = scrollPx;
  if (editing !== undefined) table.editing = editing;
  return table;
}

export function Table(columns: ColumnDescriptor[], rows: DataRowDescriptor[], options: TableOptions = {}): Node {
  const {
    id = null,
    sort,
    onActivate,
    onSelect,
    onHeaderClick,
    onSort,
    onColumnResized,
    onRowsRequested,
    onSelection,
    onContextMenu,
    onClick,
    onScroll,
    onColumnFocus,
    onEditRequest,
    onEditStart,
    onEditChange,
    onEditCommit,
    onEditCancel,
  } = options;
  const wireSort = sortWire(sort);

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const table = dataTablePayload(nodeId, columns, rows, options, wireSort);
    const wire: Record<string, unknown> = { id: nodeId, data_table: table };
    dragRoleWire(wire, options);
    return wire;
  }

  const headerClick =
    onSort === undefined
      ? onHeaderClick
      : (col: number): void => {
          onHeaderClick?.(col);
          onSort(col, nextSortAscending(wireSort, col));
        };

  const callbacks = callbacksFrom({
    on_activate: onActivate as AnyCallback | undefined,
    on_select: onSelect as AnyCallback | undefined,
    on_header_click: headerClick as AnyCallback | undefined,
    on_column_resized: onColumnResized as AnyCallback | undefined,
    on_rows_requested: onRowsRequested as AnyCallback | undefined,
    on_selection: onSelection as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    on_click: onClick as AnyCallback | undefined,
    on_scroll: onScroll as AnyCallback | undefined,
    on_column_focus: onColumnFocus as AnyCallback | undefined,
    on_edit_request: onEditRequest as AnyCallback | undefined,
    on_edit_start: onEditStart as AnyCallback | undefined,
    on_edit_change: onEditChange as AnyCallback | undefined,
    on_edit_commit: onEditCommit as AnyCallback | undefined,
    on_edit_cancel: onEditCancel as AnyCallback | undefined,
    ...dragRoleCallbacks(options),
  });
  return sized({ kind: "data_table", id, callbacks, children: {}, build }, options);
}

/**
 * A `MultiSectionView` section body built by one of this module's body
 * functions ({@link TableBody}, ...): the already-tagged `SectionBody`
 * wire value (e.g. `{Table: {...}}`), plus the body widget's own id and
 * `on*` callbacks, if it has any of its own. {@link MultiSectionView}
 * collects `id`/`callbacks` into its own `extraCallbacks` (keyed by this
 * body's id, not the view's), so a click or selection inside the body
 * dispatches to this function's own option exactly like it would for a
 * standalone {@link Table}/{@link Tree}/... node -- `_dispatch` recurses
 * into the body's own `UiEvent` through `MultiSectionViewEvent::Body`
 * before falling back to the view's own `onBodyEvent`. A plain object
 * (already in `SectionBody` wire shape, e.g. `{Text: [...]}`) works too,
 * for a body kind with no helper of its own yet; it just carries no
 * callbacks.
 */
export interface MsvBody {
  wire: Record<string, unknown>;
  id?: string;
  callbacks?: Record<string, AnyCallback>;
}

export type TableBodyOptions = Omit<TableOptions, keyof LayoutOptions | keyof DragRoleOptions> & { id: string };

/**
 * A `DataTable` section body for a `MultiSectionView`'s
 * {@link MsvSectionOptions.body} -- the wire-level `SectionBody::Table` a
 * section's `body` key carries, sized and scrolled by the view itself
 * (collapse, the shared per-section scrollbar gutter) rather than this
 * table's own chrome. Every option here is the same one {@link Table}
 * documents; `id` is required (there is no tree position to derive an
 * auto-id from, since a section's body is not its own `Node` in the
 * tree) and every `on*` callback here fires exactly as it would for a
 * standalone {@link Table}, routed by `MultiSectionView`'s own
 * `extraCallbacks`.
 */
export function TableBody(columns: ColumnDescriptor[], rows: DataRowDescriptor[], options: TableBodyOptions): MsvBody {
  const {
    id,
    sort,
    onActivate,
    onSelect,
    onHeaderClick,
    onSort,
    onColumnResized,
    onRowsRequested,
    onSelection,
    onContextMenu,
    onClick,
    onScroll,
    onColumnFocus,
    onEditRequest,
    onEditStart,
    onEditChange,
    onEditCommit,
    onEditCancel,
  } = options;
  const wireSort = sortWire(sort);
  const headerClick =
    onSort === undefined
      ? onHeaderClick
      : (col: number): void => {
          onHeaderClick?.(col);
          onSort(col, nextSortAscending(wireSort, col));
        };
  const callbacks = callbacksFrom({
    on_activate: onActivate as AnyCallback | undefined,
    on_select: onSelect as AnyCallback | undefined,
    on_header_click: headerClick as AnyCallback | undefined,
    on_column_resized: onColumnResized as AnyCallback | undefined,
    on_rows_requested: onRowsRequested as AnyCallback | undefined,
    on_selection: onSelection as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    on_click: onClick as AnyCallback | undefined,
    on_scroll: onScroll as AnyCallback | undefined,
    on_column_focus: onColumnFocus as AnyCallback | undefined,
    on_edit_request: onEditRequest as AnyCallback | undefined,
    on_edit_start: onEditStart as AnyCallback | undefined,
    on_edit_change: onEditChange as AnyCallback | undefined,
    on_edit_commit: onEditCommit as AnyCallback | undefined,
    on_edit_cancel: onEditCancel as AnyCallback | undefined,
  });
  return { wire: { Table: dataTablePayload(id, columns, rows, options, wireSort) }, id, callbacks };
}

/**
 * One `MultiSectionView` section: a header (`title`, optionally `icon`/
 * `badge`/right-aligned `actions`) over a `body` -- an {@link MsvBody}
 * from a body function ({@link TableBody}, ...) or an already-tagged
 * `SectionBody` object for a kind with no helper of its own yet
 * (`{Tree: {...}}`, `{Text: [...]}`, `{Empty: {...}}`, ...).
 *
 * `aux` is a raw, already-tagged `SectionAux` object (`{Input: {...}}`/
 * `{Toolbar: [...]}`/`{Search: {...}}`/`{Custom: "widget:id"}`) rendered
 * between the header and the body. `size` takes the same {@link SizeSpec}
 * a `Column`/`Row` child does. `minSize`/`maxSize` clamp the resolved
 * size, in the same units as a numeric `size`. `collapsed` is read back
 * from `MultiSectionView`'s own `onCollapse`; pass the latest value on
 * every render to keep it controlled.
 */
export interface MsvSectionOptions {
  id: string;
  title: string | StyledText;
  body: MsvBody | Record<string, unknown>;
  icon?: Icon;
  badge?: string | StyledText;
  actions?: HeaderActionDescriptor[];
  showChevron?: boolean;
  aux?: Record<string, unknown>;
  size?: SizeSpec;
  collapsed?: boolean;
  minSize?: number;
  maxSize?: number;
}

function styledTextWire(value: string | StyledText): StyledText {
  return typeof value === "string" ? { spans: [{ text: value }] } : value;
}

export interface MultiSectionViewOptions extends LayoutOptions {
  id?: string;
  activeSection?: number;
  axis?: "Vertical" | "Horizontal";
  allowResize?: boolean;
  allowCollapse?: boolean;
  scrollMode?: "PerSection" | "WholePanel";
  hasFocus?: boolean;
  panelScroll?: number;
  onHeaderActivate?: (section: number, hit: unknown) => void;
  onCollapse?: (section: number, collapsed: boolean) => void;
  onResize?: (above: number, aboveSize: number, below: number, belowSize: number) => void;
  onScroll?: (section: number | null, offset: number) => void;
  onAuxActivate?: (section: number, hit: unknown) => void;
  onAuxChange?: (section: number, text: string, caret: number) => void;
  onAuxSubmit?: (section: number, text: string) => void;
  onBodyEvent?: (section: number, event: unknown) => void;
}

/**
 * A `MultiSectionView`: stacked, individually collapsible sections, each
 * its own scrollable body -- VSCode-style Explorer/Source-Control
 * sidebars, or a SQL client's stacked query results, one {@link TableBody}
 * per result set. Collapse, each section's own scroll and the panel
 * scroll (`scrollMode: "WholePanel"`) are descriptor fields this node
 * keeps controlled the same way `Tabs`' `activeIndex` is: pass the latest
 * value from the matching `on*` callback on every render.
 *
 * `onHeaderActivate(section, hit)`/`onAuxActivate(section, hit)` fire
 * with the raw `HeaderHit`/`AuxHit` wire value (`"Chevron"`,
 * `"TitleArea"`, or `{Action: "action:id"}`) for a click or keyboard
 * activation this layer leaves for the app to interpret; `onCollapse(
 * section, collapsed)` fires right alongside a title/chevron activation
 * that one already toggled, with the state to write back as that
 * section's own `collapsed`. `onResize(above, aboveSize, below,
 * belowSize)` fires on a divider drag (`allowResize: true`), with both
 * sides' new `Fixed` sizes. `onScroll(section, offset)` fires for a
 * scrollbar gesture -- `section` is `null` for a `WholePanel` scroll,
 * else that section's index. `onAuxChange(section, text, caret)`/
 * `onAuxSubmit(section, text)` fire for an `Input`/`Search` aux's own
 * edits and Enter.
 *
 * A body's own event (a {@link TableBody}'s `onSelect`, say) reaches that
 * same option with no change -- `MultiSectionViewEvent::Body` routes to
 * it before this node's own dispatch ever sees it. `onBodyEvent(section,
 * event)` is the fallback for a body with no helper-registered callbacks
 * of its own (a raw `SectionBody` object, or a body event shape this
 * layer hasn't special-cased): the body's full `UiEvent` wire value,
 * unclaimed by its own id's callbacks.
 */
export function MultiSectionView(sections: MsvSectionOptions[], options: MultiSectionViewOptions = {}): Node {
  const {
    id = null,
    activeSection,
    axis = "Vertical",
    allowResize = false,
    allowCollapse = true,
    scrollMode = "PerSection",
    hasFocus = false,
    panelScroll,
    onHeaderActivate,
    onCollapse,
    onResize,
    onScroll,
    onAuxActivate,
    onAuxChange,
    onAuxSubmit,
    onBodyEvent,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const wiredSections = sections.map((section) => {
      const header: Record<string, unknown> = { title: styledTextWire(section.title) };
      if (section.icon !== undefined) header.icon = section.icon;
      if (section.badge !== undefined) header.badge = styledTextWire(section.badge);
      if (section.actions !== undefined) header.actions = section.actions;
      if (section.showChevron === false) header.show_chevron = false;
      const bodyWire = "wire" in section.body ? (section.body as MsvBody).wire : section.body;
      const entry: Record<string, unknown> = {
        id: section.id,
        header,
        body: bodyWire,
        size: section.size !== undefined ? sizeWire(section.size) : "EqualShare",
      };
      if (section.aux !== undefined) entry.aux = section.aux;
      if (section.collapsed) entry.collapsed = true;
      if (section.minSize !== undefined) entry.min_size = section.minSize;
      if (section.maxSize !== undefined) entry.max_size = section.maxSize;
      return entry;
    });
    const payload: Record<string, unknown> = {
      id: nodeId,
      sections: wiredSections,
      axis,
      scroll_mode: scrollMode,
      has_focus: hasFocus,
    };
    if (activeSection !== undefined) payload.active_section = activeSection;
    if (allowResize) payload.allow_resize = true;
    if (!allowCollapse) payload.allow_collapse = false;
    if (panelScroll !== undefined) payload.panel_scroll = panelScroll;
    return { id: nodeId, multi_section_view: payload };
  }

  function extraCallbacks(_nodeId: string): Record<string, Record<string, AnyCallback>> {
    const result: Record<string, Record<string, AnyCallback>> = {};
    for (const section of sections) {
      const body = section.body as MsvBody;
      if (body.id !== undefined && body.callbacks !== undefined && Object.keys(body.callbacks).length > 0) {
        result[body.id] = body.callbacks;
      }
    }
    return result;
  }

  const callbacks = callbacksFrom({
    on_header_activate: onHeaderActivate as AnyCallback | undefined,
    on_collapse: onCollapse as AnyCallback | undefined,
    on_resize: onResize as AnyCallback | undefined,
    on_scroll: onScroll as AnyCallback | undefined,
    on_aux_activate: onAuxActivate as AnyCallback | undefined,
    on_aux_change: onAuxChange as AnyCallback | undefined,
    on_aux_submit: onAuxSubmit as AnyCallback | undefined,
    on_body_event: onBodyEvent as AnyCallback | undefined,
  });
  return sized({ kind: "multi_section_view", id, callbacks, children: {}, build, extraCallbacks }, options);
}

export interface TreeTableOptions extends LayoutOptions, DragRoleOptions {
  id?: string;
  /** Pins the selected node from app state. */
  selectedId?: string;
  /** The multi-selection to paint -- usually `onSelection`'s last set. */
  selectedIds?: string[];
  selectionMode?: SelectionMode;
  /**
   * Pins the set of expanded node ids from app state, the same way
   * `selectedId` pins the selection: the user's own chevron/key expand and
   * collapse stand until this set changes. A lazy node named here with no
   * `children` of its own yet fires `onChildrenRequested` with no chevron
   * click needed.
   */
  expanded?: string[];
  /** Sorts branch nodes before leaves at every level a header click sorts. */
  foldersFirst?: boolean;
  /** `j`/`k` navigate alongside the arrow keys. Default `true`. */
  vimKeys?: boolean;
  /**
   * Seeds the header's sort indicator as `[col, ascending]` (or `[col,
   * "Ascending"/"Descending"]`), the same "app wins only when it changes"
   * rule `selectedId` follows -- a header click still re-sorts on top of
   * it.
   */
  sort?: TableSort;
  hasFocus?: boolean;
  bordered?: boolean;
  showScrollbar?: boolean;
  /**
   * Minimum total width for all columns. When the viewport is narrower,
   * columns are laid out at this width and a horizontal scrollbar
   * appears instead of crushing a `Flex` column. `undefined` (the
   * default) lets columns squeeze to fit the viewport.
   */
  minTotalWidth?: number;
  /**
   * Horizontal scroll offset in surface-native units -- pixels on GTK,
   * macOS and Windows, cells on TUI. Only meaningful when
   * `minTotalWidth` makes the content wider than the viewport; there is
   * no `onHScroll` event yet, so pass this back from a horizontal wheel
   * or drag the app handles itself.
   */
  hScroll?: number;
  /**
   * `nodes` already arrive in the app's own order for the current sort: a
   * header click still toggles the sort indicator and reports a
   * `SortChanged`, but the widget does not re-order the rows itself.
   */
  sortOverride?: boolean;
  /** Tint every other visible row. */
  striped?: boolean;
  /** `nodes` is the loaded slice `start..` of `total` real top-level nodes. */
  window?: ItemsWindow;
  /**
   * The first visible row -- the same uncontrolled-unless-pinned shape as
   * `selectedId`, but for scroll position: a mouse wheel notch, a
   * scrollbar drag/track click, or a selection move into view advances
   * it on its own and reports the new value through `onScroll`
   * (`ScrollChanged`); pass a value on every render only to pin it from
   * app state, and once sent it latches as controlled for this widget id
   * and does not go back -- surviving a remount that passes the last
   * value read back from `onScroll`.
   */
  scrollOffset?: number;
  onToggleExpand?: (id: string, expand: boolean) => void;
  onChildrenRequested?: (id: string) => void;
  onSelect?: (id: string) => void;
  onActivate?: (id: string) => void;
  onHeaderClick?: (col: number) => void;
  onSelection?: (ids: string[]) => void;
  onContextMenu?: (id: string, position: Point) => void;
  onColumnResized?: (col: number, overrides: (number | null)[]) => void;
  onRowsRequested?: (start: number, count: number) => void;
  /**
   * Fires once a windowed branch's own loaded children (a node whose
   * `children_window` is set) no longer cover the rows the scroll
   * position around it needs -- answer by re-sending that node with
   * `children` set to the loaded slice `[start, start + count)` and
   * `children_window.start` updated to match, the same protocol
   * `onRowsRequested` follows for the top-level `window`.
   */
  onChildrenWindowRequested?: (id: string, start: number, count: number) => void;
  /** `onScroll(scrollOffset)` fires on `ScrollChanged` -- see `scrollOffset`'s own doc. */
  onScroll?: (scrollOffset: number) => void;
}

/**
 * A `TreeTableControllerDescriptor` -- a hierarchical outline list
 * (Finder's list view, a lazily-scanned directory tree) over the
 * `TreeTableController` contract widget. Rows are named by each node's own
 * app-chosen `id` (a file path works well as one) rather than by position,
 * so a sort or a lazily-loaded branch never invalidates an id a caller is
 * still holding on to; a node's own expand, selection, scroll and sort
 * state lives in the widget itself, keyed by that id, and survives a
 * re-render that resends the same ids unchanged.
 *
 * `onToggleExpand(id, expand)` fires on `ToggleExpand` (the chevron, or
 * Left/Right/Space on the selected branch) once that node's children are
 * already loaded. `onChildrenRequested(id)` fires once, the first time a
 * `has_children` node with no `children` of its own is expanded -- answer
 * it by re-rendering with that node's `children` filled in. `onSelect(id)`
 * fires on `RowSelected` (a click or arrow-key navigation); `onActivate(id)`
 * on `RowActivated` (Enter, or a double-click). `onHeaderClick(col)` fires
 * on a header click (`SortChanged`); the widget already re-sorts `nodes` by
 * that column's cell text at every level on its own unless
 * `sortOverride: true`, so this is only needed to mirror the sort elsewhere
 * in the app's own UI.
 *
 * `striped` tints every other visible row. With `selectionMode: "Multi"`,
 * Ctrl/Cmd and Shift clicks, Shift+Up/Down, Ctrl/Cmd+A and
 * Ctrl+Space/Insert grow a multi-selection and fire `onSelection(ids)`
 * (`SelectionSet`); pass the set back as `selectedIds` to paint it.
 * `onContextMenu(id, position)` fires on a right-click
 * (`ContextMenuRequested`); `onColumnResized(col, overrides)` fires on a
 * divider drag (`ColumnResized`) -- `overrides` is the complete
 * resized-column-shaped list (the dragged column and the one it traded
 * space with, by position), so set every non-null entry's column's
 * `ColumnDescriptor.width` from it rather than just `overrides[col]`.
 *
 * `window` (an `ItemsWindow`, `{ start, total }`) says `nodes` is the
 * loaded slice `start..` of `total` real top-level nodes; the widget asks
 * for more through `onRowsRequested(start, count)` (`RowsRequested`) and
 * the app re-renders with that slice and `window: { start, ... }`, the
 * same protocol `Table`'s own `window` follows. A single node in `nodes`
 * can carry the same kind of window over its own `children`, through
 * that node's `children_window` (an `ItemsWindow`) -- so a branch with
 * far more children than fit on screen (a grouped layout's one expanded
 * section, say) costs no more to send or flatten than the loaded slice
 * itself; `onChildrenWindowRequested(id, start, count)` asks for more of
 * that one node's children the same way `onRowsRequested` asks for more
 * `nodes`. The widget pads the loaded children with a bounded run of
 * empty placeholder rows on each side, so the wheel, Page Up/Down and
 * the scrollbar scroll on past the loaded edge, and keeps the same child
 * at the top of the viewport when the answer moves the slice.
 * `onScroll(scrollOffset)` fires on `ScrollChanged` -- see
 * `TreeTableOptions.scrollOffset`'s own doc; write it back onto
 * `scrollOffset` to keep the position across a re-render, including one
 * that remounts this id after it left the tree.
 *
 * `draggable`/`dropTarget`/`onDragStart`/`onDragOver`/`onDrop` are the
 * same generic drag-gesture surface `Table`'s own documents -- see
 * {@link DragRoleOptions}.
 *
 * `minTotalWidth`/`hScroll` are the same `Table` fields, forwarded to
 * the flattened table this widget paints.
 */
export function TreeTable(
  columns: ColumnDescriptor[],
  nodes: TreeTableControllerNodeDescriptor[],
  options: TreeTableOptions = {},
): Node {
  const {
    id = null,
    selectedId,
    selectedIds,
    selectionMode = "Single",
    expanded,
    foldersFirst,
    vimKeys,
    sort,
    hasFocus = false,
    bordered,
    showScrollbar,
    minTotalWidth,
    hScroll,
    sortOverride,
    striped,
    window,
    scrollOffset,
    onToggleExpand,
    onChildrenRequested,
    onSelect,
    onActivate,
    onHeaderClick,
    onSelection,
    onContextMenu,
    onColumnResized,
    onRowsRequested,
    onChildrenWindowRequested,
    onScroll,
  } = options;
  const wireSort = sortWire(sort);

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      columns,
      nodes,
      has_focus: hasFocus,
      selection_mode: selectionMode,
    };
    if (selectedId !== undefined) payload.selected_id = selectedId;
    if (selectedIds !== undefined) payload.selected_ids = selectedIds;
    if (expanded !== undefined) payload.expanded = expanded;
    if (foldersFirst !== undefined) payload.folders_first = foldersFirst;
    if (vimKeys !== undefined) payload.vim_keys = vimKeys;
    if (wireSort !== null) payload.sort = wireSort;
    if (bordered !== undefined) payload.bordered = bordered;
    if (showScrollbar !== undefined) payload.show_scrollbar = showScrollbar;
    if (minTotalWidth !== undefined) payload.min_total_width = minTotalWidth;
    if (hScroll !== undefined) payload.h_scroll = hScroll;
    if (sortOverride !== undefined) payload.sort_override = sortOverride;
    if (striped !== undefined) payload.striped = striped;
    if (window !== undefined) payload.items_window = window;
    if (scrollOffset !== undefined) payload.scroll_offset = scrollOffset;
    const wire: Record<string, unknown> = { id: nodeId, tree_table_controller: payload };
    dragRoleWire(wire, options);
    return wire;
  }

  const callbacks = callbacksFrom({
    on_toggle_expand: onToggleExpand as AnyCallback | undefined,
    on_children_requested: onChildrenRequested as AnyCallback | undefined,
    on_select: onSelect as AnyCallback | undefined,
    on_activate: onActivate as AnyCallback | undefined,
    on_header_click: onHeaderClick as AnyCallback | undefined,
    on_selection: onSelection as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    on_column_resized: onColumnResized as AnyCallback | undefined,
    on_rows_requested: onRowsRequested as AnyCallback | undefined,
    on_children_window_requested: onChildrenWindowRequested as AnyCallback | undefined,
    on_scroll: onScroll as AnyCallback | undefined,
    ...dragRoleCallbacks(options),
  });
  return sized({ kind: "tree_table_controller", id, callbacks, children: {}, build }, options);
}

export interface ListOptions extends LayoutOptions, DragRoleOptions {
  id?: string;
  /**
   * The row index to render as selected -- defaults to `0`, the same as
   * the underlying `ListView` field it fills. While this stays unset, the
   * host owns and advances the cursor on its own (clicks, `j`/`k`, arrow
   * keys) -- the same uncontrolled-unless-pinned shape {@link TreeOptions}'
   * own `selectedPath` follows; pass a value on every render only to pin
   * the cursor from app state, and once sent it latches as controlled for
   * this widget id and does not go back.
   */
  selected?: number;
  title?: StyledText;
  hasFocus?: boolean;
  bordered?: boolean;
  /**
   * The first visible row -- the same uncontrolled-unless-pinned shape as
   * `selected`: a mouse wheel notch, a scrollbar drag/track click, or a
   * selection move into view advances it on its own and reports the new
   * value through `onScroll` (`ScrollOffsetChanged`); pass a value on
   * every render only to pin it from app state, and once sent it latches
   * as controlled for this widget id and does not go back -- surviving a
   * remount that passes the last value read back from `onScroll`.
   */
  scrollOffset?: number;
  /**
   * Scroll position finer than a whole row, in the surface's native
   * units -- pixels on GTK, macOS and Windows, rows on TUI (where `1.0`
   * is one row); when set it wins over `scrollOffset`.
   */
  scrollPx?: number | null;
  onSelect?: (idx: number) => void;
  onActivate?: (idx: number) => void;
  onSelection?: (indices: number[]) => void;
  onContextMenu?: (idx: number, position: Point) => void;
  onClick?: (idx: number, button: MouseButton) => void;
  /** `onScroll(scrollOffset)` fires on `ScrollOffsetChanged` -- see `scrollOffset`'s own doc. */
  onScroll?: (scrollOffset: number) => void;
  /** `items` is the loaded slice `start..` of `total` real items. */
  window?: ItemsWindow;
  /** With `window` set, fires on `RowsRequested` once the loaded slice no longer covers the scroll position. */
  onRowsRequested?: (start: number, count: number) => void;
}

/**
 * A `ListView`. `onSelect` fires on `SelectionChanged` (a plain
 * click, or `j`/`k` moving the keyboard selection); `onActivate` fires on
 * either `ItemDoubleClicked` (a mouse double-click) or `ItemActivated`
 * (Enter while a row holds the selection) -- the same "open this row"
 * pairing {@link Table}'s own `onActivate` documents. `onSelection(indices)`
 * fires on `SelectionSet` (a Ctrl/Cmd or Shift click, Ctrl/Cmd+A,
 * Ctrl+Space/Insert), `onContextMenu(idx, position)` on a right-click
 * (`ContextMenuRequested`) and `onClick(idx, button)` on a middle or
 * back/forward press (`ItemClicked`). `onScroll(scrollOffset)` fires on
 * `ScrollOffsetChanged` -- see `scrollOffset`'s own doc. `KeyPressed`
 * falls through to `onEvent`.
 *
 * With `window` set, the list asks for more items through
 * `onRowsRequested(start, count)` (`RowsRequested`), the same protocol
 * `Table`'s own `window` follows.
 *
 * `draggable`/`dropTarget`/`onDragStart`/`onDragOver`/`onDrop` are the
 * same generic drag-gesture surface `Table`'s own documents -- see
 * {@link DragRoleOptions}.
 */
export function List(items: ListItemDescriptor[], options: ListOptions = {}): Node {
  const {
    id = null,
    selected,
    title,
    hasFocus = false,
    bordered,
    scrollOffset,
    scrollPx,
    window,
    onSelect,
    onActivate,
    onSelection,
    onContextMenu,
    onClick,
    onScroll,
    onRowsRequested,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      items,
      selected_idx: selected ?? 0,
      has_focus: hasFocus,
    };
    if (title !== undefined) payload.title = title;
    if (bordered !== undefined) payload.bordered = bordered;
    if (scrollOffset !== undefined) payload.scroll_offset = scrollOffset;
    if (scrollPx !== undefined) payload.scroll_px = scrollPx;
    if (window !== undefined) payload.items_window = window;
    const wire: Record<string, unknown> = { id: nodeId, list: payload };
    dragRoleWire(wire, options);
    return wire;
  }

  const callbacks = callbacksFrom({
    on_select: onSelect as AnyCallback | undefined,
    on_activate: onActivate as AnyCallback | undefined,
    on_selection: onSelection as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    on_click: onClick as AnyCallback | undefined,
    on_scroll: onScroll as AnyCallback | undefined,
    on_rows_requested: onRowsRequested as AnyCallback | undefined,
    ...dragRoleCallbacks(options),
  });
  return sized({ kind: "list", id, callbacks, children: {}, build }, options);
}

export interface IconGridOptions extends LayoutOptions, DragRoleOptions {
  id?: string;
  /**
   * The tile index to render as selected -- defaults to `0`, the same as
   * the underlying `IconGrid` field it fills. While this stays unset, the
   * host owns and advances the cursor on its own (clicks, arrow keys) --
   * the same uncontrolled-unless-pinned shape {@link ListOptions}' own
   * `selected` follows; pass a value on every render only to pin the
   * cursor from app state, and once sent it latches as controlled for
   * this widget id and does not go back.
   */
  selected?: number;
  /**
   * The first visible tile-row -- the same uncontrolled-unless-pinned
   * shape as `selected` above, but for scroll position: a mouse wheel
   * notch or a scrollbar drag/track click moves it on its own and
   * reports the new value as a `ScrollOffsetChanged` event, falling
   * through to `onEvent` the same way `KeyPressed` does, the same way
   * {@link FormOptions}' own `scrollOffset` works.
   */
  scrollOffset?: number;
  /**
   * Optional `[width, height]` tile size hint, in the layout caller's
   * native units (cells on TUI, pixels on a pixel backend). Omitted, the
   * widget picks its own default.
   */
  tileSize?: [number, number];
  hasFocus?: boolean;
  onSelect?: (idx: number) => void;
  onActivate?: (idx: number) => void;
  onContextMenu?: (idx: number, position: Point) => void;
}

/**
 * An `IconGrid` -- a 2D grid of icon-and-label tiles (a folder's icon
 * view, a palette of swatches). `onSelect` fires on `SelectionChanged`
 * (arrow keys moving the 2D cursor, or a click); `onActivate` on
 * `ItemActivated` (Enter, or a mouse double-click) -- the same
 * "open this tile" pairing {@link List}'s own `onActivate` documents.
 * `onContextMenu(idx, position)` fires on a right-click or the Menu key /
 * Shift+F10 on the selected tile (`ContextMenuRequested`). `KeyPressed`
 * falls through to `onEvent`.
 *
 * `draggable`/`dropTarget`/`onDragStart`/`onDragOver`/`onDrop` are the
 * same generic drag-gesture surface `Table`'s own documents -- see
 * {@link DragRoleOptions}.
 */
export function IconGrid(items: IconGridItemDescriptor[], options: IconGridOptions = {}): Node {
  const { id = null, selected, scrollOffset, tileSize, hasFocus = false, onSelect, onActivate, onContextMenu } =
    options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      items,
      selected_idx: selected ?? 0,
      has_focus: hasFocus,
    };
    if (scrollOffset !== undefined) payload.scroll_offset = scrollOffset;
    if (tileSize !== undefined) payload.tile_size = tileSize;
    const wire: Record<string, unknown> = { id: nodeId, icon_grid: payload };
    dragRoleWire(wire, options);
    return wire;
  }

  const callbacks = callbacksFrom({
    on_select: onSelect as AnyCallback | undefined,
    on_activate: onActivate as AnyCallback | undefined,
    on_context_menu: onContextMenu as AnyCallback | undefined,
    ...dragRoleCallbacks(options),
  });
  return sized({ kind: "icon_grid", id, callbacks, children: {}, build }, options);
}

// --- cell grid / editor ------------------------------------------------------

/** One `CellGrid` cell: a wire `Cell`, or a bare string for an unstyled one. */
export type CellGridCell = CellDescriptor | string;

/** An absolute `[row, col]` sheet position. */
export type CellPos = [number, number];

/**
 * One column's width in {@link CellGridOptions.colWidths}: a number of
 * character-widths (portable: the same size on every backend), `"Nfr"` for a
 * proportional fill share of whatever width is left over once every other
 * column is accounted for (a `"1fr"`/`"1fr"` pair splits the remainder
 * evenly, like a CSS Grid track), or `"auto"` to fall back to
 * {@link CellGridOptions.colWidth} for that one column.
 */
export type CellGridColumnWidth = number | "auto" | `${number}fr`;

function cellGridColumnWidthWire(width: CellGridColumnWidth): unknown {
  if (width === "auto") return undefined;
  if (typeof width === "number") return { Fixed: width };
  const weight = Number(width.slice(0, -2));
  return { Fr: weight };
}

/**
 * A `CellGrid` checkbox cell (`CellKind.Checkbox`) at `checked` -- a real
 * checkbox on a pixel backend, `[x]`/`[ ]` on TUI. A click or Space flips
 * it and fires {@link CellGridOptions.onToggle} instead of starting an
 * edit, even with {@link CellGridOptions.editOnClick} set. Named
 * `cellGridCheckbox` rather than `Checkbox` to avoid colliding with the
 * standalone {@link Checkbox} node -- this is a cell value, not a widget.
 */
export function cellGridCheckbox(checked = false): CellGridCell {
  return { text: "", kind: { Checkbox: { checked } } };
}

export interface CellGridOptions extends LayoutOptions {
  id?: string;
  /** Total rows in the sheet; defaults to `cells.length` (every row loaded). */
  rowCount?: number;
  /** Total columns in the sheet; defaults to the longest row of `cells`. */
  colCount?: number;
  /**
   * Row height in portable units -- the same convention every other
   * quadraui layout node sizes in: `1` is exactly one text line on every
   * backend. Defaults to `1`.
   */
  rowHeight?: number;
  /**
   * The default column width in portable units -- `1` is one character's
   * advance on every backend. Defaults to `12`, for any column with no
   * `colWidths` entry.
   */
  colWidth?: number;
  /**
   * Per-column width override, keyed by absolute column index -- a fixed
   * portable size, a proportional fill share (`"1fr"`), or `"auto"` (this
   * column's own `colWidth`). A Name/Value/Description table passes
   * `{ 1: "1fr", 2: "1fr" }` to stretch its last two columns to the pane
   * the way Bruno or VS Code's own property grids do, instead of
   * truncating at a fixed character count.
   */
  colWidths?: Record<number, CellGridColumnWidth>;
  /**
   * Per-row height override, keyed by absolute row index, in **portable
   * units** -- the `rowHeight` convention applied per row rather than to
   * the whole sheet. A row with no entry falls back to `rowHeight`.
   */
  rowHeights?: Record<number, number>;
  /** Column header labels, keyed by absolute column index. */
  colLabels?: Record<number, string>;
  /** Row header labels, keyed by absolute row index. */
  rowLabels?: Record<number, string>;
  showColHeaders?: boolean;
  showRowHeaders?: boolean;
  showScrollbar?: boolean;
  columnSeparators?: boolean;
  striped?: boolean;
  frozenRows?: number;
  frozenCols?: number;
  /** The absolute row/column `cells[0][0]` sits at, when `cells` holds only a loaded window of the sheet. */
  loadedRowStart?: number;
  loadedColStart?: number;
  /** The active cell -- usually `onNavigate`'s last `cursor`. */
  cursor?: CellPos;
  /** The other corner of a rectangular selection -- usually `onNavigate`'s last `selectionAnchor`. */
  selectionAnchor?: CellPos | null;
  rowScroll?: number;
  colScroll?: number;
  /** The in-progress inline edit of `cursor` -- `onEditStart`/`onEditChange`'s last `edit`, `null` after a commit or cancel. */
  editing?: CellEditState | null;
  editMode?: CellEditMode;
  /**
   * A single click on an editable (non-checkbox) cell starts its inline
   * edit there, caret placed at the clicked position -- Bruno's/VS
   * Code's form-table convention, rather than click-to-navigate-only.
   * `false` (the default) leaves a plain click navigating only; a
   * double-click always starts an edit at the clicked position
   * regardless of this flag, the same as a real spreadsheet. Has no
   * effect on a {@link cellGridCheckbox} cell, which always toggles on
   * click and never starts an edit.
   */
  editOnClick?: boolean;
  hasFocus?: boolean;
  onNavigate?: (cursor: CellPos, selectionAnchor: CellPos | null, rowScroll: number, colScroll: number) => void;
  onCursorMove?: (row: number, col: number) => void;
  onCellsRequested?: (rowStart: number, colStart: number, rows: number, cols: number) => void;
  onEditRequest?: (row: number, col: number) => void;
  onEditStart?: (row: number, col: number, edit: CellEditState) => void;
  onEditChange?: (row: number, col: number, edit: CellEditState) => void;
  onEditCommit?: (row: number, col: number, text: string) => void;
  onEditCancel?: (row: number, col: number) => void;
  /** Fires on `CellToggled` -- a click or Space on a {@link cellGridCheckbox} cell. */
  onToggle?: (row: number, col: number, checked: boolean) => void;
  /**
   * Fires on `CellClicked`, alongside whichever of the other callbacks the
   * same press already fires -- a hook for a per-row action (e.g. a
   * delete icon in its own column) without a dedicated button widget.
   */
  onCellClick?: (row: number, col: number, button: string) => void;
}

function numberKeyed<T>(map: Record<number, T> | undefined): Record<string, T> | undefined {
  if (map === undefined) return undefined;
  const out: Record<string, T> = {};
  for (const [key, value] of Object.entries(map)) out[String(key)] = value;
  return out;
}

/**
 * A `CellGrid` spreadsheet. Navigation and inline editing run inside the
 * widget itself; this builder only reports what they did. The grid's
 * cursor, selection, scroll and in-progress edit are app state, sent back on
 * every render through `cursor`/`selectionAnchor`/`rowScroll`/`colScroll`/
 * `editing` -- keep whatever the callbacks below last reported, or the next
 * render puts the grid back where it was.
 *
 * `onNavigate(cursor, selectionAnchor, rowScroll, colScroll)` fires on
 * `Navigated` (a click, an arrow, Tab/Shift+Tab across the row, a page
 * key); `onEditStart(row, col, edit)` on `CellEditStarted` (typing a
 * character, F2, Enter, a click with `editOnClick` set, or a
 * double-click); `onEditChange(row, col, edit)` on `CellEditChanged`
 * (each keystroke of the edit); `onEditCommit(row, col, text)` on
 * `CellEditCommitted` (Enter, Tab or an arrow while editing);
 * `onEditCancel(row, col)` on `CellEditCancelled` (Escape).
 * `onCellsRequested(rowStart, colStart, rows, cols)` fires on
 * `CellsRequested` when `cells` holds only a window of the sheet and a move
 * brings unloaded cells into view; answer it by rendering that block with
 * `loadedRowStart`/`loadedColStart`. `onCursorMove` and `onEditRequest`
 * answer `CursorMoved` and `CellEditRequested`. `onToggle(row, col,
 * checked)` fires on `CellToggled` -- a click or Space on a
 * {@link cellGridCheckbox} cell. `onCellClick(row, col, button)` fires on
 * `CellClicked`, alongside whichever of the above the same press already
 * fires.
 */
export function CellGrid(cells: CellGridCell[][], options: CellGridOptions = {}): Node {
  const {
    id = null,
    rowCount,
    colCount,
    rowHeight = 1,
    colWidth = 12,
    colWidths,
    rowHeights,
    colLabels,
    rowLabels,
    showColHeaders,
    showRowHeaders,
    showScrollbar,
    columnSeparators,
    striped,
    frozenRows,
    frozenCols,
    loadedRowStart,
    loadedColStart,
    cursor,
    selectionAnchor,
    rowScroll,
    colScroll,
    editing,
    editMode,
    editOnClick,
    hasFocus,
    onNavigate,
    onCursorMove,
    onCellsRequested,
    onEditRequest,
    onEditStart,
    onEditChange,
    onEditCommit,
    onEditCancel,
    onToggle,
    onCellClick,
  } = options;

  const wireCells: CellDescriptor[][] = cells.map((row) =>
    row.map((cell) => (typeof cell === "string" ? { text: cell } : cell)),
  );

  const colSizes: Record<string, unknown> | undefined = colWidths
    ? Object.fromEntries(
        Object.entries(colWidths)
          .map(([col, width]) => [col, cellGridColumnWidthWire(width)] as const)
          .filter(([, wire]) => wire !== undefined),
      )
    : undefined;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      cells: wireCells,
      row_count: rowCount ?? wireCells.length,
      col_count: colCount ?? wireCells.reduce((widest, row) => Math.max(widest, row.length), 0),
      // Portable units (`row_height`/`col_width`): `1.0`/`12.0` resolve to
      // one text line and twelve character-widths on every backend,
      // instead of the one-pixel rows/columns a literal
      // `default_row_height`/`default_col_width` of `1`/`12` would paint
      // on a pixel backend.
      row_height: rowHeight,
      col_width: colWidth,
    };
    const optional: Record<string, unknown> = {
      col_sizes: colSizes && Object.keys(colSizes).length > 0 ? colSizes : undefined,
      row_sizes: numberKeyed(rowHeights),
      col_labels: numberKeyed(colLabels),
      row_labels: numberKeyed(rowLabels),
      show_col_headers: showColHeaders,
      show_row_headers: showRowHeaders,
      show_scrollbar: showScrollbar,
      column_separators: columnSeparators,
      striped,
      frozen_rows: frozenRows,
      frozen_cols: frozenCols,
      loaded_row_start: loadedRowStart,
      loaded_col_start: loadedColStart,
      cursor,
      selection_anchor: selectionAnchor,
      row_scroll: rowScroll,
      col_scroll: colScroll,
      editing,
      edit_mode: editMode,
      edit_on_click: editOnClick,
      has_focus: hasFocus,
    };
    for (const [key, value] of Object.entries(optional)) {
      if (value !== undefined) payload[key] = value;
    }
    return { id: nodeId, cell_grid: payload };
  }

  const callbacks = callbacksFrom({
    on_navigate: onNavigate as AnyCallback | undefined,
    on_cursor_move: onCursorMove as AnyCallback | undefined,
    on_cells_requested: onCellsRequested as AnyCallback | undefined,
    on_edit_request: onEditRequest as AnyCallback | undefined,
    on_edit_start: onEditStart as AnyCallback | undefined,
    on_edit_change: onEditChange as AnyCallback | undefined,
    on_edit_commit: onEditCommit as AnyCallback | undefined,
    on_edit_cancel: onEditCancel as AnyCallback | undefined,
    on_toggle: onToggle as AnyCallback | undefined,
    on_cell_click: onCellClick as AnyCallback | undefined,
  });
  return sized({ kind: "cell_grid", id, callbacks, children: {}, build }, options);
}

/** A buffer position in an {@link Editor}: zero-based line and character column. */
export interface EditorPos {
  line: number;
  col: number;
}

export interface EditorOptions extends LayoutOptions {
  id?: string;
  /**
   * Syntax-highlight spans, indexed by buffer line: `highlights[n]` styles
   * line `n` of `text` with byte-offset `{start_byte, end_byte, style}`
   * ranges. The `Editor` kind paints whatever spans it is given and has no
   * language-aware highlighter of its own, so these come from the app's
   * highlighter.
   */
  highlights?: EditorStyledSpan[][];
  /** First buffer line shown; defaults to `0`. */
  scrollTop?: number;
  /** Character columns scrolled horizontally. */
  scrollLeft?: number;
  /** The cursor, in buffer coordinates; omitted, no cursor is painted. */
  cursor?: EditorPos | null;
  cursorShape?: CursorShape;
  selection?: EditorSelection | null;
  /**
   * Secondary cursor positions for multi-cursor editing (e.g. Alt-D),
   * in the same buffer coordinates as {@link EditorOptions.cursor}. Each
   * position scrolled above `scrollTop` is omitted, the same way the
   * primary `cursor` is.
   */
  extraCursors?: EditorPos[];
  /** Extra selections for Ctrl+D word-multi-cursor, in buffer coordinates. */
  extraSelections?: EditorSelection[];
  /** Paint a line-number gutter; defaults to `true`. */
  lineNumbers?: boolean;
  /** Highlight the cursor's line. */
  cursorline?: boolean;
  /** Tab stop width for expanding `\t`; defaults to `4`. */
  tabstop?: number;
  /** Whether this is the focused editor pane; defaults to `true`. */
  isActive?: boolean;
  /** Fires on `Pointer`: a press, drag or move over the text or gutter, resolved to a buffer hit. */
  onPointer?: (hit: EditorHit, col: number, kind: PointerKind, mods: Modifiers) => void;
  /** Fires on `Scrollbar`: a press or drag on a scrollbar, as a fraction of its track. */
  onScrollbar?: (axis: ScrollAxis, fraction: number, kind: PointerKind, mods: Modifiers) => void;
  /** Fires on `Wheel`. */
  onWheel?: (dx: number, dy: number, mods: Modifiers) => void;
}

/**
 * A read-mostly `Editor` viewport over `text`, one painted row per
 * `\n`-separated line from `scrollTop` on. Highlighting is the
 * `highlights` option's per-line spans. The `Editor` kind does not edit
 * its buffer: `onPointer`/`onScrollbar`/`onWheel` report gestures resolved
 * against its layout, and the app moves `cursor`/`scrollTop` in response.
 *
 * An app that wants a *typed-in* buffer (an editable, syntax-highlighted
 * body) still builds that from `Editor` rather than reaching for an
 * unstyled `TextArea`: `Editor`'s own `Interactive::handle` leaves every
 * key unconsumed, so while it is focused each keystroke arrives as the
 * same plain top-level `KeyPressed` `AppOptions.onEvent` already documents
 * for "a keyboard-driven app ... with no single widget owning the keys".
 * Track focus with `App._focusedId`, mutate the app's own buffer and
 * `highlights` in that handler, and hand the updated `text`/`cursor` back
 * on the next render -- see `tests/app_cellgrid_editor.test.ts`'s own
 * "leaves keys unconsumed" case for the round trip.
 */
export function Editor(text: string, options: EditorOptions = {}): Node {
  const {
    id = null,
    highlights,
    scrollTop = 0,
    scrollLeft,
    cursor,
    cursorShape = "Bar",
    selection,
    extraCursors,
    extraSelections,
    lineNumbers = true,
    cursorline = false,
    tabstop = 4,
    isActive = true,
    onPointer,
    onScrollbar,
    onWheel,
  } = options;

  const bufferLines = text.split("\n");
  const digits = String(bufferLines.length).length;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const lines = bufferLines.slice(scrollTop).map((raw, offset) => {
      const lineIdx = scrollTop + offset;
      return {
        raw_text: raw,
        // No trailing space: `Editor::gutter_text` is the number alone ("  42"); the pixel
        // painter right-aligns it inside `gutter_char_width` and keeps its own one-column gap.
        gutter_text: lineNumbers ? String(lineIdx + 1).padStart(digits) : "",
        spans: highlights?.[lineIdx] ?? [],
        line_idx: lineIdx,
        is_current_line: cursor != null && cursor.line === lineIdx,
      };
    });
    const payload: Record<string, unknown> = {
      id: nodeId,
      rect: { x: 0, y: 0, width: 0, height: 0 },
      lines,
      scroll_top: scrollTop,
      total_lines: bufferLines.length,
      is_active: isActive,
      show_active_bg: false,
      has_git_diff: false,
      has_breakpoints: false,
      tabstop,
      cursorline,
      gutter_char_width: lineNumbers ? digits + 1 : 0,
      max_col: bufferLines.reduce((widest, line) => Math.max(widest, [...line].length), 0),
    };
    if (scrollLeft !== undefined) payload.scroll_left = scrollLeft;
    if (selection !== undefined) payload.selection = selection;
    if (cursor != null && cursor.line >= scrollTop) {
      payload.cursor = { pos: { view_line: cursor.line - scrollTop, col: cursor.col }, shape: cursorShape };
    }
    if (extraCursors !== undefined) {
      payload.extra_cursors = extraCursors
        .filter((pos) => pos.line >= scrollTop)
        .map((pos) => ({ view_line: pos.line - scrollTop, col: pos.col }));
    }
    if (extraSelections !== undefined) payload.extra_selections = extraSelections;
    return { id: nodeId, editor: payload };
  }

  const callbacks = callbacksFrom({
    on_pointer: onPointer as AnyCallback | undefined,
    on_scrollbar: onScrollbar as AnyCallback | undefined,
    on_wheel: onWheel as AnyCallback | undefined,
  });
  return sized({ kind: "editor", id, callbacks, children: {}, build }, options);
}

// --- forms / form fields -----------------------------------------------

/** `{text, fg: null, bg: null}` -- the plain-text `StyledText` shape every `label`/`hint` field option below accepts as a bare string, so a caller never has to spell out a `StyledText` literal just to label a field. */
function plainText(text: string): StyledText {
  return { spans: [{ text, fg: null, bg: null }] };
}

function fieldLabel(label: string | StyledText): StyledText {
  return typeof label === "string" ? plainText(label) : label;
}

/**
 * Options every field kind below shares -- the `FormField` keys
 * that sit alongside `kind`, not inside it. `id` is the field's own wire
 * id; omitted, {@link Form} derives `${formId}:field:${index}` for it, the
 * same positional auto-id shape {@link Tabs}' own tabs use.
 */
export interface FormFieldCommonOptions {
  id?: string;
  hint?: string | StyledText;
  disabled?: boolean;
  validation?: ValidationState | null;
  labelPosition?: LabelPosition | null;
  labelAlign?: LabelAlign | null;
  labelWidth?: number | null;
  tabIndex?: number | null;
  controlWidth?: ControlWidth | null;
  minControlWidth?: number | null;
  rowAlign?: RowAlign | null;
}

/**
 * One {@link Form} field, awaiting its own wire id -- built by one of
 * `TextInputField`/`DropdownField`/`ToggleField`/`SliderField`/
 * `PasswordField`/`TextAreaField` below. Not a {@link Node}: a
 * `FormField` is a flat entry in `Form.fields`, not a
 * child in the layout tree, so it has no `children` slot of its own and
 * resolves its id from {@link Form}'s own `build` directly rather than
 * through `./runtime.ts`'s `walk`. Passing one of these directly into a
 * container (`Column([ToggleField(...)])`) instead of `Form`'s own
 * `fields` array is a mistake `./runtime.ts`'s `isNode`/`walk` cannot
 * catch -- it has no `children`, so it fails neither the `isNode` check
 * nor the `TypeError` path, and is passed through as a raw object
 * containing a function.
 */
export interface FormFieldSpec {
  id: string | null;
  callbacks: Readonly<Record<string, AnyCallback>>;
  build(fieldId: string): Record<string, unknown>;
}

function fieldPayload(
  fieldId: string,
  label: string | StyledText,
  kind: Record<string, unknown> | string,
  common: FormFieldCommonOptions,
): Record<string, unknown> {
  const payload: Record<string, unknown> = { id: fieldId, label: fieldLabel(label), kind };
  if (common.hint !== undefined) payload.hint = fieldLabel(common.hint);
  if (common.disabled !== undefined) payload.disabled = common.disabled;
  if (common.validation !== undefined) payload.validation = common.validation;
  if (common.labelPosition !== undefined) payload.label_position = common.labelPosition;
  if (common.labelAlign !== undefined) payload.label_align = common.labelAlign;
  if (common.labelWidth !== undefined) payload.label_width = common.labelWidth;
  if (common.tabIndex !== undefined) payload.tab_index = common.tabIndex;
  if (common.controlWidth !== undefined) payload.control_width = common.controlWidth;
  if (common.minControlWidth !== undefined) payload.min_control_width = common.minControlWidth;
  if (common.rowAlign !== undefined) payload.row_align = common.rowAlign;
  return payload;
}

export interface TextInputFieldOptions extends FormFieldCommonOptions {
  placeholder?: string;
  cursor?: number | null;
  selectionAnchor?: number | null;
  /** Fires on `FormEvent::TextInputChanged` -- every keystroke. */
  onChange?: (value: string) => void;
  /** Fires on `FormEvent::TextInputCommitted` -- Enter while this field is focused. */
  onSubmit?: (value: string) => void;
}

/** A `FieldKind::TextInput` field: a single-line editable value with its own label. */
export function TextInputField(label: string | StyledText, value: string, options: TextInputFieldOptions = {}): FormFieldSpec {
  const { id = null, placeholder, cursor, selectionAnchor, onChange, onSubmit, ...common } = options;

  function build(fieldId: string): Record<string, unknown> {
    const kind: Record<string, unknown> = { value };
    if (placeholder !== undefined) kind.placeholder = placeholder;
    if (cursor !== undefined) kind.cursor = cursor;
    if (selectionAnchor !== undefined) kind.selection_anchor = selectionAnchor;
    return fieldPayload(fieldId, label, { TextInput: kind }, common);
  }

  const callbacks = callbacksFrom({
    on_change: onChange as AnyCallback | undefined,
    on_submit: onSubmit as AnyCallback | undefined,
  });
  return { id, callbacks, build };
}

export interface PasswordFieldOptions extends FormFieldCommonOptions {
  placeholder?: string;
  cursor?: number | null;
  maskChar?: string;
  /** Fires on `FormEvent::TextInputChanged` -- every keystroke. */
  onChange?: (value: string) => void;
  /** Fires on `FormEvent::TextInputCommitted` -- Enter while this field is focused. */
  onSubmit?: (value: string) => void;
}

/** A `FieldKind::PasswordInput` field -- {@link TextInputField}'s masked sibling. */
export function PasswordField(label: string | StyledText, value: string, options: PasswordFieldOptions = {}): FormFieldSpec {
  const { id = null, placeholder, cursor, maskChar, onChange, onSubmit, ...common } = options;

  function build(fieldId: string): Record<string, unknown> {
    const kind: Record<string, unknown> = { value };
    if (placeholder !== undefined) kind.placeholder = placeholder;
    if (cursor !== undefined) kind.cursor = cursor;
    if (maskChar !== undefined) kind.mask_char = maskChar;
    return fieldPayload(fieldId, label, { PasswordInput: kind }, common);
  }

  const callbacks = callbacksFrom({
    on_change: onChange as AnyCallback | undefined,
    on_submit: onSubmit as AnyCallback | undefined,
  });
  return { id, callbacks, build };
}

export interface TextAreaFieldOptions extends FormFieldCommonOptions {
  placeholder?: string;
  cursor?: number | null;
  visibleRows?: number;
  /** Fires on `FormEvent::TextInputChanged` -- every keystroke. */
  onChange?: (value: string) => void;
}

/**
 * A `FieldKind::TextArea` field. No `onSubmit` -- unlike
 * {@link TextInputField}/{@link PasswordField}, Enter inserts a newline on a
 * focused `TextArea` instead of committing, so it never emits
 * `FormEvent::TextInputCommitted`.
 */
export function TextAreaField(label: string | StyledText, value: string, options: TextAreaFieldOptions = {}): FormFieldSpec {
  const { id = null, placeholder, cursor, visibleRows, onChange, ...common } = options;

  function build(fieldId: string): Record<string, unknown> {
    const kind: Record<string, unknown> = { value };
    if (placeholder !== undefined) kind.placeholder = placeholder;
    if (cursor !== undefined) kind.cursor = cursor;
    if (visibleRows !== undefined) kind.visible_rows = visibleRows;
    return fieldPayload(fieldId, label, { TextArea: kind }, common);
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return { id, callbacks, build };
}

export interface ToggleFieldOptions extends FormFieldCommonOptions {
  /** Fires on `FormEvent::ToggleChanged`. */
  onChange?: (value: boolean) => void;
}

/** A `FieldKind::Toggle` field -- an on/off field, the Form-embedded sibling of the standalone {@link Checkbox} leaf. */
export function ToggleField(label: string | StyledText, value: boolean, options: ToggleFieldOptions = {}): FormFieldSpec {
  const { id = null, onChange, ...common } = options;

  function build(fieldId: string): Record<string, unknown> {
    return fieldPayload(fieldId, label, { Toggle: { value } }, common);
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return { id, callbacks, build };
}

export interface SliderFieldOptions extends FormFieldCommonOptions {
  step?: number;
  /** Fires on `FormEvent::SliderChanged`. */
  onChange?: (value: number) => void;
}

/** A `FieldKind::Slider` field. */
export function SliderField(
  label: string | StyledText,
  value: number,
  min: number,
  max: number,
  options: SliderFieldOptions = {},
): FormFieldSpec {
  const { id = null, step, onChange, ...common } = options;

  function build(fieldId: string): Record<string, unknown> {
    const kind: Record<string, unknown> = { value, min, max };
    if (step !== undefined) kind.step = step;
    return fieldPayload(fieldId, label, { Slider: kind }, common);
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return { id, callbacks, build };
}

export interface DropdownFieldOptions extends FormFieldCommonOptions {
  /** Fires on `FormEvent::DropdownChanged`. */
  onChange?: (selectedIdx: number) => void;
}

/** A `FieldKind::Dropdown` field -- a closed-options "select" field. */
export function DropdownField(
  label: string | StyledText,
  choices: StyledText[],
  selectedIdx: number,
  options: DropdownFieldOptions = {},
): FormFieldSpec {
  const { id = null, onChange, ...common } = options;

  function build(fieldId: string): Record<string, unknown> {
    return fieldPayload(fieldId, label, { Dropdown: { options: choices, selected_idx: selectedIdx } }, common);
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return { id, callbacks, build };
}

/** One {@link RadioField} option: a plain label (auto-id'd from its position), or an already-built {@link RadioOptionDescriptor} for an explicit id/`disabled`. */
export type RadioFieldOption = string | RadioOptionDescriptor;

function radioOptionWire(option: RadioFieldOption, fieldId: string, index: number): RadioOptionDescriptor {
  return typeof option === "string" ? { id: `${fieldId}:option:${index}`, label: option } : option;
}

export interface RadioFieldOptions extends FormFieldCommonOptions {
  inline?: boolean;
  focused?: boolean;
  /** Fires on `FormEvent::RadioChanged`. */
  onChange?: (selectedIdx: number) => void;
}

/**
 * A `FieldKind::RadioGroup` field: a fixed set of mutually exclusive
 * `options`, one radio button per option. `inline` lays them out on one
 * row (`( ) SQLite  (•) Postgres  ( ) MySQL`) instead of stacked one per
 * row. Up/Down/Left/Right move the cursor and select immediately
 * (engine-owned, wrapping, skipping disabled options); `onChange(selectedIdx)`
 * fires on every resulting `FormEvent::RadioChanged`.
 */
export function RadioField(
  label: string | StyledText,
  options: RadioFieldOption[],
  selected: number | null,
  fieldOptions: RadioFieldOptions = {},
): FormFieldSpec {
  const { id = null, inline, focused, onChange, ...common } = fieldOptions;

  function build(fieldId: string): Record<string, unknown> {
    const kind: Record<string, unknown> = {
      id: fieldId,
      options: options.map((option, index) => radioOptionWire(option, fieldId, index)),
      selected,
    };
    if (inline !== undefined) kind.inline = inline;
    if (focused !== undefined) kind.focused = focused;
    return fieldPayload(fieldId, label, { RadioGroup: kind }, common);
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return { id, callbacks, build };
}

export interface NumberFieldOptions extends FormFieldCommonOptions {
  step?: number;
  precision?: number;
  draft?: string | null;
  focused?: boolean;
  /** Fires on `FormEvent::NumberChanged` -- a stepper click, arrow key or mouse wheel. */
  onChange?: (value: number) => void;
}

/**
 * A `FieldKind::NumberInput` field: a bounded numeric value with stepper
 * buttons, bounded by `min..=max`. The stepper buttons, Up/Down and the
 * mouse wheel step by `step` (engine-owned) and fire `onChange(newValue)`
 * on every resulting `FormEvent::NumberChanged`. Typing a digit starts an
 * in-progress draft instead, committed on Enter (`FormEvent::NumberCommitted`)
 * or discarded on Escape (`FormEvent::NumberCancelled`) -- this builder only
 * wires the direct `onChange` path; read a `NumberDraftChanged`/
 * `NumberCommitted`/`NumberCancelled` off `AppOptions.onEvent`'s raw
 * `{"Form": [id, activation]}` shape for the typed-entry round trip.
 */
export function NumberField(
  label: string | StyledText,
  value: number,
  min: number,
  max: number,
  options: NumberFieldOptions = {},
): FormFieldSpec {
  const { id = null, step, precision, draft, focused, onChange, ...common } = options;

  function build(fieldId: string): Record<string, unknown> {
    const kind: Record<string, unknown> = { id: fieldId, value, min, max };
    if (step !== undefined) kind.step = step;
    if (precision !== undefined) kind.precision = precision;
    if (draft !== undefined) kind.draft = draft;
    if (focused !== undefined) kind.focused = focused;
    return fieldPayload(fieldId, label, { NumberInput: kind }, common);
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return { id, callbacks, build };
}

/** Resolves field `i`'s own wire id: its own explicit id, or `${formId}:field:${i}` -- {@link Tabs}' own `${nodeId}:tab:${i}` auto-id, restated for a field. */
function formFieldId(formId: string, spec: FormFieldSpec, index: number): string {
  return spec.id ?? `${formId}:field:${index}`;
}

export interface FormOptions extends LayoutOptions {
  id?: string;
  focusedField?: WidgetId | null;
  scrollOffset?: number;
  hasFocus?: boolean;
  labelPosition?: LabelPosition;
  labelAlign?: LabelAlign;
  labelWidth?: number | null;
  controlWidth?: ControlWidth;
  minControlWidth?: number | null;
  spacing?: FormSpacing;
}

/**
 * A `Form`: a vertical list of labeled fields built from
 * `TextInputField`/`DropdownField`/`ToggleField`/`SliderField`/
 * `PasswordField`/`TextAreaField` above. Each field's own `onChange`/
 * `onSubmit` is registered under that field's own resolved id (see
 * `Node.extraCallbacks`'s own doc) -- `Form` itself takes no callbacks,
 * since nothing on the wire targets the form as a whole the way a field
 * change does.
 */
export function Form(fields: FormFieldSpec[], options: FormOptions = {}): Node {
  const {
    id = null,
    focusedField,
    scrollOffset,
    hasFocus,
    labelPosition,
    labelAlign,
    labelWidth,
    controlWidth,
    minControlWidth,
    spacing,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const wiredFields = fields.map((spec, i) => spec.build(formFieldId(nodeId, spec, i)));
    const payload: Record<string, unknown> = { id: nodeId, fields: wiredFields };
    if (focusedField !== undefined) payload.focused_field = focusedField;
    if (scrollOffset !== undefined) payload.scroll_offset = scrollOffset;
    if (hasFocus !== undefined) payload.has_focus = hasFocus;
    if (labelPosition !== undefined) payload.label_position = labelPosition;
    if (labelAlign !== undefined) payload.label_align = labelAlign;
    if (labelWidth !== undefined) payload.label_width = labelWidth;
    if (controlWidth !== undefined) payload.control_width = controlWidth;
    if (minControlWidth !== undefined) payload.min_control_width = minControlWidth;
    if (spacing !== undefined) payload.spacing = spacing;
    return { id: nodeId, form: payload };
  }

  function extraCallbacks(nodeId: string): Record<string, Record<string, AnyCallback>> {
    const result: Record<string, Record<string, AnyCallback>> = {};
    fields.forEach((spec, i) => {
      if (Object.keys(spec.callbacks).length > 0) {
        result[formFieldId(nodeId, spec, i)] = spec.callbacks;
      }
    });
    return result;
  }

  return sized({ kind: "form", id, callbacks: {}, children: {}, build, extraCallbacks }, options);
}

// --- standalone leaves matching a Form field kind -----------------------
//
// Each of these mirrors a `Form` field kind above but stands on its own in
// the layout tree as a `LayoutLeafNode` -- not a `FormField` --
// with no `label`/`hint`/validation chrome of its own. Despite that, each
// still emits its change through the same `FormEvent` shapes (see
// `./runtime.ts`'s `FORM_FIELD_EVENT_MAP`), wrapped in the same `"Form"`
// `UiEvent` key a real `Form` field uses -- the backend reuses one field
// controller for both, keyed by this leaf's own id.
//
// `TextInput`/`Toggle` have no standalone-leaf constructor here: the
// standalone `text_input`/`switch` wire kinds are their own, differently
// shaped descriptors (`TextInput.lines: string[]`, a
// multi-line editor; `Switch`), not a `FieldKind::TextInput`/
// `FieldKind::Toggle` payload -- out of scope for this additive pass.

export interface CheckboxOptions extends LayoutOptions {
  id?: string;
  disabled?: boolean;
  focused?: boolean;
  /** Fires on `FormEvent::ToggleChanged`. */
  onChange?: (value: boolean) => void;
}

/** A `Checkbox` leaf. */
export function Checkbox(value: boolean, options: CheckboxOptions = {}): Node {
  const { id = null, disabled, focused, onChange } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, value };
    if (disabled !== undefined) payload.disabled = disabled;
    if (focused !== undefined) payload.focused = focused;
    return { id: nodeId, checkbox: payload };
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return sized({ kind: "checkbox", id, callbacks, children: {}, build }, options);
}

export interface SliderOptions {
  id?: string;
  step?: number;
  disabled?: boolean;
  focused?: boolean;
  /** Fires on `FormEvent::SliderChanged`. */
  onChange?: (value: number) => void;
}

/** A `Slider` leaf. */
export function Slider(value: number, min: number, max: number, options: SliderOptions = {}): Node {
  const { id = null, step, disabled, focused, onChange } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, value, min, max };
    if (step !== undefined) payload.step = step;
    if (disabled !== undefined) payload.disabled = disabled;
    if (focused !== undefined) payload.focused = focused;
    return { id: nodeId, slider: payload };
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return { kind: "slider", id, callbacks, children: {}, build };
}

export interface SelectOptions extends LayoutOptions {
  id?: string;
  selectedIdx?: number;
  disabled?: boolean;
  focused?: boolean;
  /** Fires on `FormEvent::DropdownChanged`. */
  onChange?: (selectedIdx: number) => void;
}

/** A `Select` leaf -- the standalone sibling of {@link DropdownField}. */
export function Select(choices: string[], options: SelectOptions = {}): Node {
  const { id = null, selectedIdx, disabled, focused, onChange } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, options: choices };
    if (selectedIdx !== undefined) payload.selected_idx = selectedIdx;
    if (disabled !== undefined) payload.disabled = disabled;
    if (focused !== undefined) payload.focused = focused;
    return { id: nodeId, select: payload };
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return sized({ kind: "select", id, callbacks, children: {}, build }, options);
}

export interface ComboBoxOptions extends LayoutOptions {
  id?: string;
  /** Last confirmed value, shown once the field loses its live edit. Defaults to `text`. */
  committed?: string;
  /** Whether the filtered dropdown is currently shown. Controlled, not widget-owned: the
   * widget only ever reads this field, so a click does nothing unless `onTextChange` (and
   * `focused`, for a keyboard open) feeds it back as `true`; see the `ComboBox` doc below. */
  open?: boolean;
  /** Cursor index into the *filtered* list. The widget only reads this; `onHighlightChange`
   * must feed Up/Down/a row hover back into it for the highlight to move. */
  highlighted?: number | null;
  disabled?: boolean;
  /** Keyboard focus. The widget only reads this; `handle_key` ignores every key, including
   * Enter/Escape/Up/Down, until the app sets it `true` (typically from `FocusChanged`). */
  focused?: boolean;
  /** Inset of the field's text from its left and right edges (pixels on a native backend,
   * whole cells inside the border on TUI); widens the field's natural width to match. */
  paddingX?: number;
  /** Fires on `FormEvent::ComboBoxTextChanged` -- every keystroke in the live edit buffer,
   * and also the field's own click-to-open affordance (the event carries the unchanged
   * `text`). Apply contract: set `text` to the given value *and* `open = true`. */
  onTextChange?: (text: string) => void;
  /** Fires on `FormEvent::ComboBoxHighlightChanged` -- Up/Down moving the dropdown cursor
   * while open. Apply contract: set `highlighted` to the given index. Omitting this leaves
   * the arrow keys doing nothing, since the widget never moves its own `highlighted`. */
  onHighlightChange?: (index: number) => void;
  /** Fires on `FormEvent::ComboBoxCommitted` -- Enter, or picking a row in the open list.
   * Apply contract: set `committed` and `text` to the given value and `open = false`. */
  onCommit?: (value: string) => void;
  /** Fires on `FormEvent::ComboBoxCancelled` -- Escape, or an outside click while editing.
   * Apply contract: reset `text` back to `committed` and set `open = false`. */
  onCancel?: () => void;
}

/**
 * A `ComboBox` leaf: a free-text field backed by a fixed `choices` list,
 * with a type-ahead filtered dropdown anchored under it (the same floating
 * `Popup` {@link DropdownField}/{@link Select} use) -- a searchable picker,
 * unlike those two closed-choice dropdowns.
 *
 * **Controlled, not widget-owned.** Unlike `DropdownField`/`Select`, the
 * box never latches its own `open`/`highlighted`/`focused` -- those are
 * plain descriptor fields it only reads, and every event it emits
 * (`onTextChange`, `onHighlightChange`, `onCommit`, `onCancel`) exists to
 * be applied back onto them on the next render, per each option's own
 * apply contract above. Skip the round-trip (e.g. `ComboBox(choices, "",
 * {onCommit})` with nothing else wired) and the field opens on a click
 * but never shows a row, because nothing ever sets `open`/`text`; Up/Down
 * does nothing, because nothing ever sets `highlighted` or `focused`.
 */
export function ComboBox(choices: string[], text: string, options: ComboBoxOptions = {}): Node {
  const {
    id = null,
    committed,
    open,
    highlighted,
    disabled,
    focused,
    paddingX,
    onTextChange,
    onHighlightChange,
    onCommit,
    onCancel,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, options: choices, text };
    if (committed !== undefined) payload.committed = committed;
    if (open !== undefined) payload.open = open;
    if (highlighted !== undefined) payload.highlighted = highlighted;
    if (disabled !== undefined) payload.disabled = disabled;
    if (focused !== undefined) payload.focused = focused;
    if (paddingX !== undefined) payload.padding_x = paddingX;
    return { id: nodeId, combo_box: payload };
  }

  const callbacks = callbacksFrom({
    on_text_change: onTextChange as AnyCallback | undefined,
    on_highlight_change: onHighlightChange as AnyCallback | undefined,
    on_commit: onCommit as AnyCallback | undefined,
    on_cancel: onCancel as AnyCallback | undefined,
  });
  return sized({ kind: "combo_box", id, callbacks, children: {}, build }, options);
}

export interface PasswordOptions extends LayoutOptions {
  id?: string;
  cursor?: number | null;
  hasFocus?: boolean;
  maskChar?: string;
  /** Fires on `FormEvent::TextInputChanged` -- every keystroke. */
  onChange?: (value: string) => void;
  /** Fires on `FormEvent::TextInputCommitted` -- Enter while this leaf is focused. */
  onSubmit?: (value: string) => void;
}

/** A `PasswordInput` leaf -- the standalone sibling of {@link PasswordField}. */
export function Password(value: string, options: PasswordOptions = {}): Node {
  const { id = null, cursor, hasFocus, maskChar, onChange, onSubmit } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, value };
    if (cursor !== undefined) payload.cursor = cursor;
    if (hasFocus !== undefined) payload.has_focus = hasFocus;
    if (maskChar !== undefined) payload.mask_char = maskChar;
    return { id: nodeId, password: payload };
  }

  const callbacks = callbacksFrom({
    on_change: onChange as AnyCallback | undefined,
    on_submit: onSubmit as AnyCallback | undefined,
  });
  return sized({ kind: "password", id, callbacks, children: {}, build }, options);
}

export interface TextAreaOptions extends LayoutOptions {
  id?: string;
  placeholder?: string | null;
  cursor?: number | null;
  hasFocus?: boolean;
  visibleRows?: number;
  /** Fires on `FormEvent::TextInputChanged` -- every keystroke. */
  onChange?: (value: string) => void;
}

/** A `TextArea` leaf -- the standalone sibling of {@link TextAreaField}; see that field's own doc for why there is no `onSubmit`. */
export function TextArea(value: string, options: TextAreaOptions = {}): Node {
  const { id = null, placeholder, cursor, hasFocus, visibleRows, onChange } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, value };
    if (placeholder != null) payload.placeholder = placeholder;
    if (cursor !== undefined) payload.cursor = cursor;
    if (hasFocus !== undefined) payload.has_focus = hasFocus;
    if (visibleRows !== undefined) payload.visible_rows = visibleRows;
    return { id: nodeId, textarea: payload };
  }

  const callbacks = callbacksFrom({ on_change: onChange as AnyCallback | undefined });
  return sized({ kind: "textarea", id, callbacks, children: {}, build }, options);
}

export interface StatusBarOptions extends LayoutOptions {
  id?: string;
  onSegmentClick?: (segmentId: WidgetId) => void;
}

/** A `StatusBar`. `onSegmentClick` fires on `SegmentClicked`, with that segment's own `id`. */
export function StatusBar(
  leftSegments: StatusBarSegment[],
  rightSegments: StatusBarSegment[],
  options: StatusBarOptions = {},
): Node {
  const { id = null, onSegmentClick } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    return {
      id: nodeId,
      status_bar: { id: nodeId, left_segments: leftSegments, right_segments: rightSegments },
    };
  }

  const callbacks = callbacksFrom({ on_segment_click: onSegmentClick as AnyCallback | undefined });
  return sized({ kind: "status_bar", id, callbacks, children: {}, build }, options);
}

/** Where a {@link TextDisplay}/{@link Text} sits vertically in a slot taller than its lines. */
export type TextVAlign = "Top" | "Center" | "Bottom";

const VALIGN_JUSTIFY: Record<TextVAlign, string> = { Top: "start", Center: "center", Bottom: "end" };

export interface TextDisplayOptions extends LayoutOptions {
  id?: string;
  /** Paint a scrollbar and make the pane a Tab stop the keyboard can scroll. */
  showScrollbar?: boolean;
  /** Inset from the slot's edges: a number for every side, `{ x, y }` for an axis pair, or
   * per-edge `{ left, top, right, bottom }`, in the same portable pixels a `Column`'s
   * `padding` takes (quantised to whole cells on TUI). */
  padding?: PaddingValue;
  /** Vertical position of the lines in a slot taller than they are. With it set, the
   * display takes its content height rather than filling the slot. */
  valign?: TextVAlign;
}

interface InsetLeafOptions extends LayoutOptions {
  padding?: PaddingValue;
  valign?: TextVAlign;
}

/**
 * Places any leaf in its slot: a `Column` around `leaf` carrying `padding`
 * and justifying it per `valign`, so the slot's `size`/`min`/`max` belong
 * to the column and the leaf keeps its own main-axis extent inside it --
 * its natural content height for a `Text`/`TextDisplay` leaf, or an
 * explicit fixed height a caller ({@link Button}) already set on `leaf`
 * itself before calling this.
 */
function insetLeaf(leaf: Node, options: InsetLeafOptions): Node {
  const { padding, valign } = options;
  if (valign !== undefined && !(valign in VALIGN_JUSTIFY)) {
    throw new TypeError(`valign must be one of Top, Center, Bottom, not ${String(valign)}`);
  }

  function build(_nodeId: string, children: Record<string, unknown>): Record<string, unknown> {
    const wire: Record<string, unknown> = { column: compactChildren(children.items as unknown[]) };
    if (padding !== undefined) wire.padding = padding;
    if (valign !== undefined) wire.justify = VALIGN_JUSTIFY[valign];
    return wire;
  }

  return sized({ kind: "column", id: null, callbacks: {}, children: { items: [leaf] }, build }, options);
}

/**
 * A `TextDisplay` leaf -- plain read-only text. It is not a Tab stop;
 * `showScrollbar: true` paints a scrollbar and makes the pane a Tab stop
 * the keyboard can scroll, as in Rust. `padding` insets the text from its
 * slot's edges and `valign` positions it vertically within the slot.
 */
export function TextDisplay(lines: TextDisplayLineDescriptor[], options: TextDisplayOptions = {}): Node {
  const { id = null, showScrollbar = false, padding, valign, autoFocus, ...rest } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, lines };
    if (showScrollbar) payload.show_scrollbar = true;
    return { id: nodeId, text_display: payload };
  }

  const leaf: Node = { kind: "text_display", id, callbacks: {}, children: {}, build };
  if (padding === undefined && valign === undefined) return sized(leaf, options);
  let innerLeaf = valign === undefined ? leaf : sized(leaf, { size: "content" });
  if (autoFocus) innerLeaf = sized(innerLeaf, { autoFocus: true });
  return insetLeaf(innerLeaf, { ...rest, padding, valign });
}

/**
 * Plain text: a {@link TextDisplay} with one unstyled line per
 * `\n`-separated line of `text`. Sized to its content by default, so a
 * label in a `Column` takes one row rather than an equal share; pass
 * `size: "EqualShare"` for an equal share instead. `padding`/`valign`
 * place the label in its slot -- e.g. `Text("CONNECTIONS", { padding: { x: 8 },
 * valign: "Center", size: 32 })` for a header inset from the edge and
 * centred in a fixed-height strip.
 */
export function Text(text: string, options: TextDisplayOptions = {}): Node {
  const lines = text.split("\n").map((line) => ({ spans: [{ text: line }] }));
  const { padding, valign, ...rest } = { size: "content" as SizeSpec, ...options };
  if (padding === undefined && valign === undefined) return TextDisplay(lines, rest);
  const leaf = TextDisplay(lines, {
    id: rest.id,
    showScrollbar: rest.showScrollbar,
    size: "content",
    autoFocus: rest.autoFocus,
  });
  return insetLeaf(leaf, {
    padding,
    valign,
    size: rest.size,
    min: rest.min,
    max: rest.max,
    style: rest.style,
    class: rest.class,
  });
}

export interface ButtonOptions extends LayoutOptions {
  id?: string;
  onClick?: () => void;
  variant?: ButtonVariant;
  icon?: Icon;
  iconPosition?: ButtonIconPosition;
  tooltip?: string;
  focused?: boolean;
  disabled?: boolean;
  /** Fixed vertical extent in portable pixels, independent of a taller
   * `Row`'s cross-axis slot -- see {@link Button}'s own doc. */
  height?: number;
  valign?: TextVAlign;
  padding?: PaddingValue;
}

/**
 * A `Button` leaf. `quadraui` hit-tests a press landing on the
 * leaf and replaces it outright with a `ButtonActivated` event naming the
 * button, for both a pointer click on its body and an `Enter`/`Space` while
 * it holds real keyboard focus. `onClick` is dispatched by `./runtime.ts`'s
 * `App` itself, from that activation or -- for a button this layer marked
 * `focused` without the engine's own focus tree agreeing -- from a raw
 * `Enter`/`Space` `KeyPressed`.
 *
 * `height` fixes the button's own vertical extent in portable pixels --
 * e.g. a 24px pill in a `Row` whose cross-axis slot (the row's own
 * height) is taller -- instead of stretching to fill whatever slot its
 * container hands it (a `Row`'s cross-axis default is to stretch every
 * child to its own full height, which is what makes an icon-only button
 * balloon to match a taller label alongside it). `valign` (`"Top"`,
 * `"Center"` or `"Bottom"`) positions that pill within the slot, and
 * `padding` insets it further. Giving any of `height`/`valign`/`padding`
 * without `height` itself sizes the button to its own natural content
 * height first, so it reads as a pill rather than staying stretched. All
 * three place the leaf through the same `Column`-wrapping trick `Text`'s
 * own `padding`/`valign` already use, and are a no-op unless the
 * enclosing container hands this button a taller slot than its own
 * resolved height.
 */
export function Button(label: string, options: ButtonOptions = {}): Node {
  const { id = null, onClick, variant, icon, iconPosition, tooltip, focused, disabled, height, valign, padding } =
    options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, label };
    if (variant !== undefined) payload.variant = variant;
    if (icon !== undefined) payload.icon = icon;
    if (iconPosition !== undefined) payload.icon_position = iconPosition;
    if (tooltip !== undefined) payload.tooltip = tooltip;
    if (focused !== undefined) payload.focused = focused;
    if (disabled !== undefined) payload.disabled = disabled;
    return { id: nodeId, button: payload };
  }

  const callbacks = callbacksFrom({ on_click: onClick as AnyCallback | undefined });
  const leaf: Node = { kind: "button", id, callbacks, children: {}, build };
  if (height === undefined && valign === undefined && padding === undefined) {
    return sized(leaf, options);
  }
  const sizedLeaf = sized(leaf, { size: height ?? "content", autoFocus: options.autoFocus });
  return insetLeaf(sizedLeaf, {
    padding,
    valign,
    size: options.size,
    min: options.min,
    max: options.max,
    style: options.style,
    class: options.class,
  });
}

let toolbarAutoIds = 0;

export interface ToolbarOptions {
  id?: string;
}

/**
 * A raw `ToolbarDescriptor` -- not a `Node`: every place a toolbar can go
 * ({@link SidebarPanel}'s own `toolbar`, a `LayoutLeafNode`'s `"toolbar"`
 * key) wants the descriptor object directly, and the bindings don't yet
 * route toolbar button clicks to an event (see `Button`'s own
 * doc on why `onClick` lives on {@link Button}, not here).
 *
 * Because this result never passes through `Node`/`./runtime.ts`'s `walk`,
 * omitting `id` can't fall back to a tree-position auto-id the way every
 * other constructor here does -- there is no tree position to derive it
 * from. It falls back to a call-order counter instead, stable only as long
 * as this call site runs the same number of times, in the same order, on
 * every render. That holds for the common case (build one `Toolbar(...)`
 * once, e.g. as a module-level constant reused every frame); give an
 * explicit `id` if constructing a fresh one inside `view()` itself.
 */
export function Toolbar(buttons: ToolbarButtonDescriptor[], options: ToolbarOptions = {}): ToolbarDescriptor {
  const resolvedId = options.id ?? `auto:toolbar:${toolbarAutoIds++}`;
  return { id: resolvedId, buttons };
}

export interface ToolbarStripOptions extends LayoutOptions {
  id?: string;
  /** Main-axis direction the buttons flow along. */
  orientation?: ToolbarOrientation;
  /** What happens to buttons that do not fit: clipped, wrapped, or moved into an overflow menu. */
  overflow?: ToolbarOverflow;
  /** Blank space between each pair of adjacent top-level buttons. */
  itemGap?: number;
  /** Index of the keyboard-focused button. */
  focusedIndex?: number;
  /** Background colour of the strip. */
  bg?: Color;
  /** Fires when an `Action` button is clicked, or activated with Enter/Space while focused; `isActive` is the button's toggled state after the click. */
  onClick?: (id: string, isActive: boolean) => void;
  /** Fires when a child of an `exclusive` `Group` is chosen, instead of `onClick`. */
  onGroupSelect?: (group: string, id: string) => void;
  /**
   * Fires when a `MenuButton`'s menu is requested. `rect` is that pill's own
   * painted bounds, surface-absolute -- the same anchor shape `showOverlay`'s
   * own anchor argument takes, so a host can open a `ContextMenu` there
   * without re-deriving the bounds itself.
   */
  onMenu?: (id: string, rect: Rect) => void;
  /**
   * Fires when the overflow chevron is clicked, for a toolbar with
   * `overflow: "Menu"`. `rect` is that chevron's own painted bounds, in the
   * same surface-absolute space {@link ToolbarStripOptions.onMenu}'s `rect`
   * uses.
   */
  onOverflow?: (id: string, rect: Rect) => void;
  /** Where button/label text sits within a slot taller than one text row -- give the strip a taller `size`/`min` to have a slot to position within. */
  valign?: ToolbarVAlign;
  /**
   * Extra px/DIPs between an `Action`/`MenuButton`'s own highlight/focus-ring pill and the slot
   * it occupies, on every native (GTK/macOS/Win-GUI) backend -- also grows the strip's own
   * default height so it needn't be sized explicitly for the room. A no-op on TUI, which has no
   * sub-cell geometry to inset into.
   */
  buttonPadding?: number;
  /**
   * Fixed px/DIP height for that same pill, independent of the slot's own height -- positioned
   * within it per `valign`. Same native-pixel-only, no-op-on-TUI story as {@link buttonPadding}.
   */
  buttonHeight?: number;
}

/**
 * A standalone `Toolbar` strip that reports its clicks. `buttons` are the
 * same `ToolbarButton` wire values {@link Toolbar} takes; unlike that
 * descriptor helper, which only feeds {@link SidebarPanel}'s `toolbar`
 * slot, this is a node, so a click reaches `onClick` and friends.
 */
export function ToolbarStrip(buttons: ToolbarButtonDescriptor[], options: ToolbarStripOptions = {}): Node {
  const {
    id = null,
    orientation,
    overflow,
    itemGap,
    focusedIndex,
    bg,
    valign,
    buttonPadding,
    buttonHeight,
    onClick,
    onGroupSelect,
    onMenu,
    onOverflow,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, buttons };
    if (orientation !== undefined) payload.orientation = orientation;
    if (overflow !== undefined) payload.overflow = overflow;
    if (itemGap !== undefined) payload.item_gap = itemGap;
    if (focusedIndex !== undefined) payload.focused_index = focusedIndex;
    if (bg !== undefined) payload.bg = bg;
    if (valign !== undefined) payload.valign = valign;
    if (buttonPadding !== undefined) payload.button_padding = buttonPadding;
    if (buttonHeight !== undefined) payload.button_height = buttonHeight;
    return { id: nodeId, toolbar: payload };
  }

  const callbacks = callbacksFrom({
    on_click: onClick as AnyCallback | undefined,
    on_group_select: onGroupSelect as AnyCallback | undefined,
    on_menu: onMenu as AnyCallback | undefined,
    on_overflow: onOverflow as AnyCallback | undefined,
  });
  return sized({ kind: "toolbar", id, callbacks, children: {}, build }, options);
}

// --- chat ---------------------------------------------------------------

/** The `Chat` descriptor's fields without its `id`, which the node supplies. */
export type ChatFields = Omit<ChatDescriptor, "id">;

/**
 * The state of one {@link Chat}. A chat is controlled: it paints exactly the
 * fields it is sent, and each gesture (typing, scrolling, folding a turn,
 * moving focus) comes back as an event the app has to store. A `ChatModel`
 * holds those fields and stores the events for you -- {@link Chat} wires its
 * write-back events to {@link ChatModel.apply} -- so the app only keeps the
 * model, changes what it owns (`transcript`, `busy`, `status`) and reacts to
 * `onSubmit`/`onStop`.
 *
 * Storing an event runs the library's own `Chat::apply`
 * ({@link chatApply}), not a copy of it.
 */
export class ChatModel {
  /** The descriptor fields sent each frame. Change them directly. */
  fields: ChatFields;

  constructor(fields: ChatFields = {}) {
    this.fields = { ...fields };
  }

  /** Stores one event the chat reported; the semantic ones (`Submit`, `Cancelled`, ...) change nothing. */
  apply(event: ChatEvent): void {
    const { id: _id, ...rest } = chatApply({ id: "", ...this.fields }, event) as ChatDescriptor;
    this.fields = rest;
  }

  /** Appends a turn. A string is plain text; pass a `StyledText` for styled spans. */
  pushTurn(role: ChatRole, text: string | StyledText): void {
    const turn = { role, text: typeof text === "string" ? plainText(text) : text };
    this.fields.transcript = [...(this.fields.transcript ?? []), turn];
  }

  /** The input buffer as one string, `\n` between lines. */
  get inputText(): string {
    return (this.fields.input_lines ?? [""]).join("\n");
  }

  /** Empties the input and puts the caret at its start -- what an app does after a `Submit`. */
  clearInput(): void {
    this.fields.input_lines = [""];
    this.fields.input_cursor = [0, 0];
    this.fields.input_anchor = null;
    this.fields.input_scroll_offset = 0;
  }
}

export interface ChatOptions extends LayoutOptions {
  id?: string;
  /** Fires on `Submit` with the whole input (lines joined by `\n`). The app appends it to the transcript and calls {@link ChatModel.clearInput}. */
  onSubmit?: (text: string) => void;
  /** Fires on `StopRequested` -- Stop was clicked while `busy`. */
  onStop?: () => void;
  /** Fires on `Cancelled` -- Esc was pressed. */
  onCancel?: () => void;
  /** Fires on `KeyPressed` -- a key the chat did not consume. */
  onKey?: (key: string, modifiers: Modifiers) => void;
  /** Fires on `TurnClicked`; `rowInTurn` 0 is the role header row. */
  onTurnClick?: (turnIdx: number, rowInTurn: number) => void;
  /** Fires after the model has stored a write-back event (`InputChanged`, `TranscriptScrolled`, `FocusedTurnChanged`, `TurnCollapsed`). */
  onChange?: (event: ChatEvent) => void;
}

/**
 * A `Chat` -- a status strip, a scrollable transcript and a multi-line
 * composer with a Send/Stop button, as one widget. `model` holds its
 * state ({@link ChatModel}); the widget's own write-back events are stored
 * on it before any `onChange` runs. Give the chat a fixed `id` when more
 * than one is on screen.
 */
export function Chat(model: ChatModel, options: ChatOptions = {}): Node {
  const { id = null, onSubmit, onStop, onCancel, onKey, onTurnClick, onChange } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    return { id: nodeId, chat: { ...model.fields, id: nodeId } };
  }

  const callbacks = callbacksFrom({
    on_submit: onSubmit as AnyCallback | undefined,
    on_stop: onStop as AnyCallback | undefined,
    on_cancel: onCancel as AnyCallback | undefined,
    on_key: onKey as AnyCallback | undefined,
    on_turn_click: onTurnClick as AnyCallback | undefined,
    on_chat_state: ((event: ChatEvent) => {
      model.apply(event);
      onChange?.(event);
    }) as AnyCallback,
  });
  return sized({ kind: "chat", id, callbacks, children: {}, build }, options);
}

export interface BreadcrumbsOptions extends LayoutOptions {
  id?: string;
  overflow?: BreadcrumbsOverflow;
  separator?: string;
  hasFocus?: boolean;
  focusedIndex?: number;
  /** Fires on `CrumbClicked` -- a crumb was clicked (or activated via Enter/Space while it holds keyboard focus). */
  onClick?: (index: number) => void;
  /** Fires on `EditRequested` -- a click landed on the bar's own empty trailing space, the host's cue to swap in a text field for "Go to Folder". */
  onEditRequest?: () => void;
  /** Fires on `CrumbMenuRequested` -- a right-click landed on a crumb, for an Explorer-style sibling menu opened at `position`. */
  onCrumbMenu?: (index: number, position: Point) => void;
}

/**
 * A `Breadcrumbs` path bar -- a file manager's address/path bar. `crumbs`
 * is a plain array of `Crumb` wire objects (`{ text: ... }`, optionally
 * `icon`), typed against the generated wire type directly per this
 * module's own doc.
 */
export function Breadcrumbs(crumbs: CrumbDescriptor[], options: BreadcrumbsOptions = {}): Node {
  const { id = null, overflow, separator, hasFocus, focusedIndex, onClick, onEditRequest, onCrumbMenu } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, crumbs };
    if (overflow !== undefined) payload.overflow = overflow;
    if (separator !== undefined) payload.separator = separator;
    if (hasFocus !== undefined) payload.has_focus = hasFocus;
    if (focusedIndex !== undefined) payload.focused_index = focusedIndex;
    return { id: nodeId, breadcrumbs: payload };
  }

  const callbacks = callbacksFrom({
    on_click: onClick as AnyCallback | undefined,
    on_edit_request: onEditRequest as AnyCallback | undefined,
    on_crumb_menu: onCrumbMenu as AnyCallback | undefined,
  });
  return sized({ kind: "breadcrumbs", id, callbacks, children: {}, build }, options);
}

// --- application menu bar ------------------------------------------------

let menuAutoIds = 0;
let menuItemAutoIds = 0;
let acceleratorAutoIds = 0;

/**
 * `keyEquivalent` -> the wire `Accelerator` a rasteriser renders as the
 * item's right-aligned shortcut hint (`render_accelerator`, `⌘S` on macOS,
 * `Ctrl+S` elsewhere). A plain string (vim-style `<C-S-t>` or plus-style
 * `"Ctrl+Shift+T"`, either parses -- see `quadraui::accelerator::
 * KeyBinding::Literal`'s own doc) is the common case; an already-built
 * `Accelerator` passes through unchanged, per this module's own doc on
 * typing a payload parameter against the generated wire type directly.
 *
 * Beyond the rendered hint, the runtime itself matches a raw key press
 * against this item's `key_equivalent` -- with Ctrl and Cmd folded into
 * one "primary" modifier, so `"Ctrl+K"` fires on a real Cmd+K press too,
 * and vice versa -- and activates the item the same way a click does
 * (`onActivate`), whenever no focused widget (a text field's own Ctrl+C,
 * say) claims the key first. This is separate from `PlatformServices::
 * registerGlobalShortcut`/`UiEvent::Accelerator`, which an app still
 * reaches for itself for a shortcut that has to work with no menu
 * involved at all.
 */
function keyEquivalentWire(value: string | Accelerator, ownerId: string | undefined): Accelerator {
  if (typeof value !== "string") {
    return value;
  }
  const id = ownerId !== undefined ? `${ownerId}:key_equivalent` : `auto:accel:${acceleratorAutoIds++}`;
  return { id, binding: { Literal: value }, scope: "Global", label: null };
}

export interface MenuItemOptions {
  id?: string;
  keyEquivalent?: string | Accelerator;
  enabled?: boolean;
  checked?: boolean | null;
  icon?: Icon;
  detail?: string | StyledText;
  submenu?: MenuItemSpec[];
}

/**
 * One `MenuItem(...)`/`MenuSeparator()` result: a `ContextMenuItem`
 * awaiting its wire shape, held in a `Menu(...)`'s own `items` or another
 * `MenuItemSpec`'s own `submenu`. Not a `Node` -- a menu's items aren't
 * separate layout-tree children, they're embedded in the one `menu_bar`
 * leaf {@link MenuBar} itself builds; see its own doc for how an item's
 * `id` still reaches `onActivate` without being one.
 */
export interface MenuItemSpec {
  id: string | undefined;
  submenu: MenuItemSpec[] | undefined;
  build(): ContextMenuItemDescriptor;
}

/**
 * One action (or submenu parent) in a `Menu(...)`'s own `items`, or nested
 * under another `MenuItem`'s own `submenu` -- a `ContextMenuItem` on the
 * wire. `id` defaults to a call-order auto-id (there is no tree position
 * to derive one from, the same {@link Toolbar}'s own doc explains); give
 * an explicit one to have `MenuBar`'s `onActivate` name it meaningfully,
 * or if this item is itself a `submenu` parent with no action of its own,
 * which never activates.
 *
 * `keyEquivalent` is the item's keyboard shortcut, rendered right-aligned
 * (see {@link keyEquivalentWire}'s own doc); `enabled: false` dims the row
 * and makes a click emit nothing; `checked` (`true`/`false`, `null`/
 * omitted for "no checkmark state at all") paints a leading `✓` or
 * reserves its column; `submenu` nests another cascade under this item
 * instead of making it an action -- an item with a `submenu` ignores a
 * click/Enter as an activation and opens the nested list instead, the
 * same way a `Menu`'s own top-level item does.
 */
export function MenuItem(label: string | StyledText, options: MenuItemOptions = {}): MenuItemSpec {
  const { id, keyEquivalent, enabled, checked, icon, detail, submenu } = options;
  const resolvedId = id ?? `auto:menu_item:${menuItemAutoIds++}`;
  return {
    id: resolvedId,
    submenu,
    build(): ContextMenuItemDescriptor {
      const payload: ContextMenuItemDescriptor = { id: resolvedId, label: fieldLabel(label) };
      if (keyEquivalent !== undefined) payload.key_equivalent = keyEquivalentWire(keyEquivalent, resolvedId);
      if (enabled === false) payload.disabled = true;
      if (checked !== undefined) payload.checked = checked;
      if (icon !== undefined) payload.icon = icon;
      if (detail !== undefined) payload.detail = fieldLabel(detail);
      if (submenu !== undefined) payload.submenu = submenu.map((item) => item.build());
      return payload;
    },
  };
}

/** A non-interactive divider row in a `Menu`'s own `items`/a `MenuItem`'s own `submenu` -- a `ContextMenuItem` with `id: null`. */
export function MenuSeparator(): MenuItemSpec {
  return {
    id: undefined,
    submenu: undefined,
    build(): ContextMenuItemDescriptor {
      return { id: null, label: { spans: [] } };
    },
  };
}

export interface MenuOptions {
  id?: string;
  enabled?: boolean;
}

/**
 * One top-level menu (`"&File"`, `"&Edit"`, ...) in a `MenuBar(...)`'s own
 * `menus`, with `items` (built with `MenuItem`/`MenuSeparator`) as its
 * dropdown. `&` in `label` marks the Alt-activation character, the same
 * convention `MenuDef.label`'s own doc documents. `id` defaults to a
 * call-order auto-id, the same fallback `MenuItem`'s own doc explains
 * (there is no tree position to derive one from); `enabled: false` dims
 * the bar item and it does not open.
 */
export interface MenuSpec {
  id: string;
  items: MenuItemSpec[];
  build(): MenuDefDescriptor;
}

export function Menu(label: string, items: MenuItemSpec[], options: MenuOptions = {}): MenuSpec {
  const { id, enabled } = options;
  const resolvedId = id ?? `auto:menu:${menuAutoIds++}`;
  return {
    id: resolvedId,
    items,
    build(): MenuDefDescriptor {
      const payload: MenuDefDescriptor = { id: resolvedId, label, submenu: items.map((item) => item.build()) };
      if (enabled === false) payload.disabled = true;
      return payload;
    },
  };
}

function menuItemIds(items: MenuItemSpec[], out: string[]): void {
  for (const item of items) {
    if (item.id !== undefined) out.push(item.id);
    if (item.submenu !== undefined) menuItemIds(item.submenu, out);
  }
}

export interface MenuBarOptions extends LayoutOptions {
  id?: string;
  onActivate?: (itemId: string) => void;
}

/**
 * An application menu bar -- a `menu_bar` leaf (`quadraui::compose::
 * AppMenu`), built from `Menu(...)`/`MenuItem(...)`/`MenuSeparator()`
 * instead of a raw wire object. Installs through the native menu bar on a
 * backend that has one (macOS `NSMenu`; `Backend::installMenuBar`) and
 * paints its own dropdown cascade in-window otherwise (TUI; `Alt+<the
 * `&`-marked letter>`/`F10`/a click opens it, arrow keys and Enter
 * navigate it, Escape/an outside press closes it) -- which one a given
 * frame gets is the host's own call (`Backend::effectiveMenuStyle`),
 * transparent to this node.
 *
 * `onActivate(itemId)` fires once an item with no `submenu` of its own is
 * picked -- a click, or Enter on the keyboard-highlighted row -- for both
 * presentations: `UiEvent::MenuActivated` is the one event a native
 * install and this leaf's own in-window dropdown both report
 * (`quadraui::compose::AppMenuEvent::intoUiEvent`'s own doc), so one
 * callback covers both without this layer needing to know which
 * presentation painted this frame.
 *
 * Which menu is open and where the highlight sits inside it
 * (`AppMenuEvent::Changed`) is visible state `quadraui::compose::AppMenu`
 * documents as host-owned -- unlike every other node in this module,
 * there's no tree position to hang that echo on, so `App` keeps it
 * itself, per bar id, and this node reads last frame's value back through
 * `./runtime.ts`'s own binding (see {@link currentMenuViews}'s doc);
 * nothing in `view()` needs to track or apply it by hand. An app rendering
 * this same `menus` tree through a raw `QuiApp` (not `App`) instead gets
 * the lower-level contract `quadraui-py`'s own test suite documents: it
 * must echo `AppMenuEvent::Changed` itself.
 *
 * `options.size` defaults to `"content"` (one row), the same default
 * {@link Text} carries, so placing this as a `Column`/`Row` child doesn't
 * claim an equal share of the stack by default; pass `size: undefined`
 * (via a spread, since `"content"` is the parameter default here, not a
 * literal in `options`) for that instead.
 */
export function MenuBar(menus: MenuSpec[], options: MenuBarOptions = {}): Node {
  const { id = null, onActivate, size = "content" } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const views = currentMenuViews;
    const view = views !== null ? (views[nodeId] ??= {}) : {};
    const payload: Record<string, unknown> = { id: nodeId, items: menus.map((menu) => menu.build()), ...view };
    return { id: nodeId, menu_bar: payload };
  }

  function extraCallbacks(_nodeId: string): Record<string, Record<string, AnyCallback>> {
    if (onActivate === undefined) {
      return {};
    }
    const itemIds: string[] = [];
    for (const menu of menus) {
      menuItemIds(menu.items, itemIds);
    }
    const result: Record<string, Record<string, AnyCallback>> = {};
    for (const itemId of itemIds) {
      result[itemId] = { on_activate: onActivate as AnyCallback };
    }
    return result;
  }

  return sized({ kind: "menu_bar", id, callbacks: {}, children: {}, build, extraCallbacks }, { ...options, size });
}

export interface TextFieldOptions extends LayoutOptions {
  id?: string;
  placeholder?: string;
  /** `[cursor, anchor]`, both byte offsets into `value`; `anchor: null` is a bare caret, a non-`null` anchor a selected range. */
  selection?: [number, number | null];
  hasFocus?: boolean;
  clearable?: boolean;
  leadingIcon?: Icon;
  /** Fires on `FormEvent::TextInputChanged` -- every keystroke. */
  onChange?: (value: string) => void;
  /** Fires on `FormEvent::TextInputCommitted` -- Enter while this leaf is focused. */
  onSubmit?: (value: string) => void;
  /**
   * Fires on Escape while this leaf holds real keyboard focus.
   * `quadraui::TextField` itself has no Escape behaviour of its own (it
   * falls through unclaimed), so `./runtime.ts`'s own `_dispatch` claims
   * it ahead of the default quit keys whenever a `TextField` registered
   * one; nothing fires if `onCancel` is omitted and Escape continues on
   * to `onEvent`/the default quit keys as before.
   */
  onCancel?: () => void;
}

/**
 * A standalone, framed `TextField` leaf -- an address bar or a search box
 * with no `Form` row around it. `onChange(newValue)` fires on every
 * keystroke (`FormEvent::TextInputChanged`); `onSubmit(value)` fires once,
 * on Enter (`FormEvent::TextInputCommitted`) -- the same pair
 * {@link TextInputField}/{@link Password} already document.
 */
export function TextField(value: string, options: TextFieldOptions = {}): Node {
  const { id = null, placeholder = "", selection, hasFocus = false, clearable, leadingIcon, onChange, onSubmit, onCancel } =
    options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, value, placeholder, has_focus: hasFocus };
    if (selection !== undefined) {
      const [cursor, anchor] = selection;
      payload.cursor = cursor;
      payload.selection_anchor = anchor;
    }
    if (clearable !== undefined) payload.clearable = clearable;
    if (leadingIcon !== undefined) payload.leading_icon = leadingIcon;
    return { id: nodeId, text_field: payload };
  }

  const callbacks = callbacksFrom({
    on_change: onChange as AnyCallback | undefined,
    on_submit: onSubmit as AnyCallback | undefined,
    on_cancel: onCancel as AnyCallback | undefined,
  });
  return sized({ kind: "text_field", id, callbacks, children: {}, build }, options);
}

/**
 * Where an {@link Image}'s encoded bytes come from: a filesystem path, raw
 * encoded bytes already read into memory, or an already-tagged wire
 * `ImageSource` (`{Path: ...}`/`{Bytes: [...]}`), passed through unchanged.
 */
export type ImageSourceSpec = ImageSource | string | Uint8Array;

function imageSourceWire(source: ImageSourceSpec): ImageSource {
  if (typeof source === "string") {
    return { Path: source };
  }
  if (source instanceof Uint8Array) {
    return { Bytes: Array.from(source) };
  }
  return source;
}

export interface ImageOptions extends LayoutOptions {
  id?: string;
  fit?: ImageFit;
  fallbackText?: string;
  /** The image's own natural pixel dimensions, if already known. */
  intrinsicSize?: [number, number];
}

/**
 * An `Image` leaf -- a preview thumbnail or a static picture, with no
 * children and no events of its own (`quadraui::Image` is
 * `non_interactive!`). `fit` is the CSS-`object-fit`-style mapping of the
 * image's own pixels onto its target rect (`"Contain"`/`"Cover"`/`"Fill"`/
 * `"None"`). `fallbackText` is painted in its place on every backend and
 * every failure mode TUI can hit decoding real pixels (no `tui-images`
 * feature, a terminal that hasn't confirmed Kitty-protocol graphics
 * support, a real decode failure) -- it is what a forced-legacy terminal
 * caps profile always renders instead of pixels, so it is worth setting
 * even when the common case paints real graphics.
 */
export function Image(source: ImageSourceSpec, options: ImageOptions = {}): Node {
  const { id = null, fit = "Contain", fallbackText = "", intrinsicSize } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      source: imageSourceWire(source),
      fit,
      fallback_text: fallbackText,
    };
    if (intrinsicSize !== undefined) payload.intrinsic_size = intrinsicSize;
    return { id: nodeId, image: payload };
  }

  return sized({ kind: "image", id, callbacks: {}, children: {}, build }, options);
}

// --- command center / palette / terminal / chart / diff view / progress --

export interface CommandCenterOptions extends LayoutOptions {
  id?: string;
  backEnabled?: boolean;
  forwardEnabled?: boolean;
  searchLabel?: string;
  onBack?: () => void;
  onForward?: () => void;
  onSearch?: () => void;
}

/**
 * A `CommandCenter` strip: back/forward nav arrows plus a clickable search
 * box. `onBack`/`onForward` fire on a left press on the corresponding
 * arrow while it is enabled; `onSearch` on a press on the search box --
 * all three from the single `CommandCenterActivated` event the widget
 * emits, keyed by {@link CommandCenterTarget}. `searchLabel` is the text
 * shown inside the search box; an empty string hides it entirely.
 */
export function CommandCenter(options: CommandCenterOptions = {}): Node {
  const { id = null, backEnabled = false, forwardEnabled = false, searchLabel = "", onBack, onForward, onSearch } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    return {
      id: nodeId,
      command_center: {
        id: nodeId,
        back_enabled: backEnabled,
        forward_enabled: forwardEnabled,
        search_label: searchLabel,
      },
    };
  }

  const callbacks = callbacksFrom({
    on_back: onBack as AnyCallback | undefined,
    on_forward: onForward as AnyCallback | undefined,
    on_search: onSearch as AnyCallback | undefined,
  });
  return sized({ kind: "command_center", id, callbacks, children: {}, build }, options);
}

export interface PaletteOptions extends LayoutOptions {
  id?: string;
  title?: string;
  query?: string;
  queryCursor?: number;
  selectedIdx?: number;
  scrollOffset?: number;
  totalCount?: number;
  hasFocus?: boolean;
  showQuery?: boolean;
  createLabel?: string;
  preview?: PaletteItemPreviewDescriptor;
  mode?: PaletteMode;
  showModeBadge?: boolean;
  onQueryChange?: (value: string) => void;
  onSelect?: (idx: number) => void;
  onConfirm?: (idx: number) => void;
  onToggleExpand?: (idx: number, expanded: boolean) => void;
  onClose?: () => void;
  onKey?: (key: string, modifiers: Modifiers) => void;
}

/** {@link PalettePreviewDescriptor}, named for {@link PaletteOptions.preview} to avoid colliding with the wire module's own `PalettePreview` import alias. */
type PaletteItemPreviewDescriptor = PalettePreviewDescriptor;

/**
 * A `Palette`: a modal search-and-select overlay (command palette,
 * quick-open, fuzzy finder). `onQueryChange(value)` fires on
 * `QueryChanged` (typing in the query row); `onSelect(idx)` on
 * `SelectionChanged` (keyboard/mouse moving the highlight);
 * `onConfirm(idx)` on `ItemConfirmed` (Enter or double-click);
 * `onToggleExpand(idx, expanded)` on `ExpandToggled` (a tree item's expand
 * arrow); `onClose()` on `Closed` (Escape, click outside); `onKey(key,
 * modifiers)` on `KeyPressed` -- a key the palette itself did not consume
 * while it held focus.
 *
 * The app owns filtering: re-score its own source against `query` each
 * frame and pass the filtered, pre-scored `items` back in. `mode`
 * (`"List"`/`"Input"`) switches between the default search+list behaviour
 * and a free-text input where the item list is hidden and Enter is the
 * host's to interpret.
 */
export function Palette(items: PaletteItemDescriptor[], options: PaletteOptions = {}): Node {
  const {
    id = null,
    title = "",
    query = "",
    queryCursor = 0,
    selectedIdx = 0,
    scrollOffset = 0,
    totalCount = 0,
    hasFocus = false,
    showQuery = true,
    createLabel,
    preview,
    mode = "List",
    showModeBadge = true,
    onQueryChange,
    onSelect,
    onConfirm,
    onToggleExpand,
    onClose,
    onKey,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      title,
      query,
      query_cursor: queryCursor,
      items,
      selected_idx: selectedIdx,
      scroll_offset: scrollOffset,
      total_count: totalCount,
      has_focus: hasFocus,
      show_query: showQuery,
      mode,
      show_mode_badge: showModeBadge,
    };
    if (createLabel !== undefined) payload.create_label = createLabel;
    if (preview !== undefined) payload.preview = preview;
    return { id: nodeId, palette: payload };
  }

  const callbacks = callbacksFrom({
    on_query_change: onQueryChange as AnyCallback | undefined,
    on_select: onSelect as AnyCallback | undefined,
    on_confirm: onConfirm as AnyCallback | undefined,
    on_toggle_expand: onToggleExpand as AnyCallback | undefined,
    on_close: onClose as AnyCallback | undefined,
    on_key: onKey as AnyCallback | undefined,
  });
  return sized({ kind: "palette", id, callbacks, children: {}, build }, options);
}

export interface TerminalOptions extends LayoutOptions {
  id?: string;
  scrollbar?: TerminalScrollbarDescriptor;
  onSelectStart?: (row: number, col: number) => void;
  onSelectExtend?: (row: number, col: number) => void;
  onSelectEnd?: () => void;
  onScroll?: (delta: number) => void;
}

/**
 * A `Terminal`: a cell grid of already-styled `TerminalCell`s (no PTY of
 * its own -- the app fills `cells` from whatever session it is driving).
 * `onSelectStart(row, col)`/`onSelectExtend(row, col)`/`onSelectEnd()`
 * track a mouse text-selection drag (`SelectStart`/`SelectExtend`/
 * `SelectEnd`); `onScroll(delta)` fires on a wheel notch (`Scroll`),
 * positive scrolling toward live output, negative back into history.
 * `KeyPressed` is never emitted by this widget -- keys bubble to the host
 * unconsumed -- so there is no `onKey` here; read them off `App`'s own
 * `onEvent`/focus routing.
 */
export function Terminal(cells: TerminalCellDescriptor[][], options: TerminalOptions = {}): Node {
  const { id = null, scrollbar, onSelectStart, onSelectExtend, onSelectEnd, onScroll } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = { id: nodeId, cells };
    if (scrollbar !== undefined) payload.scrollbar = scrollbar;
    return { id: nodeId, terminal: payload };
  }

  const callbacks = callbacksFrom({
    on_select_start: onSelectStart as AnyCallback | undefined,
    on_select_extend: onSelectExtend as AnyCallback | undefined,
    on_select_end: onSelectEnd as AnyCallback | undefined,
    on_scroll: onScroll as AnyCallback | undefined,
  });
  return sized({ kind: "terminal", id, callbacks, children: {}, build }, options);
}

export interface ChartOptions extends LayoutOptions {
  id?: string;
  xLabel?: string;
  yLabel?: string;
  yRange?: [number, number];
  xRange?: [number, number];
  showLegend?: boolean;
  yTicks?: number;
  xTicks?: number;
  showGrid?: boolean;
  hoveredPoint?: [number, number];
  crosshairX?: number;
  onHover?: (point: [number, number] | null) => void;
  onClick?: () => void;
  onPointClick?: (seriesIdx: number, dataIdx: number) => void;
  onLegendClick?: (seriesIdx: number) => void;
}

/**
 * A `Chart`. `onHover(point)` fires on `DataPointHovered` (`point` is
 * `[seriesIdx, dataIdx]`, or `null` once the pointer leaves every point's
 * snap radius) -- write it back onto `hoveredPoint` to paint the hover
 * marker. `onClick()` fires on `Clicked` (the chart body, away from a
 * point); `onPointClick(seriesIdx, dataIdx)` on `DataPointClicked`;
 * `onLegendClick(seriesIdx)` on `LegendClicked`. `kind` is
 * `"Sparkline"`/`"Line"`/`"Bar"`/`"BarGrouped"`; `yRange`/`xRange` fix the
 * axes, omitted auto-deriving from the data.
 */
export function Chart(kind: ChartKind, series: SeriesDescriptor[], options: ChartOptions = {}): Node {
  const {
    id = null,
    xLabel,
    yLabel,
    yRange,
    xRange,
    showLegend = false,
    yTicks,
    xTicks,
    showGrid = false,
    hoveredPoint,
    crosshairX,
    onHover,
    onClick,
    onPointClick,
    onLegendClick,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      kind,
      series,
      show_legend: showLegend,
      show_grid: showGrid,
    };
    if (xLabel !== undefined) payload.x_label = xLabel;
    if (yLabel !== undefined) payload.y_label = yLabel;
    if (yRange !== undefined) payload.y_range = yRange;
    if (xRange !== undefined) payload.x_range = xRange;
    if (yTicks !== undefined) payload.y_ticks = yTicks;
    if (xTicks !== undefined) payload.x_ticks = xTicks;
    if (hoveredPoint !== undefined) payload.hovered_point = hoveredPoint;
    if (crosshairX !== undefined) payload.crosshair_x = crosshairX;
    return { id: nodeId, chart: payload };
  }

  const callbacks = callbacksFrom({
    on_hover: onHover as AnyCallback | undefined,
    on_click: onClick as AnyCallback | undefined,
    on_point_click: onPointClick as AnyCallback | undefined,
    on_legend_click: onLegendClick as AnyCallback | undefined,
  });
  return sized({ kind: "chart", id, callbacks, children: {}, build }, options);
}

export interface DiffViewOptions extends LayoutOptions {
  id?: string;
  leftLabel?: string;
  rightLabel?: string;
  mode?: DiffMode;
  editability?: DiffEditability;
  scrollOffset?: number;
  focusedPane?: DiffPane;
  hasFocus?: boolean;
  onScroll?: (scrollOffset: number) => void;
  onPaneFocus?: (pane: DiffPane) => void;
}

/**
 * A `DiffView`: a two-pane side-by-side (or unified) diff. The app
 * computes `hunks` itself (`quadraui`'s own diff helper -- this primitive
 * never recomputes a diff) and passes them straight through, alongside
 * the same `left`/`right` text they were computed from. `onScroll(
 * scrollOffset)` fires on `Scrolled` (a wheel notch or PageUp/PageDown,
 * already clamped); `onPaneFocus(pane)` on `PaneFocused` (Tab or a click
 * moving keyboard focus in side-by-side mode) -- write both back onto
 * `scrollOffset`/`focusedPane` to keep the widget's state in sync.
 */
export function DiffView(left: string, right: string, hunks: DiffHunkDescriptor[], options: DiffViewOptions = {}): Node {
  const {
    id = null,
    leftLabel,
    rightLabel,
    mode = "SideBySide",
    editability = "ReadOnly",
    scrollOffset = 0,
    focusedPane = "Left",
    hasFocus = false,
    onScroll,
    onPaneFocus,
  } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      left,
      right,
      hunks,
      mode,
      editability,
      scroll_offset: scrollOffset,
      focused_pane: focusedPane,
      has_focus: hasFocus,
    };
    if (leftLabel !== undefined) payload.left_label = leftLabel;
    if (rightLabel !== undefined) payload.right_label = rightLabel;
    return { id: nodeId, diff_view: payload };
  }

  const callbacks = callbacksFrom({
    on_scroll: onScroll as AnyCallback | undefined,
    on_pane_focus: onPaneFocus as AnyCallback | undefined,
  });
  return sized({ kind: "diff_view", id, callbacks, children: {}, build }, options);
}

export interface ProgressOptions extends LayoutOptions {
  id?: string;
  label?: string;
  frameIdx?: number;
  cancellable?: boolean;
  accent?: Color;
}

/**
 * A `ProgressBar` -- a determinate (`value` set, clamped `0..=1`) or
 * indeterminate (`value: null`, animated through `frameIdx`) progress
 * indicator, with no events of its own (`quadraui::ProgressBar` is
 * `non_interactive!`): advance `frameIdx` yourself (e.g. from `App`'s own
 * tick hook) for the indeterminate sliding-fill animation. `cancellable:
 * true` paints a trailing cancel affordance; there is no typed callback
 * for it yet since the primitive reports no click event -- route a click
 * some other way (e.g. a `Button` beside it) until it does.
 */
export function Progress(value: number | null = null, options: ProgressOptions = {}): Node {
  const { id = null, label = "", frameIdx = 0, cancellable = false, accent } = options;

  function build(nodeId: string, _children: Record<string, unknown>): Record<string, unknown> {
    const payload: Record<string, unknown> = {
      id: nodeId,
      label,
      frame_idx: frameIdx,
      cancellable,
    };
    if (value !== null) payload.value = value;
    if (accent !== undefined) payload.accent = accent;
    return { id: nodeId, progress: payload };
  }

  return sized({ kind: "progress", id, callbacks: {}, children: {}, build }, options);
}
