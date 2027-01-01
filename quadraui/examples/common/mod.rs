//! Backend-agnostic app code shared by every example in this crate.
//!
//! Every example is a thin `main` that constructs an `AppLogic` impl
//! and calls `quadraui::{tui,gtk}::run(app)`. The `AppLogic` bodies
//! themselves live in this module, identical across both backends —
//! that's the payoff of the runner abstraction.
//!
//! Cargo doesn't auto-treat `examples/common/mod.rs` as an example
//! binary (it would if it were named `common.rs` at the examples/
//! root). Each example references it via `#[path = "common/mod.rs"]
//! mod common;`. This is the canonical pattern for shared example
//! helpers in Rust crates.
//!
//! - [`MiniApp`] (in [`mini_app`]) — minimal one-StatusBar app, used
//!   by `tui_app` / `gtk_app`.
//! - [`AppState`] (in [`demo`]) — richer demo state (tabs + status
//!   focus + last message), used by `tui_demo` / `gtk_demo`.
//! - [`DebugSidebar`] (in [`multi_tree`]) — `MultiSectionView` with
//!   N collapsible-tree sections, used by `tui_multi_tree` /
//!   `gtk_multi_tree`. Demonstrates the consumer pattern for
//!   per-section scroll/selection state.
//! - [`ChatDemo`] (in [`chat_demo`]) — `Chat` overlay with
//!   scrollable transcript, multi-line input, history, and spinner,
//!   used by `tui_chat` / `gtk_chat`.
//! - [`SidebarRevealDemo`] (in [`sidebar_reveal_demo`]) — single Tree
//!   section exercising `Sidebar::reveal`, used by
//!   `tui_sidebar_reveal` / `gtk_sidebar_reveal`.
//! - [`SidebarPanelBodyDemo`] (in [`sidebar_panel_body_demo`]) —
//!   `quadraui::compose::sidebar_panel_body::SidebarPanelBody`
//!   composing a background fill + cyclable header/search chrome + a
//!   raw `TreeView` body + a hand-built scrollbar. Used by
//!   `tui_sidebar_panel_body` / `gtk_sidebar_panel_body`.
//! - [`WorkspaceDemo`] (in [`workspace_demo`]) — a `Workspace` strip
//!   mounted inside a `ShellView` panel: open-N-view-one document
//!   tabs in the panel's rect, body painted by the app. Used by
//!   `tui_workspace` / `gtk_workspace`.
//! - [`FocusDemo`] (in [`focus_demo`]) — two lists + a status bar whose
//!   Tab/Shift+Tab order is derived from `ScreenLayout::tab_stops` and
//!   cycled by the runner-owned `FocusTree`, with the backend
//!   painting the focus ring. Used by `tui_focus_ring` / `gtk_focus_ring`.
//! - [`CaretShapeDemo`] (in [`caret_shape_demo`]) — cycles an `Editor`'s
//!   caret through `EditorCursorShape`'s three modes, calling
//!   `Backend::set_caret_shape` on each change. Used by
//!   `tui_caret_shape` / `gtk_caret_shape`.
//! - [`CellGridDemo`] (in [`cell_grid_demo`]) — a virtual 100,000×200
//!   quarterly-sales sheet navigated through `quadraui::CellGrid`'s own
//!   `Interactive` impl: cursor movement, rectangular range selection,
//!   header/corner "select all" clicks and frozen-pane-aware
//!   scroll-follow, a `TabBar` of independent sheet tabs, and a
//!   `TextField` formula bar mirroring the active edit, with the
//!   cursor/selection extent and (when small enough to be worth summing)
//!   its numeric total reported in A1 notation on a status bar.
//!   Everything is pushed through one `ScreenLayout`, so the whole
//!   screen is agent-visible in the a11y tree. Used by `tui_cell_grid` /
//!   `gtk_cell_grid`.
//! - [`key_map`] — **not** an `AppLogic`, unlike everything else in this
//!   list. `KeyMap`/`KeyContext` are a standalone copy-paste recipe, not
//!   wired into any runner. See its own module doc.
//! - [`ScrollViewDemo`] (in [`scroll_view_demo`], `gtk`/`win`) — tall row
//!   list wheel-scrolled and scrollbar-dragged through a
//!   `quadraui::ScrollView`, painted via each backend's own
//!   `scroll_view::{paint_clipped, draw_scrollbar_for}`. Used by
//!   `gtk_scroll_view` / `win_scroll_view` — no TUI rasteriser for this
//!   primitive exists yet.
//! - [`CodiconTreeDemo`] (in [`codicon_tree_demo`]) — a small
//!   file-explorer-shaped `TreeView` whose rows use
//!   `quadraui::Icon::codicon` (`"folder"`, `"file-code"`, …). `n`
//!   toggles nerd fonts to flip between the bundled codicon glyph and
//!   each icon's plain-text fallback. Used by `tui_codicon_tree` /
//!   `gtk_codicon_tree`.
//! - [`CanvasRegionsDemo`] (in [`canvas_regions_demo`]) — one `Canvas`
//!   with two named `CanvasRegion`s: click-per-region toggling, a
//!   hover cursor read back from `CanvasRegion::cursor`, and
//!   `Canvas::focusable` driving a hand-rolled single-entry
//!   `AppLogic::extra_tab_stops` so Tab focuses the canvas and a subsequent
//!   key press reaches it. TUI-only (`tui_canvas_regions`) — see the
//!   module's own doc for why.
//! - [`GridApp`] (in [`grid`]) — six `Button` tiles laid out into a
//!   2-row-by-3-column dashboard via `quadraui::layout::resolve_grid_tracks`,
//!   with 2-D arrow-key focus movement and click-to-activate. Used by
//!   `tui_grid` / `gtk_grid`.
//! - [`StyleClassesDemo`] (in [`style_classes_demo`]) — pilots the
//!   Rust-native "define once, apply everywhere, hover-reactive" styling
//!   shape: an app-owned `quadraui::StyleSets` registry defines a
//!   `"primary"` class with its own `hover` branch, applied to two
//!   `Button`s via `quadraui::with_scoped_style` wrapping
//!   `Backend::draw_dyn`, resolved against the same `is_hovered`/
//!   `is_pressed` signals the runtime's `FrameTree` routing already
//!   tracks. A third, unclassed button shows the same `Primary` variant's
//!   plain theme look for contrast. TUI-only (`tui_style_classes`) — see
//!   the module's own doc for why.
//! - [`SwitchStyleDemo`] (in [`switch_style_demo`]) — the same styling
//!   shape's second pilot primitive: an `"accent-switch"` class (built
//!   with [`quadraui::StyleOverride`]'s builder setters rather than a
//!   struct literal) with its own `hover` branch, applied to two
//!   `Switch`es the same way [`StyleClassesDemo`] applies `"primary"` to
//!   two `Button`s. A third, unclassed switch shows for contrast.
//!   TUI-only (`tui_switch_style`) — see the module's own doc for why.
//! - [`CascadeTitlebarApp`] (in [`cascade_titlebar`]) — a taller
//!   title-bar-like row that sets a `quadraui::StyleContext` once
//!   (surface, foreground, row height, center align, a doubled gap) and
//!   hands it down to three mixed children — a label, a custom `Leaf`
//!   swatch and a `Button` — which centre on the cross axis purely from
//!   the context's own `align`, with the `Leaf` painting its fill/stroke
//!   from the context's `surface`/`fg`. TUI-only (`tui_cascade_titlebar`)
//!   — see the module's own doc.

// Each example uses a subset of the shared items, so dead-code +
// unused-import warnings are expected and not actionable here.
#![allow(dead_code, unused_imports)]

#[cfg(feature = "terminal")]
pub mod terminal_app;
#[cfg(feature = "terminal")]
pub use terminal_app::TerminalApp;

pub mod activity_nav;
pub mod activity_style_demo;
pub mod ai_transcript;
pub mod appshell_demo;
pub mod board_app;
pub mod bottom_panel_demo;
pub mod canvas_app;
pub mod canvas_regions_demo;
pub mod canvas_shapes_app;
pub mod caret_shape_demo;
pub mod cascade_titlebar;
pub mod cell_grid_demo;
pub mod chart_app;
pub mod chat_demo;
pub mod clipboard_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod codicon_tree_demo;
pub mod command_line_selection_demo;
pub mod context_menu_anchor_demo;
pub mod context_menu_style_demo;
pub mod controls;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod data_table_app;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod data_table_editing_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod data_table_text_transform_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod db_client_app;
pub mod demo;
pub mod dialog_table_demo;
pub mod diff_view_demo;
pub mod editor_font_demo;
pub mod file_dialog_demo;
pub mod file_picker_app;
pub mod find_replace_app;
pub mod float_app;
pub mod focus_demo;
pub mod folder_picker_app;
pub mod form_all_fields;
pub mod form_combo_box;
pub mod form_control_width;
pub mod form_date_picker;
pub mod form_dropdown;
pub mod form_groups;
pub mod form_label_placement;
pub mod form_scroll;
pub mod form_spacing;
pub mod form_visibility;
pub mod frame_demo;
pub mod full_chrome_demo;
pub mod grid;
pub mod help_layer_demo;
pub mod hscroll_editor;
pub mod image_app;
pub mod indicators_app;
pub mod key_map;
pub mod learner_aids_demo;
pub mod markdown_demo;
pub mod markdown_wrap_demo;
pub mod menu_bar_app;
pub mod message_dialog_app;
pub mod message_dialog_demo;
pub mod message_list_demo;
pub mod mini_app;
pub mod minimap_app;
pub mod modal_focus_demo;
pub mod modal_occlusion_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod multi_tree;
pub mod native_menu;
pub mod palette_dual_mode_app;
pub mod pipeline_app;
pub mod platform_seams_demo;
pub mod ribbon_demo;
pub mod right_click_demo;
#[cfg(any(feature = "gtk", feature = "win"))]
pub mod scroll_view_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod search_panel;
pub mod selection_app;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod shell_app;
pub mod shell_menu_demo;
pub mod sidebar_panel_app;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod sidebar_panel_body_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod sidebar_reveal_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod sidebar_search;
pub mod split_app;
pub mod split_tree_app;
pub mod status_bar_priority_demo;
pub mod style_classes_demo;
pub mod submenu_app;
pub mod switch_style_demo;
pub mod tab_bar_overflow_demo;
pub mod tab_bar_reorder_demo;
pub mod tab_chrome_demo;
pub mod tab_group_demo;
pub mod tab_icons_demo;
pub mod tab_mnemonics_demo;
pub mod text_display_wrap_demo;
pub mod text_input_demo;
pub mod text_transform_demo;
pub mod toast_actions_app;
pub mod toast_app;
pub mod toolbar_app;
pub mod toolbar_button_size_demo;
pub mod toolbar_combo_demo;
pub mod toolbar_overflow_demo;
pub mod toolbar_split_demo;
pub mod toolbar_stack_demo;
pub mod tooltip_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod tree_row_actions_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod tree_table_text_transform_demo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub mod tree_text_transform_demo;
pub mod wide_tab_bar_demo;
pub mod window_control_demo;
pub mod workspace_demo;

pub use activity_nav::ActivityNavApp;
pub use activity_style_demo::ActivityStyleDemo;
pub use ai_transcript::AiTranscript;
pub use board_app::BoardApp;
pub use canvas_app::CanvasApp;
pub use canvas_regions_demo::CanvasRegionsDemo;
pub use canvas_shapes_app::CanvasShapesApp;
pub use caret_shape_demo::CaretShapeDemo;
pub use cell_grid_demo::CellGridDemo;
pub use chart_app::ChartApp;
pub use chat_demo::ChatDemo;
pub use clipboard_demo::ClipboardDemo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use codicon_tree_demo::CodiconTreeDemo;
pub use command_line_selection_demo::CommandLineSelectionDemo;
pub use context_menu_anchor_demo::ContextMenuAnchorDemo;
pub use context_menu_style_demo::ContextMenuStyleDemo;
pub use controls::ControlsApp;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use data_table_app::DataTableApp;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use data_table_editing_demo::DataTableEditingApp;
pub use demo::AppState;
pub use dialog_table_demo::DialogTableDemo;
pub use diff_view_demo::DiffViewApp;
pub use editor_font_demo::EditorFontDemo;
pub use file_dialog_demo::FileDialogDemo;
pub use file_picker_app::FilePickerApp;
pub use find_replace_app::FindReplaceApp;
pub use float_app::FloatApp;
pub use focus_demo::FocusDemo;
pub use folder_picker_app::FolderPickerApp;
pub use form_all_fields::FormAllFieldsApp;
pub use form_combo_box::FormComboBoxApp;
pub use form_control_width::FormControlWidthApp;
pub use form_date_picker::FormDatePickerApp;
pub use form_dropdown::FormDropdownApp;
pub use form_groups::FormGroupsApp;
pub use form_label_placement::FormLabelPlacementApp;
pub use form_scroll::FormScrollApp;
pub use form_spacing::FormSpacingApp;
pub use form_visibility::FormVisibilityApp;
pub use frame_demo::FrameDemo;
pub use grid::GridApp;
pub use help_layer_demo::HelpLayerDemo;
pub use hscroll_editor::HScrollEditor;
pub use image_app::ImageApp;
pub use indicators_app::IndicatorsApp;
pub use learner_aids_demo::LearnerAidsDemo;
pub use markdown_demo::MarkdownDemo;
pub use markdown_wrap_demo::MarkdownWrapDemo;
pub use menu_bar_app::MenuBarApp;
pub use message_dialog_app::MessageDialogApp;
pub use message_dialog_demo::MessageDialogDemo;
pub use message_list_demo::MessageListApp;
pub use mini_app::MiniApp;
pub use minimap_app::MinimapApp;
pub use modal_focus_demo::ModalFocusDemo;
pub use modal_occlusion_demo::ModalOcclusionDemo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use multi_tree::DebugSidebar;
pub use native_menu::NativeMenuApp;
pub use palette_dual_mode_app::PaletteDualModeApp;
pub use pipeline_app::PipelineApp;
pub use ribbon_demo::RibbonDemo;
pub use right_click_demo::RightClickDemo;
#[cfg(any(feature = "gtk", feature = "win"))]
pub use scroll_view_demo::ScrollViewDemo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use search_panel::SearchPanelApp;
pub use selection_app::SelectionDemo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use shell_app::ShellApp;
pub use shell_menu_demo::ShellMenuDemo;
pub use sidebar_panel_app::SidebarPanelApp;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use sidebar_panel_body_demo::SidebarPanelBodyDemo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use sidebar_reveal_demo::SidebarRevealDemo;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use sidebar_search::SidebarSearchApp;
pub use split_app::SplitApp;
pub use split_tree_app::SplitTreeApp;
pub use status_bar_priority_demo::StatusBarPriorityDemo;
pub use submenu_app::SubmenuApp;
pub use tab_bar_overflow_demo::TabBarOverflowDemo;
pub use tab_bar_reorder_demo::TabBarReorderDemo;
pub use tab_chrome_demo::TabChromeDemo;
pub use tab_group_demo::TabGroupDemo;
pub use tab_icons_demo::TabIconsDemo;
pub use tab_mnemonics_demo::TabMnemonicsDemo;
pub use text_display_wrap_demo::TextDisplayWrapDemo;
pub use toast_actions_app::ToastActionsApp;
pub use toast_app::ToastApp;
pub use toolbar_app::ToolbarApp;
pub use toolbar_button_size_demo::ToolbarButtonSizeDemo;
pub use toolbar_combo_demo::ToolbarComboDemo;
pub use toolbar_overflow_demo::ToolbarOverflowDemo;
pub use toolbar_split_demo::ToolbarSplitDemo;
pub use toolbar_stack_demo::ToolbarStackDemo;
pub use tooltip_demo::TooltipDemo;
pub use wide_tab_bar_demo::WideTabBarDemo;
pub use window_control_demo::WindowControlDemo;
pub use workspace_demo::WorkspaceDemo;
