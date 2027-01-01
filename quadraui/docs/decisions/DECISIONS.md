# quadraui design decisions

A running log of quadraui's design decisions: which primitives exist and
why, the widget contract (D-021 onward), the backend and binding
boundaries, and release-shaping calls. Each entry records the question,
the call, and the reasoning so we don't re-litigate and so the design
stays coherent.

Entries are dated and kept as decided; a later entry that changes a
decision says so in the earlier entry's **Status** line. A superseded
entry keeps its question and a short account of what was decided at the
time, plus what carries over; its full original text is in git history.
Code blocks are the sketches agreed at the time, so they are marked
`ignore` and are not checked against the current API.

The current architecture is D-021 to D-029 and D-031 to D-038: one
implementation per widget (`Primitive` + `Interactive`), painted through
`DrawsPrimitives::draw_dyn` / `Surface::Widget`; a `Backend` of platform
services only; and bindings that decode into the same widgets.

---

## D-001 — `ListView` is a distinct primitive (not `TreeView` with depth 0)

**Status:** Decided. Already shipped in Phase A.5 (commit `63d1b29`).
This memo records the retroactive rationale so D-002 and future
decisions have a precedent to cite.

**Date:** 2026-04-19.

### Question

Quickfix, symbol lists, references lists, diagnostics panes — all flat
scrollable row lists — could in principle be rendered by passing a
`TreeView` with every `TreeRow.indent = 0` and `is_expanded = None`.
Do we expose a separate `ListView` primitive, or reuse `TreeView`?

### Decision

**Separate primitive.** `quadraui::primitives::list::{ListView, ListItem,
ListViewEvent}` is distinct from `TreeView`.

### Why

1. **Discoverability matches the mental model.** Developers searching
   the crate for "list" should find a `ListView`. Every mainstream UI
   toolkit (GTK, Qt, SwiftUI, WPF, React Native, Flutter) exposes list
   and tree as separate types. Forcing a user to learn that "a list is
   a tree with no hierarchy" is an API-discoverability tax with no
   payoff.

2. **Event surface is narrower and more honest.** `TreeEvent` has
   `RowToggleExpand` and path-based selection (`TreePath`). A list
   cannot meaningfully toggle expansion and has no `TreePath` — only
   an index. `ListViewEvent` uses `idx: usize` and drops
   `RowToggleExpand` entirely. The type system now prevents impossible
   events; apps don't have to handle `RowToggleExpand` on a list and
   ignore it as dead code.

3. **Data shape is simpler.** `ListItem` has no `path`, no `indent`,
   no `is_expanded`, no `badge` (it has `detail` instead — different
   semantics). A plugin declaring a `ListView` in Lua via serde writes
   half as many fields as it would for a depth-0 `TreeView`.

4. **Rendering is simpler.** A list's paint doesn't compute chevron
   columns, indent math, or tree-path hit tests. When this was decided
   every primitive had a rasteriser per backend, so the saving was
   multiplied by each one; under the widget contract (D-021) there is
   one paint implementation per widget, and the saving is that one
   implementation is shorter.

5. **Styling decisions don't cross-contaminate.** Zebra striping,
   right-aligned detail columns, and compact row heights are list
   idioms; expand/collapse animations and guide lines are tree idioms.
   Keeping them on separate types lets each evolve without the other
   having to ignore fields.

6. **Plugin-invariant hygiene (design §10).** Smaller, purpose-built
   structs serialise to smaller Lua tables and reduce "which fields
   are ignored for this use case?" foot-guns.

### What we explicitly give up

- **One less primitive to maintain.** We now port ListView to every
  new backend (GTK ✅ via A.5b, Win-GUI via future A.5c, macOS via
  Phase C). This is the real cost of the decision — paid per backend,
  per primitive.
- **Improvements to the tree renderer don't flow to lists automatically.**
  If `TreeView` gains virtualisation, we add it to `ListView` separately.

### What this does NOT mean

- We won't try to derive one from the other later. If an internal
  shared helper emerges (e.g. a row-layout routine both the tree's and
  the list's paint call), fine — but the public API stays two types.
  `TreeView` and `ListView` do share one today, `primitives::row_stack`.
- We won't add a `flat: bool` or `hierarchy: Option<...>` knob to
  `TreeView` to cover list cases. That path leads to a god-object
  primitive.

---

## D-002 — `DataTable` vs. `TreeTable` (issue #140)

**Status:** Decided as recommended and shipped: `DataTable`
(`primitives/data_table.rs`) and `TreeTable` (`primitives/tree_table.rs`)
are separate primitives.

### Question

Issue #140: should `DataTable` (flat multi-column) be a separate
primitive, or realised as `TreeTable` with all rows at depth 0?

### Recommended decision

**Separate primitive.** Apply D-001's rationale one level up:
list:tree :: DataTable:TreeTable.

### Why this is not just "apply D-001"

There is one real tension here that didn't exist for list/tree:
**column-sizing logic is a lot of code** (measure, resize, min/max
widths, flex distribution, header drag). Duplicating that across
`DataTable` and `TreeTable` is expensive in a way that duplicating
row-rendering was not.

**Resolution:** put column-sizing in a shared internal helper
(`quadraui::internal::columns` or similar, not public) that both
primitives call. Public API stays two types; implementation shares
the hard part.

### Implications for #140

- Build `TreeTable` first (#139, k8s app needs it). Extract column
  helpers as internal module while building it.
- Build `DataTable` second on top of those helpers. Public shape:
  `DataTable { id, columns, rows: Vec<DataRow>, selected_idx,
  scroll_offset }`, no tree-path, no expand/collapse.
- `DataTableEvent` mirrors `ListViewEvent` shape: idx-based, no
  `RowToggleExpand`.

---

## D-003 — `MultiSectionView` primitive (issue #293)

**Status:** Decided and shipped. The per-backend section walk this
entry describes as today's problem no longer exists: `MultiSectionView`
paints and routes through its own `Primitive`/`Interactive` impls
(D-021), with collapse and scroll as descriptor fields (D-026).

**Date:** 2026-04-30.

### Question

Multi-section sidebars (vimcode's Extensions panel, Debug sidebar,
Source Control panel; future kubeui resource browser; future
Postman-clone collections list; VSCode-style Explorer with Open
Editors / Folder / Outline / Timeline) all share a shape: a
vertically-stacked stack of N sections, each with a title row and a
scrollable body. Today each backend hand-rolls the section walk,
scrollbar overlay, and click hit-test. Bugs from the divergence keep
landing — the #281 smoke wave alone surfaced four classes of
paint/click drift, every one a per-backend fix.

Do we add a `MultiSectionView` primitive to quadraui that owns the
whole layout (chrome + bodies + scrollbars + drag), or stay with the
current per-backend approach + better discipline?

### Decision

**New primitive.** `quadraui::primitives::multi_section_view::{
MultiSectionView, Section, SectionBody, SectionHeader, SectionAux,
SectionSize, ScrollMode, Axis, MultiSectionViewLayout, ... }`.

Not a vimcode-specific helper. Designed to serve any consumer of
quadraui — vimcode's three current panels are the validation set, but
the API targets the broader "vertical N-section sidebar" pattern that
shows up in every IDE, k8s client, API client, chat app, and
admin dashboard.

### Why

1. **The bug class is structural, not local.** The #281 smoke wave's
   four divergences (1.4× row drift, section_heights vs paint heights,
   HiDPI line_height mismatch, cached vs draw-closure line_height)
   were all "paint and click reading from different sources of truth
   for the same layout." A primitive that owns the layout removes the
   second source of truth. No discipline on per-backend code can make
   the same class impossible by construction; a primitive can.

2. **Three-plus consumers in vimcode alone today.** Extensions, Debug,
   Source Control. Plus future panels (per-window symbol outline?
   problems pane?) that would inherit the same shape. Plus a Win-GUI
   rebuild (B.6) and a possible macOS backend, both of which would
   re-clone the bug class without a shared primitive.

3. **Outside-vimcode consumers are real.** k8s client sidebar with
   Workloads / Networking / Storage / Config sections (#145).
   Postman clone with Collections / Environments / History / Mock
   sections (#147, #169). kubeui has already filed friction issues
   (#224) and is actively consuming quadraui primitives. This isn't a
   speculative cross-app payoff — apps the project already plans to
   build need this shape.

4. **Composes existing primitives, doesn't replace them.**
   `MultiSectionView` doesn't reimplement tree painting; it uses
   `TreeView` for tree-bodied sections, `ListView` for list-bodied,
   `Form` for settings-bodied, etc. The new code is the *orchestration*
   of N sections — sizing strategies, headers with action buttons,
   collapse/expand, divider drag, per-section vs whole-panel scroll.
   Each body type is unchanged.

5. **Cites D-001's principle.** A multi-section sidebar is a distinct
   UX concept from any of its constituent bodies. You can't get
   collapse + per-section sizing + divider drag + per-section scroll +
   header action buttons from a tree or list parameterisation; the
   semantics are different. One primitive per UX concept.

### Locked design choices (the seven decisions of the design pass)

#### 1. Body composition

`SectionBody` is an **enum of supported quadraui primitives** plus a
`Custom(WidgetId)` escape hatch:

```rust,ignore
pub enum SectionBody {
    Tree(TreeView),
    List(ListView),
    Form(Form),
    Terminal(Terminal),
    MessageList(MessageList),
    Text(StyledLines),
    Empty(EmptyBody),
    Custom(WidgetId),       // host paints in returned bounds
}
```

Built-in variants give the rasteriser everything it needs to paint
without host involvement; `Custom` lets apps drop in primitives we
haven't enumerated (or their own widgets) and paint them in the
bounds the layout returns. This matches the pattern in
`SectionBody::Tree(TreeView)` directly carrying the body data — no
indirection through trait objects.

#### 2. Scroll model

```rust,ignore
pub enum ScrollMode {
    PerSection,             // each body owns its scrollbar
    WholePanel,             // single scrollbar; sections size to content
}
```

No hybrid mode. `WholePanel` forces all sections to content-sized
semantics (any other `SectionSize` would be meaningless when the
container itself scrolls). `PerSection` is what every vimcode panel
uses today.

#### 3. Resize redistribute policy

**Fixed-on-drag.** When the user drags a divider between sections A
and B, both adjacent sections become `SectionSize::Fixed(measured)`.
Other sections are untouched and continue to honour their original
strategy. Container resize after a drag works because non-adjacent
flex sections still soak up the remainder.

We considered a "preserve strategy when both sides match" variant.
Rejected as YAGNI — promoting to it later is non-breaking if users
actually complain.

#### 4. Axis

```rust,ignore
pub enum Axis { Vertical, Horizontal }
```

Wired through the API and layout algorithm from day one (main-axis /
cross-axis terminology internally). **Vertical-only rasterisers in
v1.** Horizontal rasterisers tracked in #294. The cost of plumbing the
field is near-zero; the cost of breaking the API later to add it is
higher.

#### 5. Min/max enforcement

**Strict clamp during drag.** The divider stops at the threshold even
if the cursor moves past it. Mouse-up commits a position that always
matches a legal layout state. No "snap back on release" surprise.

#### 6. Header hit-test

```rust,ignore
pub enum HeaderHit {
    Chevron,                // explicit collapse/expand
    TitleArea,              // icon, title, badge — host decides intent
    Action(ActionId),       // right-aligned action button
}
```

Right-aligned action buttons are hit-tested first (so they "punch
through" the title area). Disabled actions are inert and fall through
to `TitleArea`. Splitting `Chevron` from `TitleArea` lets richer apps
wire them to different intents (chevron = toggle, title = focus +
toggle); simple apps wire both to toggle.

#### 7. Empty-state body

Rich struct from day one:

```rust,ignore
pub struct EmptyBody {
    pub icon: Option<Icon>,
    pub text: StyledText,
    pub hint: Option<StyledText>,
    pub action: Option<HeaderAction>,
}
```

Covers everything from a plain "No data" up to a VSCode-style welcome
view ("Open Folder" / "Clone Repository" buttons in an empty Source
Control panel) without a future API break. Centered + muted styling
applied by the rasteriser, not the host.

### Layout algorithm (three-pass)

1. **Fixed pass.** Sum `SectionSize::Fixed(n)`,
   `ContentClamped { min, max }` (clamped to content), and
   collapsed-section header heights. Subtract from container.
2. **Percent pass.** Allocate `SectionSize::Percent(p)` against the
   *original* container size (not the post-fixed remainder). On
   overflow, scale all percent allocations down proportionally.
3. **Flex pass.** Distribute remaining space across `Weight(w)`,
   `EqualShare`, and `Content`. `Content` gets its content size first;
   `Weight`/`EqualShare` share what's left by weight.

`min_size` floors and `max_size` ceilings are honoured per section.
On collision (fixed > container), a deterministic later-sections-lose
rule applies.

### What we explicitly give up

- **One more primitive to maintain.** Three backends × one new
  primitive. The vertical-only v1 holds at two backends shipping (TUI,
  GTK) until #294 lands horizontal.
- **No "free" extensions across primitives.** Improvements to
  `MultiSectionView` don't automatically improve `TreeView`. Same
  trade as D-001 / D-002.

### What this does NOT mean

- We won't try to express `TreeView` itself as a `MultiSectionView`
  with one section. The single-section degenerate case is a tree, not
  a multi-section view, and the API surfaces (events, hit-test,
  sizing) are different.
- We won't add a per-section `Sub: MultiSectionView` recursion. Nested
  multi-section panels are not a real-world pattern (file an issue if
  one shows up).
- We won't ship `Custom(WidgetId)` rasteriser dispatch — `Custom`
  means "host paints, we return bounds." If a custom body type is
  common enough to want shared painting, promote it to a first-class
  enum variant.

### Migration plan

Three vimcode panels migrate sequentially as the validation set:

1. **Extensions** — smallest, validates the primitive shape
   end-to-end with the simplest body composition (2× TreeView,
   `EqualShare`, no aux).
2. **Debug sidebar** — 4× TreeView, `EqualShare`, no aux. Verifies the
   #281 bug classes are gone by construction.
3. **Source Control** — 1× `Fixed(3)` aux=Input + N× TreeView,
   `EqualShare`. Stresses the `SectionAux::Input` pathway. Verifies
   Session 197's async-diff-open path still works.

---

## D-004 — `SplitTree` is a distinct primitive from `Split` (issue #435)

**Status:** Decided and shipped.

**Date:** 2026-07-16.

### Question

`Split` (`quadraui/src/primitives/split.rs`) is a two-pane container
with a draggable divider. vimcode's `GroupLayout`/`WindowLayout`
(`vimcode/src/core/window.rs`) need arbitrary N-way *recursive*
nesting of the same kind of divider — editor-group splits and in-group
vim window splits can nest to any depth. Do we generalise `Split`
itself (e.g. a `children: Vec<Split>` or a recursion flag), or ship a
new primitive?

### Decision

**Separate primitive.** `quadraui::primitives::split_tree::{SplitTree,
SplitTreeDivider, SplitTreeLayout, SplitTreeMeasure}`. `Split` is
unchanged.

### Why

Applying D-001's principle: a recursive N-way split tree is a
different UX/data concept from a fixed two-pane divider, not an
algebraic generalisation that should live behind a flag on `Split`.

1. **Different addressing model.** `Split` has exactly one divider and
   one `ratio` field on the struct itself. `SplitTree` has zero-to-many
   dividers, addressed by a stable pre-order `split_index` — the whole
   point of `set_ratio_at_index` / `adjust_ratio_at_index` /
   `parent_split_of` has no analogue in `Split`'s shape.
2. **Different leaf identity.** `Split`'s two panes are `first`/`second`
   by convention; a consumer paints into `first_bounds`/`second_bounds`
   directly. `SplitTree` leaves carry a `WidgetId` each, resolved via
   `SplitTreeLayout::leaves: Vec<(WidgetId, Rect)>` — an N-way host
   needs to know *which* leaf a rect belongs to, a two-pane host never
   does.
3. **A `children: Vec<Split>` shape would still need a second type.**
   Divider geometry for a tree (pre-order index, parent/child bounds
   propagation) is structurally different from a single divider's
   layout math — reusing `Split`'s `SplitLayout` (exactly one
   `divider_bounds` field) for an N-way tree doesn't type-check without
   changing its shape, which would break every existing `Split`
   consumer for a feature most of them don't need.
4. **Existing two-pane consumers stay untouched.** `Split` remains the
   simple, zero-recursion-overhead primitive for sidebar/editor,
   diff-view, and other genuinely-two-pane layouts — the common case
   isn't forced to pay for tree traversal it doesn't use.

### What's shared

`SplitTree` reuses `Split`'s existing `SplitDirection` type (not a new
enum) — same crate, same mental model, same TUI divider glyphs (`│`/
`─`) and pixel divider chrome. Each primitive has its own
`Primitive`/`Interactive` impl, side by side in
`primitives/split/contract.rs`; the two are siblings, not one
generalised over the other — see D-001's "share implementation via
internal helpers, not public type-level parameters" if a genuinely
shared internal helper is needed.

### Cross-cutting infra landed alongside

`DragTarget::SplitDivider` (`quadraui/src/dispatch.rs`) and
`UiEvent::SplitDividerDragged` (`quadraui/src/event.rs`) — a divider
drag now goes through the same `dispatch_mouse_drag` path scrollbars
already use, instead of a backend hand-rolling `Option<usize>` drag
state (vimcode's `dragging_group_divider` / `dragging_window_divider`
pattern, duplicated per backend per tree today).

### What this does NOT mean

- We won't retrofit `Split` to be `SplitTree` with one `Split` node —
  the single-divider case is `Split`, not a degenerate tree, matching
  D-003's equivalent call for `MultiSectionView` vs. a single section.
- `SplitTree`'s ratio clamp (`MIN_RATIO`/`MAX_RATIO` = 0.1/0.9) is a
  simple ratio-based floor, not `Split`'s pixel-based
  `first_min`/`second_min`. If a consumer needs pixel-precise per-node
  minimums, that's an additive follow-up, not a reason to have blocked
  this primitive on designing it up front.

### Backend coverage

`SplitTree` paints and hit-tests on every backend through its own
`Primitive` and `Interactive` impls (D-021), so no backend carries
split-tree code of its own. When this was decided, macOS and Win-GUI
had no split-tree rasteriser; the widget contract closed that gap.

---

## Principle (established by D-001, applied to D-002 and D-003)

**One primitive per UX concept, not per algebraic reduction.**

If concept A is a strict subset of concept B's visual rendering but
carries different semantics (what events make sense, what fields are
meaningful, how users think about it), ship them as separate
primitives. Share implementation via internal helpers, not public
type-level parameters. This costs one more widget implementation per
concept; the payoff is discoverability, honest APIs, and a
plugin-friendly serde surface that holds up as the crate grows.

Future primitive decisions should cite this file when they hit the
similar tension between "share the algorithm" and "keep the concept
distinct."

---

## D-005 — `*_layout` coordinate-frame convention (issue #505)

**Status:** Superseded by D-021 (2026-11-20) and D-022 (2026-11-21).
There are no per-widget `Backend::*_layout` methods under the widget
contract; the coordinate frames are fixed by `Interactive::sub_regions`
and `RoutedEvent::Pointer` (widget-local) and `PaintedWidgets`
(absolute). The frame-agreement and non-zero-origin testing rules this
entry argues for carry over (`LESSONS.md`).

### Question

A shipped macOS bug (tree and form hit regions returned in absolute
coordinates while their TUI and GTK twins returned local ones, drifting
every click by `area.y`) raised whether the per-widget `Backend` layout
methods of the time used one coordinate frame, or a mix the doc
comments did not state.

### What was decided at the time

An audit of the per-widget layout methods then on the trait (20 of them)
found both frames in use (5 local, 15 absolute) and no live
cross-backend mismatch. The decision kept both frames rather than
converting the absolute ones (a breaking change for no bug fixed),
stated each method's frame in its doc comment as **LOCAL** or
**ABSOLUTE**, and required every backend implementing a method to agree
with its siblings, with a regression test at a non-zero
`rect.x`/`rect.y`.

### What carries over

The coordinate frames are now fixed by the contract instead of by a
per-method convention: `RoutedEvent::Pointer`'s `local` and
`Interactive::sub_regions` are in the widget's own local space, a
`Self::Layout` may hold absolute geometry its paint needs and converts
it in one helper, and `PaintedWidgets` translates sub-regions to
absolute space. The rule that every layout is tested off the origin
stands (`LESSONS.md`, *Every layout states its coordinate frame, and is
tested off the origin*).

## D-006 — `Surface`/`ScreenLayout` is canonical; `Backend::draw_*` is the low-level entry point (issue #456)

**Status:** Superseded by D-021 (2026-11-20) and D-023 (2026-11-21).
`ScreenLayout` stays canonical, but its widget surfaces are one
`Surface::Widget` variant, and the low-level entry point is
`DrawsPrimitives::draw_dyn` / `draw_primitive`, not a per-widget
`Backend::draw_*` method.

### Question

`quadraui` exposed two independent ways to paint the same widget: a
per-widget `Backend` draw method called directly, or a
`Surface::<Name>` entry pushed into a `ScreenLayout` and drawn with
`layout.draw(backend)`. Nothing steered a consumer toward one. #456
found vimcode painting its palette one way on TUI and the other on GTK,
five of six surrounding lines identical, which contributed to a GTK
paint function with no live callers going unnoticed (vimcode#587).

### What was decided at the time

`ScreenLayout` + `Surface` became the canonical path for a consumer
assembling a screen out of several widgets, because pushing `Surface`
entries forces every backend's call site through one list and
`ScreenLayout::zone_for` keeps the hit map matching what was painted.
The per-widget `Backend` draw methods stayed public as the low-level
entry point the `Surface` variants delegated to, and a new widget got
its `Surface`/`FrameZone` arm in the same PR. quadraui#1099 later
backfilled the 14 widgets that had no `Surface` variant.

### What carries over

`ScreenLayout` stays canonical. It has one widget variant,
`Surface::Widget`, and the low-level entry point is
`DrawsPrimitives::draw_dyn` (or `draw_primitive` for a concrete widget
type), which paints any widget on any backend. There is no per-widget
`Backend` method to call instead, so the two-path drift #456 found
cannot recur.

## D-007 — `Backend` trait symmetry: missing `*_layout` methods, off-trait rasteriser fns (issue #506)

**Status:** Superseded by D-021 (2026-11-20). The question assumed every
widget has a `Backend::draw_*`/`*_layout` pair; under the widget
contract no widget has one, so there is no symmetry to keep.

### Question

#506 was the trait-internal half of D-006's audit. Did every widget
with a real `layout()` also expose a matching `Backend` layout method,
and were there rasteriser entry points that existed only as
per-backend free functions, with no trait-level home a new backend's
author could discover?

### What was decided at the time

The audit found six widgets with a `Backend` draw method but no layout
twin (board, list, editor, terminal, diff view, palette) and several
off-trait per-backend layout helpers. #506 added the missing trait
layout methods, giving the ones whose formula was uniform across
backends a default body backed by a paint-versus-layout parity test,
routed the per-backend helpers behind them, and deferred the palette's
until its GTK and TUI paint consumed the shared `Palette::layout()`
instead of recomputing row positions (fixed by #818). It also wrote
down which class of widget got a paired draw and layout method, a
draw-takes-layout method (overlays the host anchors), or a collapsed
draw-returns-layout one.

### What carries over

None of the convention. Under the contract a widget's geometry is
`Primitive::layout`, reached on every backend through
`DrawsPrimitives::layout_primitive`, and its paint is
`Primitive::paint` / `paint_cells` reading that same layout. The audit's
central finding — geometry computed separately inside each backend's
paint drifts from the geometry hit-testing sees, as the palette's GTK
paint did by a pixel — is the case D-021 makes for one implementation
per widget.

## D-008 — Dead-API disposition pass: `modal.rs`, per-primitive `*Event` enums, `FocusGroup`/`FocusRing`, `drop_zone` (issue #509)

**Status:** Decided. The `FocusGroup`/`FocusRing` merge recorded here was
later replaced: both types are deleted, keyboard focus is the one
`FocusTree` (D-021), and `tests/duplicate_symbols_deny_list.rs` keeps
them out.

### Question

`SMELL_AUDIT_2026-07.md`'s in-repo scan flagged `primitives/modal.rs`,
13(ish) of 27 `primitives::*Event` enums, `drop_zone.rs`'s non-`DropOverlay`
half, `FocusGroup` vs. `FocusRing`, and the full terminal split-layout /
`dispatch_scroll` family as zero-consumer. But that scan only grepped
this repo — quadraui is a library with two out-of-repo consumers
(`vimcode`, path-dep on `develop`'s tip; `coord-tui`, git-rev-pinned),
and "zero in-repo consumers" is not "dead": several of these turned out
to be exactly the load-bearing API a consumer depends on, which an
in-repo-only grep can't see. #509 is the gate that actually checked
`~/src/vimcode/src` and `~/src/coord-tui/src` before deleting anything,
per this repo's downstream-consumer policy (`CLAUDE.md` → *Downstream
consumers*).

### Method

For every candidate symbol: `grep -rlw '<symbol>' src examples tests`
in quadraui (word-boundary — the original audit's plain `grep -l` had
false positives, e.g. `PanelEvent` substring-matching
`SidebarPanelEvent`), then the same word-boundary grep against
`~/src/vimcode/src` and `~/src/coord-tui/src`, then manual inspection
of each hit — several names (`Modal`, `DropZone`) collided with an
unrelated local identifier in vimcode's own `core::window` module and
had to be confirmed as *not* `quadraui::` usages by reading the
surrounding code, not just counting grep hits.

### Disposition table

**DELETE — zero consumers anywhere, no partial wiring found.** All 14
removed in this PR (`git log` / diff is the source of truth for exact
edits): `CompletionsEvent`, `ContextMenuEvent`, `DialogEvent`,
`DiffViewEvent`, `ModalEvent` (via the `modal.rs` deletion below),
`PanelEvent`, `ProgressBarEvent`, `RichTextPopupEvent`,
`SidebarPanelEvent`, `SpinnerEvent`, `SplitEvent`, `ToastEvent`,
`ToolbarEvent`, `TooltipEvent`, and `MenuBarEvent`. That's 14 non-Modal
enums plus `ModalEvent`, not the audit's "13" — the audit's own count
was off by one; the true in-repo-only-referenced set includes
`MenuBarEvent`, which the audit missed because `event.rs` mentions it
in a doc comment (`grep -l` counted that as a "file reference" even
though no code ever constructs `MenuBarEvent::` anything). Each of
these enums duplicated information a real, actively-used `*Hit` +
`*Layout` pair on the same primitive already exposes (`PanelHit`,
`DialogHit`, `ToolbarHit`, `MenuBarHit`, …) — the pattern this codebase
actually shipped is "app calls `<Primitive>Layout::hit_test`, matches
on `<Primitive>Hit`, decides what to do," not "backend constructs a
`<Primitive>Event` and hands it back." None of the 14 had a single
non-definition, non-`lib.rs`-re-export reference anywhere in quadraui,
and zero hits in either `vimcode/src` or `coord-tui/src`. Deleted
alongside each: the enum's own serde-roundtrip test where one existed
(`DialogEvent`, `SidebarPanelEvent`, `ToolbarEvent`), and doc-comment
prose that named the deleted variant — rewritten to point at the real
`*Hit` mechanism instead of just deleting the sentence, so each
primitive's "Backend contract" doc section stays accurate.

**KEEP, documented as unshipped future wiring — do not delete.** Eight
enums *are* wired into the canonical [`crate::UiEvent`] contract
(`event.rs` has a real `UiEvent::Tree(WidgetId, TreeEvent)`-shaped
variant, not just a doc mention) but no backend anywhere in this repo
ever constructs that variant: `TreeEvent`, `ListViewEvent`,
`TabBarEvent`, `StatusBarEvent`, `TerminalEvent`, `TextDisplayEvent`,
`ChartEvent`, `DataTableEvent`. This is the #473-style "unshipped
design" case the issue asked to be recorded rather than deleted:
removing the variant would shrink `UiEvent`'s surface (a real breaking
change for any exhaustive-ish match, `#[non_exhaustive]`
notwithstanding) for a primitive whose event-bubbling path a future
backend author is expected to fill in, not one that was never
designed. Compare the four enums with genuine, exercised consumers —
`ActivityBarEvent`, `FormEvent`, `PaletteEvent` (constructed in
`dispatch.rs`), `PipelineEvent` (constructed in
`examples/common/pipeline_app.rs`) — proving the `UiEvent::Primitive(id,
PrimitiveEvent)` bubbling shape does work end-to-end once a backend
actually wires it; these 8 are the same shape with the wiring half
done. Follow-up: file an issue when a backend needs one of these eight
primitives to participate in the `UiEvent` bus (tree/list/tab-bar
click-to-select routed through `AppLogic::handle` instead of the app
polling `*Layout::hit_test` itself), rather than leaving this paragraph
as the only record of intent.

**`primitives/modal.rs` — DELETE (whole file).** `Modal` / `ModalHit` /
`ModalLayout` / `ModalEvent`: zero consumers outside `lib.rs`'s
re-export and the module's own tests, zero hits in vimcode or
coord-tui, and — found independently while fixing the resulting doc
breakage — `compose/help_layer.rs` had *already* documented working
around `Modal`'s deadness (`# Why not the old Modal primitive?`: "no
`Backend::draw_modal` method, and no backend ever painted one," built
its cheatsheet overlay on `Panel` instead). That in-repo doc predates
this issue and independently reached the same conclusion `modal.rs`
was never wired past its own struct + tests, which is stronger
evidence than the grep alone. Not "given rasterisers + trait method"
(the alternative the issue offered, under the per-widget-method rule
D-021 later removed) because
nothing in either consumer or this repo has ever wanted a
backdrop+centered-box overlay through this specific shape — every real
modal-ish overlay in this repo (`Dialog`, `Palette`, `ContextMenu`,
`RichTextPopup`) is its own primitive with its own working rasteriser,
arbitrated for hit-precedence by [`crate::ModalStack`] (which is a
*different*, actively-used module — see next paragraph). Deleted the
`pub mod modal;` declaration, the `lib.rs` re-export, and the
`lib.rs`-resident `modal_layout_*` / `modal_hit_test_*` tests.

**`modal_stack.rs` (`ModalStack`, `ModalEntry`) — KEEP, not part of the
above.** The issue's problem statement flagged `ModalEntry` itself as
zero-external-refs, distinct from the (used) `ModalStack`. Confirmed:
`ModalEntry` never appears by name in either consumer, and — checked
directly, not assumed — neither does `pop_top()`. vimcode's
`ModalStack` call sites (`~/src/vimcode/src/tui_main/mouse.rs`,
`~/src/vimcode/src/tui_main/render_impl.rs`,
`~/src/vimcode/src/gtk/mod.rs`) all construct/consult `ModalStack`
directly, but only via `.push(id, bounds)`, `.pop(id)` (the
bool-returning removal-by-id method, *not* `pop_top()`), and
`.hit_test(point)`; `grep -rn 'pop_top\|ModalEntry'` against both
`~/src/vimcode/src` and `~/src/coord-tui/src` returns zero hits in
either. So no consumer touches `ModalEntry` directly *or* indirectly
today. Kept anyway because it's `ModalStack::pop_top()`'s return
type — a real, if currently uncalled, method on a heavily-used type —
and could be needed the moment a consumer starts calling it; deleting
it would just mean re-adding it under time pressure later for no
present benefit.

**`primitives/terminal.rs` (`TerminalHit`, `TerminalLayout`,
`TerminalCellSize`) — KEEP; audit was stale.** These three were flagged
zero-consumer, but by the time #509 ran, #506 (the immediately prior
issue on this branch, D-007) had already given the terminal's `Backend`
layout method a default trait body that calls
`TerminalLayout`/`TerminalHit` for real, with both TUI and GTK backends
exercising it — genuine in-repo usage, not a doc mention. Today
`Terminal`'s own `Primitive::layout` uses them. Zero
external hits in either consumer, but `TerminalCellSize` is also the
field type of `TerminalLayout::cell_size`, so it's structurally
required regardless.

**`TerminalSplitHit` / `TerminalSplitLayout` — KEEP; audit was simply
wrong for these.** Heavily used in vimcode: `quadraui::TerminalSplitHit`
appears in `~/src/vimcode/src/render.rs` and
`~/src/vimcode/src/tui_main/mouse.rs` (bottom-panel split-pane hit
routing), `quadraui::TerminalSplitLayout` is a field type on vimcode's
own engine state (`core/engine/mod.rs`) and gets constructed in
`render.rs`. This is the clearest example in this pass of why the
external-consumer gate exists: an in-repo-only audit would have deleted
a type a consumer's core rendering path depends on.

**`dispatch_scroll` / `ScrollSurface` / `SurfaceScrollbar` — KEEP;
audit was wrong for these too.** All three are constructed extensively
in vimcode (`tui_main/mouse.rs`, `tui_main/panels.rs`,
`tui_main/render_impl.rs`, `tui_main/shell_app.rs`, `gtk/mod.rs`,
`core/engine/mod.rs` all reference `quadraui::{dispatch_scroll,
ScrollSurface, SurfaceScrollbar}`) as vimcode's primary scroll-dispatch
mechanism. Zero hits in coord-tui (which doesn't do scroll-surface
registration at all yet), but one real consumer with heavy production
use is enough.

**`primitives/drop_zone.rs` — KEEP everything, not just `DropOverlay`.**
The issue flagged `compute_drop_zone` / `drop_zone_overlay` /
`DropZone` / `DropZoneKind` / `DropEdge` / `DropGroupRect` as having
"exactly one internal consumer" (`compose/tab_group.rs`) and zero
external. That claim does not hold for four of those six symbols:
`compute_drop_zone`, `DropZoneKind`, `DropEdge`, and `DropGroupRect`
each have a real, direct external consumer.
`~/src/vimcode/src/render.rs` calls `quadraui::compute_drop_zone(cursor_x,
cursor_y, &rects, tab_bar_height)` inside its own
`compute_tab_drop_zone` helper, matches the result against
`quadraui::DropZoneKind::{Center, Split, TabReorder}` and
`quadraui::DropEdge::{Left, Right, Top, Bottom}`, and both constructs
and stores `quadraui::DropGroupRect` values (as a struct field type and
via direct construction) — all confirmed by reading the call sites,
not just counting grep hits. Plain `DropZone` is the one symbol among
the six where the issue's "one internal consumer" framing is
accurate as far as *that name* goes: vimcode does have its own
`core::window::DropZone`, but it's a same-named, unrelated local type,
not a use of `quadraui::DropZone` — confirmed by reading the call
sites. So the real picture is: `DropZone` and `drop_zone_overlay` have
exactly the one internal consumer the issue described; `compute_drop_zone`,
`DropZoneKind`, `DropEdge`, and `DropGroupRect` additionally have a
production external consumer and must be treated as breaking-change
surface, not in-repo-only helpers, if their shape ever changes.
Regardless of that split, the disposition here is unchanged: keep
everything in this file. That one internal consumer is
`TabGroupController`, a real, fully-tested, actively-maintained compose
helper whose own public methods (`handle_tab_drag_move`,
`handle_tab_drag_drop`, `drop_zone_at`, `drop_group_rects`) return or
consume these types directly. `DropOverlay` additionally has a genuine
external consumer (`quadraui::DropOverlay { .. }` constructed directly
in `~/src/vimcode/src/tui_main/render_impl.rs` and
`~/src/vimcode/src/gtk/mod.rs`) but *not* via `drop_zone_overlay()` —
vimcode builds `DropOverlay` values itself rather than calling the
helper. None of this is "dead": it's a working internal composition
layer with two adopted pieces (`DropOverlay`, and now the four symbols
identified above) and the rest not yet adopted externally, which is a
different disposition than "nothing anywhere ever calls this." "Zero
*external* consumers" is not the bar this repo's own downstream policy
sets for in-repo library code with a real in-repo caller — see
`CLAUDE.md`'s distinction between "no in-tree use" (free to remove) and
everything else (breaking-change rules apply) — and for
`compute_drop_zone`/`DropZoneKind`/`DropEdge`/`DropGroupRect` it isn't
even the right bar to apply, since they clear the *external*-consumer
bar directly. `TabGroupController` itself isn't referenced by name in
either consumer yet (both have their own hand-rolled tab-drag/drop
logic — vimcode's is `core::window::DropZone`, a same-named but
*unrelated* local type, confirmed by reading the call sites, not just
counting grep hits), so *that* composition is prototyped-but-not-adopted
rather than proven-in-production; nothing here changes as a result of
this pass.

**`compose::focus_group::FocusGroup` vs. `compose::focus_ring::FocusRing`
— reduced to one cycling implementation, both public types kept.** The
issue's acceptance bar is "reduced to one implementation." Both types
have real, distinct in-repo call sites with real, distinct
requirements: `FocusGroup` backs `sidebar_system.rs` and `tab_group.rs`,
both of which need index-based cycling over a **dynamically-resized**
run of anonymous regions (`FocusGroup::set_count` gets called at
runtime as tab-group panes are added/removed —
`compose/tab_group.rs`'s `self.focus.set_count(new_n)` call sites are
not incidental, they're load-bearing) with no natural `WidgetId` to key
by. `FocusRing` backs `examples/common/form_groups.rs`, which needs
exactly the opposite: a fixed list of named fields, looked up by the
`WidgetId` a form hit-test already returns
(`self.focus.set(id)`/`self.focus.current().cloned()` used directly
against `Form::focused_field`). Deleting either would force a real
consumer either to fake `WidgetId`s for anonymous indexed regions, or
to fake indices for named fields it doesn't have — not a cleanup, a
regression. Neither type has an external consumer (`FocusGroup`: 0 in
both; `FocusRing`: 0 in both — `macos/events.rs`'s "SidebarSystem /
FocusRing" mention is a comment, not a call site), so "merge or delete
one" from the issue is satisfied by collapsing the *duplicated cycling
arithmetic* — the actual thing the two module docs admitted was
duplicated — into one implementation: `FocusRing` is now a thin
`WidgetId`-keyed wrapper over a `FocusGroup`
(`compose/focus_ring.rs`), so `FocusGroup::cycle`'s modulo/wrap-around
logic is the *only* cycling implementation in the crate. `FocusRing`
preserves its exact prior behaviour — including the one real semantic
difference from raw `FocusGroup::cycle` (`advance`/`retreat` on a
*cleared* ring must stay a no-op, whereas `FocusGroup::cycle` on an
*unfocused* group jumps to the first/last item — `FocusRing`'s wrapper
guards on `group.active().is_some()` before delegating to preserve
this) — verified by every pre-existing `focus_ring::tests` case passing
unchanged against the new implementation.

### What this does NOT mean

- It does not mean "zero in-repo consumers" is a safe signal to delete
  on by itself, ever again, for this crate. Four separate items in this
  pass (`TerminalHit`/`TerminalLayout`/`TerminalCellSize`,
  `TerminalSplitHit`/`TerminalSplitLayout`, `dispatch_scroll` /
  `ScrollSurface` / `SurfaceScrollbar`, `DropOverlay`) would have been
  wrongly deleted by the original in-repo-only audit. The gate this
  issue enforced — grep both `~/src/vimcode/src` and
  `~/src/coord-tui/src`, then read the surrounding code to rule out
  same-named-but-unrelated local identifiers — is the actual
  bar, not a formality.
- It does not mean every remaining `pub` item with zero external
  refcount is safe to delete in a future pass without repeating this
  same two-consumer grep. `~215` other `lib.rs` re-exports the original
  audit flagged as zero-in-repo-consumer are untouched by #509 — this
  issue's scope was `modal.rs`, the per-primitive `*Event` enums,
  `FocusGroup`/`FocusRing`, and `drop_zone.rs` specifically, not the
  full re-export list.
- It does not mean the 8 UiEvent-embedded-but-unconstructed enums
  (`TreeEvent` et al.) are cancelled or that a future cleanup pass
  should sweep them next. They're recorded here as intentionally kept;
  removing them later needs its own issue and its own justification,
  not a re-read of this one.

## D-009 — Minimal error channel for backend authors: `Unsupported` vs `PlatformFailure` vs `SurfaceLost` at frame/event/services seams (issue #507)

**Status:** Decided. Under the widget contract the infallible paint path
is `Primitive::paint` / `paint_cells`, not a per-widget `Backend` draw
method; the reasoning in *Why not Result-ify* applies to it unchanged.
The per-backend widget files that section names no longer exist.

### Question

The crate has no error type anywhere in its public API — fallible
operations use `Option` (`show_file_open_dialog`, `Clipboard::read_text`,
`Color::from_hex`), `bool` (the four CSD window-chrome methods, "false
means no-op, not an error" by documented design), or `()` with a silent
no-op (every `draw_*`; `win/backend.rs`'s still-`todo!()` rasterisers
abort where a real backend would need to report a device-lost error). A
Direct2D backend must be able to surface device-lost / swapchain-recreate
somewhere; today the trait has structurally nowhere for it to go. Does
quadraui need an error type, and if so, at which trait seams, and what
does it cost existing call sites?

### Decision

**Yes, a minimal three-variant `BackendError`, added at exactly two
seams — a polled frame/event error and `PlatformServices`' three
dialog-ish methods — both additive, neither breaking.** Draw methods
(`draw_*`) and the four CSD window-chrome `bool` methods stay exactly as
they are; #492's `BackendCaps` already resolved the "is this a real gap
or a genuine no-op" question those two areas raise, and re-litigating
them into `Result` would spend a breaking change on a distinction the
crate already has a non-breaking answer for. See "Why not
Result-ify draw_* / the CSD bools" below.

```rust,ignore
/// A backend-reported failure at a frame, event-loop, or
/// PlatformServices seam. Not used by draw_* (see D-009) or by the
/// four CSD bool methods (BackendCaps already disambiguates their
/// N/A case). `Clone`, not `std::error::Error` — `context` is a
/// short, ungrepped human string for logs/error UI, not a machine-
/// matched code; backend authors compose it from whatever the native
/// API gave them (`HRESULT`, `GError`, `errno`) with `format!`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendError {
    /// This backend has no implementation of the surface being asked
    /// for. Prefer a `BackendCaps` field where the gap is a whole
    /// method; reach for this only where the gap is data-dependent
    /// within a method BackendCaps already declares supported (e.g. a
    /// `MessageDialogOptions` shape this backend's native dialog API
    /// can't represent, even though `native_dialogs` is `true`).
    Unsupported,
    /// A native call failed for a reason this backend cannot recover
    /// from inside the current call. `context` names the failing
    /// native call/API, e.g. `"IDXGISwapChain::Present"`,
    /// `"GtkFileChooserNative"`, `"CreateNotifyIcon"`.
    PlatformFailure { context: String },
    /// The render surface/device was lost mid-frame (D3D
    /// `DXGI_ERROR_DEVICE_REMOVED`, a destroyed GTK `GdkSurface`, …)
    /// and must be recreated before the next `begin_frame`. Distinct
    /// from `PlatformFailure` because callers handle it differently —
    /// recreate-and-retry, not log-and-continue.
    SurfaceLost,
}
```

**Seam 1 — frame + event loop: a polled `last_error()`, not a
`Result`-returning `begin_frame`/`end_frame`/`wait_events`.** The
candidate signatures named in #507 were rejected for cost:
`begin_frame(&mut self, viewport: Viewport) -> Result<(), BackendError>`
and `end_frame(&mut self) -> Result<(), BackendError>` would force every
caller of both (the runtime loop in every one of the four backends, plus
`vimcode`'s own GTK/TUI draw-cycle call sites) to add `?`/`match`
handling immediately, for a class of failure
(`SurfaceLost`) that only Win-GUI can produce today and that the other
three backends would have to `Ok(())` around forever. `wait_events` is
worse: it's documented to "never block" beyond `timeout` and return an
empty `Vec` on timeout — folding "no events" and "the event source
itself failed" into one `Result<Vec<UiEvent>, BackendError>` return
means every call site's existing `for event in backend.wait_events(t)`
loop has to become a `match` before it compiles, for a failure mode
(TUI: crossterm's terminal FD closing; GTK: none, callback-driven) that
is vanishingly rare. Instead:

```rust,ignore
/// The most recent BackendError this backend recorded, if any, since
/// the last time this method was called. Default: always None — a
/// backend that never sets an internal error field (TUI, GTK today)
/// answers this exactly like it doesn't exist, at zero cost to
/// existing callers. A backend that can hit SurfaceLost/PlatformFailure
/// (Win-GUI, once #21's device-lost recovery lands) sets an internal
/// field from begin_frame/end_frame/poll_events/wait_events and clears
/// it here — clear-on-read, matching every other "drain and reset"
/// method already on this trait (poll_events itself).
fn last_error(&mut self) -> Option<BackendError> {
    None
}
```

One method, not "a frame one and a separate events one" — `begin_frame`,
`end_frame`, `poll_events`, and `wait_events` all funnel into the same
field, because a caller that wants to notice backend trouble at all
polls once per loop iteration (after `end_frame`, conventionally) and
doesn't need to know which of the four calls produced it; the `context`
string inside `PlatformFailure` carries that detail when it matters. A
default-provided method with a trivial always-`None` body costs existing
implementors nothing (the then-current "no default" stance for
per-widget methods, which D-021 removed along with the methods, was for
real per-backend behavior — this is closer to `read_primary_selection`'s
already-precedented "most backends have nothing to say here" default).
Win-GUI is the only backend with a concrete near-term producer
(`end_frame`'s already-planned device-lost recovery, `backend.rs:179`'s
"can still be re-created" comment) and overrides it when #507's
follow-up issue lands that recovery for real.

**Seam 2 — `PlatformServices`: additive `_result` twins, not
signature changes.** `show_file_open_dialog`, `show_file_save_dialog`,
and `show_message_dialog` keep their existing `Option<...>` signatures
(cancel and "no native facility" stay merged there, as documented, and
`BackendCaps::file_dialogs`/`native_dialogs` remain the way a caller
tells them apart *before* calling). Each gets a new sibling method with
a default body that just wraps the old one, so no implementor (in-tree:
`Tui`/`Gtk`/`Win`/`MacPlatformServices`; out-of-tree: none —
`PlatformServices` is implemented only by this crate's own backends, per
`PRIMITIVE_RULES.md` rule 8's consumer table) has to change to keep
compiling:

```rust,ignore
type ServiceResult<T> = Result<T, BackendError>;

fn show_file_open_dialog_result(&self, opts: FileDialogOptions) -> ServiceResult<Option<PathBuf>> {
    Ok(self.show_file_open_dialog(opts))
}
fn show_file_save_dialog_result(&self, opts: FileDialogOptions) -> ServiceResult<Option<PathBuf>> {
    Ok(self.show_file_save_dialog(opts))
}
fn show_message_dialog_result(&self, opts: MessageDialogOptions) -> ServiceResult<Option<MessageDialogChoice>> {
    Ok(self.show_message_dialog(opts))
}
```

`Ok(None)` is "the user cancelled" (unchanged meaning); `Err(..)` is new
information no caller could get before. A backend that can tell
cancel apart from a native API failure (Win-GUI's `IFileOpenDialog::Show`
returning an `HRESULT` that isn't the user-cancelled code; GTK's
`GtkFileChooserNative` response codes) overrides the `_result` method
directly instead of the old one, and now has somewhere to put that
information. This is rule 2's "new function alongside the old one
instead of a rename" — the cheapest non-breaking shape on
`PRIMITIVE_RULES.md`'s list — chosen over rule 3's deprecate-then-remove
two-PR protocol because there is no removal end-state in view: the
`Option`-returning methods stay useful for every caller (both
consumers, today) that only cares about cancel-vs-picked and has no use
for a failure reason. `Clipboard::read_text` is explicitly **not**
given this treatment: its `None` already means one thing only ("empty
or non-text clipboard"; "platform error" was never a real, distinguished
case any backend actually reports today), so adding a fallible twin
here would create a channel with nothing to say. Revisit only if a
backend author hits a concrete clipboard failure that needs surfacing.

### Capability vs. error — the split, made explicit

#492's `BackendCaps` and this decision answer two different questions
and must not collapse into one:

| Question | Answered by |
|---|---|
| "Can this backend do X *at all*, structurally?" (known ahead of the call, doesn't change frame to frame) | `BackendCaps` — `window_chrome`, `pointer_cursor`, `file_dialogs`, `native_dialogs`, `native_menu`, `ime`, `notifications`, `text_selection` |
| "Did *this specific call* fail, and can I tell why?" (only knowable at call time) | `BackendError` via `last_error()` / the `*_result` `PlatformServices` twins |

`BackendError::Unsupported` exists for the narrow gap between these two
— a method `BackendCaps` says is supported in general but that can't
service one particular request (a dialog shape the native API has no
representation for) — not as a second way to spell "this backend never
implements X," which is what a `BackendCaps` field of `false` already
says, mechanically checked by `tests/conformance/caps.rs`. A design
that reached for `Unsupported` as the general answer would have built a
second, unchecked capability vocabulary next to the checked one #492
just finished consolidating from two into one (`BackendCaps`'s own doc
comment, "This is the *only* capability vocabulary") — the same mistake
in a new location.

### Why not Result-ify `draw_*` / the CSD `bool` methods

**`draw_*` stays infallible, by the issue's own scoping** ("Draw methods
stay infallible (record-and-report via `end_frame`/log hook instead)")
— `last_error()` *is* that log hook: a `draw_*` implementation that hits
a native failure mid-paint (a Cairo `cr.fill()` error, a Direct2D
`todo!()`'s eventual real body hitting a lost device) records into the
same internal field `begin_frame`/`end_frame` use and returns normally,
so the frame finishes painting whatever it can rather than aborting
partway through — `last_error()` after `end_frame` tells the caller
something went wrong without deciding mid-frame which primitive gets to
abort the other nineteen. Wiring every individual `cr.fill().ok()` /
`cr.stroke().ok()` call site (`gtk/activity_bar.rs`, `chart.rs`,
`command_center.rs`, `panel.rs`, `status_bar.rs` — ~25 sites) through
`last_error()` is real per-call-site work, tracked as its own follow-up
issue (below), not part of this design pass.

**The four CSD `bool` methods (`begin_window_drag`,
`toggle_window_maximize`, `begin_window_resize`, `set_cursor`) keep
their `bool` return, unmigrated.** #507 asked for a migration plan
("tri-state or caps + bool"); the answer is **caps + bool, already
shipped, no further migration** — not a new decision, a recognition
that #492 already closed this. `BackendCaps::window_chrome` /
`::pointer_cursor` answer "does this backend have window chrome /
cursor hinting at all" ahead of the call; the `bool` return answers "did
*this specific* drag-start / resize-start / cursor-set happen" — and for
these four methods that's a legitimate, common `false`, not a failure:
`begin_window_resize` returns `false` whenever the click wasn't within
the resize-edge margin, `set_cursor` per its own doc "callers should
treat false as a no-op, not an error." There is no third state a real
backend needs here — a `begin_window_drag` that structurally cannot
start a drag (no window, no OS drag API) is `window_chrome: false`
territory, already covered; one where the OS drag call itself errors out
degrades identically to "the drag didn't start" from the caller's
perspective, and `vimcode/src/gtk/mod.rs:6834-6849` — the only consumer
that calls any of these four — already discards every one of these
`bool` returns outright (it decides whether to *call* `begin_window_drag`
from its own title-bar hit-test, not from the method's answer). A
tri-state would add a discriminant no caller reads. If a future backend
author hits a concrete case where "declined" and "the OS call failed"
must be told apart, that's grounds to reopen this specific sub-decision
— it is not blocked by anything else here.

### Follow-up implementation issues (design does not implement)

This is a design decision, not an implementation PR — `BackendError`,
`Backend::last_error`, and the three `PlatformServices` `_result`
methods described above do not exist in the tree yet. Filed as
follow-ups, one seam each, so no single PR mixes "add the type" with
"wire N call sites":

1. **Add `BackendError` + `Backend::last_error` (default `None`) to
   `backend.rs`.** No behavior change yet — every existing backend
   compiles unchanged.
2. **Win-GUI: wire `end_frame`'s device-lost recovery (`backend.rs:179`,
   `:189`) through `last_error()`.** The one backend with a concrete
   near-term producer; also the natural place to replace the
   `begin_frame`/`end_frame` `todo!()`s' eventual real bodies' failure
   path.
3. **`PlatformServices`: add the three `_result` twins + `ServiceResult`
   alias.** Default bodies wrap the existing methods (zero behavior
   change); Win-GUI's `services.rs` overrides them with real
   `HRESULT`-derived `Err` values as its dialogs are implemented.
4. **GTK: wire the ~25 swallowed `cr.fill().ok()`/`cr.stroke().ok()`
   call sites (`gtk/activity_bar.rs`, `chart.rs`, `command_center.rs`,
   `panel.rs`, `status_bar.rs`) through `last_error()`** instead of
   discarding the `cairo::Error`.

### Sign-off: vimcode's usage survives this shape

Checked against `~/src/vimcode/src` (`coord-tui` has none of these call
sites — grepped separately, zero hits on every symbol below):

- `show_file_open_dialog` / `show_file_save_dialog` / `show_message_dialog`
  (`gtk/mod.rs:1327,1340,1372`) — all three keep their current
  `Option`-returning signatures unchanged; vimcode's `run_pending_file_dialog`
  / `run_pending_native_dialog` need zero edits. Migrating to the
  `_result` twins to gain failure detail is optional and later.
- `begin_window_drag` / `toggle_window_maximize` / `begin_window_resize`
  / `set_cursor` (`gtk/mod.rs:6774,6834,6839,6849`) — signatures
  unchanged (this decision, above); vimcode already discards every
  return value, so there is nothing to migrate, now or later.
- `Clipboard::read_text` (`tui_main/mod.rs:484`) — untouched; explicitly
  out of scope (above).
- `Color::from_hex` — the ~680 `Color::from_hex(...)` hits in
  `render.rs` (e.g. line 9177) are vimcode's **own** local `Color` type
  (`render.rs:33`), not `quadraui::Color`; `grep -rn
  'quadraui::Color::from_hex'` against both consumers is zero hits.
  Nothing to check here even in principle, and it's out of #507's scope
  either way — it's a pure value parser, not a frame/event/services
  seam (`Option` there is a separate, already-tracked panic-audit
  concern, not this decision's).
- `wait_events`/`poll_events`/`begin_frame`/`end_frame` — vimcode's GTK
  runtime doesn't call these directly (Relm4 owns its own event loop
  per `CLAUDE.md`'s GTK-migration note); the one hit (`gtk/mod.rs`, a
  doc comment) is prose, not a call site. Nothing to break.

No consumer hit requires any call-site change. `last_error()` and the
`_result` twins are additive and opt-in; a consumer that never calls
them observes no difference at all.

## D-010 — `UiEvent` emission conformance matrix; disposition of the five never-emitted variants; `CharTyped` vs. `KeyPressed{Char}` (issue #501)

### Question

`SMELL_AUDIT_2026-07.md`'s PORT-04 verified-emitter scan found five
`UiEvent` variants no backend constructed anywhere in-repo —
`WindowClose`, `MouseEntered`, `MouseLeft`, `FilesDropped`,
`DpiChanged` — and flagged a sixth problem: GTK's text input arrives
only as `KeyPressed{Key::Char}`, never `CharTyped`, while TUI/macOS were
believed to emit both. Issue #501 asked, per variant: wire it, mark it
an optional capability, or remove it (pre-1.0 allows breaking); and for
`CharTyped`/`KeyPressed{Char}`, pick one canonical text-input event and
make backends conform.

Two things had changed by the time this issue ran, both discovered by
re-verifying rather than trusting the July scan:

1. **`WindowClose` and `DpiChanged` are no longer "never emitted."**
   `win/run.rs`'s `WM_CLOSE`/`WM_DPICHANGED` handlers construct both
   (`win/run.rs:466,611`) — real code, not a stub, predating this issue.
   Only GTK and macOS still had the gap for `WindowClose`; only GTK and
   macOS still had it for `DpiChanged`. TUI has no OS window at all, so
   it is correctly exempt from both, not "missing" them.
2. **The audit's `CharTyped` row (`tui ✅ / gtk ❌ / macos ✅`) doesn't
   hold today.** Re-checked directly: `tui::events::crossterm_to_uievents`
   translates every printable keystroke to `KeyPressed{Key::Char}` and
   has no `CharTyped` arm at all; `macos::events::ns_key_to_uievent`
   does the same (`Key::Char(base)`/`Key::Char(first)`,
   `macos/events.rs:162,170`). **No backend constructs `UiEvent::CharTyped`
   from native input anywhere in this repo.** The only places that
   construct it are `compose/{sidebar_system,tree_controller,chat_controller}.rs`'s
   own `handle` methods (as something they'd react to *if* fed one —
   directly, in tests, or by a future backend) and `folder_picker.rs`'s
   test suite (which constructs one specifically to prove its handler
   *ignores* it — see that file's `# Why not CharTyped` doc, added
   before this issue and already reaching the conclusion this decision
   formalises).

### Method

Per variant: `grep -rn 'UiEvent::<Variant>' quadraui/src` (excluding
the definition site) to find every real construction, distinguishing
translation-layer construction (a native event → this variant, what
"emits" means) from unrelated matches (`match` arms in app-level
compose helpers, doc-comment mentions, `#[cfg(test)]` fixtures that
build one directly to test a *consumer*). Then, per D-008's established
gate, `grep -rn '<Variant>' ~/src/vimcode/src ~/src/coord-tui/src` —
this repo's grep alone answers "does any backend emit it," not "does
any consumer need it," and the July audit's methodology mistake on
five other symbols (§D-008) was exactly trusting the narrower grep.

### Downstream impact — grep evidence

```console
$ grep -rn '\bWindowClose\b'   ~/src/vimcode/src ~/src/coord-tui/src
vimcode/src/gtk/mod.rs:7144:            UiEvent::WindowClose => {
$ grep -rn '\bMouseEntered\b'  ~/src/vimcode/src ~/src/coord-tui/src
(no hits)
$ grep -rn '\bMouseLeft\b'     ~/src/vimcode/src ~/src/coord-tui/src
(no hits)
$ grep -rn '\bFilesDropped\b'  ~/src/vimcode/src ~/src/coord-tui/src
(no hits)
$ grep -rn '\bDpiChanged\b'    ~/src/vimcode/src ~/src/coord-tui/src
(no hits)
$ grep -rn '\bCharTyped\b'     ~/src/vimcode/src ~/src/coord-tui/src
vimcode/src/gtk/mod.rs:6959:            UiEvent::CharTyped(c) => {
vimcode/src/gtk/mod.rs:6960:                // Ctrl-modified characters arrive via KeyPressed; CharTyped is
```

Two of the six have a real external consumer, and both are exactly the
"this repo's own grep would have said DELETE and been wrong" shape
D-008 warned about:

- **`WindowClose`**: `~/src/vimcode/src/gtk/mod.rs:7144`'s
  `AppLogic::handle` arm calls `self.show_quit_confirm()` — an
  unsaved-changes veto prompt. Since GTK never emitted this event
  before this issue, clicking vimcode's GTK window's "×" went straight
  to GTK's own default close handling with **no** `UiEvent` in between:
  `show_quit_confirm` was unreachable dead code on a real click, and a
  user with unsaved changes lost them silently. `win/run.rs:611-620`'s
  `WM_CLOSE` handler comment ("matching the GTK runner's
  `Reaction::Exit => window.close()`") already assumed GTK did this —
  it didn't.
- **`CharTyped`**: same file, `:6959`, inside the identical `handle`
  arm — reserved by vimcode's own comment for "IME-composed printable
  characters only," explicitly *not* the general typing path (which the
  adjacent `KeyPressed` arm already covers, `:6910-6949`). Confirms
  §"CharTyped vs. KeyPressed{Char}" below independently: vimcode's own
  reference implementation already treats `KeyPressed{Char}` as the
  live text-input path and reserves `CharTyped` for IME.

`MouseEntered`/`MouseLeft`/`FilesDropped`/`DpiChanged`: zero hits in
either consumer, and (per the re-verification above) zero real
constructors in this repo either — genuinely unshipped, not merely
in-repo-quiet the way D-008's eight kept `*Event` enums were.

### Disposition

**`WindowClose` — WIRE (GTK; issue #501's own scope). Required
capability on every windowed backend; N/A on TUI.** Fixed in this PR:
`gtk::run::activate` now calls `window.connect_close_request`, funnels
the OS close through the same `dispatch_event` every other GTK signal
uses, and maps the app's outcome the way `win/run.rs` already documented
wanting — `Reaction::Exit` → `glib::Propagation::Proceed` (let the OS
proceed), anything else → `glib::Propagation::Stop` (veto, keep the
window open). `win/run.rs`'s `WM_CLOSE` arm already did this; GTK was
the one gap. **macOS is not wired by this PR** — `macos::run` has no
`windowShouldClose:`/`applicationShouldTerminate:` delegate method
today, and wiring it belongs with #486's window-lifecycle scope, not
this issue's event-taxonomy scope. Filed as a follow-up (coordinator:
please open) rather than silently left undocumented — see *Follow-ups*
below. TUI is correctly exempt: a terminal has no OS window distinct
from the process, so there is no "close" to observe independent of the
process exiting (Ctrl-C, `q`, or whatever accelerator the app itself
defines already covers that via `Reaction::Exit`).

**`MouseEntered` / `MouseLeft` — KEEP, OPTIONAL capability, not wired
by this PR.** Zero consumers anywhere (in-repo or downstream) and no
backend emits either today. Not the D-008 DELETE shape: those 14 dead
`*Event` enums each duplicated a `*Hit`/`*Layout` pair that already
shipped the same information through a different, working path: no such
substitute exists for hover enter/leave. Hover state is real,
plausible near-future work (tooltip auto-show-on-hover, hover
highlighting on activity-bar/tab items) that both GTK
(`EventControllerMotion`'s `enter`/`leave` signals) and a future macOS
backend (`NSTrackingArea`) can wire cheaply once a primitive actually
needs it — deleting the variant now would just mean re-adding it later
under time pressure for the same "no present benefit" reason D-008 kept
`ModalEntry`. Declared, not wired: `BackendCaps` has no field for this
yet (see *Follow-ups*).

**`FilesDropped` — KEEP, OPTIONAL capability, not wired by this PR.**
Same reasoning as `MouseEntered`/`MouseLeft`: zero consumers, no
emitter, no substitute mechanism, real plausible future need
(drag-a-file-onto-the-explorer-sidebar import). GTK's `Gtk::DropTarget`
and a future Win `WM_DROPFILES`/`IDropTarget` are both real, just
unbuilt. Declared, not wired.

**`DpiChanged` — OPTIONAL capability; already wired on Win, not
extended to GTK by this PR.** Win emits it from `WM_DPICHANGED`
(`win/run.rs:466`) — real, working code, not a stub. GTK reads
`scale_factor()` exactly once, at smoke-check time
(`gtk/run.rs::schedule_smoke_check`), but never on a live runtime DPI
change (monitor move, external monitor plug/unplug while the window is
open) — that gap is PORT-12's, a distinct, larger DPI/scaling design
story this issue doesn't reopen. TUI is always `scale == 1.0` and
correctly never emits it. Kept required-on-Win/optional-elsewhere
rather than "required everywhere" because GTK's runtime case is
unbuilt and TUI's is inapplicable by construction, not by oversight.

**`CharTyped` vs. `KeyPressed{Key::Char}` — not a duality to collapse
into one; they were never duplicates, the doc comment just described
them as if they were.** `event.rs`'s prior doc on `CharTyped` ("a
character was typed, ready for insertion … this is a direct
keystroke-to-char translation, not the result of IME composition")
directly contradicted vimcode's own `AppLogic::handle` arm for it
("IME-composed printable characters only") — and contradicted this
crate's *own* compose helpers: `folder_picker.rs` deliberately listens
to `KeyPressed{Char}` **only**, with a doc comment already explaining
why (avoiding a double-insert "if a future backend emits `CharTyped`
too"), while `sidebar_system.rs`/`tree_controller.rs` match `CharTyped`
for their edit-typing path *in addition to* `Key::Char` inside
`KeyPressed` (`tree_controller.rs:272,506`) — both unconditionally
calling `edit_insert_char`. That's the exact double-insert hazard
`folder_picker.rs` was written to dodge, currently latent only because
no backend emits `CharTyped` yet.

Resolution: **`KeyPressed{Key::Char}` is the canonical, always-on
text-input event — required on every backend, already emitted by all
of them.** `CharTyped` is re-scoped, in its doc comment (this PR), to
mean exclusively "an IME committed composed text for one character" —
a distinct signal with no `KeyPressed` equivalent, not a second way to
report an ordinary keystroke. Consequence for a future IME
implementation (#502): while a composition is in progress, the raw
keydowns must **not** also reach the app as `KeyPressed` — that's how
every native IME already behaves (the IME consumes them), so the two
events are naturally mutually exclusive per keystroke once IME lands
correctly, and `sidebar_system`/`tree_controller`'s existing
"listen to both" handlers are correct *as long as that invariant
holds*. Recorded here explicitly so #502's implementation is measured
against it rather than rediscovering the hazard.

### What this does NOT mean

- It does not mean `MouseEntered`/`MouseLeft`/`FilesDropped`/GTK's
  runtime `DpiChanged` are cancelled. They're recorded as intentionally
  unwired-but-kept, same status as D-008's eight kept `*Event` enums —
  a future issue that wires one needs its own justification (a
  primitive that needs hover, a sidebar that needs drop-import), not a
  re-read of this entry.
- It does not mean macOS's `WindowClose` gap is resolved. It is
  explicitly **not** wired by this PR; #486 (or a new follow-up, if
  #486's scope doesn't cover it) owns that. **Update:** issue #951 wired
  it (`macos::run`'s `windowShouldClose:`/`applicationShouldTerminate:`,
  covering the traffic-light button and Cmd-Q/menu-Quit respectively) —
  follow-up 1 below is done.
- It does not mean `BackendCaps` gained new fields for the optional
  variants above. `docs/BACKEND.md`'s emission matrix records the
  required/optional status in prose; wiring it into `BackendCaps` (so
  `tests/conformance/caps.rs`'s honesty check and scenario `requires:`
  can reference it mechanically) is real follow-up work, not done here.
- It does not mean `CharTyped` is now "IME-only" as an implementation
  detail nobody else should touch. It's a public, documented contract
  change for backend authors: **do not emit `CharTyped` for a plain,
  non-IME keystroke**, full stop, because two real in-tree consumers
  will double-insert if you do.

### Follow-ups (issues to file — not filed by this PR; workers don't
have GitHub write access, coordinator: please open against #481)

1. ~~Wire `WindowClose` for macOS (`macos::run`'s window-close delegate
   methods) — likely folds into #486, confirm scope first.~~ **Done —
   issue #951**: `QuadraView` adopts `NSWindowDelegate` and vetoes
   `windowShouldClose:` unless the app's `UiEvent::WindowClose` handler
   returns `Reaction::Exit`; `QuadraAppDelegate::applicationShouldTerminate:`
   applies the identical veto for Cmd-Q / the app-menu Quit item, which
   otherwise bypasses `windowShouldClose:` entirely.

   Two review rounds then found that implementing
   `applicationShouldTerminate:` at all makes it reachable by **three**
   routes, only one of which is a fresh request the app hasn't already
   answered:

   1. Cmd-Q / menu Quit / Dock Quit — genuinely fresh, must dispatch.
   2. Traffic light → `windowShouldClose:` returned `true` → last window
      closed → `applicationShouldTerminateAfterLastWindowClosed:` is
      unconditionally `true` → AppKit's ordinary termination sequence
      lands back in `applicationShouldTerminate:`.
   3. *Any* event whose handler returns `Reaction::Exit` →
      `QuadraView::apply_reaction` → `ReactionSink::request_exit` →
      `[NSApp terminate:]`, and `terminate:` is documented to always ask
      the delegate first.

   Unguarded, routes 2 and 3 dispatch `UiEvent::WindowClose` for
   something the app already decided. Route 3 is the more damaging and
   the more common: `Key::Char('q') | Key::Escape => Reaction::Exit` with
   *no* `WindowClose` arm is the exit idiom in nearly every
   `examples/common/*.rs`, so the synthetic re-dispatch hits their
   catch-all `Reaction::Continue`, which maps to `TerminateCancel` — the
   app silently refuses to quit on `q`.

   Fixed with a shared `Rc<ExitGate>` (a `Cell<bool>` behind two
   methods), held by both the view and the app delegate: whoever grants
   an exit calls `note_exit_granted` (`windowShouldClose:` the moment it
   resolves a close to `Reaction::Exit`; `request_exit` immediately
   before `[NSApp terminate:]`), and `ExitGate::terminate_reply` — the
   whole `applicationShouldTerminate:` decision — answers `TerminateNow`
   without re-dispatching when a grant is already on record. GTK and Win
   avoid the identical hazard structurally instead (`window.destroy()` /
   `DestroyWindow`, neither of which re-enters that backend's close-veto
   hook); AppKit offers no "terminate without consulting the delegate"
   entry point, so macOS records the grant. `terminate_reply` takes the
   dispatch as a closure specifically so `macos::run::window_close_tests`
   can assert the app is *not called again*, not merely that its answer
   was discarded. The single never-reset flag is sound only because
   `run_with` builds exactly one window — see `ExitGate`'s doc for the
   note that multi-window support would have to make it per-window. The
   live AppKit interaction itself still can't be exercised outside a real
   `macos-latest` host.
2. Wire `DpiChanged` for GTK's live runtime case (`notify::scale-factor`
   on the surface, debounced like resize) — PORT-12's scope.
3. Add `BackendCaps` fields for the four optional-capability variants
   (`MouseEntered`/`MouseLeft` as one flag — they're always emitted or
   not as a pair — plus `FilesDropped`, plus a GTK-runtime `dpi_live`
   distinct from Win's already-working case) once a real consumer wants
   one, so `tests/conformance/caps.rs`'s honesty check and scenario
   `requires:` can reference them mechanically instead of only in prose.
4. Build the Tier C2 "native-injection recipe" harness beyond the
   mouse/key/scroll/resize slice this issue adds
   (`quadraui/tests/conformance/c2.rs`) — `DoubleClick`, `Accelerator`,
   `ClipboardPaste`, `TextCopied` still need their own per-backend
   proof-of-emission rows.
5. Give every `gtk_*` example an explicit `WindowClose` opinion.
   Review caught a real interaction this PR's own tests didn't: the
   veto default means an app with *no* `WindowClose` arm — the
   unhandled catch-all, true of every `examples/common/*.rs` file
   except `terminal_app.rs` (fixed in the same PR that added this
   follow-up) — silently ignores the native "×" button, since its
   catch-all's `Reaction::Continue` is exactly what the veto logic
   treats as "don't close." Two internal call sites that used to hit
   the same trap (`schedule_smoke_check`'s forced timeout-close and
   `GtkSink::request_exit`, the target of every *other*
   `Reaction::Exit`) are already fixed, by using `window.destroy()`
   instead of `window.close()` so neither re-enters the
   `close-request` veto handler — so `gtk_smoke.sh` no longer hangs
   and a keyboard-driven quit (e.g. "press q") still actually quits.
   What's still open is the remaining ~49 examples' native "×" button:
   until each gets its own `WindowClose => Reaction::Exit` arm (or the
   veto default is reconsidered — rejected here to keep GTK consistent
   with `win/run.rs`'s pre-existing, already-shipped `WM_CLOSE`
   contract), clicking "×" on any of them silently does nothing. Until
   this follow-up lands, `docs/BACKEND.md`'s emission-matrix "required:
   GTK ✅" cell for `WindowClose` is proven only at the
   `dispatch_event`-funnel level (`gtk::run::window_close_tests`) and
   for the one updated example — not end-to-end for the example set as
   a whole.
6. Issue #951's brief preferred extending `tests/conformance/c2.rs`'s
   `c2_event_parity` matrix with a `macos` column over ad hoc unit
   tests, "to enforce what docs/BACKEND.md's D-010 prose claims." #951
   didn't do that — deliberately, not by oversight: neither
   `windowShouldClose:` nor `applicationShouldTerminate:` can run
   headlessly (both need a live `NSWindow`/`NSApplication`, per
   `macos::run`'s module doc), the same constraint that already keeps
   macOS out of `tests/conformance/caps.rs`'s driver-executed rows and
   limits it to source-parsed capability claims. So today nothing
   mechanically re-checks the D-010 table's "macOS: ✅" `WindowClose`
   claim if a future edit regresses it — `macos::run::window_close_tests`'
   `dispatch_event` coverage plus the pure `window_should_close_for_reaction`/
   `terminate_reply_for_reaction`/`ExitGate` unit
   tests are the closest available substitute, same as D-010's own
   original GTK/Win coverage before the C2 harness existed. A `macos`
   `c2_event_parity` column — presumably native-event-injection driven,
   gated to the existing `macos-latest`-only CI leg — is still open work,
   not ruled out, just not attempted by this issue.

## D-011 — Clipboard paste/copy keypress contract: shift tolerance, letter case, forced redraw, native modifier (issue #728)

### Question

`runtime.rs`'s module doc (quadraui#496) audited `tui::run::dispatch_event`
against `gtk::run::dispatch_event` line-by-line and found three real,
load-bearing divergences in their Ctrl-C-copy handling, then deliberately
left all three unresolved rather than silently picking one side:

1. **Shift tolerance.** TUI's Ctrl-C guard accepts Shift as a stray
   modifier (`modifiers.ctrl && !modifiers.alt && !modifiers.cmd`, no
   `shift` check). GTK's requires `Modifiers { ctrl: true, shift: false,
   alt: false, cmd: false }` exactly.
2. **Letter case.** TUI matches both `Key::Char('c')` and `Key::Char('C')`
   (tolerating CapsLock). GTK matches only lowercase `'c'`.
3. **Forced redraw.** TUI's handler forces `EventOutcome::Redraw` after
   `app.handle(TextCopied, …)` regardless of the app's own `Reaction`
   (`Reaction::Exit => Exit, _ => Redraw`). GTK folds the app's `Reaction`
   through unchanged (`Continue => Continue, Redraw => Redraw, Exit =>
   Exit`).

Issue #728 (Win-GUI clipboard paste) needed its own answer to a sibling
question — GTK's private `is_paste_keypress` (Ctrl-V, quadraui#415) and
macOS's inline Cmd-V match guard already disagreed on shift tolerance the
same way — before it could lift a single shared predicate into
`desktop.rs` for all three backends to call. Resolving *that* smaller
fork is what forced this decision to finally happen, rather than leaving
it as an open question a fourth backend could hit again.

### Decision

**Shift-tolerant, case-insensitive, and reaction-transparent — TUI's
Ctrl-C behavior and GTK/macOS's reaction-folding both win, on different
axes.** For every backend, present and future:

1. **Shift is tolerated, not required-absent**, on both the copy chord
   (Ctrl-C / Cmd-C) and the paste chord (Ctrl-V / Cmd-V). This was
   already true for paste on GTK (`Ctrl-Shift-V` — quadraui#415: some
   terminal emulators reserve plain Ctrl-V for a literal control byte and
   use Shift as the paste-disambiguator instead) and already true for
   copy on TUI. It now applies uniformly: `Ctrl-Shift-C`/`Cmd-Shift-C`
   copy and `Ctrl-Shift-V`/`Cmd-Shift-V` paste all fire the same as their
   plain forms everywhere. Rationale: a terminal grid (TUI's own
   rationale for tolerating Shift on copy) and a bespoke `DrawingArea`/
   `NSView` (GTK/macOS's rationale for tolerating it on paste) have the
   same "no formatting-aware clipboard op" property either way — there is
   no principled reason the *letter* (`C` vs `V`) should get a different
   answer.
2. **Both letter cases match** (`'c'`/`'C'`, `'v'`/`'V'`), i.e. TUI's
   existing CapsLock-tolerant behavior wins over GTK's lowercase-only
   check. A user with CapsLock on should not silently lose Ctrl-C/Ctrl-V
   — that was already effectively true for the letter `v` (both GTK's
   `is_paste_keypress` and macOS's Cmd-V guard already matched
   `Key::Char('v') | Key::Char('V')`; only the *copy* side's `'c'`-only
   check was the outlier), so this is a small, one-sided fix, not a new
   axis of divergence.
3. **`TextCopied`'s outcome folds the app's `Reaction` through unchanged**
   — GTK's existing behavior wins over TUI's forced redraw. On inspection
   TUI's forced redraw looks less like a deliberate feature and more like
   an unexamined side effect: `backend.clear_text_selection()` runs
   unconditionally before `app.handle(TextCopied, …)`, and if the
   selection highlight is only erased on the *next* redraw, an app that
   legitimately returns `Reaction::Continue` (nothing else changed) would
   leave a stale highlight on screen over text that's already been
   copied-and-deselected internally — TUI's forced redraw was papering
   over that, not implementing a feature independent of it. The correct
   fix for *that* problem is for the redraw need to be an explicit,
   visible fact at the call site (`force_redraw = true` alongside the
   `clear_text_selection()` call, the same pattern `dispatch_event`
   already uses for `TextSelectionChanged`), not a blanket override of
   whatever the app decided. A `Reaction::Continue` app's intent should
   survive the round trip.

4. **Exactly one platform modifier is native per backend, and the shared
   predicate enforces *that specific one* — never "whichever of
   `ctrl`/`cmd` happens to be held."** [`crate::Modifiers::cmd`] is the
   crate-wide abstraction for "this platform's OS-level modifier key":
   GTK maps `SUPER_MASK`/`META_MASK` → `cmd` (`gtk::events`), Win32 maps
   the Windows key → `cmd` (`win::events::win_modifiers`), and macOS maps
   ⌘ → `cmd`. A first mechanical lift of GTK's `is_paste_keypress` used
   `(modifiers.ctrl ^ modifiers.cmd) && !modifiers.alt` — accept
   whichever single one of `ctrl`/`cmd` is held, reject both/neither —
   reasoning that XOR alone was enough because "exactly one platform
   modifier" sounded backend-neutral. It wasn't: `cmd` means *Super* on
   GTK and *the Windows key* on `win`, not "the OS-native modifier
   restricted to the modifier that's actually native to the running
   platform." That XOR silently made plain **Super+V trigger paste on
   GTK** (GTK's own pre-lift predicate required `ctrl` unconditionally
   and explicitly rejected `cmd` being held at all: `ctrl && !alt &&
   !cmd`) and made plain **Ctrl+V trigger paste on macOS** (whose pre-lift
   inline guard required `ctrl: false` exactly) — a real behavior change
   on both existing backends introduced by the "generalisation" itself,
   caught at review before merge rather than recorded here up front as
   this section's own rule requires.

   The fix: [`crate::desktop::is_paste_keypress`] takes a third
   parameter, `PasteModifier` (`Ctrl` or `Cmd`), that each backend's
   `dispatch_event` passes explicitly — GTK and `win` both pass
   `PasteModifier::Ctrl`, macOS passes `PasteModifier::Cmd`. The
   predicate then requires that specific modifier to be held **and** the
   *other* one to be explicitly absent (not merely unchecked), restoring
   both backends' original, narrower pre-lift behavior exactly while
   still sharing one function body. This is the "parameter" option, not
   the `target_os`/feature-branch option — a parameter keeps the
   predicate itself platform-agnostic (still zero toolkit dependency,
   still unit-testable for both arms on any host) and pushes the
   platform fact to the one place that already knows it: the call site.

This is a decision about the *contract*, not a code change to
`tui::run`/`gtk::run` in this PR: #728's own scope is landing the paste
half for `win` (see its issue body — "the `TextCopied` half needs a text
selection to copy" and depends on `win`/`macos` gaining
`BackendCaps::text_selection` first, tracked by this epic's
text-selection issue). Applying points 1–3 above to `tui::run`'s and
`gtk::run`'s existing Ctrl-C code — and then lifting the now-identical
bodies into a shared, capability-gated helper the way `runtime.rs`'s doc
already sketches (a `SelectionBackend` trait implemented only where
`BackendCaps::text_selection` is `true`) — is that follow-up issue's job,
not this one's. What #728 *does* land now, consistent with point 1 above:
[`crate::desktop::is_paste_keypress`], the shared Ctrl-V/Cmd-V predicate
every backend's `dispatch_event` calls, is shift-tolerant on every
adopter (including macOS's Cmd-V, which used to require `shift: false`
before adopting the shared predicate in this PR) — and, per point 4,
requires each backend to name its own native modifier rather than
accepting either.

### What this does NOT mean

- It does not mean TUI's and GTK's Ctrl-C code already agree after this
  PR — they don't yet; `runtime.rs`'s module doc still accurately
  describes the current divergence until the follow-up issue applies
  this decision to both bodies.
- It does not mean every future clipboard shortcut inherits Shift
  tolerance automatically. This decision is scoped to the copy/paste
  chords specifically (`Ctrl`/`Cmd` + `C`/`V`) — a different shortcut
  (e.g. Ctrl-A select-all, already Shift-*exclusive* on both TUI and GTK
  today: `!modifiers.shift`) keeps its own, separately-reasoned contract.
- It does not retroactively bless "any modifier goes" — Alt and holding
  both `ctrl`+`cmd` at once are still rejected everywhere; only `shift`
  moved from "must be absent" to "don't care."
- It does not mean `ctrl` and `cmd` are interchangeable paste triggers on
  any given backend, even though both exist as fields on every
  `Modifiers` value regardless of platform. Per point 4, exactly one is
  native to each backend and the *other* must be absent, not merely
  unchecked — plain Super+V on GTK and plain Ctrl+V on macOS are both
  still rejected, exactly as they were before `is_paste_keypress` was
  shared.

Future backends (or a fourth desktop toolkit) implementing copy/paste
should read this decision rather than pattern-matching whichever
existing backend they skim first.

### §5 — a `win` paste test may not assert on the *host's* clipboard

Landed as a CI fix on this same issue. The first cut of
`win::run::paste_dispatch_tests` asserted that dispatching Ctrl-V left
the app having received **nothing at all** — "empty clipboard ⇒ nothing
to paste ⇒ the chord is simply swallowed." That is a compile-time truth
off Windows, where `WinClipboard::read_text` is an unconditional `None`
(`win::services`'s `Clipboard` impl), so it passed both locally and on
the `ubuntu-latest` `--features win` leg. On the `windows-latest` leg the
very same line is a real `CF_UNICODETEXT` read of the machine's live,
systemwide clipboard — state no test in this repo owns or seeds — so the
app legitimately received a `ClipboardPaste` and the assertion failed.
`tui + win (build, test, clippy) — windows-latest` went red on a genuine
defect in the test, not in `dispatch_event`.

The rule this settles, for every `win` test and every future backend
whose `PlatformServices` reach real OS resources: **assert on state the
test owns.** Concretely, the three shapes now in that module:

1. The invariant that holds on *every* host with *any* clipboard
   contents gets an ungated test — here, "once `is_paste_keypress`
   recognises the chord the raw `KeyPressed` is consumed; anything the
   app sees is a `ClipboardPaste`, never the key event." That is what
   #728 actually promises, and it is checkable without knowing what is
   on the clipboard.
2. A claim that is only true because of a `cfg`'d stub gets that same
   `cfg`. "Nothing to paste" is `#[cfg(not(target_os = "windows"))]`.
3. The real-OS branch gets a Windows-gated test that **seeds the
   clipboard first** and asserts on its own payload — turning the
   Windows leg from a hazard into the only coverage the
   "read real text → deliver `ClipboardPaste`" path can ever get. It
   self-guards on the write→read round-trip: a host whose clipboard the
   test process cannot open (a non-interactive window station, say) is a
   property of the environment, not of `dispatch_event`, so it reports
   and returns rather than failing.

The generalisation: a `--features win` test passing on `ubuntu-latest`
proves only that the `todo!()`/`None` fallback bodies behave. Before
adding one, ask which arm of every `cfg(target_os = "windows")` it
actually exercises on each leg — see `CLAUDE.md`'s "Win-GUI: building and
testing for real".

## D-012 — `FrameRung`/`FramePresence`/`check_frame_order`: presence gating + paint/hit-test order invariant (issue #774)

### Question

`frame.rs`'s `Surface`/`ScreenLayout` (D-006) answer "what does a frame
look like" for the primitives quadraui already ships. They don't answer
the question a non-trivial *app* also has: "which of my own rungs (an
editor pane, a bottom panel, an overlay stack) exist this frame, and in
what back-to-front order must they be visited — identically — whether
you're painting them or resolving a click?"

A vimcode platform-neutrality audit (`develop @ ee26268`, filed as
quadraui#774) found that question answered twice, independently, in
vimcode: `FRAME_Z_ORDER` (paint, `src/render.rs`) and
`MOUSE_ARBITRATION_ORDER` (hit-test) — ~1,000 lines plus 978 lines of
per-backend walkers. The two lists drifted exactly once
(vimcode#587/#592: `ScreenLayout.picker` painted on no backend for
months while still occupying a hit-test rung) and the fix at the time
was a `debug_assert!` comparing the two lists after the fact — a
detector, not a preventer.

### Decision

Add three small, backend-independent pieces to `frame.rs`, orthogonal to
`Surface`/`ScreenLayout` (they order an app's *own* rung enum, not
quadraui's primitive set, so they compose with either the `Surface` path
or a bespoke per-backend paint routine):

1. **`FrameRung`** — a trait an app implements once per rung enum,
   supplying `z_order() -> &'static [Self]`: the single declared
   back-to-front order. `rank()` (a provided method) turns a rung into
   its position in that order, panicking if a variant was left out of
   `z_order()` — a programmer error, not a runtime condition.
2. **`FramePresence<R>`** — evaluates a presence predicate against
   every rung in `R::z_order()` exactly once per frame
   (`FramePresence::from_fn`), so "is the palette even open" is
   computed a single time and consulted by both painting and
   hit-testing rather than re-derived (and potentially re-diverging) at
   each call site.
3. **`compose_frame`** + **`check_frame_order`** — `compose_frame` walks
   present rungs in `z_order()` with one non-branching callback (no
   `match` over paint-operation variants: the order comes from
   `z_order()`, not from the shape of the walk), so anything driven
   through it cannot be out of order by construction.
   `check_frame_order` is the guard for code that *isn't* driven through
   `compose_frame` yet (a hit-test walk, or a legacy per-backend paint
   routine mid-migration): it asserts an independently-produced sequence
   of visited rungs is consistent with `z_order()`, turning a
   `FRAME_Z_ORDER`-vs-`MOUSE_ARBITRATION_ORDER`-style drift into a
   failing test instead of a months-later bug report.

This lands only the pure, self-contained mechanism in quadraui — no
backend code, no new `Surface` variants, no vimcode call-site changes.
vimcode's own adoption (deleting `FrameOp`/`FramePresence`/
`compose_frame`/`FRAME_Z_ORDER`/`check_frame_order` from `render.rs` and
the 978 lines of per-backend walkers, in favor of these) is tracked
against vimcode milestone #7 "Platform-Neutral", left open behind this
issue and out of scope here.

### What this does NOT mean

- It does not mean every quadraui primitive now has a `FrameRung`
  variant, or that `Surface`/`ScreenLayout` gained rung-awareness —
  `FrameRung` is an app-defined enum an app implements for its *own*
  rungs; quadraui ships the trait and the three functions that operate
  on it, nothing more.
- It does not migrate vimcode. `FrameOp` (29 variants), `FramePresence`
  (the vimcode-local, pre-existing struct of the same name), `EditorOp`/
  `BottomOp`, and the two per-backend walkers all still exist in
  vimcode's `render.rs`/`app.rs`/`tui_main/shell_app.rs` until that
  cross-referenced follow-up lands.
- It does not resolve the `ScreenLayout` name collision the issue notes
  (vimcode declares its own `pub struct ScreenLayout` at
  `src/render.rs:10098`) — that's a vimcode-side rename, not something
  quadraui's API can fix from this side.

## D-013 — `Backend` is `pub` but sealed: no implementations outside this crate (issue #800)

### Question

`Backend` is a `pub` trait with 100+ required methods, and
`docs/PRIMITIVE_RULES.md` rule 8 (and several doc comments in
`src/backend.rs` itself) already asserted "in-tree backends only — a new
required method is not a breaking change because there are no external
implementors." Nothing in the code enforced that. An outsider reading a
`pub trait` has every reason to try `impl Backend for MyThing` and get
burned the next time this crate adds a primitive's `draw_<name>` method
in an ordinary PR with no default and no major-version signal — exactly
the failure mode the "in-tree only" claim was supposed to rule out. Worse,
the crate-root `BACKEND.md`'s opening line actively invited it: "Audience:
you want to render quadraui primitives onto a target your favourite
[toolkit] doesn't yet support" — written before the in-tree-only decision
and never reconciled with it.

Two honest options, per the issue: seal the trait so the existing rule
becomes true, or keep it open and document required-method churn as
permanent API instability.

### Decision

**Seal it.** `Backend: sealed::Sealed`, where `sealed` is a `pub(crate)`
module in `src/backend.rs` — nameable anywhere in this crate, unnameable
from any other. This was the "honest default" the issue itself named:
`PRIMITIVE_RULES.md` and `src/backend.rs`'s own doc comments were already
written as though this were true, so sealing costs nothing conceptually
and closes a real gap between the prose and the compiler. The open-and-
document alternative would have meant admitting `Backend` is unstable
API on a crate about to cut its first tagged release (`quadraui#797`) —
strictly worse than making the existing "in-tree only" claim actually
true.

Mechanically:

- `Backend`'s rustdoc gets a "Sealed" section explaining the mechanism
  and pointing at `BACKEND.md` for "contribute a fifth in-tree backend"
  as the path for a target none of TUI/GTK/Win-GUI/macOS cover, plus a
  `compile_fail` doctest: `impl quadraui::Backend for MyBackend {}` fails
  because `MyBackend` cannot satisfy the private `sealed::Sealed`
  supertrait (on top of the missing method bodies a real attempt would
  also owe — sealing makes writing those irrelevant).
- Every in-tree `impl Backend for _` block — `TuiBackend`, `GtkBackend`,
  `WinBackend`, `MacBackend`, the public `testing::RecordingBackend`, and
  the two `#[cfg(test)]`-only `MockBackend`s in `tui::backend` and
  `compose::menu_system` — gets a matching `impl
  crate::backend::sealed::Sealed for _ {}` alongside it. A new backend
  (in-tree, by definition — see below) must do the same or it won't
  satisfy `Backend`'s supertrait bound.
- `PRIMITIVE_RULES.md` rule 8's consumer-impact table gets a note that
  the "in-tree backends only" row is now enforced, not just claimed, with
  a pointer to this decision and the doctest.
- `quadraui/BACKEND.md`'s audience line and its "Reference
  implementations" section (which still pointed at three backends
  "living in the vimcode repository" — stale since they were extracted
  in-tree) are corrected to describe contributing a new backend *to this
  repo* as the only supported path, pointing at the four real
  `src/<platform>/backend.rs` files instead.
- `src/lib.rs`'s crate doc gets a short "Backend implementors" section
  stating the same thing, since that's the first page an outsider reads.

### What this does NOT mean

- It does not change `Backend`'s method surface, method count, or any
  primitive's rasteriser contract — this is purely an implementability
  restriction, nothing about the trait's shape moved.
- It does not affect `ShellApp` or `AppLogic`, the two traits consumers
  (`coord-tui`, `vimcode`) actually implement — `Backend` was never one
  of them (see rule 8's table), so this closes zero consumer-facing
  surface and needed no `## Downstream impact` migration.
- It does not stop a *fifth in-tree* backend from being added — sealing
  restricts *where* `Backend` can be implemented (inside this crate),
  not *how many* backends this crate may ship. `docs/BACKEND.md` and
  `BACKEND.md` remain the how-to for exactly that, now with an explicit
  "add `impl sealed::Sealed` too" step.
- It does not retroactively make `tests/conformance/caps.rs`'s
  source-parsing of `src/backend.rs`'s trait header immune to future
  header changes — that test's literal-string match
  (`"pub trait Backend: sealed::Sealed {"`, updated by this issue) will
  need updating again if the header's shape changes further; it is a
  by-design brittleness the test itself already documented before this
  change, not a new one.

---

## D-014 — What may be GUI-only: every capability declares its TUI story (issue #1097)

### Question

Every design fork so far chose the terminal grid's convenience: a
`line_height` of 1.0 rather than ~17, char-width layout, no canvas. The
widget-model work (#1095) is about to add capabilities that have no
obvious terminal form: an app-drawn `Canvas` (#1102), proportional text
metrics (#1132), and animation. Each of those either drags GUI quality
down to the grid, or is allowed to be GUI-only. Which is it?

### Decision

**The rule in `CLAUDE.md` ("TUI is not a second-class backend") governs,
and this entry extends it to new capabilities.** A capability may only
be truly GUI-only when it is *physically* absent on a terminal: a tray
icon, a dock badge, an OS global shortcut. Everything else must work on
TUI, and the crate owns the degrade, not the app.

Every new capability therefore declares its **TUI story** as one of:

| Story | Meaning |
|---|---|
| **full** | Same behaviour on TUI; only the look differs. |
| **degrade** | Works on TUI at lower fidelity, behind the same call. The app does not branch on backend. |
| **N/A** | Physically absent on a terminal. Reported through `BackendCaps` as `Unsupported`; the app must not *need* it to function. |

The declaration goes in the capability's issue and its rustdoc. A PR
adding a capability without one is incomplete.

The three test cases:

- **`Canvas` (#1102): degrade.** GUI backends rasterise the app's draw
  calls in pixels. TUI rasterises the same calls into cells, using the
  sub-cell packing `tui/braille.rs` already provides for `Chart` and
  `Minimap`. One draw API; the app does not branch.
- **Proportional text (#1132): degrade.** GUI `measure()` becomes
  proportional. TUI `measure()` stays char-cell. Layout code consumes
  `measure()` and must not assume monospace on GUI. The grid stops
  being the GUI's ceiling, and TUI loses nothing.
- **Animation: degrade.** Animation is time-driven presentation, never
  function. On TUI it may run off the app's ticker, as `Spinner`
  already does, or jump straight to its final state. A state the user can reach
  only through an animation is a bug on every backend.

### What this does NOT mean

- It does not require pixel fidelity on TUI. "Works" means the user can
  do the same thing, not that it looks the same.
- It does not let interactive capabilities answer `Unsupported` on TUI.
  N/A is for physical absence only, as `CLAUDE.md` already states.
- It does not decide `Rect`'s unit contract. That is #1098, which this
  entry unblocks but does not settle.

---

## D-015 — The web backend is shelved; NativeSurface reopens its design if it is revived (issue #785)

**Status:** Decided. `NativeSurface` was renamed `PaintSurface` (D-018).

### Question

`docs/WEB_BACKEND_PROPOSAL.md` chose server-rendered semantic HTML (D7)
for quadraweb: one hand-written HTML emitter per primitive, about 42.
#785 then moved the paint half onto `NativeSurface`, which makes a
pixel backend (wgpu, Skia, or an absolutely-positioned canvas in the
browser) cost about 15 drawing verbs plus transport. #785 required the
two plans to be reconciled before W1 (#320) starts.

### Decision

**Shelve the web backend.** Its original purpose was to run `CoordApp`
on a phone over Tailscale. The React phone web app in code-coordinator
(`coord/dashboard/webapp/`) already does that. The quadraweb milestone
and its issues (#314–#318, #320–#324) are closed as superseded.

If a web backend is ever revived, the two designs must be re-decided
first, against this trade:

| | Semantic HTML (D7) | Pixel canvas via `NativeSurface` |
|---|---|---|
| Cost | ~42 hand-written emitters | ~15 verbs plus transport |
| Reflow | Genuine, CSS-driven | Server-side, like GTK |
| Accessibility / text selection | Native DOM | None without extra work |
| What it is | A web app | A GUI app in a browser tab |

Neither is pre-chosen. W1 (#320) must not start without that decision.

### What this does NOT mean

- It does not withdraw `WEB_BACKEND_PROPOSAL.md`. It stays as the
  record of the D7 reasoning, now marked shelved.
- It does not affect `NativeSurface` itself, which stays the single
  paint layer for GTK, macOS and Windows.

## D-016 — One unit contract for `Rect`/`Point`; `Px`/`Cell` newtypes rejected for now (issue #1098)

**Status:** Decided; point 4 is moot. The newtype and unit-contract
decision stands. The per-widget `Backend` layout methods whose
LOCAL-frame conversion point 4 deferred no longer exist (D-005, D-021).

### Question

An independent framework audit (`develop @ ed402b4`) flagged
`Rect { x, y, width, height: f32 }` (`event.rs`) as having "no unit":
`Viewport.scale` is a separate field with no type-level link back to
`Rect`, no `Px`/`Cell` newtype exists to stop a TUI cell value and a
GTK pixel value from being added together at compile time, three
`docs/LESSONS.md` entries are bugs that trace to exactly this
ambiguity, and `macos/list.rs` carried a `mac_list_layout(_x: f64, _y:
f64, ...)` signature whose origin params no sibling backend's
equivalent function even has. It asked quadraui to pick one of two
designs — (a) `Rect` is always logical px, with TUI converting
cells↔px at its boundary, or (b) `Px`/`Cell` newtypes — and, in the
same pass, finish converging every remaining `LOCAL`-frame primitive
onto `ABSOLUTE` coordinates (issue #816).

### Audit

`Rect::new`/`Rect { .. }` construction sites: **2,278 occurrences across
226 files** in `quadraui/src` alone (measured via `grep -rn 'Rect::new\|Rect {'
quadraui/src | wc -l`; re-verified during fix-review on 2026-10-02 — this
count drifts by a line or two commit-to-commit as unrelated work lands,
so treat it as "thousands, not hundreds," not a number to pin exactly).
Every primitive's `layout()`, every TUI/GTK/Win-GUI/macOS rasteriser,
every `*_layout` trait method, `layout.rs`'s `Anchor`/`visible_range_walk`
infrastructure, and both downstream consumers' call sites (`coord-tui`,
`vimcode` — `grep -rln 'quadraui::Rect\|quadraui::Point\|Rect::new\|Point::new'
~/src/coord-tui/src ~/src/vimcode/src` → 36 files as of the same
re-verification; this one drifts independently of quadraui's own tree
since both sibling checkouts move on their own schedule) construct or
consume a bare `f32`-field `Rect`/`Point` today.

`Viewport.scale`'s actual semantics, traced through every
`Viewport::new` call site: **GTK, Win-GUI, and macOS all derive a live
per-backend DPI/backing-scale ratio in their real run loops** — GTK
from `GtkBackend::dpi_scale()` (`gtk/run.rs`, GTK's
`notify::scale-factor` handler); Win-GUI from a live
`GetDpiForWindow(hwnd) / 96.0` read in `WinBackend::attach_surface`
(`win/backend.rs:929-930`, via `dpi_scale_for_window`), tracked in
`self.dpi_scale` and refreshed on `WM_DPICHANGED`
(`win/run.rs:1887-1923`); macOS from a live
`NSWindow::backingScaleFactor()` read in both `drawRect:` and
`viewFrameDidChange:` (`macos/run.rs:515-523`, `:760-767`), which is
`2.0`+ on any Retina display. TUI has no live DPI concept at all — a
terminal cell has no sub-pixel scale factor — so TUI's `Viewport::new`
call sites simply pass `1.0`, and this is the one case that genuinely
*is* a hardcode rather than a stand-in for something not yet wired up.
Only the test harnesses across every backend (including GTK's,
Win-GUI's `attach_headless` at `win/backend.rs:1005-1006`, and macOS's)
pin `scale` to `1.0`, because a headless surface has no live display to
read a ratio from. In every case `scale` is a **physical-px ÷
logical-px DPI ratio local to one GUI backend's live display**, never
a factor that relates one backend's unit to another's. `Point`'s
pre-existing doc comment — "Apps that need to convert should use
`Viewport::scale`" — told readers the opposite: that `scale` is the
general cross-backend conversion mechanism. It has never been usable
that way (there is no `scale` value that turns a TUI cell count into a
GTK pixel count — a cell's pixel size is a font metric,
`line_height`/`char_width`, not a DPI ratio), and nothing in the
audited history shows it was ever load-bearing for that claim.

Both `docs/LESSONS.md` unit incidents this issue cites —
`STATUS_BAR_PX = 24.0` zeroing the TUI sidebar (#14), and
`MenuSystem::dropdown_layout`'s `lh + 4.0` landing on fractional,
gap-producing TUI rows (issue behind "Dropdown item sizing must use
backend-native units") — were **not** type-confusion bugs a `Px`/`Cell`
newtype would have caught at compile time. Both were "shared code
assumed a numeric literal means the same thing on every backend"
bugs: the literal (`24.0`, `4.0`) was always a bare, correctly-typed
`f32` on every backend; the type system had no way to know it should
have been `backend.line_height() * N` instead, because a newtype
wrapping `f32` still permits an author to write `Cell(24.0)` just as
wrongly as `24.0`. A newtype prevents *adding a `Px` to a `Cell`*; it
does not prevent *hardcoding a `Px`-shaped constant into TUI's cell
space*, which is the actual shape of both incidents.

`macos/list.rs`'s `mac_list_layout(_x: f64, _y: f64, w, h, ...)`: audit
confirms its siblings don't carry this baggage at all — `gtk_list_layout`
takes no origin parameters; `win_list_layout` takes a full `Rect` but
reads only `.width`/`.height`. `mac_list_layout` is genuinely the one
place carrying two parameters its own body never reads. Zero downstream
hits (`grep -rn mac_list_layout ~/src/coord-tui/src ~/src/vimcode/src`
→ none; macOS has no live consumer yet), and its two in-tree callers,
the macOS list paint and its `Backend` layout method, were both updated
in this PR.

### Decision

**Reject both (a) and (b) as a retrofit; keep `f32`-field `Rect`/`Point`
— document and enforce the contract that already exists instead of
introducing a new type that can't pay for its own migration.**

1. **(b) `Px`/`Cell` newtypes are rejected outright, now and as a
   future retrofit.** Thousands of in-tree call sites plus dozens of
   downstream files (see the Audit section's counts above) is not a PR,
   it's a rule-8 breaking change campaign with no
   deprecation shim shape that keeps call sites compiling through the
   transition (a newtype wrapping every `f32` field is not additive —
   every arithmetic expression on `rect.width`, every struct literal,
   every destructure breaks at once). The audit above shows it would
   not even have caught either cited incident, so the blast radius buys
   no bug-class elimination — only the dead-param class `mac_list_layout`
   exemplified, which a doc-comment contract plus the existing
   paint/click round-trip harness (`PRIMITIVE_RULES.md` rule 4) already
   catches structurally, per `docs/LESSONS.md`'s very first entry.
2. **(a) "`Rect` is always logical px, TUI converts at its boundary" is
   rejected as a retrofit for the same reason, with the same evidence
   D-005 already established for the mirror-image LOCAL/ABSOLUTE
   question**: every TUI primitive's internal layout math — row
   pitch, visible-range walks, hit-test quantisation
   (`LayoutMetrics::cell_quantum`) — is written in whole cells today,
   by construction, specifically so paint and hit-test agree on a
   discrete unit (`docs/LESSONS.md`'s "Paint/click drift" entry).
   Forcing every one of those call sites through a px→cell boundary
   conversion is the same 226-file blast radius as (b), for a design
   whose sole benefit is uniformity — not a fix for a bug the audit
   found. `coord-tui`/`vimcode` CI (see `CLAUDE.md`'s *Downstream
   consumers*) would go red the instant this merged, with no version
   bump to pin the break to.
3. **What actually ships in this PR**: the contract implicit in
   `Point`'s existing per-backend doc comment is promoted to a named,
   grep-able "Unit contract" section in `event.rs`'s module doc (TUI
   cells / GTK+Win-GUI DIPs / macOS points, `Rect` referring back to
   it), the `Viewport::scale` doc is corrected to state plainly what it
   is (a single-backend DPI ratio) and is **not** (a cross-backend
   conversion factor) — removing the misleading claim that caused this
   audit to read the type as unitless in the first place — and
   `mac_list_layout` drops its two dead parameters, bringing it in line
   with `gtk_list_layout`/`win_list_layout`. Zero behaviour change;
   zero new downstream breakage (confirmed by the grep above).
4. **The #816 "finish the absolute-frame migration in the same pass"**
   ask is explicitly declined as part of this PR. `PRIMITIVE_RULES.md`'s
   own "Converging on one convention, ABSOLUTE-only" section already
   states the remaining LOCAL-frame primitives (the tree, form, data
   table, text display, status bar and activity bar layout methods — six
   trait methods, each touching TUI + GTK + macOS + Win-GUI rasterisers,
   every in-tree composer that calls them, and `PRIMITIVE_RULES.md` rule
   8's two-PR deprecation protocol per method) convert **one primitive,
   one PR at a time** — the same discipline D-005 already chose for the
   mirror direction. Batching all six into this PR would repeat the
   exact mistake `PRIMITIVE_RULES.md` rule 4 ("Don't batch unrelated
   removals") names issue #476 for, at six times the scale, entangled
   with an unrelated unit-contract doc change. #816's table in
   `PRIMITIVE_RULES.md` is unchanged by this PR and remains the tracker
   for that follow-up work; this decision does not start or schedule any
   of the six conversions.

### What this does NOT mean

- It does not mean unit bugs can't recur. The structural fix this PR
  ships is documentation plus the pre-existing "derive from
  `Backend::line_height()`/`char_width()`/`viewport()`/`*_layout()`,
  never hardcode" rule (now stated on the types themselves, not only in
  `docs/LESSONS.md`) — a reviewer discipline, not a compiler-enforced
  one. If a fourth incident of this bug class ships, that is evidence
  the doc-contract approach is insufficient and (b) should be
  re-litigated with a concrete transition plan (e.g. a
  `#[deprecated]`-shimmed parallel `Px`/`Cell` API introduced
  primitive-by-primitive, the same way #816 itself converges frames) —
  not evidence to reopen this decision wholesale.
- It does not block a future, narrower newtype: a `Px`/`Cell` wrapper
  scoped to *one* new call site (e.g. a from-scratch primitive, or
  `layout.rs`'s shared infrastructure once #816 primitives actually
  start consuming it) costs nothing retroactively and is a normal
  rule-8 additive change, not the breaking retrofit this decision
  rejects.
- It does not close issue #816. The six remaining LOCAL→ABSOLUTE
  conversions are unchanged follow-up work, same as before this PR.

## D-017 — Styling beyond colours: a separate `Style` token struct, additive, one token at a time (issue #1133)

### Question

`Theme` (`theme.rs`) is a flat, 77-field colour struct. Padding, corner
radii, border widths, per-role font sizes, and focus-ring weight are
hardcoded per rasteriser instead — an app cannot change the geometric
look of a primitive without forking a backend. Three questions:

1. Do new style tokens live as fields on `Theme`, or a separate type?
2. How does each token reach all three pixel backends without becoming
   three independent literals to keep in sync?
3. What does each token mean on TUI, which has no sub-cell geometry?

### Decision

**A separate `pub struct Style` (`src/style.rs`), `#[non_exhaustive]`
from its first commit, read through the same `Backend::set_style`/
`style()` pair `Theme` already uses for colours — and landed one token
at a time, the same discipline D-005/D-016 already apply to other
crate-wide conversions.**

**1. Separate struct, not new `Theme` fields.** `theme.rs`'s own module
doc already states the rule this decision inherits: adding a `pub`
field to `Theme` is a breaking change, because `coord-tui` builds three
of its four palettes with exhaustive struct literals and no
`..Default::default()` spread (quadraui#620 — `tab_active_border_top`
shipped as a field and had to come back as a method). A flat geometry
struct would inherit that exact liability for no benefit: colour and
geometry are independent axes an app may want to override separately
(a high-contrast *colour* theme at the *same* density, or a
compact-density preset layered under three different colour themes).
`Style` is `#[non_exhaustive]` from commit one specifically so it never
arrives at `Theme`'s position — every future token is additive by
construction. `#[non_exhaustive]` blocks *any* struct-literal
construction from outside this crate, including struct-update syntax
(`rustc`'s E0639 — this is stricter than D-016's point 2 assumed before
this entry was drafted, and the first draft of this decision had to be
corrected once the example demo below hit that error for real), so
`Style` follows #1251's already-established
`new(required…)`/`with_*`/`Default` shape instead
(`TextInput`/`Toolbar`/`Editor`): a downstream consumer customises it
with `Style::default().with_focus_ring_width(4.0)`, which keeps
compiling as fields are added because it never names every field at
once.

**2. Reaches all three pixel backends via the same accessor shape
`Backend::theme`/`set_theme` already uses — `Backend::style()`/
`set_style()`, both defaulted (no-op setter, `Style::default()`
getter) so adding them is purely additive to the (sealed, in-tree-only)
`Backend` trait.** `GtkBackend`, `MacBackend`, `WinBackend` each gain a
`current_style: Style` field, set/read exactly like their existing
`current_theme` field. `TuiBackend` takes the trait default and stores
nothing — see point 3. This is the same "reach all three backends from
one call site" property `NativeSurface` buys for drawing verbs
(`paint_surface.rs`'s module doc — `NativeSurface` was renamed
`PaintSurface` and made `pub` by issue #1101, after this decision was
written); `Style` reuses it rather than inventing a second plumbing
mechanism, because Phase 4 of that milestone (`NativeSurface` Phase 4,
8/8 slices) was already complete at the time of this decision — the
blocker the issue's "only possible after #785 Phase 4" named is
cleared.

**3. TUI story, stated once for the whole struct rather than
per-field** (the shape quadraui#1097/D-014 asks every new capability to
declare): TUI paints a whole-cell grid, so every `Style` token is
either **no-op** (the TUI rasteriser for that primitive never reads
`Style` at all — true of every token so far, since no primitive's TUI
form has sub-cell geometry to refine) or, for a token shaped like
spacing/padding, **cell-quantised** (rounds to whole cells, the same
way `LayoutMetrics::cell_quantum` already quantises hit-test geometry).
No token is N/A (D-014's tier for *physical* absence, like a tray
icon) — every one is a pixel-only refinement with a well-defined
coarsest-cell fallback, so the two tiers above cover the whole token
set by construction.

**Amendment (issue #1755): a third TUI tier, pre-blend, for tokens a
cell grid cannot represent natively.** `Style::backdrop_opacity`
breaks the "every token is no-op or cell-quantised" claim above: a
ratatui `Buffer` cell has no alpha channel to quantise into, so there
is no coarsest-cell fallback in the no-op/cell-quantised sense. TUI's
story for this token is instead to pre-blend the backdrop colour
against `Theme.background` on the CPU, once, before writing the opaque
result into the cell — same visible effect as the pixel backends'
native alpha blend, computed ahead of time rather than by the
rasteriser. This is also the first token `TuiBackend` actually stores:
`Backend::set_style`/`style` now have a real `TuiBackend` override
(a `current_style` field) rather than taking the trait's no-op
default, so point 2's "`TuiBackend` takes the trait default and stores
nothing" no longer holds for every token — it holds for every token
through `focus_ring_width`, and stops holding at `backdrop_opacity`.

**First token shipped in this PR: `Style::focus_ring_width`
(`f32`, default `2.0`).** Picked first because it was the one hardcoded
geometry literal every pixel backend already agreed on byte-for-byte
(the former `crate::focus::FOCUS_RING_STROKE_WIDTH` constant, now
removed) and is painted through `NativeSurface::surface_stroke_rect`
on all three — a real, visible end-to-end proof that an app can change
a primitive's geometry via `Backend::set_style` alone, with zero
behaviour change until it does (the default reproduces the former
constant exactly). `gtk::backend::tests::gtk_backend_draw_focus_ring_honors_style_focus_ring_width`
is the black-box proof: it paints the same rect at `focus_ring_width`
2.0 vs 14.0 and shows a probe pixel 5px inside the edge goes from
untouched to painted only at the wider value.

**Every further token — padding, corner radius, border width, per-role
font size on the primitives that still hardcode them — is its own
follow-up PR, one token/primitive pair at a time.** Batching every
hardcoded literal in the codebase into one PR repeats the #476 mistake
`PRIMITIVE_RULES.md` rule 4 names, at a much larger scale than D-016's
point 4 already declined for the LOCAL→ABSOLUTE `*_layout` conversions.
`NativeSurface::surface_fill_rounded_rect` already exists (#1073) for a
corner-radius token's eventual fill side; there is no
`surface_stroke_rounded_rect` yet, so a radius token that also wants
rounded *borders* needs that verb added first — named here so the first
follow-up PR that reaches for it isn't surprised.

### What this does NOT mean

- It does not give every primitive styling today. Exactly one token,
  on exactly one primitive (`draw_focus_ring`), is wired. The rest of
  `CLAUDE.md`'s "styling beyond colours" ask — padding, radii, border
  widths, per-role font *sizes* — is unstarted follow-up work, each its
  own issue, each following this entry's shape.
- It does not touch per-role *fonts* — `FontRole` (`font_role.rs`) and
  `Backend::set_editor_font`/`set_chrome_font` already solved "which
  font for which primitive family" before this issue was filed; this
  entry's "per-role font" gap in the issue text is about *sizes* and
  *weights* within a role, which remains open.
- It does not retrofit `#[non_exhaustive]` onto `Theme`. `Theme`
  already shipped without it and both downstream consumers already
  build it with exhaustive literals — D-016's "reject the retrofit,
  it can't pay for its own migration" reasoning applies there exactly
  as it did to the `Px`/`Cell` newtype question. `Style` avoids that
  trap only because it is new.
- It does not add a `surface_stroke_rounded_rect` verb to
  `NativeSurface`, or wire corner radius / border width / padding
  anywhere. Those are named as the next tokens, not started here.

---

## D-018 — `NativeSurface` renamed `PaintSurface` and made `pub`; reached via `Backend::paint_surface` (issue #1101)

### Question

Issue #1101 asked quadraui's framework audit's remaining ask for the
`NativeSurface` milestone (#785/#807): once Phase 4 moved pixel paint
for the bulk of primitives into `primitives::*::native_surface_paint`
helpers taking `&mut dyn NativeSurface` — true by the time this issue
landed, per D-017's "Phase 4, 8/8 slices... already complete" note —
make that trait the crate's public paint-verb seam, so a future pixel
backend (or any external code that wants to paint a primitive's shared
rasteriser) only needs to implement ~15 verbs, not `Backend`'s full
71-method `draw_*`/`*_layout` surface.

### Decision

**Make the existing trait `pub`, rename it `PaintSurface` (to match the
issue's own naming and to read correctly once it sits beside the two
other public per-concern traits `Backend` already exposes —
`PlatformServices` via `Backend::services`, `WindowControl` via
`Backend::window`), and add `Backend::paint_surface(&mut self) ->
Option<&mut dyn PaintSurface>` as the third accessor in that family,
defaulted to `None`.**

This completes the "split" the issue's title names, but not by moving
anything out of the sealed `Backend` trait (D-013): `PlatformServices`
and `WindowControl` were already separate, already-public traits
reached the same `Option`/accessor way — only the paint-verb third of
the trio was still `pub(crate)`. `Backend` itself stays sealed and
keeps its 71 `draw_*`/`*_layout` methods; this issue does not attempt
to delete or re-home them, for two reasons:

1. Most of those methods have already converged onto one shared,
   generic implementation per primitive (the `native_surface_paint`
   helpers) — the duplication the issue is really after is already
   gone for those. Deleting the `Backend::draw_*` method itself (not
   just its body) would be a breaking change to nothing — `Backend` has
   no external implementors (D-013) — but would still cost every
   in-tree call site (compose helpers, `ScreenLayout::draw`,
   `AppShell`) a signature change for primitives that have not finished
   migrating, which is real churn with no portability benefit to show
   for it yet.
2. A handful of primitives have not migrated onto `native_surface_paint`
   at all — `command_center`, `completions`, `editor`, `minimap`,
   `spinner`, `image`, plus the documented `tab_bar` holdout (#1081,
   blocked on a `close_bounds` convention unification that is a layout
   change, not a paint change). Until every primitive routes through
   one shared paint function, `Backend::draw_*` for those primitives is
   still real, non-generic, per-backend logic — there is nothing to
   delete yet, only to finish migrating, which is its own (also
   parallelisable-per-primitive) follow-up, not this issue's scope.

**Zero downstream impact.** `NativeSurface` was `pub(crate)` from the
day it was created (#807) — no external crate could ever have named,
implemented, or called it, so `CLAUDE.md`'s blast-radius grep has
nothing to find for either the rename or the visibility change. The
`pub`-ness is purely additive: existing call sites
(`crate::paint_surface::PaintSurface`, `&mut dyn PaintSurface`) keep
compiling unchanged after the rename, since the rename was applied
crate-wide in the same change.

**`paint_surface()`'s shape mirrors `window()`/`services()` exactly**
(`Option<&mut dyn _>`, `&mut self`, defaulted `None`) rather than
inventing a fourth pattern — see `Backend::window`'s own doc for why
`Option` (not a capability-flag `bool`) is the right shape for a
*structural* absence: TUI genuinely cannot answer `Some` here (see
`PaintSurface`'s own module doc, "Why TUI stays out" — a cell grid has
no sub-cell `Rect`), so `tests/conformance/caps.rs`'s
`ACCEPTED_DEFAULTS` records `tui/paint_surface` as a declared gap, not
a silent one (quadraui#492).

Making the trait `pub` without a feature-gate (previously gated on
`any(feature = "gtk", feature = "win", all(feature = "macos",
target_os = "macos"))`, to dodge `-D warnings`' dead-code lint on a
`tui`-only build with zero implementors) turned out not to need a
replacement gate at all: a `pub` trait with zero in-crate implementors
is not "dead code" from a library crate's own lint pass — only a
`pub(crate)`/private item with no reachable use is. Verified empirically
(`cargo build --features tui --workspace --exclude kubeui-gtk`, zero
warnings) rather than assumed.

### What this does NOT mean

- It does not split `Backend` itself into `PaintSurface + Services +
  WindowHost` as separate *required* supertraits — `PlatformServices`/
  `WindowControl`/`PaintSurface` all stay optional accessors
  (`services()` is the one exception, required since every backend has
  always had services; `window()`/`paint_surface()` stay `Option`).
  `Backend: sealed::Sealed` (D-013) is unchanged.
- It does not finish `NativeSurface` Phase 4 for `command_center`,
  `completions`, `editor`, `minimap`, `spinner`, `image`, or `tab_bar`
  (#1081) — those primitives' `Backend::draw_*` methods are still
  per-backend, non-generic code today. Each is its own follow-up issue.
- It does not change any `draw_*`/`*_layout` method's signature, default,
  or behaviour on `Backend` — this issue only adds the new
  `paint_surface()` accessor and renames/unseals the already-existing
  verb trait underneath it.
- It does not add a GTK/macOS/Win-specific `Canvas`-style escape hatch
  for apps (`docs/audits/FRAMEWORK_AUDIT_2026-09-26.md`'s "no custom
  drawing" critical finding) — that is a new public primitive built atop
  this seam, not a consequence of unsealing it; still open follow-up
  work.

## D-019 — Stability policy before 1.0: what a `0.x` release may change (epic #1340)

### Question

v0.1.0 is on crates.io, so people outside this repo can now depend on
quadraui by version instead of by git revision. The rules for what may
change between releases already exist, but in four places: `CHANGELOG.md`'s
*Versioning* section, `PRIMITIVE_RULES.md` rule 8, D-013 (`Backend` is
sealed) and `ROADMAP.md`'s release train. None of them is written for an
outside developer deciding whether to depend on the crate. This entry is
the single statement.

### Decision

**1. Cargo's `0.x` semver, applied literally.** A `0.MINOR` bump may break
the public API. A `PATCH` bump is additive or a fix. `quadraui = "0.1"`
therefore never picks up a breaking change. This restates `CHANGELOG.md`'s
*Versioning* section; nothing new.

**2. The contract is what consumers write.** Consumers implement
`ShellApp` and `AppLogic`, construct primitive descriptors, match on
`UiEvent` and other public enums, and call `Backend` methods. Breaking any
of those needs a `MINOR`. Rule 8's table defines the cases. `Backend` is
sealed (D-013), so *adding* a method to it is not breaking. Only a few
types are `#[non_exhaustive]`. Most primitive descriptors and `UiEvent` are
not, because consumers build them with struct literals and match them
exhaustively. Adding a field or variant to one of those **is** breaking and
waits for a `MINOR`.

**3. The serialised form follows the Rust shape.** A descriptor's
`Serialize` output changes only when its Rust definition does, and so only
in the same `MINOR` that changes the Rust shape. Before 1.0 it has no
stronger guarantee than that. Language bindings wait until descriptors
have survived one minor release unchanged (`ROADMAP.md`, cross-epic gates).

**4. Breaking changes are batched and announced.** They land in scheduled
minors named on `ROADMAP.md`'s release train (v0.2 is the widget-model
batch, #1095), not one at a time. Each one has a `CHANGELOG.md` entry that
says what to change in consumer code.

**5. Deprecate before removing, where a shim is possible.** Rule 8's
two-PR protocol applies across releases as well as across PRs. A
deprecated item ships in at least one published release, with
`#[deprecated(note = ...)]` naming its replacement, before a later release
removes it. A structural change with no possible shim (for example the
owned `Frame` tree in v0.2) is exempt and must say so in its changelog
entry.

**6. The previous minor gets fixes on a best-effort basis only.** When
breaking work for the next minor starts on `develop`, the current minor is
branched as `release/0.N.x`. Crash and security fixes may be backported
and released as patches. Nothing is promised, and only the most recent
previous minor is considered.

**7. Raising the minimum Rust version is a `MINOR` change.** `rust-version`
is decoupled from the CI toolchain pin (`rust-toolchain.toml`) and tracks
the real dependency floor instead; a `rust-version` bump that raises it is
listed in `CHANGELOG.md`.

### What this does NOT mean

- It is not the 1.0 stability pledge. That comes with 1.0, after the bar
  in `ROADMAP.md` is met.
- It does not freeze `develop`. Git-revision pins on `develop` (vimcode,
  coord-tui) get no guarantee beyond rule 8's shim discipline.
- It does not promise long-term support for any `0.x` line.
- It does not make `Backend` implementable outside the crate. D-013
  stands.

---

## D-020 — The fixed VS-Code-style `Style` token set: padding/radius/border/shadow/control-height + `surface_stroke_rounded_rect`/`surface_draw_shadow`/`surface_draw_path` (issue #1378)

**Status:** Decided; point 4 is moot. The token set and the three
`PaintSurface` verbs stand. The per-backend `pub` painter functions and
per-widget `Backend` methods point 4 is about no longer exist: every
overlay reads its tokens from `PaintEnv`'s `Style` (D-021, D-025).

### Question

D-017 shipped `Style::focus_ring_width` alone and named the rest of the
catalogue — padding, corner radius, border width, shadow elevation,
control height — as "unstarted follow-up work, each its own issue,
each following this entry's shape." D-017 also named the missing verb
a radius token's *border* side would need:
`PaintSurface::surface_stroke_rounded_rect`. #1378 is that follow-up:
the owner decision was a **fixed VS Code-style token set**, not a
per-widget style sheet — every overlay primitive reads the *same* five
tokens, the way every one of them already reads the same handful of
`Theme` colours.

### Decision

**1. Five new `Style` fields, same `#[non_exhaustive]`/`Default`/
`with_*` shape `focus_ring_width` already established — no new
construction pattern needed.** `padding` (`8.0`), `corner_radius`
(`6.0`), `border_width` (`1.0`), `shadow_elevation` (`u8`, `0..=3`,
default `1`), `control_height` (`26.0`) — each default chosen to match
VS Code's own chrome metric for the surface it names (hover
card/quick-pick padding, widget corner radius, widget border, the
hover/menu/modal elevation tiers, and the standard input/button/list-row
height, respectively — see each field's own doc comment in `style.rs`
for the specific VS Code surface it mirrors). `shadow_elevation`'s own
value is clamped to `3` by every `surface_draw_shadow` implementation,
not by the setter, so a caller passing a larger value is harmless.

**2. Three new `PaintSurface` verbs, following D-017/D-018's two
precedents for when a verb needs a real per-backend override versus a
shared default:**

   - `surface_stroke_rounded_rect` (rect, radius, color, stroke_width):
     **no default**, same reasoning as `surface_fill_rounded_rect`
     (D-017's note) — there is no backend-agnostic way to approximate a
     rounded stroke out of the other verbs. `GtkBackend`/`MacBackend`/
     `WinBackend` each gained a real implementation (Cairo's
     `rounded_rect_path` + `stroke()`, CoreGraphics' tangent-arc path +
     `CGContextStrokePath`, Direct2D's `DrawRoundedRectangle`), plus
     every `CairoSurface`/`CgSurface`/`D2dSurface`/`ChromeSurface`/
     `EditorSurface` adapter (11 impls total).
   - `surface_draw_shadow` (rect, radius, elevation, color): **has a
     default**, composed entirely out of `surface_fill_rounded_rect` —
     three concentric translucent layers, widest-and-faintest first,
     approximating a soft blur with no blur primitive at all.
     Deliberately uniform across backends rather than each reaching for
     its own native shadow primitive (CoreGraphics' `CGContextSetShadow`,
     a Direct2D blur effect) — a fixed token set exists precisely so the
     same elevation looks the same on every platform; no implementor
     overrides this default.
   - `surface_draw_path` (verbs: &[`PathVerb`], color, stroke_width) +
     the new `PathVerb` enum (`MoveTo`/`LineTo`/`Close`, straight
     segments only — no arc/curve variant yet, added only when a real
     caller needs one): **has a default**, decomposed into
     `surface_draw_line` calls. No implementor overrides this either.

   Both defaulted verbs follow D-017's point 2 exactly: reaching every
   pixel backend from one call site, with no new plumbing mechanism.

**3. Wired into the one set of overlays the owner decision names —
`Toast`, `Tooltip` (its `Full`-border chrome only), `ContextMenu`,
`Palette`, `Dialog` (at a forced-minimum elevation `3`, VS Code's own
modal tier) — plus `ProgressBar`'s track/fill (`corner_radius` only; no
border/shadow, matching VS Code's own flat, elevation-less progress
bar). `Spinner` is explicitly excluded — see its own module doc's "No
`Style` tokens" section — because it paints a bare glyph, not a
bordered box, so there is no rectangle for a radius or shadow to apply
to.**

**4. Every `pub` per-backend free function that paints one of these
five primitives (GTK's tooltip-with-chrome painter, macOS's dialog
painter, Win-GUI's context-menu painter, …) keeps its exact
pre-#1378 signature, painting with `Style::default()` internally.**
Growing any of them to take a live `&Style` would be the breaking
change rule 8 exists to avoid, and this crate cannot grep its
downstream consumers' call sites to know whether one of them calls a
free function directly instead of going through `Backend`. Each
corresponding `Backend` trait method (the sanctioned, and in-tree only
exercised, entry point) was rewired to call the shared
`primitives::*::native_surface_paint::paint` directly with its own live
`self.style()` instead of routing through the free function, so the
one path every app actually exercises honours `Backend::set_style`
overrides without touching any `pub` signature. `win::dialog` is the
one case where the free function's own body (toolbar sub-paint) was too
large to duplicate safely without a Windows host to test against; it
instead grew a `pub(crate)` with-style sibling that the existing `pub`
dialog painter forwarded to with `Style::default()`.

### What this does NOT mean

- It does not add a `shadow`/`elevation` color to `Theme`. The shadow
  tint is a plain `Color` argument at each call site (typically a
  near-black translucent constant), not a new `Theme` field — `Theme`
  stays colour-only and still can't grow a field without breaking
  `coord-tui`'s exhaustive literals (D-017 point 1's reasoning,
  unchanged).
- It does not give TUI a shadow, a rounded corner, or a stroked-rounded
  border. `Style`'s module doc's "Where each token maps on TUI" section
  already covers this generically: no-op for every pixel-only
  refinement, which all five new tokens are.
- It does not add a curve/arc `PathVerb`. Nothing in this issue's six
  primitives needed one; a real caller gets one added additively later.
- It does not touch `command_center`, `completions`, `editor`,
  `minimap` — the primitives `paint_surface.rs`'s own module doc already
  names as not yet migrated onto a `native_surface_paint` module at
  all. They are out of scope here the same way they were out of scope
  for every earlier `PaintSurface` slice.

---

## D-021 — The widget contract: one implementation per widget, backends are platform services (epic #2828)

**Status:** Decided 2026-11-20 (operator approval, as the gate for taking
quadraui public). Shipped in 0.12.

**Date:** 2026-11-20.

### Question

Every widget had one implementation per backend: a `Backend::draw_<widget>`
/ `<widget>_layout` pair, implemented four times (TUI, GTK, macOS, Win),
plus a separate binding-core path for the Python/Node bindings. Audit 6
counted 202 `Backend` methods, and found the documented rule that every
primitive gets its own Backend method producing new legacy code (TreeTable
added a TreeTable draw and layout method pair). Each copy could drift from
the others in paint, hit-testing and behaviour. Should a widget keep one
implementation per backend, or own all of its behaviour in one place?

### Decision

**A widget is one module that owns its measurement, layout, pixel paint,
cell paint and behaviour, through two required traits: `Primitive` and
`Interactive`.**

1. `Primitive` (`src/primitive.rs`): `layout(ctx, rect) -> Self::Layout`,
   `measure`, `paint(layout, &mut dyn PaintSurface, &PaintEnv)` for the
   pixel backends, `paint_cells(layout, &mut dyn CellSurface, &PaintEnv)`
   for TUI, plus `paint_bleed`, `paint_zone`, `font_role` and
   `native_presentation`.
2. `Interactive` (`src/interactive.rs`, D-022): focus, `handle`,
   sub-regions, popups, persistent state.
3. **Backends supply platform services and rasterisers only**: a window,
   an event loop, fonts and text measurement, a `PaintSurface` or
   `CellSurface`, clipboard, dialogs and the other `PlatformServices`.
   They have no per-widget methods. A widget reaches a backend through
   `DrawsPrimitives::draw_dyn` / `draw_primitive` / `layout_primitive`,
   which are generic over every widget and not part of the sealed
   `Backend` trait.
4. `frame::Surface` has two variants: `Widget` and `Opaque`.
5. One runtime, one focus model (`FocusTree`), one `FrameTree`, one
   pointer-capture mechanism, shared by Rust apps, the Python/Node
   bindings and accessibility actions.
6. **Breaking changes are allowed throughout 0.12, with no shims or
   façades.** vimcode and coord-tui stay on 0.11 and migrate later.

When a widget needs a drawing capability no surface verb offers, the
change is a new `PaintSurface` / `CellSurface` verb that every backend
implements — one backend-neutral operation — never a widget-shaped
`Backend` method.

### Why

- **Drift is impossible by construction.** One `layout` feeds paint, cell
  paint, hit-testing and `handle` on every backend (`LESSONS.md`,
  *Paint/click drift*). Four copies of a widget cannot agree by review
  alone; audit after audit found them disagreeing.
- **An out-of-crate widget is a first-class widget.** `Backend` is sealed
  (D-013), so a per-widget-method design means a third-party widget can
  never paint on a pixel backend. Under the contract it implements the
  same two traits a built-in does (`tests/primitive_public_api.rs`).
- **The binding layer stops re-implementing widgets.** With one erased
  widget shape (`DynWidget`), binding-core decodes a kind into a widget
  and hands it to the same runtime, instead of carrying its own paint,
  hit and semantic tables per kind.
- **A new backend is a bounded job.** It implements platform services and
  two drawing surfaces, not one method pair per widget.

### What this does NOT mean

- It does not make `Backend` implementable outside the crate. D-013
  stands.
- It does not move theming into widgets: a widget paints with the
  `Theme` and `Style` its `PaintEnv` carries, and `Backend::set_theme` /
  `set_style` still decide them.
- It does not promise API stability before 1.0 (D-019).

---

## D-022 — Behaviour is a separate trait, `Interactive`, routed by the runtime (issue #2817)

**Status:** Decided and shipped 2026-11-21.

**Date:** 2026-11-21.

### Question

D-021 gives every widget its own behaviour. Does behaviour fold into
`Primitive`, and how does an event reach a widget?

### Decision

1. **A separate trait, `Interactive: Primitive`.** A widget's paint shape
   (`Layout`) and behaviour shape (`State`, `Action`) vary independently,
   and a widget with no behaviour (`Progress`, a static divider) opts out
   in one line with `non_interactive!`.
2. **`handle(&self, &mut State, &RoutedEvent, &Self::Layout, &mut EventCx)
   -> Handled<Action>`.** The widget hit-tests against the same layout
   its paint used. `RoutedEvent` arrives already resolved by the runtime:
   pointer positions in the widget's own local space, the sub-target
   under the pointer, keystrokes only while focused, IME text,
   accessibility actions, focus in/out, and popup events (D-027).
   `RoutedEvent` is `#[non_exhaustive]`.
3. **The widget talks back through `EventCx` over an `EventHost`**:
   request focus, capture or release the pointer, set the cursor, request
   a redraw, emit a `UiEvent`. It never sees a concrete backend type.
4. **`Action: WidgetAction`** turns into the `UiEvent` the app routes
   (`into_ui_event(self, id)`), so the same gesture produces the same
   `UiEvent` whether it arrived as a click, a direct `handle` call from a
   binding host, or an accessibility action.
5. **`focus() -> FocusSpec`** (`None`, `Stop`, or `Children` sub-target
   stops) and **`sub_regions(layout)`** (widget-local rects, most specific
   first) let the host build tab order and hit-test sub-parts without
   knowing the widget's internals.

### Why

- One `handle` serves the Rust runtime, the bindings and accessibility,
  which is what makes three-way event parity testable per widget.
- Local coordinates mean a widget's behaviour never depends on where it
  was painted, and a unit test needs no backend.

---

## D-023 — Type erasure and routing: `DynWidget`, `Surface::Widget`, `FrameTree`, `WidgetStateStore` (issues #2818, #2885)

**Status:** Decided and shipped 2026-11-21.

**Date:** 2026-11-21.

### Question

`Primitive` has associated `Layout` and `Event` types and so cannot be a
trait object. How do the frame, the runtime and the bindings hold "any
widget" without one code path per widget type, and where does a widget's
state live when widget values are rebuilt every frame?

### Decision

1. **`DynWidget`**, implemented for every `Interactive` widget by one
   blanket impl, never by hand. It erases `Layout` behind
   `PrimitiveLayout` (downcastable) and `State` behind `dyn Any`.
2. **`Surface::Widget { rect, widget: Box<dyn DynWidget> }`** is the one
   frame variant for every widget, painted by `draw_dyn`.
3. **`FrameTree`** is the routing input: `(id, rect, widget)` nodes an app
   returns from `AppLogic::frame_tree`, usually
   `ScreenLayout::into_frame_tree`. It is rebuilt for each routed event,
   not cached across a frame, because routing calls `handle` on the
   widget value itself and that value does not outlive a `render`.
4. **`WidgetStateStore`**, keyed by `WidgetId`, holds each widget's
   `Interactive::State` across those rebuilds. It is per-thread: the
   routing engine writes it and `draw_dyn` reads it into
   `PaintEnv::widget_state`, both on the thread that owns the event loop,
   with no new `Backend` method.
5. **`PaintedWidgets`**: `draw_dyn` records each identified widget's
   rect, layout and absolute sub-regions for the frame, so drivers and
   binding layers can address a widget or sub-part generically
   (`painted_hit`, `painted_sub_center`).

### Why

- One code path each for paint, hit-test, focus and event delivery.
- Widget descriptors stay cheap immediate-mode values; only the state
  that must persist is stored.
- A per-thread store keeps the `Backend` method count falling (the
  backend method ratchet only moves down).

---

## D-024 — TUI paints through `paint_cells` on a `CellSurface`, not a cell-quantised `PaintSurface` (issues #2815, #2946)

**Status:** Decided 2026-11-21 (`CellSurface`); final signature
2026-11-26. The verb set grew after this entry; the current one, and
the removal of the buffer accessor, are D-032.

**Date:** 2026-11-21.

### Question

Should TUI implement `PaintSurface` with every verb quantised to cells, so
a widget has one paint method?

### Decision

**No. A widget has a second paint method, `Primitive::paint_cells(layout,
&mut dyn CellSurface, &PaintEnv)`, and TUI implements `CellSurface`.**
`CellSurface` is backend-neutral: `put_char`, `put_wide`,
`put_grapheme`, `put_str_clipped`, `fill`, `draw_border` (named
box-drawing sets), `get`, `set_cursor`, `emit_graphics`, `color_depth`.
No `ratatui` type appears in the contract.

### Why

- Terminal chrome is glyph choice, not geometry: a bordered list picks a
  specific box-drawing glyph per corner, which no `PaintSurface` verb can
  express without becoming a terminal API in disguise.
- Text on a cell grid is counted in display columns (double-width CJK
  occupies two), which a pixel-shaped text run has no notion of.
- Both gaps are structural, not missing verbs, so a second method is the
  honest shape. A widget with no TUI story leaves `paint_cells` as its
  default no-op and still gets a real, hit-testable layout on TUI.

---

## D-025 — One hover/press channel: `PaintEnv` (issues #3024, #2946)

**Status:** Decided and shipped 2026-11-26. #3024 and #2946 were
implemented as one sweep, since both rewrote every `paint`/`paint_cells`
signature.

**Date:** 2026-11-26.

### Question

Hover and press reached widgets several ways: `hovered`/`pressed` fields
on descriptors, binding-side chrome-hover plumbing, per-widget hover
trackers, row-index `PaintState`s. Which one is the contract?

### Decision

1. **Every paint call takes a `PaintEnv`**: theme and style
   (`PaintServices`), the frame's resolved row height, the caller's
   per-call `PaintState`, the resolved `InteractionState` (hover and
   press, with sub-targets), and the widget's persistent state (D-027).
   `PaintEnv` is `#[non_exhaustive]` and built with `PaintEnv::new` plus
   `with_*` builders, so a field added later reaches every widget without
   another signature change.
2. **The runtime tracks one ambient pointer state** (`interaction`
   module). `draw_dyn(rect, w, &())` paints with it; a caller passes an
   explicit `InteractionState` to pin one instead. When the ambient hover
   names the widget being painted, it is resolved again against the rect
   and sub-parts it is painted at now, so a tint stays with what is under
   the pointer when content moves.
3. **Descriptors carry no `hovered`/`pressed` fields.** The one exception
   is `Scrollbar`, whose hover and drag state are part of its sealed test
   literals.

### Why

- One channel means a hover fix lands once for every widget and backend,
  and the four `hover_channel_<backend>.rs` tests check every tinting
  widget against the same board.

---

## D-026 — Controlled mode for visible state (0.12 execution plan)

**Status:** Decided 2026-11-26, with the 0.12 execution plan. Refined by
D-035: a controlled field left at its default behaves uncontrolled.

**Date:** 2026-11-26.

### Question

When a widget's visible state (selection, scroll offset, open/closed,
collapsed sections, chart crosshair) can change through `handle`, does it
live in the widget's `Interactive::State` or on the descriptor the app
owns?

### Decision

**Controlled mode everywhere.** Visible state stays a descriptor field
the app owns. `handle` emits the event that asks the app to change it;
the app applies it and repaints. `Interactive::State` holds only gesture
data: an in-progress drag, a pressed index, typeahead.

### Why

- Apps, bindings and tests already construct descriptors with these
  fields; keeping them avoids a second source of truth.
- One state owner per value: the app can persist, undo or synchronise
  visible state without reaching into the widget store.

---

## D-027 — Popups and persistent state belong to the widget (issue #3028)

**Status:** Decided and shipped 2026-11-26.

**Date:** 2026-11-26.

### Question

Dropdowns, calendars and submenus need to paint above the whole frame and
be hit-tested first. Some widgets also need their `Interactive::State`
at paint time. Who owns open popups, and how does state reach paint?

### Decision

1. **`Interactive::popups(state, layout) -> Vec<Popup>`**, asked only of
   widgets that set `const OPENS_POPUPS: bool = true`. The runtime keeps
   **no popup state**: the answer *is* the set of open popups, read from a
   descriptor field (controlled mode, D-026) or the widget's own state.
2. The runtime paints open popups after the app's frame, hit-tests them
   before any widget, and delivers their events to the owner as
   `RoutedEvent::PopupEvent` (resolved against the popup) and
   `RoutedEvent::PopupDismissed` (outside press or Escape). A popup
   swallows the events that land on it. While a modal is open, popups
   neither paint nor route.
3. **`PaintEnv::widget_state`** carries the widget's persistent state
   into paint (`widget_state_as::<T>()`), filled by `draw_dyn` from the
   per-thread store (D-023).
4. **`Primitive::native_presentation(backend, rect)`** lets a widget
   present itself through the platform instead of painting (the macOS
   menu bar installed as the system one). The frame asks every widget,
   so no frame code downcasts to a concrete widget type.

### Why

- Popup state in the runtime would be a second copy of "is it open",
  which is exactly the drift D-021 removes.
- `ComboBox` and `DatePicker` proved the shape before the remaining
  widgets were ported onto it.

---

## D-028 — A composite publishes its regions as zones `"<id>:<name>"` (0.12 execution plan, issue #2954)

**Status:** Decided 2026-11-26.

**Date:** 2026-11-26.

### Question

Structural tests assert on named regions (`app-shell:status-bar`), which
the app shell registered by hand with `Backend::register_zone`. Once a
composite paints its own children through the contract, how do those
regions stay observable?

### Decision

**`draw_dyn` publishes them.** A widget names a sub-part with
`Interactive::sub_region_name(sub) -> Option<&'static str>`, and
`draw_dyn` registers that sub-part's painted rect as the zone
`"<widget id>:<name>"`. A widget's whole-rect zone comes from
`Primitive::paint_zone`. A composite that lays out the whole window but
reacts to the pointer only on a few parts sets
`Interactive::HOVER_ON_SUB_REGIONS_ONLY`.

The alternative, each composite registering its own zones by hand from
inside paint, was rejected: it makes the zone ratchet tautological and
puts backend calls back into widget code.

---

## D-029 — 0.12 ships the complete widget contract (epic #2828)

**Status:** Decided 2026-11-26 (operator decision). Replaces the earlier
plan to split the contract across 0.12 and 0.13.

**Date:** 2026-11-26.

### Decision

0.12 is released only when D-021's definition of done holds:

1. Every widget kind, including the binding-only checkbox, slider,
   select, password and textarea, implements `Primitive` and
   `Interactive`.
2. `Backend` has no per-widget draw or layout methods: platform services
   plus the erased draw only.
3. The per-backend directories (`src/tui`, `src/gtk`, `src/macos`,
   `src/win`) hold platform modules only.
4. `frame::Surface` is `Widget` plus `Opaque`.
5. One focus model, one `ensure_visible`, one navigation core, one text
   editor, one pointer-capture mechanism, one `FrameTree`; a deny-list
   test keeps the old duplicates out, including
   `CellSurface::ratatui_buffer`.
6. The same input produces the same `UiEvent`s in a Rust app, a py/node
   app and through `a11y::route_action`, for every interactive widget.
7. binding-core is translation only, and the wire schema is derived.
8. An out-of-crate widget lays out, paints in pixels and cells, takes
   focus, handles input and is reachable from Python through the kind
   registry (`tests/primitive_public_api.rs`).

Binding-side decisions taken with the execution plan, landing with the
binding-core collapse (#2976–#2979):

- The `menu_bar` wire kind decodes to `AppMenu`.
- The wire key `"TreeTableController"` and the bottom-panel `WidgetId`
  strings are preserved.
- The imperative overlay APIs (`show_toast`, `open_*_dialog`, …) stay, as
  a binding-host overlay stack of generic `DynWidget` entries.
- The py/node removals of the list character-width and scrollbar-reserve
  queries and of the tree-table `set_tree_table_children` /
  sort-override setters are
  accepted breaks for 0.12, each listed under the release's removed
  changes.

### Why

- Shipping half a contract would publish two ways to write a widget, and
  the first public release would teach the one that is being deleted.

## D-030 — The WASM backend proposal is rejected for shipping apps; narrowed to a possible CI-only use (issue none; `docs/WASM_BACKEND_PROPOSAL.md`)

**Status:** Decided 2026-11-27 (operator decision).

**Date:** 2026-11-27.

### Question

`docs/WASM_BACKEND_PROPOSAL.md` resolved `WEB_BACKEND_PROPOSAL.md`/D-015's
semantic-HTML-vs-pixel-canvas fork toward pixel canvas (a `WasmBackend`
implementing `PaintSurface` against `CanvasRenderingContext2D`), for a
new reason unrelated to D-015's CoordApp-on-phone case: running an
unmodified quadraui app client-side in a browser tab, no server. Walking
through what that would actually buy — appearance, server-API calls,
XSS, and the stated first target (coord-tui, personal use over
Tailscale) — surfaced that the real costs (canvas text input/IME, zero
accessibility, no native text selection or find-in-page) buy nothing
the operator or anyone else would use, for either of the two cases
considered.

### Decision

**Do not build the WASM/canvas backend to ship apps to a browser.**

- The named personal case (coord-tui, Tailscale-only, from a browser) is
  already solved, today, with no new code: `ttyd`/`gotty` wraps the
  existing TUI binary as an xterm.js session over HTTP. It has none of
  the canvas backend's gaps (IME, accessibility, text selection are all
  xterm.js's solved problems already), so the WASM backend would be
  solving an already-solved problem the harder way.
- As a general web-development framework, no angle rescues it. Every
  real-world instance of "canvas-rendered GUI in a browser tab" that
  succeeded (Figma being the standard example) was a single product
  with a dedicated rendering team making a deliberate bet, not a
  reusable multi-backend framework also trying to be a way to build
  websites. Bolting "and also browser" onto quadraui adds a fifth
  backend's permanent maintenance cost (pixel-fidelity chasing, a wasm
  toolchain, permanent IME/accessibility debt) without extending
  quadraui's actual value proposition ("one app, native everywhere").

**One narrow possible future use, explicitly NOT decided here:** a
headless-Chrome wasm build as CI/visual-regression infrastructure —
replacing the gallery's GTK/Windows screenshot-capture gap (no capture
leg today; native GUI capture is fragile — macmini AX/tmux issues,
dell64 sleep stalling Windows smoke) with a headless render immune to
all of that, since a test harness needs none of the limitations
(filesystem, accessibility, IME) that sink the app-shipping case. This
is a real, already-felt pain point, but whether it justifies a new
backend's permanent maintenance cost over just fixing the native
capture legs directly is a close call that has not been decided. No
work is queued for it.

### What this does NOT mean

- It does not withdraw `docs/WASM_BACKEND_PROPOSAL.md`. It stays as the
  record of the pixel-canvas design, now marked rejected-for-apps, with
  the CI-infra question left open.
- It does not reopen D-015. The web backend stays shelved for the
  CoordApp-on-phone case (still solved by code-coordinator's React
  webapp); this decision is about a different, newer proposal.
- It does not affect `PaintSurface` itself, which stays the shared paint
  seam for GTK, macOS and Windows regardless of whether a browser
  painter is ever built against it.

---

## D-031 — `Backend` is 66 platform methods, pinned by source-parsing ratchets (issues #2980, #2981, #2982)

**Status:** Decided and shipped 2026-11-27.

**Date:** 2026-11-27.

### Question

D-029 defines 0.12 as "no per-widget `Backend` methods, platform files
only in the backend directories, `Surface` is `Widget` plus `Opaque`".
What exactly is left on the trait, and what stops the next widget from
adding a method back?

### Decision

1. **`trait Backend` holds 66 methods, all platform services:** viewport
   and frame lifecycle; theme, style and fonts; text and cell metrics
   (`measure_text`, `line_height`, `char_width`, …); input (event
   polling, the waker, accelerators, text regions, hit zones); native
   menus and context menus; window drag, resize and cursor; the modal
   and drag stacks; the focus tree; clipping; frame capture and
   screenshots; the `services()`, `window()` and `tray()` handles; and
   the two paint seams, `paint_surface()` and `cell_surface()`.
2. **`draw_focus_ring` is the one `draw_*` method**, because it is the
   runner's frame-level focus-visible stroke, not a widget.
3. **`src/{tui,gtk,macos,win}/` hold platform modules only**: the
   backend, event translation, the runner, platform services, the test
   driver, and platform helpers such as the paint or cell surface, the
   tray and text shaping. No file there is named after a widget.
4. **`frame::Surface` is `Widget { rect, widget }` plus `Opaque { rect }`**,
   the paintless placeholder a captured frame replays for content it
   could not capture.
5. **Source-parsing tests pin all of it**:
   `tests/backend_method_ratchet.rs` (the exact method set and count, no
   widget-shaped method, no `draw_<stem>`/`<stem>_layout` pair for any
   `Primitive` type), `tests/per_backend_file_ratchet.rs` (platform
   files, shrink-only line counts, `Surface`'s variants) and
   `tests/duplicate_symbols_deny_list.rs` (replaced symbols, removed
   methods and widget-named backend files stay gone, comments included).

### Why

- A rule a worker can misread ("every primitive gets its own Backend
  method") produced new legacy code. A test that parses the trait
  cannot be misread, and its failure message names the contract.
- Counting methods only downward keeps the cost of a new backend fixed:
  66 platform methods and two surfaces, whatever the widget count.

---

## D-032 — `CellSurface` verbs are the whole terminal paint API (issue #2980)

**Status:** Decided and shipped 2026-11-27. Supersedes D-024's verb list.

**Date:** 2026-11-27.

### Question

`CellSurface` carried an escape hatch, `ratatui_buffer`, which handed a
widget the terminal library's own buffer. Several widgets painted
through it, so their cell paint depended on `ratatui` types the contract
says nothing about. Keep it for convenience, or make the verbs the only
way in?

### Decision

**The verbs are the only way in.** `CellSurface` (`src/cell_surface.rs`)
has `size`, `put_char`, `put_wide`, `put_grapheme`, `put_str_clipped`,
`fill`, `draw_border`, `get`, `tint_bg`, `set_bg`, `add_modifier`,
`set_cursor`, `emit_graphics` and `color_depth`, and no accessor for an
underlying buffer. `tui::cell_surface::BufferCellSurface` adapts a
terminal buffer to it for the TUI backend and for tests. The deny-list
test keeps `ratatui_buffer` out.

### Why

- A widget whose cell paint reaches the buffer directly is a widget tied
  to one terminal library, which is the per-backend coupling D-021
  removes, one layer down.
- Every cell operation a widget needed fit a backend-neutral verb; the
  ones that did not exist yet (`tint_bg`, `set_bg`, `add_modifier`) were
  added as verbs.

---

## D-033 — binding-core: one generic widget leaf, a runtime kind registry, one widget-state model (issues #2976–#2979)

**Status:** Decided and shipped 2026-11-27; completed 2026-11-28, when
`text_display`, `list`, `tree`, `data_table` and `tab_bar` moved onto the
generic leaf (D-037).

**Date:** 2026-11-27.

### Question

The Python and Node.js bindings share `quadraui-binding-core`, which
carried its own paint, hit-test and event tables per widget kind, plus
side tables for widgets whose state lived in the binding host. Under
D-021 a widget already knows how to lay out, paint and handle input.
What is left for binding-core to do, and how does a binding add a kind?

### Decision

1. **One generic leaf.** A wire leaf whose kind is in
   `widget_kinds::WIDGET_KINDS` decodes through `quadraui::decode_widget`
   into `LeafDescriptor::Widget`, an `Rc<dyn DynWidget>`, and is laid
   out, painted, hit-tested and routed through the widget's own
   `Primitive` and `Interactive` impls. binding-core has no per-kind
   paint or event code for these kinds.
2. **A runtime kind registry.** `register_widget_kind` (and
   `register_widget_kind_with_schema`) adds a kind at runtime, so a
   binding, a scripted widget or a crate linking binding-core reaches
   the same generic leaf with no table edit. A name a layout key would
   shadow is refused.
3. **One widget-state model.** Each `InteractionEngine` owns one
   `WidgetStateStore` holding every generic leaf's and open overlay's
   `Interactive::State`, keyed by widget id (else leaf id), reached with
   `with_widget_states`. `paint_with_widget_state` installs that store
   as the one `draw_dyn` paints from for the length of a paint pass and
   restores the previous one afterwards, so a widget paints from the
   state its own event handling walked, and two engines on one thread
   never share state. The old per-kind state tables are deleted.
4. **The layout solver is core's** (#2976), and **the wire schema is
   derived** from the Rust types with `schemars` (#2979, the `schema`
   feature and `export_wire_schema`), which generates `wire.pyi`,
   `wire.d.ts` and the reference half of `docs/bindings-wire-format.md`.
5. `quadraui-binding-core/tests/third_binding.rs` is the proof: a host
   built only from public API decodes, paints and routes a built-in, a
   runtime-registered and a scripted kind.

### Why

- A binding that re-implements a widget drifts from it; the generic leaf
  makes a py/node widget the Rust widget.
- A kind registry is what makes a third binding (Lua, FFI) a bounded
  job instead of a fork of the tables.

---

## D-034 — One text-editing core with undo, in `quadraui` (issues #2977, #2978)

**Status:** Decided and shipped 2026-11-27.

**Date:** 2026-11-27.

### Question

Caret movement, selection, word motion and undo were implemented
separately by the text widgets, and the binding host kept its own text
editor for py/node text fields. Where does text editing live?

### Decision

**In `quadraui::behaviour::text_edit`, once.** A key maps to an `EditOp`
(`EditOp::from_key`); `EditView` applies it to lines plus a caret, and
`apply_flat_edit_op` to a flat `String` with byte offsets.
`EditHistory` is the one undo implementation: it records a pre-mutation
snapshot for every op that changes content and serves
`EditOp::Undo`/`Redo` (Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z). `TextEditor`,
`TextInput`, `TextField`, `CommandLine`, the palette query,
`PasswordInput`, `TextArea` and a `Form`'s text rows all edit through
it, and the binding host's text fields are those widgets, painted from
the engine's widget state (D-033). Clipboard stays outside the core: a
copy or cut reaches the host as `UiEvent::TextCopied`, and a paste
arrives as `UiEvent::ClipboardPaste`.

### Why

- Eight copies of "where does Ctrl-Left stop" cannot agree.
- Undo needs history that outlives one keystroke, which is per-widget
  state; owning it in the core means every editable widget undoes the
  same way, in Rust and from py/node.

---

## D-035 — A controlled field left at its default behaves uncontrolled (issue #2977)

**Status:** Decided and shipped 2026-11-27. Refines D-026.

**Date:** 2026-11-27.

### Question

D-026 keeps visible state on the descriptor. A host that never applies
the widget's change events back to the descriptor (a py/node app that
ignores `AppMenuEvent::Changed`) rebuilds the descriptor at its default
every frame, so the widget's change is thrown away and a menu bar never
opens. Is that the host's bug or the widget's?

### Decision

**The widget's.** A field at its default value means "uncontrolled": the
widget keeps the state its own `handle` moved to in its
`Interactive::State` and paints from that, until the host sets the field
itself. `AppMenu` does this with `AppMenu::view`: at
`AppMenuView::default()` the open menu lives in `AppMenuState::view`. A
widget with a controlled field is tested both with a host that echoes
its events back and with one that does not (`LESSONS.md`).

### Why

- Controlled mode stays the contract, so the app can still own, persist
  and synchronise the value.
- A host that only wants the widget to work is not forced to round-trip
  state it does not care about.

---

## D-036 — Linux Python wheels ship the GTK backend and still import without GTK (issue #3081)

**Status:** Decided and shipped 2026-11-27.

**Date:** 2026-11-27.

### Question

The Linux wheel was TUI-only, so `run_native` did not exist on Linux. A
GTK-linked extension lists `libgtk-4.so.1` as a hard dependency and
CPython loads extensions with `RTLD_NOW`, so one GTK-linked module would
fail to import on any host without GTK 4.10 or newer, and take the TUI
path down with it.

### Decision

1. **Two Linux wheel tags, each for x86_64 and aarch64.** A
   `manylinux_2_39` wheel, built on Ubuntu 24.04 (quadraui's `gtk4`
   dependency needs GTK 4.10, which no manylinux image carries), and the
   existing TUI-only `manylinux_2_17` wheel for older hosts. pip prefers
   the newer tag where it applies.
2. **The `manylinux_2_39` wheel carries two builds of the extension**:
   the GTK-free `_quadraui` and a GTK-linked `_quadraui_gtk`.
   `quadraui-py/python/quadraui/_ext.py` loads the GTK build when the
   dynamic loader can, falls back to `_quadraui` on `ImportError`, and
   registers whichever loaded as `quadraui._quadraui`. On a host without
   a native backend, `run_native` raises `UnsupportedError` carrying the
   loader's own error and install hints.
3. **No GTK library is vendored**; `auditwheel repair` excludes the
   system GTK stack.
4. The `linux smoke` CI job installs from both wheels into clean distro
   containers, with and without GTK, and checks which wheel pip picks,
   the TUI path, and either a painted GTK frame or the
   `UnsupportedError`.

### Why

- `pip install quadraui` should give a native window on every desktop
  OS, Linux included, without making the TUI path depend on GTK being
  installed.
- Every mainstream distribution with GTK 4.10 already has glibc 2.39, so
  the higher floor costs no reach. The design and its evidence are in
  `quadraui-py/docs/LINUX_NATIVE_WHEELS.md`.

---

## D-037 — Row windowing is a core widget seam (issues #2977, #2978)

**Status:** Decided and shipped 2026-11-28.

**Date:** 2026-11-28.

### Question

A list, tree, table or log with a million rows cannot be sent whole every
frame. binding-core windowed these four kinds itself, in fixed leaf
slots with their own cursor, scroll and request code, so a Rust app had
no windowing and py/node windowing behaved differently from the Rust
widgets. Where does windowing live?

### Decision

**In the widgets.** `ListView`, `TreeView`, `DataTable` and
`TextDisplay` take `items_window: Option<ItemsWindow>` (`start`,
`total`) beside a slice of rows. The widget lays out and paints a
viewport-sized band, sizes its scrollbar from `total`, moves its cursor
and scroll by absolute index, and paints placeholders for rows it does
not have. After an input that reaches unloaded rows it reports
`UiEvent::RowsRequested { id, start, count }` through the defaulted
`Interactive::data_requested` hook, which the Rust runtime and the
binding-core engine both ask after every input a widget handled.
`behaviour::row_window` holds `ItemsWindow`, the band arithmetic,
`HostLatch` and `RowsRequestLatch`, which asks for a range once. A widget
asks only after input, never at paint time, so the app sends the first
viewport's rows itself. With windowing in the widgets, binding-core's
fixed leaf slots and their per-kind state are deleted and every leaf is
the generic one (D-033).

### Why

- Windowing is behaviour, and under D-021 a widget's behaviour lives in
  its `Interactive` impl; one implementation means Rust, Python and Node
  page through a large collection identically.
- Asking from input rather than from paint keeps paint free of side
  effects and keeps a resize from flooding the app with requests.

---

## D-038 — A Rust app layer in the same shape as the Python and Node ones (issue #3106)

**Status:** Decided and shipped 2026-11-28.

**Date:** 2026-11-28.

### Question

Python and Node apps describe a view as a tree of `Column`/`Row` nodes
with callbacks, rebuilt from the app's state each frame. A Rust app
implemented `AppLogic` and laid out rects by hand, so the README showed
three different programs for one counter. Should Rust get the same
shape, and how does it attach handlers when a widget is plain,
serialisable data that holds no closure?

### Decision

**Yes, as model-view-update.** `quadraui::app` has a `View` trait:
`view(&self) -> Node<Msg>` builds the tree with `column`/`row` and the
leaf constructors (`text`, `button`, `list`, `form` with `text_field`,
`status_bar`, and `widget` for any type implementing `Leaf`), and
`update(&mut self, Msg) -> Command` applies a message. A node maps its
events to a `Msg` value instead of holding a callback, as in Elm and
iced. Per-child `size`/`fixed`/`content`/`weight`/`percent`/`min`/`max`
and per-container `gap`/`padding`/`justify`/`align` match the bindings'
options. `run_tui(app)` and `run_native(app)` run it; `Run<V>` adapts a
`View` to `AppLogic`, so test drivers and embedding hosts take it
unchanged. The tree is laid out through the same core stack solver the
bindings use (`NaturalSize::stacked`), and focus, Tab order and the quit
keys follow the same rules in all three languages.

### Why

- One counter, one shape, three languages: the README and the parity
  apps show the same program, and a reader moving between languages
  learns the framework once.
- Messages keep widgets as plain data: the closures live in the app's
  `update`, not in any descriptor.
- `AppLogic` stays for apps that need their own layout or hit-testing;
  `View` is a layer over it, not a replacement.

## D-039 — Switching keymaps: `:set keymap=`, two command ids, no default TUI chord (issue #3580)

**Status:** Decided; the ex form and command ids shipped 2026-12-20 in
`quadraui-editor`. The status-bar indicator, the persisted startup
keymap and the app-layer routing shipped 2026-12-20 in `quadraui`'s
`app::EditorWidget`. The user mapping table is a separate follow-up.

**Date:** 2026-12-20.

### Question

Apps that offer both a vim keymap and a default one (vimcode, quadpad,
quadracalc) each switched in their own way, usually through one chord.
What is the shared spelling, and which route works on every backend?

### Decision

- **Command ids.** `keymap.toggle` (no argument) flips between `vim` and
  the app's default keymap. `keymap.set <name>` selects a keymap by name:
  `vim`, or the app-defined default (`vscode`, `excel`, …). `keymap.set`
  with no argument asks the host to report the current keymap. Apps put
  both in the command palette and a View or Settings menu item.
  `quadraui_editor::keymap::KeymapCommand` parses and resolves them; the
  host builds the target `Box<dyn Keymap>` and calls `Editor::set_keymap`.
- **Ex form.** `:set keymap=<name>` (alias `km`), toggle as `:set keymap!`
  or `:set invkeymap`, query as `:set keymap?` or a bare `:set keymap`.
  `quadraui-editor`'s `:set` built-in turns each into an
  `Effect::HostCommand` carrying the command id above, so the ex form and
  the palette reach the same code. `keymap=` (empty) and `nokeymap` are
  `E474`.
- **Persisted startup keymap.** Settings key `editor.keymap`
  (`KEYMAP_SETTING_KEY`), value a keymap name. quadraui never writes the
  setting: a runtime switch changes only the running editor, and each app
  decides whether to save it (vimcode and quadpad do).
  `EditorWidget::new_with_startup_keymap` applies the resolved value
  once at launch (`vim`, or VS Code keys for anything else); an app with
  another default keymap resolves the setting itself.
- **Host routing.** The host passes every `Effect::HostCommand` that
  `EditorWidget::update` returns, plus everything
  `EditorWidget::take_host_commands` drains, to
  `EditorWidget::apply_keymap_command`. That method switches between
  `vim` and `vscode`, and answers a query by setting the widget's
  message to `keymap=<name>`. `examples/common/editor_widget.rs` is the
  reference integration.
- **Status-bar indicator.** A status bar shows the active keymap's name
  in brackets, followed for a modal keymap by its mode between dashes:
  `[vim] -- Insert --`, `[vscode]`. `EditorWidget::keymap_indicator`
  returns that segment, so a switch from any route is visible at once.
- **Mode letters** for user key mappings: `n` normal, `i` insert, `v`
  visual, `c` command line, and `a` for any keymap, so a mapping such as
  `a <A-m> :set keymap!` also works from the default keymap.
- **Default chord.** None on TUI. Any other default chord is an ordinary
  mapping the user can unmap or replace, never the only route.

### Why

- On a terminal, Alt+m arrives as `Esc` then `m`, told apart only by
  timing. In vim, `Esc` followed quickly by `m` (set a mark) is a normal
  sequence, and SSH batching can merge the two into a spurious Alt+m that
  flips the keymap. No default TUI binding may begin with `Esc`; the `:`
  form is the reliable route there.
- macOS Option composes characters (Option+M is `µ` on a US layout), and
  Windows reports AltGr as Ctrl+Alt, so neither Option- nor Ctrl+Alt-based
  defaults are portable. Excel-style apps must also avoid F4, F9 and F12.
- Routing the ex form through the command ids keeps one implementation:
  the keymap a view uses belongs to the host, not to the ex layer, which
  only sees a `Document`.

## D-040 — The container decision, Phase 0: a variant ratchet, not a rule yet (issue #4105)

**Status:** Decided for Phase 0 only — the ratchet, the review-gate text
and this record. The general rule for when a host widget should gain a
child-kind variant versus host an existing widget outright is still open;
later phases of the epic this issue tracks resolve it.

**Date:** 2026-12-31.

### Question

`ToolbarButton`, `FieldKind`, `SectionBody` and `SidebarBody` each grew a
one-off child-kind variant (and, for `Toolbar`, a re-wrapped child-event
family — `ToolbarEvent::Combo*` duplicating `ComboBox`'s own events)
rather than hosting the existing widget through its `Primitive`/
`Interactive` impl. Nothing made the next one-off variant mechanically
harder to add than composing the widget that already exists. What is the
smallest change that makes that cost visible before a fifth variant lands?

### Decision

- **A source-guard ratchet**, in the style of `backend_method_ratchet.rs`:
  `quadraui/tests/source_guards/container_variant_ratchet.rs` parses the
  real enum declarations and pins the exact variant set of
  `ToolbarButton`, `FieldKind`, `SectionBody`, `SidebarBody`, and the
  `ToolbarEvent::Combo*` re-wrapped family, the same way the `Backend`
  ratchet pins its platform-method set. A PR that adds, renames or
  removes a variant fails the suite; raising the pinned baseline is still
  possible, but it is now a deliberate line in the diff, not a silent
  `+1` buried in a larger change.
- **A CLAUDE.md review-gate bullet**, alongside the existing `Backend`
  and widget-duplication bullets: a diff that adds a child-kind variant
  to one of the four enums above, or a re-wrapped child-event variant to
  a host's event enum, instead of hosting the existing widget, is an
  unconditional `request-changes` unless the linked issue carries an
  operator-approved exemption line. `CLAUDE.md` is coordinator-owned, so
  this bullet (and the `needs-design` labelling rule below) is text the
  coordinator applies to it directly rather than a worker diff — this
  record is the specification for that edit, not the edit itself.
- **An issue-template "Mechanism check" section**
  (`.github/ISSUE_TEMPLATE/widget_feature.md`): a widget-feature issue
  must name the closest existing primitive/painter/controller/layout
  helper it was checked against and what general alternative to a new
  variant was considered. Left empty, the issue keeps `coord:no-autoqueue`
  until it's filled in.
- **A `needs-design` label**: an issue touching `primitive.rs`,
  `interactive.rs`, `popup.rs`, `frame_tree.rs` or anything under
  `layout/` is not queued for dispatch until a decision entry here covers
  the change it proposes (CLAUDE.md "Development workflow").
- **This record replaces** `docs/UI_CRATE_DESIGN.md`'s "Not a
  general-purpose GUI framework" non-goal with a precise statement of
  what that means for layout specifically: `quadraui::layout` resolves
  flex and grid box layout only, with no cross-widget baseline alignment
  and no general constraint-based layout solver. `ROADMAP.md`'s 1.0-bar
  table is corrected to stop calling `quadraui::layout` a Cargo feature —
  it is an ordinary `pub mod`, unconditionally compiled, with no
  `layout` entry in `[features]`.

### Why

- A count-and-diff ratchet (exact expected variant set, not just a
  number) catches a rename as loudly as an addition, the same reasoning
  `backend_method_ratchet.rs`'s `BACKEND_PLATFORM_METHODS` diff already
  uses — a silent rename could otherwise slip past a test that only
  checked `len()`.
- Pinning the `Combo*` family separately from `ToolbarEvent`'s full
  variant list means a sixth `Combo*` arm trips a ratchet named after the
  specific smell (re-wrapping one child's events) even though the
  whole-enum ratchet next to it would also catch it — the failure message
  should point at the right fix (compose `ComboBox` and read its own
  events) rather than just "this enum grew by one".
- Phase 0 deliberately stops short of a rule for *when* a variant is
  still correct (e.g. `SectionBody::Custom`'s escape hatch, or a kind
  that has no existing primitive to compose) — that needs the worked
  examples a later phase collects, not a guess made pinning the first
  ratchet.

## D-041 — The container model, runtime recursion, popup content and adapt policy (epic #4114)

**Status:** Decided. Covers the design `needs-design` (D-040) gates for
issues #4120, #4121, #4122 (runtime recursion), #4107 (live popup
content) and #4109 (adaptation). Each of those issues implements one
slice of this record; none of them re-opens the questions settled here.

**Date:** 2026-12-31.

### Question

D-040 pinned the symptom (one-off child-kind variants) but left the cure
open: what is the general container that `ToolbarButton`, `FieldKind`,
`SectionBody` and `SidebarBody` should have composed instead, how does
the runtime route events through an arbitrarily nested tree of such
containers, how does a popup's content join that tree instead of staying
owner-only, and how does a container answer "not enough room" without
every composite inventing its own overflow menu?

### Decision

1. **The model.** `Container` (laid out along `Flow::Row`/`Flow::Column`/
   `Flow::Grid`; chrome `None`/`Fill`/`Frame`/`Group`, per D-040's
   Phase 0 work) is a widget that holds any `DynWidget` to any depth — a
   container of containers is an ordinary case, not a special one.
   `DynWidget::children()` is the one way a widget exposes children to a
   generic caller; it is defaulted to empty, so adding it is not a
   breaking change per `docs/PRIMITIVE_RULES.md` rule 8, and every
   widget that actually has children (starting with `Container`)
   overrides it.
2. **Runtime recursion.** The runtime expands `children()` recursively
   when it builds a frame's routing structure, so each descendant —
   however deeply nested — becomes an ordinary `FrameTreeNode` with
   its own id, rect and state slot; `FrameTree` gains an internal parent
   index to support this. `FrameTree::hit` answers the *deepest*
   node under a point. An event the deepest node's `Interactive::handle`
   ignores bubbles outward to each ancestor container in turn, then to
   the app — generalising the innermost-clickable-container rule that
   already produces `UiEvent::ContainerClicked` so it applies at any
   depth, not just one container level. A child's own event is reported
   as its own `UiEvent` under its own id; the runtime never re-wraps it
   in a parent-specific event (no `ToolbarEvent::Combo*`-style
   duplication for a nested container — that shape is exactly what
   D-040 rejects). Focus stops, the a11y tree, the painted hit record
   (`primitive::painted_hit`) and mouse capture all walk the same
   expanded tree; none of them gets its own parallel traversal. A caller
   using the flat `FrameTree::push` entry point (no nested
   `children()`) sees no behaviour change — recursion is additive over
   the existing flat case.
3. **Live popup content.** `PopupRouting` gains a `content` field
   (`PopupRouting::Content`, default `Owner`) naming who the popup's
   content belongs to. A popup opened with content other than `Owner`
   roots a subtree with its own focus scope, reachable from the main
   frame tree the same way any other nested container is, rather than
   being painted and routed as an opaque owner-drawn surface. The owner
   still receives `RoutedEvent::PopupDismissed` when the popup
   closes, regardless of which routing is in effect — this field changes
   *where the content's events go while open*, not who learns the popup
   closed.
4. **Adaptation.** A container that cannot fit all of its children at
   their natural size degrades instead of overflowing silently or
   panicking: `LayoutCtx` gains a `density` the host can set (e.g.
   "compact" for a narrow TUI pane), each child can carry a layout
   priority so the container sheds the lowest-priority child first, and
   an `Overflow::Menu` policy collapses shed children into a popup menu
   rather than dropping them. The container's `layout()` reports what it
   did through an `AdaptReport` (with a `floor_reached` flag for "even
   the floor size doesn't fit") so a host can react — e.g. show a
   scrollbar — instead of the container silently clipping. A container
   with `Overflow::Menu` active exposes `menu_projection()`: the
   read-only view of "what's currently in the overflow menu" that the
   popup content from decision 3 renders, so the overflow menu is an
   ordinary popup-content subtree, not a second paint path.
5. **Limits.** This record does not add baseline alignment across
   widgets, animation, or a general constraint-based layout solver —
   D-040 already drew that boundary for `quadraui::layout`, and nothing
   here reopens it. The existing composites built as presets over this
   model — `Toolbar`, `Form`, `StatusBar` — are not rebased onto
   `Container` by this epic; they keep their current shape until a
   separate issue migrates each one.
6. **Alternatives rejected.**
   - A container whose `Interactive::handle` forwards events to its
     children by hand, the way `compose::Ribbon` already does: rejected
     because every composite that does this reimplements hover, focus
     and popup routing inside itself instead of once in the runtime —
     exactly the duplication *The widget contract* and this file's
     review gate forbid.
   - A `ToolbarButton::Widget(Box<dyn DynWidget>)` variant, hosting an
     arbitrary child widget as one more enum arm: rejected because
     `ToolbarButton` derives `PartialEq`, `Serialize` and `JsonSchema`,
     none of which `Box<dyn DynWidget>` can support, and because it is
     exactly the one-off child-kind variant shape D-040 pins against.

### Why

- Expanding `children()` in the runtime (rather than leaving each
  composite to route its own children) is the one-implementation
  version of recursion: hit-testing, focus, the a11y tree and the
  painted record all already walk `FrameTree`, so teaching `FrameTree`
  to expand children once means every one of those consumers gets nested
  containers for free instead of needing its own nested-aware rewrite.
- Bubbling an unhandled event outward (rather than requiring a container
  to pre-declare which events it wants) keeps a leaf widget's
  `Interactive::handle` unaware of how deeply it is nested — the same
  property flat `FrameTree::push` already has for one level, generalised
  instead of replaced.
- Popup content defaulting to `Owner` means every existing popup caller
  keeps today's behaviour with no change; `Content` is opt-in for the
  callers in #4107 that specifically need live, routable content instead
  of an owner-rendered surface.
- `menu_projection()` reusing the popup-content subtree from decision 3
  (rather than a bespoke overflow-menu paint path) is the same
  "build from its parts" rule this file's north star states: an overflow
  menu is a popup whose content happens to be the shed children, not a
  new primitive.
