//! Beekeeper-Studio-shaped SQL client demo: proves quadraui can convincingly
//! mimic a polished Electron-style SQL client's look and feel on every
//! backend, and doubles as real, end-to-end usage of primitives that
//! previously had no example beyond the gallery tour: [`ComboBox`],
//! [`RadioGroup`], [`NumberInput`], [`ScrollView`], [`CommandCenter`],
//! [`Completions`], and [`Split`] (the primitive the shape "resizable
//! editor over results" actually calls for), plus [`Toolbar`]'s own
//! overflow/active-button machinery (see "Toolbar row" below).
//!
//! `DropZone`/`DropOverlay` (in-app tab-drag-reorder geometry, unrelated
//! to OS file drops) are **not** instantiated here — see "Tab
//! drag-to-reorder" below for why not, and for the real primitive fix
//! this showcase found and made instead.
//!
//! # Layout
//!
//! Built on [`ShellApp`] + [`ShellConfig`], the same chrome recipe
//! `full_chrome_demo.rs` and `workspace_demo.rs` use:
//!
//! - **Title bar**: a [`CommandCenter`] strip — back/forward nav plus a
//!   clickable search box that opens the same Ctrl+K overlay as the
//!   keyboard shortcut (see "Ctrl+K" below for why this is [`Palette`],
//!   not `CommandCenter`, for the overlay itself).
//! - **Sidebar**: a [`Sidebar`] (not a raw [`TreeView`] — see
//!   `docs/AGENT_REFERENCE.md`'s "extend, don't fork") with the
//!   active-connection [`ComboBox`] as a header strip above one tree
//!   section of connections → schema → tables — matching where the
//!   reference app actually puts its connection selector, not crammed
//!   into the toolbar row alongside Run/Save.
//! - **Main content**: a [`Workspace`] tab strip across the top, a
//!   [`Toolbar`] below it, then a vertical [`Split`] with a SQL
//!   [`TextInput`] editor (plus an anchored [`Completions`] popup) on top
//!   and a second, horizontal `Split` on the bottom pairing a
//!   [`DataTable`] of mock results with a host-painted,
//!   [`ScrollView`]-scrolled column-info panel.
//! - **Status bar**: connection, row count, elapsed ms, cursor position.
//!
//! ## Toolbar row
//!
//! One [`Toolbar`] owns the whole row — Save, Run, Auto-run and Format
//! (matching the reference's deliberately plain "outlined Save + solid
//! near-white Run" strip, plus a toggled Auto-run [`ToolbarButton::Action`]
//! rather than a separate [`Checkbox`] beside the bar) pack into one
//! [`ToolbarButton::Group`] — the primitive's own bordered cluster — and a
//! [`ToolbarButton::Separator`] marks the boundary before New Connection,
//! the row's one item outside that group. [`Toolbar::overflow`] is
//! [`ToolbarOverflow::Menu`]: at a width too narrow for both top-level
//! items, the lower-[`ToolbarOverflowPriorities`] one folds into a
//! trailing `»` affordance (opened as a [`ContextMenu`] via
//! [`Backend::show_context_menu`]) instead of clipping mid-label or
//! sitting under a fixed-width sibling control. The connection combo
//! paints in the sidebar header instead (see "Sidebar" above), so this
//! row only ever lays out the toolbar's own buttons.
//! # Ctrl+K: `Palette`, not `CommandCenter`
//!
//! `CommandCenter` (see its own module doc) is a persistent menu-bar
//! strip, not a popup — there is no overlay variant of it. The actual
//! "go to anywhere" overlay this shape wants is [`Palette`], a full
//! `Primitive`/`Interactive` widget in this crate (not gallery-only). The
//! command-center's search box and the Ctrl+K shortcut both open the same
//! `Palette` instance.
//!
//! # Tab drag-to-reorder
//!
//! Dragging a query tab to a new position in the strip now actually
//! reorders it — `TabBar` (the query-tab
//! strip's own child widget) already tracks a press-drag-release gesture
//! internally and emits `TabBarEvent::TabReordered` on release, but
//! `Workspace::map_tab_event` used to drop that event on the floor (its
//! match fell through every unnamed `TabBarEvent` variant to
//! `Handled::Consumed`); it now forwards it as
//! [`WorkspaceEvent::Reordered`], which [`Workspace::apply`] already knew
//! how to carry out (`Workspace::reorder`) — see
//! `quadraui/src/compose/workspace.rs`'s `map_tab_event`, fixed as part
//! of this showcase's own gap-finding, not something this app's code
//! does. This app needed no changes at all for the mechanics: its
//! existing generic `self.workspace.apply(intent)` in the `UiEvent::
//! Workspace` arm already applies whatever intent a routed event carries.
//!
//! `DropZone`/`DropOverlay` — in-app tab-drag-reorder preview geometry,
//! unrelated to OS file drops (see "Dropping a `.sql` file" below for
//! those) — are still **not** instantiated here, deliberately: `TabBar`
//! exposes its own live drag state for exactly this
//! (`TabBarState::dragging_tab`/`drag_target`, "for a host that wants to
//! paint a drag-in-progress affordance of its own"), and a host *can*
//! read it from outside the widget's own paint call via
//! `quadraui::with_widget_states` (the public, by-id store the runtime
//! itself paints from). But `drag_target`'s index means "the tab
//! currently under the pointer" — a direct swap-target, matching
//! `Workspace::reorder`'s own "lands at this index" semantics exactly —
//! while `DropZoneKind::TabReorder`'s index means "insert in the gap
//! before this position," the different convention `compose::TabGroup`'s
//! cross-pane drag needs. Mapping one onto the other is an off-by-one
//! translation that would show the insertion bar on the wrong side of
//! the target tab roughly as often as the right one, which is worse than
//! no preview. A real fix is a purpose-built indicator (or a `TabBar`
//! paint option) reading `drag_target` directly, not `DropZone`/
//! `DropOverlay` — scoped as its own follow-up rather than guessed at
//! here.
//!
//! # Dropping a `.sql` file
//!
//! Loading a dropped `.sql` file onto the active query tab is wired on
//! [`UiEvent::FilesDropped`] instead, the mechanism this codebase
//! actually uses for OS drag-and-drop (see `src/event.rs`'s own doc on
//! that variant) — unrelated to the in-app tab reordering above.
//!
//! # Schema diff and ER diagram tabs
//!
//! Two non-query [`Workspace`] tab kinds, selected by the active tab's
//! id prefix ([`TabKind`]) rather than tracked as separate app state —
//! both toolbar-less, full-body panes (the toolbar hides for either,
//! same as the Electron reference's `workspace.ts` hiding its own
//! `toolbarHost` off `isQuery`):
//!
//! - **Schema diff** (`DbClientApp::open_schema_diff_tab`): a
//!   [`quadraui::primitives::diff_view::DiffView`] comparing one
//!   table's column list between the two mock [`CONNECTIONS`], titled
//!   "Diff: `<table>`". Reached by right-clicking a table row in the
//!   sidebar ("Compare schema...", native-only — see that handler's own
//!   doc) and by the Ctrl+K palette's "Compare schema...", which always
//!   targets the *active query tab's* table ([`DbClientApp::active_table`]),
//!   never a hardcoded one.
//! - **ER diagram** (`DbClientApp::open_er_diagram_tab`): a singleton
//!   tab rendering the static [`ER_TABLES`]/[`ER_EDGES`] mock as a
//!   [`quadraui::primitives::canvas::Canvas`] of boxes and FK curves,
//!   reached only from the Ctrl+K palette's "Open ER diagram". `Canvas`
//!   carries no pan/zoom transform of its own — this app owns one
//!   (`DbClientApp::er_zoom`/`er_pan_x`/`er_pan_y`), applied to every
//!   `DrawOp` coordinate through `DbClientApp::er_to_local` and driven
//!   by drag (pan) and scroll-wheel (zoom, anchored at the cursor) on
//!   the canvas, plus a "Reset view" affordance in the band above it.
//!
//! # Deliberate simplifications
//!
//! - Query execution, "Format SQL", and completion candidates are all
//!   mocked against a small static schema — there is no real SQL engine
//!   or parser here, by design (this is a UI showcase).
//! - The status bar's "Ln/Col" readout is derived from the last edit this
//!   app observed (`TextInputAction::Changed` carries only the new text,
//!   not a live caret position), not the editor's true live caret —
//!   `TextInput`'s caret is interaction state owned by its own
//!   `Interactive::State` and is not surfaced to a host outside painting.
//! - "Connect" on the New Connection dialog adds a connection built from
//!   every field it collected (name, type, host, port, user, SSL — see
//!   `connect_new_connection`) to the connection list the sidebar
//!   header's `ComboBox` and title bar draw from; no real network
//!   connection is attempted, and the sidebar's connection tree stays
//!   the two mocked
//!   entries in `CONNECTIONS` (it has no schema/tables to show for one
//!   the dialog invented).
//!
//! # AI assistant panel
//!
//! A second [`quadraui::compose::app_shell::PanelDefinition`]
//! (`AI_PANEL_ID`, "A" activity-bar icon — no bundled codicon reads as
//! "sparkle"/AI, so this stays on the same plain-ASCII-fallback
//! convention every panel icon already widens to) swaps the sidebar
//! between the connection explorer and a [`quadraui::compose::chat::Chat`]-based
//! AI panel, matching the Electron reference's scripted assistant
//! (`mock/ai-chat.ts`) — same trigger keywords ("slow"/"index"/"perf"/
//! "speed", "join", "schema"/"table"/"column"), same canned markdown
//! replies rendered through real markdown (`Chat::push_turn_markdown`:
//! bold, bullets, inline code, not raw `**source**` text), same
//! simulated thinking delay.
//!
//! Each reply's suggested-query chips are real, standalone
//! [`quadraui::Button`]s stacked below the `Chat` widget
//! (`DbClientApp::draw_ai_panel`), not clickable spans inside `Chat`'s
//! markdown — `Chat`'s transcript rendering has no per-span click
//! capability, so this follows the same "compose a real widget instead"
//! rule the New Connection dialog already follows for its own fields.
//! Clicking a chip inserts its full SQL ([`AiChip::sql`], always the
//! exact statement, never parsed out of display text — the real bug the
//! Electron reference found and fixed for this same feature) into the
//! active query tab, or opens a fresh one when the active tab isn't a
//! query tab; either way a [`quadraui::primitives::toast::Toast`]
//! confirms which happened. Hovering a chip shows a
//! [`quadraui::primitives::rich_text_popup::RichTextPopup`] with its full
//! detail after a short delay — that primitive has no built-in
//! hover-trigger timing of its own (confirmed against its module doc:
//! this is expected app-level glue, not a gap), so `DbClientApp::tick`
//! hand-rolls the delay-then-show / leave-then-dismiss countdown, the
//! same tick-driven pattern `chat_demo.rs`'s "thinking" spinner uses.
//!
//! # Toast notifications
//!
//! [`quadraui::compose::toast_stack`]'s `ToastOverlay` shows ephemeral,
//! auto-dismissing confirmations for the two AI-chip behaviors above and
//! for a successful "Connect" — the latter is new: `last_event` is set
//! on nearly every action in this file but was never actually painted
//! anywhere (no status-bar segment or other chrome reads it), so a real
//! toast is a visible upgrade for the one action whose Electron
//! counterpart already shows one (`toast(\`Connected: ${label}\`,
//! "success")`). `Toast` ticks its own lifetime down in
//! `DbClientApp::tick` — the primitive's own module doc: the app owns
//! show/auto-dismiss timing, not the primitive.
//!
//! # Connections grid
//!
//! A small icon-button pair ("List"/"Grid") above the Explorer panel's
//! tree switches it for a [`quadraui::primitives::icon_grid::IconGrid`]
//! card-grid of the same two mock [`CONNECTIONS`] — matching the
//! Electron reference's own `sidebar.ts` list/grid toggle
//! ([`SidebarViewMode`]). Each card's icon/name/type/stat-line content
//! folds into `IconGrid`'s one real label field, which wraps to at most
//! two lines on a pixel backend but caps at a single truncated line on
//! TUI (`IconGrid::paint_cells`'s own "TUI story") — see
//! [`DbClientApp::connections_grid_items`]'s own doc for why that's a
//! real primitive constraint this file works within rather than around.
//! Clicking a card does what clicking the connection in the tree does:
//! selects it and expands its tables
//! ([`DbClientApp::select_connection_from_grid`]).
//!
//! # Multi-statement query tab
//!
//! Reached from Ctrl+K's "New Query (multi-statement)" (always opens a
//! *new* tab, matching the Electron reference's own `openMultiQueryTab`):
//! a read-only SQL header strip over 2-3 independently-resizable
//! result-set panes, each a non-interactive
//! [`quadraui::primitives::multi_section_view::MultiSectionView`] header
//! (`SectionBody::Custom`, painting into the real `body_bounds` that
//! view's own layout resolves — not a hand-rolled label bar) over a real
//! [`DataTable`], all stacked in one
//! [`quadraui::primitives::split_tree::SplitTree`] whose dividers drag
//! the same raw, unrouted way the ER diagram's pan/zoom already does
//! (see [`DbClientApp::build_multiquery_tree`]'s own doc). Toolbar-less,
//! same convention as the schema-diff/ER-diagram tabs.
//!
//! # Performance tab
//!
//! A singleton tab (Ctrl+K's "Open Performance tab") showing a
//! [`quadraui::primitives::chart::Chart`] (`ChartKind::Bar`) of mock
//! query-timing history, plus a "Run benchmark" button that shows a
//! real [`quadraui::primitives::spinner::Spinner`] during a brief
//! simulated run (the same tick-driven delay pattern as the AI panel's
//! reply) before appending a new bar — see
//! [`DbClientApp::build_perf_chart`]'s own doc for how per-bar run-id
//! labels come from `Chart::x_range` alone, `Chart` having no per-bar
//! custom-label field of its own.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use quadraui::compose::app_shell::{PanelDefinition, ShellEvent, ShellLayout};
use quadraui::compose::bottom_panel::{
    BackendWidget, BottomPanelConfig, BottomPanelEvent, BottomPanelTab,
};
use quadraui::compose::form_dialog::FormDialog;
use quadraui::primitives::canvas::CanvasFontRole;
use quadraui::primitives::form::{FieldKind, Form, FormEvent, FormField};
use quadraui::task::{self, TaskHandle};
use quadraui::with_scoped_style;
use quadraui::{
    dispatch_mouse_drag, Chart, ChartKind, DragState, DragTarget, IconGrid, IconGridEvent,
    IconGridItem, MsvAxis, MultiSectionView, ScrollMode, Section, SectionBody, SectionHeader,
    SectionSize, Series, Spinner, SplitTree,
};
use quadraui::{AppMenu, AppMenuEvent, AppMenuState, Handled, MenuDef, ResolvedMenuStyle, Switch};
use quadraui::{
    Backend, ButtonSpec, ButtonVariant, Canvas, Chat, ChatEvent, ChatRole, Color, Column,
    ColumnAlign, ColumnWidth, ComboBox, CommandCenter, CommandCenterTarget, CompletionItem,
    CompletionKind, Completions, ContextMenu, ContextMenuItem, DataRow, DataTable, DataTableEvent,
    Decoration, Dialog, DialogButton, DialogContentSlot, DialogInput, DiffEditability, DiffHunk,
    DiffMode, DiffPane, DiffRow, DiffRowKind, DiffView, DrawOp, DrawsPrimitives, FolderPicker,
    FontRole, FrameTree, Icon, Key, ListViewEvent, Modifiers, MouseButton, NamedKey,
    NavigationMode, NumberInput, Palette, PaletteEvent, PaletteItem, PathPickerAction, Point,
    PopupPlacement, ProgressBar, Reaction, Rect, RichTextPopup, ScrollView, ScrollViewEvent,
    Select, SelectionMode, ShellApp, ShellConfig, ShellContext, Sidebar, SidebarAction,
    SidebarSectionDef, Split, SplitDirection, StatusBar, StatusBarSegment, Style, StyleOverride,
    StyledSpan, StyledText, Terminal, TerminalCell, TextDisplay, TextDisplayLine, Theme, Toast,
    ToastCorner, ToastOverlay, ToastSeverity, Toolbar, ToolbarButton, ToolbarEvent,
    ToolbarItemKind, ToolbarOverflow, ToolbarOverflowPriorities, TreePath, TreeRow, UiEvent,
    WidgetId, Workspace, WorkspaceDoc, WorkspaceEvent, PALETTE_CHROME_ROWS,
};
use quadraui::{RadioGroup, RadioOption};

/// `Style`'s chrome-metric `token`, floored at the chrome line height on
/// a pixel backend (never shrunk below it) or the plain chrome line
/// height on TUI's fixed cell grid, where every `Style` chrome metric is
/// a documented no-op. Mirrors `quadraui-gallery`'s own per-file copy of
/// this carve (e.g. `demos/breadcrumbs.rs`'s `chrome_strip_height`) —
/// without it, `tabs_h`/`toolbar_h` were hardcoded to one bare line
/// height with zero room for padding, which is why the tab strip and
/// toolbar read as cramped, unpadded text.
fn chrome_strip_height(backend: &dyn Backend, token: impl Fn(&Style) -> f32) -> f32 {
    let lh = backend.chrome_line_height();
    if lh <= 1.0 {
        backend.snap_height(lh)
    } else {
        backend.snap_height(lh.max(token(&backend.style())))
    }
}

/// Paints a single hairline seam `width` wide at `(x, y)` in `color` and
/// returns the height it actually painted — the one shared
/// implementation behind every divider in this file (tab/toolbar seam,
/// sidebar-combo seam, the editor's own focus hairline below), rather
/// than each call site re-deriving the same pixel-only carve. Returns
/// `0.0` and paints nothing on TUI's fixed cell grid
/// (`chrome_line_height() <= 1.0`), where a whole extra row is too
/// costly for a 1px hint — callers that fold the return value into
/// their own layout math (the tab/toolbar seam, the sidebar-combo seam)
/// get the same "shrinks to nothing on TUI" behaviour for free. Reuses
/// `StatusBar`'s own cell painter for the fill (its first segment
/// washes its whole given rect before drawing anything else — see
/// `primitives/status_bar.rs`), the same trick `Self::draw_modal_backdrop`
/// already reaches for, rather than a dedicated `CellSurface` call this
/// crate has no bare-hairline primitive for.
fn draw_divider_row(
    backend: &mut dyn Backend,
    id: &str,
    x: f32,
    y: f32,
    width: f32,
    color: Color,
) -> f32 {
    if backend.chrome_line_height() <= 1.0 || width <= 0.0 {
        return 0.0;
    }
    let h = backend.snap_height(1.0);
    if h <= 0.0 {
        return 0.0;
    }
    let bar = StatusBar {
        id: WidgetId::new(id),
        left_segments: vec![StatusBarSegment {
            text: String::new(),
            fg: color,
            bg: color,
            bold: false,
            action_id: None,
        }],
        right_segments: vec![],
    };
    backend.draw_dyn(Rect::new(x, y, width, h), &bar, &());
    h
}

/// Which pane currently owns keyboard focus. Drives `has_focus` on the
/// editor and the results table so at most one of them ever paints its
/// focused/selected styling at a time — previously both were hardcoded
/// `true` unconditionally, which is why every panel painted its focus
/// ring regardless of where the user's attention actually was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Editor,
    Table,
}

/// What kind of content the currently active [`Workspace`] tab shows.
/// Derived from the active tab's id prefix (`"diff:"` /
/// [`ER_DIAGRAM_TAB_ID`] / anything else) rather than stored
/// per-tab — every "query" tab in this showcase shares the one
/// `editor`/`results_*` field set already (see the module doc's
/// "Deliberate simplifications"), so a schema-diff or ER-diagram tab
/// needs nothing more than its id to render: [`DbClientApp::build_schema_diff_view`]
/// recomputes the diff from [`columns_for`] and [`DbClientApp::build_er_canvas`]
/// draws from the static [`ER_TABLES`]/[`ER_EDGES`] mock, both pure
/// functions of the id alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabKind {
    Query,
    SchemaDiff,
    ErDiagram,
    /// A `MULTI_QUERY_ID_PREFIX`-prefixed tab — see
    /// [`DbClientApp::open_multiquery_tab`].
    MultiQuery,
    /// The singleton [`PERF_TAB_ID`] tab — see
    /// [`DbClientApp::open_perf_tab`].
    Performance,
}

/// Which view the Explorer panel's connections section shows: the
/// original tree (connection → schema → tables) or a card-grid of the
/// mock connections — toggled by a small icon-button pair "near
/// CONNECTIONS", matching the Electron reference's own `sidebar.ts`
/// list/grid toggle. UI state the app owns the same way `viewMode` is
/// owned by the reference's `Sidebar` class itself, not tracked as part
/// of any connection's own data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarViewMode {
    Tree,
    Grid,
}

/// The neutral seam colour for plain chrome dividers that carry no
/// meaning of their own: the tab/toolbar and sidebar-combo chrome seams,
/// the New Connection dialog backdrop fill, and the editor's focus
/// hairline. Verified against the real Beekeeper Studio theme source
/// (`apps/studio/public/themes/default/style.css` and its token
/// cascade): the reference app's own hairline seams carry no hue either.
const DIVIDER_COLOR: Color = Color::rgb(58, 58, 58);

/// The one real UI accent this app uses, matching the Electron
/// reference's own `tokens.css` exactly: `--color-accent: #0078d4`,
/// labelled there as driving `focusBorder`/`button.background`/`badge`/
/// `progressBar`/`tab active border`. Drives `accent_fg` below — every
/// focus ring, the active-tab top border
/// ([`Theme::tab_active_border_top`]) and any selected-row highlight
/// that reads `theme.accent_fg` — all thin rings/borders against this
/// app's near-black `background`/`surface_bg`, where the contrast is
/// high regardless (`ACCENT_COLOR` against `rgb(9, 9, 9)` measures
/// ~8.1:1). See `accent_bg`'s own doc on [`app_theme`] for why this
/// colour is *not* also used for the Run button's fill.
const ACCENT_COLOR: Color = Color::rgb(0, 120, 212);

/// The toolbar strip's own background — distinctly lighter than
/// [`Theme::surface_bg`] (the `Secondary`-variant Save/Auto-run/Format
/// buttons' resting fill, `#191919`/`rgb(25, 25, 25)` in [`app_theme`])
/// so each button still reads as a clearly separated control, not just
/// a label with a faint outline, at normal viewing contrast.
/// [`crate::Toolbar::bg`]'s own doc calls for exactly this: "slightly
/// lighter than the panel bg so the toolbar reads as foreground
/// chrome." New Conn carries `spec: None` (see `build_toolbar`) and so
/// paints as plain text, not this fill.
const TOOLBAR_BG: Color = Color::rgb(45, 45, 45);

/// This app's palette, corrected against the real Beekeeper Studio theme
/// source rather than sampled off a screenshot (pixel-sampling a
/// screenshot earlier mis-read the status bar/Run button as a teal+gold
/// accent pair; neither colour exists in the reference app's actual
/// token set for those roles). Read every frame by
/// [`DbClientApp::pre_render`] — see that method's doc for why a
/// per-frame `set_theme` call, not a one-time `setup`, is the right
/// hook.
///
/// `accent_bg` is the resting fill for [`crate::ButtonVariant::Primary`]
/// (the single "Run" button in this app, plus the dialog's default
/// "Connect" button) — the real accent blue, same as the reference app's
/// own Run button. `Button`'s painters resolve a `Primary` label through
/// `Theme::button_primary_fg`, which derives a contrast-safe light or
/// dark foreground from `accent_bg`'s own luminance, so this fill no
/// longer needs a manual contrast workaround. `accent_fg` carries the
/// same colour for every focus ring and the active-tab top border.
fn app_theme() -> Theme {
    Theme {
        background: Color::rgb(9, 9, 9),
        surface_bg: Color::rgb(25, 25, 25),
        input_bg: Color::rgb(9, 9, 9),
        // Unset, this falls through to `Theme::default()`'s own
        // `rgb(20, 22, 30)` — the ActivityBar's real paint colour
        // (`activity_bar.rs`'s own `.with_bg(theme.tab_bar_bg)`), which
        // doesn't match this app's `surface_bg`/the Electron reference's
        // single shared `--color-chrome-bg` token (sideBar/activityBar/
        // statusBar/panel/titleBar all one colour there). Matching
        // `surface_bg` here keeps the activity bar the same shade as
        // the sidebar panel it sits beside, same as the reference.
        tab_bar_bg: Color::rgb(25, 25, 25),
        border_fg: DIVIDER_COLOR,
        accent_fg: ACCENT_COLOR,
        accent_bg: ACCENT_COLOR,
        // `CommandCenter`'s search-box chrome strokes `theme.separator`
        // (see `command_center.rs`'s own doc on `SEARCH_BORDER_ALPHA`);
        // left unset, it inherits `Theme::default()`'s faint blue-grey
        // `rgb(60, 62, 72)`, a hue this app never otherwise uses.
        // Pinning it to the same neutral seam tone as every other
        // chrome divider here keeps that box's border consistent with
        // the rest of the app instead of leaking an unrelated default.
        separator: DIVIDER_COLOR,
        ..Theme::default()
    }
}

/// The Settings dialog's own committed/draft state — matches the Electron
/// reference's own `AppSettings` interface field-for-field
/// (`rowLimit`/`autoComplete`/`wordWrap`/`showGutter`/`connectionStringTemplate`).
#[derive(Debug, Clone, PartialEq)]
struct AppSettings {
    row_limit: u32,
    auto_complete: bool,
    word_wrap: bool,
    line_numbers: bool,
    conn_string: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            row_limit: SETTINGS_ROW_LIMIT_OPTIONS[1],
            auto_complete: true,
            word_wrap: false,
            line_numbers: true,
            conn_string: DEFAULT_CONN_STRING_TEMPLATE.into(),
        }
    }
}

// ─── Mock schema ─────────────────────────────────────────────────────────

/// One mocked database connection: a display name, its one schema, and
/// that schema's tables.
struct ConnectionDef {
    name: &'static str,
    /// Display label for the connection's driver — matches the Electron
    /// reference's `mock/connections.ts::connectionTypeLabel`. Both mock
    /// connections are Postgres here, same as the reference.
    conn_type: &'static str,
    schema: &'static str,
    tables: &'static [&'static str],
    /// Whether the connection's grid card shows "SSL" or "No SSL" in its
    /// stat line — see [`DbClientApp::connections_grid_items`].
    ssl: bool,
}

const CONNECTIONS: &[ConnectionDef] = &[
    ConnectionDef {
        name: "Local Postgres",
        conn_type: "Postgres",
        schema: "public",
        tables: &["users", "orders", "products"],
        ssl: false,
    },
    ConnectionDef {
        name: "Analytics (read-only)",
        conn_type: "Postgres",
        schema: "analytics",
        tables: &["events", "sessions"],
        ssl: true,
    },
];

/// Mock column list (`name`, `type`) for a table, shared by the results
/// `DataTable`'s header and the `ScrollView` column-info panel.
fn columns_for(table: &str) -> Vec<(&'static str, &'static str)> {
    match table {
        "users" => vec![
            ("id", "INTEGER PK"),
            ("name", "TEXT"),
            ("email", "TEXT"),
            ("created_at", "TIMESTAMP"),
        ],
        "orders" => vec![
            ("id", "INTEGER PK"),
            ("user_id", "INTEGER FK"),
            ("total_cents", "INTEGER"),
            ("placed_at", "TIMESTAMP"),
        ],
        "products" => vec![
            ("id", "INTEGER PK"),
            ("sku", "TEXT"),
            ("name", "TEXT"),
            ("price_cents", "INTEGER"),
        ],
        "events" => vec![
            ("id", "INTEGER PK"),
            ("name", "TEXT"),
            ("user_id", "INTEGER"),
            ("occurred_at", "TIMESTAMP"),
        ],
        "sessions" => vec![
            ("id", "INTEGER PK"),
            ("user_id", "INTEGER"),
            ("started_at", "TIMESTAMP"),
            ("duration_s", "INTEGER"),
        ],
        _ => vec![],
    }
}

/// Mock row data for a table, shaped to [`columns_for`]'s column list.
fn rows_for(table: &str) -> Vec<Vec<String>> {
    match table {
        "users" => vec![
            vec![
                "1".into(),
                "Ada Lovelace".into(),
                "ada@example.com".into(),
                "2024-01-03".into(),
            ],
            vec![
                "2".into(),
                "Grace Hopper".into(),
                "grace@example.com".into(),
                "2024-01-09".into(),
            ],
            vec![
                "3".into(),
                "Alan Turing".into(),
                "alan@example.com".into(),
                "2024-02-14".into(),
            ],
        ],
        "orders" => vec![
            vec!["101".into(), "1".into(), "4299".into(), "2024-03-01".into()],
            vec!["102".into(), "2".into(), "1500".into(), "2024-03-02".into()],
        ],
        "products" => vec![
            vec![
                "1".into(),
                "SKU-100".into(),
                "Keyboard".into(),
                "7999".into(),
            ],
            vec!["2".into(), "SKU-200".into(), "Mouse".into(), "2999".into()],
        ],
        "events" => vec![
            vec![
                "1".into(),
                "page_view".into(),
                "1".into(),
                "09:00:01".into(),
            ],
            vec!["2".into(), "click".into(), "1".into(), "09:00:04".into()],
        ],
        "sessions" => vec![vec![
            "1".into(),
            "1".into(),
            "08:59:50".into(),
            "612".into(),
        ]],
        _ => vec![],
    }
}

/// The fabricated result [`DbClientApp::mock_query`] builds off the UI
/// thread and [`DbClientApp::run_query`]'s background task delivers back
/// through `quadraui::task` — plain owned data (`Send + Sync`, no
/// borrowed state), so [`DbClientApp::apply_query_result`] on the UI
/// thread is the only place it turns into real `Column`/`DataRow`
/// widgets.
struct QueryResult {
    table: &'static str,
    cols: Vec<(&'static str, &'static str)>,
    rows: Vec<Vec<String>>,
    run_ms: u32,
}

/// Every identifier (table + column names across the whole mock schema,
/// plus a handful of SQL keywords) [`DbClientApp::completion_candidates`]
/// filters against.
/// Concatenated plain text of a [`StyledText`]'s spans — `StyledText`
/// has no `plain_text()` accessor of its own, only `visible_width()`.
fn styled_text_plain(text: &StyledText) -> String {
    text.spans.iter().map(|s| s.text.as_str()).collect()
}

/// Resolves a `~/`-prefixed path against `$HOME` (falling back to the
/// process's current directory when `$HOME` is unset, e.g. in a headless
/// test sandbox) so the export wizard's "Browse..." affordance can root
/// a real [`FolderPicker`] there; any other path is returned unchanged.
fn expand_tilde(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => {
            let home = std::env::var("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            home.join(rest)
        }
        None if path == "~" => std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))),
        None => PathBuf::from(path),
    }
}

fn all_identifiers() -> Vec<(&'static str, CompletionKind)> {
    let mut out = vec![
        ("SELECT", CompletionKind::Keyword),
        ("FROM", CompletionKind::Keyword),
        ("WHERE", CompletionKind::Keyword),
        ("ORDER", CompletionKind::Keyword),
        ("LIMIT", CompletionKind::Keyword),
    ];
    for conn in CONNECTIONS {
        for &table in conn.tables {
            out.push((table, CompletionKind::Struct));
            for (col, _) in columns_for(table) {
                out.push((col, CompletionKind::Field));
            }
        }
    }
    out
}

/// Render `table`'s current column list ([`columns_for`]) as one
/// `"name            TYPE"` line per column — the "left" side of a
/// [`DbClientApp::build_schema_diff_view`] comparison. A fixed-width
/// name column keeps every row's type aligned.
fn schema_ddl(table: &str) -> String {
    columns_for(table)
        .iter()
        .map(|(name, ty)| format!("{name:<16}{ty}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The "right" side of a [`DbClientApp::build_schema_diff_view`]
/// comparison: a synthetic, deterministic transform of `table`'s own
/// column list, matching the Electron reference app's
/// `mock/schema-diff.ts::buildSchemaDiff` shape exactly (one type
/// change, one dropped column, two added columns) so every table in
/// the sidebar renders a real added/removed/changed diff without a
/// second real schema to compare against. Returns the structured
/// column list, not joined text — [`DbClientApp::build_schema_diff_rows`]
/// matches columns by name, not as a generic line diff.
fn schema_columns_modified(table: &str) -> Vec<(String, String)> {
    let cols = columns_for(table);
    if cols.is_empty() {
        return Vec::new();
    }
    let mut right: Vec<(String, String)> = cols
        .iter()
        .map(|(name, ty)| (name.to_string(), ty.to_string()))
        .collect();

    // Change the type of the first non-PK column.
    if let Some(idx) = right.iter().position(|(_, ty)| !ty.contains("PK")) {
        let (name, ty) = right[idx].clone();
        let new_ty = if ty == "TEXT" {
            "VARCHAR(255)".to_string()
        } else if ty == "TIMESTAMP" {
            "TIMESTAMPTZ".to_string()
        } else {
            format!("{ty} NOT NULL")
        };
        right[idx] = (name, new_ty);
    }

    // Drop the last column, then add two new ones.
    right.pop();
    right.push(("updated_at".into(), "TIMESTAMPTZ".into()));
    right.push(("metadata".into(), "JSONB".into()));
    right
}

// ─── Multi-statement query tab mock data ────────────────────────────────

/// One independent result set in a multi-statement query tab — a direct
/// Rust port of the Electron reference's `mock/multi-query.ts::ResultSetDef`.
struct MultiQueryResultSet {
    label: &'static str,
    columns: &'static [&'static str],
    rows: &'static [&'static [&'static str]],
}

/// Matches `mock/multi-query.ts::MULTI_QUERY_SQL` exactly: three
/// statements, as if one "Run" executed them back to back.
const MULTI_QUERY_SQL: &str = "SELECT id, name, email FROM users LIMIT 3;\n\
SELECT id, user_id, total_cents FROM orders LIMIT 2;\n\
SELECT sku, name, price_cents FROM products;";

/// Matches `mock/multi-query.ts::multiQueryResultSets` exactly.
const MULTI_QUERY_RESULT_SETS: &[MultiQueryResultSet] = &[
    MultiQueryResultSet {
        label: "Result Set 1 — users",
        columns: &["id", "name", "email"],
        rows: &[
            &["1", "Ada Lovelace", "ada@example.com"],
            &["2", "Grace Hopper", "grace@example.com"],
            &["3", "Alan Turing", "alan@example.com"],
        ],
    },
    MultiQueryResultSet {
        label: "Result Set 2 — orders",
        columns: &["id", "user_id", "total_cents"],
        rows: &[&["101", "1", "4299"], &["102", "2", "1500"]],
    },
    MultiQueryResultSet {
        label: "Result Set 3 — products",
        columns: &["sku", "name", "price_cents"],
        rows: &[
            &["SKU-100", "Keyboard", "7999"],
            &["SKU-200", "Mouse", "2999"],
        ],
    },
];

// ─── Performance tab mock data ──────────────────────────────────────────

/// One completed benchmark "run" in the Performance tab's bar chart
/// history — a direct Rust port of the Electron reference's
/// `mock/performance.ts::PerfRun` (its `label` field is always `Run
/// {id}`, so it's dropped here; [`DbClientApp::build_perf_chart`] derives
/// the same label from `id` directly).
struct PerfRun {
    /// Monotonic, strictly consecutive within [`DbClientApp::perf_runs`]
    /// at all times (even after the oldest run is evicted past
    /// [`PERF_MAX_RUNS`], the remaining ids stay consecutive) — relied on
    /// by [`DbClientApp::build_perf_chart`] to label every bar with its
    /// real run id via `Chart::x_range` alone.
    id: usize,
    ms: u32,
}

/// Matches `mock/performance.ts::initialRuns` exactly.
const PERF_INITIAL_RUN_MS: &[u32] = &[42, 58, 39, 71, 64, 47, 83, 55];

/// Keeps at most this many runs in [`DbClientApp::perf_runs`], evicting
/// the oldest — matches `mock/performance.ts::appendRun`.
const PERF_MAX_RUNS: usize = 10;

/// Simulated run ticks before [`DbClientApp::finish_perf_run`] delivers
/// the new bar — ~700ms at [`AI_TICK_INTERVAL`], matching the Electron
/// reference's `setTimeout(..., 650)` in `PerformanceView::runBenchmark`.
const PERF_RUN_TICKS: usize = 7;

/// Deterministic-feeling but varied next timing, loosely orbiting the
/// trailing average — a Rust port of `mock/performance.ts::mockNextRunMs`,
/// minus its `Date.now()` jitter term (dropped so a `TuiDriver` test can
/// assert on an exact appended value instead of a wall-clock-dependent
/// one; `history.len()`'s own phase already keeps consecutive calls from
/// landing on a flat line).
fn mock_next_run_ms(history: &[PerfRun]) -> u32 {
    let avg = if history.is_empty() {
        55.0
    } else {
        history.iter().map(|r| r.ms as f64).sum::<f64>() / history.len() as f64
    };
    let jitter = ((history.len() as f64 * 1.37).sin() + 1.0) * 0.5;
    (avg * (0.7 + jitter * 0.6)).round().max(1.0) as u32
}

// ─── ER diagram mock schema ────────────────────────────────────────────

/// One column in the ER diagram's static mock layout — distinct from
/// [`columns_for`]'s `(name, type)` pairs because the diagram also
/// needs the PK/FK flags that drive the key-icon marker and the FK
/// edges between tables, which the SQL-editor mock schema has no use
/// for.
struct ErColumn {
    name: &'static str,
    ty: &'static str,
    pk: bool,
    fk: bool,
}

/// One table box in the ER diagram, in hand-placed design-space
/// coordinates — same "static layout, no algorithm" shape as the
/// Electron reference's `mock/er-diagram.ts`. Design space is an
/// abstract 0..[`ER_DESIGN_WIDTH`] x 0..[`ER_DESIGN_HEIGHT`] canvas;
/// [`DbClientApp::er_effective_scale`] maps it onto whatever rect the
/// real canvas is painted into on the live backend (pixels on
/// GTK/macOS/Win, cells on TUI), so this one layout renders
/// sensibly on every backend without a per-backend copy.
struct ErTable {
    id: &'static str,
    title: &'static str,
    x: f32,
    y: f32,
    width: f32,
    columns: &'static [ErColumn],
}

/// A foreign-key edge between two [`ErTable`]s, named by table id and
/// column name rather than an index — stable against reordering
/// [`ER_TABLES`].
struct ErEdge {
    from_table: &'static str,
    from_col: &'static str,
    to_table: &'static str,
    to_col: &'static str,
}

const ER_HEADER_H: f32 = 28.0;
const ER_ROW_H: f32 = 22.0;
const ER_PADDING_BOTTOM: f32 = 8.0;
/// Design-space width reserved for a column's pk/fk marker, wide enough
/// for the widest one ("🔑 ") — see [`DbClientApp::er_table_ops`]'s own
/// comment on why every column's name starts at the same x regardless
/// of whether it has a marker.
const ER_MARKER_GUTTER: f32 = 20.0;
const ER_MIN_SCALE: f32 = 0.4;
/// Lowest auto-fit scale on a pixel backend (22px design rows stay at or above one text line).
const ER_PIXEL_BASE_SCALE_FLOOR: f32 = 0.7;
const ER_MAX_SCALE: f32 = 2.5;
/// Bounding box of [`ER_TABLES`]'s own hand-placed layout, with a
/// little breathing room — the design-space canvas
/// [`DbClientApp::er_base_scale`] fits to whatever rect the diagram
/// actually paints into.
const ER_DESIGN_WIDTH: f32 = 940.0;
const ER_DESIGN_HEIGHT: f32 = 520.0;
/// Default pan offset (both axes), applied on top of the auto-fit
/// [`DbClientApp::er_base_scale`] — a small margin so the first table's
/// top-left corner doesn't sit flush against the canvas edge. Restored
/// by [`DbClientApp::reset_er_view`]. Deliberately small: TUI's `Rect`
/// reports raw character cells (`Backend::char_width`/`line_height`
/// are a `1.0` sentinel there, unlike GUI's real point metrics), so the
/// canvas pane's own height is often only a couple dozen units — a
/// pan this size still leaves most of that budget for the diagram
/// itself instead of pushing every table below the visible area.
const ER_DEFAULT_PAN: f32 = 4.0;

/// Matches the Electron reference's `mock/er-diagram.ts` table
/// positions, widths and columns exactly (`users`, `orders`,
/// `order_items`, `products`).
const ER_TABLES: &[ErTable] = &[
    ErTable {
        id: "users",
        title: "users",
        x: 40.0,
        y: 40.0,
        width: 190.0,
        columns: &[
            ErColumn {
                name: "id",
                ty: "INTEGER",
                pk: true,
                fk: false,
            },
            ErColumn {
                name: "name",
                ty: "TEXT",
                pk: false,
                fk: false,
            },
            ErColumn {
                name: "email",
                ty: "TEXT",
                pk: false,
                fk: false,
            },
            ErColumn {
                name: "created_at",
                ty: "TIMESTAMP",
                pk: false,
                fk: false,
            },
        ],
    },
    ErTable {
        id: "orders",
        title: "orders",
        x: 360.0,
        y: 40.0,
        width: 200.0,
        columns: &[
            ErColumn {
                name: "id",
                ty: "INTEGER",
                pk: true,
                fk: false,
            },
            ErColumn {
                name: "user_id",
                ty: "INTEGER",
                pk: false,
                fk: true,
            },
            ErColumn {
                name: "total_cents",
                ty: "INTEGER",
                pk: false,
                fk: false,
            },
            ErColumn {
                name: "placed_at",
                ty: "TIMESTAMP",
                pk: false,
                fk: false,
            },
        ],
    },
    ErTable {
        id: "order_items",
        title: "order_items",
        x: 360.0,
        y: 280.0,
        width: 210.0,
        columns: &[
            ErColumn {
                name: "id",
                ty: "INTEGER",
                pk: true,
                fk: false,
            },
            ErColumn {
                name: "order_id",
                ty: "INTEGER",
                pk: false,
                fk: true,
            },
            ErColumn {
                name: "product_id",
                ty: "INTEGER",
                pk: false,
                fk: true,
            },
            ErColumn {
                name: "quantity",
                ty: "INTEGER",
                pk: false,
                fk: false,
            },
        ],
    },
    ErTable {
        id: "products",
        title: "products",
        x: 700.0,
        y: 280.0,
        width: 190.0,
        columns: &[
            ErColumn {
                name: "id",
                ty: "INTEGER",
                pk: true,
                fk: false,
            },
            ErColumn {
                name: "sku",
                ty: "TEXT",
                pk: false,
                fk: false,
            },
            ErColumn {
                name: "name",
                ty: "TEXT",
                pk: false,
                fk: false,
            },
            ErColumn {
                name: "price_cents",
                ty: "INTEGER",
                pk: false,
                fk: false,
            },
        ],
    },
];

const ER_EDGES: &[ErEdge] = &[
    ErEdge {
        from_table: "orders",
        from_col: "user_id",
        to_table: "users",
        to_col: "id",
    },
    ErEdge {
        from_table: "order_items",
        from_col: "order_id",
        to_table: "orders",
        to_col: "id",
    },
    ErEdge {
        from_table: "order_items",
        from_col: "product_id",
        to_table: "products",
        to_col: "id",
    },
];

/// `t`'s card height in raw design-space units (the Electron reference's
/// own `tableHeight`), used only by [`DbClientApp::er_edge_ops`] to
/// decide whether an edge leaves a table's side or its top/bottom — a
/// direction call, not a paint position, so the much larger x/y gaps
/// between tables than any [`er_card_height`] adjustment make this
/// design-space approximation harmless there.
fn er_table_design_height(t: &ErTable) -> f32 {
    ER_HEADER_H + t.columns.len() as f32 * ER_ROW_H + ER_PADDING_BOTTOM
}

/// Character budget reserved for the widest content a column's
/// name/type pair could need, used only by [`er_min_card_width`] — not a
/// font metric, just a fixed per-character slot wide enough for the
/// gutter/gap math there to read clearly.
const ER_NAME_TYPE_GAP_CHARS: f32 = 2.0;
const ER_SIDE_PAD_CHARS: f32 = 1.0;
const ER_MARKER_GUTTER_CHARS: f32 = 3.0;
/// Hard ceiling on [`er_min_card_width`]'s own return value — this
/// bounds only the *computed-from-content* minimum, never `t.width *
/// scale` itself (which keeps growing at a GUI backend's own zoom the
/// same way it always could), so a pathological case (very long column
/// names) can't make one table dominate the whole canvas.
const ER_MAX_CARD_WIDTH: f32 = 400.0;

/// The narrowest already-scaled local width that still fits every
/// column's name/type pair in full at `char_w`, up to [`ER_MAX_CARD_WIDTH`].
///
/// `t.width * scale` alone (the Electron reference's own fixed pixel
/// value, scaled) assumes roughly one design unit per *pixel* — fine on
/// a GUI backend, where `char_w` is a real small glyph advance. On TUI,
/// `char_w` is `1.0` raw character cells, a far *larger* fraction of the
/// same scaled width, so the same design-space number holds noticeably
/// fewer characters there. [`er_card_width`] takes the larger of this
/// and `t.width * scale`, fixing TUI without changing anything on GUI,
/// where this computed minimum is already smaller than `t.width * scale`
/// and the `max` is a no-op.
fn er_min_card_width(table: &ErTable, char_w: f32) -> f32 {
    let max_name = table
        .columns
        .iter()
        .map(|c| c.name.chars().count())
        .max()
        .unwrap_or(0) as f32;
    let max_type = table
        .columns
        .iter()
        .map(|c| c.ty.chars().count())
        .max()
        .unwrap_or(0) as f32;
    let needed_chars = ER_SIDE_PAD_CHARS * 2.0
        + ER_MARKER_GUTTER_CHARS
        + max_name
        + ER_NAME_TYPE_GAP_CHARS
        + max_type;
    (needed_chars * char_w).min(ER_MAX_CARD_WIDTH)
}

/// `t`'s effective card width, in already-scaled local units like
/// [`er_card_height`] — see [`er_min_card_width`]'s own doc for why this
/// can exceed `t.width * scale`.
fn er_card_width(t: &ErTable, scale: f32, char_w: f32) -> f32 {
    (t.width * scale).max(er_min_card_width(t, char_w))
}

/// `t`'s effective card height at `scale`, in already-scaled local
/// units — header band, the first-row clearance, one row per column
/// and bottom padding, each sized the same way [`DbClientApp::er_table_ops`]
/// sizes them so the card is never taller than what it actually paints
/// (unlike the fixed proportional estimate this replaced, which left
/// blank space at the bottom once the header/row clamps below made the
/// painted content shorter than it assumed).
fn er_card_height(t: &ErTable, scale: f32, is_cell_grid: bool) -> f32 {
    let header_h = if is_cell_grid {
        1.0
    } else {
        ER_HEADER_H * scale
    };
    let row_h = if is_cell_grid { 1.0 } else { ER_ROW_H * scale };
    let content_pad_top = (4.0 * scale).max(if is_cell_grid { 1.0 } else { 0.0 });
    let bottom_pad = if is_cell_grid {
        1.0
    } else {
        ER_PADDING_BOTTOM * scale
    };
    header_h + content_pad_top + t.columns.len() as f32 * row_h + bottom_pad
}

/// Vertical center of `column_name`'s row within `t`'s card, in
/// already-scaled local units relative to the card's own top edge —
/// where a FK edge attaches. Falls back to the first row if the name
/// isn't found (should not happen for an [`ER_EDGES`] entry naming a
/// real column).
fn er_column_row_center(t: &ErTable, column_name: &str, scale: f32, is_cell_grid: bool) -> f32 {
    let idx = t
        .columns
        .iter()
        .position(|c| c.name == column_name)
        .unwrap_or(0);
    let header_h = if is_cell_grid {
        1.0
    } else {
        ER_HEADER_H * scale
    };
    let row_h = if is_cell_grid { 1.0 } else { ER_ROW_H * scale };
    let content_pad_top = (4.0 * scale).max(if is_cell_grid { 1.0 } else { 0.0 });
    header_h + content_pad_top + idx as f32 * row_h + row_h / 2.0
}

// ─── Widget ids ──────────────────────────────────────────────────────────

const SIDEBAR_ID: &str = "db:sidebar";
const TABS_ID: &str = "db:tabs";
const CMD_CENTER_ID: &str = "db:cmdcenter";
const TOOLBAR_ID: &str = "db:toolbar";
const CONNECTION_COMBO_ID: &str = "db:connection";
const MAIN_SPLIT_ID: &str = "db:split-main";
const RESULTS_SPLIT_ID: &str = "db:split-results";
const EDITOR_ID: &str = "db:editor";
const TABLE_ID: &str = "db:table";
const INFO_SCROLL_ID: &str = "db:info-scroll";
const COMPLETIONS_ID: &str = "db:completions";
const DIALOG_ID: &str = "db:new-connection";
const PALETTE_ID: &str = "db:palette";
const DIFF_VIEW_ID: &str = "db:diff-view";
const ER_DIAGRAM_TAB_ID: &str = "er:diagram";
const ER_CANVAS_ID: &str = "db:er-canvas";
const ER_BAND_ID: &str = "db:er-band";
const SCHEMA_DIFF_CAPTION_ID: &str = "db:schema-diff-caption";
const ER_RESET_ACTION_ID: &str = "er:reset-view";
const SIDEBAR_CTXMENU_ID: &str = "db:sidebar-ctxmenu";
/// Prefix for a [`Workspace`] tab id comparing one table's schema
/// across two mock connections — see [`DbClientApp::open_schema_diff_tab`].
const SCHEMA_DIFF_ID_PREFIX: &str = "diff:";
/// Prefix for a right-click sidebar [`ContextMenuItem::id`] offering
/// "Compare schema..." on a given table — encodes the table name so
/// [`UiEvent::ContextMenuItemActivated`] (which carries only the
/// clicked item's id, not the row that opened the menu) can recover
/// which table to diff.
const CTXMENU_COMPARE_SCHEMA_PREFIX: &str = "ctxmenu:compare-schema:";

// ─── Connections grid (sidebar list/grid toggle) ────────────────────────

const VIEW_TOGGLE_TREE_ID: &str = "db:sidebar-view-tree";
const VIEW_TOGGLE_GRID_ID: &str = "db:sidebar-view-grid";
const CONNECTIONS_GRID_ID: &str = "db:connections-grid";

// ─── Multi-statement query tab ───────────────────────────────────────────

/// Prefix for a multi-statement query tab's [`Workspace`] id — see
/// [`DbClientApp::open_multiquery_tab`]. Unlike the schema-diff/ER-diagram
/// tabs, each invocation opens a *new* tab (matching the Electron
/// reference's own `openMultiQueryTab`, which always pushes a fresh tab
/// rather than reusing one), so the suffix is a sequence number, not a
/// content key.
const MULTI_QUERY_ID_PREFIX: &str = "multiquery:";
const MULTI_QUERY_TREE_ID: &str = "db:multiquery-tree";
/// Symmetric pixel/cell tolerance for the multi-query `SplitTree`'s
/// divider hit-testing — matches `split_tree_app.rs`'s own
/// `DIVIDER_TOLERANCE`: 1.0 covers both TUI's single-cell divider and
/// GTK's ~4px one comfortably, and 2.0 keeps a margin on both.
const MULTIQUERY_DIVIDER_TOLERANCE: f32 = 2.0;

// ─── Performance tab ─────────────────────────────────────────────────────

/// Singleton tab id — matches the Electron reference's own
/// `openPerformanceTab`, which reuses an existing "performance"-kind tab
/// rather than opening a second one.
const PERF_TAB_ID: &str = "perf:history";
const PERF_RUN_BUTTON_ID: &str = "db:perf-run";
const PERF_SPINNER_ID: &str = "db:perf-spinner";
const PERF_CHART_ID: &str = "db:perf-chart";

/// How long [`DbClientApp::run_query`]'s background task sleeps before
/// returning its (mock) rows — long enough that a driver test can
/// observe a "running" state and dispatch another event while the query
/// is still in flight, short enough not to slow a real interactive run
/// down noticeably.
const QUERY_SIMULATED_DELAY: Duration = Duration::from_millis(60);

const TOOLBAR_RUN: &str = "toolbar:run";
const TOOLBAR_FORMAT: &str = "toolbar:format";
const TOOLBAR_SAVE: &str = "toolbar:save";
const TOOLBAR_NEW_CONNECTION: &str = "toolbar:new-connection";
const TOOLBAR_AUTORUN: &str = "toolbar:autorun";
const TOOLBAR_EXPORT: &str = "toolbar:export";
const TOOLBAR_ACTIONS_GROUP: &str = "toolbar:actions-group";
const TOOLBAR_OVERFLOW_MENU_ID: &str = "db:toolbar-overflow-menu";

const FIELD_NAME: &str = "field:name";
const FIELD_TYPE: &str = "field:type";
const FIELD_HOST: &str = "field:host";
const FIELD_PORT: &str = "field:port";
const FIELD_USER: &str = "field:user";
const FIELD_PASSWORD: &str = "field:password";
const FIELD_SSL: &str = "field:ssl";
const DIALOG_CANCEL: &str = "dialog:cancel";
const DIALOG_CONNECT: &str = "dialog:connect";

// ─── Settings dialog ──────────────────────────────────────────────────────

/// Bottom activity-bar gear icon — matches the Electron reference's own
/// `bottomItems: [{ id: "settings", iconName: "settings-gear", ... }]`.
const SETTINGS_PANEL_ID: &str = "panel:settings";
const SETTINGS_DIALOG_ID: &str = "db:settings";
const SETTINGS_FORM_ID: &str = "db:settings-form";
const SETTINGS_CANCEL: &str = "settings:cancel";
const SETTINGS_SAVE: &str = "settings:save";
const SETTINGS_ROW_LIMIT_SELECT_ID: &str = "db:settings-row-limit";
const SETTINGS_AUTOCOMPLETE_SWITCH_ID: &str = "db:settings-autocomplete";
const FIELD_SETTINGS_WORD_WRAP: &str = "field:settings-word-wrap";
const FIELD_SETTINGS_LINE_NUMBERS: &str = "field:settings-line-numbers";
const FIELD_SETTINGS_CONN_STRING: &str = "field:settings-conn-string";
/// Row-limit choices, matching the Electron reference's own
/// `[50, 100, 250, 500, 1000]` `<select>` options exactly.
const SETTINGS_ROW_LIMIT_OPTIONS: [u32; 5] = [50, 100, 250, 500, 1000];
const DEFAULT_CONN_STRING_TEMPLATE: &str = "postgres://{user}:{password}@{host}:{port}/{database}";

// ─── Application menu bar ───────────────────────────────────────────────

const MENU_BAR_ID: &str = "db:menu-bar";
const MENU_FILE_NEW_QUERY: &str = "menu:new-query";
const MENU_FILE_SAVE: &str = "menu:save";
const MENU_FILE_CLOSE_TAB: &str = "menu:close-tab";
const MENU_FILE_QUIT: &str = "menu:quit";
const MENU_EDIT_UNDO: &str = "menu:undo";
const MENU_EDIT_REDO: &str = "menu:redo";
const MENU_EDIT_CUT: &str = "menu:cut";
const MENU_EDIT_COPY: &str = "menu:copy";
const MENU_EDIT_PASTE: &str = "menu:paste";
const MENU_EDIT_SELECT_ALL: &str = "menu:select-all";
const MENU_VIEW_TOGGLE_SIDEBAR: &str = "menu:toggle-sidebar";
const MENU_VIEW_TOGGLE_OUTPUT: &str = "menu:toggle-output";
const MENU_VIEW_TOGGLE_AI: &str = "menu:toggle-ai";
const MENU_VIEW_OPEN_TERMINAL: &str = "menu:open-terminal";
const MENU_QUERY_RUN: &str = "menu:run-query";
const MENU_QUERY_FORMAT: &str = "menu:format-sql";
const MENU_QUERY_NEW_CONNECTION: &str = "menu:new-connection";
const MENU_QUERY_PALETTE: &str = "menu:command-palette";
const MENU_HELP_DOCS: &str = "menu:documentation";
const MENU_HELP_ABOUT: &str = "menu:about";

/// One activatable [`AppMenu`] dropdown item — `menu_bar_app.rs`'s own
/// `action` helper.
fn menu_action(id: &str, label: &str, detail: Option<&str>) -> ContextMenuItem {
    ContextMenuItem {
        id: Some(WidgetId::new(id)),
        label: StyledText::plain(label),
        detail: detail.map(StyledText::plain),
        ..Default::default()
    }
}

fn menu_separator() -> ContextMenuItem {
    ContextMenuItem::default()
}

/// The real `File`/`Edit`/`View`/`Query`/`Help` application menu,
/// matching the Electron reference's own `main/menu.ts` structure.
///
/// `Edit`'s dropdown (`Undo`/`Redo`/`Cut`/`Copy`/`Paste`/`Select All`)
/// queues the matching key press through
/// [`ShellApp::take_injected_events`], so the focused widget (the SQL
/// editor's `TextInput`, a dialog field) handles it exactly as it
/// handles the keystroke — the same job the Electron reference's
/// native `{ role: "undo" }`-style items do.
fn build_app_menu() -> AppMenu {
    AppMenu::new(
        WidgetId::new(MENU_BAR_ID),
        vec![
            MenuDef {
                id: WidgetId::new("menu:file"),
                label: "&File".into(),
                disabled: false,
                items: vec![
                    menu_action(MENU_FILE_NEW_QUERY, "New Query", Some("Ctrl+T")),
                    menu_action(MENU_FILE_SAVE, "Save Query", Some("Ctrl+S")),
                    menu_separator(),
                    menu_action(MENU_FILE_CLOSE_TAB, "Close Tab", Some("Ctrl+W")),
                    menu_separator(),
                    menu_action(MENU_FILE_QUIT, "Quit", None),
                ],
            },
            MenuDef {
                id: WidgetId::new("menu:edit"),
                label: "&Edit".into(),
                disabled: false,
                items: vec![
                    menu_action(MENU_EDIT_UNDO, "Undo", Some("Ctrl+Z")),
                    menu_action(MENU_EDIT_REDO, "Redo", Some("Ctrl+Shift+Z")),
                    menu_separator(),
                    menu_action(MENU_EDIT_CUT, "Cut", Some("Ctrl+X")),
                    menu_action(MENU_EDIT_COPY, "Copy", Some("Ctrl+C")),
                    menu_action(MENU_EDIT_PASTE, "Paste", Some("Ctrl+V")),
                    menu_action(MENU_EDIT_SELECT_ALL, "Select All", Some("Ctrl+A")),
                ],
            },
            MenuDef {
                id: WidgetId::new("menu:view"),
                label: "&View".into(),
                disabled: false,
                items: vec![
                    menu_action(MENU_VIEW_TOGGLE_SIDEBAR, "Toggle Sidebar", Some("Ctrl+B")),
                    menu_action(
                        MENU_VIEW_TOGGLE_OUTPUT,
                        "Toggle Output Panel",
                        Some("Ctrl+J"),
                    ),
                    menu_action(
                        MENU_VIEW_TOGGLE_AI,
                        "Toggle AI Assistant",
                        Some("Ctrl+Shift+A"),
                    ),
                    menu_action(MENU_VIEW_OPEN_TERMINAL, "Open Terminal", None),
                ],
            },
            MenuDef {
                id: WidgetId::new("menu:query"),
                label: "&Query".into(),
                disabled: false,
                items: vec![
                    menu_action(MENU_QUERY_RUN, "Run Query", Some("Ctrl+Enter")),
                    menu_action(MENU_QUERY_FORMAT, "Format SQL", Some("Ctrl+Shift+F")),
                    menu_separator(),
                    menu_action(
                        MENU_QUERY_NEW_CONNECTION,
                        "New Connection...",
                        Some("Ctrl+N"),
                    ),
                    menu_separator(),
                    menu_action(MENU_QUERY_PALETTE, "Command Palette...", Some("Ctrl+K")),
                ],
            },
            MenuDef {
                id: WidgetId::new("menu:help"),
                label: "&Help".into(),
                disabled: false,
                items: vec![
                    menu_action(MENU_HELP_DOCS, "Documentation", None),
                    menu_action(MENU_HELP_ABOUT, "About quadraui Electron Reference", None),
                ],
            },
        ],
    )
}

// ─── Export wizard ────────────────────────────────────────────────────────

/// Ctrl+K palette label for the export wizard, matching the Electron
/// reference's own "Export results..." command-palette-style entry.
const EXPORT_PALETTE_LABEL: &str = "Export results...";
const EXPORT_DIALOG_ID: &str = "db:export-wizard";
const EXPORT_FORMAT_SELECT_ID: &str = "db:export-format";
/// Id of the small [`Form`] hosting the two options checkboxes (step 2) —
/// distinct from [`DIALOG_ID`]'s own New-Connection form.
const EXPORT_FORM_ID: &str = "db:export-options-form";
const EXPORT_BROWSE_BUTTON_ID: &str = "db:export-browse";
const EXPORT_FOLDER_PICKER_ID: &str = "db:export-folder-picker";
const FIELD_EXPORT_HEADERS: &str = "field:export-headers";
const FIELD_EXPORT_OVERWRITE: &str = "field:export-overwrite";
const EXPORT_CANCEL: &str = "export:cancel";
const EXPORT_BACK: &str = "export:back";
const EXPORT_NEXT: &str = "export:next";
const EXPORT_START: &str = "export:start";
/// The step-3 button's id — a no-op click, matching the Electron
/// reference's own `{ id: "exporting", onClick: () => {} }`: the run
/// always finishes (and so closes the wizard) via
/// [`DbClientApp::tick`]'s own countdown, never via this button.
const EXPORT_EXPORTING: &str = "export:exporting";
/// Tick count for the simulated export run — deterministic (unlike the
/// Electron reference's `12 + random(0..10)` per-tick jitter) so the
/// `TuiDriver` test can assert on an exact tick count.
const EXPORT_RUN_TICKS: usize = 5;
const DEFAULT_EXPORT_DESTINATION: &str = "~/Downloads";

// ─── Bottom panel: Output / Terminal ───────────────────────────────────────

const BOTTOM_PANEL_OUTPUT_TAB: &str = "bp:output";
const BOTTOM_PANEL_TERMINAL_TAB: &str = "bp:terminal";
const TERMINAL_WIDGET_ID: &str = "db:terminal";
/// Scrollback cap — matches the Electron reference's own
/// `mock/terminal.ts`-driven `Terminal::runCommand`'s `lines.length > 400`
/// eviction.
const TERMINAL_MAX_LINES: usize = 400;
/// Cap on the Output tab's own log — generous enough that a normal demo
/// session never hits it, unlike the terminal's own tighter
/// [`TERMINAL_MAX_LINES`].
const OUTPUT_LOG_MAX_LINES: usize = 200;

// ─── AI assistant panel ──────────────────────────────────────────────────

/// Id of the AI panel's [`PanelDefinition`] — a second [`ShellConfig`]
/// activity-bar entry alongside the existing "connections" one (see
/// [`DbClientApp::config`]), swapping the sidebar between the connection
/// explorer and this panel the same way VS Code's own activity bar
/// swaps panels. The Electron reference docks its AI panel as a
/// standalone sibling of the workspace instead, but quadraui's
/// [`quadraui::compose::app_shell::ShellView`] models exactly one
/// swappable sidebar region — reusing that existing mechanism (rather
/// than inventing a second, parallel docked-panel concept this app would
/// own itself) is the "extend, don't fork" call here.
const AI_PANEL_ID: &str = "panel:ai";
/// Activity-bar entries that exist only for visual parity with the
/// Electron reference: clicking one raises an "isn't wired up" toast and
/// leaves the sidebar on whichever panel was showing.
const PLACEHOLDER_SEARCH_ID: &str = "panel:search";
const PLACEHOLDER_HISTORY_ID: &str = "panel:history";
const PLACEHOLDER_EXTENSIONS_ID: &str = "panel:extensions";
const AI_CHAT_ID: &str = "db:ai-chat";
/// Prefix for a suggested-query chip's [`WidgetId`] — encodes its index
/// into [`DbClientApp::ai_chips`] so [`UiEvent::ButtonActivated`] (which
/// carries only the clicked button's id) can recover which chip fired.
const AI_CHIP_PREFIX: &str = "db:ai-chip:";
const AI_POPOVER_ID: &str = "db:ai-chip-popover";
/// Fixed capacity of [`DbClientApp::ai_chip_rects`] — every canned
/// reply in [`ai_craft_reply`] attaches at most two chips, matching the
/// Electron reference's own `mock/ai-chat.ts`; this leaves one spare
/// slot of headroom.
const AI_MAX_CHIPS: usize = 3;
/// Wake cadence for the AI panel's own simulated-delay and hover-timing
/// state machines — mirrors `chat_demo.rs`'s `THINKING_TICK_INTERVAL`.
const AI_TICK_INTERVAL: Duration = Duration::from_millis(100);
/// Simulated "thinking" delay before the canned reply lands — matches
/// the Electron reference's `setTimeout(..., 700)` in `onAiChipSelect`'s
/// sibling `sendAiMessage`.
const AI_THINKING_TICKS: usize = 7;
/// Hover delay before a suggested-query chip's detail popover appears —
/// `RichTextPopup` has no built-in hover-trigger timing of its own (see
/// that primitive's module doc), so this app hand-rolls it via
/// [`ShellApp::tick`], the same tick-driven countdown pattern
/// `chat_demo.rs`'s "thinking" spinner already uses.
const AI_HOVER_DELAY_TICKS: usize = 5;
/// Grace period after the pointer leaves a hovered chip before its
/// popover is dismissed, so a brief pass-over on the way elsewhere
/// doesn't visibly flash the popover open and shut.
const AI_HOVER_DISMISS_TICKS: usize = 2;
/// How long a toast stays up before auto-dismissing — [`Toast`]'s own
/// module doc: "the app owns their lifecycle (show, auto-dismiss after a
/// duration...)". ~2.4s at [`AI_TICK_INTERVAL`], matching the Electron
/// reference's `ToastHost` default `durationMs`.
const TOAST_TICKS: u32 = 24;

/// Which activity-bar panel the sidebar currently shows: the connection
/// explorer (combo + tree, the original content) or the AI assistant
/// panel. Mirrors [`quadraui::compose::app_shell::ShellView::active_panel`]
/// via [`ShellApp::on_shell_event_ctx`] — `render_content` only receives
/// [`ShellLayout`] (bounds, not panel identity), so the app tracks which
/// panel is active itself rather than re-deriving it from paint-time
/// state that isn't available there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarPanel {
    Explorer,
    Ai,
}

/// One suggested-query action attached to an assistant turn — this
/// app's equivalent of the Electron reference's `AiChip`
/// (`mock/ai-chat.ts`). `sql` is always the exact, complete statement to
/// run, stored directly here rather than parsed out of `body`'s prose —
/// the real bug the Electron reference found and fixed for this same
/// feature (`body` is popover display copy and may contain other inline
/// `code` fragments that aren't the full query, so it is never a
/// reliable extraction source).
#[derive(Debug, Clone)]
struct AiChip {
    label: String,
    title: String,
    body: String,
    sql: String,
}

/// One currently-visible toast and its remaining lifetime in
/// [`AI_TICK_INTERVAL`] units — [`Toast`] itself carries no duration
/// field (its own module doc: the app owns the timer), so this app pairs
/// one alongside each toast it shows.
struct ActiveToast {
    toast: Toast,
    ticks_left: u32,
}

/// Greeting the AI panel's transcript starts with — matches the
/// Electron reference's `mock/ai-chat.ts::initialMessages`.
const AI_GREETING: &str = "Hi! I'm a **scripted** demo assistant — ask me about slow queries, \
indexes, or the schema and I'll show a canned, SQL-flavored reply.";

/// Scripted replies for the AI panel, matched loosely against the
/// user's message — a direct Rust port of the Electron reference's
/// `mock/ai-chat.ts::RULES`/`DEFAULT_REPLY`, same trigger keywords, same
/// canned markdown and chips, checked in the same order.
fn ai_craft_reply(user_text: &str) -> (String, Vec<AiChip>) {
    let needle = user_text.to_lowercase();
    if ["slow", "index", "perf", "speed"]
        .iter()
        .any(|k| needle.contains(k))
    {
        return (
            "That query is probably doing a sequential scan. A few things to check:\n\n\
             - Is there an index on the column in your `WHERE` clause?\n\
             - Does `EXPLAIN ANALYZE` show a **Seq Scan** instead of an **Index Scan**?\n\
             - Are you filtering on a function result (e.g. `lower(email)`), which needs a \
             matching expression index?\n\n\
             Try one of these next:"
                .to_string(),
            vec![
                AiChip {
                    label: "CREATE INDEX idx_orders_user_id".into(),
                    title: "Suggested index".into(),
                    body: "Speeds up lookups and joins filtered by user_id on orders. Safe to \
                           run online on Postgres with CONCURRENTLY."
                        .into(),
                    sql: "CREATE INDEX CONCURRENTLY idx_orders_user_id ON orders (user_id);".into(),
                },
                AiChip {
                    label: "EXPLAIN ANALYZE SELECT ...".into(),
                    title: "Explain the plan".into(),
                    body: "Shows the real execution plan and timing so you can confirm whether \
                           an index is actually being used."
                        .into(),
                    sql: "EXPLAIN ANALYZE SELECT * FROM orders WHERE user_id = 1;".into(),
                },
            ],
        );
    }
    if needle.contains("join") {
        return (
            "For joining `orders` to `users`, the usual shape is:\n\n\
             - Join on `orders.user_id = users.id`\n\
             - Filter early, before the join, when you can\n\
             - Alias both tables (`o`, `u`) so the query reads cleanly\n\n\
             Here's a chip with the exact query:"
                .to_string(),
            vec![AiChip {
                label: "SELECT u.name, o.total_cents ...".into(),
                title: "Suggested query".into(),
                body: "SELECT u.name, o.total_cents FROM orders o JOIN users u ON u.id = \
                       o.user_id;"
                    .into(),
                sql: "SELECT u.name, o.total_cents FROM orders o JOIN users u ON u.id = \
                      o.user_id;"
                    .into(),
            }],
        );
    }
    if ["schema", "table", "column"]
        .iter()
        .any(|k| needle.contains(k))
    {
        return (
            "This connection has `users`, `orders`, and `products` in `public`. Want a closer \
             look?\n\n\
             - Open the **ER diagram** tab to see how they relate\n\
             - Or use **Compare schema...** from a table's right-click menu to diff two versions"
                .to_string(),
            vec![AiChip {
                label: "SELECT * FROM information_schema.columns".into(),
                title: "List columns".into(),
                body: "A real Postgres client would run this against information_schema to \
                       list every column and type for the current schema."
                    .into(),
                sql: "SELECT * FROM information_schema.columns WHERE table_schema = 'public';"
                    .into(),
            }],
        );
    }
    (
        "I'm a scripted demo, so I only know a few canned topics — try asking about a \
         **slow query**, a **join**, or the **schema**."
            .to_string(),
        Vec::new(),
    )
}

/// Word-wraps `text` to at most `max_chars` per line (never splitting a
/// word) — [`RichTextPopup`] takes pre-wrapped lines and does no
/// wrapping of its own.
fn wrap_plain(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(8);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

// ─── Export wizard ──────────────────────────────────────────────────────

/// Which step of the export wizard is showing — the app's own step state
/// machine (no ready-made wizard/stepper container exists in this crate),
/// a direct port of the Electron reference's own `ExportWizardData::step`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportStep {
    Format,
    Destination,
    Progress,
}

/// `format`'s file extension — matches the Electron reference's
/// `extensionFor`.
fn export_extension(format_idx: usize) -> &'static str {
    match format_idx {
        0 => "csv",
        1 => "json",
        _ => "sql",
    }
}

fn export_format_label(format_idx: usize) -> &'static str {
    match format_idx {
        0 => "CSV",
        1 => "JSON",
        _ => "SQL",
    }
}

// ─── Bottom panel: Output / Terminal ────────────────────────────────────

/// Whether a [`TerminalMockState`] scrollback row is a prior command or
/// its canned output — drives both its text prefix and its colour. The
/// live input row is painted separately (see
/// [`TerminalBottomPanelContent::render`]), so this has no `Input`
/// variant of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TerminalRowKind {
    Command,
    Output,
}

/// Mock `psql` session state behind the bottom panel's Terminal tab — a
/// direct port of the Electron reference's `widgets/terminal.ts`: a
/// scrollback of prior commands/output plus a live input line, with no
/// real process or PTY behind either. Shared (via `Arc<Mutex<_>>`)
/// between [`DbClientApp`] (which mutates it as the user types, in
/// [`ShellApp::handle`]) and [`TerminalBottomPanelContent`] (which reads
/// it every frame to paint the [`Terminal`] cell grid) — required because
/// [`BackendWidget::render`] takes `&self` and is boxed once into
/// [`BottomPanelConfig`] at [`DbClientApp::config`] time, not rebuilt
/// fresh from app state the way every other widget in this file is.
struct TerminalMockState {
    /// Prior scrollback rows, oldest first.
    lines: Vec<(String, TerminalRowKind)>,
    /// The in-progress, unsubmitted input line.
    input: String,
    /// The rect [`TerminalBottomPanelContent::render`] last painted the
    /// cell grid into — cached here (the same "last-painted rect" idiom
    /// every overlay in this file uses) so [`DbClientApp::frame_tree`] can
    /// register the real [`Terminal`] widget at the same bounds, giving it
    /// real routing focus on a click.
    last_rect: Option<Rect>,
}

impl TerminalMockState {
    /// A fresh session showing the same welcome banner as the Electron
    /// reference's `mock/terminal.ts::TERMINAL_WELCOME`.
    fn new() -> Self {
        Self {
            lines: vec![
                (
                    "psql (14.9, mock session)".to_string(),
                    TerminalRowKind::Output,
                ),
                (
                    "Type \"help\" for help.".to_string(),
                    TerminalRowKind::Output,
                ),
                (String::new(), TerminalRowKind::Output),
            ],
            input: String::new(),
            last_rect: None,
        }
    }

    /// Submits [`Self::input`]: echoes it into scrollback as a command row
    /// and appends [`fake_terminal_response`]'s canned reply, evicting the
    /// oldest rows past [`TERMINAL_MAX_LINES`] — a direct port of the
    /// Electron reference's `Terminal::runCommand`.
    fn submit(&mut self) {
        let command = std::mem::take(&mut self.input);
        self.lines.push((command.clone(), TerminalRowKind::Command));
        for line in fake_terminal_response(&command) {
            self.lines.push((line, TerminalRowKind::Output));
        }
        if self.lines.len() > TERMINAL_MAX_LINES {
            let excess = self.lines.len() - TERMINAL_MAX_LINES;
            self.lines.drain(0..excess);
        }
    }
}

/// Canned responses for the mock `psql`-style Terminal tab — a direct
/// Rust port of the Electron reference's `mock/terminal.ts::fakeResponseFor`,
/// same rules, same canned text, checked in the same order. No real
/// command parsing, just enough pattern-matching to feel like a live
/// session.
fn fake_terminal_response(command: &str) -> Vec<String> {
    let trimmed = command.trim();
    let lower = trimmed.to_lowercase();

    if trimmed.is_empty() {
        return Vec::new();
    }
    if lower == "help" {
        return vec![
            "You are using psql, the command-line interface to PostgreSQL.".into(),
            "Type:  \\copyright for distribution terms".into(),
            "       \\h for help with SQL commands".into(),
            "       \\q to quit".into(),
        ];
    }
    if lower == "\\dt" {
        return vec![
            "          List of relations".into(),
            " Schema |   Name   | Type  |  Owner".into(),
            "--------+----------+-------+----------".into(),
            " public | users    | table | postgres".into(),
            " public | orders   | table | postgres".into(),
            " public | products | table | postgres".into(),
            "(3 rows)".into(),
        ];
    }
    if lower == "\\q" || lower == "exit" {
        return vec!["(this mock session stays open — close the panel instead)".into()];
    }
    if lower.starts_with("select") {
        return vec![
            " id |     name      |      email        ".into(),
            "----+---------------+--------------------".into(),
            "  1 | Ada Lovelace  | ada@example.com".into(),
            "  2 | Grace Hopper  | grace@example.com".into(),
            "(2 rows)".into(),
        ];
    }
    if lower.starts_with("insert") || lower.starts_with("update") || lower.starts_with("delete") {
        return vec![if lower.starts_with("insert") {
            "INSERT 0 1".to_string()
        } else if lower.starts_with("update") {
            "UPDATE 1".to_string()
        } else {
            "DELETE 1".to_string()
        }];
    }
    let first_word = trimmed.split_whitespace().next().unwrap_or("");
    let starts_alpha_or_backslash = trimmed
        .chars()
        .next()
        .map(|c| c.is_ascii_alphabetic() || c == '\\')
        .unwrap_or(false);
    if !trimmed.ends_with(';') && starts_alpha_or_backslash {
        return vec![format!("psql: error: {first_word}: command not found")];
    }
    vec![format!("ERROR:  syntax error at or near \"{first_word}\"")]
}

/// A plain, non-cursor, non-selected [`TerminalCell`] holding `text` in
/// `fg`/`bg` — every cell this app paints shares these defaults, varying
/// only the fields spelled out at each call site.
fn plain_terminal_cell(text: String, fg: Color, bg: Color) -> TerminalCell {
    TerminalCell {
        text,
        fg,
        bg,
        bold: false,
        italic: false,
        underline: false,
        dim: false,
        selected: false,
        is_cursor: false,
        cursor_shape: Default::default(),
        cursor_blinking: false,
        is_find_match: false,
        is_find_active: false,
    }
}

/// Bottom-panel Terminal tab content — a [`BackendWidget`] over the
/// shared [`TerminalMockState`] (see that struct's own doc on why it's
/// `Arc<Mutex<_>>` rather than a plain field this app rebuilds fresh).
/// Fills the [`Terminal`] primitive's cell grid directly from scrollback
/// plus the live input line — no real PTY anywhere behind it, per
/// [`Terminal`]'s own module doc ("fill `cells` directly").
struct TerminalBottomPanelContent {
    state: Arc<Mutex<TerminalMockState>>,
}

impl BackendWidget for TerminalBottomPanelContent {
    fn render(&self, backend: &mut dyn Backend, rect: Rect) {
        if rect.height < 1.0 || rect.width < 1.0 {
            return;
        }
        let bg = Color::rgb(12, 12, 12);
        let output_fg = Color::rgb(190, 190, 190);
        let command_fg = Color::rgb(225, 225, 225);
        let prompt_fg = Color::rgb(100, 200, 100);

        let lh = backend.line_height().max(1.0);
        let rows = ((rect.height / lh).floor().max(1.0)) as usize;
        let cols = ((rect.width / backend.char_width().max(1.0))
            .floor()
            .max(1.0)) as usize;

        let mut state = self.state.lock().unwrap();
        state.last_rect = Some(rect);

        // Scrollback rows plus the live input row, always pinned to the
        // bottom (no manual scroll-up — matches the Electron reference's
        // own `scrollbackEl.scrollTop = scrollbackEl.scrollHeight` after
        // every render).
        let total_rows = state.lines.len() + 1;
        let skip = total_rows.saturating_sub(rows);
        let visible_scrollback = state.lines.iter().skip(skip);

        let mut cells: Vec<Vec<TerminalCell>> = Vec::with_capacity(rows.min(total_rows));
        for (text, kind) in visible_scrollback {
            let (prefix, fg) = match kind {
                TerminalRowKind::Command => ("psql=# ", command_fg),
                TerminalRowKind::Output => ("", output_fg),
            };
            let mut row_text = format!("{prefix}{text}");
            if row_text.chars().count() > cols {
                row_text = row_text.chars().take(cols).collect();
            }
            cells.push(
                row_text
                    .chars()
                    .map(|c| plain_terminal_cell(c.to_string(), fg, bg))
                    .collect(),
            );
        }
        // The live input row, if it survived the `skip` above — always
        // true once scrollback is shorter than the viewport, which is the
        // common case for this demo's short canned transcript.
        if skip <= state.lines.len() {
            let mut row_text = format!("psql=# {}", state.input);
            if row_text.chars().count() > cols.saturating_sub(1) {
                let keep = cols.saturating_sub(1);
                let start = row_text.chars().count() - keep;
                row_text = row_text.chars().skip(start).collect();
            }
            let mut row: Vec<TerminalCell> = row_text
                .chars()
                .map(|c| plain_terminal_cell(c.to_string(), command_fg, bg))
                .collect();
            let mut cursor = plain_terminal_cell(" ".to_string(), prompt_fg, bg);
            cursor.is_cursor = true;
            cursor.cursor_blinking = true;
            row.push(cursor);
            cells.push(row);
        }

        let terminal = Terminal {
            id: WidgetId::new(TERMINAL_WIDGET_ID),
            cells,
            scrollbar: None,
        };
        backend.draw_dyn(rect, &terminal, &());
    }
}

/// Bottom-panel Output tab content — the query-run log, through the real
/// [`TextDisplay`] primitive ("the right primitive for log tails, command
/// output, debug console" per its own module doc), matching the Electron
/// reference's own Output drawer. Shared with [`DbClientApp::log_output`]
/// the same way [`TerminalBottomPanelContent`] shares its state.
struct OutputBottomPanelContent {
    lines: Arc<Mutex<Vec<String>>>,
}

impl BackendWidget for OutputBottomPanelContent {
    fn render(&self, backend: &mut dyn Backend, rect: Rect) {
        if rect.height < 1.0 {
            return;
        }
        let lines: Vec<TextDisplayLine> = self
            .lines
            .lock()
            .unwrap()
            .iter()
            .map(|line| TextDisplayLine {
                spans: vec![StyledSpan::plain(line.clone())],
                decoration: Default::default(),
                timestamp: None,
            })
            .collect();
        let display = TextDisplay {
            id: WidgetId::new("db:output-log"),
            lines,
            scroll_offset: 0,
            items_window: None,
            auto_scroll: true,
            max_lines: 0,
            has_focus: false,
            title: None,
            show_scrollbar: false,
        };
        backend.draw_dyn(rect, &display, &());
    }
}

// ─── App ─────────────────────────────────────────────────────────────────

pub struct DbClientApp {
    // Chrome / navigation
    workspace: Workspace,
    sidebar: Sidebar,
    expanded: HashSet<TreePath>,
    /// See [`DbClientApp::with_os_nerd_fonts_guess`].
    guess_nerd_fonts: bool,

    // Toolbar row / sidebar connection picker
    connection_names: Vec<String>,
    active_connection: usize,
    connection_combo: ComboBox,
    auto_run: bool,
    /// Tree vs. card-grid view of the Explorer panel's connections —
    /// see [`SidebarViewMode`]'s own doc.
    sidebar_view_mode: SidebarViewMode,

    // Editor + results
    focus: Focus,
    editor: TextInputState,
    active_table: Option<&'static str>,
    results_columns: Vec<Column>,
    results_rows: Vec<DataRow>,
    results_column_overrides: Vec<Option<f32>>,
    results_selected: Option<usize>,
    results_scroll: usize,
    info_scroll: ScrollView,
    last_run_ms: u32,
    split_main_ratio: f32,
    split_results_ratio: f32,
    /// `Some` while [`Self::run_query`]'s background task is in flight —
    /// see [`Self::query_running`]/[`Self::handle`]'s `task::recv` arm.
    /// Starting a new query cancels whatever this still holds: the old
    /// task's result, once it arrives, is recognisably stale
    /// (`TaskHandle::cancel`) rather than clobbering the newer one.
    query_task: Option<TaskHandle>,

    // Completions popup
    completions: Option<Completions>,

    // Ctrl+K overlay
    palette_open: bool,
    palette: Palette,

    // Schema diff / ER diagram tabs — both pure functions of the active
    // tab's id ([`TabKind`]'s own doc), so no per-tab content state is
    // needed beyond the pan/zoom the ER diagram tracks below.
    er_zoom: f32,
    er_pan_x: f32,
    er_pan_y: f32,
    er_dragging: bool,
    er_last_drag: Option<Point>,

    // Multi-statement query tab — the SQL/result sets are static mock
    // data ([`MULTI_QUERY_RESULT_SETS`]); only the two nested `SplitTree`
    // divider ratios are per-app state, mirroring `split_main_ratio`
    // above.
    multiquery_tab_seq: usize,
    multiquery_ratio_outer: f32,
    multiquery_ratio_inner: f32,
    multiquery_drag: DragState,

    // Performance tab
    perf_runs: Vec<PerfRun>,
    perf_run_seq: usize,
    /// Non-zero while simulating a benchmark "run" — see
    /// [`PERF_RUN_TICKS`].
    perf_pending_ticks: usize,
    perf_running: bool,
    /// `Spinner::frame_idx` while [`Self::perf_running`] — advanced once
    /// per tick, same as [`DbClientApp::ai_pending_ticks`]'s sibling
    /// state needs no per-primitive animation clock of its own.
    perf_spinner_frame: usize,

    // New Connection dialog
    dialog_open: bool,
    new_conn_name: String,
    new_conn_type_idx: usize,
    new_conn_host: String,
    new_conn_port: NumberInput,
    new_conn_user: String,
    new_conn_password: String,
    new_conn_ssl: bool,

    // Settings dialog — real draft + commit state, matching the Electron
    // reference's own `settings`/`settingsDraft` pair exactly: every
    // control below edits `settings_draft` only; `settings` (the
    // committed state) is untouched until Save copies the draft over it,
    // and Cancel simply drops the draft on the floor.
    settings_open: bool,
    settings: AppSettings,
    settings_draft: AppSettings,
    /// The real, standalone [`Select`] painted for the row-limit field —
    /// [`Self::export_format`]'s own convention (a field with no `Form`
    /// `FieldKind` embedding reuses the primitive directly rather than
    /// `FieldKind::Dropdown`'s separate popup implementation).
    settings_row_limit_select: Select,
    /// The real, standalone [`Switch`] painted for the auto-complete
    /// field — `Form` has no `FieldKind` that embeds one (see that
    /// primitive's own module doc: "additive... for a host that wants a
    /// toggle outside a form"), so it paints the same way
    /// [`Self::settings_row_limit_select`] does.
    settings_autocomplete_switch: Switch,
    settings_content_height: Cell<f32>,
    /// The label-column width [`Self::draw_settings_dialog`] last
    /// resolved from the live backend's chrome metrics — cached the same
    /// way [`Self::settings_content_height`] is, since [`Self::frame_tree`]
    /// has no backend handle to re-derive it with and the `Form`'s
    /// painted field layout must match what the routed `Form` resolves.
    settings_label_width_cache: Cell<f32>,
    settings_form_rect: Cell<Option<Rect>>,
    settings_row_limit_rect: Cell<Option<Rect>>,
    settings_autocomplete_rect: Cell<Option<Rect>>,

    // Application menu bar
    /// `File`/`Edit`/`View`/`Query`/`Help` — real on every backend:
    /// [`AppMenu`] installs it as the platform's own menu bar on a
    /// `BackendCaps::native_menu` backend (macOS) and paints a real
    /// in-window strip everywhere else (GTK, Win-GUI, TUI), through the
    /// same call either way (see [`Self::setup`]/[`Self::setup_shell`]).
    menu: AppMenu,
    menu_state: AppMenuState,
    menu_bar_rect: Cell<Option<Rect>>,
    /// Polled by [`ShellApp::take_requested_panel`] — set by
    /// [`Self::toggle_ai_panel`] (`View > Toggle AI Assistant`), the
    /// menu's own app-initiated equivalent of clicking the AI
    /// activity-bar icon.
    requested_panel: Option<WidgetId>,
    /// Toast text queued by a shell event (which has no backend); raised on the next tick.
    pending_toast: Option<String>,
    /// Last painted backend char width; lets descriptor builders pick pixel vs cell units.
    char_width_hint: Cell<f32>,
    /// Key presses queued by Edit-menu commands; routed to the focused widget after the event.
    injected_events: Vec<UiEvent>,
    /// Polled by [`ShellApp::take_requested_bottom_panel_tab`] — set by
    /// `View > Open Terminal`.
    requested_bottom_panel_tab: Option<WidgetId>,

    // AI assistant panel
    sidebar_panel: SidebarPanel,
    ai_chat: Chat,
    /// Non-zero while simulating the assistant's "thinking" delay — see
    /// [`AI_THINKING_TICKS`].
    ai_pending_ticks: usize,
    /// The user's message a pending reply was crafted for, delivered
    /// once [`Self::ai_pending_ticks`] reaches zero.
    ai_pending_user_text: Option<String>,
    /// Suggested-query chips for the latest assistant turn, if any —
    /// only ever the most recent reply's chips (see [`AiChip`]'s own doc
    /// on `Chat` having no per-historical-turn embedded-widget hook).
    ai_chips: Vec<AiChip>,
    /// Chip index currently under the pointer, live.
    ai_hover_chip_idx: Option<usize>,
    /// Countdown to showing [`Self::ai_hover_chip_idx`]'s popover.
    ai_hover_ticks: usize,
    /// Chip index whose popover is currently shown.
    ai_popover_chip_idx: Option<usize>,
    /// Countdown to dismissing [`Self::ai_popover_chip_idx`] after the
    /// pointer has left it.
    ai_dismiss_ticks: usize,
    /// Monotonic counter naming each ad-hoc query tab a suggested-query
    /// chip opens when no query tab is active — see
    /// [`Self::activate_ai_chip`].
    ai_query_tab_seq: usize,

    // Toast notifications
    toasts: Vec<ActiveToast>,
    toast_next_id: usize,

    last_event: String,

    // Last-painted rects, resolved fresh by `render_content` and reused
    // by `frame_tree` the same frame — the `Cell<Option<Rect>>` pattern
    // `workspace_demo.rs`'s `WorkspaceDemo::panel` already uses for
    // exactly this reason (routing needs the rect the last paint used).
    sidebar_rect: Cell<Option<Rect>>,
    tabs_rect: Cell<Option<Rect>>,
    cmd_center_rect: Cell<Option<Rect>>,
    toolbar_rect: Cell<Option<Rect>>,
    connection_combo_rect: Cell<Option<Rect>>,
    main_split_rect: Cell<Option<Rect>>,
    editor_rect: Cell<Option<Rect>>,
    results_split_rect: Cell<Option<Rect>>,
    table_rect: Cell<Option<Rect>>,
    info_scroll_rect: Cell<Option<Rect>>,
    completions_rect: Cell<Option<Rect>>,
    diff_view_rect: Cell<Option<Rect>>,
    er_band_rect: Cell<Option<Rect>>,
    er_reset_button_rect: Cell<Option<Rect>>,
    er_canvas_rect: Cell<Option<Rect>>,
    /// Rect `render_content` last gave the multi-statement query tab's
    /// `SplitTree` of result-set panes — `handle`'s own divider-drag
    /// hit-testing recomputes the tree's layout against this same rect
    /// (`SplitTreeApp`'s own convention), and `frame_tree` has no need
    /// for it since the tree's dividers are handled as raw, unrouted
    /// pointer events, same as the ER canvas's pan/zoom.
    multiquery_tree_rect: Cell<Option<Rect>>,
    /// Rect `render_content` last painted the Performance tab's "Run
    /// benchmark" button into — `frame_tree` needs this one (unlike the
    /// tree above) since the button is a real, routed `Button`.
    perf_run_button_rect: Cell<Option<Rect>>,
    /// Tree vs. grid view-toggle buttons' rects, above the Explorer
    /// panel's tree/grid content — see [`SidebarViewMode`].
    view_toggle_tree_rect: Cell<Option<Rect>>,
    view_toggle_grid_rect: Cell<Option<Rect>>,
    /// Rect `render_content` last gave the connections card-grid.
    connections_grid_rect: Cell<Option<Rect>>,
    /// Tile size `render_content` resolved for the connections grid from
    /// the live backend's chrome metrics — cached the same way as the
    /// rects above (and for the same reason: `IconGrid::tile_size` must
    /// match between the paint that resolved it and the later
    /// `frame_tree` push that routes clicks/keys against it, and
    /// `frame_tree` has no backend handle to re-derive it with).
    connections_grid_tile_size: Cell<Option<(f32, f32)>>,
    ai_chat_rect: Cell<Option<Rect>>,
    /// One rect per currently-visible chip button, parallel to
    /// [`DbClientApp::ai_chips`] (unused slots beyond `ai_chips.len()`
    /// stay `None`) — [`AI_MAX_CHIPS`] is the fixed capacity.
    ai_chip_rects: Vec<Cell<Option<Rect>>>,
    // The real backend viewport `render_content` last painted the dialog
    // and palette overlays into. `frame_tree` has no backend handle (see
    // `ShellApp::frame_tree`'s doc: "returns the rects the last
    // `render_content` painted the widgets into"), so an overlay that
    // paints itself at `backend.viewport().rect()` must cache that exact
    // rect here rather than reconstructing an approximation — `Dialog`'s
    // own layout centers within whatever rect it is given
    // (`box_x = viewport.x + (viewport.width - measure.width) * 0.5`), so
    // handing it a differently-sized rect at hit-test time than at paint
    // time silently misroutes every click inside the modal to the wrong
    // field.
    viewport_rect: Cell<Option<Rect>>,

    // ── Export wizard ────────────────────────────────────────────────────
    export_wizard_open: bool,
    export_step: ExportStep,
    export_table: String,
    export_row_count: usize,
    export_format: Select,
    export_destination: String,
    export_include_headers: bool,
    export_overwrite: bool,
    export_browse_open: bool,
    export_folder_picker: Option<FolderPicker>,
    /// `0..=100`, matching the Electron reference's own
    /// `ExportWizardData::progress`.
    export_progress_pct: u32,
    /// Non-zero while simulating the export "run" — see
    /// [`EXPORT_RUN_TICKS`], the same tick-driven delay pattern
    /// [`Self::perf_pending_ticks`] uses.
    export_pending_ticks: usize,
    /// The step-3 [`DialogContentSlot`] height resolved from the live
    /// backend's chrome metrics during `render_content` — cached the same
    /// way [`Self::connections_grid_tile_size`] is, since `frame_tree` has
    /// no backend handle to re-derive it with and the dialog's hit-tested
    /// geometry must match what was painted.
    export_content_height: Cell<f32>,
    export_format_select_rect: Cell<Option<Rect>>,
    export_browse_button_rect: Cell<Option<Rect>>,
    export_toggles_form_rect: Cell<Option<Rect>>,
    export_folder_picker_rect: Cell<Option<Rect>>,

    // ── Bottom panel: Output / Terminal ──────────────────────────────────
    /// Shared with the boxed [`OutputBottomPanelContent`] handed to
    /// [`ShellConfig::with_bottom_panel_config`] in [`Self::config`] — see
    /// [`TerminalMockState`]'s own doc on why this needs `Arc<Mutex<_>>`.
    output_log: Arc<Mutex<Vec<String>>>,
    /// Shared with the boxed [`TerminalBottomPanelContent`], likewise.
    terminal_state: Arc<Mutex<TerminalMockState>>,
    /// Mirrors the shell's own bottom-panel active tab — `render_content`
    /// has no hook that reports it directly (unlike
    /// [`BottomPanelEvent::TabActivated`], which [`Self::on_bottom_panel_event`]
    /// already observes), so the app tracks it itself to gate raw
    /// keystroke routing to the Terminal tab in [`ShellApp::handle`].
    bottom_panel_active_tab: String,
}

/// The pieces of a [`quadraui::TextInput`] this app owns across frames:
/// the multi-line SQL buffer plus the last-observed caret (see the
/// module doc's note on why this is an approximation).
struct TextInputState {
    lines: Vec<String>,
    cursor_line: usize,
    cursor_col: usize,
    has_focus: bool,
}

impl TextInputState {
    fn new(text: &str) -> Self {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let lines = if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        };
        let cursor_line = lines.len() - 1;
        let cursor_col = lines[cursor_line].chars().count();
        Self {
            lines,
            cursor_line,
            cursor_col,
            has_focus: true,
        }
    }

    fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn set_text(&mut self, text: String) {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        self.lines = if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        };
        self.cursor_line = self.lines.len() - 1;
        self.cursor_col = self.lines[self.cursor_line].chars().count();
    }

    /// The word at the end of the cursor line — what a completion popup
    /// filters candidates against.
    fn current_word(&self) -> String {
        self.lines
            .get(self.cursor_line)
            .map(|line| {
                line.rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .unwrap_or_default()
    }
}

impl DbClientApp {
    pub fn new() -> Self {
        let mut sidebar = Sidebar::from_defs(
            WidgetId::new(SIDEBAR_ID),
            &[SidebarSectionDef::new("connections", "CONNECTIONS")],
        );
        sidebar.navigation_mode = NavigationMode::Selection;
        sidebar.active_section = Some(0);

        let mut workspace = Workspace::new(WidgetId::new(TABS_ID));
        // Real active-tab indicator (quadraui#3435) -- TUI paints it as
        // an underline, GTK as a 2px top bar, matching the Electron
        // reference's own active-tab accent border.
        workspace.active_accent = Some(ACCENT_COLOR);

        let connection_names: Vec<String> =
            CONNECTIONS.iter().map(|c| c.name.to_string()).collect();
        let mut connection_combo =
            ComboBox::new(WidgetId::new(CONNECTION_COMBO_ID), connection_names.clone());
        connection_combo.text = connection_names[0].clone();
        connection_combo.committed = connection_names[0].clone();

        let mut ai_chat = Chat::new(WidgetId::new(AI_CHAT_ID));
        ai_chat.status = StyledText::plain("AI Assistant");
        ai_chat.submit_on_enter = true;
        ai_chat.hint = Some(StyledText::plain(
            "Enter to send · Shift+Enter for a newline",
        ));
        ai_chat.push_turn_markdown(ChatRole::Assistant, AI_GREETING, &app_theme());

        let mut perf_run_seq = 0usize;
        let perf_runs: Vec<PerfRun> = PERF_INITIAL_RUN_MS
            .iter()
            .map(|&ms| {
                perf_run_seq += 1;
                PerfRun {
                    id: perf_run_seq,
                    ms,
                }
            })
            .collect();

        let mut app = Self {
            workspace,
            sidebar,
            expanded: HashSet::new(),
            guess_nerd_fonts: false,
            connection_names,
            active_connection: 0,
            connection_combo,
            auto_run: false,
            sidebar_view_mode: SidebarViewMode::Tree,
            focus: Focus::Editor,
            editor: TextInputState::new(""),
            active_table: None,
            results_columns: Vec::new(),
            results_rows: Vec::new(),
            results_column_overrides: Vec::new(),
            results_selected: None,
            results_scroll: 0,
            info_scroll: ScrollView::new(WidgetId::new(INFO_SCROLL_ID), Rect::default(), 0.0),
            last_run_ms: 0,
            split_main_ratio: 0.45,
            split_results_ratio: 0.74,
            query_task: None,
            completions: None,
            er_zoom: 1.0,
            er_pan_x: ER_DEFAULT_PAN,
            er_pan_y: ER_DEFAULT_PAN,
            er_dragging: false,
            er_last_drag: None,
            multiquery_tab_seq: 0,
            multiquery_ratio_outer: 1.0 / 3.0,
            multiquery_ratio_inner: 0.5,
            multiquery_drag: DragState::new(),
            perf_runs,
            perf_run_seq,
            perf_pending_ticks: 0,
            perf_running: false,
            perf_spinner_frame: 0,
            palette_open: false,
            palette: Palette::default(),
            dialog_open: false,
            new_conn_name: String::new(),
            new_conn_type_idx: 1,
            new_conn_host: "localhost".into(),
            new_conn_port: {
                let mut p = NumberInput::new(WidgetId::new(FIELD_PORT), 1.0, 65535.0);
                p.value = 5432.0;
                p
            },
            new_conn_user: String::new(),
            new_conn_password: String::new(),
            new_conn_ssl: false,
            settings_open: false,
            settings: AppSettings::default(),
            settings_draft: AppSettings::default(),
            settings_row_limit_select: {
                let mut select = Select::new(
                    WidgetId::new(SETTINGS_ROW_LIMIT_SELECT_ID),
                    SETTINGS_ROW_LIMIT_OPTIONS
                        .iter()
                        .map(|n| format!("{n} rows"))
                        .collect(),
                );
                select.selected_idx = 1;
                select
            },
            settings_autocomplete_switch: {
                let mut switch = Switch::new(WidgetId::new(SETTINGS_AUTOCOMPLETE_SWITCH_ID));
                switch.value = true;
                switch
            },
            settings_content_height: Cell::new(0.0),
            settings_label_width_cache: Cell::new(0.0),
            settings_form_rect: Cell::new(None),
            settings_row_limit_rect: Cell::new(None),
            settings_autocomplete_rect: Cell::new(None),
            menu: build_app_menu(),
            menu_state: AppMenuState::default(),
            menu_bar_rect: Cell::new(None),
            requested_panel: None,
            pending_toast: None,
            char_width_hint: Cell::new(1.0),
            injected_events: Vec::new(),
            requested_bottom_panel_tab: None,
            sidebar_panel: SidebarPanel::Explorer,
            ai_chat,
            ai_pending_ticks: 0,
            ai_pending_user_text: None,
            ai_chips: Vec::new(),
            ai_hover_chip_idx: None,
            ai_hover_ticks: 0,
            ai_popover_chip_idx: None,
            ai_dismiss_ticks: 0,
            ai_query_tab_seq: 0,
            toasts: Vec::new(),
            toast_next_id: 0,
            last_event: "Ctrl+K: command palette | Ctrl+N: new connection | q: quit".into(),
            sidebar_rect: Cell::new(None),
            tabs_rect: Cell::new(None),
            cmd_center_rect: Cell::new(None),
            toolbar_rect: Cell::new(None),
            connection_combo_rect: Cell::new(None),
            main_split_rect: Cell::new(None),
            editor_rect: Cell::new(None),
            results_split_rect: Cell::new(None),
            table_rect: Cell::new(None),
            info_scroll_rect: Cell::new(None),
            completions_rect: Cell::new(None),
            diff_view_rect: Cell::new(None),
            er_band_rect: Cell::new(None),
            er_reset_button_rect: Cell::new(None),
            er_canvas_rect: Cell::new(None),
            multiquery_tree_rect: Cell::new(None),
            perf_run_button_rect: Cell::new(None),
            view_toggle_tree_rect: Cell::new(None),
            view_toggle_grid_rect: Cell::new(None),
            connections_grid_rect: Cell::new(None),
            connections_grid_tile_size: Cell::new(None),
            ai_chat_rect: Cell::new(None),
            ai_chip_rects: (0..AI_MAX_CHIPS).map(|_| Cell::new(None)).collect(),
            viewport_rect: Cell::new(None),
            export_wizard_open: false,
            export_step: ExportStep::Format,
            export_table: String::new(),
            export_row_count: 0,
            export_format: Select::new(
                WidgetId::new(EXPORT_FORMAT_SELECT_ID),
                vec!["CSV".into(), "JSON".into(), "SQL".into()],
            ),
            export_destination: DEFAULT_EXPORT_DESTINATION.into(),
            export_include_headers: true,
            export_overwrite: false,
            export_browse_open: false,
            export_folder_picker: None,
            export_progress_pct: 0,
            export_pending_ticks: 0,
            export_content_height: Cell::new(0.0),
            export_format_select_rect: Cell::new(None),
            export_browse_button_rect: Cell::new(None),
            export_toggles_form_rect: Cell::new(None),
            export_folder_picker_rect: Cell::new(None),
            output_log: Arc::new(Mutex::new(Vec::new())),
            terminal_state: Arc::new(Mutex::new(TerminalMockState::new())),
            bottom_panel_active_tab: BOTTOM_PANEL_OUTPUT_TAB.into(),
        };
        app.rebuild_sidebar_rows();
        app.open_table("users", true);
        app
    }

    /// Opts into guessing Nerd Font availability from the target OS at
    /// [`Self::setup`] — matching vimcode's own TUI entry point
    /// (`icons::set_nerd_fonts` resolved from `default_use_nerd_fonts`):
    /// Linux/macOS terminals commonly carry a patched Nerd Font, Windows
    /// terminal fonts (Consolas, Cascadia Mono) don't by default. Opt-in
    /// and off by default — only the real terminal runner
    /// (`examples/tui_db_client.rs`) should call this; headless tests
    /// build the app via plain [`Self::new`] and assert on specific
    /// fallback text (`"DB"`, `"TBL"`, the Grid-toggle label, …), which a
    /// guessed-on Nerd Font glyph would silently replace with a PUA
    /// codepoint the test harness can't render.
    pub fn with_os_nerd_fonts_guess(mut self) -> Self {
        self.guess_nerd_fonts = true;
        self
    }

    /// Takes `&self`, not a bare associated function, because the bottom
    /// panel's Output/Terminal tabs need to share this exact app
    /// instance's [`Self::output_log`]/[`Self::terminal_state`] —
    /// `Rc::clone`d into the `Box<dyn BackendWidget>` each tab carries —
    /// so that [`Self::handle`]/[`Self::tick`] mutating them is visible to
    /// the content the shell paints every frame. Every `examples/*_db_client.rs`
    /// runner (and every `tui_example_driver.rs` test) calls
    /// `DbClientApp::new()` first and then `app.config()`, never the
    /// other way around.
    pub fn config(&self) -> ShellConfig {
        ShellConfig::new(
            "quadraui SQL",
            vec![
                PanelDefinition {
                    id: WidgetId::new("panel:connections"),
                    // `"D"` is the plain-ASCII fallback `PanelDefinition::icon`
                    // widens to both glyph and fallback on its own (see that
                    // field's own doc) — the real Nerd-Font glyph is attached
                    // below via `with_panel_icon`, the same `database` codicon
                    // the sidebar tree's own connection rows already use (see
                    // `rebuild_sidebar_rows`).
                    icon: "D".into(),
                    tooltip: "Database Explorer".into(),
                    title: "EXPLORER".into(),
                },
                PanelDefinition {
                    id: WidgetId::new(AI_PANEL_ID),
                    // Real glyph attached below via `with_panel_icon`.
                    icon: "A".into(),
                    tooltip: "AI Assistant".into(),
                    title: "AI ASSISTANT".into(),
                },
                PanelDefinition {
                    id: WidgetId::new(PLACEHOLDER_SEARCH_ID),
                    icon: "F".into(),
                    tooltip: "Search".into(),
                    title: "SEARCH".into(),
                },
                PanelDefinition {
                    id: WidgetId::new(PLACEHOLDER_HISTORY_ID),
                    icon: "H".into(),
                    tooltip: "Query History".into(),
                    title: "QUERY HISTORY".into(),
                },
                PanelDefinition {
                    id: WidgetId::new(PLACEHOLDER_EXTENSIONS_ID),
                    icon: "E".into(),
                    tooltip: "Extensions".into(),
                    title: "EXTENSIONS".into(),
                },
            ],
        )
        .with_title_bar(1.5)
        .with_status_bar()
        .with_panel_icon(
            WidgetId::new("panel:connections"),
            Icon::codicon("database", "D").expect("bundled codicon"),
        )
        .with_panel_icon(
            WidgetId::new(AI_PANEL_ID),
            Icon::codicon("sparkle", "A").expect("bundled codicon"),
        )
        .with_panel_icon(
            WidgetId::new(PLACEHOLDER_SEARCH_ID),
            Icon::codicon("search", "F").expect("bundled codicon"),
        )
        .with_panel_icon(
            WidgetId::new(PLACEHOLDER_HISTORY_ID),
            Icon::codicon("history", "H").expect("bundled codicon"),
        )
        .with_panel_icon(
            WidgetId::new(PLACEHOLDER_EXTENSIONS_ID),
            Icon::codicon("extensions", "E").expect("bundled codicon"),
        )
        .with_bottom_items(vec![PanelDefinition {
            id: WidgetId::new(SETTINGS_PANEL_ID),
            icon: "S".into(),
            tooltip: "Settings".into(),
            title: "SETTINGS".into(),
        }])
        .with_panel_icon(
            WidgetId::new(SETTINGS_PANEL_ID),
            Icon::codicon("settings-gear", "S").expect("bundled codicon"),
        )
        .with_bottom_panel_config(BottomPanelConfig {
            tabs: vec![
                BottomPanelTab {
                    id: BOTTOM_PANEL_OUTPUT_TAB.into(),
                    label: "OUTPUT".into(),
                    closable: false,
                    badge: None,
                    content: Box::new(OutputBottomPanelContent {
                        lines: self.output_log.clone(),
                    }),
                },
                BottomPanelTab {
                    id: BOTTOM_PANEL_TERMINAL_TAB.into(),
                    label: "TERMINAL".into(),
                    closable: false,
                    badge: None,
                    content: Box::new(TerminalBottomPanelContent {
                        state: self.terminal_state.clone(),
                    }),
                },
            ],
            active_tab_id: BOTTOM_PANEL_OUTPUT_TAB.into(),
            maximised: false,
            height_fraction: 0.3,
        })
    }

    // ── Sidebar tree ────────────────────────────────────────────────────

    fn is_expanded(&self, path: &TreePath, default: bool) -> bool {
        if self.expanded.contains(path) {
            true
        } else if self.expanded.contains(&{
            let mut collapsed = path.clone();
            collapsed.push(u16::MAX); // sentinel never matches a real path
            collapsed
        }) {
            false
        } else {
            default
        }
    }

    fn rebuild_sidebar_rows(&mut self) {
        let mut rows = Vec::new();
        for (conn_idx, conn) in CONNECTIONS.iter().enumerate() {
            let conn_path: TreePath = vec![conn_idx as u16];
            let conn_expanded = self.is_expanded(&conn_path, true);
            rows.push(TreeRow {
                path: conn_path.clone(),
                indent: 0,
                icon: Some(Icon::codicon("database", "DB").expect("bundled codicon")),
                text: StyledText::plain(conn.name),
                badge: None,
                is_expanded: Some(conn_expanded),
                decoration: Decoration::Header,
                edit: None,
                actions: Vec::new(),
            });
            if !conn_expanded {
                continue;
            }
            let schema_path: TreePath = vec![conn_idx as u16, 0];
            let schema_expanded = self.is_expanded(&schema_path, true);
            rows.push(TreeRow {
                path: schema_path.clone(),
                indent: 1,
                icon: Some(Icon::codicon("folder", "DIR").expect("bundled codicon")),
                text: StyledText::plain(conn.schema),
                badge: None,
                is_expanded: Some(schema_expanded),
                decoration: Decoration::Normal,
                edit: None,
                actions: Vec::new(),
            });
            if !schema_expanded {
                continue;
            }
            for (table_idx, &table) in conn.tables.iter().enumerate() {
                let table_path: TreePath = vec![conn_idx as u16, 0, table_idx as u16];
                let selected = self.active_table == Some(table);
                rows.push(TreeRow {
                    path: table_path,
                    indent: 2,
                    icon: Some(Icon::codicon("table", "TBL").expect("bundled codicon")),
                    text: if selected {
                        StyledText::plain(format!("{table} *"))
                    } else {
                        StyledText::plain(table)
                    },
                    badge: None,
                    is_expanded: None,
                    decoration: Decoration::Normal,
                    edit: None,
                    actions: Vec::new(),
                });
            }
        }
        self.sidebar.set_rows(0, rows);
    }

    fn toggle_expand(&mut self, path: &TreePath) {
        if self.expanded.contains(path) {
            self.expanded.remove(path);
            let mut collapsed = path.clone();
            collapsed.push(u16::MAX);
            self.expanded.insert(collapsed);
        } else {
            let mut collapsed = path.clone();
            collapsed.push(u16::MAX);
            if self.expanded.remove(&collapsed) {
                // was explicitly collapsed; now explicitly expand
            }
            self.expanded.insert(path.clone());
        }
        self.rebuild_sidebar_rows();
    }

    /// Open (or switch to) a workspace tab for `table`, loading its mock
    /// rows into the results `DataTable` and, when `run_now`, immediately
    /// "running" the default `SELECT *` query — the double-click-a-table
    /// convention every SQL client shares.
    fn open_table(&mut self, table: &'static str, run_now: bool) {
        let tab_id = format!("table:{table}");
        let events = self
            .workspace
            .open(WorkspaceDoc::new(tab_id.clone(), table));
        self.workspace.activate(&tab_id);
        self.record_workspace(&events);
        self.active_table = Some(table);
        self.editor
            .set_text(format!("SELECT * FROM {table} LIMIT 100;"));
        self.rebuild_sidebar_rows();
        self.update_info_panel();
        if run_now {
            self.run_query_sync();
        }
    }

    fn record_workspace(&mut self, events: &[WorkspaceEvent]) {
        if let Some(ev) = events.first() {
            self.last_event = match ev {
                WorkspaceEvent::Opened { id, .. } => format!("opened {id}"),
                WorkspaceEvent::Activated { id, .. } => format!("switched to {id}"),
                WorkspaceEvent::Closed { id, .. } => format!("closed {id}"),
                WorkspaceEvent::Reordered { id, from, to } => {
                    format!("moved {id} from tab {from} to {to}")
                }
                _ => self.last_event.clone(),
            };
        }
    }

    // ── Query execution (mocked) ─────────────────────────────────────────

    fn table_named_in_query(&self) -> Option<&'static str> {
        let text = self.editor.text().to_lowercase();
        for conn in CONNECTIONS {
            for &table in conn.tables {
                if text.contains(table) {
                    return Some(table);
                }
            }
        }
        self.active_table
    }

    /// Whether [`Self::run_query`]'s background task is still in flight.
    fn query_running(&self) -> bool {
        self.query_task.is_some()
    }

    /// Fabricates `table`'s query result off the UI thread — pure data,
    /// no `self` — so [`Self::run_query`]'s background closure can call
    /// it with nothing captured but `table` itself. [`Self::apply_query_result`]
    /// turns this into the real `Column`/`DataRow` widgets back on the UI
    /// thread.
    fn mock_query(table: &'static str) -> QueryResult {
        let rows = rows_for(table);
        // Deterministic mock timing, scaled by result size, so repeat
        // runs on the same table don't visibly jitter.
        let run_ms = 4 + (rows.len() as u32) * 3;
        QueryResult {
            table,
            cols: columns_for(table),
            rows,
            run_ms,
        }
    }

    /// Applies a finished [`QueryResult`] — shared by [`Self::run_query_sync`]
    /// (instant, no background task) and the `task::recv` arm of
    /// [`Self::handle`] (the background-task result from [`Self::run_query`]).
    fn apply_query_result(&mut self, result: &QueryResult) {
        // `Flex(1.0)` on every column shares the table's width equally —
        // the pristine, never-resized look. `DataTable`'s own divider-drag
        // handling resolves the real reciprocal override vector once the
        // user drags any column, so this `Flex` declaration only ever
        // describes the initial state.
        self.results_columns = result
            .cols
            .iter()
            .map(|(name, _)| Column {
                detail: None,
                // Uppercase to match the Electron reference's header
                // styling (`data-table.css`'s `text-transform:
                // uppercase`) — the underlying column name stays
                // lowercase everywhere else (the sidebar tree, the
                // info panel, `rows_for`'s own lookups). Deliberately
                // not `Style::text_transform` here: `DataTable`'s paint
                // applies that one ambient value to both the header
                // title and every cell's own text (`paint_header`
                // line ~1482, `paint_cell` line ~1544), so scoping it
                // around the whole table's `draw_dyn` would uppercase
                // real row data too, not just the header.
                title: name.to_uppercase(),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            })
            .collect();
        self.results_rows = result
            .rows
            .iter()
            .map(|cells| DataRow {
                cells: cells.iter().cloned().map(StyledText::plain).collect(),
                decoration: Decoration::Normal,
            })
            .collect();
        // A resize the user made on a previous table's columns doesn't
        // carry over to a different table's own column set.
        self.results_column_overrides = vec![None; self.results_columns.len()];
        self.results_selected = if self.results_rows.is_empty() {
            None
        } else {
            Some(0)
        };
        self.results_scroll = 0;
        self.last_run_ms = result.run_ms;
        self.active_table = Some(result.table);
        self.update_info_panel();
        self.last_event = format!(
            "ran query on {}: {} rows in {}ms",
            result.table,
            self.results_rows.len(),
            self.last_run_ms
        );
        self.log_output(self.last_event.clone());
    }

    /// Runs the active query instantly, with no background task — the
    /// feel every call site other than the explicit "Run" action wants
    /// (the initial load, double-clicking a table, auto-run-on-edit):
    /// showing a "running…" state for a query that fabricates its mock
    /// rows in microseconds would just be a flicker.
    fn run_query_sync(&mut self) {
        let table = self.table_named_in_query().unwrap_or("users");
        let result = Self::mock_query(table);
        self.apply_query_result(&result);
    }

    /// Runs the active query through the background-task seam
    /// (`quadraui::task`) — the user-facing "Run" action: the toolbar
    /// button, Ctrl+Enter, and the "Run query" command-palette entry and
    /// menu command. Shows a "running…" state in the status bar
    /// immediately and returns without blocking; the rest of the UI
    /// stays responsive while [`Self::mock_query`] "runs" on another
    /// thread, and [`Self::handle`]'s `task::recv` arm applies the real
    /// result once it arrives as a `UiEvent::User`.
    fn run_query(&mut self, backend: &mut dyn Backend) {
        let table = self.table_named_in_query().unwrap_or("users");
        // A still-pending previous run is now stale — its result, once
        // it arrives, must not clobber this (newer) run's.
        if let Some(prev) = self.query_task.take() {
            prev.cancel();
        }
        self.query_task = Some(task::spawn(backend, move || {
            std::thread::sleep(QUERY_SIMULATED_DELAY);
            Self::mock_query(table)
        }));
        self.last_event = format!("running query on {table}…");
        self.log_output(self.last_event.clone());
    }

    fn format_sql(&mut self) {
        const KEYWORDS: &[&str] = &[
            "select", "from", "where", "order", "by", "limit", "insert", "into", "values",
            "update", "set", "delete", "join", "on", "group", "having", "and", "or", "not", "null",
            "as",
        ];
        for line in &mut self.editor.lines {
            let mut out = String::new();
            for (i, word) in line.split_whitespace().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                let lower = word.to_lowercase();
                let bare = lower.trim_end_matches(';');
                if KEYWORDS.contains(&bare) {
                    out.push_str(&lower[..bare.len()].to_uppercase());
                    out.push_str(&lower[bare.len()..]);
                } else {
                    out.push_str(word);
                }
            }
            *line = out;
        }
        self.last_event = "formatted SQL".into();
        self.log_output(self.last_event.clone());
    }

    fn update_info_panel(&mut self) {
        let len = self.active_table.map(|t| columns_for(t).len()).unwrap_or(0) as f32;
        self.info_scroll.content_len = len;
        self.info_scroll.clamp_offset();
    }

    // ── Completions ───────────────────────────────────────────────────

    fn completion_candidates(&self) -> Vec<CompletionItem> {
        let word = self.editor.current_word();
        if word.is_empty() {
            return Vec::new();
        }
        let needle = word.to_lowercase();
        all_identifiers()
            .into_iter()
            .filter(|(name, _)| {
                name.to_lowercase().starts_with(&needle) && name.to_lowercase() != needle
            })
            .take(8)
            .map(|(name, kind)| CompletionItem {
                label: StyledText::plain(name),
                detail: Some(StyledText::plain(match kind {
                    CompletionKind::Keyword => "keyword",
                    CompletionKind::Struct => "table",
                    _ => "column",
                })),
                documentation: None,
                kind,
                icon: None,
            })
            .collect()
    }

    fn refresh_completions(&mut self) {
        if !self.editor.has_focus {
            self.completions = None;
            return;
        }
        let items = self.completion_candidates();
        if items.is_empty() {
            self.completions = None;
            return;
        }
        let popup = Completions {
            id: WidgetId::new(COMPLETIONS_ID),
            items,
            has_focus: false,
            ..Completions::default()
        };
        self.completions = Some(popup);
    }

    fn accept_completion(&mut self, idx: usize) {
        let Some(popup) = &self.completions else {
            return;
        };
        let Some(item) = popup.items.get(idx) else {
            return;
        };
        let word = self.editor.current_word();
        let replacement = styled_text_plain(&item.label);
        if let Some(line) = self.editor.lines.get_mut(self.editor.cursor_line) {
            let trimmed_len = line.len().saturating_sub(word.len());
            line.truncate(trimmed_len);
            line.push_str(&replacement);
            line.push(' ');
            self.editor.cursor_col = line.chars().count();
        }
        self.completions = None;
        self.last_event = format!("inserted {replacement}");
    }

    // ── Schema diff / ER diagram tabs ───────────────────────────────────

    /// What kind of content the active [`Workspace`] tab shows — see
    /// [`TabKind`]'s own doc.
    fn active_tab_kind(&self) -> TabKind {
        match self.workspace.active_id() {
            Some(id) if id == ER_DIAGRAM_TAB_ID => TabKind::ErDiagram,
            Some(id) if id == PERF_TAB_ID => TabKind::Performance,
            Some(id) if id.starts_with(SCHEMA_DIFF_ID_PREFIX) => TabKind::SchemaDiff,
            Some(id) if id.starts_with(MULTI_QUERY_ID_PREFIX) => TabKind::MultiQuery,
            _ => TabKind::Query,
        }
    }

    /// The table name a [`SCHEMA_DIFF_ID_PREFIX`]-prefixed tab id names,
    /// or `None` if no such tab is active.
    fn active_diff_table(&self) -> Option<String> {
        self.workspace
            .active_id()
            .and_then(|id| id.strip_prefix(SCHEMA_DIFF_ID_PREFIX))
            .map(str::to_string)
    }

    /// Opens (or switches to) a "Diff: `<table>`" tab comparing `table`'s
    /// schema between two mock connections — reached from the sidebar's
    /// right-click "Compare schema..." (any table row) and the Ctrl+K
    /// palette's "Compare schema..." (the active query tab's own table,
    /// never a hardcoded one — see the module doc on the bug this
    /// mirrors-and-fixes from the Electron reference). A no-op for a
    /// name [`columns_for`] doesn't recognise.
    fn open_schema_diff_tab(&mut self, table: &str) {
        if columns_for(table).is_empty() {
            return;
        }
        let tab_id = format!("{SCHEMA_DIFF_ID_PREFIX}{table}");
        let events = self
            .workspace
            .open(WorkspaceDoc::new(tab_id.clone(), format!("Diff: {table}")));
        self.workspace.activate(&tab_id);
        self.record_workspace(&events);
        self.last_event = format!("comparing schema for {table}");
    }

    /// Opens (or switches to) the singleton ER diagram tab.
    fn open_er_diagram_tab(&mut self) {
        let events = self
            .workspace
            .open(WorkspaceDoc::new(ER_DIAGRAM_TAB_ID, "ER Diagram"));
        self.workspace.activate(ER_DIAGRAM_TAB_ID);
        self.record_workspace(&events);
        self.last_event = "opened ER diagram".into();
    }

    /// Opens a *new* multi-statement query tab — unlike the ER diagram
    /// above, this always creates another tab rather than reusing one,
    /// matching the Electron reference's own `openMultiQueryTab`.
    fn open_multiquery_tab(&mut self) {
        self.multiquery_tab_seq += 1;
        let tab_id = format!("{MULTI_QUERY_ID_PREFIX}{}", self.multiquery_tab_seq);
        let events = self
            .workspace
            .open(WorkspaceDoc::new(tab_id.clone(), "Multi-statement Query"));
        self.workspace.activate(&tab_id);
        self.record_workspace(&events);
        self.last_event = "opened multi-statement query tab".into();
    }

    /// Opens (or switches to) the singleton Performance tab.
    fn open_perf_tab(&mut self) {
        let events = self
            .workspace
            .open(WorkspaceDoc::new(PERF_TAB_ID, "Performance"));
        self.workspace.activate(PERF_TAB_ID);
        self.record_workspace(&events);
        self.last_event = "opened performance tab".into();
    }

    /// Starts the simulated benchmark "run" — a no-op while one is
    /// already pending, matching `PerformanceView::runBenchmark`'s own
    /// `if (this.running) return;` guard. Arms a tick wake so
    /// [`ShellApp::tick`] can count it down, same as
    /// [`DbClientApp::push_toast`].
    fn start_perf_run(&mut self, backend: &mut dyn Backend) {
        if self.perf_running {
            return;
        }
        self.perf_running = true;
        self.perf_pending_ticks = PERF_RUN_TICKS;
        self.perf_spinner_frame = 0;
        self.last_event = "running benchmark".into();
        backend.request_frame_in(AI_TICK_INTERVAL);
    }

    /// Delivers the simulated run: appends a new bar
    /// ([`mock_next_run_ms`]) and evicts the oldest past
    /// [`PERF_MAX_RUNS`] — matches `mock/performance.ts::appendRun`.
    fn finish_perf_run(&mut self) {
        let ms = mock_next_run_ms(&self.perf_runs);
        self.perf_run_seq += 1;
        self.perf_runs.push(PerfRun {
            id: self.perf_run_seq,
            ms,
        });
        if self.perf_runs.len() > PERF_MAX_RUNS {
            self.perf_runs.remove(0);
        }
        self.perf_running = false;
        self.last_event = format!("benchmark run complete: {ms}ms");
    }

    // ── Connections grid (sidebar list/grid toggle) ─────────────────────

    /// Card content for [`Self::build_connections_grid`] — icon, name,
    /// type and stat line, matching the Electron reference's own
    /// `sidebar.ts::renderGrid` card markup exactly in substance.
    /// [`IconGridItem::detail`] is never painted anywhere in this crate
    /// (only read for its accessibility value — confirmed by grep; no
    /// backend's `paint_tile_icon_label` call passes it through), so a
    /// separate name/type/stat typography a card widget would give isn't
    /// a real capability here. Rather than invent per-tile extra-text
    /// painting around that gap (which would mean guessing at
    /// `IconGrid`'s own internal label-band geometry instead of using
    /// a documented one), every field folds into the one label `IconGrid`
    /// actually wraps across up to two lines — a real primitive
    /// capability, just carrying more than a typical one-word filename.
    fn connections_grid_items() -> Vec<IconGridItem> {
        CONNECTIONS
            .iter()
            .enumerate()
            .map(|(i, conn)| {
                let ssl = if conn.ssl { "SSL" } else { "No SSL" };
                let tables = conn.tables.len();
                let noun = if tables == 1 { "table" } else { "tables" };
                IconGridItem {
                    id: WidgetId::new(format!("{CONNECTIONS_GRID_ID}:{i}")),
                    icon: Icon::codicon("database", "DB").expect("bundled codicon"),
                    image: None,
                    label: StyledText::plain(format!(
                        "{} — {} · {tables} {noun} · {ssl}",
                        conn.name, conn.conn_type
                    )),
                    detail: None,
                    decoration: Decoration::Normal,
                }
            })
            .collect()
    }

    /// Tile size for the connections grid — wider than `IconGrid`'s own
    /// filename-sized default (see `icon_grid.rs::default_tile_size`)
    /// since a card's label carries a whole name/type/stat line, not a
    /// short filename. On a pixel backend this gives
    /// `paint_tile_icon_label` (a real two-line wrap) enough room to show
    /// most of it; on TUI, `IconGrid::paint_cells`'s own "TUI story" caps
    /// every tile at one label row regardless of height (see that
    /// method's own doc), so the type/stat half of the label truncates
    /// away at a typical sidebar width — [`Self::connections_grid_items`]'s
    /// own doc calls this gap out rather than working around it with a
    /// second, non-standard label row this primitive's TUI painter
    /// doesn't have.
    fn connections_tile_size(backend: &dyn Backend) -> (f32, f32) {
        let lh = backend.chrome_line_height();
        if lh <= 1.0 {
            (26.0, 2.0)
        } else {
            (backend.char_width() * 20.0, lh * 6.0)
        }
    }

    fn build_connections_grid(&self) -> IconGrid {
        IconGrid {
            id: WidgetId::new(CONNECTIONS_GRID_ID),
            items: Self::connections_grid_items(),
            selected_idx: self
                .active_connection
                .min(CONNECTIONS.len().saturating_sub(1)),
            has_focus: true,
            scroll_offset: 0,
            tile_size: self.connections_grid_tile_size.get(),
        }
    }

    /// One of the two view-toggle buttons above the Explorer panel's
    /// tree/grid content — `Primary` when `mode` is the active
    /// [`SidebarViewMode`], `Secondary` otherwise, the same
    /// active/inactive contrast [`DbClientApp::build_er_reset_button`]'s
    /// sibling controls already use. Icon-only (empty label, a tooltip
    /// carries the name), matching the Electron reference's own
    /// icon-only `sidebar__view-btn`. `"list-unordered"` is a real,
    /// verified bundled codicon (quadraui#3430); there is still no
    /// dedicated "grid view" glyph in the bundled font (confirmed by
    /// the same issue) — `"table"` stands in as the closest existing
    /// icon to a structured/grid layout, the same "nearest literal
    /// icon, not a same-named match" convention `codicon_names.rs`'s own
    /// doc already uses for a few other concepts.
    fn build_view_toggle_button(&self, mode: SidebarViewMode) -> quadraui::Button {
        let (id, icon_name, ascii_fallback, tooltip) = match mode {
            SidebarViewMode::Tree => (VIEW_TOGGLE_TREE_ID, "list-unordered", "L", "List view"),
            SidebarViewMode::Grid => (VIEW_TOGGLE_GRID_ID, "table", "G", "Grid view"),
        };
        let mut button = quadraui::Button::new(WidgetId::new(id), "");
        button.icon = Some(Icon::codicon(icon_name, ascii_fallback).expect("bundled codicon"));
        button.tooltip = Some(tooltip.into());
        button.variant = if self.sidebar_view_mode == mode {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        button
    }

    /// Clicking a connections-grid card does what clicking the same
    /// connection in the tree does: select it (mirroring the active
    /// connection the sidebar header's `ComboBox` tracks) and expand its
    /// tables — see the module's "Connections grid" doc.
    fn select_connection_from_grid(&mut self, idx: usize) {
        let Some(conn) = CONNECTIONS.get(idx) else {
            return;
        };
        self.active_connection = idx;
        let name = conn.name.to_string();
        self.connection_combo.committed = name.clone();
        self.connection_combo.text = name.clone();
        let conn_path: TreePath = vec![idx as u16];
        if !self.is_expanded(&conn_path, true) {
            self.toggle_expand(&conn_path);
        }
        self.last_event = format!("selected {name}");
    }

    // ── Multi-statement query tab ────────────────────────────────────────

    /// The nested two-way `SplitTree` of result-set panes — pre-order
    /// `split_index` 0 is the outer split ([`Self::multiquery_ratio_outer`]),
    /// 1 is the inner one ([`Self::multiquery_ratio_inner`]) — same
    /// nesting shape as the Electron reference's own `MultiQueryView`
    /// constructor (an outer `Split` pairing the first result set
    /// against an inner `Split` of the other two).
    fn build_multiquery_tree(&self) -> SplitTree {
        let leaf = |i: usize| SplitTree::leaf(WidgetId::new(format!("multiquery:leaf:{i}")));
        match MULTI_QUERY_RESULT_SETS.len() {
            0 => leaf(0),
            1 => leaf(0),
            2 => SplitTree::split(
                SplitDirection::Vertical,
                self.multiquery_ratio_outer,
                leaf(0),
                leaf(1),
            ),
            _ => SplitTree::split(
                SplitDirection::Vertical,
                self.multiquery_ratio_outer,
                leaf(0),
                SplitTree::split(
                    SplitDirection::Vertical,
                    self.multiquery_ratio_inner,
                    leaf(1),
                    leaf(2),
                ),
            ),
        }
    }

    /// One pane's chrome: a non-interactive `MultiSectionView` header
    /// ("`Result Set N — table` · `K` rows", matching
    /// `multi-query-view.ts::buildPane`'s own label text) above a
    /// `Custom` body — the real "host paints in `body_bounds`" mechanism
    /// [`SectionBody::Custom`]'s own doc describes, not a hand-rolled
    /// label bar: [`Self::build_multiquery_table`] paints the real
    /// `DataTable` into the body bounds this view's own layout resolves.
    /// `allow_collapse`/`show_chevron` are both off — the reference's own
    /// pane label isn't clickable either, so this doesn't give it a
    /// collapse affordance the Electron shape never had.
    fn build_multiquery_pane_msv(&self, idx: usize, set: &MultiQueryResultSet) -> MultiSectionView {
        let rows = set.rows.len();
        let noun = if rows == 1 { "row" } else { "rows" };
        MultiSectionView {
            id: WidgetId::new(format!("db:multiquery:msv:{idx}")),
            sections: vec![Section {
                id: format!("multiquery-pane-{idx}"),
                header: SectionHeader {
                    icon: None,
                    title: StyledText::plain(format!("{} · {rows} {noun}", set.label)),
                    badge: None,
                    actions: Vec::new(),
                    show_chevron: false,
                },
                body: SectionBody::Custom(WidgetId::new(format!("db:multiquery:table:{idx}"))),
                aux: None,
                size: SectionSize::EqualShare,
                collapsed: false,
                min_size: None,
                max_size: None,
            }],
            active_section: None,
            axis: MsvAxis::Vertical,
            allow_resize: false,
            allow_collapse: false,
            scroll_mode: ScrollMode::PerSection,
            has_focus: false,
            panel_scroll: 0.0,
        }
    }

    /// The pane's own results `DataTable` — same `row_height`/
    /// `cell_padding_x` fields as [`Self::build_table`], per the issue's
    /// own instruction to reuse them. Read-only: like the Electron
    /// reference's own mini `DataTable` instances in `buildPane`
    /// (`onSelect: () => {}, onColumnResize: () => {}`), this is never
    /// pushed into [`ShellApp::frame_tree`] — nothing here is interactive
    /// on either side of the port.
    fn build_multiquery_table(idx: usize, set: &MultiQueryResultSet) -> DataTable {
        DataTable {
            id: WidgetId::new(format!("db:multiquery:table:{idx}")),
            columns: set
                .columns
                .iter()
                .map(|name| Column {
                    detail: None,
                    // Same uppercase-header match as `build_table`'s own
                    // results columns — this reuses the shared
                    // `DataTable` widget, the same one Electron's CSS
                    // class applies `text-transform: uppercase` to.
                    title: name.to_uppercase(),
                    width: ColumnWidth::Flex(1.0),
                    align: ColumnAlign::Left,
                })
                .collect(),
            rows: set
                .rows
                .iter()
                .map(|cells| DataRow {
                    cells: cells.iter().map(|c| StyledText::plain(*c)).collect(),
                    decoration: Decoration::Normal,
                })
                .collect(),
            selected_idx: None,
            selection_mode: SelectionMode::Single,
            selected_indices: Vec::new(),
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: true,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: vec![None; set.columns.len()],
            footer: None,
            bordered: true,
            striped: true,
            glyphs: None,
            row_height: Some(22.0),
            cell_padding_x: Some(1.0),
            editing: None,
        }
    }

    // ── Performance tab ───────────────────────────────────────────────────

    fn build_perf_run_button(&self) -> quadraui::Button {
        let mut button = quadraui::Button::new(
            WidgetId::new(PERF_RUN_BUTTON_ID),
            if self.perf_running {
                "Running..."
            } else {
                "Run benchmark"
            },
        );
        button.variant = ButtonVariant::Primary;
        button.disabled = self.perf_running;
        button
    }

    /// Bar chart of [`Self::perf_runs`] — `ChartKind::Bar`'s own module
    /// doc calls it "vertical bar chart with category labels"; `Chart`
    /// has no per-bar custom-string label field (only `x_ticks`, an
    /// index/`x_range`-derived tick count — confirmed against
    /// `chart.rs`), so this drives `x_range` from the run history's own
    /// first/last ids (always consecutive integers — see
    /// [`PerfRun::id`]'s own doc) with one tick per bar. `x_ticks` counts
    /// *intervals*, not points (`N` yields `N + 1` evenly-spaced tick
    /// marks — confirmed against `chart.rs`'s own
    /// `x_ticks_default_to_data_index_when_x_range_is_none` test: `x_ticks:
    /// 2` over 5 points yields fracs `[0, 0.5, 1]`, 3 marks), so one fewer
    /// interval than the run count is exactly enough to land one mark on
    /// every bar's own real run id — a real, documented use of `x_range`,
    /// not a per-bar label feature the primitive doesn't have.
    fn build_perf_chart(&self) -> Chart {
        let data: Vec<f64> = self.perf_runs.iter().map(|r| r.ms as f64).collect();
        let first_id = self.perf_runs.first().map(|r| r.id).unwrap_or(1) as f64;
        let last_id = self.perf_runs.last().map(|r| r.id).unwrap_or(1) as f64;
        Chart {
            id: WidgetId::new(PERF_CHART_ID),
            kind: ChartKind::Bar,
            series: vec![Series {
                label: "Query timing".into(),
                data,
                color: Some(ACCENT_COLOR),
                fill: false,
            }],
            x_label: Some("Run".into()),
            y_label: Some("ms".into()),
            y_range: None,
            x_range: Some((first_id, last_id)),
            show_legend: false,
            y_ticks: Some(4),
            x_ticks: Some(self.perf_runs.len().saturating_sub(1).max(1)),
            show_grid: true,
            hovered_point: None,
            crosshair_x: None,
        }
    }

    /// The two mock-connection labels a [`DbClientApp::build_schema_diff_view`]
    /// compares `table` between: the connection that actually owns
    /// `table` in [`CONNECTIONS`] as the left/original side, and the
    /// other connection as the right/proposed side.
    fn schema_diff_labels(table: &str) -> (String, String) {
        let left = CONNECTIONS
            .iter()
            .find(|c| c.tables.contains(&table))
            .map(|c| c.name.to_string())
            .unwrap_or_else(|| CONNECTIONS[0].name.to_string());
        let right = CONNECTIONS
            .iter()
            .map(|c| c.name.to_string())
            .find(|name| *name != left)
            .unwrap_or_else(|| "proposed".to_string());
        (left, right)
    }

    /// Restores the ER diagram's pan/zoom to its initial, auto-fit view
    /// — the "Reset view" affordance.
    fn reset_er_view(&mut self) {
        self.er_zoom = 1.0;
        self.er_pan_x = ER_DEFAULT_PAN;
        self.er_pan_y = ER_DEFAULT_PAN;
    }

    /// The scale that fits [`ER_TABLES`]'s whole design-space bounding
    /// box into `rect`, before [`DbClientApp::er_zoom`] is applied —
    /// what makes the same static mock layout read sensibly both as a
    /// large GUI canvas and as TUI's much smaller cell grid, with no
    /// backend-specific branch.
    fn er_base_scale(&self, rect: Rect) -> f32 {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return 1.0;
        }
        // Text and rows have a fixed pixel size on a pixel backend, so
        // below this the cards' content overruns their (scaled) spacing
        // and the tables paint over each other. The initial view starts
        // at this legible floor even when it can't show everything —
        // pan and zoom reach the rest.
        let pixel_floor = if self.char_width_hint.get() > 2.0 {
            ER_PIXEL_BASE_SCALE_FLOOR
        } else {
            0.0
        };
        (rect.width / ER_DESIGN_WIDTH)
            .min(rect.height / ER_DESIGN_HEIGHT)
            .max(pixel_floor)
            // A floor, not just a zero-guard: on a small TUI pane the
            // raw fit ratio can be small enough that table text and
            // box borders lose their separation entirely in the
            // braille grid. 0.1 is the smallest value this file's own
            // driver probes (120x40, a typical small terminal) still
            // render every table's title/columns/key markers legibly
            // at — below it, content overflows the pane rather than
            // becoming unreadable in place.
            //
            // Deliberately not raised further: this floor only matters
            // when the natural fit ratio is already *below* it, i.e.
            // exactly when the pane is too small to comfortably hold
            // the diagram — raising the floor directly increases
            // overflow in precisely that case. Confirmed concretely:
            // at 0.12 a card's whole-cell-aligned fast paths (crisp
            // border, solid header fill) started missing their own
            // clip-containment check against this driver's 120x40
            // canvas and silently fell back to the braille degrade.
            // Making the diagram genuinely roomier needs either a
            // bigger pane or interactive zoom (`er_zoom`, already
            // wired to scroll), not a bigger floor here.
            .max(0.1)
    }

    /// [`DbClientApp::er_base_scale`] combined with the user's own
    /// [`DbClientApp::er_zoom`] — the one multiplier every design-space
    /// coordinate is actually scaled by.
    fn er_effective_scale(&self, rect: Rect) -> f32 {
        (self.er_base_scale(rect) * self.er_zoom).max(0.01)
    }

    /// Maps a design-space point to the canvas-LOCAL point a `DrawOp`
    /// should actually use: scale by [`DbClientApp::er_effective_scale`],
    /// then translate by the current pan offset. `Canvas` itself owns no
    /// transform ([`Canvas`]'s own module doc) — this is the one
    /// function every `DrawOp` coordinate in [`DbClientApp::build_er_canvas`]
    /// goes through, so pan/zoom can never desync between what's painted
    /// and (were hit-testing ever added per-shape) what's clicked.
    fn er_to_local(&self, rect: Rect, design: Point) -> Point {
        let s = self.er_effective_scale(rect);
        Point::new(design.x * s + self.er_pan_x, design.y * s + self.er_pan_y)
    }

    /// Zooms by `wheel_delta_y` anchored at `position` (a viewport-space
    /// point) — the point under the cursor stays fixed, same anchored-zoom
    /// formula the Electron reference's `onWheel` uses.
    fn zoom_er_at(&mut self, rect: Rect, position: Point, wheel_delta_y: f32) {
        let local = Point::new(position.x - rect.x, position.y - rect.y);
        let base = self.er_base_scale(rect);
        let old_scale = (base * self.er_zoom).max(0.01);
        let world_x = (local.x - self.er_pan_x) / old_scale;
        let world_y = (local.y - self.er_pan_y) / old_scale;

        let factor = (1.0 + wheel_delta_y * 0.08).clamp(0.85, 1.15);
        self.er_zoom = (self.er_zoom * factor).clamp(ER_MIN_SCALE, ER_MAX_SCALE);

        let new_scale = (base * self.er_zoom).max(0.01);
        self.er_pan_x = local.x - world_x * new_scale;
        self.er_pan_y = local.y - world_y * new_scale;
    }

    // ── Palette (Ctrl+K) ─────────────────────────────────────────────────

    fn palette_actions(&self) -> Vec<&'static str> {
        let mut actions = vec![
            "Run query",
            "Format SQL",
            "New connection",
            "Compare schema...",
            "Open ER diagram",
            "New Query (multi-statement)",
            "Open Performance tab",
            EXPORT_PALETTE_LABEL,
            "Toggle AI Assistant",
            "Open Terminal",
        ];
        for conn in CONNECTIONS {
            for &table in conn.tables {
                actions.push(table);
            }
        }
        actions
    }

    fn open_palette(&mut self) {
        let palette = Palette {
            id: WidgetId::new(PALETTE_ID),
            title: "Go to anywhere".into(),
            has_focus: true,
            items: self
                .palette_actions()
                .into_iter()
                .map(|label| PaletteItem {
                    text: StyledText::plain(label),
                    detail: None,
                    icon: None,
                    match_positions: Vec::new(),
                    depth: 0,
                    expandable: false,
                    expanded: false,
                })
                .collect(),
            ..Palette::default()
        };
        self.palette = palette;
        self.palette_open = true;
        self.last_event = "command palette open".into();
    }

    fn run_palette_action(&mut self, label: &str, backend: &mut dyn Backend) {
        match label {
            "Run query" => self.run_query(backend),
            "Format SQL" => self.format_sql(),
            "New connection" => self.open_new_connection_dialog(),
            // Targets whichever table the active query tab is actually
            // showing, never a hardcoded name — the real bug the
            // Electron reference found and fixed for this same command
            // (it used to always diff "users" regardless of context).
            "Compare schema..." => {
                let table = self.active_table.unwrap_or("users").to_string();
                self.open_schema_diff_tab(&table);
            }
            "Open ER diagram" => self.open_er_diagram_tab(),
            "New Query (multi-statement)" => self.open_multiquery_tab(),
            "Open Performance tab" => self.open_perf_tab(),
            EXPORT_PALETTE_LABEL => self.try_open_export_wizard(backend),
            "Toggle AI Assistant" => self.toggle_ai_panel(),
            "Open Terminal" => self.open_terminal_tab(),
            table => {
                let table: Option<&'static str> = CONNECTIONS
                    .iter()
                    .flat_map(|c| c.tables.iter())
                    .find(|&&t| t == table)
                    .copied();
                if let Some(table) = table {
                    self.open_table(table, true);
                }
            }
        }
        self.palette_open = false;
    }

    // ── New Connection dialog ────────────────────────────────────────────

    fn open_new_connection_dialog(&mut self) {
        self.new_conn_name.clear();
        self.new_conn_type_idx = 1;
        self.new_conn_host = "localhost".into();
        self.new_conn_port.value = 5432.0;
        self.new_conn_user.clear();
        self.new_conn_password.clear();
        self.new_conn_ssl = false;
        self.dialog_open = true;
        self.last_event = "new connection dialog open".into();
    }

    fn build_new_connection_form(&self) -> Form {
        let type_options = vec![
            RadioOption::new(WidgetId::new("conn-type:sqlite"), "SQLite"),
            RadioOption::new(WidgetId::new("conn-type:postgres"), "Postgres"),
            RadioOption::new(WidgetId::new("conn-type:mysql"), "MySQL"),
        ];
        let mut type_group = RadioGroup::new(WidgetId::new(FIELD_TYPE), type_options);
        type_group.selected = Some(self.new_conn_type_idx);
        // One row — `( ) SQLite  (•) Postgres  ( ) MySQL` — as in the reference.
        type_group.inline = true;

        Form {
            id: WidgetId::new("db:new-connection-form"),
            fields: vec![
                FormField {
                    id: WidgetId::new(FIELD_NAME),
                    label: StyledText::plain("Name"),
                    kind: FieldKind::TextInput {
                        value: self.new_conn_name.clone(),
                        placeholder: "My database".into(),
                        cursor: Some(self.new_conn_name.len()),
                        selection_anchor: None,
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_TYPE),
                    label: StyledText::plain("Type"),
                    kind: FieldKind::RadioGroup(type_group),
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_HOST),
                    label: StyledText::plain("Host"),
                    kind: FieldKind::TextInput {
                        value: self.new_conn_host.clone(),
                        placeholder: "localhost".into(),
                        cursor: Some(self.new_conn_host.len()),
                        selection_anchor: None,
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_PORT),
                    label: StyledText::plain("Port"),
                    kind: FieldKind::NumberInput(self.new_conn_port.clone()),
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_USER),
                    label: StyledText::plain("User"),
                    kind: FieldKind::TextInput {
                        value: self.new_conn_user.clone(),
                        placeholder: "postgres".into(),
                        cursor: Some(self.new_conn_user.len()),
                        selection_anchor: None,
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_PASSWORD),
                    label: StyledText::plain("Password"),
                    kind: FieldKind::PasswordInput {
                        value: self.new_conn_password.clone(),
                        placeholder: String::new(),
                        cursor: Some(self.new_conn_password.len()),
                        mask_char: '\u{2022}',
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_SSL),
                    label: StyledText::plain("Use SSL"),
                    kind: FieldKind::Toggle {
                        value: self.new_conn_ssl,
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
            ],
            focused_field: None,
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            // `FormSpacing::padding` would add outer breathing room here,
            // but `Dialog::measure_generic_inner`'s `input_h` (and its
            // cell-layout counterpart) reserve only one `padding`'s worth
            // of extra height while `Form::layout`'s own content box
            // consumes `padding * 2.0` (`content_height = viewport_height
            // - pad * 2.0`) — confirmed empirically: even `padding: 1.0`
            // clips the SSL toggle, the form's last field row, off the
            // dialog in the TUI driver test. That shortfall is a quadraui
            // bug in `Dialog`'s own measurement, not something this app
            // can work around, so this stays `Default::default()`.
            spacing: Default::default(),
        }
    }

    fn build_dialog(&self) -> FormDialog {
        FormDialog::new(WidgetId::new(DIALOG_ID), "New Connection")
            .with_body(vec![StyledText::plain(
                "Configure a new database connection.",
            )])
            .with_buttons(vec![
                DialogButton {
                    id: WidgetId::new(DIALOG_CANCEL),
                    label: "Cancel".into(),
                    is_default: false,
                    is_cancel: true,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new(DIALOG_CONNECT),
                    label: "Connect".into(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    // The accent-filled primary action, as in the reference.
                    spec: Some(ButtonSpec::new("Connect")),
                },
            ])
    }

    fn with_form(dialog: FormDialog, form: Form) -> FormDialog {
        let mut dialog = dialog;
        dialog.form = Some(form);
        dialog
    }

    /// Dim the full viewport behind a modal, before painting it.
    /// `Dialog`'s cell painter only clears the cells inside its *own*
    /// box — correct for stacking modals among themselves, but it
    /// leaves whatever this app already painted underneath (the sidebar,
    /// the toolbar, the SQL editor's box border) visible everywhere the
    /// modal's own box doesn't cover, which reads wrong for a modal and
    /// also lets unrelated chrome bleed into the dialog's own row.
    /// Reuses `StatusBar`'s own cell painter for the fill — it already
    /// washes its whole given rect with its first segment's background
    /// before drawing anything else (see `primitives/status_bar.rs`'s
    /// cell `paint_cells`) — rather than reaching for `CellSurface`
    /// directly.
    fn draw_modal_backdrop(backend: &mut dyn Backend, viewport: Rect) {
        let lh = backend.line_height();
        if lh <= 0.0 || viewport.height <= 0.0 {
            return;
        }
        // On a pixel backend this dim is a genuine alpha blend over whatever
        // the app already painted (see `PaintSurface::surface_fill_rect`'s
        // native fill call on each backend); on TUI a terminal cell has no
        // alpha channel at all, so the alpha is simply dropped and the
        // backdrop paints fully opaque there, same as before.
        let bg = backend.theme().surface_bg.with_alpha(0.45);
        let mut row = 0usize;
        let mut y = viewport.y;
        let end = viewport.y + viewport.height;
        while y < end {
            let bar = StatusBar {
                id: WidgetId::new(format!("db:dialog-backdrop:{row}")),
                left_segments: vec![StatusBarSegment {
                    text: String::new(),
                    fg: bg,
                    bg,
                    bold: false,
                    action_id: None,
                }],
                right_segments: vec![],
            };
            backend.draw_dyn(Rect::new(viewport.x, y, viewport.width, lh), &bar, &());
            y += lh;
            row += 1;
        }
    }

    /// [`Self::export_format`], as painted and routed. Left with
    /// `focused: false` (its `Select::new` default): setting it `true`
    /// forces the option popup to render open on every frame (see
    /// [`Select::popups`]'s own doc — "shows while *either* the app sets
    /// `focused` *or* `SelectState`'s own `open` latch is set"), which on
    /// a pixel backend visually overlaps the dialog's Cancel/Next button
    /// row below it; `Select` already opens its own popup on a real
    /// click or Enter/Space, so no app-level forcing is needed. Shared by
    /// [`Self::draw_export_wizard`] (paint) and [`Self::frame_tree`]
    /// (routing), which must push the exact same descriptor so
    /// hit-testing agrees with what was painted.
    fn export_select_widget(&self) -> Select {
        self.export_format.clone()
    }

    /// Paints the export wizard's modal chrome (via
    /// [`Self::build_export_dialog`]) and, into the
    /// [`DialogInput::ContentSlot`] hole that leaves, whichever real
    /// widget(s) the current [`ExportStep`] needs — a [`Select`] (step
    /// 1), a "Browse..." [`quadraui::Button`] plus a small options
    /// [`Form`] or, while browsing, a real [`FolderPicker`] (step 2), or
    /// a [`ProgressBar`] (step 3). Caches every sub-widget's rect the
    /// same way every other overlay in this file does, so
    /// [`Self::frame_tree`] (which has no backend handle) can register
    /// the identical bounds for routing.
    fn draw_export_wizard(&self, backend: &mut dyn Backend, viewport: Rect) {
        let row_h = backend.chrome_line_height().max(1.0);
        let content_height = row_h * self.export_content_rows();
        self.export_content_height.set(content_height);

        let dialog = self.build_export_dialog(content_height);
        backend.draw_dyn(viewport, &dialog, &());
        let dialog_layout = backend.layout_primitive(viewport, &dialog);

        self.export_format_select_rect.set(None);
        self.export_browse_button_rect.set(None);
        self.export_toggles_form_rect.set(None);
        self.export_folder_picker_rect.set(None);

        let Some(input_bounds) = dialog_layout.layout.input_bounds else {
            return;
        };

        match self.export_step {
            ExportStep::Format => {
                self.export_format_select_rect.set(Some(input_bounds));
                backend.draw_dyn(input_bounds, &self.export_select_widget(), &());
            }
            ExportStep::Destination if self.export_browse_open => {
                self.export_folder_picker_rect.set(Some(input_bounds));
                if let Some(picker) = &self.export_folder_picker {
                    backend.draw_dyn(input_bounds, picker, &());
                }
            }
            ExportStep::Destination => {
                let browse_w = (input_bounds.width * 0.3).max(10.0 * backend.char_width().max(1.0));
                let browse_rect = Rect::new(input_bounds.x, input_bounds.y, browse_w, row_h);
                self.export_browse_button_rect.set(Some(browse_rect));
                let mut browse_button =
                    quadraui::Button::new(WidgetId::new(EXPORT_BROWSE_BUTTON_ID), "Browse...");
                browse_button.variant = ButtonVariant::Secondary;
                backend.draw_dyn(browse_rect, &browse_button, &());

                let form_rect = Rect::new(
                    input_bounds.x,
                    input_bounds.y + row_h,
                    input_bounds.width,
                    (input_bounds.height - row_h).max(0.0),
                );
                self.export_toggles_form_rect.set(Some(form_rect));
                backend.draw_dyn(form_rect, &self.build_export_options_form(), &());
            }
            ExportStep::Progress => {
                let bar = ProgressBar {
                    id: WidgetId::new("db:export-progress"),
                    label: if self.export_progress_pct >= 100 {
                        "Done".to_string()
                    } else {
                        format!("Exporting... {}%", self.export_progress_pct)
                    },
                    value: Some(self.export_progress_pct as f32 / 100.0),
                    frame_idx: 0,
                    cancellable: false,
                    accent: None,
                };
                backend.draw_dyn(input_bounds, &bar, &());
            }
        }
    }

    fn apply_new_connection_form_event(&mut self, event: FormEvent) {
        match event {
            FormEvent::TextInputChanged { id, value } => match id.as_str() {
                FIELD_NAME => self.new_conn_name = value,
                FIELD_HOST => self.new_conn_host = value,
                FIELD_USER => self.new_conn_user = value,
                _ => {}
            },
            FormEvent::NumberChanged { value, .. } | FormEvent::NumberCommitted { value, .. } => {
                self.new_conn_port.value = value;
            }
            FormEvent::NumberDraftChanged { draft, .. } => {
                self.new_conn_port.draft = Some(draft);
            }
            FormEvent::RadioChanged { selected, .. } => {
                self.new_conn_type_idx = selected;
            }
            FormEvent::ToggleChanged { value, .. } => {
                self.new_conn_ssl = value;
            }
            _ => {}
        }
    }

    /// Connection-type labels, indexed the same way the dialog's
    /// `RadioGroup` options are (`build_new_connection_form`'s
    /// `type_options`) — shared so [`Self::connect_new_connection`]
    /// names a type the same way the form offered it.
    const CONNECTION_TYPE_LABELS: [&'static str; 3] = ["SQLite", "Postgres", "MySQL"];

    fn connect_new_connection(&mut self, backend: &mut dyn Backend) {
        if self.new_conn_name.trim().is_empty() {
            self.last_event = "connection needs a name".into();
            self.push_toast("Connection needs a name", ToastSeverity::Error, backend);
            return;
        }
        self.dialog_open = false;

        // Every field the dialog collected feeds the connection's own
        // display label, not just its name — otherwise the type
        // `RadioGroup`, the host/port `NumberInput`, user and SSL toggle
        // round-trip their own click/keystroke events and then have no
        // effect on anything the app actually does once "Connect" is
        // pressed.
        let type_label = Self::CONNECTION_TYPE_LABELS
            .get(self.new_conn_type_idx)
            .copied()
            .unwrap_or("Postgres");
        let host = self.new_conn_host.trim();
        let port = self.new_conn_port.value.round() as i64;
        let user = self.new_conn_user.trim();
        let user_prefix = if user.is_empty() {
            String::new()
        } else {
            format!("{user}@")
        };
        let ssl_suffix = if self.new_conn_ssl { ", SSL" } else { "" };
        // The password's own text never belongs in a rendered label —
        // only whether one was set, same as the SSL toggle above.
        let auth_suffix = if self.new_conn_password.is_empty() {
            ""
        } else {
            ", auth"
        };
        let label = format!(
            "{} ({type_label} {user_prefix}{host}:{port}{ssl_suffix}{auth_suffix})",
            self.new_conn_name.trim(),
        );

        self.connection_names.push(label.clone());
        self.connection_combo.options = self.connection_names.clone();
        self.active_connection = self.connection_names.len() - 1;
        self.connection_combo.committed = label.clone();
        self.connection_combo.text = label.clone();
        self.last_event = format!("connected: {label}");
        self.log_output(self.last_event.clone());
        // `last_event` above is set on every action this app takes but
        // never actually painted anywhere (there is no status-bar
        // segment or other chrome that reads it) — a real toast is a
        // visible upgrade for this one action specifically, matching the
        // Electron reference's own `toast(\`Connected: ${label}\`,
        // "success")` fallback confirmation after `onConnect`.
        self.push_toast(
            format!("Connected: {label}"),
            ToastSeverity::Success,
            backend,
        );
    }

    // ── Settings dialog ────────────────────────────────────────────────

    /// Opens the dialog with a fresh draft copy of the last-saved
    /// settings — the same `settingsDraft = { ...settings }` convention
    /// the Electron reference's own `openSettingsDialog` uses, and the
    /// same draft/commit split [`Self::open_new_connection_dialog`]
    /// already follows in this file.
    fn open_settings_dialog(&mut self) {
        self.dialog_open = false;
        self.palette_open = false;
        self.export_wizard_open = false;
        self.settings_draft = self.settings.clone();
        // The standalone `Select`/`Switch` draft widgets have no `Form`
        // row of their own to re-derive their displayed value from each
        // frame (unlike `Self::build_settings_form`'s `Toggle`/`TextArea`
        // fields, which always read straight from `settings_draft`) —
        // they carry their own `selected_idx`/`value`, so re-syncing them
        // from the fresh draft here is what makes a Cancel'd edit not
        // reappear the next time the dialog opens.
        self.settings_row_limit_select.selected_idx = SETTINGS_ROW_LIMIT_OPTIONS
            .iter()
            .position(|&n| n == self.settings_draft.row_limit)
            .unwrap_or(1);
        self.settings_autocomplete_switch.value = self.settings_draft.auto_complete;
        self.settings_open = true;
        self.last_event = "settings dialog open".into();
    }

    /// Cancel, Escape, and an outside/backdrop click (`Dialog`'s own
    /// `onDismiss` via `Dialog::cancel_button_id`) all route here: the
    /// draft is simply dropped, since nothing ever wrote it back into
    /// `Self::settings`.
    fn close_settings_dialog(&mut self) {
        self.settings_open = false;
        self.last_event = "settings cancelled".into();
    }

    fn save_settings_dialog(&mut self, backend: &mut dyn Backend) {
        self.settings = self.settings_draft.clone();
        self.settings_open = false;
        self.last_event = "settings saved".into();
        self.push_toast("Settings saved", ToastSeverity::Success, backend);
    }

    /// Rows the settings dialog's [`DialogContentSlot`] needs, in
    /// backend-agnostic row units — one each for the standalone
    /// [`Select`]/[`Switch`] rows, plus [`Self::build_settings_form`]'s
    /// own field count (word wrap, line numbers, a 2-row connection
    /// string [`FieldKind::TextArea`]).
    fn settings_content_rows(&self) -> f32 {
        2.0 + 2.0 + 3.0
    }

    /// The settings dialog's modal chrome: title, body text and
    /// Cancel/Save buttons, and a [`DialogInput::ContentSlot`] reserving
    /// `content_height` for [`Self::draw_settings_dialog`] to paint
    /// into — the same "app owns step state, composes `Dialog` directly"
    /// call [`Self::build_export_dialog`] already makes for the same
    /// reason: two of this dialog's fields (the row-limit [`Select`],
    /// the auto-complete [`Switch`]) are real standalone primitives with
    /// no `Form` `FieldKind` of their own, so a plain `FormDialog` can't
    /// host them.
    fn build_settings_dialog(&self, content_height: f32) -> Dialog {
        Dialog {
            id: WidgetId::new(SETTINGS_DIALOG_ID),
            title: StyledText::plain("Settings"),
            body: vec![StyledText::plain("Changes take effect when you save.")],
            buttons: vec![
                DialogButton {
                    id: WidgetId::new(SETTINGS_CANCEL),
                    label: "Cancel".into(),
                    is_default: false,
                    is_cancel: true,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new(SETTINGS_SAVE),
                    label: "Save".into(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
            ],
            severity: None,
            vertical_buttons: false,
            table: None,
            input: Some(DialogInput::ContentSlot(DialogContentSlot {
                height: Some(content_height),
                width: None,
            })),
        }
    }

    /// Shared label-column width for every row in the settings dialog —
    /// the standalone [`Select`]/[`Switch`] rows (painted with a small
    /// [`StatusBar`] label, since neither has a `Form` row to align to)
    /// and [`Self::build_settings_form`]'s own fields (via its
    /// `label_width`) all use this exact value, so the dialog's whole
    /// label column lines up in one line, matching the Electron
    /// reference's own settings form layout.
    fn settings_label_width(&self, backend: &dyn Backend) -> f32 {
        // Wide enough for "Connection string", the longest label, plus
        // breathing room — the same fixed-chars-times-`char_width`
        // sizing `Self::draw_export_wizard`'s own Browse button rect
        // uses for the same reason (no label-measuring primitive to
        // reach for here).
        18.0 * backend.char_width().max(1.0)
    }

    /// Paints `label` as a left-aligned row of chrome-colored text at
    /// `rect` — the small, already-used-in-this-file trick
    /// [`Self::draw_modal_backdrop`] reuses [`StatusBar`] for (a
    /// `StatusBar`'s cell painter washes its whole given rect with its
    /// first segment's own colors before drawing anything else), applied
    /// here to give the standalone [`Select`]/[`Switch`] rows a label
    /// column without a `Form` row to paint one for them.
    fn draw_settings_row_label(backend: &mut dyn Backend, rect: Rect, label: &str) {
        let bar = StatusBar {
            id: WidgetId::new(format!("db:settings-label:{label}")),
            left_segments: vec![StatusBarSegment {
                text: format!(" {label}"),
                fg: backend.theme().surface_fg,
                bg: backend.theme().surface_bg,
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        };
        backend.draw_dyn(rect, &bar, &());
    }

    /// The row-limit [`Select`], as painted and routed — mirrors
    /// [`Self::export_select_widget`]'s own doc on why this is a method
    /// rather than reading [`Self::settings_row_limit_select`] directly
    /// at both call sites: [`Self::draw_settings_dialog`] (paint) and
    /// [`ShellApp::frame_tree`] (routing) must push the exact same
    /// descriptor so hit-testing agrees with what was painted.
    fn settings_row_limit_widget(&self) -> Select {
        self.settings_row_limit_select.clone()
    }

    fn settings_autocomplete_widget(&self) -> Switch {
        self.settings_autocomplete_switch.clone()
    }

    /// The [`Form`] hosting the word-wrap/line-numbers checkboxes and
    /// the connection-string-template [`FieldKind::TextArea`] — real
    /// `FieldKind`s the same way [`Self::build_export_options_form`]'s
    /// own toggles are, since `Form` already has a `FieldKind` for a
    /// checkbox (`Toggle`, "the standalone form of... `Checkbox`") and
    /// for a multi-line text field (`TextArea`), so no standalone
    /// primitive is needed for either.
    ///
    /// The row-limit/auto-complete rows above this form in the dialog
    /// are *not* fields of it: `Form` has no `FieldKind` that embeds a
    /// [`Select`] or a [`Switch`] (see [`Self::settings_row_limit_widget`]'s
    /// own doc), so those two paint and route as standalone widgets
    /// instead, in [`Self::draw_settings_dialog`].
    fn build_settings_form(&self, label_w: f32) -> Form {
        Form {
            id: WidgetId::new(SETTINGS_FORM_ID),
            fields: vec![
                FormField {
                    id: WidgetId::new(FIELD_SETTINGS_WORD_WRAP),
                    label: StyledText::plain("Word wrap"),
                    kind: FieldKind::Toggle {
                        value: self.settings_draft.word_wrap,
                    },
                    hint: StyledText::plain("Wrap long lines in the SQL editor"),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_SETTINGS_LINE_NUMBERS),
                    label: StyledText::plain("Line numbers"),
                    kind: FieldKind::Toggle {
                        value: self.settings_draft.line_numbers,
                    },
                    hint: StyledText::plain("Show the editor's line-number gutter"),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_SETTINGS_CONN_STRING),
                    label: StyledText::plain("Connection string"),
                    kind: FieldKind::TextArea {
                        value: self.settings_draft.conn_string.clone(),
                        placeholder: DEFAULT_CONN_STRING_TEMPLATE.into(),
                        cursor: Some(self.settings_draft.conn_string.len()),
                        visible_rows: 2,
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
            ],
            focused_field: None,
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: Some(label_w),
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        }
    }

    /// Paints the settings dialog's modal chrome (via
    /// [`Self::build_settings_dialog`]) and, into the
    /// [`DialogInput::ContentSlot`] hole that leaves: the row-limit
    /// [`Select`] and auto-complete [`Switch`] as their own top rows,
    /// then [`Self::build_settings_form`] underneath — the same "cache
    /// every sub-widget's rect so `Self::frame_tree` (no backend handle)
    /// can register the identical bounds for routing" convention
    /// [`Self::draw_export_wizard`] already follows.
    fn draw_settings_dialog(&self, backend: &mut dyn Backend, viewport: Rect) {
        let row_h = backend.chrome_line_height().max(1.0);
        let content_height = row_h * self.settings_content_rows();
        self.settings_content_height.set(content_height);

        let dialog = self.build_settings_dialog(content_height);
        backend.draw_dyn(viewport, &dialog, &());
        let dialog_layout = backend.layout_primitive(viewport, &dialog);

        self.settings_row_limit_rect.set(None);
        self.settings_autocomplete_rect.set(None);
        self.settings_form_rect.set(None);

        let Some(input_bounds) = dialog_layout.layout.input_bounds else {
            return;
        };

        let label_w = self
            .settings_label_width(backend)
            .min(input_bounds.width * 0.6);
        self.settings_label_width_cache.set(label_w);

        // `Self::build_settings_form`'s fields paint first, then the two
        // standalone rows — deliberately not Electron's own top-to-bottom
        // field order: `Select::popups` floats its open option list
        // anchored directly below the field on a pixel backend
        // (`Select`'s own module doc; a cell grid has no such popup, see
        // `Self::settings_row_limit_widget`'s own doc), so putting the
        // row-limit field last means that popup opens over the dialog's
        // own empty space below it rather than over the Word wrap/Line
        // numbers/Connection string rows a middle position would cover.
        let form_h = (input_bounds.height - row_h * 2.0).max(0.0);
        let form_rect = Rect::new(input_bounds.x, input_bounds.y, input_bounds.width, form_h);
        self.settings_form_rect.set(Some(form_rect));
        backend.draw_dyn(form_rect, &self.build_settings_form(label_w), &());

        let autocomplete_y = input_bounds.y + form_h;
        let autocomplete_label = Rect::new(input_bounds.x, autocomplete_y, label_w, row_h);
        let autocomplete_control = Rect::new(
            input_bounds.x + label_w,
            autocomplete_y,
            (input_bounds.width - label_w).max(0.0),
            row_h,
        );
        Self::draw_settings_row_label(backend, autocomplete_label, "Auto-complete");
        self.settings_autocomplete_rect
            .set(Some(autocomplete_control));
        backend.draw_dyn(
            autocomplete_control,
            &self.settings_autocomplete_widget(),
            &(),
        );

        let row_limit_y = autocomplete_y + row_h;
        let row_limit_label = Rect::new(input_bounds.x, row_limit_y, label_w, row_h);
        let row_limit_control = Rect::new(
            input_bounds.x + label_w,
            row_limit_y,
            (input_bounds.width - label_w).max(0.0),
            row_h,
        );
        Self::draw_settings_row_label(backend, row_limit_label, "Row limit");
        self.settings_row_limit_rect.set(Some(row_limit_control));
        backend.draw_dyn(row_limit_control, &self.settings_row_limit_widget(), &());
    }

    // ── Export wizard ────────────────────────────────────────────────────

    /// Whether the active workspace tab is a query tab with results to
    /// export — the same guard the Electron reference's own
    /// `openExportWizard` applies before showing the wizard
    /// (`tab.kind !== "query" || !tab.results || tab.results.rows.length
    /// === 0` → bail with a toast instead).
    fn active_query_tab_has_results(&self) -> bool {
        self.active_tab_kind() == TabKind::Query && !self.results_rows.is_empty()
    }

    /// Opens the export wizard at step 1, or — mirroring the Electron
    /// reference's own guard exactly — shows an info toast and leaves it
    /// closed when the active tab has no results to export. Reached from
    /// the toolbar's "Export" button and Ctrl+K's "Export results...".
    fn try_open_export_wizard(&mut self, backend: &mut dyn Backend) {
        if !self.active_query_tab_has_results() {
            self.push_toast(
                "Run a query with results first",
                ToastSeverity::Info,
                backend,
            );
            return;
        }
        self.dialog_open = false;
        self.palette_open = false;
        self.export_wizard_open = true;
        self.export_step = ExportStep::Format;
        self.export_table = self.active_table.unwrap_or("results").to_string();
        self.export_row_count = self.results_rows.len();
        self.export_format = Select::new(
            WidgetId::new(EXPORT_FORMAT_SELECT_ID),
            vec!["CSV".into(), "JSON".into(), "SQL".into()],
        );
        self.export_destination = DEFAULT_EXPORT_DESTINATION.into();
        self.export_include_headers = true;
        self.export_overwrite = false;
        self.export_browse_open = false;
        self.export_folder_picker = None;
        self.export_progress_pct = 0;
        self.export_pending_ticks = 0;
        self.last_event = "export wizard open".into();
    }

    fn export_filename(&self) -> String {
        format!(
            "{}.{}",
            self.export_table,
            export_extension(self.export_format.selected_idx)
        )
    }

    fn export_destination_preview(&self) -> String {
        format!(
            "{}/{}",
            self.export_destination.trim_end_matches('/'),
            self.export_filename()
        )
    }

    /// Rows the step-2 [`DialogContentSlot`] needs, in backend-agnostic
    /// row units — [`Self::export_content_height`] converts this to the
    /// backend's own units (see that field's own doc).
    fn export_content_rows(&self) -> f32 {
        match self.export_step {
            ExportStep::Format => 2.0,
            ExportStep::Destination => {
                if self.export_browse_open {
                    9.0
                } else {
                    4.0
                }
            }
            ExportStep::Progress => 2.0,
        }
    }

    /// The export wizard's modal chrome: title, per-step body text and
    /// buttons, and a [`DialogInput::ContentSlot`] reserving
    /// `content_height` for [`Self::draw_export_wizard_content`] to paint
    /// into — the same "no ready-made wizard container, so the app owns
    /// step state and composes `Dialog` directly" call this module's own
    /// doc on the export wizard makes. `content_height` is resolved by
    /// the caller (see [`Self::export_content_height`]'s own doc on why
    /// `render_content` and `frame_tree` must agree on the exact value).
    fn build_export_dialog(&self, content_height: f32) -> Dialog {
        let plural = if self.export_row_count == 1 { "" } else { "s" };
        let body = match self.export_step {
            ExportStep::Format => vec![StyledText::plain(format!(
                "Export {} row{plural} from \"{}\".",
                self.export_row_count, self.export_table
            ))],
            ExportStep::Destination => vec![
                StyledText::plain(format!(
                    "Export {} row{plural} from \"{}\".",
                    self.export_row_count, self.export_table
                )),
                StyledText::plain(format!(
                    "Destination: {}",
                    self.export_destination_preview()
                )),
            ],
            ExportStep::Progress => vec![
                StyledText::plain(format!(
                    "Format: {}",
                    export_format_label(self.export_format.selected_idx)
                )),
                StyledText::plain(format!(
                    "Destination: {}",
                    self.export_destination_preview()
                )),
                StyledText::plain(format!("Rows: {}", self.export_row_count)),
            ],
        };
        let buttons = match self.export_step {
            ExportStep::Format => vec![
                DialogButton {
                    id: WidgetId::new(EXPORT_CANCEL),
                    label: "Cancel".into(),
                    is_default: false,
                    is_cancel: true,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new(EXPORT_NEXT),
                    label: "Next".into(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
            ],
            ExportStep::Destination => vec![
                DialogButton {
                    id: WidgetId::new(EXPORT_BACK),
                    label: "Back".into(),
                    is_default: false,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
                DialogButton {
                    id: WidgetId::new(EXPORT_START),
                    label: "Export".into(),
                    is_default: true,
                    is_cancel: false,
                    tint: None,
                    spec: None,
                },
            ],
            // A single no-op button, matching the Electron reference's
            // own `{ id: "exporting", onClick: () => {} }` — the run
            // always finishes (and closes the wizard) via `Self::tick`,
            // never via this button.
            ExportStep::Progress => vec![DialogButton {
                id: WidgetId::new(EXPORT_EXPORTING),
                label: if self.export_progress_pct >= 100 {
                    "Done".into()
                } else {
                    "Exporting...".into()
                },
                is_default: false,
                is_cancel: false,
                tint: None,
                spec: None,
            }],
        };
        Dialog {
            id: WidgetId::new(EXPORT_DIALOG_ID),
            title: StyledText::plain("Export results"),
            body,
            buttons,
            severity: None,
            vertical_buttons: false,
            table: None,
            input: Some(DialogInput::ContentSlot(DialogContentSlot {
                height: Some(content_height),
                width: None,
            })),
        }
    }

    /// The small [`Form`] hosting step 2's two options checkboxes — a
    /// `FieldKind::Toggle` row paints as a real checkbox (see
    /// [`quadraui::Checkbox`]'s own doc: "the standalone form of
    /// `FieldKind::Toggle`"), the same control the New Connection
    /// dialog's own SSL field already uses, reused here rather than
    /// hand-painting two standalone checkboxes plus their own labels.
    fn build_export_options_form(&self) -> Form {
        Form {
            id: WidgetId::new(EXPORT_FORM_ID),
            fields: vec![
                FormField {
                    id: WidgetId::new(FIELD_EXPORT_HEADERS),
                    label: StyledText::plain("Include column headers"),
                    kind: FieldKind::Toggle {
                        value: self.export_include_headers,
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
                FormField {
                    id: WidgetId::new(FIELD_EXPORT_OVERWRITE),
                    label: StyledText::plain("Overwrite if exists"),
                    kind: FieldKind::Toggle {
                        value: self.export_overwrite,
                    },
                    hint: StyledText::default(),
                    disabled: false,
                    validation: None,
                    label_position: None,
                    label_align: None,
                    label_width: None,
                    tab_index: None,
                    control_width: None,
                    min_control_width: None,
                    row_align: None,
                },
            ],
            focused_field: None,
            scroll_offset: 0,
            has_focus: true,
            label_position: Default::default(),
            label_align: Default::default(),
            label_width: None,
            control_width: Default::default(),
            min_control_width: None,
            spacing: Default::default(),
        }
    }

    /// Opens the destination [`FolderPicker`] rooted near the wizard's
    /// current (possibly `~`-prefixed) destination string — the real
    /// composition this app reaches for instead of the Electron
    /// reference's own fake 3-preset-folder "Browse..." dropdown (see
    /// `quadraui/examples/common/folder_picker_app.rs`'s pattern).
    fn open_export_browse(&mut self) {
        let root = expand_tilde(&self.export_destination);
        self.export_folder_picker = Some(FolderPicker::rooted_at(root, Vec::new()));
        self.export_browse_open = true;
    }

    /// Starts the simulated export "run": advances to step 3 and arms a
    /// tick wake, the same `request_frame_in` pattern
    /// [`Self::start_perf_run`] already uses.
    fn start_export_run(&mut self, backend: &mut dyn Backend) {
        self.export_step = ExportStep::Progress;
        self.export_progress_pct = 0;
        self.export_pending_ticks = EXPORT_RUN_TICKS;
        backend.request_frame_in(AI_TICK_INTERVAL);
    }

    /// Delivers the finished export: closes the wizard and shows the
    /// success toast, matching the Electron reference's own
    /// `finishExportWizard`.
    fn finish_export_wizard(&mut self, backend: &mut dyn Backend) {
        let filename = self.export_filename();
        let row_count = self.export_row_count;
        self.export_wizard_open = false;
        self.last_event = format!("exported {row_count} rows to {filename}");
        self.log_output(self.last_event.clone());
        self.push_toast(
            format!("Exported {row_count} rows to {filename}"),
            ToastSeverity::Success,
            backend,
        );
    }

    // ── Bottom panel: Output / Terminal ─────────────────────────────────

    /// Appends one line to the Output tab's log — read every frame by
    /// [`OutputBottomPanelContent::render`] through the shared
    /// [`Self::output_log`]. Takes `&self` (not `&mut self`): the log
    /// itself is interior-mutable, so call sites that only otherwise hold
    /// an immutable borrow don't need one just for this.
    fn log_output(&self, line: impl Into<String>) {
        let mut lines = self.output_log.lock().unwrap();
        lines.push(line.into());
        if lines.len() > OUTPUT_LOG_MAX_LINES {
            lines.remove(0);
        }
    }

    // ── SQL file drop ────────────────────────────────────────────────────

    fn load_sql_file(&mut self, path: &PathBuf) {
        match std::fs::read_to_string(path) {
            Ok(contents) => {
                self.editor.set_text(contents);
                self.last_event = format!("loaded {}", path.display());
            }
            Err(err) => {
                self.last_event = format!("failed to load {}: {err}", path.display());
            }
        }
    }

    // ── AI assistant panel ──────────────────────────────────────────────

    /// Handles a submitted message from the AI panel's composer: echoes
    /// it as a `User` turn, clears the input, and queues the canned
    /// reply (delivered after [`AI_THINKING_TICKS`] by
    /// [`Self::deliver_ai_reply`]) — same shape as `chat_demo.rs`'s own
    /// `ChatEvent::Submit` handling.
    fn send_ai_message(&mut self, text: String, backend: &mut dyn Backend) {
        if text.trim().is_empty() || self.ai_chat.busy {
            self.ai_chat.clear_input();
            return;
        }
        self.ai_chat
            .push_turn(ChatRole::User, StyledText::plain(text.clone()));
        self.ai_chat.clear_input();
        self.ai_chat.busy = true;
        self.ai_pending_user_text = Some(text);
        self.ai_pending_ticks = AI_THINKING_TICKS;
        self.ai_chips.clear();
        for r in &self.ai_chip_rects {
            r.set(None);
        }
        self.ai_hover_chip_idx = None;
        self.ai_popover_chip_idx = None;
        self.ai_dismiss_ticks = 0;
        backend.request_frame_in(AI_TICK_INTERVAL);
    }

    /// Delivers the reply queued by [`Self::send_ai_message`] once the
    /// simulated "thinking" delay elapses: crafts it from the pending
    /// user text ([`ai_craft_reply`]), appends it as a markdown
    /// `Assistant` turn (real rendered markdown — bold, bullets, inline
    /// code — via [`Chat::push_turn_markdown`], not raw source text),
    /// and attaches any suggested-query chips.
    fn deliver_ai_reply(&mut self) {
        let Some(text) = self.ai_pending_user_text.take() else {
            return;
        };
        let (markdown, chips) = ai_craft_reply(&text);
        self.ai_chat
            .push_turn_markdown(ChatRole::Assistant, &markdown, &app_theme());
        self.ai_chat.busy = false;
        self.ai_chips = chips;
    }

    /// Clicking a suggested-query chip: if the active workspace tab is a
    /// query tab, insert the chip's full SQL directly into
    /// [`Self::editor`] — the same mechanism [`Self::format_sql`] already
    /// uses to force the painted editor to follow a programmatic change
    /// (this app's `TextInput` is rebuilt fresh from `self.editor` every
    /// frame — see [`Self::build_editor`] — so mutating it *is* the
    /// "force the editor to follow" step; there is no separate live
    /// widget buffer to resync, unlike the Electron reference's real
    /// `syncEditorText` call against a stateful DOM textarea). Otherwise
    /// opens a new query tab seeded with the SQL and switches to it. The
    /// SQL always comes from [`AiChip::sql`] directly, never parsed out
    /// of the chip's display label or popover body — the real bug the
    /// Electron reference found and fixed for this same feature.
    fn activate_ai_chip(&mut self, idx: usize, backend: &mut dyn Backend) {
        let Some(chip) = self.ai_chips.get(idx).cloned() else {
            return;
        };
        if self.active_tab_kind() == TabKind::Query {
            self.editor.set_text(chip.sql.clone());
            self.focus = Focus::Editor;
            if self.auto_run {
                self.run_query_sync();
            }
            self.last_event = "inserted suggested query into the active tab".into();
            self.push_toast("Inserted into query tab", ToastSeverity::Info, backend);
        } else {
            self.open_ai_query_tab(chip.sql.clone());
            self.last_event = "opened a new query tab with the suggested query".into();
            self.push_toast("Opened in a new tab", ToastSeverity::Info, backend);
        }
    }

    /// Opens (and switches to) a fresh, uniquely-named query tab titled
    /// `title` and seeded with `sql` — shared by [`Self::open_ai_query_tab`]
    /// (a suggested-query chip clicked while no query tab is active) and
    /// [`Self::new_query_tab`] (`File > New Query`), rather than each
    /// re-deriving the open-and-activate-and-seed sequence.
    fn open_fresh_query_tab(&mut self, title: &str, id_prefix: &str, sql: String) {
        self.ai_query_tab_seq += 1;
        let tab_id = format!("query:{id_prefix}-{}", self.ai_query_tab_seq);
        let events = self
            .workspace
            .open(WorkspaceDoc::new(tab_id.clone(), title));
        self.workspace.activate(&tab_id);
        self.record_workspace(&events);
        self.editor.set_text(sql);
        self.focus = Focus::Editor;
    }

    fn open_ai_query_tab(&mut self, sql: String) {
        self.open_fresh_query_tab("AI Query", "ai", sql);
    }

    /// `File > New Query` / its `Ctrl+T` accelerator — matches the
    /// Electron reference's own `makeQueryTab(null)`: a blank tab with no
    /// bound table, titled "New Query".
    fn new_query_tab(&mut self) {
        self.open_fresh_query_tab("New Query", "new", String::new());
        self.last_event = "new query tab opened".into();
    }

    /// `File > Close Tab` / its `Ctrl+W` accelerator — matches the
    /// Electron reference's own `closeTab(activeTabId)`.
    fn close_active_tab(&mut self) {
        let Some(id) = self.workspace.active_id().map(str::to_string) else {
            return;
        };
        let events = self.workspace.close(id);
        self.record_workspace(&events);
        self.sync_active_table_after_workspace_change();
    }

    /// Re-syncs [`Self::active_table`]/the info panel from whichever tab
    /// is now active after a workspace mutation that didn't go through
    /// the `UiEvent::Workspace` tab-strip arm — shared so
    /// [`Self::close_active_tab`] doesn't re-derive the same
    /// `"table:"`-prefix lookup that arm already does.
    fn sync_active_table_after_workspace_change(&mut self) {
        let Some(id) = self.workspace.active_id() else {
            return;
        };
        let Some(table) = id.strip_prefix("table:") else {
            return;
        };
        let table: Option<&'static str> = CONNECTIONS
            .iter()
            .flat_map(|c| c.tables.iter())
            .find(|&&t| t == table)
            .copied();
        if let Some(table) = table {
            self.active_table = table.into();
            self.update_info_panel();
        }
    }

    /// `File > Save Query` / its `Ctrl+S` accelerator and the toolbar's
    /// own Save button — this app has no real backend to persist to
    /// (see the module doc's "no real data" framing), so, matching the
    /// toolbar's pre-existing behaviour exactly, this only updates
    /// [`Self::last_event`].
    fn save_query(&mut self) {
        self.last_event = "saved (mock)".into();
    }

    /// `View > Toggle AI Assistant` / its `Ctrl+Shift+A` accelerator —
    /// the menu's own app-initiated equivalent of clicking the AI
    /// activity-bar icon, via [`ShellApp::take_requested_panel`] (see
    /// that hook's own doc on why a direct `ctx.shell_mut().show_panel`
    /// call here would desync [`Self::sidebar_panel`] from the
    /// unnotified switch).
    fn toggle_ai_panel(&mut self) {
        let target = if self.sidebar_panel == SidebarPanel::Ai {
            WidgetId::new("panel:connections")
        } else {
            WidgetId::new(AI_PANEL_ID)
        };
        self.requested_panel = Some(target);
    }

    /// `View > Open Terminal` — the menu's own app-initiated equivalent
    /// of clicking the Terminal tab in the bottom-panel strip, via
    /// [`ShellApp::take_requested_bottom_panel_tab`].
    fn open_terminal_tab(&mut self) {
        self.requested_bottom_panel_tab = Some(WidgetId::new(BOTTOM_PANEL_TERMINAL_TAB));
    }

    /// Queues Ctrl+`c` (Ctrl+Shift+`c` when `shift`) for the focused widget.
    fn queue_edit_key(&mut self, c: char, shift: bool) {
        self.injected_events.push(UiEvent::KeyPressed {
            key: Key::Char(c),
            modifiers: Modifiers {
                ctrl: true,
                shift,
                ..Modifiers::default()
            },
            repeat: false,
        });
    }

    /// Dispatches one [`AppMenuEvent::Activated`] id — [`build_app_menu`]'s
    /// own item ids — to whatever existing handler this app already uses
    /// for the same action via a toolbar button, keyboard accelerator, or
    /// Ctrl+K palette entry, matching the Electron reference's own
    /// `installMenuBridge` switch 1:1 (`main/menu.ts`'s commands).
    fn run_menu_command(
        &mut self,
        id: &str,
        backend: &mut dyn Backend,
        ctx: &ShellContext,
    ) -> Reaction {
        match id {
            MENU_FILE_NEW_QUERY => self.new_query_tab(),
            MENU_FILE_SAVE => self.save_query(),
            MENU_FILE_CLOSE_TAB => self.close_active_tab(),
            MENU_FILE_QUIT => return Reaction::Exit,
            MENU_EDIT_UNDO => self.queue_edit_key('z', false),
            MENU_EDIT_REDO => self.queue_edit_key('z', true),
            MENU_EDIT_CUT => self.queue_edit_key('x', false),
            MENU_EDIT_COPY => self.queue_edit_key('c', false),
            MENU_EDIT_PASTE => self.queue_edit_key('v', false),
            MENU_EDIT_SELECT_ALL => self.queue_edit_key('a', false),
            MENU_VIEW_TOGGLE_SIDEBAR => ctx.shell_mut().toggle_sidebar(),
            MENU_VIEW_TOGGLE_OUTPUT => ctx.shell_mut().toggle_bottom_panel(),
            MENU_VIEW_TOGGLE_AI => self.toggle_ai_panel(),
            MENU_VIEW_OPEN_TERMINAL => self.open_terminal_tab(),
            MENU_QUERY_RUN => self.run_query(backend),
            MENU_QUERY_FORMAT => self.format_sql(),
            MENU_QUERY_NEW_CONNECTION => self.open_new_connection_dialog(),
            MENU_QUERY_PALETTE => self.open_palette(),
            MENU_HELP_DOCS => self.push_toast(
                "Documentation isn't included in this visual reference build.",
                ToastSeverity::Info,
                backend,
            ),
            MENU_HELP_ABOUT => self.push_toast(
                "A pure visual/interaction reference for a Beekeeper-Studio-style \
                 SQL client. All data is mocked — no real backend or network access.",
                ToastSeverity::Info,
                backend,
            ),
            _ => {}
        }
        Reaction::Redraw
    }

    /// Builds the hover popover for chip `chip`: title, word-wrapped
    /// body, then the full SQL — [`RichTextPopup`] takes pre-wrapped
    /// lines, so [`wrap_plain`] does the wrapping this app owns (the
    /// primitive has no hover-trigger timing or wrapping of its own —
    /// see its module doc).
    fn build_ai_chip_popover(chip: &AiChip, max_chars: usize) -> RichTextPopup {
        let mut line_text = vec![chip.title.clone()];
        line_text.extend(wrap_plain(&chip.body, max_chars));
        line_text.push(String::new());
        line_text.push("SQL:".to_string());
        line_text.extend(wrap_plain(&chip.sql, max_chars));
        let lines: Vec<StyledText> = line_text.iter().cloned().map(StyledText::plain).collect();
        RichTextPopup {
            id: WidgetId::new(AI_POPOVER_ID),
            lines,
            line_text,
            line_scales: Vec::new(),
            scroll_top: 0,
            max_visible_rows: 14,
            has_focus: false,
            selection: None,
            links: Vec::new(),
            focused_link: None,
            placement: PopupPlacement::Above,
            padding: 1.0,
            fg: None,
            bg: None,
            font_role: FontRole::Chrome,
        }
    }

    /// Paints the AI panel into `bounds`: the [`Chat`] transcript/composer
    /// filling most of the height, with a real [`quadraui::Button`] row
    /// — one per [`Self::ai_chips`] entry — stacked below it when the
    /// latest reply carries suggested-query chips (not clickable spans
    /// inside `Chat`'s own markdown rendering, which has no such
    /// capability — see this app's module doc and the ground rule it
    /// follows), plus the hover popover for whichever chip
    /// [`Self::ai_popover_chip_idx`] names.
    fn draw_ai_panel(&self, backend: &mut dyn Backend, bounds: Rect) {
        let chip_row_h = chrome_strip_height(backend, |s| s.toolbar_height).min(bounds.height);
        let chips_h = if self.ai_chips.is_empty() {
            0.0
        } else {
            (chip_row_h * self.ai_chips.len() as f32).min(bounds.height * 0.6)
        };

        let chat_rect = Rect::new(
            bounds.x,
            bounds.y,
            bounds.width,
            (bounds.height - chips_h).max(0.0),
        );
        self.ai_chat_rect.set(Some(chat_rect));
        backend.draw_dyn(chat_rect, &self.ai_chat, &());

        let mut y = chat_rect.y + chat_rect.height;
        for (i, chip) in self.ai_chips.iter().enumerate() {
            let row = Rect::new(
                bounds.x,
                y,
                bounds.width,
                chip_row_h.min((bounds.y + bounds.height - y).max(0.0)),
            );
            if let Some(cell) = self.ai_chip_rects.get(i) {
                cell.set(Some(row));
            }
            let mut button =
                quadraui::Button::new(WidgetId::new(format!("{AI_CHIP_PREFIX}{i}")), &chip.label);
            button.variant = ButtonVariant::Secondary;
            backend.draw_dyn(row, &button, &());
            y += row.height;
        }
        for cell in self.ai_chip_rects.iter().skip(self.ai_chips.len()) {
            cell.set(None);
        }

        if let Some(idx) = self.ai_popover_chip_idx {
            if let (Some(chip), Some(chip_rect)) = (
                self.ai_chips.get(idx),
                self.ai_chip_rects.get(idx).and_then(Cell::get),
            ) {
                let char_w = backend.char_width();
                let content_w = (bounds.width - 4.0).max(10.0 * char_w);
                let max_chars = ((content_w / char_w).floor() as usize).max(8);
                let popup = Self::build_ai_chip_popover(chip, max_chars);
                let measure = popup.measure_for(backend, content_w);
                let viewport = backend.viewport();
                let vp_rect = Rect::new(0.0, 0.0, viewport.width, viewport.height);
                let layout = popup.layout(chip_rect.x, chip_rect.y, vp_rect, measure, |_, s, e| {
                    (e - s) as f32 * char_w
                });
                backend.draw_dyn(layout.bounds, &popup, &());
            }
        }
    }

    // ── Toast notifications ─────────────────────────────────────────────

    /// Shows a new toast and arms a tick wake so [`ShellApp::tick`] can
    /// count it down — [`Toast`]'s own module doc: the app owns show,
    /// auto-dismiss and manual-dismiss timing, not the primitive.
    fn push_toast(
        &mut self,
        message: impl Into<String>,
        severity: ToastSeverity,
        backend: &mut dyn Backend,
    ) {
        let id = self.toast_next_id;
        self.toast_next_id += 1;
        self.toasts.push(ActiveToast {
            toast: Toast {
                id: WidgetId::new(format!("db:toast:{id}")),
                title: message.into(),
                body: String::new(),
                severity,
                actions: Vec::new(),
                accent: None,
            },
            ticks_left: TOAST_TICKS,
        });
        backend.request_frame_in(AI_TICK_INTERVAL);
    }

    fn build_toast_overlay(&self) -> ToastOverlay {
        ToastOverlay {
            id: WidgetId::new("db:toasts"),
            corner: ToastCorner::BottomRight,
            toasts: self.toasts.iter().map(|t| t.toast.clone()).collect(),
            focus: None,
        }
    }
}

impl Default for DbClientApp {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellApp for DbClientApp {
    fn render_content(&self, backend: &mut dyn Backend, layout: &ShellLayout) {
        let lh = backend.line_height();

        // ── Title bar: application menu + CommandCenter ─────────────────
        // A native-style menu (macOS) installs through the platform
        // itself and paints nothing, so the whole row stays the
        // `CommandCenter`'s, unchanged from before this menu existed. A
        // painted menu (GTK, Win-GUI, TUI) takes one real row above it —
        // `Self::setup_shell` already grew `title_bar_height_lh` to fit
        // both, so splitting the row here never shrinks the
        // `CommandCenter` strip below its own usable height.
        if let Some(tb) = layout.title_bar_bounds {
            let (menu_rect, cmd_rect) = if self.menu.native {
                (Rect::new(tb.x, tb.y, tb.width, 0.0), tb)
            } else {
                let menu_h = lh.min(tb.height);
                (
                    Rect::new(tb.x, tb.y, tb.width, menu_h),
                    Rect::new(tb.x, tb.y + menu_h, tb.width, (tb.height - menu_h).max(0.0)),
                )
            };
            self.menu_bar_rect.set(Some(menu_rect));
            // Paint the bar strip only, here. `AppMenu::render` would also
            // paint any open dropdown cascade immediately, but this app's
            // sidebar/tab-strip/toolbar/editor/status-bar below still have
            // to paint after this and some of them spatially overlap where
            // the cascade opens — painting it this early would let that
            // later content draw over it. The cascade itself paints last,
            // in the overlay section at the end of this method, through
            // `AppMenu::render_dropdown`.
            let _ = self.menu.build_menu_bar().present(backend, menu_rect);
            self.cmd_center_rect.set(Some(cmd_rect));
            let center = self.build_command_center();
            backend.draw_dyn(cmd_rect, &center, &());
        }

        let Some(main) = Some(layout.main_content_bounds) else {
            return;
        };

        // ── Tab strip ─────────────────────────────────────────────────
        let tabs_h = chrome_strip_height(backend, |s| s.tab_height).min(main.height);
        let tabs_rect = Rect::new(main.x, main.y, main.width, tabs_h);
        self.tabs_rect.set(Some(tabs_rect));
        backend.draw_dyn(tabs_rect, &self.workspace, &());

        // A seam between the tab strip and the toolbar below it — without
        // it the two bars previously read as one continuous, unpadded
        // strip of text. No-ops on TUI's fixed cell grid; see
        // `draw_divider_row`'s own doc.
        let divider_h = draw_divider_row(
            backend,
            "db:tabs-toolbar-divider",
            main.x,
            main.y + tabs_h,
            main.width,
            DIVIDER_COLOR,
        );

        // ── Non-query tabs: schema diff / ER diagram / multi-query / perf ──
        // A non-query tab replaces the toolbar + editor + results body
        // entirely — same "toolbar hidden for a non-query tab" shape the
        // Electron reference's own `workspace.ts` uses (`toolbarHost--hidden`
        // toggled off `isQuery`), not a smaller pane squeezed in beside them.
        // `multiquery_tree_rect`/`perf_run_button_rect` are the only two
        // extra rects a sibling arm's own widgets need to see cleared when
        // not active (everything else the multi-query/performance arms
        // paint is either non-interactive or, for the tree, routed as raw
        // pointer events rather than through `frame_tree`).
        self.multiquery_tree_rect.set(None);
        self.perf_run_button_rect.set(None);
        match self.active_tab_kind() {
            TabKind::SchemaDiff => {
                self.toolbar_rect.set(None);
                self.main_split_rect.set(None);
                self.editor_rect.set(None);
                self.completions_rect.set(None);
                self.results_split_rect.set(None);
                self.table_rect.set(None);
                self.info_scroll_rect.set(None);
                self.er_band_rect.set(None);
                self.er_reset_button_rect.set(None);
                self.er_canvas_rect.set(None);

                let body = Rect::new(
                    main.x,
                    main.y + tabs_h + divider_h,
                    main.width,
                    (main.height - tabs_h - divider_h).max(0.0),
                );
                if let Some(table) = self.active_diff_table() {
                    // A caption strip above the diff grid — matching the
                    // Electron reference's own "Comparing X — A vs B"
                    // header (`schema-diff-view.ts`'s own `.schema-diff__header`),
                    // same carved-band-above-the-primitive shape the ER
                    // diagram's own pan/zoom hint strip already uses.
                    let caption_h =
                        chrome_strip_height(backend, |s| s.toolbar_height).min(body.height);
                    let caption_rect = Rect::new(body.x, body.y, body.width, caption_h);
                    backend.draw_dyn(caption_rect, &self.build_schema_diff_caption(&table), &());

                    let diff_rect = Rect::new(
                        body.x,
                        body.y + caption_h,
                        body.width,
                        (body.height - caption_h).max(0.0),
                    );
                    self.diff_view_rect.set(Some(diff_rect));
                    let diff = self.build_schema_diff_view(&table);
                    backend.draw_primitive(diff_rect, &diff);
                } else {
                    self.diff_view_rect.set(Some(body));
                }
            }
            TabKind::ErDiagram => {
                self.toolbar_rect.set(None);
                self.main_split_rect.set(None);
                self.editor_rect.set(None);
                self.completions_rect.set(None);
                self.results_split_rect.set(None);
                self.table_rect.set(None);
                self.info_scroll_rect.set(None);
                self.diff_view_rect.set(None);

                let body = Rect::new(
                    main.x,
                    main.y + tabs_h + divider_h,
                    main.width,
                    (main.height - tabs_h - divider_h).max(0.0),
                );
                let band_h = chrome_strip_height(backend, |s| s.toolbar_height).min(body.height);
                let band_rect = Rect::new(body.x, body.y, body.width, band_h);
                self.er_band_rect.set(Some(band_rect));
                backend.draw_dyn(band_rect, &self.build_er_band(), &());

                // "Reset view" is a real standalone `Button` — not a
                // clickable `StatusBar` segment standing in for one —
                // sized from `ButtonSpec::min_cell_width` (the same
                // label-driven measurement `Dialog`'s own layout uses)
                // so the box fits its label on every backend, not a
                // guessed constant.
                let reset_button = self.build_er_reset_button();
                let mut reset_spec = ButtonSpec::new(reset_button.label.clone());
                reset_spec.variant = reset_button.variant;
                let reset_w =
                    (reset_spec.min_cell_width() * backend.char_width()).max(backend.char_width());
                let reset_rect = Rect::new(
                    (band_rect.x + band_rect.width - reset_w - 1.0).max(band_rect.x),
                    band_rect.y,
                    reset_w.min(band_rect.width),
                    band_h,
                );
                self.er_reset_button_rect.set(Some(reset_rect));
                backend.draw_dyn(reset_rect, &reset_button, &());

                let canvas_rect = Rect::new(
                    body.x,
                    body.y + band_h,
                    body.width,
                    (body.height - band_h).max(0.0),
                );
                self.er_canvas_rect.set(Some(canvas_rect));
                let canvas = self.build_er_canvas(
                    canvas_rect,
                    backend.theme().background,
                    backend.char_width(),
                    backend.line_height(),
                );
                backend.draw_primitive(canvas_rect, &canvas);
            }
            TabKind::Query => {
                self.diff_view_rect.set(None);
                self.er_band_rect.set(None);
                self.er_reset_button_rect.set(None);
                self.er_canvas_rect.set(None);

                // ── Toolbar row ───────────────────────────────────────
                // One `Toolbar` owns the entire row and its own overflow
                // — see the module doc's "Toolbar row" section. No
                // hand-split trailing cluster, no sibling widgets: every
                // control in the row is a `ToolbarButton` the primitive
                // lays out, measures and (at a width too narrow for all
                // of them) folds into its own `»` affordance.
                let toolbar_y = main.y + tabs_h + divider_h;
                let toolbar_h = chrome_strip_height(backend, |s| s.toolbar_height)
                    .min((main.height - tabs_h - divider_h).max(0.0));
                let toolbar_rect = Rect::new(main.x, toolbar_y, main.width, toolbar_h);
                self.toolbar_rect.set(Some(toolbar_rect));
                backend.draw_dyn(toolbar_rect, &self.build_toolbar(), &());

                // ── Main split: editor over results ────────────────────
                let body_y = toolbar_y + toolbar_h;
                let body = Rect::new(
                    main.x,
                    body_y,
                    main.width,
                    (main.height - tabs_h - toolbar_h).max(0.0),
                );
                self.main_split_rect.set(Some(body));
                let main_split = self.build_main_split();
                let main_layout = backend.layout_primitive(body, &main_split);
                backend.draw_dyn(body, &main_split, &());

                // Editor pane.
                self.editor_rect.set(Some(main_layout.first_bounds));
                self.draw_editor_pane(backend, main_layout.first_bounds);

                // Completions popup, anchored near the caret.
                if let Some(popup) = &self.completions {
                    let char_w = backend.char_width();
                    let cursor_x =
                        main_layout.first_bounds.x + (self.editor.cursor_col as f32) * char_w;
                    let cursor_y =
                        main_layout.first_bounds.y + (self.editor.cursor_line as f32) * lh;
                    let popup_layout = popup.layout(
                        cursor_x,
                        cursor_y,
                        lh,
                        main_layout.first_bounds,
                        28.0,
                        6.0 * lh,
                        |_| quadraui::CompletionItemMeasure::new(lh),
                    );
                    self.completions_rect.set(Some(popup_layout.bounds));
                    backend.draw_dyn(popup_layout.bounds, popup, &());
                } else {
                    self.completions_rect.set(None);
                }

                // Results split: table + column-info panel.
                self.results_split_rect.set(Some(main_layout.second_bounds));
                let results_split = self.build_results_split();
                let results_layout =
                    backend.layout_primitive(main_layout.second_bounds, &results_split);
                backend.draw_dyn(main_layout.second_bounds, &results_split, &());

                self.table_rect.set(Some(results_layout.first_bounds));
                backend.draw_dyn(results_layout.first_bounds, &self.build_table(), &());

                self.info_scroll_rect
                    .set(Some(results_layout.second_bounds));
                self.draw_info_panel(backend, results_layout.second_bounds);
            }
            TabKind::MultiQuery => {
                self.toolbar_rect.set(None);
                self.main_split_rect.set(None);
                self.editor_rect.set(None);
                self.completions_rect.set(None);
                self.results_split_rect.set(None);
                self.table_rect.set(None);
                self.info_scroll_rect.set(None);
                self.diff_view_rect.set(None);
                self.er_band_rect.set(None);
                self.er_reset_button_rect.set(None);
                self.er_canvas_rect.set(None);

                let body = Rect::new(
                    main.x,
                    main.y + tabs_h + divider_h,
                    main.width,
                    (main.height - tabs_h - divider_h).max(0.0),
                );

                // SQL header strip: a plain, read-only band of the tab's
                // own statements — `multi-query-view.ts::buildSqlHeader`'s
                // own doc calls this out as the one thing that would
                // otherwise leave the stacked result sets below with no
                // indication of what query produced them.
                let sql_lines: Vec<&str> = MULTI_QUERY_SQL.lines().collect();
                let header_h = (lh * sql_lines.len() as f32).min(body.height * 0.5);
                for (i, line) in sql_lines.iter().enumerate() {
                    let y = body.y + i as f32 * lh;
                    if y + lh > body.y + header_h {
                        break;
                    }
                    let bar = StatusBar {
                        id: WidgetId::new(format!("db:multiquery:sql:{i}")),
                        left_segments: vec![StatusBarSegment {
                            text: format!(" {line}"),
                            fg: Color::rgb(170, 170, 170),
                            bg: Color::rgb(25, 25, 25),
                            bold: false,
                            action_id: None,
                        }],
                        right_segments: Vec::new(),
                    };
                    backend.draw_dyn(Rect::new(body.x, y, body.width, lh), &bar, &());
                }
                let header_divider_h = draw_divider_row(
                    backend,
                    "db:multiquery-divider",
                    body.x,
                    body.y + header_h,
                    body.width,
                    DIVIDER_COLOR,
                );

                // Panes: one `SplitTree` of independently-resizable
                // leaves, each painted as a `MultiSectionView` header
                // over its own `DataTable` — see
                // `Self::build_multiquery_pane_msv`'s own doc.
                let panes_rect = Rect::new(
                    body.x,
                    body.y + header_h + header_divider_h,
                    body.width,
                    (body.height - header_h - header_divider_h).max(0.0),
                );
                self.multiquery_tree_rect.set(Some(panes_rect));
                let tree = self.build_multiquery_tree();
                let tree_layout = backend.layout_primitive(panes_rect, &tree);
                backend.draw_primitive(panes_rect, &tree);

                for (i, (_id, leaf_rect)) in tree_layout.leaves.iter().enumerate() {
                    let Some(set) = MULTI_QUERY_RESULT_SETS.get(i) else {
                        continue;
                    };
                    let msv = self.build_multiquery_pane_msv(i, set);
                    let msv_layout = backend.layout_primitive(*leaf_rect, &msv);
                    backend.draw_dyn(*leaf_rect, &msv, &());
                    if let Some(section) = msv_layout.section(0) {
                        let table = Self::build_multiquery_table(i, set);
                        backend.draw_dyn(section.body_bounds, &table, &());
                    }
                }
            }
            TabKind::Performance => {
                self.toolbar_rect.set(None);
                self.main_split_rect.set(None);
                self.editor_rect.set(None);
                self.completions_rect.set(None);
                self.results_split_rect.set(None);
                self.table_rect.set(None);
                self.info_scroll_rect.set(None);
                self.diff_view_rect.set(None);
                self.er_band_rect.set(None);
                self.er_reset_button_rect.set(None);
                self.er_canvas_rect.set(None);

                let body = Rect::new(
                    main.x,
                    main.y + tabs_h + divider_h,
                    main.width,
                    (main.height - tabs_h - divider_h).max(0.0),
                );
                let band_h = chrome_strip_height(backend, |s| s.toolbar_height).min(body.height);
                let band_rect = Rect::new(body.x, body.y, body.width, band_h);

                // "Run benchmark" — a real standalone `Button`, same
                // label-measured sizing as `Self::build_er_reset_button`.
                let run_button = self.build_perf_run_button();
                let mut run_spec = ButtonSpec::new(run_button.label.clone());
                run_spec.variant = run_button.variant;
                let run_w =
                    (run_spec.min_cell_width() * backend.char_width()).max(backend.char_width());
                let run_rect =
                    Rect::new(band_rect.x, band_rect.y, run_w.min(band_rect.width), band_h);
                self.perf_run_button_rect.set(Some(run_rect));
                backend.draw_dyn(run_rect, &run_button, &());

                let mut cursor_x = run_rect.x + run_rect.width + backend.char_width();

                // Brief `Spinner` state while a run is pending — the same
                // tick-driven pattern `Self::tick` already uses for the
                // AI panel's simulated reply delay (`ai_pending_ticks`),
                // just with a real `Spinner` primitive painted for it
                // rather than a boolean swapped into another widget's own
                // busy indicator.
                if self.perf_running {
                    let spinner = Spinner {
                        id: WidgetId::new(PERF_SPINNER_ID),
                        label: String::new(),
                        frame_idx: self.perf_spinner_frame,
                        accent: Some(ACCENT_COLOR),
                    };
                    let spin_w = backend.char_width() * 3.0;
                    let spin_rect = Rect::new(
                        cursor_x,
                        band_rect.y,
                        spin_w.min((band_rect.x + band_rect.width - cursor_x).max(0.0)),
                        band_h,
                    );
                    backend.draw_dyn(spin_rect, &spinner, &());
                    cursor_x += spin_rect.width + backend.char_width();
                }

                // Summary text — run count, average, last — matching
                // `PerformanceView::renderToolbar`'s own summary line.
                let avg = if self.perf_runs.is_empty() {
                    0
                } else {
                    (self.perf_runs.iter().map(|r| r.ms as u64).sum::<u64>()
                        / self.perf_runs.len() as u64) as u32
                };
                let last = self.perf_runs.last().map_or(0, |r| r.ms);
                let summary = StatusBar {
                    id: WidgetId::new("db:perf-summary"),
                    left_segments: vec![StatusBarSegment {
                        text: format!(
                            " {} runs \u{b7} avg {avg}ms \u{b7} last {last}ms ",
                            self.perf_runs.len()
                        ),
                        fg: Color::rgb(170, 170, 170),
                        bg: Color::rgb(25, 25, 25),
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: Vec::new(),
                };
                let summary_rect = Rect::new(
                    cursor_x,
                    band_rect.y,
                    (band_rect.x + band_rect.width - cursor_x).max(0.0),
                    band_h,
                );
                backend.draw_dyn(summary_rect, &summary, &());

                let chart_divider_h = draw_divider_row(
                    backend,
                    "db:perf-divider",
                    body.x,
                    body.y + band_h,
                    body.width,
                    DIVIDER_COLOR,
                );
                let chart_rect = Rect::new(
                    body.x,
                    body.y + band_h + chart_divider_h,
                    body.width,
                    (body.height - band_h - chart_divider_h).max(0.0),
                );
                let chart = self.build_perf_chart();
                backend.draw_primitive(chart_rect, &chart);
            }
        }

        // ── Sidebar: connection picker header + tree ───────────────────
        // The active-connection `ComboBox` paints as a header strip above
        // the sidebar's own tree — matching where the reference app puts
        // its connection selector (above `CONNECTIONS`/`ENTITIES`), not
        // crammed into the toolbar row. Same carve-a-strip-then-divider
        // shape as the tab/toolbar seam above.
        self.char_width_hint.set(backend.char_width());
        if let Some(panel) = layout.sidebar_content_bounds {
            match self.sidebar_panel {
                SidebarPanel::Explorer => {
                    self.ai_chat_rect.set(None);
                    for r in &self.ai_chip_rects {
                        r.set(None);
                    }

                    let combo_h =
                        chrome_strip_height(backend, |s| s.toolbar_height).min(panel.height);
                    // One character cell of side padding keeps the field off the
                    // sidebar edge (8px on a pixel backend, one column on TUI).
                    let pad = backend.char_width();
                    let combo_rect = Rect::new(
                        panel.x + pad,
                        panel.y,
                        (panel.width - 2.0 * pad).max(0.0),
                        combo_h,
                    );
                    self.connection_combo_rect.set(Some(combo_rect));
                    backend.draw_dyn(combo_rect, &self.connection_combo, &());

                    let divider_h = draw_divider_row(
                        backend,
                        "db:sidebar-combo-divider",
                        panel.x,
                        panel.y + combo_h,
                        panel.width,
                        DIVIDER_COLOR,
                    );

                    // ── View toggle: tree vs. connections grid ───────────
                    // A small icon-button pair "near CONNECTIONS" — see
                    // `SidebarViewMode`'s own doc. Two real `Button`s,
                    // not a repurposed `StatusBar` segment, same
                    // "standalone control" call `build_er_reset_button`'s
                    // own doc already makes.
                    let toggle_h = chrome_strip_height(backend, |s| s.toolbar_height)
                        .min((panel.height - combo_h - divider_h).max(0.0));
                    let toggle_rect = Rect::new(
                        panel.x,
                        panel.y + combo_h + divider_h,
                        panel.width,
                        toggle_h,
                    );

                    let grid_button = self.build_view_toggle_button(SidebarViewMode::Grid);
                    let mut grid_spec = ButtonSpec::new(grid_button.label.clone());
                    grid_spec.variant = grid_button.variant;
                    let grid_w = (grid_spec.min_cell_width() * backend.char_width())
                        .max(backend.char_width());
                    let tree_button = self.build_view_toggle_button(SidebarViewMode::Tree);
                    let mut tree_spec = ButtonSpec::new(tree_button.label.clone());
                    tree_spec.variant = tree_button.variant;
                    let tree_w = (tree_spec.min_cell_width() * backend.char_width())
                        .max(backend.char_width());

                    let grid_btn_rect = Rect::new(
                        (toggle_rect.x + toggle_rect.width - grid_w - pad).max(toggle_rect.x),
                        toggle_rect.y,
                        grid_w.min(toggle_rect.width),
                        toggle_h,
                    );
                    let tree_btn_rect = Rect::new(
                        (grid_btn_rect.x - tree_w).max(toggle_rect.x),
                        toggle_rect.y,
                        tree_w.min(toggle_rect.width),
                        toggle_h,
                    );
                    self.view_toggle_grid_rect.set(Some(grid_btn_rect));
                    self.view_toggle_tree_rect.set(Some(tree_btn_rect));

                    // In grid mode the sidebar's own tree (and so its
                    // "CONNECTIONS" section header) doesn't paint at
                    // all, so this row carries that label instead; in
                    // tree mode the tree's own header already shows it,
                    // so this row stays buttons-only rather than showing
                    // it twice.
                    if self.sidebar_view_mode == SidebarViewMode::Grid {
                        let label_rect = Rect::new(
                            toggle_rect.x,
                            toggle_rect.y,
                            (tree_btn_rect.x - toggle_rect.x).max(0.0),
                            toggle_h,
                        );
                        let label = StatusBar {
                            id: WidgetId::new("db:connections-grid-label"),
                            left_segments: vec![StatusBarSegment {
                                text: " CONNECTIONS".into(),
                                fg: Color::rgb(150, 150, 150),
                                bg: Color::rgb(25, 25, 25),
                                bold: true,
                                action_id: None,
                            }],
                            right_segments: Vec::new(),
                        };
                        backend.draw_dyn(label_rect, &label, &());
                    }
                    backend.draw_dyn(tree_btn_rect, &tree_button, &());
                    backend.draw_dyn(grid_btn_rect, &grid_button, &());

                    let content_rect = Rect::new(
                        panel.x,
                        toggle_rect.y + toggle_h,
                        panel.width,
                        (panel.height - combo_h - divider_h - toggle_h).max(0.0),
                    );
                    match self.sidebar_view_mode {
                        SidebarViewMode::Tree => {
                            self.connections_grid_rect.set(None);
                            self.sidebar_rect.set(Some(content_rect));
                            backend.draw_dyn(content_rect, &self.sidebar, &());
                        }
                        SidebarViewMode::Grid => {
                            self.sidebar_rect.set(None);
                            self.connections_grid_tile_size
                                .set(Some(Self::connections_tile_size(backend)));
                            self.connections_grid_rect.set(Some(content_rect));
                            let grid = self.build_connections_grid();
                            backend.draw_dyn(content_rect, &grid, &());
                        }
                    }
                }
                SidebarPanel::Ai => {
                    self.sidebar_rect.set(None);
                    self.connection_combo_rect.set(None);
                    self.view_toggle_tree_rect.set(None);
                    self.view_toggle_grid_rect.set(None);
                    self.connections_grid_rect.set(None);
                    self.draw_ai_panel(backend, panel);
                }
            }
        } else {
            self.sidebar_rect.set(None);
            self.connection_combo_rect.set(None);
            self.view_toggle_tree_rect.set(None);
            self.view_toggle_grid_rect.set(None);
            self.connections_grid_rect.set(None);
            self.ai_chat_rect.set(None);
            for r in &self.ai_chip_rects {
                r.set(None);
            }
        }

        // ── Status bar ───────────────────────────────────────────────
        // Plain neutral dark gray, the same family as the sidebar/panel
        // surface — not a colour accent. The reference app's status bar
        // carries no hue of its own (see `DIVIDER_COLOR`'s doc on the
        // screenshot-sampling mistake this corrects).
        if let Some(sb) = layout.status_bar_bounds {
            let left = StatusBarSegment {
                text: format!(" {} ", self.connection_names[self.active_connection]),
                fg: Color::rgb(180, 180, 180),
                bg: Color::rgb(25, 25, 25),
                bold: true,
                action_id: None,
            };
            let right = StatusBarSegment {
                // While `Self::run_query`'s background task is in
                // flight, the row/timing figures are the *previous*
                // run's — showing a "running…" placeholder instead of
                // stale numbers is the whole visible point of routing
                // "Run" through `quadraui::task` rather than fabricating
                // the mock rows synchronously like every other call site.
                text: if self.query_running() {
                    format!(
                        " running… | Ln {}, Col {} ",
                        self.editor.cursor_line + 1,
                        self.editor.cursor_col + 1
                    )
                } else {
                    format!(
                        " {} rows | {}ms | Ln {}, Col {} ",
                        self.results_rows.len(),
                        self.last_run_ms,
                        self.editor.cursor_line + 1,
                        self.editor.cursor_col + 1
                    )
                },
                fg: Color::rgb(180, 180, 180),
                bg: Color::rgb(25, 25, 25),
                bold: false,
                action_id: None,
            };
            let bar = StatusBar {
                id: WidgetId::new("db:statusbar"),
                left_segments: vec![left],
                right_segments: vec![right],
            };
            backend.draw_dyn(sb, &bar, &());
        }

        // ── Overlays: New Connection dialog, Ctrl+K palette, export wizard, settings ──
        if self.dialog_open || self.palette_open || self.export_wizard_open || self.settings_open {
            let viewport = backend.viewport().rect();
            self.viewport_rect.set(Some(viewport));
            if self.dialog_open {
                let dialog = Self::with_form(self.build_dialog(), self.build_new_connection_form());
                Self::draw_modal_backdrop(backend, viewport);
                // A focused form row normally washes in `selected_bg`; the
                // reference dialog keeps rows flat and lets the field's own
                // focus ring show focus, so the wash is painted in the row's
                // resting colours.
                let theme = backend.theme();
                let flat_rows = StyleOverride::new()
                    .selected_bg(theme.tab_bar_bg)
                    .header_fg(theme.foreground);
                with_scoped_style(backend, &flat_rows, |b| {
                    b.draw_dyn(viewport, &dialog, &());
                });
            }
            if self.export_wizard_open {
                Self::draw_modal_backdrop(backend, viewport);
                self.draw_export_wizard(backend, viewport);
            }
            if self.settings_open {
                Self::draw_modal_backdrop(backend, viewport);
                self.draw_settings_dialog(backend, viewport);
            }
            if self.palette_open {
                // No `draw_modal_backdrop` call needed here: unlike the
                // dialog (which `Dialog::layout` centers as a *smaller*
                // box within whatever rect it's given), `Palette`'s own
                // `layout` treats the rect it's given as its own final,
                // already-placed box — `cell_layout`/`pixel_layout` stack
                // its title/query/item rows to fill exactly
                // `(viewport_width, viewport_height)`, no centering. Handing
                // it the full `viewport` here (same as every other overlay)
                // makes the popup box itself span the whole screen, so its
                // own backdrop fill (`cell_paint`/`native_surface_paint`'s
                // `surface.fill`/`surface_fill_rounded_rect` over `area`)
                // already dims every cell behind it.
                backend.draw_dyn(viewport, &self.palette, &());
            }
        } else {
            self.viewport_rect.set(None);
        }

        // ── Toast notifications ────────────────────────────────────────
        // Painted last (topmost, like the Electron reference's own
        // `toastHost`, appended after its `overlayHost`) so a toast
        // stays visible even while the New Connection dialog or palette
        // is open. Purely declarative + app-timed, like every other
        // `Toast`/`ToastOverlay` consumer in this crate — see that
        // primitive's module doc.
        if !self.toasts.is_empty() {
            let overlay = self.build_toast_overlay();
            backend.draw_dyn(layout.window_bounds, &overlay, &());
        }

        // ── App menu dropdown cascade ────────────────────────────────
        // Painted last, on top of every region above (sidebar, tab strip,
        // toolbar, editor, status bar, any dialog/palette/toast) so an
        // open File/Edit/… dropdown is never drawn under content that
        // paints after the bar strip itself (which painted early, at the
        // top of this method, through `build_menu_bar().present`). A
        // no-op when nothing is open, and under `ResolvedMenuStyle::Native`
        // (the platform owns that cascade there).
        if let Some(bar_rect) = self.menu_bar_rect.get() {
            self.menu.render_dropdown(backend, bar_rect);
        }

        // The runtime's generic focus ring is painted outside this
        // method entirely: every runner (`macos::run::render_frame` and
        // its GTK/Win/TUI counterparts) calls `runtime::focused_stop_rect`
        // and `Backend::draw_focus_ring` *after* `render_content` returns,
        // against whichever widget `backend.focus_tree()` currently holds
        // focused — independent of `Focus`/`has_focus` above — using
        // `theme.accent_fg` as it stands at that later point.
        // `Interactive::focus_ring`'s `FocusIndicator::Bounds` default
        // (not overridden by `DataTable`, `Dialog` or any other primitive
        // this app draws) rings that widget's *whole* painted rect in it,
        // so any pane the runtime focuses — the results table included —
        // would otherwise get a permanent loud-accent box neither
        // `DataTable` nor this method ever asked for.
        //
        // Unlike `draw_editor_pane`'s single scoped swap — which works
        // because `TextInput::paint` reads the theme synchronously inside
        // that one `draw_dyn` call — there is no `ShellApp`/`AppLogic`
        // hook between this method returning and that later paint, so the
        // theme state left behind here is the only lever reaching it.
        // Every control in this frame that itself needs the real accent
        // (the connection combo's field, the dialog/palette's own fields)
        // already painted above, so closing out on `DIVIDER_COLOR` keeps
        // that generic ring neutral for whichever widget holds focus,
        // matching this app's policy of reserving the real accent for the
        // active-tab indicator and the editor's own focus tint.
        backend.set_theme(Theme {
            accent_fg: DIVIDER_COLOR,
            ..app_theme()
        });
    }

    fn frame_tree(&self) -> FrameTree {
        let mut tree = FrameTree::new();
        if let Some(r) = self.sidebar_rect.get() {
            tree.push(self.sidebar.id, r, Box::new(self.sidebar.clone()));
        }
        if let Some(r) = self.ai_chat_rect.get() {
            tree.push(self.ai_chat.id, r, Box::new(self.ai_chat.clone()));
        }
        for (i, chip) in self.ai_chips.iter().enumerate() {
            if let Some(r) = self.ai_chip_rects.get(i).and_then(Cell::get) {
                let mut button = quadraui::Button::new(
                    WidgetId::new(format!("{AI_CHIP_PREFIX}{i}")),
                    &chip.label,
                );
                button.variant = ButtonVariant::Secondary;
                tree.push(button.id, r, Box::new(button));
            }
        }
        if let Some(r) = self.tabs_rect.get() {
            tree.push(self.workspace.id, r, Box::new(self.workspace.clone()));
        }
        if let Some(r) = self.cmd_center_rect.get() {
            let center = self.build_command_center();
            tree.push(center.id, r, Box::new(center));
        }
        if let Some(r) = self.toolbar_rect.get() {
            let toolbar = self.build_toolbar();
            tree.push(toolbar.id, r, Box::new(toolbar));
        }
        if let Some(r) = self.connection_combo_rect.get() {
            tree.push(
                self.connection_combo.id,
                r,
                Box::new(self.connection_combo.clone()),
            );
        }
        if let Some(r) = self.main_split_rect.get() {
            tree.push(
                WidgetId::new(MAIN_SPLIT_ID),
                r,
                Box::new(self.build_main_split()),
            );
        }
        if let Some(r) = self.editor_rect.get() {
            let editor = self.build_editor();
            tree.push(editor.id, r, Box::new(editor));
        }
        if let Some(r) = self.completions_rect.get() {
            if let Some(popup) = &self.completions {
                tree.push(popup.id, r, Box::new(popup.clone()));
            }
        }
        if let Some(r) = self.results_split_rect.get() {
            tree.push(
                WidgetId::new(RESULTS_SPLIT_ID),
                r,
                Box::new(self.build_results_split()),
            );
        }
        if let Some(r) = self.table_rect.get() {
            let table = self.build_table();
            tree.push(table.id, r, Box::new(table));
        }
        if let Some(r) = self.info_scroll_rect.get() {
            // Uses the same viewport-corrected copy painting uses — see
            // `info_scroll_with_viewport`'s doc. `frame_tree` has no
            // backend handle to re-derive `draw_info_panel`'s exact
            // header/divider carve-out, so this registers the full panel
            // rect; the one-line header band being technically part of
            // the hit/wheel region too is a minor, acceptable imprecision
            // next to the real bug (a zero-size clip rect) this fixes.
            let view = self.info_scroll_with_viewport(r);
            tree.push(view.id, r, Box::new(view));
        }
        if let Some(r) = self.er_band_rect.get() {
            let band = self.build_er_band();
            tree.push(band.id, r, Box::new(band));
        }
        if let Some(r) = self.er_reset_button_rect.get() {
            let button = self.build_er_reset_button();
            tree.push(button.id, r, Box::new(button));
        }
        if let Some(r) = self.perf_run_button_rect.get() {
            let button = self.build_perf_run_button();
            tree.push(button.id, r, Box::new(button));
        }
        if let Some(r) = self.view_toggle_tree_rect.get() {
            let button = self.build_view_toggle_button(SidebarViewMode::Tree);
            tree.push(button.id, r, Box::new(button));
        }
        if let Some(r) = self.view_toggle_grid_rect.get() {
            let button = self.build_view_toggle_button(SidebarViewMode::Grid);
            tree.push(button.id, r, Box::new(button));
        }
        if let Some(r) = self.connections_grid_rect.get() {
            let grid = self.build_connections_grid();
            tree.push(grid.id, r, Box::new(grid));
        }
        // The multi-statement query tab's mini `DataTable`s and
        // `MultiSectionView` headers are read-only, same as the Electron
        // reference's own no-op `onSelect`/`onColumnResize` handlers for
        // them (see `Self::build_multiquery_table`'s own doc) — painted
        // only, never pushed here. Its `SplitTree`'s own dividers are
        // handled as raw, unrouted pointer events in `handle` instead
        // (same convention as the ER diagram's pan/zoom below), so the
        // tree itself isn't pushed either.
        // The `DiffView` and ER `Canvas` panes are read-mostly in this
        // showcase (no click/scroll behaviour wired for either — the ER
        // diagram's drag-to-pan/scroll-to-zoom are handled as raw,
        // unrouted `UiEvent::MouseDown`/`MouseMoved`/`Scroll` in
        // `handle` instead, since they act on the whole pane rather
        // than a widget-owned gesture) and so are painted only, never
        // pushed here — same "nothing to route" reasoning the sidebar's
        // own tree already follows for a collapsed section.
        // Both overlays paint centered within `backend.viewport().rect()`
        // (see `Dialog::layout`'s `box_x = viewport.x + (viewport.width -
        // measure.width) * 0.5`); `frame_tree` must hand them back the
        // *exact* rect `render_content` last painted them into, cached in
        // `viewport_rect`, or their hit-tested geometry silently diverges
        // from their painted geometry and every click inside misroutes.
        if self.dialog_open {
            if let Some(r) = self.viewport_rect.get() {
                let dialog = Self::with_form(self.build_dialog(), self.build_new_connection_form());
                tree.push(dialog.id, r, Box::new(dialog));
            }
        }
        if self.palette_open {
            if let Some(r) = self.viewport_rect.get() {
                tree.push(self.palette.id, r, Box::new(self.palette.clone()));
            }
        }
        // Export wizard: the modal chrome at the cached viewport rect,
        // plus whichever real sub-widget the current step painted into
        // its `DialogInput::ContentSlot` (see `draw_export_wizard`'s own
        // doc on why each must be registered at the exact rect it was
        // painted into).
        if self.export_wizard_open {
            if let Some(r) = self.viewport_rect.get() {
                let dialog = self.build_export_dialog(self.export_content_height.get());
                tree.push(dialog.id, r, Box::new(dialog));
            }
            if let Some(r) = self.export_format_select_rect.get() {
                let select = self.export_select_widget();
                tree.push(select.id, r, Box::new(select));
            }
            if let Some(r) = self.export_browse_button_rect.get() {
                let mut button =
                    quadraui::Button::new(WidgetId::new(EXPORT_BROWSE_BUTTON_ID), "Browse...");
                button.variant = ButtonVariant::Secondary;
                tree.push(button.id, r, Box::new(button));
            }
            if let Some(r) = self.export_toggles_form_rect.get() {
                let form = self.build_export_options_form();
                tree.push(form.id, r, Box::new(form));
            }
            if let Some(r) = self.export_folder_picker_rect.get() {
                if let Some(picker) = self.export_folder_picker.clone() {
                    tree.push(WidgetId::new(EXPORT_FOLDER_PICKER_ID), r, Box::new(picker));
                }
            }
        }
        // Settings dialog: the modal chrome at the cached viewport rect,
        // plus the two standalone widgets `Self::draw_settings_dialog`
        // painted into its `DialogInput::ContentSlot` and the `Form`
        // beneath them — same "register the exact rect that was
        // painted into" convention as the export wizard above.
        if self.settings_open {
            if let Some(r) = self.viewport_rect.get() {
                let dialog = self.build_settings_dialog(self.settings_content_height.get());
                tree.push(dialog.id, r, Box::new(dialog));
            }
            if let Some(r) = self.settings_row_limit_rect.get() {
                let select = self.settings_row_limit_widget();
                tree.push(select.id, r, Box::new(select));
            }
            if let Some(r) = self.settings_autocomplete_rect.get() {
                let switch = self.settings_autocomplete_widget();
                tree.push(switch.id, r, Box::new(switch));
            }
            if let Some(r) = self.settings_form_rect.get() {
                let form = self.build_settings_form(self.settings_label_width_cache.get());
                tree.push(form.id, r, Box::new(form));
            }
        }
        // Bottom-panel Terminal tab: `TerminalBottomPanelContent::render`
        // is a plain `BackendWidget` (paint-only, no `Interactive`), so
        // the real `Terminal` widget this pushes at the exact same rect
        // is what actually gives the tab routing focus on a click and
        // lets `ShellApp::handle`'s terminal-input arm receive the
        // unconsumed keystrokes `Terminal`'s own contract bubbles up (see
        // that primitive's module doc: "every key... bubble[s] to the
        // host").
        if self.bottom_panel_active_tab == BOTTOM_PANEL_TERMINAL_TAB {
            if let Some(r) = self.terminal_state.lock().unwrap().last_rect {
                let terminal = Terminal {
                    id: WidgetId::new(TERMINAL_WIDGET_ID),
                    cells: Vec::new(),
                    scrollbar: None,
                };
                tree.push(terminal.id, r, Box::new(terminal));
            }
        }
        tree
    }

    /// Pushes [`app_theme`] to the backend every frame, ahead of the
    /// shell reading `chrome_line_height`/layout — the hook
    /// [`ShellApp::pre_render`]'s own doc names for exactly this
    /// (`set_theme`, so the shell's layout and this frame's paint agree
    /// on the same palette).
    fn pre_render(&self, backend: &mut dyn Backend) {
        backend.set_theme(app_theme());
    }

    fn handle(
        &mut self,
        event: UiEvent,
        backend: &mut dyn Backend,
        ctx: &ShellContext,
    ) -> Reaction {
        // On macOS Cmd is the shortcut modifier (the Electron reference
        // accepts `ctrlKey || metaKey`); fold it into `ctrl` so every
        // Ctrl+<key> shortcut below also answers to Cmd+<key>.
        let event = match event {
            UiEvent::KeyPressed {
                key,
                modifiers,
                repeat,
            } if modifiers.cmd && !modifiers.ctrl => UiEvent::KeyPressed {
                key,
                modifiers: Modifiers {
                    ctrl: true,
                    cmd: false,
                    ..modifiers
                },
                repeat,
            },
            other => other,
        };
        // ── Background task results (`quadraui::task`) ───────────────────
        // `Self::run_query`'s background task is the only `task::spawn`
        // call this app makes, so a successful `recv::<QueryResult>` is
        // unambiguous. A `None` here covers both "not a `UiEvent::User`
        // at all" and "a `QueryResult` whose task was cancelled" (a newer
        // `run_query` call superseded it) — both fall through to the rest
        // of `handle` exactly like any other event this app doesn't
        // recognise.
        if let Some((_, result)) = task::recv::<QueryResult>(&event) {
            self.query_task = None;
            self.apply_query_result(result);
            return Reaction::Redraw;
        }
        // ── Application menu bar ─────────────────────────────────────────
        // First crack at every event while no other modal owns input —
        // `AppMenu`'s own routing (`route`'s doc) already ignores
        // everything but its own Escape/mnemonic/pointer cases while
        // closed, so this never steals a keystroke this app's other
        // shortcuts (Ctrl+K, Ctrl+N, …) or the focused editor need.
        if !self.dialog_open
            && !self.palette_open
            && !self.export_wizard_open
            && !self.settings_open
        {
            if let Some(bar_rect) = self.menu_bar_rect.get() {
                match self
                    .menu
                    .handle_ui_event(&mut self.menu_state, &event, backend, bar_rect)
                {
                    Handled::Event(AppMenuEvent::Activated(id)) => {
                        return self.run_menu_command(id.as_str(), backend, ctx);
                    }
                    Handled::Event(AppMenuEvent::Changed(view)) => {
                        self.menu.view = view;
                        return Reaction::Redraw;
                    }
                    Handled::Event(_) => return Reaction::Redraw,
                    Handled::Consumed => return Reaction::Redraw,
                    Handled::Ignored => {}
                }
            }
        }
        match event {
            // ── Terminal tab: raw keys bubble here unconsumed (`Terminal`'s
            // own module doc: "a focused terminal lets every key... bubble
            // to the host's `AppLogic::handle`") — matched first so a
            // character that happens to collide with a global shortcut
            // ('q', 'n', 'k') types into the mock session instead of firing
            // it, the same way a real terminal would never let typing "q"
            // quit the host application.
            UiEvent::KeyPressed { key, modifiers, .. }
                if self.bottom_panel_active_tab == BOTTOM_PANEL_TERMINAL_TAB
                    && !self.dialog_open
                    && !self.palette_open
                    && !self.export_wizard_open =>
            {
                match &key {
                    Key::Named(NamedKey::Enter) => {
                        self.terminal_state.lock().unwrap().submit();
                        Reaction::Redraw
                    }
                    Key::Named(NamedKey::Backspace) => {
                        self.terminal_state.lock().unwrap().input.pop();
                        Reaction::Redraw
                    }
                    Key::Char(c) if !modifiers.ctrl && !modifiers.alt => {
                        self.terminal_state.lock().unwrap().input.push(*c);
                        Reaction::Redraw
                    }
                    _ => Reaction::Continue,
                }
            }
            UiEvent::KeyPressed {
                key: Key::Char('q') | Key::Named(NamedKey::Escape),
                ..
            } if !self.dialog_open && !self.palette_open && !self.export_wizard_open => {
                Reaction::Exit
            }
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Escape),
                ..
            } => {
                if self.export_wizard_open {
                    if self.export_browse_open {
                        self.export_browse_open = false;
                        self.export_folder_picker = None;
                    } else if self.export_step != ExportStep::Progress {
                        self.export_wizard_open = false;
                    }
                }
                self.dialog_open = false;
                self.palette_open = false;
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('k'),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } => {
                self.open_palette();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('n'),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } => {
                self.open_new_connection_dialog();
                Reaction::Redraw
            }

            // ── Menu bar accelerators ────────────────────────────────────
            // Same shortcuts `build_app_menu`'s items display, bound here
            // the same way Ctrl+K/Ctrl+N above already are — a menu click
            // and its accelerator both end up at the one handler method,
            // never two implementations of what the action does.
            UiEvent::KeyPressed {
                key: Key::Char('t'),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } if !self.dialog_open
                && !self.palette_open
                && !self.export_wizard_open
                && !self.settings_open =>
            {
                self.new_query_tab();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('w'),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } if !self.dialog_open
                && !self.palette_open
                && !self.export_wizard_open
                && !self.settings_open =>
            {
                self.close_active_tab();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('s'),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } if !self.dialog_open
                && !self.palette_open
                && !self.export_wizard_open
                && !self.settings_open =>
            {
                self.save_query();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('b'),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } => {
                ctx.shell_mut().toggle_sidebar();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('j'),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } => {
                ctx.shell_mut().toggle_bottom_panel();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('a' | 'A'),
                modifiers:
                    Modifiers {
                        ctrl: true,
                        shift: true,
                        ..
                    },
                ..
            } => {
                self.toggle_ai_panel();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Char('f' | 'F'),
                modifiers:
                    Modifiers {
                        ctrl: true,
                        shift: true,
                        ..
                    },
                ..
            } => {
                self.format_sql();
                Reaction::Redraw
            }
            UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers { ctrl: true, .. },
                ..
            } if !self.dialog_open
                && !self.palette_open
                && !self.export_wizard_open
                && !self.settings_open =>
            {
                self.run_query(backend);
                Reaction::Redraw
            }

            // ── New Connection dialog ───────────────────────────────────
            UiEvent::MessageDialogResolved(id) if self.dialog_open => {
                match id.as_str() {
                    DIALOG_CONNECT => self.connect_new_connection(backend),
                    DIALOG_CANCEL => {
                        self.dialog_open = false;
                        self.last_event = "new connection cancelled".into();
                    }
                    _ => {}
                }
                Reaction::Redraw
            }
            UiEvent::Form(id, event) if id.as_str() == DIALOG_ID => {
                self.apply_new_connection_form_event(event);
                Reaction::Redraw
            }

            // ── Export wizard ────────────────────────────────────────────
            UiEvent::MessageDialogResolved(id) if self.export_wizard_open => {
                match id.as_str() {
                    EXPORT_CANCEL => {
                        self.export_wizard_open = false;
                        self.last_event = "export wizard cancelled".into();
                    }
                    EXPORT_BACK => self.export_step = ExportStep::Format,
                    EXPORT_NEXT => self.export_step = ExportStep::Destination,
                    EXPORT_START => self.start_export_run(backend),
                    _ => {}
                }
                Reaction::Redraw
            }
            UiEvent::Form(id, FormEvent::DropdownChanged { selected_idx, .. })
                if id.as_str() == EXPORT_FORMAT_SELECT_ID =>
            {
                self.export_format.selected_idx = selected_idx;
                Reaction::Redraw
            }
            UiEvent::Form(
                id,
                FormEvent::ToggleChanged {
                    id: field_id,
                    value,
                },
            ) if id.as_str() == EXPORT_FORM_ID => {
                match field_id.as_str() {
                    FIELD_EXPORT_HEADERS => self.export_include_headers = value,
                    FIELD_EXPORT_OVERWRITE => self.export_overwrite = value,
                    _ => {}
                }
                Reaction::Redraw
            }
            UiEvent::ButtonActivated { widget } if widget.as_str() == EXPORT_BROWSE_BUTTON_ID => {
                self.open_export_browse();
                Reaction::Redraw
            }
            UiEvent::PathPicker(id, action) if id.as_str() == EXPORT_FOLDER_PICKER_ID => {
                match action {
                    PathPickerAction::Confirmed { path } => {
                        self.export_destination = path.display().to_string();
                        self.export_browse_open = false;
                        self.export_folder_picker = None;
                    }
                    PathPickerAction::Cancelled => {
                        self.export_browse_open = false;
                        self.export_folder_picker = None;
                    }
                    other => {
                        if let Some(picker) = &mut self.export_folder_picker {
                            let visible_rows = self
                                .export_folder_picker_rect
                                .get()
                                .map(|r| (r.height / backend.line_height().max(1.0)) as usize)
                                .unwrap_or(10)
                                .saturating_sub(PALETTE_CHROME_ROWS);
                            picker.apply(&other, visible_rows.max(1));
                        }
                    }
                }
                Reaction::Redraw
            }

            // ── Settings dialog ──────────────────────────────────────────
            UiEvent::MessageDialogResolved(id) if self.settings_open => {
                match id.as_str() {
                    SETTINGS_SAVE => self.save_settings_dialog(backend),
                    SETTINGS_CANCEL => self.close_settings_dialog(),
                    _ => {}
                }
                Reaction::Redraw
            }
            UiEvent::Form(id, FormEvent::DropdownChanged { selected_idx, .. })
                if id.as_str() == SETTINGS_ROW_LIMIT_SELECT_ID =>
            {
                self.settings_row_limit_select.selected_idx = selected_idx;
                self.settings_draft.row_limit = SETTINGS_ROW_LIMIT_OPTIONS
                    .get(selected_idx)
                    .copied()
                    .unwrap_or(self.settings_draft.row_limit);
                Reaction::Redraw
            }
            UiEvent::SwitchToggled { widget, value }
                if widget.as_str() == SETTINGS_AUTOCOMPLETE_SWITCH_ID =>
            {
                self.settings_autocomplete_switch.value = value;
                self.settings_draft.auto_complete = value;
                Reaction::Redraw
            }
            UiEvent::Form(id, event) if id.as_str() == SETTINGS_FORM_ID => {
                match event {
                    FormEvent::ToggleChanged {
                        id: field_id,
                        value,
                    } => match field_id.as_str() {
                        FIELD_SETTINGS_WORD_WRAP => self.settings_draft.word_wrap = value,
                        FIELD_SETTINGS_LINE_NUMBERS => self.settings_draft.line_numbers = value,
                        _ => {}
                    },
                    FormEvent::TextInputChanged {
                        id: field_id,
                        value,
                    } if field_id.as_str() == FIELD_SETTINGS_CONN_STRING => {
                        self.settings_draft.conn_string = value;
                    }
                    _ => {}
                }
                Reaction::Redraw
            }

            // ── Ctrl+K palette ──────────────────────────────────────────
            UiEvent::Palette(_, PaletteEvent::ItemConfirmed { idx }) => {
                if let Some(label) = self
                    .palette
                    .items
                    .get(idx)
                    .map(|i| styled_text_plain(&i.text))
                {
                    self.run_palette_action(&label, backend);
                }
                Reaction::Redraw
            }
            UiEvent::Palette(_, PaletteEvent::QueryChanged { value }) => {
                self.palette.query = value.clone();
                let needle = value.to_lowercase();
                self.palette.items = self
                    .palette_actions()
                    .into_iter()
                    .filter(|a| needle.is_empty() || a.to_lowercase().contains(&needle))
                    .map(|label| PaletteItem {
                        text: StyledText::plain(label),
                        detail: None,
                        icon: None,
                        match_positions: Vec::new(),
                        depth: 0,
                        expandable: false,
                        expanded: false,
                    })
                    .collect();
                self.palette.selected_idx = 0;
                Reaction::Redraw
            }
            UiEvent::Palette(_, PaletteEvent::SelectionChanged { idx }) => {
                self.palette.selected_idx = idx;
                Reaction::Redraw
            }
            UiEvent::Palette(_, PaletteEvent::Closed) => {
                self.palette_open = false;
                Reaction::Redraw
            }
            UiEvent::Palette(..) => Reaction::Redraw,

            // ── CommandCenter: back/forward cycle tabs, search opens palette ──
            UiEvent::CommandCenterActivated { target, .. } => {
                match target {
                    CommandCenterTarget::Back => {
                        if let Some(ev) = self.workspace.cycle(-1) {
                            self.record_workspace(&[ev]);
                        }
                    }
                    CommandCenterTarget::Forward => {
                        if let Some(ev) = self.workspace.cycle(1) {
                            self.record_workspace(&[ev]);
                        }
                    }
                    CommandCenterTarget::Search => self.open_palette(),
                }
                Reaction::Redraw
            }

            // ── Sidebar tree ─────────────────────────────────────────────
            UiEvent::Sidebar(_, action) => {
                self.sidebar.apply(&action);
                match action {
                    SidebarAction::RowToggleExpand { path, .. } => self.toggle_expand(&path),
                    SidebarAction::RowActivated { path, .. } if path.len() == 3 => {
                        let conn = &CONNECTIONS[path[0] as usize];
                        let table = conn.tables[path[2] as usize];
                        self.open_table(table, true);
                    }
                    // Right-click a table row — "Compare schema..." —
                    // same wiring as the Electron reference's sidebar
                    // context menu. Native-only
                    // (`Backend::show_context_menu`'s own doc: a no-op
                    // off macOS); the cross-backend entry point every
                    // backend actually gets is the Ctrl+K palette's own
                    // "Compare schema..." above.
                    SidebarAction::ContextMenuRequested { path, position, .. }
                        if path.len() == 3 =>
                    {
                        let conn = &CONNECTIONS[path[0] as usize];
                        let table = conn.tables[path[2] as usize];
                        let item_id =
                            WidgetId::new(format!("{CTXMENU_COMPARE_SCHEMA_PREFIX}{table}"));
                        let menu = ContextMenu {
                            id: WidgetId::new(SIDEBAR_CTXMENU_ID),
                            items: vec![ContextMenuItem {
                                id: Some(item_id),
                                label: StyledText::plain("Compare schema..."),
                                ..Default::default()
                            }],
                            selected_idx: 0,
                            bg: None,
                            placement: Default::default(),
                            glyphs: Default::default(),
                        };
                        backend.show_context_menu(&menu, position);
                    }
                    _ => {}
                }
                Reaction::Redraw
            }

            // Native context-menu activation — currently only the
            // sidebar's "Compare schema..." item (see
            // `CTXMENU_COMPARE_SCHEMA_PREFIX`'s own doc for why the
            // table name is encoded into the item id rather than
            // tracked as separate state).
            UiEvent::ContextMenuItemActivated(id) => {
                if let Some(table) = id.as_str().strip_prefix(CTXMENU_COMPARE_SCHEMA_PREFIX) {
                    self.open_schema_diff_tab(table);
                }
                Reaction::Redraw
            }

            // ── ER diagram: drag-to-pan, scroll-to-zoom, Reset view ──────
            // Whole-pane gestures, not a per-shape `Canvas` interaction
            // (`Canvas` has no built-in pan/zoom transform of its own —
            // see its module doc), so these are handled as raw,
            // unrouted pointer events rather than a `UiEvent::Canvas`
            // sub-event: the ER canvas is deliberately never pushed
            // into `frame_tree` (see that method's own doc), so a
            // `MouseDown`/`MouseMoved`/`Scroll` over its rect bubbles
            // here unmodified.
            UiEvent::ButtonActivated { widget } if widget.as_str() == ER_RESET_ACTION_ID => {
                self.reset_er_view();
                Reaction::Redraw
            }
            UiEvent::MouseDown {
                button: MouseButton::Left,
                position,
                ..
            } if self.active_tab_kind() == TabKind::ErDiagram
                && self
                    .er_canvas_rect
                    .get()
                    .is_some_and(|r| r.contains(position)) =>
            {
                self.er_dragging = true;
                self.er_last_drag = Some(position);
                Reaction::Continue
            }
            UiEvent::MouseMoved { position, .. } if self.er_dragging => {
                if let Some(last) = self.er_last_drag {
                    self.er_pan_x += position.x - last.x;
                    self.er_pan_y += position.y - last.y;
                }
                self.er_last_drag = Some(position);
                Reaction::Redraw
            }
            UiEvent::MouseUp { .. } if self.er_dragging => {
                self.er_dragging = false;
                self.er_last_drag = None;
                Reaction::Redraw
            }
            UiEvent::Scroll {
                position, delta, ..
            } if self.active_tab_kind() == TabKind::ErDiagram => {
                if let Some(rect) = self.er_canvas_rect.get() {
                    if rect.contains(position) {
                        self.zoom_er_at(rect, position, delta.y);
                    }
                }
                Reaction::Redraw
            }

            // ── Multi-statement query tab: drag the SplitTree dividers ──
            // Same raw, unrouted shape as the ER canvas's pan/zoom above
            // — `SplitTreeApp`'s own convention (`split_tree_app.rs`),
            // since the tree itself isn't pushed into `frame_tree` (see
            // that method's own doc).
            UiEvent::MouseDown {
                button: MouseButton::Left,
                position,
                ..
            } if self.active_tab_kind() == TabKind::MultiQuery => {
                if let Some(rect) = self.multiquery_tree_rect.get() {
                    let tree = self.build_multiquery_tree();
                    let tree_layout = backend.layout_primitive(rect, &tree);
                    if let Some(split_index) =
                        tree_layout.hit_test_divider(position, MULTIQUERY_DIVIDER_TOLERANCE)
                    {
                        if let Some(div) = tree_layout
                            .dividers
                            .iter()
                            .find(|d| d.split_index == split_index)
                        {
                            self.multiquery_drag.begin(DragTarget::SplitDivider {
                                tree: WidgetId::new(MULTI_QUERY_TREE_ID),
                                divider: *div,
                            });
                        }
                    }
                }
                Reaction::Continue
            }
            UiEvent::MouseMoved { position, buttons } if self.multiquery_drag.is_active() => {
                let events = dispatch_mouse_drag(&self.multiquery_drag, position, buttons);
                let mut redraw = false;
                for ev in events {
                    if let UiEvent::SplitDividerDragged {
                        split_index,
                        new_ratio,
                        ..
                    } = ev
                    {
                        if split_index == 0 {
                            self.multiquery_ratio_outer = new_ratio;
                        } else {
                            self.multiquery_ratio_inner = new_ratio;
                        }
                        redraw = true;
                    }
                }
                if redraw {
                    Reaction::Redraw
                } else {
                    Reaction::Continue
                }
            }
            UiEvent::MouseUp { .. } if self.multiquery_drag.is_active() => {
                self.multiquery_drag.end();
                Reaction::Continue
            }

            // ── Performance tab: run the simulated benchmark ─────────────
            UiEvent::ButtonActivated { widget } if widget.as_str() == PERF_RUN_BUTTON_ID => {
                self.start_perf_run(backend);
                Reaction::Redraw
            }

            // ── Sidebar connections grid / list-grid toggle ──────────────
            UiEvent::ButtonActivated { widget } if widget.as_str() == VIEW_TOGGLE_TREE_ID => {
                self.sidebar_view_mode = SidebarViewMode::Tree;
                self.last_event = "switched to connections list view".into();
                Reaction::Redraw
            }
            UiEvent::ButtonActivated { widget } if widget.as_str() == VIEW_TOGGLE_GRID_ID => {
                self.sidebar_view_mode = SidebarViewMode::Grid;
                self.last_event = "switched to connections grid view".into();
                Reaction::Redraw
            }
            UiEvent::IconGrid(id, event) if id.as_str() == CONNECTIONS_GRID_ID => {
                match event {
                    IconGridEvent::SelectionChanged { idx }
                    | IconGridEvent::ItemActivated { idx } => {
                        self.select_connection_from_grid(idx);
                    }
                    _ => {}
                }
                Reaction::Redraw
            }

            // ── AI assistant panel ───────────────────────────────────────
            UiEvent::Chat(id, event) if id == self.ai_chat.id => {
                self.ai_chat.apply(&event);
                if let ChatEvent::Submit { text } = event {
                    self.send_ai_message(text, backend);
                }
                Reaction::Redraw
            }
            UiEvent::ButtonActivated { widget } if widget.as_str().starts_with(AI_CHIP_PREFIX) => {
                if let Some(idx) = widget
                    .as_str()
                    .strip_prefix(AI_CHIP_PREFIX)
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.activate_ai_chip(idx, backend);
                }
                Reaction::Redraw
            }
            // Live pointer tracking for the suggested-query chips' hover
            // popover — placed after the guarded ER-diagram `MouseMoved`
            // arm above (which only fires `if self.er_dragging`) so
            // dragging the ER canvas still wins when active; this arm
            // then catches every other `MouseMoved`, the same
            // raw/unrouted shape the ER pan/zoom handling above already
            // uses, since hover-delay/dismiss timing isn't something any
            // widget here reports as its own event.
            UiEvent::MouseMoved { position, .. } => {
                let hovered = self
                    .ai_chip_rects
                    .iter()
                    .enumerate()
                    .find(|(i, r)| {
                        *i < self.ai_chips.len() && r.get().is_some_and(|r| r.contains(position))
                    })
                    .map(|(i, _)| i);
                if hovered != self.ai_hover_chip_idx {
                    self.ai_hover_chip_idx = hovered;
                    if hovered.is_some() {
                        self.ai_hover_ticks = AI_HOVER_DELAY_TICKS;
                        backend.request_frame_in(AI_TICK_INTERVAL);
                    } else if self.ai_popover_chip_idx.is_some() && self.ai_dismiss_ticks == 0 {
                        self.ai_dismiss_ticks = AI_HOVER_DISMISS_TICKS;
                        backend.request_frame_in(AI_TICK_INTERVAL);
                    }
                    Reaction::Redraw
                } else {
                    Reaction::Continue
                }
            }

            // ── Tab strip ─────────────────────────────────────────────────
            UiEvent::Workspace(_, intent) => {
                let events = self.workspace.apply(intent);
                self.record_workspace(&events);
                self.sync_active_table_after_workspace_change();
                Reaction::Redraw
            }

            // ── Toolbar ───────────────────────────────────────────────────
            UiEvent::Toolbar(_, ToolbarEvent::ButtonClicked { id, is_active }) => {
                match id.as_str() {
                    TOOLBAR_RUN => self.run_query(backend),
                    TOOLBAR_FORMAT => self.format_sql(),
                    TOOLBAR_SAVE => self.save_query(),
                    TOOLBAR_NEW_CONNECTION => self.open_new_connection_dialog(),
                    TOOLBAR_EXPORT => self.try_open_export_wizard(backend),
                    TOOLBAR_AUTORUN => {
                        self.auto_run = is_active;
                        self.last_event = if is_active {
                            "auto-run enabled".into()
                        } else {
                            "auto-run disabled".into()
                        };
                    }
                    _ => {}
                }
                Reaction::Redraw
            }

            // ── Toolbar overflow: narrow width folded Format/New Conn/
            // Auto-run into the trailing `»` affordance. Opens them as a
            // native context menu (`Backend::show_context_menu`'s own
            // doc: a no-op on a backend with no native popup, so
            // TUI/GTK/Win-GUI read `last_event` instead).
            UiEvent::Toolbar(_, ToolbarEvent::OverflowRequested { .. }) => {
                if let Some(rect) = self.toolbar_rect.get() {
                    let toolbar = self.build_toolbar();
                    let layout = backend.layout_primitive(rect, &toolbar);
                    let dropped = layout.layout.overflowed_items();
                    if !dropped.is_empty() {
                        let anchor_item = layout
                            .layout
                            .visible_items
                            .iter()
                            .find(|item| item.kind == ToolbarItemKind::Overflow);
                        let anchor = anchor_item.map_or(
                            Point::new(rect.x + rect.width, rect.y + rect.height),
                            |item| {
                                Point::new(
                                    rect.x + item.bounds.x,
                                    rect.y + item.bounds.y + item.bounds.height,
                                )
                            },
                        );
                        backend.show_context_menu(
                            &ContextMenu {
                                id: WidgetId::new(TOOLBAR_OVERFLOW_MENU_ID),
                                items: dropped,
                                selected_idx: 0,
                                bg: None,
                                placement: Default::default(),
                                glyphs: Default::default(),
                            },
                            anchor,
                        );
                    }
                }
                Reaction::Redraw
            }

            // ── Standalone ComboBox: active connection ───────────────────
            UiEvent::Form(id, FormEvent::ComboBoxTextChanged { value, .. })
                if id.as_str() == CONNECTION_COMBO_ID =>
            {
                self.connection_combo.text = value;
                self.connection_combo.open = true;
                Reaction::Redraw
            }
            UiEvent::Form(id, FormEvent::ComboBoxCommitted { value, .. })
                if id.as_str() == CONNECTION_COMBO_ID =>
            {
                self.connection_combo.committed = value.clone();
                self.connection_combo.text = value.clone();
                self.connection_combo.open = false;
                if let Some(idx) = self.connection_names.iter().position(|n| *n == value) {
                    self.active_connection = idx;
                }
                Reaction::Redraw
            }
            UiEvent::Form(id, FormEvent::ComboBoxCancelled { .. })
                if id.as_str() == CONNECTION_COMBO_ID =>
            {
                self.connection_combo.text = self.connection_combo.committed.clone();
                self.connection_combo.open = false;
                Reaction::Redraw
            }

            // ── SQL editor (standalone TextInput, rides UiEvent::Form) ───
            UiEvent::Form(id, FormEvent::TextInputChanged { value, .. })
                if id.as_str() == EDITOR_ID =>
            {
                self.focus = Focus::Editor;
                self.editor.set_text(value);
                self.refresh_completions();
                if self.auto_run {
                    self.run_query_sync();
                }
                Reaction::Redraw
            }

            // ── Completions popup ────────────────────────────────────────
            UiEvent::CompletionItemActivated(id, idx) if id.as_str() == COMPLETIONS_ID => {
                self.accept_completion(idx);
                Reaction::Redraw
            }
            UiEvent::List(id, ListViewEvent::SelectionChanged { .. })
                if id.as_str() == COMPLETIONS_ID =>
            {
                Reaction::Redraw
            }
            UiEvent::List(id, ListViewEvent::KeyPressed { .. })
                if id.as_str() == COMPLETIONS_ID =>
            {
                self.completions = None;
                Reaction::Redraw
            }

            // ── Splits: editor/results and table/info dividers ───────────
            UiEvent::SplitDividerDragged {
                tree, new_ratio, ..
            } if tree.as_str() == MAIN_SPLIT_ID => {
                self.split_main_ratio = new_ratio;
                Reaction::Redraw
            }
            UiEvent::SplitDividerDragged {
                tree, new_ratio, ..
            } if tree.as_str() == RESULTS_SPLIT_ID => {
                self.split_results_ratio = new_ratio;
                Reaction::Redraw
            }

            // ── Results table ─────────────────────────────────────────────
            UiEvent::DataTable(id, event) if id.as_str() == TABLE_ID => {
                match event {
                    DataTableEvent::RowSelected { idx } | DataTableEvent::RowActivated { idx } => {
                        self.focus = Focus::Table;
                        self.results_selected = Some(idx);
                    }
                    DataTableEvent::Scroll { delta, .. } => {
                        self.results_scroll =
                            self.results_scroll.saturating_add_signed(delta as isize);
                    }
                    DataTableEvent::ColumnResized { overrides, .. } => {
                        // `DataTable`'s own live divider-drag already
                        // resolves the correct reciprocal result, so
                        // `overrides` is applied directly with no
                        // app-side freezing of the other columns needed.
                        self.results_column_overrides = overrides;
                    }
                    _ => {}
                }
                Reaction::Redraw
            }

            // ── Column-info ScrollView ────────────────────────────────────
            UiEvent::ScrollView(id, ScrollViewEvent::Scrolled { offset })
                if id.as_str() == INFO_SCROLL_ID =>
            {
                self.info_scroll.scroll_offset = offset;
                Reaction::Redraw
            }

            // ── Drop a .sql file onto the query tab ──────────────────────
            UiEvent::FilesDropped { paths, .. } => {
                if let Some(path) = paths
                    .into_iter()
                    .find(|p| p.extension().and_then(|e| e.to_str()) == Some("sql"))
                {
                    self.load_sql_file(&path);
                }
                Reaction::Redraw
            }

            _ => Reaction::Continue,
        }
    }

    /// Mirrors the shell's own panel-switch state into
    /// [`Self::sidebar_panel`] — `render_content` only receives
    /// [`ShellLayout`] (bounds, not panel identity), so this is the one
    /// hook that tells the app which panel the activity bar now shows
    /// (a mouse click on the sparkle/"A" icon, or any programmatic
    /// switch).
    /// Resolves once, at startup, which style [`Self::menu`] presents
    /// in — real on every backend either way (see [`build_app_menu`]'s
    /// own doc): native where `Backend::backend_caps().native_menu` is
    /// set (macOS today, via `Backend::effective_menu_style`), painted
    /// in-window everywhere else (GTK, Win-GUI, TUI). `effective_menu_style`
    /// is a fixed property of which backend compiled in, not something
    /// that changes mid-run, so resolving it once here (rather than every
    /// frame) is sufficient — unlike `AppMenu::handle_ui_event`'s own
    /// per-event resync, which this app's raw-event dispatch in
    /// [`Self::handle`] never calls (see that method's own doc on why).
    fn setup(&mut self, backend: &mut dyn Backend) {
        self.menu.native = backend.effective_menu_style() == ResolvedMenuStyle::Native;
        if self.guess_nerd_fonts && !backend.nerd_fonts_enabled() {
            // Only a backend that starts conservative (`false`) reaches
            // here — quadraui's GUI backends already default `true`
            // (they bundle and self-register the codicon font at
            // construction; see `Backend::set_nerd_fonts`'s own doc), so
            // this is a no-op there regardless of OS. TUI starts `false`
            // deliberately, since terminal Nerd Font support can't be
            // queried — matches vimcode's own TUI entry point: Linux/
            // macOS terminals commonly carry a patched Nerd Font;
            // Windows terminal fonts (Consolas, Cascadia Mono) don't by
            // default, so guess from the target OS the same way.
            //
            // `guess_nerd_fonts` defaults to `false` and is opted into
            // only by the real terminal entry point
            // (`examples/tui_db_client.rs`'s `main`, via
            // `DbClientApp::with_os_nerd_fonts_guess`) — never by
            // `DbClientApp::new()` directly, since `TuiDriver`'s headless
            // tests build the app the same way and assert on specific
            // fallback text; a guessed-on Nerd Font glyph would replace
            // that text with a PUA codepoint the test harness can't
            // render, breaking assertions that have nothing to do with
            // icons.
            backend.set_nerd_fonts(!cfg!(target_os = "windows"));
        }
    }

    /// A painted (non-native) menu bar needs a real row of its own above
    /// the existing [`CommandCenter`] strip — [`Self::render_content`]
    /// splits [`ShellLayout::title_bar_bounds`] into the menu's own
    /// top row plus the `CommandCenter`'s original row beneath it, so
    /// the title bar needs one extra line-height reserved for it ahead
    /// of the first layout. A native menu bar needs none: it installs
    /// outside the window entirely, so the title bar stays its original
    /// height.
    fn setup_shell(&mut self, ctx: &ShellContext) {
        if !self.menu.native {
            ctx.shell_mut().title_bar_height_lh = 2.5;
        }
    }

    /// Polled once per dispatch by [`crate::shell_adapter::ShellAdapter`]
    /// — see that hook's own doc: "an action handler that jumps straight
    /// to a different panel... without the user clicking the
    /// ActivityBar", exactly `View > Toggle AI Assistant`'s own case.
    fn take_injected_events(&mut self) -> Vec<UiEvent> {
        std::mem::take(&mut self.injected_events)
    }

    fn take_requested_panel(&mut self) -> Option<WidgetId> {
        self.requested_panel.take()
    }

    /// `View > Open Terminal`'s own equivalent of [`Self::take_requested_panel`]
    /// for the bottom-panel tab strip — see that trait method's own doc.
    fn take_requested_bottom_panel_tab(&mut self) -> Option<WidgetId> {
        self.requested_bottom_panel_tab.take()
    }

    fn on_shell_event_ctx(&mut self, event: &ShellEvent, _ctx: &ShellContext) {
        if let ShellEvent::PanelChanged { panel_id } = event {
            let placeholder = match panel_id.as_str() {
                PLACEHOLDER_SEARCH_ID => Some("search"),
                PLACEHOLDER_HISTORY_ID => Some("history"),
                PLACEHOLDER_EXTENSIONS_ID => Some("extensions"),
                _ => None,
            };
            if let Some(name) = placeholder {
                self.pending_toast =
                    Some(format!("\"{name}\" isn't wired up in this reference pass"));
                self.requested_panel = Some(WidgetId::new(match self.sidebar_panel {
                    SidebarPanel::Ai => AI_PANEL_ID,
                    SidebarPanel::Explorer => "panel:connections",
                }));
                return;
            }
            self.sidebar_panel = if panel_id.as_str() == AI_PANEL_ID {
                SidebarPanel::Ai
            } else {
                SidebarPanel::Explorer
            };
        }
        // The gear icon pinned to the bottom of the activity bar opens a
        // real dialog, not a sidebar panel — per the test
        // `bottom_item_click_emits_event_no_sidebar_change`'s own doc, a
        // bare `BottomItemClicked` never retitles the sidebar header on
        // its own, so no `show_panel` call is needed (or wanted) here.
        if let ShellEvent::BottomItemClicked { id } = event {
            if id.as_str() == SETTINGS_PANEL_ID {
                self.open_settings_dialog();
            }
        }
    }

    /// Mirrors the shell's own bottom-panel active tab into
    /// [`Self::bottom_panel_active_tab`] — the shell applies
    /// [`BottomPanelEvent::TabActivated`] to its own internal
    /// [`quadraui::compose::bottom_panel::BottomPanel`] state
    /// automatically (per that primitive's own "Event routing" doc), but
    /// `render_content` has no hook that reads it back, so this is the
    /// one notification the app gets — needed to gate raw keystroke
    /// routing to the Terminal tab in [`ShellApp::handle`].
    fn on_bottom_panel_event(&mut self, event: &BottomPanelEvent) {
        if let BottomPanelEvent::TabActivated(id) = event {
            self.bottom_panel_active_tab = id.clone();
        }
    }

    /// Advances every tick-driven state machine this app owns: the AI
    /// panel's simulated-reply delay, its chip-hover popover's
    /// show/dismiss timing, and each active toast's countdown to
    /// auto-dismiss. Each still-pending timer re-arms its own wake via
    /// [`Backend::request_frame_in`] — the same pattern `chat_demo.rs`'s
    /// "thinking" spinner uses — rather than relying on whatever
    /// implicit idle-poll cadence (if any) the runner happens to use.
    fn tick(&mut self, backend: &mut dyn Backend) -> Reaction {
        let mut redraw = false;
        if let Some(msg) = self.pending_toast.take() {
            self.push_toast(msg, ToastSeverity::Info, backend);
            redraw = true;
        }

        if self.ai_pending_ticks > 0 {
            self.ai_pending_ticks -= 1;
            if self.ai_pending_ticks == 0 {
                self.deliver_ai_reply();
            } else {
                backend.request_frame_in(AI_TICK_INTERVAL);
            }
            redraw = true;
        }

        if self.ai_hover_chip_idx.is_some()
            && self.ai_popover_chip_idx.is_none()
            && self.ai_hover_ticks > 0
        {
            self.ai_hover_ticks -= 1;
            if self.ai_hover_ticks == 0 {
                self.ai_popover_chip_idx = self.ai_hover_chip_idx;
            } else {
                backend.request_frame_in(AI_TICK_INTERVAL);
            }
            redraw = true;
        }

        if self.ai_dismiss_ticks > 0 {
            self.ai_dismiss_ticks -= 1;
            if self.ai_dismiss_ticks == 0 {
                self.ai_popover_chip_idx = None;
            } else {
                backend.request_frame_in(AI_TICK_INTERVAL);
            }
            redraw = true;
        }

        if self.perf_pending_ticks > 0 {
            self.perf_pending_ticks -= 1;
            self.perf_spinner_frame = self.perf_spinner_frame.wrapping_add(1);
            if self.perf_pending_ticks == 0 {
                self.finish_perf_run();
            } else {
                backend.request_frame_in(AI_TICK_INTERVAL);
            }
            redraw = true;
        }

        if self.export_pending_ticks > 0 {
            self.export_pending_ticks -= 1;
            let done = EXPORT_RUN_TICKS - self.export_pending_ticks;
            self.export_progress_pct = ((done * 100) / EXPORT_RUN_TICKS) as u32;
            if self.export_pending_ticks == 0 {
                self.export_progress_pct = 100;
                self.finish_export_wizard(backend);
            } else {
                backend.request_frame_in(AI_TICK_INTERVAL);
            }
            redraw = true;
        }

        if !self.toasts.is_empty() {
            for t in &mut self.toasts {
                t.ticks_left = t.ticks_left.saturating_sub(1);
            }
            self.toasts.retain(|t| t.ticks_left > 0);
            if !self.toasts.is_empty() {
                backend.request_frame_in(AI_TICK_INTERVAL);
            }
            redraw = true;
        }

        if redraw {
            Reaction::Redraw
        } else {
            Reaction::Continue
        }
    }
}

impl DbClientApp {
    /// The whole toolbar row as one `Toolbar` — see the module doc's
    /// "Toolbar row" section. Save, Run, Auto-run and Format pack into
    /// one [`ToolbarButton::Group`] — the primitive's own bordered
    /// cluster, which already packs its children flush with their own
    /// leading/divider/trailing chrome (see `toolbar.rs`'s
    /// `layout_group_children`) so they read as separate controls with
    /// real breathing room, not a hand-measured blank spacer between
    /// each pair. A [`ToolbarButton::Separator`] then marks the boundary
    /// before New Connection — [`ToolbarButton::Separator`]'s own doc
    /// calls this "visual gap between button groups", which this now
    /// literally is. New Connection carries a lower
    /// [`ToolbarOverflowPriorities`] entry than the group, so it alone
    /// folds into the `»` affordance first at a narrow width; the group
    /// (and so Save/Run inside it) folds only once New Connection is
    /// already gone.
    ///
    /// `.with_bg(TOOLBAR_BG)` gives the strip its own fill, distinctly
    /// lighter than the `Secondary` buttons' resting `surface_bg` fill
    /// (see [`TOOLBAR_BG`]'s own doc) — without it, Save/Auto-run/Format's
    /// outlined fill sits at nearly the same value as the bar behind them
    /// and reads as plain text with a faint line rather than a clearly
    /// separated button at normal viewing contrast. New Conn carries
    /// `spec: None` below rather than that same `Secondary` chrome: it
    /// sits outside the `Group`, and only the top-level `Action` arm
    /// still honours `spec` (`paint_group` drops a child's `spec`
    /// entirely), so Save/Auto-run/Format's chrome is already inert in
    /// practice while New Conn's wasn't — making it `None` too keeps the
    /// row visually consistent instead of leaving New Conn as the one
    /// button with working chrome next to three with none.
    fn build_toolbar(&self) -> Toolbar {
        Toolbar::new(WidgetId::new(TOOLBAR_ID))
            .with_bg(TOOLBAR_BG)
            .with_buttons(vec![
                ToolbarButton::Group {
                    id: WidgetId::new(TOOLBAR_ACTIONS_GROUP),
                    items: vec![
                        ToolbarButton::Action {
                            id: WidgetId::new(TOOLBAR_SAVE),
                            label: "Save".into(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: "Save query".into(),
                            // `Ghost`: flat text until hovered, matching the
                            // Electron reference's own secondary toolbar
                            // buttons (`border: 1px solid transparent;
                            // background: transparent` at rest, a real
                            // border + fill only on `:hover`).
                            spec: Some({
                                let mut spec = ButtonSpec::new("Save");
                                spec.variant = ButtonVariant::Ghost;
                                spec
                            }),
                        },
                        ToolbarButton::Action {
                            id: WidgetId::new(TOOLBAR_RUN),
                            // Reflects `Self::run_query`'s background
                            // task being in flight — the rest of the
                            // toolbar/editor/sidebar stay clickable
                            // throughout (`quadraui::task::spawn` never
                            // blocks the UI thread), so this is the one
                            // visible "still running" cue beyond the
                            // status bar's own "running…" text.
                            label: if self.query_running() {
                                "Running…".into()
                            } else {
                                "Run".into()
                            },
                            icon: Some("\u{25b6}".into()),
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: "Run the current query".into(),
                            // `ButtonSpec::new` already defaults to
                            // `ButtonVariant::Primary` — the emphasised
                            // call-to-action `app_theme`'s real accent
                            // `accent_bg` paints, with a contrast-safe
                            // label colour `Theme::button_primary_fg`
                            // derives automatically.
                            spec: Some(ButtonSpec::new("Run")),
                        },
                        ToolbarButton::Action {
                            id: WidgetId::new(TOOLBAR_AUTORUN),
                            label: "Auto-run".into(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: self.auto_run,
                            tooltip: "Run automatically on every edit".into(),
                            // A real spec, not `None`, is what makes `is_active`
                            // visible at all: a `spec: None` action paints a
                            // plain pill with no chrome to tint, so "on" and
                            // "off" read identically apart from text colour. A
                            // `spec`-backed action instead folds `is_active`
                            // into `button::native_surface_paint::paint`'s own
                            // `is_pressed` (see `toolbar.rs`'s own doc on that
                            // fold) — for `Ghost`, that reads as the same
                            // "flat at rest" look every other toolbar button
                            // gets while off, and a real filled/bordered pill
                            // (`Theme::button_pressed_bg` over `hover_bg`)
                            // while on.
                            spec: Some({
                                let mut spec = ButtonSpec::new("Auto-run");
                                spec.variant = ButtonVariant::Ghost;
                                spec
                            }),
                        },
                        ToolbarButton::Action {
                            id: WidgetId::new(TOOLBAR_FORMAT),
                            label: "Format".into(),
                            icon: None,
                            key_hint: None,
                            enabled: true,
                            is_active: false,
                            tooltip: "Format SQL".into(),
                            // Same flat-until-hover `Ghost` chrome as Save.
                            spec: Some({
                                let mut spec = ButtonSpec::new("Format");
                                spec.variant = ButtonVariant::Ghost;
                                spec
                            }),
                        },
                    ],
                    exclusive: false,
                    label: Some("Query actions".into()),
                    caption: None,
                },
                ToolbarButton::Separator,
                ToolbarButton::Action {
                    id: WidgetId::new(TOOLBAR_NEW_CONNECTION),
                    label: "New Conn".into(),
                    icon: None,
                    key_hint: None,
                    enabled: true,
                    is_active: false,
                    tooltip: "Add a database connection".into(),
                    spec: Some({
                        let mut spec = ButtonSpec::new("New Conn");
                        spec.variant = ButtonVariant::Ghost;
                        spec
                    }),
                },
                ToolbarButton::Action {
                    id: WidgetId::new(TOOLBAR_EXPORT),
                    label: "Export".into(),
                    icon: None,
                    key_hint: None,
                    enabled: true,
                    is_active: false,
                    tooltip: "Export query results".into(),
                    spec: Some({
                        let mut spec = ButtonSpec::new("Export");
                        spec.variant = ButtonVariant::Ghost;
                        spec
                    }),
                },
            ])
            .with_overflow(ToolbarOverflow::Menu)
            .with_overflow_priorities(
                ToolbarOverflowPriorities::new()
                    .with(WidgetId::new(TOOLBAR_NEW_CONNECTION), 0)
                    .with(WidgetId::new(TOOLBAR_ACTIONS_GROUP), 1),
            )
    }

    fn build_command_center(&self) -> CommandCenter {
        CommandCenter {
            id: WidgetId::new(CMD_CENTER_ID),
            back_enabled: true,
            forward_enabled: true,
            search_label: format!(
                "{} / {}",
                self.connection_names[self.active_connection],
                self.active_table.unwrap_or("query")
            ),
        }
    }

    fn build_main_split(&self) -> Split {
        Split {
            id: WidgetId::new(MAIN_SPLIT_ID),
            direction: SplitDirection::Vertical,
            ratio: self.split_main_ratio,
            first_min: 3.0,
            second_min: 3.0,
            divider: Default::default(),
        }
    }

    fn build_results_split(&self) -> Split {
        Split {
            id: WidgetId::new(RESULTS_SPLIT_ID),
            direction: SplitDirection::Horizontal,
            ratio: self.split_results_ratio,
            first_min: 10.0,
            second_min: 10.0,
            divider: Default::default(),
        }
    }

    fn build_editor(&self) -> quadraui::TextInput {
        quadraui::TextInput::new(WidgetId::new(EDITOR_ID))
            .with_lines(self.editor.lines.clone())
            .with_cursor_line(self.editor.cursor_line)
            .with_cursor_col(self.editor.cursor_col)
            .with_placeholder("-- type a SQL query")
            .with_has_focus(self.focus == Focus::Editor)
    }

    /// Paints the SQL editor into `rect`. `TextInput`'s own painter ties
    /// its outer border — and the outset focus ring beside it — to
    /// `theme.accent_fg` whenever `has_focus` is set (see
    /// `text_input.rs`'s own doc on that field: "border color... and
    /// the focus-visible ring"), which is the right call for a one-off
    /// field that tints the moment it gains focus — the New Connection
    /// dialog's host/user/password fields, the sidebar's connection
    /// combo: each already paints that ring in `app_theme`'s real
    /// [`ACCENT_COLOR`] with no per-call override needed. The SQL editor
    /// is different in one way: it is focused by *default* and stays
    /// that way for most of a session (see [`Focus`]'s own doc), so a
    /// full permanent accent-coloured border around it would read as
    /// louder emphasis than the reference app's own editor carries. It
    /// gets a neutral border instead: [`quadraui::with_scoped_style`]
    /// pushes a [`StyleOverride`] onto the backend's current theme for
    /// one paint call and restores exactly what changed afterward — the
    /// scoped-swap-and-restore this function used to do by hand via
    /// `backend.set_theme`, with no risk of an early return leaking the
    /// override into whatever `render_content` paints later this same
    /// frame (the completions popup, the results table, the sidebar's
    /// connection combo and tree, the status bar, any dialog/palette
    /// overlay) the way a manual restore call that never ran would.
    fn draw_editor_pane(&self, backend: &mut dyn Backend, rect: Rect) {
        let neutral_accent = StyleOverride::new().accent(DIVIDER_COLOR);
        // Line-number gutter (the Settings dialog's "Line numbers"
        // switch): a strip left of the field, one number per laid-out
        // line, aligned to the field's own resolved line bounds.
        let gutter_w = if self.settings.line_numbers {
            (backend.char_width() * 5.0).min(rect.width / 2.0)
        } else {
            0.0
        };
        let field = Rect::new(
            rect.x + gutter_w,
            rect.y,
            rect.width - gutter_w,
            rect.height,
        );
        let editor = self.build_editor();
        // Input routing hit-tests the field itself, not the gutter.
        self.editor_rect.set(Some(field));
        if gutter_w > 0.0 {
            let layout = backend.layout_primitive(field, &editor);
            let gutter_bg = Color::rgb(25, 25, 25);
            backend.draw_dyn(
                Rect::new(rect.x, rect.y, gutter_w, rect.height),
                &StatusBar {
                    id: WidgetId::new("db:editor-gutter-bg"),
                    left_segments: vec![StatusBarSegment {
                        text: String::new(),
                        fg: gutter_bg,
                        bg: gutter_bg,
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: vec![],
                },
                &(),
            );
            for vl in &layout.layout.visible_lines {
                let bar = StatusBar {
                    id: WidgetId::new(format!("db:editor-gutter:{}", vl.line_idx)),
                    left_segments: vec![],
                    right_segments: vec![StatusBarSegment {
                        text: format!("{} ", vl.line_idx + 1),
                        fg: Color::rgb(110, 110, 110),
                        bg: gutter_bg,
                        bold: false,
                        action_id: None,
                    }],
                };
                backend.draw_dyn(
                    Rect::new(rect.x, vl.bounds.y, gutter_w, vl.bounds.height),
                    &bar,
                    &(),
                );
            }
        }
        with_scoped_style(backend, &neutral_accent, |b| {
            b.draw_dyn(field, &editor, &());
        });
    }

    /// Builds the real [`DiffRow`]s for `table`'s schema diff by matching
    /// columns *by name* (mirroring the Electron reference's own
    /// `buildSchemaDiff`), not by diffing the two column lists as generic
    /// text. A line-based diff (`quadraui::diff::compute_hunks`) pairs any
    /// two adjacent removed/added lines as a single "changed" block
    /// regardless of whether the columns are actually related — a real,
    /// confusing bug this produced: a dropped `created_at` column paired
    /// with an unrelated added `updated_at` column, both painting as
    /// "changed" instead of one real removal and one real addition. A
    /// schema diff is a list of *named* fields, not prose, so matching by
    /// key is the semantically correct algorithm here, the same reason
    /// the Electron reference never runs its own mock through a text
    /// diff either.
    pub(crate) fn build_schema_diff_rows(table: &str) -> Vec<DiffRow> {
        let left_cols = columns_for(table);
        let right_cols = schema_columns_modified(table);
        let right_by_name: std::collections::HashMap<&str, &str> = right_cols
            .iter()
            .map(|(name, ty)| (name.as_str(), ty.as_str()))
            .collect();
        let left_names: std::collections::HashSet<&str> =
            left_cols.iter().map(|(name, _)| *name).collect();
        let fmt = |name: &str, ty: &str| format!("{name:<16}{ty}");

        let mut rows: Vec<DiffRow> = left_cols
            .iter()
            .map(|(name, ty)| match right_by_name.get(name) {
                None => DiffRow {
                    left: Some(fmt(name, ty)),
                    right: None,
                    kind: DiffRowKind::Removed,
                },
                Some(right_ty) if right_ty != ty => DiffRow {
                    left: Some(fmt(name, ty)),
                    right: Some(fmt(name, right_ty)),
                    kind: DiffRowKind::Changed,
                },
                Some(right_ty) => DiffRow {
                    left: Some(fmt(name, ty)),
                    right: Some(fmt(name, right_ty)),
                    kind: DiffRowKind::Same,
                },
            })
            .collect();
        rows.extend(
            right_cols
                .iter()
                .filter(|(name, _)| !left_names.contains(name.as_str()))
                .map(|(name, ty)| DiffRow {
                    left: None,
                    right: Some(fmt(name, ty)),
                    kind: DiffRowKind::Added,
                }),
        );
        rows
    }

    /// Builds the [`DiffView`] for the active schema-diff tab, comparing
    /// `table`'s current column list against the synthetic transformed
    /// version ([`schema_columns_modified`]) — see that function's own
    /// doc for why this is enough to render a real added/removed/changed
    /// diff without a second live schema.
    fn build_schema_diff_view(&self, table: &str) -> DiffView {
        let (left_label, right_label) = Self::schema_diff_labels(table);
        let rows = Self::build_schema_diff_rows(table);
        DiffView {
            id: WidgetId::new(DIFF_VIEW_ID),
            left: schema_ddl(table),
            right: schema_columns_modified(table)
                .iter()
                .map(|(name, ty)| format!("{name:<16}{ty}"))
                .collect::<Vec<_>>()
                .join("\n"),
            left_label: Some(left_label),
            right_label: Some(right_label),
            hunks: vec![DiffHunk {
                left_start: 1,
                right_start: 1,
                rows,
            }],
            mode: DiffMode::SideBySide,
            editability: DiffEditability::ReadOnly,
            scroll_offset: 0,
            focused_pane: DiffPane::Left,
            has_focus: true,
        }
    }

    /// The caption strip above the schema-diff grid — matching the
    /// Electron reference's own `.schema-diff__header` ("Comparing
    /// `table` — `left` vs `right`"), non-interactive so a plain
    /// [`StatusBar`] (no `action_id`) is the right shape, same as the
    /// ER diagram's own pan/zoom hint strip.
    fn build_schema_diff_caption(&self, table: &str) -> StatusBar {
        let (left_label, right_label) = Self::schema_diff_labels(table);
        StatusBar {
            id: WidgetId::new(SCHEMA_DIFF_CAPTION_ID),
            left_segments: vec![StatusBarSegment {
                text: format!(" Comparing {table} — {left_label} vs {right_label} "),
                fg: Color::rgb(170, 170, 170),
                bg: Color::rgb(25, 25, 25),
                bold: false,
                action_id: None,
            }],
            right_segments: Vec::new(),
        }
    }

    /// The plain pan/zoom hint on the left of the strip above the ER
    /// diagram canvas — non-interactive, so a plain [`StatusBar`] (no
    /// `action_id`) is the right shape, same as every other static
    /// chrome label this file paints with one. The interactive half of
    /// this strip, "Reset view", is a real [`quadraui::Button`]
    /// ([`DbClientApp::build_er_reset_button`]) painted alongside it,
    /// not a segment faking one.
    fn build_er_band(&self) -> StatusBar {
        StatusBar {
            id: WidgetId::new(ER_BAND_ID),
            left_segments: vec![StatusBarSegment {
                text: " Drag to pan \u{b7} scroll to zoom ".into(),
                fg: Color::rgb(170, 170, 170),
                bg: Color::rgb(25, 25, 25),
                bold: false,
                action_id: None,
            }],
            right_segments: Vec::new(),
        }
    }

    /// The "Reset view" affordance — a real standalone [`quadraui::Button`]
    /// (see `button.rs`'s own doc: "a standalone control for a host that
    /// wants a button outside a form... without pulling in the whole
    /// `Form` machinery", exactly this case), with its own focus,
    /// hover/press and keyboard (`Enter`/`Space`) activation for free,
    /// rather than a repurposed [`StatusBarSegment::action_id`].
    fn build_er_reset_button(&self) -> quadraui::Button {
        let mut button = quadraui::Button::new(WidgetId::new(ER_RESET_ACTION_ID), "Reset view");
        button.variant = ButtonVariant::Secondary;
        button
    }

    /// Builds the ER diagram's whole [`Canvas`] — a full-bounds background
    /// fill first, then every [`ER_EDGES`] line (so tables paint over
    /// them, same z-order as the Electron reference's `draw()`), then
    /// every [`ER_TABLES`] box — all coordinates passed through
    /// [`DbClientApp::er_to_local`] so painting always reflects the
    /// current pan/zoom.
    ///
    /// The background fill matters specifically for TUI: `canvas.rs`'s
    /// own module doc says a `TextRun`'s cell always repaints
    /// `theme.background` under itself, and an unfilled shape cell falls
    /// back to the same colour, so without an explicit fill here those
    /// cells show `bg` while the untouched canvas cells around them show
    /// whatever the frame clear used instead — a visible seam around
    /// every braille-degraded edge line and column row. Declaring this
    /// fill first (`canvas.rs`'s own "background fill declared before a
    /// label" pattern) makes both agree.
    fn build_er_canvas(&self, rect: Rect, bg: Color, char_w: f32, line_h: f32) -> Canvas {
        let scale = self.er_effective_scale(rect);
        // `Backend::line_height()` is a `1.0` sentinel on TUI (raw
        // character cells) and a real pixel line height on GUI backends
        // (same sentinel `with_os_nerd_fonts_guess`'s own doc and this
        // file's `row_height`/`cell_padding_x` comments already rely on).
        // A coarse character grid can't show a tall header as a smooth
        // bar the way a pixel surface can — it reads as several mostly
        // blank rows of blue instead — so TUI gets a one-row header
        // instead of the Electron reference's taller proportional one.
        let is_cell_grid = line_h <= 1.5;
        let mut ops = Vec::new();
        // Local to the canvas's own (0, 0) top-left, like every other op
        // here (`er_to_local`'s own doc) — `rect` itself is the canvas's
        // *absolute* screen position, not a local origin. Using it
        // directly offset this fill by the canvas's own screen position,
        // leaving a band of whatever the frame clear used along the
        // canvas's own left/top edges instead of this fill's colour.
        ops.push(DrawOp::Rect {
            rect: Self::snap_rect_to_whole_cells(Rect::new(0.0, 0.0, rect.width, rect.height)),
            color: bg,
        });
        for edge in ER_EDGES {
            self.er_edge_ops(rect, edge, scale, char_w, is_cell_grid, &mut ops);
        }
        for table in ER_TABLES {
            self.er_table_ops(rect, table, scale, char_w, is_cell_grid, &mut ops);
        }
        Canvas {
            id: WidgetId::new(ER_CANVAS_ID),
            ops,
            regions: Vec::new(),
            focusable: false,
        }
    }

    /// Truncates `text` to the widest prefix (plus a trailing `…`) that
    /// fits within `width` units at `char_w` units per character —
    /// `DrawOp::TextRun`'s own declared `rect` is advisory-only on TUI
    /// (not used for clipping — only an active `PushClip` does that, per
    /// `canvas.rs`'s own module doc), so an overlong column name/type
    /// just overwrites whatever is painted after it instead of stopping
    /// at its own column boundary. `char_w` is `1.0` on TUI (raw
    /// character cells) and the real glyph advance on GUI backends, so
    /// this clips correctly on both rather than assuming cell units.
    fn truncate_to_width(text: &str, width: f32, char_w: f32) -> String {
        if char_w <= 0.0 {
            return text.to_string();
        }
        let max_chars = (width / char_w).floor().max(0.0) as usize;
        let len = text.chars().count();
        if len <= max_chars {
            return text.to_string();
        }
        if max_chars == 0 {
            return String::new();
        }
        if max_chars == 1 {
            return text.chars().take(1).collect();
        }
        let mut truncated: String = text.chars().take(max_chars - 1).collect();
        truncated.push('…');
        truncated
    }

    /// Snaps `rect`'s four edges to whole units so a flat [`DrawOp::Rect`]
    /// fill qualifies for the TUI `Canvas` painter's solid-cell fast path
    /// (`canvas.rs`'s own module doc: a `Rect` whose edges all land on
    /// cell boundaries paints as real cell backgrounds; any fractional
    /// edge falls back to the braille degrade instead, same as every
    /// other filled shape). A table header built from floating-point
    /// scale/pan math essentially never lands on a cell boundary by
    /// chance, so without this it always took the braille path — fine
    /// for a large card body, but a thin header bar's braille dithering
    /// reads as a dim, multi-row-tall smear instead of a crisp bar at a
    /// small zoom. Harmless on GUI backends, which don't quantise to
    /// cells at all.
    fn snap_rect_to_whole_cells(rect: Rect) -> Rect {
        let x0 = rect.x.round();
        let y0 = rect.y.round();
        let x1 = (rect.x + rect.width).round();
        let y1 = (rect.y + rect.height).round();
        Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }

    /// Intersects `r` with the canvas's own `(0, 0, canvas_w, canvas_h)`
    /// bounds, or `None` if there is no overlap at all. See
    /// [`DbClientApp::er_table_ops`]'s own comment for why declaring a
    /// rect already clipped to what is actually visible matters
    /// specifically for the whole-cell fast path.
    fn clip_to_canvas(r: Rect, canvas_w: f32, canvas_h: f32) -> Option<Rect> {
        let x0 = r.x.max(0.0);
        let y0 = r.y.max(0.0);
        let x1 = (r.x + r.width).min(canvas_w);
        let y1 = (r.y + r.height).min(canvas_h);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Draws one [`ErTable`] card: a rounded panel, a colored header bar
    /// with the table name, and one row per column with a key-icon
    /// marker on PK columns and an arrow marker on FK columns — matching
    /// the Electron reference's `drawTable`.
    fn er_table_ops(
        &self,
        rect: Rect,
        table: &ErTable,
        scale: f32,
        char_w: f32,
        is_cell_grid: bool,
        ops: &mut Vec<DrawOp>,
    ) {
        let top_left = self.er_to_local(rect, Point::new(table.x, table.y));
        let card = Rect::new(
            top_left.x,
            top_left.y,
            er_card_width(table, scale, char_w),
            er_card_height(table, scale, is_cell_grid),
        );
        if Self::clip_to_canvas(card, rect.width, rect.height).is_none() {
            // Entirely scrolled/zoomed out of view — nothing to paint.
            return;
        }
        let header_h = if is_cell_grid {
            1.0_f32.min(card.height)
        } else {
            (ER_HEADER_H * scale).min(card.height)
        };
        let header = Rect::new(card.x, card.y, card.width, header_h);
        let body = Rect::new(
            card.x,
            card.y + header_h,
            card.width,
            (card.height - header_h).max(0.0),
        );
        // The Electron reference's own `drawTable` strokes the *whole*
        // card (header included) before painting the header fill over
        // it, so the border only survives as a barely-visible sliver of
        // canvas antialiasing around the bright blue header — a pixel
        // effect a character cell can't reproduce. A box-drawing line
        // crossing through a solid-colour header reads as a loud,
        // unintended seam instead, so the border here wraps the body
        // only — matching what the reference actually looks like, not
        // what it literally draws.
        //
        // Every rect below is clipped to the canvas's own visible
        // bounds before being snapped to whole cells: the TUI painter's
        // whole-cell fast path (crisp solid fill / box-drawing border)
        // requires the *declared* rect to already sit fully inside its
        // clip (`paint_cells.rs`'s own `clip_contains_span`), so an
        // unclipped rect that is merely partially visible — scrolled or
        // zoomed so its header sits above row 0, say — falls back to the
        // braille degrade for its *entire* extent, including the part
        // that is on screen. That showed up as a card's header/border
        // vanishing while panning or zooming, intermittently, rather
        // than staying crisp for whatever part of it remained in view.
        if let Some(card_visible) = Self::clip_to_canvas(card, rect.width, rect.height) {
            ops.push(DrawOp::RoundedRect {
                rect: Self::snap_rect_to_whole_cells(card_visible),
                radius: (6.0 * scale).max(1.0),
                color: Color::rgb(31, 31, 31),
            });
        }
        if let Some(body_visible) = Self::clip_to_canvas(body, rect.width, rect.height) {
            ops.push(DrawOp::StrokeRect {
                rect: Self::snap_rect_to_whole_cells(body_visible),
                color: Color::rgb(60, 60, 60),
                stroke_width: 1.0,
            });
        }

        if let Some(header_visible) = Self::clip_to_canvas(header, rect.width, rect.height) {
            ops.push(DrawOp::Rect {
                rect: Self::snap_rect_to_whole_cells(header_visible),
                color: Color::rgb(0, 120, 212),
            });
        }
        ops.push(DrawOp::StyledTextRun {
            rect: Rect::new(
                header.x + 8.0 * scale,
                header.y,
                (header.width - 16.0 * scale).max(1.0),
                header.height,
            ),
            text: table.title.to_string(),
            color: Color::rgb(255, 255, 255),
            role: CanvasFontRole::Chrome,
            italic: false,
            size: None,
        });

        // One cell per row on a character grid — the proportional
        // design-space value (same reasoning as `header_h` above) packs
        // each row's text into roughly 2 cells' worth of vertical
        // space, with only the first ever carrying a glyph, so the
        // second reads as an unexplained blank line after every column.
        let row_h = if is_cell_grid { 1.0 } else { ER_ROW_H * scale };
        // A fixed gutter wide enough for the widest marker ("🔑 ") so
        // every column's name starts at the same x whether or not it has
        // one — the Electron reference's own `fillText` always draws at
        // the same `t.x + 10`, with the marker simply prefixed into that
        // same string; reproducing that literally here would let a
        // pk/fk row's marker shift its name text relative to an
        // unmarked row's, which is the indent mismatch this avoids.
        let gutter_w = ER_MARKER_GUTTER * scale;
        // Clearance between the body's own top border line and the
        // first data row — without it, a one-row `header_h` (the
        // cell-grid case above) leaves row 0 landing exactly on the
        // border's top edge, so its text and the border's horizontal
        // line paint into the very same cells (declared-order painting
        // has no notion of "leave this row alone").
        let content_pad_top = (4.0 * scale).max(if is_cell_grid { 1.0 } else { 0.0 });
        for (i, col) in table.columns.iter().enumerate() {
            let row_y = body.y + content_pad_top + i as f32 * row_h;
            if i % 2 == 1 {
                // Snapped to whole cells so this reads as a flat subtle
                // tint on TUI (`canvas.rs`'s own fast path), not braille
                // dithering — the unsnapped version essentially never
                // landed on cell boundaries, same issue the card/header
                // fills above already had.
                ops.push(DrawOp::Rect {
                    rect: Self::snap_rect_to_whole_cells(Rect::new(
                        card.x + 1.0,
                        row_y,
                        (card.width - 2.0).max(0.0),
                        row_h,
                    )),
                    color: Color::rgb(255, 255, 255).with_alpha(0.02),
                });
            }
            let marker = if col.pk {
                "\u{1f511}"
            } else if col.fk {
                "\u{21b3}"
            } else {
                ""
            };
            let name_color = if col.pk {
                Color::rgb(77, 170, 252)
            } else if col.fk {
                Color::rgb(158, 106, 3)
            } else {
                Color::rgb(204, 204, 204)
            };
            if !marker.is_empty() {
                ops.push(DrawOp::TextRun {
                    rect: Rect::new(card.x + 8.0 * scale, row_y, gutter_w, row_h),
                    text: marker.to_string(),
                    color: name_color,
                });
            }
            // Available width is measured from the text's own start
            // (past the left padding and marker gutter), not from
            // `card.x` — the type column starts at
            // `card.x + card.width * 0.6` regardless of that padding, so
            // a width measured from `card.x` overstates how much room
            // the name text actually has before the type column's own
            // text starts overwriting it (declared-order Pass 2 painting
            // has no per-op clip to stop that, this file's own
            // `truncate_to_width` is what does).
            let name_x = card.x + 8.0 * scale + gutter_w;
            let name_width = (card.width * 0.6 - 8.0 * scale - gutter_w).max(1.0);
            ops.push(DrawOp::TextRun {
                rect: Rect::new(name_x, row_y, name_width, row_h),
                text: Self::truncate_to_width(col.name, name_width, char_w),
                color: name_color,
            });
            let ty_width = (card.width * 0.4 - 8.0 * scale).max(1.0);
            ops.push(DrawOp::TextRun {
                rect: Rect::new(card.x + card.width * 0.6, row_y, ty_width, row_h),
                text: Self::truncate_to_width(col.ty, ty_width, char_w),
                color: Color::rgb(157, 157, 157),
            });
        }
    }

    /// Draws one [`ErEdge`] as a smoothed Bézier curve between the two
    /// tables' facing sides, attached at the specific FK/PK column row
    /// on each end, with a small dot at either end — matching the
    /// Electron reference's `drawEdge`.
    fn er_edge_ops(
        &self,
        rect: Rect,
        edge: &ErEdge,
        scale: f32,
        char_w: f32,
        is_cell_grid: bool,
        ops: &mut Vec<DrawOp>,
    ) {
        let Some(from) = ER_TABLES.iter().find(|t| t.id == edge.from_table) else {
            return;
        };
        let Some(to) = ER_TABLES.iter().find(|t| t.id == edge.to_table) else {
            return;
        };
        // Origin plus effective size, all in already-scaled local units
        // — [`er_card_width`]/[`er_card_height`] can exceed the design-
        // space `table.width`/a simple `er_table_height(t) * scale` (see
        // their own docs), so an edge computed from those stale design-
        // space numbers would attach outside the card it is meant to
        // touch. `dx`/`dy` only decide which side the edge leaves from,
        // where the much larger x-gap between tables than any width
        // adjustment makes the design-space approximation harmless.
        let from_origin = self.er_to_local(rect, Point::new(from.x, from.y));
        let to_origin = self.er_to_local(rect, Point::new(to.x, to.y));
        let from_w = er_card_width(from, scale, char_w);
        let to_w = er_card_width(to, scale, char_w);
        let from_h = er_card_height(from, scale, is_cell_grid);
        let to_h = er_card_height(to, scale, is_cell_grid);
        let dx = (to.x + to.width / 2.0) - (from.x + from.width / 2.0);
        let dy = (to.y + er_table_design_height(to) / 2.0)
            - (from.y + er_table_design_height(from) / 2.0);

        let (a, b) = if dx.abs() >= dy.abs() {
            let from_y =
                from_origin.y + er_column_row_center(from, edge.from_col, scale, is_cell_grid);
            let to_y = to_origin.y + er_column_row_center(to, edge.to_col, scale, is_cell_grid);
            if dx >= 0.0 {
                (
                    Point::new(from_origin.x + from_w, from_y),
                    Point::new(to_origin.x, to_y),
                )
            } else {
                (
                    Point::new(from_origin.x, from_y),
                    Point::new(to_origin.x + to_w, to_y),
                )
            }
        } else {
            let from_x = from_origin.x + from_w / 2.0;
            let to_x = to_origin.x + to_w / 2.0;
            if dy >= 0.0 {
                (
                    Point::new(from_x, from_origin.y + from_h),
                    Point::new(to_x, to_origin.y),
                )
            } else {
                (
                    Point::new(from_x, from_origin.y),
                    Point::new(to_x, to_origin.y + to_h),
                )
            }
        };

        let mid_x = (a.x + b.x) / 2.0;
        ops.push(DrawOp::Bezier {
            from: a,
            control1: Point::new(mid_x, a.y),
            control2: Point::new(mid_x, b.y),
            to: b,
            color: Color::rgb(90, 90, 90),
            stroke_width: (1.5 * scale).max(1.0),
        });
        ops.push(DrawOp::Ellipse {
            center: a,
            radius_x: (3.0 * scale).max(1.0),
            radius_y: (3.0 * scale).max(1.0),
            color: Color::rgb(158, 106, 3),
        });
        ops.push(DrawOp::Ellipse {
            center: b,
            radius_x: (3.0 * scale).max(1.0),
            radius_y: (3.0 * scale).max(1.0),
            color: Color::rgb(77, 170, 252),
        });
    }

    fn build_table(&self) -> DataTable {
        DataTable {
            id: WidgetId::new(TABLE_ID),
            columns: self.results_columns.clone(),
            rows: self.results_rows.clone(),
            selected_idx: self.results_selected,
            selection_mode: SelectionMode::Single,
            selected_indices: Vec::new(),
            scroll_offset: self.results_scroll,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: self.focus == Focus::Table,
            show_scrollbar: true,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: self.results_column_overrides.clone(),
            footer: None,
            bordered: true,
            striped: true,
            glyphs: None,
            // Real cell breathing room: 22px row pitch matches VS Code's
            // own list-row convention (pixels only, no effect on TUI).
            // `cell_padding_x` is a whole terminal cell on TUI as well as
            // a pixel count on GUI, so it stays a small single-digit
            // value rather than this app's usual pixel-scale spacing
            // tokens — 1 keeps a real, visible inset on both without
            // swallowing a narrow TUI column's entire width.
            row_height: Some(28.0),
            cell_padding_x: Some(if self.char_width_hint.get() > 2.0 {
                8.0
            } else {
                1.0
            }),
            editing: None,
        }
    }

    /// A copy of `self.info_scroll` with `viewport` set to the rect it is
    /// actually being painted/routed into this frame. `render_content`
    /// takes `&self`, so the stored `ScrollView` can't be mutated in
    /// place; its `viewport` was otherwise stuck at the `Rect::default()`
    /// (zero-size) it was constructed with, which made
    /// `paint_clipped`'s `surface_push_clip(view.viewport)` clip every
    /// row it painted to nothing — the panel rendered as a visibly
    /// empty box regardless of how much content it had. Both painting
    /// (here) and routing ([`ShellApp::frame_tree`]) need this same
    /// corrected copy, since `ScrollView`'s own wheel/drag math also
    /// reads `viewport`.
    fn info_scroll_with_viewport(&self, bounds: Rect) -> ScrollView {
        let mut view = self.info_scroll.clone();
        view.viewport = bounds;
        view
    }

    fn draw_info_panel(&self, backend: &mut dyn Backend, bounds: Rect) {
        let lh = backend.line_height();
        let view = self.info_scroll_with_viewport(bounds);

        // A left divider separates the column-info panel from the
        // results table beside it, and a header names what it's showing
        // — otherwise it reads as unexplained dead space, not a panel
        // with a purpose.
        let divider = StatusBar {
            id: WidgetId::new("db:info-divider"),
            left_segments: vec![StatusBarSegment {
                text: String::new(),
                fg: DIVIDER_COLOR,
                bg: DIVIDER_COLOR,
                bold: false,
                action_id: None,
            }],
            right_segments: vec![],
        };
        backend.draw_dyn(
            Rect::new(bounds.x, bounds.y, 1.0, bounds.height),
            &divider,
            &(),
        );
        let header = StatusBar {
            id: WidgetId::new("db:info-header"),
            left_segments: vec![StatusBarSegment {
                text: " COLUMNS".into(),
                fg: Color::rgb(150, 150, 150),
                bg: Color::rgb(25, 25, 25),
                bold: true,
                action_id: None,
            }],
            right_segments: vec![],
        };
        let header_rect = Rect::new(bounds.x + 1.0, bounds.y, bounds.width - 1.0, lh);
        backend.draw_dyn(header_rect, &header, &());
        let rows_bounds = Rect::new(
            bounds.x + 1.0,
            bounds.y + lh,
            bounds.width - 1.0,
            (bounds.height - lh).max(0.0),
        );

        quadraui::primitives::scroll_view::paint_clipped(backend, &view, |backend| {
            let table = self.active_table.unwrap_or("");
            for (i, (name, ty)) in columns_for(table).iter().enumerate() {
                let y = rows_bounds.y + (i as f32 - view.scroll_offset) * lh;
                if y + lh < rows_bounds.y || y > rows_bounds.y + rows_bounds.height {
                    continue;
                }
                let bar = StatusBar {
                    id: WidgetId::new(format!("db:info-row:{i}")),
                    left_segments: vec![StatusBarSegment {
                        text: format!(" {name} "),
                        fg: Color::rgb(190, 190, 190),
                        bg: Color::rgb(25, 25, 25),
                        bold: false,
                        action_id: None,
                    }],
                    right_segments: vec![StatusBarSegment {
                        text: format!("{ty} "),
                        fg: Color::rgb(120, 120, 120),
                        bg: Color::rgb(25, 25, 25),
                        bold: false,
                        action_id: None,
                    }],
                };
                backend.draw_dyn(
                    Rect::new(rows_bounds.x, y, rows_bounds.width, lh),
                    &bar,
                    &(),
                );
            }
        });
        quadraui::primitives::scroll_view::draw_scrollbar_for(
            backend,
            &view,
            Rect::new(
                rows_bounds.x + rows_bounds.width - 1.0,
                rows_bounds.y,
                1.0,
                rows_bounds.height,
            ),
            lh,
        );
    }
}
